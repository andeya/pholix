//! CatVod 弹窗的数据形状：字段、按钮、校验与图片资源。
//!
//! 从 `app.rs` 拆出；对 `app` 内其它子模块经 `app.rs` 再导出可见。

use super::*;

/// 插件对话框的输入类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DialogKind {
    Text,
    TextArea,
    Password,
    Number,
    Select,
    /// 多选：←→ 移动当前选项，Enter 勾选/取消；提交为字符串数组。
    MultiSelect,
}

/// 对话框里的一个输入项。
#[derive(Debug)]
pub(crate) struct DialogField {
    pub(crate) name: String,
    pub(crate) label: String,
    pub(crate) kind: DialogKind,
    pub(crate) edit: TextEdit,
    pub(crate) options: Vec<(String, String)>,
    /// `Select` 的当前值下标；`MultiSelect` 的当前高亮项。
    pub(crate) selected: usize,
    /// `MultiSelect` 的勾选状态，与 `options` 等长。
    pub(crate) checked: Vec<bool>,
    pub(crate) required: bool,
    /// 文本按码点、多选按项数；`0`/`usize::MAX` 表示不限。
    pub(crate) min: usize,
    pub(crate) max: usize,
    pub(crate) enabled: bool,
    /// 插件回调补丁写入的错误（TV `errors`）；空表示无错。
    pub(crate) error: Option<String>,
}

/// 补丁 `values` 解析后的新值。
pub(crate) enum DialogPatchValue {
    Text(String),
    Select(usize),
    Checked(Vec<bool>),
}

/// 对话框按钮。
#[derive(Debug, Clone)]
pub(crate) struct DialogButton {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) enabled: bool,
    /// 回调返回后是否关闭对话框（TV `button.close`，缺省 `true`）。
    pub(crate) close: bool,
    /// 点击前校验的输入项名单；`None` 表示全部启用输入项（TV 缺省）。
    pub(crate) validate: Option<Vec<String>>,
    /// 缺省「取消」按钮：直接以 `null` 结束，不校验也不回调（TV 负按钮）。
    pub(crate) dismiss: bool,
}

/// 回调式对话框的会话端。
pub(crate) struct DialogSessionState {
    pub(crate) commands: std::sync::mpsc::Sender<DialogCommand>,
    pub(crate) outcomes: std::sync::mpsc::Receiver<DialogOutcome>,
}

/// 对话框与插件线程的连接方式。
pub(crate) enum DialogLink {
    /// 无回调：提交后把结果直接发回插件线程（`None` 为取消）。
    Reply(std::sync::mpsc::Sender<Option<String>>),
    /// 回调式：按钮事件交给插件回调，补丁回写界面。
    Session(DialogSessionState),
}

/// `poll_session` 的进展。
pub(crate) enum DialogPoll {
    /// 没有新回执。
    Idle,
    /// 收到补丁并已应用，界面需要重绘。
    Updated,
    /// 对话框已关闭，恢复来源页面。
    Closed,
}

/// 插件 `host.dialog` 的界面状态；按钮提交后把 JSON 送回插件线程。
pub(crate) struct DialogState {
    pub(crate) title: String,
    pub(crate) message: String,
    /// 顶层的 base64 图片（TV `dialog.image`）；空表示不显示。
    pub(crate) image: Option<rune::Image>,
    /// 顶层的二维码内容（TV `dialog.qrcode`）；空表示不显示。
    pub(crate) qrcode: Option<rune::Image>,
    /// 二维码尺寸（TV `dialog.qrcodeSize`），补丁更新二维码时沿用。
    pub(crate) qrcode_size: u32,
    /// 消息是否附带「复制」按钮（TV `dialog.copyable`）。
    pub(crate) copyable: bool,
    pub(crate) fields: Vec<DialogField>,
    pub(crate) buttons: Vec<DialogButton>,
    pub(crate) cursor: usize,
    pub(crate) previous: Screen,
    pub(crate) cancelable: bool,
    pub(crate) error: Option<String>,
    /// `None` 表示对话框已结束（等待 UI 收起）。
    pub(crate) link: Option<DialogLink>,
    /// 正在等待插件回调的按钮下标（TV `action != null`）；期间禁用输入与按钮。
    pub(crate) action: Option<usize>,
}

/// TV `dialog.qrcodeSize`：整数 1..=220，缺省 220。
pub(crate) fn dialog_qr_size(
    object: &serde_json::Map<String, serde_json::Value>,
) -> Result<u32, String> {
    let Some(value) = object.get("qrcodeSize") else {
        return Ok(220);
    };
    let size = value
        .as_f64()
        .filter(|size| size.fract() == 0.0 && (1.0..=220.0).contains(size))
        .ok_or_else(|| pholix_ui::t!("dialog.err_qr_size").to_owned())?;
    Ok(size as u32)
}

/// 生成白底黑码位图；码位按 2x 像素渲染，避免高密度屏幕发虚。
pub(crate) fn qr_image(text: &str, size: u32) -> Result<rune::Image, String> {
    use qrcodegen::{QrCode, QrCodeEcc};
    let code = QrCode::encode_text(text, QrCodeEcc::Medium)
        .map_err(|_| pholix_ui::t!("dialog.err_qr_too_long").to_owned())?;
    let cache = rune::ImageCache::new(Arc::new(|| {}));
    const QUIET: u32 = 4;
    let modules = code.size() as u32 + QUIET * 2;
    let scale = (size * 2 / modules).max(1);
    let pixels = modules * scale;
    let mut rgba = vec![255_u8; (pixels * pixels * 4) as usize];
    for y in 0..code.size() as u32 {
        for x in 0..code.size() as u32 {
            if !code.get_module(x as i32, y as i32) {
                continue;
            }
            let start_x = (x + QUIET) * scale;
            let start_y = (y + QUIET) * scale;
            for py in start_y..start_y + scale {
                for px in start_x..start_x + scale {
                    let offset = ((py * pixels + px) * 4) as usize;
                    rgba[offset..offset + 4].copy_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
    }
    Ok(cache.rgba(pixels, pixels, rgba))
}

/// TV `dialog.image`：空串清空图片，否则必须是 base64 图片 data URI。
pub(crate) fn dialog_image(source: &str) -> Result<Option<rune::Image>, String> {
    if source.is_empty() {
        return Ok(None);
    }
    if !source.starts_with("data:image/") {
        return Err(pholix_ui::t!("dialog.err_image_uri").to_owned());
    }
    let bytes = decode_data_uri(source)
        .ok_or_else(|| pholix_ui::t!("dialog.err_image_decode").to_owned())?;
    Ok(Some(
        rune::ImageCache::new(Arc::new(|| {})).load(&bytes[..]),
    ))
}

/// 字段标题；停用时标注出来而不是隐藏。
pub(crate) fn dialog_field_label(field: &DialogField) -> String {
    if field.enabled {
        return field.label.clone();
    }
    pholix_ui::tf!("dialog.disabled", ("label", &field.label))
}

/// 多选项的一行文本：勾选位图 + 当前聚焦项的前缀。
pub(crate) fn dialog_multiselect_text(field: &DialogField) -> String {
    field
        .options
        .iter()
        .zip(&field.checked)
        .enumerate()
        .map(|(option, ((_, label), checked))| {
            let mark = if *checked { "☑" } else { "☐" };
            if option == field.selected {
                format!("▸{mark}{label}")
            } else {
                format!("{mark}{label}")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// 字段的校验错误行；没有错误就原样返回。
pub(crate) fn dialog_field_error(
    body: El,
    field: &DialogField,
    index: usize,
    theme: &pholix_ui::Theme,
) -> El {
    let Some(error) = field.error.as_deref().filter(|error| !error.is_empty()) else {
        return body;
    };
    body.child(
        text(error.to_owned())
            .key(format!("dialog-field-error-{index}"))
            .font(type_::LABEL)
            .color(tok::theme(theme.is_dark()).indicator),
    )
}

/// 一个按钮行：执行中显示「处理中」，停用则标注。
pub(crate) fn dialog_button_row(
    dialog: &DialogState,
    index: usize,
    button: &DialogButton,
    theme: &pholix_ui::Theme,
) -> El {
    let label = if dialog.action == Some(index) {
        pholix_ui::t!("dialog.processing").to_owned()
    } else if button.enabled {
        button.label.clone()
    } else {
        pholix_ui::tf!("dialog.disabled", ("label", &button.label))
    };
    pholix_ui::tap_row(
        &label,
        dialog.cursor == dialog.fields.len() + index,
        format!("dialog-button-{index}"),
        theme,
        pholix_ui::Tap::DialogButton(index),
    )
}
/// 一个输入字段：名称唯一、类型合法、边界与初值可解析。
pub(crate) fn dialog_field(
    input: &serde_json::Value,
    names: &mut std::collections::BTreeSet<String>,
) -> Result<DialogField, String> {
    let item = input
        .as_object()
        .ok_or_else(|| pholix_ui::t!("dialog.err_field_object").to_owned())?;
    let name = item
        .get("name")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if name.is_empty() || !names.insert(name.clone()) {
        return Err(pholix_ui::t!("dialog.err_field_name").to_owned());
    }
    let label = item
        .get("label")
        .and_then(serde_json::Value::as_str)
        .unwrap_or(&name)
        .to_owned();
    let kind = dialog_field_kind(item)?;
    let (min_key, max_key) = if kind == DialogKind::MultiSelect {
        ("minItems", "maxItems")
    } else {
        ("minLength", "maxLength")
    };
    let min = dialog_limit(item, min_key, 0)?;
    let max = dialog_limit(item, max_key, usize::MAX)?;
    if max < min {
        return Err(pholix_ui::tf!("dialog.err_field_bounds", ("name", &name)));
    }
    let options = dialog_field_options(item, kind, &name)?;
    let (selected, checked) = dialog_field_selection(item, kind, &options)?;
    let initial = item.get("value").cloned().unwrap_or_default();
    let initial = initial.as_str().unwrap_or_default();
    let edit = match kind {
        DialogKind::Password => TextEdit::new(initial).secure(),
        _ => TextEdit::new(initial),
    };
    Ok(DialogField {
        name,
        label,
        kind,
        edit,
        options,
        selected,
        checked,
        required: dialog_flag(item, "required", false)?,
        min,
        max,
        enabled: dialog_flag(item, "enabled", true)?,
        error: None,
    })
}

/// 字段类型；未知类型直接报错，不做降级猜测。
pub(crate) fn dialog_field_kind(
    item: &serde_json::Map<String, serde_json::Value>,
) -> Result<DialogKind, String> {
    let name = item
        .get("type")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("text");
    match name {
        "text" => Ok(DialogKind::Text),
        "textarea" => Ok(DialogKind::TextArea),
        "password" => Ok(DialogKind::Password),
        "number" | "phone" => Ok(DialogKind::Number),
        "select" => Ok(DialogKind::Select),
        "multiselect" => Ok(DialogKind::MultiSelect),
        other => Err(pholix_ui::tf!("dialog.err_field_kind", ("kind", &other))),
    }
}

/// `select`/`multiselect` 的可选值；其它类型没有选项。
pub(crate) fn dialog_field_options(
    item: &serde_json::Map<String, serde_json::Value>,
    kind: DialogKind,
    name: &str,
) -> Result<Vec<(String, String)>, String> {
    if !matches!(kind, DialogKind::Select | DialogKind::MultiSelect) {
        return Ok(Vec::new());
    }
    let items = item
        .get("options")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| pholix_ui::tf!("dialog.err_field_options_missing", ("name", &name)))?;
    if items.is_empty() {
        return Err(pholix_ui::t!("dialog.err_options_empty").to_owned());
    }
    let mut values = std::collections::BTreeSet::new();
    let mut options = Vec::with_capacity(items.len());
    for option in items {
        let value = option
            .get("value")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| pholix_ui::t!("dialog.err_option_value_missing").to_owned())?;
        if !values.insert(value) {
            return Err(pholix_ui::tf!(
                "dialog.err_option_value_duplicate",
                ("value", &value)
            ));
        }
        let label = option
            .get("label")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(value);
        if label.is_empty() {
            return Err(pholix_ui::t!("dialog.err_option_label_empty").to_owned());
        }
        options.push((value.to_owned(), label.to_owned()));
    }
    Ok(options)
}

/// 初值对应的选中项；多选返回勾选位图，单选返回下标。
pub(crate) fn dialog_field_selection(
    item: &serde_json::Map<String, serde_json::Value>,
    kind: DialogKind,
    options: &[(String, String)],
) -> Result<(usize, Vec<bool>), String> {
    let initial = item.get("value").cloned().unwrap_or_default();
    let checked = vec![false; options.len()];
    if kind == DialogKind::MultiSelect {
        return Ok((0, dialog_multiselect(&initial, options)?));
    }
    let initial = match &initial {
        serde_json::Value::Null => "",
        serde_json::Value::String(value) => value.as_str(),
        _ => return Err(pholix_ui::t!("dialog.err_value_string").to_owned()),
    };
    let index = options.iter().position(|(value, _)| value == initial);
    if index.is_none() && !initial.is_empty() && !options.is_empty() {
        return Err(pholix_ui::tf!(
            "dialog.err_unknown_option",
            ("value", &initial)
        ));
    }
    Ok((index.unwrap_or(0), checked))
}

/// 多选初值：必须是字符串数组，每项都对应已有选项且不重复。
pub(crate) fn dialog_multiselect(
    initial: &serde_json::Value,
    options: &[(String, String)],
) -> Result<Vec<bool>, String> {
    let mut checked = vec![false; options.len()];
    let values = match initial {
        serde_json::Value::Null => &[][..],
        serde_json::Value::Array(values) => values.as_slice(),
        _ => return Err(pholix_ui::t!("dialog.err_multiselect_array").to_owned()),
    };
    for value in values {
        let value = value
            .as_str()
            .ok_or_else(|| pholix_ui::t!("dialog.err_multiselect_array").to_owned())?;
        let index = options
            .iter()
            .position(|(option, _)| option == value)
            .ok_or_else(|| pholix_ui::tf!("dialog.err_unknown_value", ("value", &value)))?;
        if checked[index] {
            return Err(pholix_ui::tf!(
                "dialog.err_duplicate_value",
                ("value", &value)
            ));
        }
        checked[index] = true;
    }
    Ok(checked)
}

/// 一个按钮：id/label 必须非空且唯一，`close: false` 仅限回调对话框。
pub(crate) fn dialog_button(
    item: &serde_json::Value,
    callback: bool,
    names: &std::collections::BTreeSet<String>,
    ids: &mut std::collections::BTreeSet<String>,
) -> Result<DialogButton, String> {
    let item = item
        .as_object()
        .ok_or_else(|| pholix_ui::t!("dialog.err_button_object").to_owned())?;
    let id = item
        .get("id")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let label = item
        .get("label")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if id.is_empty() || label.is_empty() || !ids.insert(id.clone()) {
        return Err(pholix_ui::t!("dialog.err_button_id_label").to_owned());
    }
    let close = dialog_flag(item, "close", true)?;
    if !close && !callback {
        return Err(pholix_ui::t!("dialog.err_button_close").to_owned());
    }
    Ok(DialogButton {
        id,
        label,
        enabled: dialog_flag(item, "enabled", true)?,
        close,
        validate: dialog_validate(item, names)?,
        dismiss: false,
    })
}

/// 按钮的 `validate`：只允许引用已声明的字段名。
pub(crate) fn dialog_validate(
    item: &serde_json::Map<String, serde_json::Value>,
    names: &std::collections::BTreeSet<String>,
) -> Result<Option<Vec<String>>, String> {
    let Some(value) = item.get("validate") else {
        return Ok(None);
    };
    let entries = value
        .as_array()
        .ok_or_else(|| pholix_ui::t!("dialog.err_button_validate").to_owned())?;
    let mut list = Vec::with_capacity(entries.len());
    for entry in entries {
        let name = entry
            .as_str()
            .ok_or_else(|| pholix_ui::t!("dialog.err_button_validate").to_owned())?;
        if !names.contains(name) {
            return Err(pholix_ui::tf!(
                "dialog.err_button_validate_unknown",
                ("name", &name)
            ));
        }
        list.push(name.to_owned());
    }
    Ok(Some(list))
}

/// 缺省按钮：确定 + 取消（取消同时收起对话框）。
pub(crate) fn default_dialog_buttons() -> Vec<DialogButton> {
    vec![
        DialogButton {
            id: "ok".to_owned(),
            label: pholix_ui::t!("dialog.confirm").to_owned(),
            enabled: true,
            close: true,
            validate: None,
            dismiss: false,
        },
        DialogButton {
            id: "cancel".to_owned(),
            label: pholix_ui::t!("dialog.cancel").to_owned(),
            enabled: true,
            close: true,
            validate: None,
            dismiss: true,
        },
    ]
}

/// 对话框布尔字段：缺省取 `fallback`，非布尔值报错。
pub(crate) fn dialog_flag(
    object: &serde_json::Map<String, serde_json::Value>,
    name: &str,
    fallback: bool,
) -> Result<bool, String> {
    match object.get(name) {
        None | Some(serde_json::Value::Null) => Ok(fallback),
        Some(serde_json::Value::Bool(value)) => Ok(*value),
        Some(_) => Err(pholix_ui::tf!("dialog.err_flag", ("name", &name))),
    }
}

/// 对话框长度上限：缺省取 `fallback`，必须是 >= 0 的整数。
pub(crate) fn dialog_limit(
    object: &serde_json::Map<String, serde_json::Value>,
    name: &str,
    fallback: usize,
) -> Result<usize, String> {
    match object.get(name) {
        None => Ok(fallback),
        Some(value) => value
            .as_u64()
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| pholix_ui::tf!("dialog.err_limit", ("name", &name))),
    }
}
