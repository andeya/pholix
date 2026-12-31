//! 自动兜底 stub：按 JAR 的 DEX 引用表，给宿主没有实现的外部类/方法登记「宽松」原生函数。
//!
//! 真实社区 JAR 会引用大量 Android/JDK 类（动画插值器、`Build.VERSION`、`Intent`……），
//! 其中绝大部分只出现在用不到的分支里。逐类手写既不划算也无尽头；这里扫描
//! `method_ids`/`field_ids`，凡 declaring class 不在 JAR 里、宿主原生表也没有的引用，
//! 都登记成按返回类型给默认值的 stub：`void` 空操作、数值 0、布尔 false、字符串空串、
//! 集合/数组空实例、其它对象 null。真正需要行为的类仍由 `host*.rs` 显式实现，
//! 这里只在 `(class, method, sig)` 没有宿主实现时才补位。

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

use dexvm::vm::object::{ArrayData, Native};
use dexvm::vm::value::{JValue, default_of};
use dexvm::vm::{NatErr, NativeEntry, Vm};

type Res = Result<JValue, NatErr>;

/// 宿主已有实现、或永远不该被兜底的类。
const SKIP_CLASSES: &[&str] = &[
    "Lcom/github/catvod/crawler/Spider;",
    // 集合接口由 dexvm 的 ArrayList/HashMap 等实现类满足；在接口上补 stub 会让
    // `invoke-interface` 优先命中 stub 而绕过真实实现。
    "Ljava/util/List;",
    "Ljava/util/Map;",
    "Ljava/util/Collection;",
    "Ljava/util/Set;",
    "Ljava/util/Iterator;",
    "Ljava/util/ListIterator;",
    "Ljava/util/Map$Entry;",
    "Ljava/lang/Iterable;",
    "Ljava/lang/CharSequence;",
    "Ljava/lang/Comparable;",
];

/// `NativeEntry` 要求 `&'static str`，而类名/签名来自运行时的 JAR：
/// 进程内按字符串去重后只保留一份（上限是所有 JAR 出现过的不同引用数，不随加载次数增长）。
static INTERNED: LazyLock<Mutex<HashSet<&'static str>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

fn intern_static(text: &str) -> &'static str {
    let mut set = INTERNED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = set.get(text) {
        return existing;
    }
    let leaked = Box::leak(text.to_owned().into_boxed_str());
    set.insert(leaked);
    leaked
}

/// 给 `vm` 里所有 DEX 引用到的外部类登记兜底 stub，并给它们引用到的字段声明槽位。
///
/// # Errors
/// 类加载或字段登记失败。
pub fn register(vm: &mut Vm) -> Result<(), String> {
    let defined: HashSet<String> = vm
        .dexes
        .iter()
        .flat_map(|dex| {
            dex.classes
                .iter()
                .map(move |def| dex.type_descriptor(def.class_idx).to_owned())
        })
        .collect();
    // 第一遍只读 DEX 引用表（不碰 `vm` 的可变状态），第二遍再驻留字符串并登记。
    let mut refs: Vec<(String, String, String, String)> = Vec::new();
    let mut fields: Vec<(String, String, String)> = Vec::new();
    for dex in &vm.dexes {
        for method in &dex.methods {
            let class = dex.type_descriptor(method.class);
            let Some(proto) = dex.protos.get(method.proto as usize) else {
                continue;
            };
            let Some(name) = dex.strings.get(method.name as usize) else {
                continue;
            };
            if defined.contains(class) || SKIP_CLASSES.contains(&class) {
                continue;
            }
            let ret = dex.type_descriptor(proto.return_type).to_owned();
            let sig = format!("({}){ret}", params(dex, proto));
            refs.push((class.to_owned(), name.to_string(), sig, ret));
        }
        for field in &dex.fields {
            let class = dex.type_descriptor(field.class);
            let Some(name) = dex.strings.get(field.name as usize) else {
                continue;
            };
            if defined.contains(class) || SKIP_CLASSES.contains(&class) {
                continue;
            }
            let ty = dex.type_descriptor(field.ty).to_owned();
            fields.push((class.to_owned(), name.to_string(), ty));
        }
    }
    let mut seen: HashSet<(u32, u32, u32)> = HashSet::new();
    // 只被 `new-instance`/`checkcast` 引用、没有方法和字段引用的类型也要能加载。
    let mut types: Vec<String> = Vec::new();
    for dex in &vm.dexes {
        for ty in &dex.types {
            let desc = dex
                .strings
                .get(*ty as usize)
                .map(|s| s.as_ref().to_owned())
                .unwrap_or_default();
            if desc.starts_with('L')
                && desc.ends_with(';')
                && !defined.contains(desc.as_str())
                && !SKIP_CLASSES.contains(&desc.as_str())
            {
                types.push(desc.to_owned());
            }
        }
    }
    for class in types {
        let ctor = (vm.intern(&class), vm.intern("<init>"), vm.intern("()V"));
        if !vm.natives.contains_key(&ctor) {
            vm.register_native(NativeEntry {
                instance: true,
                class: intern_static(&class),
                name: "<init>",
                sig: "()V",
                f: stub_ctor,
            })
            .map_err(|error| error.to_string())?;
        }
    }
    for (class, name, sig, ret) in refs {
        let key = (vm.intern(&class), vm.intern(&name), vm.intern(&sig));
        if vm.natives.contains_key(&key) || !seen.insert(key) {
            continue;
        }
        vm.register_native(NativeEntry {
            instance: name == "<init>",
            class: intern_static(&class),
            name: intern_static(&name),
            sig: intern_static(&sig),
            f: stub_for(&name, &ret),
        })
        .map_err(|error| error.to_string())?;
    }
    for (class, name, ty) in fields {
        // 只被字段引用、没有任何方法引用的类还没有原生表项，先登记一个构造器让类可加载。
        let ctor = (vm.intern(&class), vm.intern("<init>"), vm.intern("()V"));
        if !vm.natives.contains_key(&ctor) {
            vm.register_native(NativeEntry {
                instance: true,
                class: intern_static(&class),
                name: "<init>",
                sig: "()V",
                f: stub_ctor,
            })
            .map_err(|error| error.to_string())?;
        }
        declare_field(vm, &class, &name, &ty)?;
    }
    Ok(())
}

fn params(dex: &dexvm::dex::DexFile, proto: &dexvm::dex::ProtoId) -> String {
    proto
        .params
        .iter()
        .map(|param| dex.type_descriptor(*param))
        .collect()
}

/// 按方法名与返回类型选一个固定的 stub 函数（原生表只接受函数指针）。
fn stub_for(name: &str, ret: &str) -> fn(&mut Vm, &[JValue]) -> Res {
    if name == "<init>" {
        return stub_ctor;
    }
    match ret {
        "V" => stub_void,
        "J" => stub_long,
        "F" => stub_float,
        "D" => stub_double,
        "Ljava/lang/String;" => stub_string,
        "Ljava/util/List;"
        | "Ljava/util/Collection;"
        | "Ljava/util/ArrayList;"
        | "Ljava/util/LinkedList;"
        | "Ljava/util/Set;"
        | "Ljava/util/HashSet;" => stub_list,
        "Ljava/util/Map;" | "Ljava/util/HashMap;" | "Ljava/util/LinkedHashMap;" => stub_map,
        "[B" => stub_bytes,
        _ if ret.starts_with('[') => stub_array,
        _ if ret.starts_with('L') => stub_null,
        _ => stub_int,
    }
}

/// 兜底字段同时占实例槽与静态槽：`iget`/`sget` 都能读到类型默认值。
fn declare_field(vm: &mut Vm, class: &str, name: &str, ty: &str) -> Result<(), String> {
    let class_id = vm
        .ensure_class_by_desc(class)
        .map_err(|error| format!("兜底类加载失败（{class}）：{error}"))?;
    let name_id = vm.intern(name);
    let ty_id = vm.intern(ty);
    let Some(entry) = vm.classes.get_mut(class_id as usize) else {
        return Err(format!("兜底类索引无效：{class}"));
    };
    if !entry.field_offsets.contains_key(&(name_id, ty_id)) {
        let offset = entry.instance_fields.len() as u32;
        entry.field_offsets.insert((name_id, ty_id), offset);
        entry
            .instance_fields
            .push((name_id, ty_id, dexvm::vm::class::ACC_PUBLIC));
    }
    if !entry.static_fields.contains_key(&(name_id, ty_id)) {
        let offset = entry.statics.len() as u32;
        entry.statics.push(default_of(ty));
        entry.statics_lazy.push(None);
        entry
            .static_fields
            .insert((name_id, ty_id), (class_id, offset));
    }
    Ok(())
}

// ---- 固定的 stub 函数 ----

fn stub_ctor(vm: &mut Vm, args: &[JValue]) -> Res {
    if let Some(JValue::Obj(id)) = args.first()
        && let Some(object) = vm.arena.objects.get_mut(*id as usize)
        && object.native.is_none()
    {
        object.native = Some(Native::Map(Vec::new()));
    }
    Ok(JValue::Null)
}

fn stub_void(_vm: &mut Vm, _args: &[JValue]) -> Res {
    Ok(JValue::Null)
}

fn stub_int(_vm: &mut Vm, _args: &[JValue]) -> Res {
    Ok(JValue::Int(0))
}

fn stub_long(_vm: &mut Vm, _args: &[JValue]) -> Res {
    Ok(JValue::Long(0))
}

fn stub_float(_vm: &mut Vm, _args: &[JValue]) -> Res {
    Ok(JValue::Float(0.0))
}

fn stub_double(_vm: &mut Vm, _args: &[JValue]) -> Res {
    Ok(JValue::Double(0.0))
}

fn stub_null(_vm: &mut Vm, _args: &[JValue]) -> Res {
    Ok(JValue::Null)
}

fn stub_string(vm: &mut Vm, _args: &[JValue]) -> Res {
    Ok(vm.alloc_string(""))
}

fn stub_list(vm: &mut Vm, _args: &[JValue]) -> Res {
    new_instance(vm, "Ljava/util/util/ArrayList;")
}

fn stub_map(vm: &mut Vm, _args: &[JValue]) -> Res {
    new_instance(vm, "Ljava/util/util/HashMap;")
}

fn empty_array(vm: &mut Vm, class: &str, data: ArrayData) -> Res {
    let class_id = vm.ensure_class_by_desc(class).map_err(NatErr::Fatal)?;
    Ok(JValue::Obj(vm.arena.alloc(
        class_id,
        Vec::new(),
        Some(Native::Array(data)),
    )))
}

fn stub_bytes(vm: &mut Vm, _args: &[JValue]) -> Res {
    empty_array(vm, "[B", ArrayData::Byte(Vec::new()))
}

fn stub_array(vm: &mut Vm, _args: &[JValue]) -> Res {
    empty_array(vm, "[Ljava/lang/Object;", ArrayData::Obj(Vec::new()))
}

/// 新建 `class` 的实例并跑无参构造；类不存在时返回 null。
fn new_instance(vm: &mut Vm, class: &str) -> Res {
    let Ok(class_id) = vm.ensure_class_by_desc(class) else {
        return Ok(JValue::Null);
    };
    let object = vm.alloc_instance(class_id).map_err(NatErr::Fatal)?;
    let value = JValue::Obj(object);
    let ctor = (vm.intern("<init>"), vm.intern("()V"));
    let has_ctor = vm
        .classes
        .get(class_id as usize)
        .is_some_and(|info| info.dispatch.contains_key(&ctor));
    if has_ctor {
        vm.invoke_virtual_args(value, "<init>", "()V", vec![])
            .map_err(NatErr::Fatal)?;
    }
    Ok(value)
}
