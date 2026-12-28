//! Python 插件的导入面：`base.spider` 里的 `Spider` 基类。
//!
//! 基类由 `py/base_spider.py` 垫片提供（默认方法面与 `link`/`page`/`log`/`getDependence`
//! 等辅助方法）；依赖 Android/Java 桥的 `getActivity`/`proxyUrl`/`danmakuUrl` 不提供。

use rustpython_vm::builtins::{PyDict, PyType, PyTypeRef};
use rustpython_vm::{PyResult, VirtualMachine};

/// 注册 `base` 与 `base.spider` 两个模块并装载基类；返回 `base.spider.Spider`。
pub(crate) fn install(vm: &VirtualMachine) -> PyResult<PyTypeRef> {
    crate::shims::ensure(vm, "base", true)?;
    crate::shims::ensure(vm, "base.spider", false)?;
    crate::shims::load(vm, "base.spider", include_str!("../py/base_spider.py"))?;
    spider_type(vm)
}

/// 取 `base.spider.Spider`；插件类的判定与 `loadSpider` 也用它。
pub(crate) fn spider_type(vm: &VirtualMachine) -> PyResult<PyTypeRef> {
    let modules = vm.sys_module.get_attr("modules", vm)?;
    let Some(modules) = modules.downcast_ref::<PyDict>() else {
        return Err(vm.new_runtime_error("sys.modules 不可用".to_owned()));
    };
    let Some(module) = modules.get_item_opt("base.spider", vm)? else {
        return Err(vm.new_runtime_error("base.spider 尚未加载".to_owned()));
    };
    let value = module.get_attr("Spider", vm)?;
    let Some(class) = value.downcast_ref::<PyType>() else {
        return Err(vm.new_runtime_error("base.spider.Spider 不是类".to_owned()));
    };
    Ok(class.to_owned())
}
