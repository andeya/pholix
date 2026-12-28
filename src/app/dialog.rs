//! CatVod 弹窗：选项解析、字段校验、按键与渲染。
//!
//! `DialogState` 自身不落盘；补丁与回调结果交回 `AppState`。

use super::*;

impl DialogField {
    /// 校验并解析补丁 `values` 里的一个值。
    pub(crate) fn parse_patch_value(
        &self,
        value: &serde_json::Value,
    ) -> Result<DialogPatchValue, String> {
        match self.kind {
            DialogKind::MultiSelect => {
                let items = value
                    .as_array()
                    .ok_or_else(|| pholix_ui::t!("dialog.err_multiselect_array").to_owned())?;
                let mut values = std::collections::BTreeSet::new();
                for item in items {
                    let id = item
                        .as_str()
                        .filter(|id| !id.is_empty())
                        .ok_or_else(|| pholix_ui::t!("dialog.err_multiselect_unique").to_owned())?;
                    if !values.insert(id) {
                        return Err(pholix_ui::tf!("dialog.err_duplicate_value", ("value", &id)));
                    }
                    if !self.options.iter().any(|(option, _)| option == id) {
                        return Err(pholix_ui::tf!("dialog.err_unknown_value", ("value", &id)));
                    }
                }
                Ok(DialogPatchValue::Checked(
                    self.options
                        .iter()
                        .map(|(option, _)| values.contains(option.as_str()))
                        .collect(),
                ))
            }
            DialogKind::Select => {
                let text = value
                    .as_str()
                    .ok_or_else(|| pholix_ui::t!("dialog.err_value_string").to_owned())?;
                if text.is_empty() {
                    // 允许把下拉清空；pholix 的下拉始终选中一项，空值回到第一项。
                    return Ok(DialogPatchValue::Select(0));
                }
                let index = self
                    .options
                    .iter()
                    .position(|(option, _)| option == text)
                    .ok_or_else(|| pholix_ui::tf!("dialog.err_unknown_option", ("value", &text)))?;
                Ok(DialogPatchValue::Select(index))
            }
            _ => {
                let text = value
                    .as_str()
                    .ok_or_else(|| pholix_ui::t!("dialog.err_value_string").to_owned())?;
                Ok(DialogPatchValue::Text(text.to_owned()))
            }
        }
    }

    /// 实现：必填优先，再查上下限；0 长度不触发上下限。
    pub(crate) fn validation_error(&self) -> Option<String> {
        let (length, empty) = match self.kind {
            DialogKind::MultiSelect => (
                self.checked.iter().filter(|checked| **checked).count(),
                !self.checked.iter().any(|checked| *checked),
            ),
            _ => (
                self.edit.text.chars().count(),
                self.edit.text.trim().is_empty(),
            ),
        };
        if self.required && empty {
            return Some(pholix_ui::tf!(
                "dialog.err_required",
                ("label", &self.label)
            ));
        }
        if self.max < self.min || length == 0 {
            return None;
        }
        let unit = if self.kind == DialogKind::MultiSelect {
            pholix_ui::t!("dialog.unit_items")
        } else {
            pholix_ui::t!("dialog.unit_chars")
        };
        if length < self.min {
            return Some(pholix_ui::tf!(
                "dialog.err_min",
                ("label", &self.label),
                ("min", &self.min),
                ("unit", &unit)
            ));
        }
        (length > self.max).then(|| {
            pholix_ui::tf!(
                "dialog.err_max",
                ("label", &self.label),
                ("max", &self.max),
                ("unit", &unit)
            )
        })
    }

    pub(crate) fn value_json(&self) -> serde_json::Value {
        match self.kind {
            DialogKind::Select => self
                .options
                .get(self.selected)
                .map_or_else(String::new, |(value, _)| value.clone())
                .into(),
            DialogKind::MultiSelect => self
                .options
                .iter()
                .zip(&self.checked)
                .filter(|(_, checked)| **checked)
                .map(|((value, _), _)| serde_json::Value::String(value.clone()))
                .collect(),
            _ => self.edit.text.clone().into(),
        }
    }

    pub(crate) fn cycle(&mut self, delta: isize) -> bool {
        if !self.enabled
            || !matches!(self.kind, DialogKind::Select | DialogKind::MultiSelect)
            || self.options.is_empty()
        {
            return false;
        }
        let len = self.options.len();
        self.selected = (self.selected + len).wrapping_add_signed(delta) % len;
        true
    }

    /// 多选行 Enter：翻转当前高亮项。
    pub(crate) fn toggle(&mut self) -> bool {
        if !self.enabled || self.kind != DialogKind::MultiSelect || self.options.is_empty() {
            return false;
        }
        if let Some(checked) = self.checked.get_mut(self.selected) {
            *checked = !*checked;
        }
        true
    }
}
impl fmt::Debug for DialogState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DialogState")
            .field("title", &self.title)
            .field("fields", &self.fields.len())
            .field("buttons", &self.buttons.len())
            .field("cursor", &self.cursor)
            .field("busy", &self.action.is_some())
            .finish_non_exhaustive()
    }
}
impl DialogState {
    /// 「复制」：把消息正文写入系统剪贴板；回调处理中禁用。
    pub(crate) fn copy_message(&mut self, tx: &mut Tx) {
        if !self.copyable || self.message.is_empty() || self.action.is_some() {
            return;
        }
        tx.copy(self.message.clone());
    }

    /// 解析 CatVod dialog 选项；字段名必须非空且唯一。
    /// `callback` 表示对话框带插件回调（允许 `close: false` 按钮）。
    pub(crate) fn parse(options: &str, previous: Screen, callback: bool) -> Result<Self, String> {
        let value: serde_json::Value = serde_json::from_str(options)
            .map_err(|error| pholix_ui::tf!("dialog.err_json", ("error", &error)))?;
        let object = value
            .as_object()
            .ok_or_else(|| pholix_ui::t!("dialog.err_object").to_owned())?;
        let (fields, names) = Self::parse_fields(object)?;
        let buttons = Self::parse_buttons(object, callback, &names)?;
        let image = match object.get("image").and_then(serde_json::Value::as_str) {
            None => None,
            Some(value) => dialog_image(value)?,
        };
        let qrcode_size = dialog_qr_size(object)?;
        let qrcode = match object.get("qrcode").and_then(serde_json::Value::as_str) {
            None | Some("") => None,
            Some(text) => Some(qr_image(text, qrcode_size)?),
        };
        Ok(Self {
            title: object
                .get("title")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(pholix_ui::t!("dialog.default_title"))
                .to_owned(),
            message: object
                .get("message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            image,
            qrcode,
            qrcode_size,
            copyable: dialog_flag(object, "copyable", false)?,
            fields,
            buttons,
            cursor: 0,
            previous,
            cancelable: dialog_flag(object, "cancelable", true)?,
            error: None,
            link: None,
            action: None,
        })
    }

    /// 输入字段列表；同时返回字段名集合供按钮 `validate` 引用。
    pub(crate) fn parse_fields(
        object: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<(Vec<DialogField>, std::collections::BTreeSet<String>), String> {
        let mut fields = Vec::new();
        let mut names = std::collections::BTreeSet::new();
        let Some(inputs) = object.get("inputs").and_then(serde_json::Value::as_array) else {
            return Ok((fields, names));
        };
        for input in inputs {
            fields.push(dialog_field(input, &mut names)?);
        }
        Ok((fields, names))
    }

    /// 按钮列表；缺省是「确定/取消」两个。
    pub(crate) fn parse_buttons(
        object: &serde_json::Map<String, serde_json::Value>,
        callback: bool,
        names: &std::collections::BTreeSet<String>,
    ) -> Result<Vec<DialogButton>, String> {
        let Some(items) = object.get("buttons").and_then(serde_json::Value::as_array) else {
            return Ok(default_dialog_buttons());
        };
        if !(1..=3).contains(&items.len()) {
            return Err(pholix_ui::t!("dialog.err_buttons_count").to_owned());
        }
        let mut buttons = Vec::with_capacity(items.len());
        let mut ids = std::collections::BTreeSet::new();
        for item in items {
            buttons.push(dialog_button(item, callback, names, &mut ids)?);
        }
        Ok(buttons)
    }

    pub(crate) fn total(&self) -> usize {
        self.fields.len() + self.buttons.len()
    }

    pub(crate) fn move_focus(&mut self, delta: isize) -> bool {
        let total = self.total();
        if total == 0 {
            return false;
        }
        let next = (self.cursor as isize + delta).rem_euclid(total as isize) as usize;
        self.cursor = next;
        true
    }

    pub(crate) fn busy(&self) -> bool {
        self.action.is_some()
    }

    /// 对话框已结束（等待 UI 收起）。
    pub(crate) fn finished(&self) -> bool {
        self.link.is_none()
    }

    pub(crate) fn select(&mut self, index: usize) -> bool {
        if index >= self.total() {
            return false;
        }
        self.cursor = index;
        if self.busy() {
            return true;
        }
        if let Some(field) = self.fields.get_mut(index)
            && field.kind == DialogKind::Select
            && field.enabled
        {
            return field.cycle(1);
        }
        true
    }

    /// Enter 在输入项上前进，在按钮上提交。
    pub(crate) fn activate(&mut self) -> bool {
        if self.busy() {
            return true;
        }
        if self.cursor < self.fields.len() {
            if self.fields[self.cursor].kind == DialogKind::MultiSelect {
                return self.fields[self.cursor].toggle();
            }
            self.move_focus(1)
        } else {
            self.submit()
        }
    }

    pub(crate) fn submit(&mut self) -> bool {
        if self.busy() {
            return true;
        }
        let Some(index) = self.cursor.checked_sub(self.fields.len()) else {
            return false;
        };
        let Some(button) = self.buttons.get(index).cloned() else {
            return false;
        };
        if !button.enabled {
            return true;
        }
        if button.dismiss {
            self.close_link(None);
            return true;
        }
        if !self.validate_fields(button.validate.as_deref()) {
            return true;
        }
        let event = self.result_json(button.id.clone());
        let callback = matches!(self.link, Some(DialogLink::Session(_)));
        if callback {
            let sent = match self.link.as_ref() {
                Some(DialogLink::Session(session)) => {
                    session.commands.send(DialogCommand::Action(event)).is_ok()
                }
                _ => false,
            };
            if !sent {
                // 插件线程已退出：直接收起对话框。
                self.link = None;
                return true;
            }
            self.action = Some(index);
        } else if self.link.is_some() {
            self.close_link(Some(event));
        }
        true
    }

    /// 按按钮的 `validate` 名单校验启用输入项；失败时聚焦第一个错误并返回 `false`。
    pub(crate) fn validate_fields(&mut self, names: Option<&[String]>) -> bool {
        self.error = None;
        let mut first = None;
        for (index, field) in self.fields.iter_mut().enumerate() {
            field.error = None;
            if !field.enabled {
                continue;
            }
            if let Some(names) = names
                && !names.iter().any(|name| name == &field.name)
            {
                continue;
            }
            if let Some(message) = field.validation_error()
                && first.is_none()
            {
                first = Some(index);
                self.error = Some(message);
            }
        }
        if let Some(index) = first {
            self.cursor = index;
            false
        } else {
            true
        }
    }

    pub(crate) fn cancel(&mut self) -> bool {
        self.close_link(None);
        true
    }

    /// 结束对话框：有回调则发 `Close`，否则把结果回传插件线程。
    pub(crate) fn close_link(&mut self, result: Option<String>) {
        match self.link.take() {
            Some(DialogLink::Reply(reply)) => {
                let _ = reply.send(result);
            }
            Some(DialogLink::Session(session)) => {
                let _ = session.commands.send(DialogCommand::Close(result));
            }
            None => {}
        }
        self.action = None;
    }

    /// 宿主判定对话框失败：把错误交给插件线程。
    pub(crate) fn fail_link(&mut self, message: String) {
        match self.link.take() {
            Some(DialogLink::Reply(reply)) => {
                let _ = reply.send(None);
            }
            Some(DialogLink::Session(session)) => {
                let _ = session.commands.send(DialogCommand::Fail(message));
            }
            None => {}
        }
        self.action = None;
    }

    /// 收下插件回调的回执并应用补丁。
    pub(crate) fn poll_session(&mut self) -> DialogPoll {
        loop {
            let outcome = match self.link.as_ref() {
                Some(DialogLink::Session(session)) => session.outcomes.try_recv(),
                _ => return DialogPoll::Idle,
            };
            match outcome {
                Ok(DialogOutcome::Patch(patch)) => {
                    let Some(index) = self.action else {
                        continue;
                    };
                    let Some(button) = self.buttons.get(index).cloned() else {
                        continue;
                    };
                    match self.apply_patch(&button, &patch) {
                        Ok(true) => return DialogPoll::Closed,
                        Ok(false) => return DialogPoll::Updated,
                        Err(message) => {
                            self.fail_link(message);
                            return DialogPoll::Closed;
                        }
                    }
                }
                Ok(DialogOutcome::Failed(_)) => {
                    // 插件回调抛错：插件线程已以异常结束，UI 只需收起对话框。
                    self.link = None;
                    self.action = None;
                    return DialogPoll::Closed;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return DialogPoll::Idle,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.link = None;
                    self.action = None;
                    return DialogPoll::Closed;
                }
            }
        }
    }

    /// 实现：应用插件回调补丁；返回 `true` 表示已关闭。
    pub(crate) fn apply_patch(
        &mut self,
        button: &DialogButton,
        patch: &str,
    ) -> Result<bool, String> {
        let value: serde_json::Value = serde_json::from_str(patch)
            .map_err(|error| pholix_ui::tf!("dialog.err_patch_json", ("error", &error)))?;
        let object = value
            .as_object()
            .ok_or_else(|| pholix_ui::t!("dialog.err_patch_object").to_owned())?;
        self.apply_patch_view(object)?;
        if let Some(values) = object.get("values") {
            self.apply_values(values)?;
        }
        if let Some(inputs) = object.get("inputs") {
            self.apply_input_states(inputs)?;
        }
        if let Some(buttons) = object.get("buttons") {
            self.apply_button_states(buttons)?;
        }
        self.action = None;
        self.apply_patch_outcome(button, object)
    }

    /// 补丁里的展现层字段：二维码、消息正文与图片。
    pub(crate) fn apply_patch_view(
        &mut self,
        object: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<(), String> {
        if let Some(qrcode) = object.get("qrcode") {
            let text = qrcode
                .as_str()
                .filter(|text| !text.trim().is_empty())
                .ok_or_else(|| pholix_ui::t!("dialog.err_qr_string").to_owned())?;
            self.qrcode = Some(qr_image(text, self.qrcode_size)?);
        }
        if let Some(message) = object.get("message") {
            let text = message
                .as_str()
                .ok_or_else(|| pholix_ui::t!("dialog.err_message_string").to_owned())?;
            self.message = text.to_owned();
        }
        if let Some(image) = object.get("image") {
            let source = image
                .as_str()
                .ok_or_else(|| pholix_ui::t!("dialog.err_image_string").to_owned())?;
            self.image = dialog_image(source)?;
        }
        Ok(())
    }

    /// 补丁的收尾：错误标记、是否关闭以及关闭时的回调结果。
    pub(crate) fn apply_patch_outcome(
        &mut self,
        button: &DialogButton,
        object: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<bool, String> {
        let invalid = match object.get("errors") {
            Some(errors) => self.apply_errors(errors)?,
            None => false,
        };
        let close = match object.get("close") {
            None => button.close,
            Some(value) => value
                .as_bool()
                .ok_or_else(|| pholix_ui::t!("dialog.err_close_bool").to_owned())?,
        };
        if !close || invalid {
            return Ok(false);
        }
        let result = self.result_json(button.id.clone());
        self.close_link(Some(result));
        Ok(true)
    }
    /// 补丁 `values`：先全部校验再写入，写入的输入项清空错误。
    pub(crate) fn apply_values(&mut self, value: &serde_json::Value) -> Result<(), String> {
        let object = value
            .as_object()
            .ok_or_else(|| pholix_ui::t!("dialog.err_values_object").to_owned())?;
        let mut updates = Vec::with_capacity(object.len());
        for (name, value) in object {
            let index = self
                .fields
                .iter()
                .position(|field| field.name == *name)
                .ok_or_else(|| pholix_ui::tf!("dialog.err_unknown_field", ("name", &name)))?;
            let parsed = self.fields[index].parse_patch_value(value)?;
            updates.push((index, parsed));
        }
        for (index, parsed) in updates {
            let field = &mut self.fields[index];
            match parsed {
                DialogPatchValue::Text(text) => field.edit.replace_text(text),
                DialogPatchValue::Select(selected) => field.selected = selected,
                DialogPatchValue::Checked(checked) => field.checked = checked,
            }
            field.error = None;
        }
        Ok(())
    }

    /// 补丁 `inputs`：启用/禁用输入项；未知或重复报错。
    pub(crate) fn apply_input_states(&mut self, value: &serde_json::Value) -> Result<(), String> {
        let items = value
            .as_array()
            .ok_or_else(|| pholix_ui::t!("dialog.err_inputs_array").to_owned())?;
        let mut updates = Vec::with_capacity(items.len());
        let mut seen = std::collections::BTreeSet::new();
        for item in items {
            let object = item
                .as_object()
                .ok_or_else(|| pholix_ui::t!("dialog.err_input_object").to_owned())?;
            let name = object
                .get("name")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| pholix_ui::t!("dialog.err_input_name_missing").to_owned())?;
            let index = self
                .fields
                .iter()
                .position(|field| field.name == name)
                .ok_or_else(|| pholix_ui::tf!("dialog.err_unknown_field", ("name", &name)))?;
            if !seen.insert(name.to_owned()) {
                return Err(pholix_ui::tf!(
                    "dialog.err_input_duplicate",
                    ("name", &name)
                ));
            }
            let enabled = dialog_flag(object, "enabled", self.fields[index].enabled)?;
            updates.push((index, enabled));
        }
        for (index, enabled) in updates {
            self.fields[index].enabled = enabled;
        }
        Ok(())
    }

    /// 补丁 `buttons`：启用/禁用按钮；未知或重复报错。
    pub(crate) fn apply_button_states(&mut self, value: &serde_json::Value) -> Result<(), String> {
        let items = value
            .as_array()
            .ok_or_else(|| pholix_ui::t!("dialog.err_buttons_array").to_owned())?;
        let mut updates = Vec::with_capacity(items.len());
        let mut seen = std::collections::BTreeSet::new();
        for item in items {
            let object = item
                .as_object()
                .ok_or_else(|| pholix_ui::t!("dialog.err_button_item_object").to_owned())?;
            let id = object
                .get("id")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| pholix_ui::t!("dialog.err_button_id_missing").to_owned())?;
            let index = self
                .buttons
                .iter()
                .position(|button| button.id == id)
                .ok_or_else(|| pholix_ui::tf!("dialog.err_unknown_button", ("id", &id)))?;
            if !seen.insert(id.to_owned()) {
                return Err(pholix_ui::tf!("dialog.err_button_duplicate", ("id", &id)));
            }
            let enabled = dialog_flag(object, "enabled", self.buttons[index].enabled)?;
            updates.push((index, enabled));
        }
        for (index, enabled) in updates {
            self.buttons[index].enabled = enabled;
        }
        Ok(())
    }

    /// 补丁 `errors`：写入输入项错误并聚焦第一个启用项；返回是否仍有错误。
    pub(crate) fn apply_errors(&mut self, value: &serde_json::Value) -> Result<bool, String> {
        let object = value
            .as_object()
            .ok_or_else(|| pholix_ui::t!("dialog.err_errors_object").to_owned())?;
        let mut updates = Vec::with_capacity(object.len());
        let mut first = None;
        let mut invalid = false;
        for (name, value) in object {
            let index = self
                .fields
                .iter()
                .position(|field| field.name == *name)
                .ok_or_else(|| pholix_ui::tf!("dialog.err_unknown_field", ("name", &name)))?;
            let message = match value {
                serde_json::Value::Null => None,
                serde_json::Value::String(text) if text.is_empty() => None,
                serde_json::Value::String(text) => Some(text.clone()),
                _ => {
                    return Err(pholix_ui::tf!("dialog.err_error_string", ("name", &name)));
                }
            };
            if message.is_some() {
                invalid = true;
                if self.fields[index].enabled && first.is_none() {
                    first = Some(index);
                }
            }
            updates.push((index, message));
        }
        for (index, message) in updates {
            self.fields[index].error = message;
        }
        if let Some(index) = first {
            self.cursor = index;
        }
        Ok(invalid)
    }

    /// ←→ 在聚焦的下拉/多选上移动选项；回调处理中禁用。
    pub(crate) fn cycle_focused(&mut self, delta: isize) -> bool {
        if self.busy() {
            return false;
        }
        let index = self.cursor;
        self.fields
            .get_mut(index)
            .is_some_and(|field| field.cycle(delta))
    }

    pub(crate) fn result_json(&self, button: String) -> String {
        let mut values = serde_json::Map::new();
        for field in &self.fields {
            values.insert(field.name.clone(), field.value_json());
        }
        let mut result = serde_json::Map::new();
        result.insert("button".to_owned(), serde_json::Value::String(button));
        result.insert("values".to_owned(), serde_json::Value::Object(values));
        serde_json::Value::Object(result).to_string()
    }

    /// 嵌入根状态（`AppState`）时使用：输入事件按 `access` 投影到本对话框。
    pub(crate) fn view_in<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        access: fn(&mut S) -> Option<&mut Self>,
    ) -> El {
        let pal = theme.tv();
        let mut body = self.view_header(col().key("dialog").gap(8.0), theme);
        for (index, field) in self.fields.iter().enumerate() {
            body = self.view_field::<S>(body, index, field, theme, access);
        }
        for (index, button) in self.buttons.iter().enumerate() {
            body = body.child(dialog_button_row(self, index, button, theme));
        }
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(pholix_ui::t!("dialog.help"))
                    .key("dialog-help")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            );
        }
        pholix_ui::page(&self.title, theme, body)
    }

    /// 顶部：消息正文、复制入口、二维码、图片与错误行。
    pub(crate) fn view_header(&self, mut body: El, theme: &pholix_ui::Theme) -> El {
        let pal = theme.tv();
        if !self.message.is_empty() {
            body = body.child(
                text(self.message.clone())
                    .key("dialog-message")
                    .font(pholix_ui::tv::caption_style())
                    .color(pal.ink),
            );
        }
        if self.copyable && !self.message.is_empty() {
            body = body.child(pholix_ui::tap_row(
                pholix_ui::t!("dialog.copy"),
                false,
                "dialog-copy".to_owned(),
                theme,
                pholix_ui::Tap::DialogCopy,
            ));
        }
        if let Some(qrcode) = &self.qrcode {
            body = body.child(
                el().key("dialog-qrcode").w(220.0).h(220.0).center().child(
                    el().w_full()
                        .h_full()
                        .pixels_fit(qrcode.pixels(), rune::SurfaceFit::Fit),
                ),
            );
        }
        if let Some(image) = &self.image {
            body = body.child(
                el().key("dialog-image")
                    .w_full()
                    .h(220.0)
                    .radius(pholix_ui::tv::RADIUS_CARD)
                    .pixels_fit(image.pixels(), rune::SurfaceFit::Fit),
            );
        }
        if let Some(error) = &self.error {
            body = body.child(
                text(error.clone())
                    .key("dialog-error")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.danger),
            );
        }
        body
    }

    /// 一个字段：多选与单选是行，其余是输入框；错误行跟随其后。
    pub(crate) fn view_field<S: 'static>(
        &self,
        mut body: El,
        index: usize,
        field: &DialogField,
        theme: &pholix_ui::Theme,
        access: fn(&mut S) -> Option<&mut Self>,
    ) -> El {
        let label = dialog_field_label(field);
        if field.kind == DialogKind::MultiSelect {
            body = body.child(pholix_ui::tap_row(
                &pholix_ui::tf!(
                    "dialog.field_value",
                    ("label", &label),
                    ("value", &dialog_multiselect_text(field))
                ),
                self.cursor == index,
                format!("dialog-field-{index}"),
                theme,
                pholix_ui::Tap::DialogField(index),
            ));
            return dialog_field_error(body, field, index, theme);
        }
        if field.kind == DialogKind::Select {
            body = body.child(pholix_ui::tap_row(
                &pholix_ui::tf!(
                    "dialog.field_value",
                    ("label", &label),
                    (
                        "value",
                        &field
                            .options
                            .get(field.selected)
                            .map_or("", |(_, label)| label)
                    )
                ),
                self.cursor == index,
                format!("dialog-field-{index}"),
                theme,
                pholix_ui::Tap::DialogField(index),
            ));
            return dialog_field_error(body, field, index, theme);
        }
        let pal = theme.tv();
        body = body.child(
            text(label)
                .key(format!("dialog-label-{index}"))
                .font(pholix_ui::tv::badge_style())
                .color(pal.ink_muted),
        );
        let input = text_input(&field.edit, pholix_ui::tv::caption_style().lh(24.0))
            .key(format!("dialog-field-{index}"))
            .w_full()
            .disabled(self.busy())
            .color(pal.ink)
            .on_edit_opt(move |root: &mut S| {
                access(root).map(|state| &mut state.fields[index].edit)
            })
            .on_input_key(move |root: &mut S, event: &KeyEvent, _tx: &mut Tx| {
                let Some(state) = access(root) else {
                    return false;
                };
                match event.key {
                    Key::Down => state.move_focus(1),
                    Key::Up => state.move_focus(-1),
                    Key::Enter => state.activate(),
                    _ => false,
                }
            })
            .on_submit(move |root: &mut S, _tx: &mut Tx| {
                if let Some(state) = access(root) {
                    state.activate();
                }
            });
        body = body.child(pholix_ui::field_box(input, theme));
        dialog_field_error(body, field, index, theme)
    }
}
