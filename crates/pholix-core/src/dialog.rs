//! 宿主与插件线程之间的回调式对话框通道。
//!
//! TV 的 `host.dialog(options, callback)` 在不关闭对话框的按钮上把按钮事件交给插件回调，
//! 回调返回补丁更新界面；这里定义 UI 与插件线程双向传递的指令和回执。

use std::sync::mpsc::{Receiver, Sender};

/// UI 发给插件线程的对话框指令。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogCommand {
    /// 按钮事件：`event` 是 `{"button": id, "values": {...}}` JSON。
    Action(String),
    /// 关闭对话框：`Some(result)` 为最终结果 JSON，`None` 为取消。
    Close(Option<String>),
    /// 宿主判定对话框失败（例如补丁非法）：插件线程抛错结束。
    Fail(String),
}

/// 插件线程回给 UI 的对话框回调结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogOutcome {
    /// 插件回调返回的补丁 JSON 对象。
    Patch(String),
    /// 插件回调抛错或返回值非法；插件线程随后以异常结束，UI 关闭对话框。
    Failed(String),
}

/// 回调式对话框的会话端：插件线程创建，交给 UI 保存。
#[derive(Debug)]
pub struct DialogSession {
    /// UI 向插件线程发送指令。
    pub commands: Sender<DialogCommand>,
    /// 插件线程向 UI 回传回调结果。
    pub outcomes: Receiver<DialogOutcome>,
}
