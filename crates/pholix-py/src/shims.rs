//! Python 生态垫片：在解释器启动时装好 `requests` / `bs4` / `pyquery` /
//! `Crypto` / `cryptography`，重活交给 [`crate::native`]。

use rustpython_vm::builtins::PyDict;
use rustpython_vm::scope::Scope;
use rustpython_vm::{AsObject, PyObjectRef, PyPayload, PyResult, VirtualMachine};

/// 把垫片模块写入 `sys.modules`，并挂到父包属性上。
pub(crate) fn install(vm: &VirtualMachine) -> PyResult<()> {
    for name in [
        "requests",
        "bs4",
        "pyquery",
        "Crypto",
        "Crypto.Cipher",
        "Crypto.Util",
        "Crypto.Hash",
        "Crypto.Random",
        "cryptography",
        "cryptography.hazmat",
        "cryptography.hazmat.primitives",
        "cryptography.hazmat.primitives.ciphers",
        "cryptography.hazmat.primitives.ciphers.algorithms",
        "cryptography.hazmat.primitives.ciphers.modes",
    ] {
        ensure(vm, name, true)?;
    }

    // 冻结 stdlib 的 `random` 依赖 `os.urandom`，RustPython 没有 os specific module；
    // 插件常 `import random`，用 Rust 随机源的垫片顶替。
    ensure(vm, "random", true)?;
    load(vm, "random", include_str!("../py/random.py"))?;

    // RustPython 缺 posix 原生模块，`import os` 会直接失败；路径/随机/环境用 Python 补齐。
    ensure(vm, "os", true)?;
    ensure(vm, "os.path", true)?;
    load(vm, "os.path", include_str!("../py/os_path.py"))?;
    load(vm, "os", include_str!("../py/os.py"))?;

    ensure(vm, "runtime", true)?;
    ensure(vm, "runtime.net", false)?;
    load(vm, "runtime.net", include_str!("../py/runtime_net.py"))?;
    ensure(vm, "runtime.dialog", false)?;
    load(
        vm,
        "runtime.dialog",
        include_str!("../py/runtime_dialog.py"),
    )?;
    ensure(vm, "runtime.format", false)?;
    load(
        vm,
        "runtime.format",
        include_str!("../py/runtime_format.py"),
    )?;

    ensure(vm, "requests.exceptions", false)?;
    load(
        vm,
        "requests.exceptions",
        include_str!("../py/requests_exceptions.py"),
    )?;
    ensure(vm, "requests.adapters", false)?;
    load(
        vm,
        "requests.adapters",
        include_str!("../py/requests_adapters.py"),
    )?;
    load(vm, "requests", include_str!("../py/requests.py"))?;
    load(vm, "bs4", include_str!("../py/bs4.py"))?;
    load(vm, "pyquery", include_str!("../py/pyquery.py"))?;

    ensure(vm, "Crypto.Cipher.AES", false)?;
    load(vm, "Crypto.Cipher.AES", include_str!("../py/crypto_aes.py"))?;
    ensure(vm, "Crypto.Cipher.DES", false)?;
    load(vm, "Crypto.Cipher.DES", include_str!("../py/crypto_des.py"))?;
    ensure(vm, "Crypto.Cipher.ARC4", false)?;
    load(
        vm,
        "Crypto.Cipher.ARC4",
        include_str!("../py/crypto_arc4.py"),
    )?;
    ensure(vm, "Crypto.Util.Padding", false)?;
    load(
        vm,
        "Crypto.Util.Padding",
        include_str!("../py/crypto_padding.py"),
    )?;
    for (name, algorithm) in [
        ("Crypto.Hash.MD5", "md5"),
        ("Crypto.Hash.SHA1", "sha1"),
        ("Crypto.Hash.SHA256", "sha256"),
        ("Crypto.Hash.SHA512", "sha512"),
    ] {
        ensure(vm, name, false)?;
        let source = include_str!("../py/crypto_hash.py").replace("__ALGORITHM__", algorithm);
        load(vm, name, &source)?;
    }
    load(vm, "Crypto.Random", include_str!("../py/crypto_random.py"))?;

    ensure(vm, "cryptography.hazmat.primitives.padding", false)?;
    load(
        vm,
        "cryptography.hazmat.primitives.padding",
        include_str!("../py/crypto_cryptography_padding.py"),
    )?;
    ensure(
        vm,
        "cryptography.hazmat.primitives.ciphers.algorithms",
        true,
    )?;
    load(
        vm,
        "cryptography.hazmat.primitives.ciphers.algorithms",
        include_str!("../py/crypto_algorithms.py"),
    )?;
    load(
        vm,
        "cryptography.hazmat.primitives.ciphers.modes",
        include_str!("../py/crypto_modes.py"),
    )?;
    load(
        vm,
        "cryptography.hazmat.primitives.ciphers",
        include_str!("../py/crypto_ciphers.py"),
    )?;
    Ok(())
}

/// 取 `sys.modules` 里已有的模块对象。
pub(crate) fn loaded_module(vm: &VirtualMachine, name: &str) -> PyResult<Option<PyObjectRef>> {
    let modules = modules(vm)?;
    let Some(modules_dict) = modules.downcast_ref::<PyDict>() else {
        return Err(vm.new_runtime_error("sys.modules 不可用".to_owned()));
    };
    modules_dict.get_item_opt(name, vm)
}

/// 把源码注册成模块（父包按需创建为空包）；已存在同名模块时直接返回它。
pub(crate) fn register_module(
    vm: &VirtualMachine,
    name: &str,
    source: &str,
) -> PyResult<PyObjectRef> {
    let parts: Vec<&str> = name.split('.').collect();
    for index in 1..parts.len() {
        ensure(vm, &parts[..index].join("."), true)?;
    }
    if let Some(existing) = loaded_module(vm, name)? {
        return Ok(existing);
    }
    let module = ensure(vm, name, false)?;
    load(vm, name, source)?;
    Ok(module)
}

fn modules(vm: &VirtualMachine) -> PyResult<PyObjectRef> {
    vm.sys_module.get_attr("modules", vm)
}

pub(crate) fn ensure(vm: &VirtualMachine, name: &str, package: bool) -> PyResult<PyObjectRef> {
    let modules = modules(vm)?;
    let Some(modules_dict) = modules.downcast_ref::<PyDict>() else {
        return Err(vm.new_runtime_error("sys.modules 不可用".to_owned()));
    };
    if let Some(existing) = modules_dict.get_item_opt(name, vm)? {
        return Ok(existing);
    }
    let dict = PyDict::default().into_ref(&vm.ctx);
    dict.set_item("__name__", vm.ctx.new_str(name).into(), vm)?;
    let parent = name.rsplit_once('.').map_or("", |(parent, _)| parent);
    dict.set_item("__package__", vm.ctx.new_str(parent).into(), vm)?;
    dict.set_item("__builtins__", vm.builtins.as_object().to_owned(), vm)?;
    if package {
        dict.set_item("__path__", vm.ctx.new_list(Vec::new()).into(), vm)?;
    }
    let module = vm.new_module(name, dict, None);
    let module_obj: PyObjectRef = module.into();
    modules_dict.set_item(name, module_obj.clone(), vm)?;
    if let Some((parent, child)) = name.rsplit_once('.')
        && let Some(parent_obj) = modules_dict.get_item_opt(parent, vm)?
    {
        parent_obj.set_attr(&vm.ctx.new_str(child), module_obj.clone(), vm)?;
    }
    Ok(module_obj)
}

pub(crate) fn load(vm: &VirtualMachine, name: &str, source: &str) -> PyResult<()> {
    let modules = modules(vm)?;
    let Some(modules_dict) = modules.downcast_ref::<PyDict>() else {
        return Err(vm.new_runtime_error("sys.modules 不可用".to_owned()));
    };
    let Some(module_obj) = modules_dict.get_item_opt(name, vm)? else {
        return Err(vm.new_runtime_error(format!("模块 {name} 尚未创建")));
    };
    let dict_obj = module_obj.get_attr("__dict__", vm)?;
    let dict = dict_obj
        .downcast::<PyDict>()
        .map_err(|_| vm.new_runtime_error(format!("模块 {name} 的 __dict__ 不可用")))?;
    let scope = Scope::new(None, dict);
    vm.run_string(scope, source, &format!("<{name}>"))?;
    Ok(())
}
