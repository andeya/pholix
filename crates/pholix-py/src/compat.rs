//! TV Python 插件的导入面：`base.spider` 里的 `Spider` 基类。
//!
//! TV 把 `base/spider.py` 作为应用资产打包，插件据此 `from base.spider import Spider`
//! 并继承。这里用 Rust 直接构造一个可继承的空基类并注入 `sys.modules`，不引入
//! Python 源码（AGENTS §1：自有代码一律 Rust）。

use rustpython_vm::builtins::{PyDict, PyType, PyTypeRef};
use rustpython_vm::types::{PyTypeFlags, PyTypeSlots};
use rustpython_vm::{PyObjectRef, PyPayload as _, PyResult, VirtualMachine};

/// 注册 `base` 与 `base.spider` 两个模块；`base.spider.Spider` 为可继承基类。
pub(crate) fn install(vm: &VirtualMachine) -> PyResult<PyTypeRef> {
    let spider = spider_type(vm)?;
    let spider_module = vm.new_module("base.spider", PyDict::default().into_ref(&vm.ctx), None);
    spider_module.set_attr("Spider", PyObjectRef::from(spider.clone()), vm)?;
    let base_module = vm.new_module("base", PyDict::default().into_ref(&vm.ctx), None);
    base_module.set_attr("spider", PyObjectRef::from(spider_module.clone()), vm)?;

    let modules = vm.sys_module.get_attr("modules", vm)?;
    if let Some(dict) = modules.downcast_ref::<PyDict>() {
        dict.set_item("base", PyObjectRef::from(base_module), vm)?;
        dict.set_item("base.spider", PyObjectRef::from(spider_module), vm)?;
    }
    Ok(spider)
}

/// 取 `base.spider.Spider`；插件类的判定也用它。
pub(crate) fn spider_type(vm: &VirtualMachine) -> PyResult<PyTypeRef> {
    let slots = PyTypeSlots::default();
    // 没有 BASETYPE 就不允许被继承（`new_heap` 只置 HEAPTYPE）。
    slots.flags.insert(PyTypeFlags::BASETYPE);
    PyType::new_heap(
        "Spider",
        vec![vm.ctx.types.object_type.to_owned()],
        Default::default(),
        slots,
        vm.ctx.types.type_type.to_owned(),
        &vm.ctx,
    )
    .map_err(|error| vm.new_runtime_error(error))
}
