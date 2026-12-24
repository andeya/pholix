//! 弹窗会话：插件回调的出队、收尾与字段动作。

use super::*;

impl AppState {
    pub(crate) fn open_next_dialog(&mut self) -> bool {
        if self.dialog.is_some() {
            return false;
        }
        while let Some(request) = self.dialog_queue.pop_front() {
            let DialogRequest {
                options,
                reply,
                session,
            } = request;
            let link = match (reply, session) {
                (Some(reply), None) => DialogLink::Reply(reply),
                (None, Some(session)) => DialogLink::Session(DialogSessionState {
                    commands: session.commands,
                    outcomes: session.outcomes,
                }),
                _ => continue,
            };
            let callback = matches!(link, DialogLink::Session(_));
            match DialogState::parse(&options, self.screen, callback) {
                Ok(mut dialog) => {
                    dialog.link = Some(link);
                    self.dialog = Some(dialog);
                    self.screen = Screen::Dialog;
                    return true;
                }
                Err(error) => {
                    // 解析失败：无回调对话框按取消回 null；回调式对话框把错误抛回插件线程。
                    match link {
                        DialogLink::Reply(reply) => {
                            let _ = reply.send(None);
                        }
                        DialogLink::Session(session) => {
                            let _ = session.commands.send(DialogCommand::Fail(error));
                        }
                    }
                }
            }
        }
        false
    }
    /// 关闭当前对话框并恢复来源页面。
    pub(crate) fn finish_dialog(&mut self) -> bool {
        let Some(dialog) = self.dialog.take() else {
            return false;
        };
        self.screen = dialog.previous;
        self.open_next_dialog();
        true
    }
    /// 对话框里的 Enter：无回调对话框提交后立即关闭；回调式对话框等补丁决定。
    pub(crate) fn dialog_activate(&mut self) -> bool {
        if !self.dialog.as_mut().is_some_and(DialogState::activate) {
            return false;
        }
        if self.dialog.as_ref().is_some_and(DialogState::finished) {
            return self.finish_dialog();
        }
        true
    }
    pub(crate) fn dialog_select(&mut self, index: usize) -> bool {
        if !self
            .dialog
            .as_mut()
            .is_some_and(|dialog| dialog.select(index))
        {
            return false;
        }
        if index >= self.dialog.as_ref().map_or(0, |dialog| dialog.fields.len())
            && self.dialog.as_ref().is_some_and(DialogState::finished)
        {
            return self.finish_dialog();
        }
        true
    }
}
