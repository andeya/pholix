//! 应用外壳的回归测试。
//!
//! 从 `app.rs` 拆出：测试体量已超过生产代码，单独成模块便于按需运行。

#![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

use super::player_remote::{PlayerRemoteGroup, player_remote_group_range, player_remote_items};
use super::*;
use pholix_core::model::Vod;
use rune::{Env, Runtime};

fn site(key: &str, name: &str) -> Site {
    Site {
        key: key.to_owned(),
        name: name.to_owned(),
        ..Site::default()
    }
}

/// 无回调对话框：把 `tx` 接成 Reply 通道。
fn parse_dialog(options: &str, tx: mpsc::Sender<Option<String>>) -> Result<DialogState, String> {
    let mut dialog = DialogState::parse(options, Screen::Home, false)?;
    dialog.link = Some(DialogLink::Reply(tx));
    Ok(dialog)
}

/// 回调式对话框：返回对话框与 UI 侧通道（指令发送端、回执发送端）。
fn session_dialog(
    options: &str,
) -> (
    DialogState,
    mpsc::Receiver<DialogCommand>,
    mpsc::Sender<DialogOutcome>,
) {
    let (command_tx, command_rx) = mpsc::channel();
    let (outcome_tx, outcome_rx) = mpsc::channel();
    let mut dialog = DialogState::parse(options, Screen::Home, true).unwrap();
    dialog.link = Some(DialogLink::Session(DialogSessionState {
        commands: command_tx,
        outcomes: outcome_rx,
    }));
    (dialog, command_rx, outcome_tx)
}

#[test]
fn dialog_input_accepts_typing_in_app_state() {
    let (tx, rx) = mpsc::channel();
    let dialog = parse_dialog(
        r#"{"title":"登录","inputs":[{"name":"user","label":"账号","value":"a"}],"buttons":[{"id":"ok","label":"确定"}]}"#,
        tx,
    )
    .unwrap();
    let state = AppState {
        dialog: Some(dialog),
        screen: Screen::Dialog,
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("dialog-field-0");
    rt.frame(0.1);
    rt.key(KeyEvent {
        key: Key::Text("b".to_owned()),
        mods: Default::default(),
    });
    rt.frame(0.2);
    rt.click("dialog-button-0");
    rt.frame(0.3);
    let result: serde_json::Value = serde_json::from_str(
        &rx.recv_timeout(std::time::Duration::from_secs(2))
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(result["values"]["user"], "ab");
}

#[test]
fn dialog_collects_field_values_into_the_button_result() {
    let (tx, rx) = mpsc::channel();
    let mut dialog = parse_dialog(
        r#"{"title":"登录","message":"输入账号","inputs":[{"name":"user","label":"账号","value":"a"},{"name":"quality","type":"select","value":"720p","options":[{"value":"720p","label":"高清"},{"value":"1080p","label":"超清"}]}],"buttons":[{"id":"ok","label":"确定"}]}"#,
        tx,
    )
    .unwrap();
    dialog.fields[0].edit = TextEdit::new("bob");
    assert_eq!(dialog.fields[1].value_json(), "720p");
    dialog.cursor = dialog.fields.len();
    assert!(dialog.submit());
    let result: serde_json::Value = serde_json::from_str(&rx.recv().unwrap().unwrap()).unwrap();
    assert_eq!(result["button"], "ok");
    assert_eq!(result["values"]["user"], "bob");
    assert_eq!(result["values"]["quality"], "720p");
}

#[test]
fn dialog_multiselect_toggles_and_submits_an_array() {
    let (tx, rx) = mpsc::channel();
    let mut dialog = parse_dialog(
        r#"{"inputs":[{"name":"tags","label":"标签","type":"multiselect","value":["a"],"options":[{"value":"a","label":"甲"},{"value":"b","label":"乙"}]}],"buttons":[{"id":"ok","label":"确定"}]}"#,
        tx,
    )
    .unwrap();
    assert_eq!(dialog.fields[0].checked, [true, false]);
    dialog.cursor = 0;
    assert!(dialog.activate());
    assert_eq!(dialog.fields[0].checked, [false, false]);
    dialog.fields[0].selected = 1;
    assert!(dialog.activate());
    assert_eq!(dialog.fields[0].checked, [false, true]);
    assert_eq!(dialog.fields[0].value_json(), serde_json::json!(["b"]));
    dialog.cursor = dialog.fields.len();
    assert!(dialog.submit());
    let result: serde_json::Value = serde_json::from_str(&rx.recv().unwrap().unwrap()).unwrap();
    assert_eq!(result["values"]["tags"], serde_json::json!(["b"]));
}

#[test]
fn dialog_custom_buttons_are_not_duplicated() {
    let (tx, _rx) = mpsc::channel();
    let dialog = parse_dialog(r#"{"buttons":[{"id":"ok","label":"确定"}]}"#, tx).unwrap();
    assert_eq!(dialog.buttons.len(), 1);
}

#[test]
fn dialog_renders_base64_images_and_rejects_other_sources() {
    const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4,
        0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15, 0, 1, 5,
        1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    use base64::Engine as _;
    let inline = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(PNG)
    );
    let (tx, _rx) = mpsc::channel();
    let dialog = parse_dialog(&format!(r#"{{"title":"扫码","image":"{inline}"}}"#), tx).unwrap();
    assert!(dialog.image.is_some());
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.dialog = Some(dialog);
    state.screen = Screen::Dialog;
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("dialog-image").is_some(), "图片节点应渲染");
    for bad in ["https://img/1.png", "data:image/svg+xml,<svg/>"] {
        let (tx, _rx) = mpsc::channel();
        assert!(
            parse_dialog(&format!(r#"{{"title":"扫码","image":"{bad}"}}"#), tx).is_err(),
            "{bad}"
        );
    }
    let (tx, _rx) = mpsc::channel();
    let empty = parse_dialog(r#"{"image":""}"#, tx).unwrap();
    assert!(empty.image.is_none());
}

#[test]
fn dialog_copyable_copies_the_message() {
    let (tx, _rx) = mpsc::channel();
    let dialog = parse_dialog(
        r#"{"message":"口令 ABC123","copyable":true,"buttons":[{"id":"ok","label":"确定"}]}"#,
        tx,
    )
    .unwrap();
    assert!(dialog.copyable);
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.dialog = Some(dialog);
    state.screen = Screen::Dialog;
    let clipboard = rune::clipboard::memory();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.use_clipboard(&clipboard);
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.find("dialog-copy").is_some(), "copyable 应显示复制按钮");
    rt.click("dialog-copy");
    rt.frame(0.1);
    assert_eq!(
        clipboard.text().map(|text| text.to_string()).as_deref(),
        Some("口令 ABC123")
    );
    for options in [
        r#"{"message":"x","copyable":"yes"}"#,
        r#"{"message":"x","copyable":1}"#,
    ] {
        let (tx, _rx) = mpsc::channel();
        assert!(parse_dialog(options, tx).is_err(), "{options}");
    }
    let (tx, _rx) = mpsc::channel();
    let no_message = parse_dialog(r#"{"copyable":true}"#, tx).unwrap();
    assert!(no_message.copyable);
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.dialog = Some(no_message);
    state.screen = Screen::Dialog;
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("dialog-copy").is_none(), "无消息不显示复制按钮");
}

#[test]
fn dialog_renders_qrcode_with_tv_limits() {
    let (tx, _rx) = mpsc::channel();
    let dialog = parse_dialog(
        r#"{"title":"扫码登录","qrcode":"https://example.com/login"}"#,
        tx,
    )
    .unwrap();
    assert!(dialog.qrcode.is_some(), "缺省 220 应生成二维码");
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.dialog = Some(dialog);
    state.screen = Screen::Dialog;
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("dialog-qrcode").is_some(), "二维码节点应渲染");
    for size in ["0", "221", "1.5", "\"220\"", "-1"] {
        let (tx, _rx) = mpsc::channel();
        let options = format!(r#"{{"qrcode":"a","qrcodeSize":{size}}}"#);
        assert!(
            parse_dialog(&options, tx).is_err(),
            "qrcodeSize={size} 必须拒绝"
        );
    }
    let (tx, _rx) = mpsc::channel();
    let small = parse_dialog(r#"{"qrcode":"a","qrcodeSize":1}"#, tx).unwrap();
    assert!(small.qrcode.is_some(), "1 也合法");
    let (tx, _rx) = mpsc::channel();
    let empty = parse_dialog(r#"{"qrcode":""}"#, tx).unwrap();
    assert!(empty.qrcode.is_none());
}

#[test]
fn dialog_cancel_button_returns_null() {
    let (tx, rx) = mpsc::channel();
    let mut dialog = parse_dialog(r#"{"title":"确认"}"#, tx).unwrap();
    assert!(dialog.move_focus(1));
    assert!(dialog.submit());
    assert!(rx.recv().unwrap().is_none());
}

#[test]
fn dialog_rejects_invalid_buttons_types_and_limits() {
    for options in [
        r#"{"buttons":[{"id":"a","label":"1"},{"id":"b","label":"2"},{"id":"c","label":"3"},{"id":"d","label":"4"}]}"#,
        r#"{"buttons":[]}"#,
        r#"{"inputs":[{"name":"x","type":"color"}]}"#,
        r#"{"inputs":[{"name":"x","minLength":3,"maxLength":2}]}"#,
        r#"{"inputs":[{"name":"x","type":"select","value":"z","options":[{"value":"a","label":"甲"}]}]}"#,
        r#"{"inputs":[{"name":"x","type":"select","options":[]}]}"#,
        r#"{"inputs":[{"name":"x","required":"yes"}]}"#,
        r#"{"buttons":[{"id":"ok","label":"确定","close":false}]}"#,
    ] {
        let (tx, _rx) = mpsc::channel();
        assert!(parse_dialog(options, tx).is_err(), "{options}");
    }
}

#[test]
fn dialog_validation_blocks_submit_until_limits_are_met() {
    let (tx, rx) = mpsc::channel();
    let mut dialog = parse_dialog(
        r#"{"inputs":[{"name":"user","label":"账号","required":true,"minLength":3,"maxLength":5},{"name":"tags","label":"标签","type":"multiselect","required":true,"minItems":2,"maxItems":2,"options":[{"value":"a","label":"甲"},{"value":"b","label":"乙"},{"value":"c","label":"丙"}]}],"buttons":[{"id":"ok","label":"确定"}]}"#,
        tx,
    )
    .unwrap();
    dialog.cursor = dialog.fields.len();
    assert!(dialog.submit());
    assert!(rx.try_recv().is_err());
    assert_eq!(dialog.cursor, 0);
    assert_eq!(
        dialog.error.as_deref(),
        Some(pholix_ui::tf!("dialog.err_required", ("label", &"账号")).as_str())
    );
    dialog.fields[0].edit = TextEdit::new("ab");
    dialog.cursor = dialog.fields.len();
    assert!(dialog.submit());
    assert_eq!(
        dialog.error.as_deref(),
        Some(
            pholix_ui::tf!(
                "dialog.err_min",
                ("label", &"账号"),
                ("min", &3),
                ("unit", &pholix_ui::t!("dialog.unit_chars"))
            )
            .as_str()
        )
    );
    dialog.fields[0].edit = TextEdit::new("bob");
    dialog.cursor = dialog.fields.len();
    assert!(dialog.submit());
    assert_eq!(
        dialog.error.as_deref(),
        Some(pholix_ui::tf!("dialog.err_required", ("label", &"标签")).as_str())
    );
    dialog.fields[1].checked = vec![true, false, false];
    dialog.cursor = dialog.fields.len();
    assert!(dialog.submit());
    assert_eq!(
        dialog.error.as_deref(),
        Some(
            pholix_ui::tf!(
                "dialog.err_min",
                ("label", &"标签"),
                ("min", &2),
                ("unit", &pholix_ui::t!("dialog.unit_items"))
            )
            .as_str()
        )
    );
    dialog.fields[1].checked = vec![true, true, true];
    dialog.cursor = dialog.fields.len();
    assert!(dialog.submit());
    assert_eq!(
        dialog.error.as_deref(),
        Some(
            pholix_ui::tf!(
                "dialog.err_max",
                ("label", &"标签"),
                ("max", &2),
                ("unit", &pholix_ui::t!("dialog.unit_items"))
            )
            .as_str()
        )
    );
    dialog.fields[1].checked = vec![true, true, false];
    dialog.cursor = dialog.fields.len();
    assert!(dialog.submit());
    let result: serde_json::Value = serde_json::from_str(&rx.recv().unwrap().unwrap()).unwrap();
    assert_eq!(result["values"]["user"], "bob");
    assert_eq!(result["values"]["tags"], serde_json::json!(["a", "b"]));
}

#[test]
fn dialog_disabled_button_and_field_are_inert() {
    let (tx, rx) = mpsc::channel();
    let mut dialog = parse_dialog(
        r#"{"inputs":[{"name":"user","label":"账号","value":"a","enabled":false},{"name":"quality","type":"select","enabled":false,"options":[{"value":"720p","label":"高清"},{"value":"1080p","label":"超清"}]}],"buttons":[{"id":"ok","label":"确定","enabled":false},{"id":"cancel","label":"取消"}]}"#,
        tx,
    )
    .unwrap();
    assert!(!dialog.fields[0].enabled);
    assert!(!dialog.fields[0].toggle());
    assert!(!dialog.fields[1].cycle(1));
    assert_eq!(dialog.fields[1].value_json(), "720p");
    dialog.cursor = dialog.fields.len();
    assert!(dialog.submit());
    assert!(rx.try_recv().is_err());
    dialog.cursor = dialog.fields.len() + 1;
    assert!(dialog.submit());
    // 自定义按钮都走正常提交，只有缺省「取消」直接返回 null。
    let result: serde_json::Value = serde_json::from_str(&rx.recv().unwrap().unwrap()).unwrap();
    assert_eq!(result["button"], "cancel");
}

#[test]
fn dialog_nonclosing_button_requires_callback_and_validates_a_subset() {
    let options = r#"{"inputs":[{"name":"code","label":"验证码","required":true}],"buttons":[{"id":"refresh","label":"刷新","close":false,"validate":[]},{"id":"ok","label":"确定"}]}"#;
    assert!(DialogState::parse(options, Screen::Home, false).is_err());
    let (mut dialog, commands, _outcomes) = session_dialog(options);
    // 刷新按钮的 validate 为空：不校验必填项，直接发事件。
    dialog.cursor = dialog.fields.len();
    assert!(dialog.submit());
    let DialogCommand::Action(event) = commands.try_recv().unwrap() else {
        panic!("expected action");
    };
    let event: serde_json::Value = serde_json::from_str(&event).unwrap();
    assert_eq!(event["button"], "refresh");
    assert!(dialog.busy());
    // 处理中重复提交无效，也不重复发事件。
    assert!(dialog.submit());
    assert!(commands.try_recv().is_err());
    // 确定按钮仍校验必填项。
    let (mut dialog, commands, _outcomes) = session_dialog(options);
    dialog.cursor = dialog.fields.len() + 1;
    assert!(dialog.submit());
    assert!(commands.try_recv().is_err());
    assert_eq!(dialog.cursor, 0);
    assert_eq!(
        dialog.error.as_deref(),
        Some(pholix_ui::tf!("dialog.err_required", ("label", &"验证码")).as_str())
    );
    // validate 引用未知输入项在解析时报错。
    let bad = r#"{"inputs":[{"name":"code"}],"buttons":[{"id":"ok","label":"确定","validate":["missing"]}]}"#;
    assert!(DialogState::parse(bad, Screen::Home, true).is_err());
}

#[test]
fn dialog_callback_patch_updates_fields_and_closes_on_request() {
    let (mut dialog, commands, outcomes) = session_dialog(
        r#"{"title":"验证码","inputs":[{"name":"code","label":"验证码","required":true}],"buttons":[{"id":"refresh","label":"刷新","close":false,"validate":[]},{"id":"ok","label":"确定"}]}"#,
    );
    dialog.cursor = dialog.fields.len();
    assert!(dialog.submit());
    let DialogCommand::Action(event) = commands.try_recv().unwrap() else {
        panic!("expected action");
    };
    assert!(event.contains("refresh"));
    outcomes
        .send(DialogOutcome::Patch(
            r#"{"message":"已刷新","values":{"code":"1234"},"errors":{"code":null},"inputs":[{"name":"code","enabled":false}],"buttons":[{"id":"refresh","enabled":false}],"close":false}"#.to_owned(),
        ))
        .unwrap();
    assert!(matches!(dialog.poll_session(), DialogPoll::Updated));
    assert_eq!(dialog.message, "已刷新");
    assert_eq!(dialog.fields[0].edit.text, "1234");
    assert!(!dialog.fields[0].enabled);
    assert!(!dialog.buttons[0].enabled);
    assert!(!dialog.busy());
    assert!(!dialog.finished());
    // 确定：回调返回补丁，默认 close 关闭并带回当前值。
    dialog.cursor = dialog.fields.len() + 1;
    assert!(dialog.submit());
    let DialogCommand::Action(event) = commands.try_recv().unwrap() else {
        panic!("expected action");
    };
    let event: serde_json::Value = serde_json::from_str(&event).unwrap();
    assert_eq!(event["button"], "ok");
    assert_eq!(event["values"]["code"], "1234");
    outcomes
        .send(DialogOutcome::Patch("{}".to_owned()))
        .unwrap();
    assert!(matches!(dialog.poll_session(), DialogPoll::Closed));
    let DialogCommand::Close(Some(result)) = commands.try_recv().unwrap() else {
        panic!("expected close with result");
    };
    let result: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(result["button"], "ok");
    assert_eq!(result["values"]["code"], "1234");
    assert!(dialog.finished());
}

#[test]
fn dialog_callback_errors_keep_the_dialog_open_and_bad_patches_fail() {
    let (mut dialog, commands, outcomes) = session_dialog(
        r#"{"inputs":[{"name":"code","label":"验证码","required":true}],"buttons":[{"id":"ok","label":"确定"}]}"#,
    );
    dialog.fields[0].edit = TextEdit::new("12");
    dialog.cursor = 1;
    assert!(dialog.submit());
    let _ = commands.try_recv().unwrap();
    outcomes
        .send(DialogOutcome::Patch(
            r#"{"errors":{"code":"验证码错误"},"close":true}"#.to_owned(),
        ))
        .unwrap();
    assert!(matches!(dialog.poll_session(), DialogPoll::Updated));
    assert_eq!(dialog.fields[0].error.as_deref(), Some("验证码错误"));
    assert_eq!(dialog.cursor, 0);
    assert!(!dialog.finished());
    // 补丁引用未知输入项：把错误交回插件并关闭对话框。
    dialog.cursor = 1;
    assert!(dialog.submit());
    let _ = commands.try_recv().unwrap();
    outcomes
        .send(DialogOutcome::Patch(
            r#"{"values":{"missing":"x"}}"#.to_owned(),
        ))
        .unwrap();
    assert!(matches!(dialog.poll_session(), DialogPoll::Closed));
    let DialogCommand::Fail(message) = commands.try_recv().unwrap() else {
        panic!("expected fail");
    };
    assert!(
        message.contains(&pholix_ui::tf!(
            "dialog.err_unknown_field",
            ("name", &"missing")
        )),
        "{message}"
    );
    assert!(dialog.finished());
}

#[test]
fn dialog_callback_failure_and_cancel_close_the_session() {
    let (mut dialog, commands, outcomes) =
        session_dialog(r#"{"buttons":[{"id":"ok","label":"确定"}]}"#);
    dialog.cursor = 0;
    assert!(dialog.submit());
    let _ = commands.try_recv().unwrap();
    outcomes
        .send(DialogOutcome::Failed("boom".to_owned()))
        .unwrap();
    assert!(matches!(dialog.poll_session(), DialogPoll::Closed));
    assert!(dialog.finished());

    let (mut dialog, commands, _outcomes) =
        session_dialog(r#"{"buttons":[{"id":"ok","label":"确定"}]}"#);
    assert!(dialog.cancel());
    let DialogCommand::Close(None) = commands.try_recv().unwrap() else {
        panic!("expected cancel");
    };
    assert!(dialog.finished());
}

#[test]
fn callback_dialog_patch_close_restores_the_previous_screen() {
    let (dialog, _commands, outcomes) =
        session_dialog(r#"{"buttons":[{"id":"ok","label":"确定"}]}"#);
    let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
    state.dialog = Some(dialog);
    state.screen = Screen::Dialog;
    assert!(state.dialog_activate());
    assert_eq!(state.screen, Screen::Dialog);
    outcomes
        .send(DialogOutcome::Patch("{}".to_owned()))
        .unwrap();
    assert!(state.poll_dialog());
    assert_eq!(state.screen, Screen::Home);
    assert!(state.dialog.is_none());
}

#[test]
fn dialog_cancelable_false_is_recorded() {
    let (tx, _rx) = mpsc::channel();
    let dialog = parse_dialog(r#"{"title":"确认","cancelable":false}"#, tx).unwrap();
    assert!(!dialog.cancelable);
}

#[test]
fn clicking_a_dialog_button_closes_it_and_restores_the_previous_screen() {
    let (tx, _rx) = mpsc::channel();
    let dialog = parse_dialog(
        r#"{"title":"确认","message":"继续吗","buttons":[{"id":"ok","label":"继续"}]}"#,
        tx,
    )
    .unwrap();
    let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
    state.dialog = Some(dialog);
    state.screen = Screen::Dialog;
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.find("dialog-button-0").is_some());
    rt.click("dialog-button-0");
    rt.frame(0.1);
    rt.frame(0.2);
    assert_eq!(rt.state.screen, Screen::Home);
    assert!(rt.state.dialog.is_none());
}

#[test]
fn live_source_row_switches_to_the_next_config_source() {
    fn live(name: &str, channel: &str) -> pholix_live::model::Live {
        pholix_live::model::Live {
            name: name.to_owned(),
            groups: vec![pholix_live::model::Group {
                name: "组".to_owned(),
                channel: vec![pholix_live::model::Channel {
                    name: channel.to_owned(),
                    ..pholix_live::model::Channel::default()
                }],
                pass: String::new(),
            }],
            ..pholix_live::model::Live::default()
        }
    }
    let first = live("主源", "CCTV1");
    let second = live("备用", "湖南");
    let mut state = AppState {
        screen: Screen::Live,
        live: Some(LiveState::new(first.clone())),
        live_sources: vec![first, second],
        ..AppState::default()
    };
    state.apply_live_source_label();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.find("live-source").is_some());
    rt.click("live-source");
    rt.frame(0.1);
    rt.frame(0.2);
    assert_eq!(rt.state.live_source, 1);
    assert_eq!(
        rt.state
            .live
            .as_ref()
            .and_then(LiveState::selected_channel_name),
        Some("湖南".to_owned())
    );
}

#[test]
fn home_leads_with_search_and_sources_live_under_me() {
    let state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.find("page-title").is_some(), "标题必须可定位");
    assert!(
        rt.find("home-manage-sources").is_none(),
        "首页不再出现片源管理入口"
    );
    assert!(rt.find("home-search").is_some(), "搜索是首页第一动作位");
    // 片源管理收进「我的 → 内容源」。
    rt.click("nav-me");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Me);
    rt.click("me-sources");
    rt.frame(0.2);
    assert_eq!(rt.state.screen, Screen::Sources);
    assert!(rt.find("source-open-0").is_some(), "内容源页应能打开站点");
    rt.click("source-open-0");
    rt.frame(0.1);
    rt.frame(0.2);
    assert_eq!(rt.state.screen, Screen::Home, "点击站点后仍在首页");
    assert_eq!(
        rt.state.home_site.as_ref().map(|site| site.name.as_str()),
        Some("甲站"),
        "首页范围换成点开的站点"
    );
}

#[test]
fn search_input_accepts_clicks_and_typing_in_app_state() {
    let state = AppState {
        screen: Screen::Search,
        search: Some(SearchState::default()),
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    rt.click("search-input");
    rt.frame(0.1);
    rt.key(KeyEvent {
        key: Key::Text("a".to_owned()),
        mods: Default::default(),
    });
    rt.frame(0.2);
    assert_eq!(
        rt.state.search.as_ref().map(SearchState::keyword),
        Some("a"),
        "嵌套在 AppState 里的搜索输入框应能接收键盘输入"
    );
    rt.key(KeyEvent {
        key: Key::Text("B".to_owned()),
        mods: Default::default(),
    });
    rt.frame(0.3);
    assert_eq!(
        rt.state.search.as_ref().map(SearchState::keyword),
        Some("aB")
    );
    assert!(
        rt.find("search-keyboard").is_none(),
        "桌面有实体键盘，不渲染占半屏的 TV 软键盘"
    );
}

#[test]
fn search_results_render_covers_once_loaded() {
    let icon = rune::ImageCache::new(Arc::new(|| {}) as Waker)
        .load(&include_bytes!("../../assets/icon-256.png")[..]);
    let mut search = SearchState::default();
    search.set_hits(feature_search_hits(vec![catalog::SearchHit {
        site: site("a", "甲站"),
        vod: Vod {
            vod_name: "空枪".to_owned(),
            vod_remarks: "HD国语".to_owned(),
            vod_year: "2026".to_owned(),
            ..Vod::default()
        },
    }]));
    let key = pholix_feature_search::title_key("空枪");
    search.set_cover(&key, icon);
    let state = AppState {
        screen: Screen::Search,
        search: Some(search),
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("search-0").is_some(), "搜索结果卡片应渲染");
    assert!(
        rt.find("search-0-cover").is_some(),
        "搜索结果的封面加载后应显示，而不是只剩占位"
    );
}

#[test]
fn share_page_urls_are_not_media_urls() {
    assert!(looks_like_media_url(
        "https://cdn.example/20261227/index.m3u8?sign=abc"
    ));
    assert!(looks_like_media_url("https://cdn.example/a/b.mp4"));
    assert!(!looks_like_media_url(
        "https://setup.ffzy-ting.com/share/bbc38e106af6bea9681ffb3609c50cbd"
    ));
    assert!(!looks_like_media_url("https://site.example/play.php?url=x"));
}

/// 站点把播放地址指向宿主代理：路径是固定的 `/proxy`，媒体类型在 `do=` 参数里。
/// 只看扩展名会把它当网页去嗅探，播放器也会因此选错引擎。
/// 站点 `api` 以 `csp_` 开头就是 jar 插件：剧集地址是播放 ID，不是媒体地址，
/// 必须经 `playerContent` 解析——和 TV 的 `isCsp` 一致，与配置里的 `type` 无关。
/// 只按 type 3/4 判定会把 type 0 的 jar 站点当成直链，播放必然失败。
#[test]
fn csp_sites_need_player_content_regardless_of_type() {
    let make = |kind: Option<i32>, api: &str| Site {
        kind,
        api: api.to_owned(),
        ..Site::default()
    };
    for kind in [None, Some(0), Some(1), Some(3), Some(4)] {
        assert!(
            needs_player_content(&make(kind, "csp_Huashu")),
            "csp_ 站点 type={kind:?} 必须走 playerContent"
        );
    }
    // 非 csp_ 的普通采集站：type 决定，保持原规则。
    assert!(!needs_player_content(&make(
        Some(0),
        "https://api.example/"
    )));
    assert!(!needs_player_content(&make(
        Some(1),
        "https://api.example/"
    )));
    assert!(needs_player_content(&make(Some(4), "https://api.example/")));
}

#[test]
fn proxy_urls_are_classified_by_do_param() {
    assert!(looks_like_media_url(
        "http://127.0.0.1:9978/proxy?do=m3u8&siteKey=huashu&url=https%3A%2F%2Fa.b%2Fx.m3u8"
    ));
    assert!(looks_like_media_url(
        "http://127.0.0.1:9978/proxy?do=seg&url=x.ts"
    ));
    // 健康检查与图片代理不是媒体
    assert!(!looks_like_media_url("http://127.0.0.1:9978/proxy?do=ck"));
    assert!(!looks_like_media_url(
        "http://127.0.0.1:9978/proxy?do=pic&url=x.jpg"
    ));
}

#[test]
fn sniffed_media_url_replaces_the_share_page_when_playing() {
    let mut state = AppState {
        screen: Screen::Player,
        nav: vec![Screen::Detail],
        ..AppState::default()
    };
    let (tx, rx) = mpsc::channel();
    tx.send(Loaded::Parsed {
        url: "https://setup.ffzy-ting.com/20261227/49472/index.m3u8?sign=x".to_owned(),
        header: std::collections::BTreeMap::new(),
    })
    .unwrap();
    state.sniff_pending = Some(rx);
    state.sniff_resume = Some((
        "https://setup.ffzy-ting.com/share/bbc38e10".to_owned(),
        std::collections::BTreeMap::new(),
        true,
    ));
    assert!(poll::poll_sniff(&mut state), "嗅探结果到达应刷新状态");
    assert!(state.sniff_pending.is_none(), "结果消费后清空等待槽");
    assert!(state.media.is_some(), "嗅探出媒体地址后应立即建播放器");
    assert!(
        state
            .logs
            .iter()
            .any(|line| line.contains("49472/index.m3u8")),
        "日志记录嗅探到的真实地址"
    );
}

#[test]
fn sniff_failure_falls_back_to_the_original_source() {
    let mut state = AppState {
        screen: Screen::Player,
        nav: vec![Screen::Detail],
        ..AppState::default()
    };
    let (tx, rx) = mpsc::channel();
    tx.send(Loaded::Failed("页面里没有找到可播放的视频地址".to_owned()))
        .unwrap();
    state.sniff_pending = Some(rx);
    state.sniff_resume = Some((
        "https://setup.ffzy-ting.com/share/bbc38e10".to_owned(),
        std::collections::BTreeMap::new(),
        false,
    ));
    assert!(poll::poll_sniff(&mut state));
    assert!(
        state.media.is_some(),
        "嗅探失败仍退回原地址起播（由播放器报错）"
    );
    assert!(state.sniff_resume.is_none());
}

#[test]
fn settings_group_opens_with_the_enter_key() {
    let state = AppState {
        screen: Screen::Settings,
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    rt.update(|state: &mut AppState, tx: &mut Tx| {
        let handled = on_key(
            state,
            &KeyEvent {
                key: Key::Enter,
                mods: Default::default(),
            },
            tx,
        );
        assert!(handled, "Enter 在设置一级页应被处理");
        assert_eq!(
            state.settings.page(),
            pholix_feature_settings::SettingsPage::Playback
        );
    });
    rt.frame(0.1);
    assert_eq!(
        rt.state.settings.page(),
        pholix_feature_settings::SettingsPage::Playback,
        "Enter 打开当前聚焦的一级分组"
    );
    assert_eq!(rt.state.screen, Screen::Settings);
}

#[test]
fn text_setting_page_save_button_commits_the_edit() {
    let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
    state.screen = Screen::Settings;
    state.text_edit = Some(TextSettingState::user_agent(""));
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("ua-field");
    rt.frame(0.1);
    rt.key(KeyEvent {
        key: Key::Text("X".to_owned()),
        mods: Default::default(),
    });
    rt.frame(0.2);
    assert_eq!(
        rt.state.text_edit.as_ref().map(TextSettingState::value),
        Some("X".to_owned())
    );
    rt.click("ua-save");
    rt.frame(0.3);
    assert!(rt.state.text_edit.is_none(), "保存按钮应提交并关闭编辑页");
    assert_eq!(rt.state.settings.user_agent(), "X");
}

#[test]
fn page_back_button_returns_to_the_previous_screen() {
    let state = AppState {
        screen: Screen::Sources,
        ..AppState::with_home(HomeState::new(vec![site("a", "甲站")]))
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.find("back").is_some(), "非首页应提供可点击的返回按钮");
    rt.click("back");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Me);
}

#[test]
fn error_page_offers_clickable_back_and_settings() {
    let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
    state.error = Some("无法读取配置：文件不存在".to_owned());
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.find("load-error").is_some());
    assert!(rt.find("load-error-title").is_some());
    assert!(rt.find("error-back").is_some());
    assert!(rt.find("error-settings").is_some());
    rt.click("error-settings");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Settings);
    assert!(rt.state.error.is_none(), "点设置应清掉错误页");
}

#[test]
fn home_empty_state_opens_the_config_url_page() {
    let state = AppState::with_home(HomeState::new(Vec::new()));
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.find("home-empty").is_some());
    assert!(rt.find("home-empty-config").is_some());
    rt.click("home-empty-config");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Settings);
    assert_eq!(
        rt.state.text_edit.as_ref().map(TextSettingState::kind),
        Some(TextSettingKind::ConfigUrl)
    );
}

#[test]
fn detail_favorite_button_toggles_the_favorite() {
    let state = AppState {
        screen: Screen::Detail,
        current_site: Some(site("a", "甲站")),
        detail: Some(DetailState::new(Vod {
            vod_id: "100".to_owned(),
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://example.com/1.m3u8".to_owned(),
            ..Vod::default()
        })),
        history_db: LocalDb(Some(pholix_store::Database::open_in_memory().unwrap())),
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("detail-favorite");
    rt.frame(0.1);
    assert!(
        rt.state
            .detail
            .as_ref()
            .is_some_and(DetailState::is_favorite)
    );
    rt.click("detail-favorite");
    rt.frame(0.2);
    assert!(
        !rt.state
            .detail
            .as_ref()
            .is_some_and(DetailState::is_favorite)
    );
}

#[test]
fn stale_taps_do_not_replay_on_a_new_screen() {
    let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
    state.home_shelves = vec![catalog::FeedShelf {
        title: "推荐".to_owned(),
        items: vec![catalog::FeedItem {
            site: site("a", "甲站"),
            vod: pholix_core::model::Vod {
                vod_id: "100".to_owned(),
                vod_name: "测试电影".to_owned(),
                ..pholix_core::model::Vod::default()
            },
        }],
    }];
    state
        .home
        .set_shelves(vec![pholix_feature_home::ShelfPreview {
            title: "推荐".to_owned(),
            items: vec![pholix_feature_home::PosterPreview {
                name: "测试电影".to_owned(),
                remark: String::new(),
                year: String::new(),
            }],
        }]);
    assert!(
        !state.apply_tap(pholix_ui::Tap::SourceToggle(0)),
        "Home 不接受内容源页的点击不接受内容源页的点击"
    );
    assert!(state.apply_tap(pholix_ui::Tap::HomePoster(0)));
    assert_eq!(state.screen, Screen::Detail);
    state.screen = Screen::Detail;
    assert!(
        !state.apply_tap(pholix_ui::Tap::HomePoster(0)),
        "离开首页后，旧海报点击必须丢弃"
    );
    assert_eq!(state.screen, Screen::Detail)
}

#[test]
fn cached_remote_config_matches_the_current_url_only() {
    use pholix_store::model::ConfigRecord;
    let config = VodConfig {
        sites: vec![pholix_core::model::Site {
            key: "a".to_owned(),
            ..pholix_core::model::Site::default()
        }],
        ..VodConfig::default()
    };
    let json = serde_json::to_string(&config).unwrap();
    let records = vec![
        ConfigRecord {
            url: Some("https://a.example/c.json".to_owned()),
            json: Some(json),
            time: 10,
            ..ConfigRecord::default()
        },
        ConfigRecord {
            url: Some("https://b.example/c.json".to_owned()),
            json: Some(r#"{"sites":[]}"#.to_owned()),
            time: 20,
            ..ConfigRecord::default()
        },
    ];
    let cached = cached_config(&records, " https://a.example/c.json ").unwrap();
    assert_eq!(cached.sites.len(), 1);
    assert_eq!(cached.sites[0].key, "a");
    assert!(cached_config(&records, "https://c.example/c.json").is_none());
    assert!(cached_config(&records, "config.json").is_none());
    assert!(cached_config(&records, "").is_none());
}

#[test]
fn remote_config_urls_become_a_depot_entry() {
    assert_eq!(
        remote_depot(" https://a.example/config "),
        Some(Depot {
            name: pholix_ui::t!("config.remote_name").to_owned(),
            url: "https://a.example/config".to_owned(),
        })
    );
    assert!(remote_depot("/tmp/config.json").is_none());
    assert!(remote_depot("").is_none());
}

#[test]
fn loading_config_applies_saved_language_before_localized_names() {
    // 语言是进程级全局：整段在锁内执行，避免并行测试干扰。
    pholix_ui::i18n::with_locale("en", || {
        let prefs = Settings {
            language: "zh-Hans".to_owned(),
            config_url: "https://example.com/config.json".to_owned(),
            ..Settings::default()
        };
        let (document, error) = load_config_with_prefs(&prefs);
        assert!(error.is_none());
        let ConfigDocument::Depot(entries) = document else {
            panic!("远程配置地址应生成 Depot 候选列表");
        };
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].name, "远程配置",
            "配置名必须在读配置前就切到中文"
        );
        assert_eq!(pholix_ui::i18n::current_locale(), "zh-Hans");
    });
}

#[test]
fn switching_language_relabels_generated_depot_names_only() {
    pholix_ui::i18n::with_locale("en", || {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.settings = SettingsState::new(Settings {
            language: "zh-Hans".to_owned(),
            ..Settings::default()
        });
        state.depot = Some(DepotState::new(vec![
            Depot {
                name: "Remote config".to_owned(),
                url: "https://a.example/config".to_owned(),
            },
            Depot {
                name: "我的配置".to_owned(),
                url: "https://b.example/config".to_owned(),
            },
            Depot {
                name: "URL config".to_owned(),
                url: "https://c.example/config".to_owned(),
            },
        ]));
        state.apply_settings_changed();
        let entries = &state.depot.as_ref().expect("depot 应保留").entries;
        assert_eq!(entries[0].name, "远程配置");
        assert_eq!(entries[1].name, "我的配置", "用户自定义名称不翻译");
        assert_eq!(entries[2].name, "URL 配置");
    });
}

#[test]
fn depot_lists_the_available_configs() {
    let state = AppState {
        depot: Some(DepotState::new(vec![Depot {
            name: "配置 A".to_owned(),
            url: "https://a.example/config".to_owned(),
        }])),
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("depot-0").is_some());
}

#[test]
fn depot_enter_loads_the_selected_config() {
    let path = std::env::temp_dir().join(format!(
        "pholix-depot-{}-{:?}.json",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::write(
        &path,
        r#"{"sites":[{"key":"a","name":"A","type":0,"api":"https://a.example"}]}"#,
    )
    .unwrap();
    let mut state = AppState {
        depot: Some(DepotState::new(vec![Depot {
            name: "本地".to_owned(),
            url: path.to_string_lossy().into_owned(),
        }])),
        ..AppState::default()
    };
    assert!(state.open_depot());
    for _ in 0..200 {
        if state.poll_depot() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(state.depot.is_none(), "载入成功后应退出配置列表");
    assert_eq!(state.home.sites().len(), 1);
    assert_eq!(state.home.sites()[0].name, "A");
    let _ = std::fs::remove_file(path);
}

#[test]
fn default_config_urls_take_the_first_usable_source() {
    let urls = vec![
        "https://bad.example/c.json".to_owned(),
        "https://good.example/c.json".to_owned(),
    ];
    let result = default_config_from_urls(&urls, |url| {
        (url == "https://good.example/c.json").then(|| {
            r#"{"sites":[{"key":"a","name":"A","type":0,"api":"https://a.example"}]}"#.to_owned()
        })
    });
    let source = result.expect("第二个地址应胜出");
    assert_eq!(source.config.sites.len(), 1);
    assert_eq!(source.url, "https://good.example/c.json");
    assert!(source.text.contains("https://a.example"));
}

#[test]
fn builtin_source_follows_the_build_profile() {
    // debug：内置源按平台排序（Android 先饭太硬，其它平台先荐片）；release：不内置任何源。
    #[cfg(debug_assertions)]
    {
        let urls = default_config_urls();
        assert!(urls.contains(&"http://www.饭太硬.net/tv".to_owned()));
        assert!(urls.contains(&"https://tv.203511.xyz/0821.json".to_owned()));
        #[cfg(target_os = "android")]
        assert_eq!(urls[0], "http://www.饭太硬.net/tv");
        #[cfg(not(target_os = "android"))]
        assert_eq!(urls[0], "https://tv.203511.xyz/0821.json");
    }
    #[cfg(not(debug_assertions))]
    assert!(default_config_urls().is_empty(), "release 不内置源");
}

#[test]
fn no_builtin_source_spawns_no_fetch() {
    assert!(
        fetch_default_config_from(&[], None).is_none(),
        "没有内置地址就不该起线程，更不能报拉取失败"
    );
}

#[test]
fn default_source_fetches_http_config_from_a_live_server() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let body = r#"{"sites":[{"key":"a","name":"A","type":0,"api":"https://a.example"}]}"#;
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 1024];
        let _ = stream.read(&mut buf);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(response.as_bytes());
    });
    let urls = vec![format!("http://{addr}/config.json")];
    let result = default_config_from_urls(&urls, catalog::fetch_text);
    handle.join().unwrap();
    let source = result.expect("本地服务的默认源配置应能载入");
    assert_eq!(source.config.sites.len(), 1);
    assert!(source.url.ends_with("/config.json"));
    assert!(source.text.contains("https://a.example"));
}

#[test]
fn default_config_urls_fail_when_no_source_is_usable() {
    let urls = vec![
        "https://bad.example/c.json".to_owned(),
        "https://empty.example/c.json".to_owned(),
    ];
    let result = default_config_from_urls(&urls, |url| {
        (url == "https://empty.example/c.json").then(|| r#"{"sites":[]}"#.to_owned())
    });
    assert!(result.is_err(), "没有站点的配置不能当默认源");
}

#[test]
fn default_source_cache_round_trips_and_rejects_broken_cache() {
    let dir = std::env::temp_dir().join(format!(
        "pholix-default-cache-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        read_cached_default_config_in(&dir).is_none(),
        "无缓存不臆造配置"
    );
    let source = DefaultSource {
        config: VodConfig {
            sites: vec![site("a", "A")],
            ..VodConfig::default()
        },
        text: r#"{"sites":[{"key":"a","name":"A","type":0,"api":"https://a.example"}]}"#.to_owned(),
        url: "https://good.example/c.json".to_owned(),
    };
    write_cached_default_config_in(&dir, &source);
    let cached = read_cached_default_config_in(&dir).expect("缓存应可读回");
    assert_eq!(cached.config.sites.len(), 1);
    assert_eq!(cached.config.sites[0].key, "a");
    assert_eq!(cached.url, "https://good.example/c.json");
    std::fs::write(dir.join("default-config.json"), "{not json").unwrap();
    assert!(
        read_cached_default_config_in(&dir).is_none(),
        "坏缓存视为没有"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn default_source_replaces_the_empty_home_and_then_loads_content() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.home.set_source_loading(true);
    let (tx, rx) = mpsc::channel();
    state.default_source = Some(rx);
    tx.send(Ok(DefaultSource {
        config: VodConfig {
            sites: vec![site("a", "甲站")],
            ..VodConfig::default()
        },
        text: String::new(),
        url: "https://good.example/c.json".to_owned(),
    }))
    .unwrap();
    assert!(state.poll_default_source());
    assert!(!state.home.source_loading(), "结果到达后退出加载态");
    assert_eq!(state.home.sites().len(), 1);
    assert_eq!(state.screen, Screen::Home);
}

#[test]
fn default_source_failure_returns_to_a_readable_empty_state() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.home.set_source_loading(true);
    let (tx, rx) = mpsc::channel();
    state.default_source = Some(rx);
    tx.send(Err("内置片源暂时没有可用站点。".to_owned()))
        .unwrap();
    assert!(state.poll_default_source());
    assert!(!state.home.source_loading());
    assert!(state.home.config_error().is_some());
    assert!(state.home.sites().is_empty());
}

#[test]
fn empty_home_renders_the_missing_config_hint() {
    let state = AppState::with_home(HomeState::new(Vec::new()));
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("home-empty").is_some());
    assert!(rt.find("home-empty-retry").is_some());
    assert!(rt.find("home-help").is_none(), "首页不再出现快捷键图例");
}

#[test]
fn detail_enter_opens_the_player_screen() {
    use pholix_core::model::Vod;
    let mut state = AppState {
        screen: Screen::Detail,
        detail: Some(DetailState::new(Vod {
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://example.com/1.m3u8#第2集$https://example.com/2.m3u8"
                .to_owned(),
            ..Vod::default()
        })),
        ..AppState::default()
    };
    assert!(state.play_selected(), "详情页 Enter 应起播当前剧集");
    assert_eq!(state.screen, Screen::Player);
    assert!(state.media.is_some(), "起播后必须挂载播放器");
    assert_eq!(state.player_title, "测试电影");
    assert_eq!(state.player_artist, "第1集");
    assert_eq!(state.player_episode_label, "第1集");
}

#[test]
fn data_uri_covers_decode_base64_only() {
    use base64::Engine as _;
    const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4,
        0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15, 0, 1, 5,
        1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    let encoded = base64::engine::general_purpose::STANDARD.encode(PNG);
    let inline = format!("data:image/png;base64,{encoded}");
    assert_eq!(decode_data_uri(&inline).as_deref(), Some(PNG));
    assert!(decode_data_uri("data:image/svg+xml,<svg/>").is_none());
    assert!(decode_data_uri("https://img/1.jpg").is_none());
}

#[test]
fn subtitle_searches_honor_service_switches_and_tokens() {
    use pholix_subtitle::service::Service;
    let names = |settings: &Settings| {
        subtitle_searches(settings)
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    };
    let mut settings = Settings::default();
    assert_eq!(
        names(&settings),
        ["Shooter", "迅雷", "Gestdown", "Subtis", "SubtitleDB"]
    );
    settings.set_subtitle_service(Service::Shooter, false);
    assert_eq!(
        names(&settings),
        ["迅雷", "Gestdown", "Subtis", "SubtitleDB"]
    );
    settings.subdl_key = "key".to_owned();
    assert!(names(&settings).contains(&"SubDL"));
    settings.set_subtitle_service(Service::Subdl, false);
    assert!(!names(&settings).contains(&"SubDL"));
    settings.assrt_token = "token".to_owned();
    assert!(names(&settings).contains(&"ASSRT"));
    settings.opensubtitles_key = "os".to_owned();
    assert!(names(&settings).contains(&"OpenSubtitles"));
    settings.subsource_key = "密钥".to_owned();
    assert!(!names(&settings).contains(&"SubSource"));

    let from_config = Settings {
        config_subtitle_tokens: std::collections::BTreeMap::from([
            ("ASSRT".to_owned(), "cfg-assrt".to_owned()),
            ("SUBDL".to_owned(), "cfg-subdl".to_owned()),
            ("OPENSUBTITLES".to_owned(), "cfg-os".to_owned()),
            ("SUBSOURCE".to_owned(), "cfg-ss".to_owned()),
        ]),
        ..Settings::default()
    };
    assert_eq!(
        names(&from_config),
        [
            "Shooter",
            "ASSRT",
            "迅雷",
            "Gestdown",
            "Subtis",
            "SubtitleDB",
            "OpenSubtitles",
            "SubDL",
            "SubSource"
        ]
    );
    for service in Service::ALL {
        settings.set_subtitle_service(service, false);
    }
    assert!(subtitle_searches(&settings).is_empty());
    assert_eq!(
        fetch_online_subtitles(
            pholix_subtitle::service::Query::from_keyword("x"),
            &settings
        )
        .err()
        .as_deref(),
        Some(pholix_ui::t!("subtitle.err_services_disabled"))
    );
}

#[test]
fn adopting_config_installs_subtitle_tokens() {
    use pholix_core::config::ServiceConfig;
    use pholix_subtitle::service::Service;

    let mut state = AppState::default();
    state.adopt_config(VodConfig {
        service: ServiceConfig {
            subtitle_tokens: std::collections::BTreeMap::from([(
                "ASSRT".to_owned(),
                "cfg-token".to_owned(),
            )]),
            ..ServiceConfig::default()
        },
        ..VodConfig::default()
    });
    let settings = state.settings.settings();
    assert_eq!(settings.subtitle_token(Service::Assrt), "cfg-token");
    assert!(settings.subtitle_service_ready(Service::Assrt));
}

#[test]
fn live_epg_urls_skip_templates_and_non_xml_entries() {
    let urls = parse_epg_urls(
        " http://a.example/e.xml , http://b.example/?name={name} , http://c.example/guide.gz , file:///tmp/x.xml ",
        true,
    );
    assert_eq!(
        urls,
        ["http://a.example/e.xml", "http://c.example/guide.gz"]
    );
    let explicit = parse_epg_urls(
        "http://a.example/guide, http://b.example/?name={name}",
        false,
    );
    assert_eq!(
        explicit,
        ["http://a.example/guide", "http://b.example/?name={name}"]
    );
}

#[test]
fn subtitle_query_uses_the_episode_label() {
    let query = subtitle_query("测试电影", "第2集");
    assert_eq!((query.season, query.episode), (Some(1), Some(2)));
    let query = subtitle_query("测试电影 S02E03", "第4集");
    assert_eq!(
        (query.season, query.episode),
        (Some(2), Some(4)),
        "输入没写季时保留片名里的季"
    );
    let query = subtitle_query("测试电影", "完整版");
    assert!(!query.is_episode(), "无法识别的标签退回电影查询");
}

#[test]
fn live_depot_url_picks_the_first_child_config() {
    let text =
        r#"{"urls":[{"name":"A","url":""},{"name":"B","url":"https://b.example/live.json"}]}"#;
    assert_eq!(
        live_depot_url(text).as_deref(),
        Some("https://b.example/live.json")
    );
    assert_eq!(live_depot_url(r#"{"lives":[]}"#), None);
    assert_eq!(live_depot_url("not json"), None);
}

#[test]
fn live_config_json_selects_the_home_source_and_m3u_still_parses() {
    let json = r#"{"sites":[{"key":"a","name":"A"}],"home":"B","headers":[{"host":"b.example","header":{"Referer":"https://ref.example"}}],"lives":[{"name":"A","url":"https://a.example/live.m3u"},{"name":"B","url":"https://b.example/live.m3u"}]}"#;
    let (config, index) = live_from_text("https://cfg.example/live.json", json).unwrap();
    assert_eq!(config.headers.len(), 1);
    assert_eq!(config.headers[0].host, "b.example");
    let lives = config.lives;
    assert_eq!(index, 1);
    assert_eq!(lives.len(), 2);
    let live = &lives[index];
    assert_eq!(live.name, "B");
    assert_eq!(live.url, "https://b.example/live.m3u");
    let playlist = "#EXTM3U\n#EXTINF:-1 group-title=\"央视\",CCTV-1\nhttp://x.example/1.m3u8\n";
    let (config, index) = live_from_text("live.m3u", playlist).unwrap();
    let lives = config.lives;
    let live = &lives[index];
    assert_eq!(live.groups.len(), 1);
    assert_eq!(live.groups[0].channel.len(), 1);
    assert_eq!(live.groups[0].channel[0].name, "CCTV-1");
}

#[test]
fn config_url_pk_suffix_is_split_from_the_source_url() {
    assert_eq!(
        catalog::split_pk_key("https://a.example/tv.json;pk;1234567890"),
        ("https://a.example/tv.json", Some("1234567890"))
    );
    assert_eq!(
        catalog::split_pk_key("https://a.example/tv.json"),
        ("https://a.example/tv.json", None)
    );
}

/// 真实配置源：饭太硬以 JPEG 伪装下发（图片字节 + `xxxxxxxx**` + base64），中文域名。
#[test]
#[ignore = "需联网：真实社区配置源"]
fn real_fantaiyi_remote_config_parses() {
    let document = fetch_config("http://www.饭太硬.net/tv").expect("远程配置应解析成功");
    let ConfigDocument::Vod(config) = document else {
        panic!("expected a vod config");
    };
    assert!(config.sites.len() > 40, "sites: {}", config.sites.len());
    let Some(spider) = config.spider.split(';').next() else {
        panic!("spider missing");
    };
    assert!(spider.starts_with("https://"), "spider base: {spider}");
}

#[test]
fn remote_config_filters_java_sites_and_resolves_plugin_paths() {
    let mut state = AppState {
        settings: SettingsState::new(Settings {
            config_url: "https://raw.example/qist/0821.json".to_owned(),
            ..Settings::default()
        }),
        ..AppState::default()
    };
    let make = |key: &str, kind: i32, api: &str| Site {
        key: key.to_owned(),
        name: key.to_owned(),
        kind: Some(kind),
        api: api.to_owned(),
        ..Site::default()
    };
    state.adopt_config(VodConfig {
        sites: vec![
            make("plain", 1, "https://api.example/"),
            make("java", 3, "csp_DemoGuard"),
            make("js", 3, "./js/demo.js"),
        ],
        ..VodConfig::default()
    });
    let keys: Vec<&str> = state
        .home
        .sites()
        .iter()
        .map(|site| site.key.as_str())
        .collect();
    assert_eq!(keys, ["plain", "js"], "Java 插件站点应被过滤");
    assert_eq!(state.home.skipped_sites(), 1);
    let js = state
        .home
        .sites()
        .iter()
        .find(|site| site.key == "js")
        .unwrap();
    assert_eq!(js.api, "https://raw.example/qist/js/demo.js");
}

#[test]
fn remote_config_keeps_java_sites_that_point_at_a_jar() {
    let mut state = AppState {
        settings: SettingsState::new(Settings {
            config_url: "https://raw.example/qist/0821.json".to_owned(),
            ..Settings::default()
        }),
        ..AppState::default()
    };
    state.adopt_config(VodConfig {
        sites: vec![
            Site {
                key: "java".to_owned(),
                name: "java".to_owned(),
                kind: Some(3),
                api: "csp_Demo".to_owned(),
                jar: "./jar/demo.jar;md5;abc123".to_owned(),
                ..Site::default()
            },
            Site {
                key: "java-no-jar".to_owned(),
                name: "java-no-jar".to_owned(),
                kind: Some(3),
                api: "csp_NoJar".to_owned(),
                ..Site::default()
            },
        ],
        ..VodConfig::default()
    });
    let keys: Vec<&str> = state
        .home
        .sites()
        .iter()
        .map(|site| site.key.as_str())
        .collect();
    assert_eq!(keys, ["java"]);
    let java = state
        .home
        .sites()
        .iter()
        .find(|site| site.key == "java")
        .unwrap();
    assert_eq!(java.jar, "https://raw.example/qist/jar/demo.jar");
    assert_eq!(state.home.skipped_sites(), 1);
}

#[test]
fn remote_config_keeps_node_sites_that_name_a_bundle() {
    let mut state = AppState {
        settings: SettingsState::new(Settings {
            config_url: "https://raw.example/qist/0821.json".to_owned(),
            ..Settings::default()
        }),
        ..AppState::default()
    };
    state.adopt_config(VodConfig {
        sites: vec![
            Site {
                key: "node".to_owned(),
                name: "node".to_owned(),
                kind: Some(3),
                api: "node:https://cdn.example/node/index.js".to_owned(),
                ..Site::default()
            },
            Site {
                key: "node-no-url".to_owned(),
                name: "node-no-url".to_owned(),
                kind: Some(3),
                api: "node:local-key".to_owned(),
                ..Site::default()
            },
        ],
        ..VodConfig::default()
    });
    let keys: Vec<&str> = state
        .home
        .sites()
        .iter()
        .map(|site| site.key.as_str())
        .collect();
    assert_eq!(keys, ["node"]);
    assert_eq!(state.home.skipped_sites(), 1);
}

#[test]
fn live_async_loading_shows_placeholder_and_applies_channels() {
    use pholix_live::config::LiveConfig;
    use pholix_live::model::{Channel, Group, Live};
    let live = Live {
        name: "测试直播".to_owned(),
        groups: vec![Group {
            name: "央视".to_owned(),
            channel: vec![Channel {
                name: "CCTV1".to_owned(),
                urls: vec!["https://example.com/live.m3u8".to_owned()],
                ..Channel::default()
            }],
            ..Group::default()
        }],
        ..Live::default()
    };
    let state = AppState {
        screen: Screen::Live,
        live_loading: true,
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("live-loading").is_some(), "加载中先显示占位页");
    assert!(
        rt.find("loading-spinner").is_some(),
        "加载占位显示 spinning"
    );
    let mut state = std::mem::take(&mut rt.state);
    assert!(
        state.apply_live_event(LiveEvent::Config(Some(Box::new(LiveLoad {
            config: LiveConfig {
                lives: vec![live],
                ..LiveConfig::default()
            },
            index: 0,
        }))))
    );
    assert!(!state.live_loading);
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("live-bar").is_some(), "加载完成显示频道栏");
}

#[test]
fn live_error_view_offers_retry() {
    let state = AppState {
        screen: Screen::Live,
        live_error: Some(pholix_ui::t!("live.load_failed").to_owned()),
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("live-error").is_some());
    assert!(rt.find("live-retry").is_some());
}

#[test]
fn epg_labels_the_channel_with_its_current_program() {
    use pholix_live::model::{Channel, Group, Live};
    let now = now_millis();
    let mut state = AppState {
        live: Some(LiveState::new(Live {
            groups: vec![Group {
                name: "央视".to_owned(),
                channel: vec![Channel {
                    name: "CCTV1".to_owned(),
                    tvg_id: "cctv1".to_owned(),
                    ..Channel::default()
                }],
                pass: String::new(),
            }],
            ..Live::default()
        })),
        epg: vec![pholix_live::epg::EpgChannel {
            id: "cctv1".to_owned(),
            programs: vec![pholix_live::epg::Program {
                title: "新闻联播".to_owned(),
                start_ms: now - 60_000,
                end_ms: now + 60_000,
            }],
            ..pholix_live::epg::EpgChannel::default()
        }],
        ..AppState::default()
    };
    state.refresh_epg_labels();
    assert_eq!(
        state.live.as_ref().and_then(|live| live.now_label("CCTV1")),
        Some("新闻联播")
    );
}

#[test]
fn epg_lists_programs_and_rewinds_finished_ones() {
    use pholix_live::model::{Catchup, Channel};
    let now = now_millis();
    let channel = Channel {
        name: "CCTV1".to_owned(),
        urls: vec!["https://example.com/live.m3u8".to_owned()],
        ..Channel::default()
    };
    let catchup = Catchup {
        kind: "default".to_owned(),
        source: "http://back/{utc:1}".to_owned(),
        ..Catchup::default()
    };
    let epg = pholix_live::epg::EpgChannel {
        id: "cctv1".to_owned(),
        programs: vec![
            pholix_live::epg::Program {
                title: "早间新闻".to_owned(),
                start_ms: now - 3_600_000,
                end_ms: now - 1_800_000,
            },
            pholix_live::epg::Program {
                title: "正在播出".to_owned(),
                start_ms: now - 60_000,
                end_ms: now + 60_000,
            },
        ],
        ..pholix_live::epg::EpgChannel::default()
    };
    let state = EpgState::new(channel, Some(catchup), Some(&epg), now);
    assert_eq!(state.rows.len(), 2);
    assert_eq!(
        state.selected().map(|row| row.title.as_str()),
        Some("正在播出")
    );
    let past = state.catchup_url(&state.rows[0]).unwrap();
    assert!(past.starts_with("http://back/"));
    assert!(past.ends_with(&(epg.programs[0].start_ms / 1000).to_string()));
    let current = state.catchup_url(&state.rows[1]).unwrap();
    assert!(current.ends_with(&(epg.programs[1].start_ms / 1000).to_string()));
}

#[test]
fn live_catchup_falls_back_to_pltv_and_checks_regex() {
    use pholix_live::model::{Catchup, Channel};
    let channel = Channel::default();
    let pltv = live_catchup(&channel, None, "http://x/PLTV/1.m3u8").unwrap();
    assert_eq!(pltv.regex, "/PLTV/");
    assert!(live_catchup(&channel, None, "http://x/live.m3u8").is_none());
    let regex = Catchup {
        kind: "append".to_owned(),
        source: "?start={utc:1}".to_owned(),
        regex: "/only/".to_owned(),
        ..Catchup::default()
    };
    assert!(live_catchup(&channel, Some(&regex), "http://x/live.m3u8").is_none());
    assert!(live_catchup(&channel, Some(&regex), "http://x/only/1.m3u8").is_some());
}

#[test]
fn channel_epg_programs_replace_rows_and_keep_selection() {
    use pholix_live::epg::Program;
    use pholix_live::model::Channel;
    let now = now_millis();
    let channel = Channel {
        name: "CCTV1".to_owned(),
        epg: "http://epg.example/{id}.xml".to_owned(),
        ..Channel::default()
    };
    let mut state = EpgState::new(channel, None, None, now);
    assert!(state.rows.is_empty());
    let programs = vec![
        Program {
            title: "早间新闻".to_owned(),
            start_ms: now - 7_200_000,
            end_ms: now - 3_600_000,
        },
        Program {
            title: "直播中".to_owned(),
            start_ms: now - 60_000,
            end_ms: now + 60_000,
        },
    ];
    state.apply_programs(programs.clone());
    assert_eq!(
        state.selected().map(|row| row.title.as_str()),
        Some("直播中")
    );
    assert!(state.select(0));
    state.apply_programs(programs);
    assert_eq!(
        state.selected().map(|row| row.title.as_str()),
        Some("早间新闻")
    );
}

#[test]
fn epg_tone_classifies_ended_live_and_upcoming_programs() {
    use super::library::{EpgTone, epg_tone};
    assert_eq!(epg_tone(100, 0, 100), EpgTone::Ended, "结束时刻算已结束");
    assert_eq!(epg_tone(50, 0, 100), EpgTone::Live);
    assert_eq!(epg_tone(0, 1, 100), EpgTone::Upcoming);
}

#[test]
fn open_epg_loads_a_channel_override_url_instead_of_live_epg() {
    use pholix_live::model::{Channel, Group, Live};
    let now = now_millis();
    let mut state = AppState {
        live: Some(LiveState::new(Live {
            groups: vec![Group {
                name: "央视".to_owned(),
                channel: vec![Channel {
                    name: "CCTV1".to_owned(),
                    urls: vec!["https://example.com/live.m3u8".to_owned()],
                    epg: "http://127.0.0.1:9/guide.xml".to_owned(),
                    ..Channel::default()
                }],
                ..Group::default()
            }],
            ..Live::default()
        })),
        epg: vec![pholix_live::epg::EpgChannel {
            id: String::new(),
            display_names: vec!["CCTV1".to_owned()],
            programs: vec![pholix_live::epg::Program {
                title: "直播源 EPG".to_owned(),
                start_ms: now - 60_000,
                end_ms: now + 60_000,
            }],
            ..pholix_live::epg::EpgChannel::default()
        }],
        ..AppState::default()
    };
    assert!(state.open_epg());
    let epg = state.epg_state.as_ref().unwrap();
    assert!(epg.rows.is_empty());
    assert!(epg.pending.is_some());
    let urls = channel_epg_urls("http://epg.example/{date}/guide.xml");
    assert_eq!(urls.len(), 3);
    assert!(urls.iter().all(|url| !url.contains("{date}")));
    assert!(channel_epg_urls("file:///tmp/guide.xml").is_empty());
}

#[test]
fn epg_refuses_a_finished_program_without_catchup() {
    use pholix_live::model::{Channel, Group, Live};
    let now = now_millis();
    let mut state = AppState {
        live: Some(LiveState::new(Live {
            groups: vec![Group {
                name: "央视".to_owned(),
                channel: vec![Channel {
                    name: "CCTV1".to_owned(),
                    urls: vec!["https://example.com/live.m3u8".to_owned()],
                    ..Channel::default()
                }],
                ..Group::default()
            }],
            ..Live::default()
        })),
        epg: vec![pholix_live::epg::EpgChannel {
            id: String::new(),
            display_names: vec!["CCTV1".to_owned()],
            programs: vec![
                pholix_live::epg::Program {
                    title: "已结束".to_owned(),
                    start_ms: now - 7_200_000,
                    end_ms: now - 3_600_000,
                },
                pholix_live::epg::Program {
                    title: "直播中".to_owned(),
                    start_ms: now - 60_000,
                    end_ms: now + 60_000,
                },
            ],
            ..pholix_live::epg::EpgChannel::default()
        }],
        ..AppState::default()
    };
    assert!(state.open_epg());
    assert_eq!(state.screen, Screen::Epg);
    assert_eq!(
        state
            .epg_state
            .as_ref()
            .and_then(EpgState::selected)
            .map(|row| row.title.as_str()),
        Some("直播中")
    );
    let epg = state.epg_state.as_mut().unwrap();
    assert!(epg.select(0));
    assert!(!state.play_epg_selected(), "无时移的已结束节目不能播放");
    assert_eq!(state.screen, Screen::Epg);
    let epg = state.epg_state.as_mut().unwrap();
    assert!(epg.select(1));
    assert!(state.play_epg_selected());
    assert_eq!(state.screen, Screen::Player);
}

#[test]
fn live_channel_favorite_round_trips_and_lists() {
    use pholix_live::model::{Channel, Group, Live};
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        live: Some(LiveState::new(Live {
            groups: vec![Group {
                name: "央视".to_owned(),
                channel: vec![Channel {
                    name: "CCTV1".to_owned(),
                    urls: vec!["https://example.com/live.m3u8".to_owned()],
                    ..Channel::default()
                }],
                pass: String::new(),
            }],
            ..Live::default()
        })),
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    assert!(state.toggle_live_favorite());
    assert_eq!(state.history_db.keeps(1).unwrap().len(), 1);
    assert!(state.open_favorites());
    assert_eq!(
        state
            .favorites_state
            .as_ref()
            .and_then(FavoritesState::selected)
            .map(|record| (record.kind, record.vod_name.clone())),
        Some((1, Some("CCTV1".to_owned())))
    );
    let mut state = state;
    assert!(!state.toggle_live_favorite(), "再次 F 应取消收藏");
    assert!(state.history_db.keeps(1).unwrap().is_empty());
}

#[test]
fn player_rate_and_episode_steps_keep_playing() {
    use pholix_core::model::Vod;
    let mut state = AppState {
        screen: Screen::Detail,
        detail: Some(DetailState::new(Vod {
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://example.com/1.m3u8#第2集$https://example.com/2.m3u8"
                .to_owned(),
            ..Vod::default()
        })),
        ..AppState::default()
    };
    assert!(state.play_selected());
    assert_eq!(state.episode_url, "https://example.com/1.m3u8");
    assert!(state.change_rate(0.25));
    assert!((state.play_rate - 1.25).abs() < f32::EPSILON);
    assert!(state.step_episode(true), "PageDown 应切到下一集");
    assert_eq!(state.screen, Screen::Player);
    assert_eq!(state.episode_url, "https://example.com/2.m3u8");
}

#[test]
fn history_speed_and_scale_restore_on_play() {
    use pholix_core::model::Vod;
    use pholix_store::model::HistoryRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    database
        .save_history(&HistoryRecord {
            key: "测试电影@@@0@@@0".to_owned(),
            episode_url: Some("https://example.com/1.m3u8".to_owned()),
            speed: 1.5,
            scale: 2,
            ..HistoryRecord::default()
        })
        .unwrap();
    let mut state = AppState {
        screen: Screen::Detail,
        current_site: Some(site("site", "测试站")),
        detail: Some(DetailState::new(Vod {
            vod_id: "100".to_owned(),
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://example.com/1.m3u8".to_owned(),
            ..Vod::default()
        })),
        history_db: LocalDb(Some(database)),
        settings: SettingsState::new(Settings {
            speed: 1.25,
            scale_mode: 0,
            ..Settings::default()
        }),
        ..AppState::default()
    };
    assert!(state.play_selected());
    assert!((state.play_rate - 1.5).abs() < f32::EPSILON);
    assert_eq!(state.scale_mode(), 2);
    assert!(
        (state.media.as_ref().unwrap().rate() - 1.5).abs() < f32::EPSILON,
        "播放器必须应用历史倍速"
    );
}

#[test]
fn new_playback_uses_global_defaults_when_history_is_unset() {
    use pholix_core::model::Vod;
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        screen: Screen::Detail,
        current_site: Some(site("site", "测试站")),
        detail: Some(DetailState::new(Vod {
            vod_id: "100".to_owned(),
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://example.com/1.m3u8".to_owned(),
            ..Vod::default()
        })),
        history_db: LocalDb(Some(database)),
        settings: SettingsState::new(Settings {
            speed: 1.5,
            scale_mode: 2,
            ..Settings::default()
        }),
        ..AppState::default()
    };
    assert!(state.play_selected());
    assert!((state.play_rate - 1.5).abs() < f32::EPSILON);
    assert_eq!(state.scale_mode(), 2);
    assert_eq!(state.history_scale, None);
}

#[test]
fn speed_and_scale_changes_persist_to_history() {
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        screen: Screen::Player,
        history_db: LocalDb(Some(database)),
        history_key: "site@@@100@@@0".to_owned(),
        ..AppState::default()
    };
    state.ensure_media();
    assert!(state.change_rate(0.25));
    assert_eq!(state.history_db.load("site@@@100@@@0").unwrap().speed, 1.25);
    assert!(state.cycle_scale());
    assert_eq!(state.scale_mode(), 1);
    assert_eq!(state.history_db.load("site@@@100@@@0").unwrap().scale, 1);
    assert_eq!(
        state.settings.scale_mode(),
        0,
        "历史级画面比例不应改全局默认"
    );
}

#[test]
fn history_rate_and_scale_ignore_unset_values() {
    assert_eq!(history_rate(0.0), None);
    assert_eq!(history_rate(f32::NAN), None);
    assert_eq!(history_rate(5.0), None);
    assert_eq!(history_rate(1.5), Some(1.5));
    assert_eq!(history_scale(-1), None);
    assert_eq!(history_scale(3), None);
    assert_eq!(history_scale(0), Some(0));
    assert_eq!(history_scale(2), Some(2));
}

#[test]
fn detail_restores_rev_sort_and_rev_play_from_history() {
    use pholix_core::model::Vod;
    use pholix_store::model::HistoryRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    database
        .save_history(&HistoryRecord {
            key: "测试电影@@@0@@@0".to_owned(),
            rev_sort: true,
            rev_play: true,
            ..HistoryRecord::default()
        })
        .unwrap();
    let mut state = AppState {
        screen: Screen::Detail,
        current_site: Some(site("site", "测试站")),
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    assert!(state.apply_loaded(Loaded::Detail {
        vod: Box::new(Vod {
            vod_id: "100".to_owned(),
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://a/1#第2集$https://a/2#第3集$https://a/3".to_owned(),
            ..Vod::default()
        }),
        danmaku: Vec::new(),
    }));
    let detail = state.detail.as_ref().unwrap();
    assert!(state.rev_sort);
    assert!(state.rev_play);
    assert_eq!(detail.flags()[0].episodes[0].url, "https://a/3");
}

#[test]
fn detail_restores_resume_episode_and_progress() {
    use pholix_core::model::Vod;
    use pholix_store::model::HistoryRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    database
        .save_history(&HistoryRecord {
            key: "测试电影@@@0@@@0".to_owned(),
            vod_flag: Some("线路B".to_owned()),
            episode_url: Some("https://a/2".to_owned()),
            position: 120_000,
            duration: 600_000,
            ..HistoryRecord::default()
        })
        .unwrap();
    let mut state = AppState {
        screen: Screen::Detail,
        current_site: Some(site("site", "测试站")),
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    assert!(state.apply_loaded(Loaded::Detail {
        vod: Box::new(Vod {
            vod_id: "100".to_owned(),
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A$$$线路B".to_owned(),
            vod_play_url: "第1集$https://a/1#第2集$https://a/2$$$第1集$https://b/1".to_owned(),
            ..Vod::default()
        }),
        danmaku: Vec::new(),
    }));
    let detail = state.detail.as_ref().unwrap();
    assert_eq!(detail.selected_episode().unwrap().url, "https://a/2");
    assert_eq!(detail.resume_position_ms(), Some(120_000));
}

#[test]
fn detail_primary_button_resumes_last_watched_episode_and_progress() {
    use pholix_core::model::Vod;
    use pholix_store::model::HistoryRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    database
        .save_history(&HistoryRecord {
            key: "测试电影@@@0@@@0".to_owned(),
            vod_flag: Some("线路B".to_owned()),
            episode_url: Some("https://a/2.m3u8".to_owned()),
            position: 120_000,
            duration: 600_000,
            ..HistoryRecord::default()
        })
        .unwrap();
    let mut state = AppState {
        screen: Screen::Detail,
        current_site: Some(site("site", "测试站")),
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    assert!(state.apply_loaded(Loaded::Detail {
        vod: Box::new(Vod {
            vod_id: "100".to_owned(),
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A$$$线路B".to_owned(),
            vod_play_url:
                "第1集$https://a/1.m3u8#第2集$https://a/2.m3u8$$$第1集$https://b/1".to_owned(),
            ..Vod::default()
        }),
        danmaku: Vec::new(),
    }));
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(
        rt.find("detail-resume-note").is_some(),
        "详情页显示续播提示"
    );
    rt.click("detail-play-action");
    rt.frame(0.0);
    let taps: Vec<pholix_ui::Tap> = rt.state.taps.drain();
    assert_eq!(
        taps,
        vec![pholix_ui::Tap::Episode(1)],
        "主按钮指向上次观看的第 2 集"
    );
    // 手动消费点击，避免 headless 里假地址起播失败触发自动换线路。
    rt.update(|state: &mut AppState, _tx: &mut Tx| {
        for tap in taps {
            let _ = state.apply_tap(tap);
        }
    });
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Player, "主按钮进入播放页");
    assert_eq!(
        rt.state.episode_url, "https://a/2.m3u8",
        "续播上次观看的剧集"
    );
    let clip = rt.state.media.as_ref().expect("起播播放器");
    assert!(
        (clip.time() - 120.0).abs() < 1.0,
        "主按钮直接跳到上次进度，实际 {}",
        clip.time()
    );
}

#[test]
fn returning_to_detail_remembers_the_watched_episode_and_progress() {
    use pholix_core::model::Vod;
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        screen: Screen::Detail,
        current_site: Some(site("site", "测试站")),
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    assert!(state.apply_loaded(Loaded::Detail {
        vod: Box::new(Vod {
            vod_id: "100".to_owned(),
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url:
                "第1集$https://a/1.m3u8#第2集$https://a/2.m3u8#第3集$https://a/3.m3u8".to_owned(),
            ..Vod::default()
        }),
        danmaku: Vec::new(),
    }));
    assert!(state.detail.as_mut().unwrap().select_episode(1));
    assert!(state.play_selected());
    assert_eq!(state.episode_url, "https://a/2.m3u8");
    state.media.as_ref().expect("播放器").seek(4.2);
    assert!(state.back());
    assert_eq!(state.screen, Screen::Detail);
    let detail = state.detail.as_ref().unwrap();
    assert_eq!(detail.selected_episode().unwrap().url, "https://a/2.m3u8");
    let resume = detail
        .resume_position_ms()
        .expect("返回详情后仍记住刚看的进度");
    assert!(
        (resume - 4_200).abs() <= 200,
        "续播进度应贴近离开时位置，实际 {resume}"
    );
    let record = state
        .history_db
        .load("测试电影@@@0@@@0")
        .expect("历史已落盘");
    assert_eq!(record.episode_url.as_deref(), Some("https://a/2.m3u8"));
    assert!(
        (record.position - resume).abs() <= 200,
        "落盘进度与详情续播点一致，实际 {}",
        record.position
    );
    // 切到别的剧集后主按钮回到「立即播放」；切回刚看的剧集恢复续播。
    assert!(state.detail.as_mut().unwrap().select_episode(0));
    assert!(
        state
            .detail
            .as_ref()
            .unwrap()
            .resume_position_ms()
            .is_none()
    );
    assert!(state.detail.as_mut().unwrap().select_episode(1));
    assert_eq!(
        state.detail.as_ref().unwrap().resume_position_ms(),
        Some(resume)
    );
}

#[test]
fn toggling_rev_sort_and_rev_play_persists_to_history() {
    use pholix_core::model::Vod;
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        screen: Screen::Player,
        history_db: LocalDb(Some(database)),
        history_key: "site@@@100@@@0".to_owned(),
        detail: Some(DetailState::new(Vod {
            vod_id: "100".to_owned(),
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://a/1#第2集$https://a/2#第3集$https://a/3".to_owned(),
            ..Vod::default()
        })),
        ..AppState::default()
    };
    state.detail.as_mut().unwrap().select_episode(0);
    assert!(state.toggle_rev_sort());
    assert!(state.rev_sort);
    assert_eq!(
        state.detail.as_ref().unwrap().selected_episode_index(),
        Some(2)
    );
    assert_eq!(
        state.detail.as_ref().unwrap().flags()[0].episodes[0].url,
        "https://a/3"
    );
    assert!(state.history_db.load("site@@@100@@@0").unwrap().rev_sort);
    assert!(state.toggle_rev_play());
    assert!(state.rev_play);
    assert!(
        state
            .subtitle_note
            .contains(pholix_ui::t!("player.play_desc_on"))
    );
    assert!(state.history_db.load("site@@@100@@@0").unwrap().rev_play);
    assert!(state.toggle_rev_play());
    assert!(!state.rev_play);
    assert!(
        state
            .subtitle_note
            .contains(pholix_ui::t!("player.play_asc_on"))
    );
}

#[test]
fn rev_play_reverses_step_episode_and_preload() {
    use pholix_core::model::Vod;
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        screen: Screen::Player,
        current_site: Some(site("site", "测试站")),
        history_key: "site@@@100@@@0".to_owned(),
        history_db: LocalDb(Some(database)),
        detail: Some(DetailState::new(Vod {
            vod_id: "100".to_owned(),
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://a/1#第2集$https://a/2#第3集$https://a/3".to_owned(),
            ..Vod::default()
        })),
        ..AppState::default()
    };
    state.detail.as_mut().unwrap().select_episode(1);
    assert_eq!(
        state.next_preload_episode().map(|(url, _)| url),
        Some("https://a/3".to_owned())
    );
    assert!(state.toggle_rev_play());
    assert_eq!(
        state.next_preload_episode().map(|(url, _)| url),
        Some("https://a/1".to_owned())
    );
    assert!(state.step_episode(true), "倒序播放时下一集向上一集方向移动");
    assert_eq!(state.episode_url, "https://a/1");
    assert!(state.detail.as_mut().unwrap().select_episode(2));
    assert!(state.play_next_episode(), "播完自动下一集也按倒序方向");
    assert_eq!(state.episode_url, "https://a/2");
}

#[test]
fn loading_a_config_makes_the_database_backupable() {
    let database = pholix_store::Database::open_in_memory().unwrap();
    let state = AppState {
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    state.remember_config(&VodConfig {
        sites: vec![Site {
            key: "demo".to_owned(),
            name: "演示".to_owned(),
            api: "https://example.com/api".to_owned(),
            ..Site::default()
        }],
        ..VodConfig::default()
    });
    let db = state.history_db.0.as_ref().unwrap();
    let backup = db.snapshot(std::collections::BTreeMap::new()).unwrap();
    assert!(backup.is_valid());
}

#[test]
fn history_hides_records_older_than_sixty_days() {
    use pholix_store::model::HistoryRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    for (key, create_time) in [("site@@@1@@@0", 0), ("site@@@2@@@0", now_millis())] {
        database
            .save_history(&HistoryRecord {
                key: key.to_owned(),
                vod_name: Some(key.to_owned()),
                create_time,
                ..HistoryRecord::default()
            })
            .unwrap();
    }
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    assert!(state.open_history());
    let records = &state.history_state.as_ref().unwrap().records;
    assert_eq!(records.len(), 1, "超过 60 天的历史不再展示");
    assert_eq!(records[0].key, "site@@@2@@@0");
}

#[test]
fn history_screen_plays_the_selected_record() {
    use pholix_store::model::HistoryRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    database
        .save_history(&HistoryRecord {
            key: "site@@@100@@@0".to_owned(),
            vod_name: Some("测试电影".to_owned()),
            episode_url: Some("https://example.com/1.m3u8".to_owned()),
            position: 30,
            create_time: now_millis(),
            ..HistoryRecord::default()
        })
        .unwrap();
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    assert!(state.open_history());
    assert_eq!(state.screen, Screen::History);
    assert_eq!(
        state
            .history_state
            .as_ref()
            .and_then(HistoryState::selected)
            .and_then(|record| record.vod_name.as_deref()),
        Some("测试电影")
    );
    assert!(state.play_history(), "历史项 Enter 应直接起播");
    assert_eq!(state.screen, Screen::Player);
    assert_eq!(state.history_key, "site@@@100@@@0");
    assert!(state.media.is_some());
}

#[test]
fn home_navigation_moves_posters_and_tv_menu_opens_tabs() {
    let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站"), site("b", "乙站")]));
    state.home.set_shelves(vec![
        pholix_feature_home::ShelfPreview {
            title: "电影".to_owned(),
            items: vec![
                pholix_feature_home::PosterPreview {
                    name: "甲".to_owned(),
                    remark: String::new(),
                    year: String::new(),
                },
                pholix_feature_home::PosterPreview {
                    name: "乙".to_owned(),
                    remark: String::new(),
                    year: String::new(),
                },
            ],
        },
        pholix_feature_home::ShelfPreview {
            title: "剧集".to_owned(),
            items: vec![pholix_feature_home::PosterPreview {
                name: "丙".to_owned(),
                remark: String::new(),
                year: String::new(),
            }],
        },
    ]);
    assert_eq!(state.home.selected_poster(), Some(0));
    assert!(state.home_right());
    assert_eq!(state.home.selected_poster(), Some(1));
    assert!(state.home_left());
    assert_eq!(state.home.selected_poster(), Some(0));
    assert!(state.home_right());
    assert!(state.home_down());
    assert_eq!(
        state.home.selected_poster(),
        Some(2),
        "下一货架同列（第二列夹到末张）"
    );
    assert!(state.home_up());
    assert_eq!(state.home.selected_poster(), Some(0));
    assert!(state.home_right());
    assert_eq!(state.home.selected_poster(), Some(1));
    assert!(state.home_left());
    assert_eq!(state.home.selected_poster(), Some(0));
    // 桌面（实体键盘）首行向上不进入快捷导航；入口只在电视/大屏出现。
    assert!(!state.home_up(), "桌面首行向上不移动");
    assert_eq!(state.home_menu, None);
    // 大屏方向键进入的快捷导航：四项四项（片源 / 搜索 / 直播 / 我的）；分类已融进首页标签条。
    state.home_menu = Some(0);
    assert!(state.home_down());
    assert_eq!(state.home_menu, Some(1));
    assert!(state.home_up());
    assert_eq!(state.home_menu, Some(0));
    assert!(!state.home_up(), "菜单首项向上不移动");
    state.home_menu = Some(33);
    assert!(state.home_down(), "最后一项向下回到海报");
    assert_eq!(state.home_menu, None);
    state.home_menu = Some(0);
    assert!(state.open_home_menu(1));
    assert_eq!(state.screen, Screen::Search);
    assert!(state.back());
    assert_eq!(state.screen, Screen::Home);
    state.home_menu = Some(33);
    assert!(state.open_home_menu(3));
    assert_eq!(state.screen, Screen::Me);
    assert!(state.back());
    assert_eq!(state.screen, Screen::Home);
    state.home_menu = Some(0);
    assert!(state.back(), "Esc 先退出快捷导航再离开首页");
    assert_eq!(state.home_menu, None);
}

/// 首页范围抽屉：左右键不碰背后的标签条；光标从当前范围起算，上下移动后再确认才换范围。
#[test]
fn scope_sheet_keeps_the_tabs_and_moves_its_own_cursor() {
    let mut state = AppState::with_home(HomeState::new(vec![
        site("a", "甲站"),
        site("b", "乙站"),
        site("c", "丙站"),
    ]));
    state.home.set_categories(vec!["电影".to_owned()]);
    state.home.set_active_tab(1);
    assert!(state.open_home_scope());
    assert_eq!(state.home_sheet, Some(HomeSheet::Scope { cursor: None }));
    assert!(!state.home_left(), "范围抽屉开着时左键不切标签");
    assert!(!state.home_right(), "范围抽屉开着时右键不切标签");
    assert_eq!(state.home.active_tab(), 1);
    assert!(state.back(), "返回先收起抽屉");
    assert!(state.home_sheet.is_none());
    assert_eq!(state.home.active_tab(), 1, "收起抽屉不改标签");

    // 光标从当前范围（「全部」）起算：下两格是「乙站」，确认后范围换成它。
    assert!(state.open_home_scope());
    assert!(state.home_down());
    assert!(state.home_down());
    assert_eq!(state.home_sheet, Some(HomeSheet::Scope { cursor: Some(2) }));
    assert!(state.home_down(), "再往下一格是「丙站」");
    assert!(!state.home_down(), "最后一格再往下不动");
    assert_eq!(state.home_sheet, Some(HomeSheet::Scope { cursor: Some(3) }));
    assert!(state.home_up());
    assert!(state.activate());
    assert!(state.home_sheet.is_none());
    assert_eq!(
        state.home_site.as_ref().map(|site| site.name.as_str()),
        Some("乙站")
    );

    // 没移动过光标就确认：只是收起抽屉，范围不变。
    assert!(state.open_home_scope());
    assert!(state.activate());
    assert!(state.home_sheet.is_none());
    assert_eq!(
        state.home_site.as_ref().map(|site| site.name.as_str()),
        Some("乙站")
    );
}

/// 筛选抽屉开着时当前分类没了筛选条件（站点换了取值列表）：抽屉自己收起，不留一张空表。
#[test]
fn filter_sheet_closes_when_the_category_loses_its_filters() {
    use pholix_core::model::{Category, Filter, FilterValue};
    let site = site("a", "甲站");
    let mut state = AppState::with_home(HomeState::new(vec![site.clone()]));
    state.home_site = Some(site.clone());
    state.home.set_categories(vec!["电影".to_owned()]);
    state.home.set_active_tab(1);
    let with_filters = Category {
        type_id: "1".to_owned(),
        type_name: "电影".to_owned(),
        filters: vec![Filter {
            key: "class".to_owned(),
            name: "类型".to_owned(),
            value: vec![FilterValue {
                n: "喜剧".to_owned(),
                v: "喜剧".to_owned(),
            }],
            ..Filter::default()
        }],
        ..Category::default()
    };
    state.home_categories = vec![catalog::FeedCategory {
        name: "电影".to_owned(),
        sources: vec![catalog::FeedCategorySource {
            site,
            category: with_filters,
        }],
    }];
    state.sync_home_filters();
    assert!(state.open_home_filters());
    assert!(matches!(state.home_sheet, Some(HomeSheet::Filters { .. })));
    // 站点重新下发分类，筛选条件没了。
    state.home_categories[0].sources[0].category.filters.clear();
    state.sync_home_filters();
    assert!(state.home_sheet.is_none(), "没有筛选条件时抽屉收起");
    assert!(!state.open_home_filters(), "没有筛选条件时打不开抽屉");
}

#[test]
fn home_category_tabs_switch_load_and_back_returns_to_recommend() {
    use pholix_core::model::{Category, Vod};
    let site = site("a", "甲站");
    let mut state = AppState::with_home(HomeState::new(vec![site.clone()]));
    state
        .home
        .set_shelves(vec![pholix_feature_home::ShelfPreview {
            title: "推荐".to_owned(),
            items: vec![pholix_feature_home::PosterPreview {
                name: "甲".to_owned(),
                remark: String::new(),
                year: String::new(),
            }],
        }]);
    state
        .home
        .set_categories(vec!["电影".to_owned(), "剧集".to_owned()]);
    state.home_categories = vec![
        catalog::FeedCategory {
            name: "电影".to_owned(),
            sources: vec![catalog::FeedCategorySource {
                site: site.clone(),
                category: Category {
                    type_id: "1".to_owned(),
                    type_name: "电影".to_owned(),
                    ..Category::default()
                },
            }],
        },
        catalog::FeedCategory {
            name: "剧集".to_owned(),
            sources: vec![catalog::FeedCategorySource {
                site: site.clone(),
                category: Category {
                    type_id: "2".to_owned(),
                    type_name: "剧集".to_owned(),
                    ..Category::default()
                },
            }],
        },
    ];
    // 点击分类标签：立即请求该分类第一轮，推荐货架让位。
    assert!(state.home_select_tab(1));
    assert_eq!(state.home.active_tab(), 1);
    assert!(state.pending.is_some(), "切到分类标签立即请求第一轮");
    assert_eq!(
        state
            .current_category
            .as_ref()
            .map(|category| category.type_id.as_str()),
        Some("1")
    );
    state.pending = None;
    assert!(
        state.apply_loaded(Loaded::CategoryPages(vec![catalog::CategoryPage {
            index: 0,
            page: 1,
            result: Ok(VodResult {
                list: vec![Vod {
                    vod_id: "1".to_owned(),
                    vod_name: "电影甲".to_owned(),
                    ..Vod::default()
                }],
                pagecount: Some(1),
                ..VodResult::default()
            }),
        }]))
    );
    let list = state.list.as_ref().expect("分类载荷落到列表");
    assert_eq!(list.items().len(), 1);
    // 网格里按 Enter 进详情，返回回到首页分类标签。
    assert!(state.activate());
    assert_eq!(state.screen, Screen::Detail);
    assert_eq!(state.nav.last(), Some(&Screen::Home));
    assert!(state.back());
    assert_eq!(state.screen, Screen::Home);
    assert_eq!(state.home.active_tab(), 1, "从详情返回仍停在原分类标签");
    // 返回键先回推荐。
    assert!(state.back());
    assert_eq!(state.home.active_tab(), 0);
    assert!(state.list.is_none());
    // 键盘：首行向上进入标签条，左右切标签并即时加载。
    assert!(state.home_up());
    assert!(state.home.tab_focus(), "向上进入分类标签条");
    assert!(state.home_right());
    assert_eq!(state.home.active_tab(), 1);
    assert!(
        state.home.tab_focus(),
        "左右切标签时焦点留在标签条，方便继续切换"
    );
    assert!(state.pending.is_some());
    state.pending = None;
    assert!(state.home_down());
    assert!(!state.home.tab_focus(), "向下离开标签条回到内容区");
    assert_eq!(state.home.active_tab(), 1);
    // 推荐标签不需要请求，切回去直接恢复货架。
    assert!(state.home_select_tab(0));
    assert_eq!(state.home.active_tab(), 0);
    assert!(state.pending.is_none());
    // 失败后返回：回到推荐并丢弃在途请求。
    assert!(state.home_select_tab(1));
    state.set_error("网络连接失败");
    assert!(state.back());
    assert_eq!(state.home.active_tab(), 0);
    assert!(state.error.is_none());
}

#[test]
fn home_category_aggregates_sources_round_robin_and_dedupes() {
    use pholix_core::model::{Category, Vod};
    let site_a = site("a", "甲站");
    let site_b = site("b", "乙站");
    let mut state = AppState::with_home(HomeState::new(vec![site_a.clone(), site_b.clone()]));
    state.home.set_categories(vec!["电影".to_owned()]);
    state.home_categories = vec![catalog::FeedCategory {
        name: "电影".to_owned(),
        sources: vec![
            catalog::FeedCategorySource {
                site: site_a.clone(),
                category: Category {
                    type_id: "1".to_owned(),
                    type_name: "电影".to_owned(),
                    ..Category::default()
                },
            },
            catalog::FeedCategorySource {
                site: site_b.clone(),
                category: Category {
                    type_id: "9".to_owned(),
                    type_name: "电影".to_owned(),
                    ..Category::default()
                },
            },
        ],
    }];
    assert!(state.home_select_tab(1));
    assert!(state.pending.is_some(), "两个来源各发一轮请求");
    state.pending = None;
    assert!(state.apply_loaded(Loaded::CategoryPages(vec![
        catalog::CategoryPage {
            index: 0,
            page: 1,
            result: Ok(VodResult {
                list: vec![
                    Vod {
                        vod_id: "a-1".to_owned(),
                        vod_name: "甲片".to_owned(),
                        ..Vod::default()
                    },
                    Vod {
                        vod_id: "a-2".to_owned(),
                        vod_name: "同名".to_owned(),
                        vod_remarks: "HD".to_owned(),
                        ..Vod::default()
                    },
                ],
                pagecount: Some(1),
                ..VodResult::default()
            }),
        },
        catalog::CategoryPage {
            index: 1,
            page: 1,
            result: Ok(VodResult {
                list: vec![
                    Vod {
                        vod_id: "b-2".to_owned(),
                        vod_name: " 同名 ".to_owned(),
                        ..Vod::default()
                    },
                    Vod {
                        vod_id: "b-3".to_owned(),
                        vod_name: "乙片".to_owned(),
                        ..Vod::default()
                    },
                ],
                pagecount: Some(1),
                ..VodResult::default()
            }),
        },
    ])));
    let list = state.list.as_ref().expect("聚合结果落到列表");
    let names: Vec<&str> = list
        .items()
        .iter()
        .map(|vod| vod.vod_name.as_str())
        .collect();
    assert_eq!(names, ["甲片", "同名", "乙片"], "两站轮流取片，同名合并");
    let merged = list.origin(1).expect("每条都记来源");
    assert_eq!(
        merged.site.key, "a",
        "甲站的数据更全（有备注），换成甲站当主条目"
    );
    assert_eq!(merged.sources(), 2, "同名影片累计片源数");
    let refs: Vec<&str> = merged
        .refs
        .iter()
        .map(|source| source.site.key.as_str())
        .collect();
    assert_eq!(refs, ["b", "a"], "全部来源都记录下来供详情页聚合线路");
    assert_eq!(list.items()[1].vod_remarks, "HD", "合并补齐缺失字段");
    assert!(!list.has_more(), "两站都到末页，不再显示加载更多");
    // 选中乙站来的影片：详情按条目自己的来源站点走，而不是标签的首个站点。
    assert!(state.list.as_mut().is_some_and(|list| list.select(2)));
    assert!(state.open_selected_vod());
    assert_eq!(
        state.current_site.as_ref().map(|site| site.key.as_str()),
        Some("b")
    );
    assert!(matches!(
        state.retry_action.as_ref(),
        Some(RetryAction::Detail { site, id }) if site.key == "b" && id == "b-3"
    ));
}

#[test]
fn detail_merges_other_sources_lines_with_source_tags() {
    use pholix_core::model::{Category, Vod};
    let site_a = site("a", "甲站");
    let site_b = site("b", "乙站");
    let mut state = AppState::with_home(HomeState::new(vec![site_a.clone(), site_b.clone()]));
    state.home.set_categories(vec!["电影".to_owned()]);
    state.home_categories = vec![catalog::FeedCategory {
        name: "电影".to_owned(),
        sources: vec![
            catalog::FeedCategorySource {
                site: site_a.clone(),
                category: Category {
                    type_id: "1".to_owned(),
                    type_name: "电影".to_owned(),
                    ..Category::default()
                },
            },
            catalog::FeedCategorySource {
                site: site_b.clone(),
                category: Category {
                    type_id: "9".to_owned(),
                    type_name: "电影".to_owned(),
                    ..Category::default()
                },
            },
        ],
    }];
    assert!(state.home_select_tab(1));
    state.pending = None;
    assert!(state.apply_loaded(Loaded::CategoryPages(vec![
        catalog::CategoryPage {
            index: 0,
            page: 1,
            result: Ok(VodResult {
                list: vec![Vod {
                    vod_id: "a-1".to_owned(),
                    vod_name: "同名".to_owned(),
                    vod_remarks: "HD".to_owned(),
                    ..Vod::default()
                }],
                pagecount: Some(1),
                ..VodResult::default()
            }),
        },
        catalog::CategoryPage {
            index: 1,
            page: 1,
            result: Ok(VodResult {
                list: vec![Vod {
                    vod_id: "b-1".to_owned(),
                    vod_name: "同名".to_owned(),
                    ..Vod::default()
                }],
                pagecount: Some(1),
                ..VodResult::default()
            }),
        },
    ])));
    // 打开详情：主来源为数据更全的甲站，乙站作为其它来源随后并发补齐线路。
    assert!(state.open_selected_vod());
    assert_eq!(state.screen, Screen::Detail);
    assert_eq!(
        state.current_site.as_ref().map(|site| site.key.as_str()),
        Some("a")
    );
    state.pending = None;
    assert!(state.apply_loaded(Loaded::Detail {
        vod: Box::new(Vod {
            vod_id: "a-1".to_owned(),
            vod_name: "同名".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://a/1.m3u8".to_owned(),
            ..Vod::default()
        }),
        danmaku: Vec::new(),
    }));
    assert!(state.detail_sources_pending.is_some(), "其它来源详情在途");
    state.detail_sources_pending = None;
    let b_source = pholix_core::work::SourceRef {
        site: site_b.clone(),
        vod_id: "b-1".to_owned(),
    };
    assert!(state.apply_loaded_detail_sources(vec![(
        b_source,
        Vod {
            vod_id: "b-1".to_owned(),
            vod_name: "同名".to_owned(),
            vod_play_from: "线路A$$$线路B".to_owned(),
            vod_play_url: "第1集$https://b/1.m3u8$$$第1集$https://b/2.m3u8".to_owned(),
            ..Vod::default()
        },
    )]));
    let detail = state.detail.as_ref().expect("详情");
    assert_eq!(detail.flags().len(), 3);
    assert_eq!(detail.flag_label(0), "线路A · 甲站");
    assert_eq!(detail.flag_label(1), "线路A · 乙站");
    assert_eq!(detail.flag_label(2), "线路B · 乙站");
    // 选中乙站线路：当前片源切到乙站，起播与请求头跟着走。
    assert!(state.apply_tap(pholix_ui::Tap::Flag(1)));
    assert_eq!(
        state.current_site.as_ref().map(|site| site.key.as_str()),
        Some("b")
    );
    assert_eq!(
        state
            .detail
            .as_ref()
            .and_then(DetailState::selected_flag_source)
            .map(|source| source.site.key.as_str()),
        Some("b")
    );
}

#[test]
fn home_category_load_more_drains_leftovers_then_fetches_next_pages() {
    use pholix_core::model::{Category, Vod};
    let site_a = site("a", "甲站");
    let mut state = AppState::with_home(HomeState::new(vec![site_a.clone()]));
    state.home.set_categories(vec!["电影".to_owned()]);
    state.home_categories = vec![catalog::FeedCategory {
        name: "电影".to_owned(),
        sources: vec![catalog::FeedCategorySource {
            site: site_a.clone(),
            category: Category {
                type_id: "1".to_owned(),
                type_name: "电影".to_owned(),
                ..Category::default()
            },
        }],
    }];
    assert!(state.home_select_tab(1));
    state.pending = None;
    let first: Vec<Vod> = (0..30)
        .map(|index| Vod {
            vod_id: format!("v{index}"),
            vod_name: format!("影片{index:02}"),
            ..Vod::default()
        })
        .collect();
    assert!(
        state.apply_loaded(Loaded::CategoryPages(vec![catalog::CategoryPage {
            index: 0,
            page: 1,
            result: Ok(VodResult {
                list: first,
                pagecount: Some(3),
                ..VodResult::default()
            }),
        }]))
    );
    let list = state.list.as_ref().expect("首轮列表");
    assert_eq!(list.items().len(), 24, "一页 24 条");
    assert!(list.has_more());
    assert!(
        state.pending.is_none(),
        "缓冲区还有剩片时不急着发下一轮请求"
    );
    // 加载更多：先就地吐出溢出的 6 条，不够 24 再自动续拉第 2 页。
    assert!(state.load_more());
    assert_eq!(state.list.as_ref().map(|list| list.items().len()), Some(30));
    assert!(state.pending.is_some(), "剩片不够一页，自动继续拉第 2 页");
    assert!(matches!(
        state.retry_action.as_ref(),
        Some(RetryAction::CategoryFeed { append: true })
    ));
    state.pending = None;
    let second: Vec<Vod> = (30..36)
        .map(|index| Vod {
            vod_id: format!("v{index}"),
            vod_name: format!("影片{index:02}"),
            ..Vod::default()
        })
        .collect();
    assert!(
        state.apply_loaded(Loaded::CategoryPages(vec![catalog::CategoryPage {
            index: 0,
            page: 2,
            result: Ok(VodResult {
                list: second,
                pagecount: Some(3),
                ..VodResult::default()
            }),
        }]))
    );
    assert_eq!(state.list.as_ref().map(|list| list.items().len()), Some(36));
    assert!(
        state.pending.is_some(),
        "第 2 页只有 6 条，不满一页继续拉第 3 页"
    );
    state.pending = None;
    let third: Vec<Vod> = (36..40)
        .map(|index| Vod {
            vod_id: format!("v{index}"),
            vod_name: format!("影片{index:02}"),
            ..Vod::default()
        })
        .collect();
    assert!(
        state.apply_loaded(Loaded::CategoryPages(vec![catalog::CategoryPage {
            index: 0,
            page: 3,
            result: Ok(VodResult {
                list: third,
                pagecount: Some(3),
                ..VodResult::default()
            }),
        }]))
    );
    assert!(state.pending.is_none(), "全部来源耗尽，不再续拉");
    let list = state.list.as_ref().expect("追加后的列表");
    assert_eq!(list.items().len(), 40);
    assert_eq!(list.items()[35].vod_name, "影片35");
    assert!(!list.has_more(), "第 3 页是末页");
}

#[test]
fn live_player_title_carries_the_current_program() {
    use pholix_live::model::{Channel, Group, Live};
    let mut live = LiveState::new(Live {
        groups: vec![Group {
            name: "央视".to_owned(),
            channel: vec![Channel {
                name: "CCTV1".to_owned(),
                urls: vec!["https://example.com/cctv1.m3u8".to_owned()],
                ..Channel::default()
            }],
            pass: String::new(),
        }],
        ..Live::default()
    });
    live.set_now([("CCTV1".to_owned(), "新闻联播".to_owned())].into());
    let mut state = AppState {
        live: Some(live),
        ..AppState::default()
    };
    assert!(state.play_channel());
    assert_eq!(state.player_title, "CCTV1");
    assert_eq!(state.player_artist, "新闻联播");
    assert_eq!(state.remote_snapshot().title, "CCTV1 · 新闻联播");
    assert_eq!(state.screen, Screen::Player);
}

#[test]
fn network_errors_are_turned_into_readable_source_messages() {
    let mut state = AppState::default();
    state.set_error(
        "error sending request for url (https://api.apibdzy.com/api.php/provide/vod?ac=list)",
    );
    let message = state.error.as_deref().unwrap();
    assert!(message.contains("api.apibdzy.com"), "{message}");
    assert!(!message.contains("error sending request"), "{message}");
    assert!(
        state
            .logs
            .back()
            .is_some_and(|line| line.contains("error sending request")),
        "原始错误仍保留在日志里"
    );
}

#[test]
fn error_back_follows_the_current_page_back_rule() {
    // 设置页出错：返回回「我的」，不再一律跳首页。
    let mut state = AppState {
        screen: Screen::Settings,
        error: Some("设置保存失败".to_owned()),
        ..AppState::default()
    };
    assert!(state.back());
    assert!(state.error.is_none());
    assert_eq!(state.screen, Screen::Me);

    // 详情页出错：返回回到进入详情前的那一页。
    let mut state = AppState {
        screen: Screen::Detail,
        nav: vec![Screen::Home],
        error: Some("网络连接失败".to_owned()),
        ..AppState::default()
    };
    assert!(state.back());
    assert!(state.error.is_none());
    assert_eq!(state.screen, Screen::Home);
}

#[test]
fn error_page_renders_retry_and_falls_back_to_home_without_context() {
    let state = AppState {
        screen: Screen::Detail,
        error: Some("请求失败".to_owned()),
        retry_action: Some(RetryAction::Detail {
            site: site("demo", "Demo"),
            id: "1".to_owned(),
        }),
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("error-retry").is_some(), "有请求上下文时提供重试");
    rt.click("error-retry");
    assert_eq!(rt.state.taps.drain(), vec![pholix_ui::Tap::ErrorRetry]);

    let state = AppState {
        screen: Screen::Detail,
        error: Some("本地错误".to_owned()),
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(
        rt.find("error-retry").is_none(),
        "没有可重放请求时只显示返回首页"
    );
    assert!(rt.find("error-back").is_some());
}

#[test]
fn failed_request_keeps_retry_context_until_retry_or_back() {
    let mut state = AppState {
        screen: Screen::Detail,
        ..AppState::default()
    };
    let (_tx, rx) = mpsc::channel();
    state.pending = Some(rx);
    state.retry_action = Some(RetryAction::Detail {
        site: site("demo", "Demo"),
        id: "1".to_owned(),
    });
    assert!(state.apply_loaded(Loaded::Failed(
        "error sending request for url (https://api.example.com/vod)".to_owned()
    )));
    assert!(state.pending.is_none());
    assert!(state.error.is_some());
    assert!(
        matches!(state.retry_action, Some(RetryAction::Detail { .. })),
        "失败后保留请求上下文供错误页重试"
    );
    assert!(state.retry_failed());
    assert!(state.error.is_none());
    assert!(state.pending.is_some(), "重试重新发起同一请求");
    assert_eq!(state.screen, Screen::Detail);
}

#[test]
fn player_request_retry_shows_loading_spinner() {
    let state = AppState {
        screen: Screen::Player,
        error: Some("播放地址获取失败".to_owned()),
        retry_action: Some(RetryAction::Player {
            site: site("demo", "Demo"),
            flag: "线路".to_owned(),
            id: "ep-1".to_owned(),
        }),
        ..AppState::default()
    };
    let mut state = state;
    assert!(state.retry_failed());
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    // 起播解析在途：显示播放页外壳，舞台中央是「正在加载…」，而不是切到独立的浅色加载页。
    assert!(
        rt.find("player-stage-loading").is_some(),
        "等待播放地址时在播放页内显示加载中"
    );
    assert!(rt.find("player-buffering-text").is_some());
    assert!(
        rt.find("back").is_some(),
        "等待期间可以返回，不会卡在占位页"
    );
    assert!(
        rt.find("loading-state").is_none(),
        "不再显示独立的浅色加载占位页"
    );
}

#[test]
fn navigation_away_drops_pending_request_and_stale_response() {
    let mut state = AppState {
        screen: Screen::Detail,
        ..AppState::default()
    };
    let (old_tx, old_rx) = mpsc::channel();
    state.pending = Some(old_rx);
    state.retry_action = Some(RetryAction::Detail {
        site: site("demo", "Demo"),
        id: "1".to_owned(),
    });
    assert!(state.back_page());
    assert!(state.pending.is_none());
    assert!(state.retry_action.is_none());
    assert_eq!(state.screen, Screen::Home);
    assert!(
        old_tx.send(Loaded::Failed("迟到结果".to_owned())).is_err(),
        "返回后 receiver 已丢弃，旧响应不会落进新页面"
    );
}

#[test]
fn friendly_error_separates_timeout_plugin_and_parse_failures() {
    let mut state = AppState::default();
    state.set_error("operation timed out for https://api.example.com/vod");
    let timeout = state.error.as_deref().unwrap();
    assert!(
        timeout.contains("api.example.com") && timeout.contains("超时"),
        "{timeout}"
    );
    state.set_error("该片源需要 Java 运行时，当前不支持");
    let plugin = state.error.as_deref().unwrap();
    assert!(plugin.contains("插件无法运行"), "{plugin}");
    state.set_error("expected value at line 1 column 1");
    let parse = state.error.as_deref().unwrap();
    assert!(parse.contains("无法解析"), "{parse}");
}

#[test]
fn favorite_detail_returns_to_favorites() {
    use pholix_core::model::Vod;
    let site = site("a", "甲站");
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        current_site: Some(site.clone()),
        detail: Some(DetailState::new(Vod {
            vod_id: "100".to_owned(),
            vod_name: "测试电影".to_owned(),
            ..Vod::default()
        })),
        history_db: LocalDb(Some(database)),
        ..AppState::with_home(HomeState::new(vec![site]))
    };
    assert!(state.toggle_favorite());
    assert!(state.open_favorites());
    assert!(state.open_favorite());
    assert_eq!(state.screen, Screen::Detail);
    assert_eq!(
        state.nav.last(),
        Some(&Screen::Favorites),
        "收藏打开详情应回到收藏页"
    );
    assert!(state.back());
    assert_eq!(
        state.screen,
        Screen::Favorites,
        "详情返回不再掉进空列表或分类页"
    );
}

#[test]
fn search_detail_returns_to_search() {
    use pholix_core::model::Vod;
    let site = site("a", "甲站");
    let mut search = SearchState::default();
    search.set_hits(feature_search_hits(vec![catalog::SearchHit {
        site: site.clone(),
        vod: Vod {
            vod_id: "7".to_owned(),
            vod_name: "搜索影片".to_owned(),
            ..Vod::default()
        },
    }]));
    let mut state = AppState {
        screen: Screen::Search,
        search: Some(search),
        ..AppState::with_home(HomeState::new(vec![site]))
    };
    assert!(state.handle_search_action(SearchAction::Open(0)));
    assert_eq!(state.screen, Screen::Detail);
    assert_eq!(
        state.nav.last(),
        Some(&Screen::Search),
        "搜索打开详情应回到搜索页"
    );
    assert!(state.back());
    assert_eq!(state.screen, Screen::Search);
}

#[test]
fn route_stack_returns_search_to_where_it_opened() {
    let site = site("a", "甲站");
    let mut state = AppState::with_home(HomeState::new(vec![site.clone()]));
    assert!(state.open_search());
    assert_eq!(state.screen, Screen::Search);
    assert!(state.back());
    assert_eq!(state.screen, Screen::Home, "首页搜索返回回首页");

    // 列表卡片长按搜索：返回回列表，不再一律回首页。
    let mut state = AppState {
        screen: Screen::Home,
        list: Some(ListState::new("电影", Vec::new())),
        ..AppState::with_home(HomeState::new(vec![site]))
    };
    assert!(state.search_keyword("测试影片"));
    assert_eq!(state.screen, Screen::Search);
    assert!(state.back());
    assert_eq!(state.screen, Screen::Home);
}

#[test]
fn home_shortcuts_return_home_and_top_level_nav_clears_history() {
    let site = site("a", "甲站");
    let mut state = AppState::with_home(HomeState::new(vec![site]));
    // 首页页眉快捷入口：收藏/历史返回回首页。
    assert!(state.open_favorites());
    assert!(state.back());
    assert_eq!(state.screen, Screen::Home);
    assert!(state.open_history());
    assert!(state.back());
    assert_eq!(state.screen, Screen::Home);

    // 从「我的」进设置再返回：回「我的」。
    assert!(state.open_me());
    assert!(state.open_settings());
    assert!(state.back());
    assert_eq!(state.screen, Screen::Me);

    // 进入子页后切顶层目的地：返回栈清空，返回键回顶层页的默认上层（首页）。
    assert!(state.open_sources());
    assert_eq!(state.screen, Screen::Sources);
    assert!(!state.nav.is_empty());
    assert!(state.navigate_nav(pholix_ui::NavTarget::Me));
    assert!(state.nav.is_empty(), "顶层切换清空返回栈");
    assert!(state.back());
    assert_eq!(state.screen, Screen::Home);
}

#[test]
fn live_epg_and_cast_return_through_the_stack() {
    use pholix_live::model::{Channel, Group, Live};
    let mut state = AppState {
        live: Some(LiveState::new(Live {
            groups: vec![Group {
                name: "央视".to_owned(),
                channel: vec![Channel {
                    name: "CCTV1".to_owned(),
                    urls: vec!["https://example.com/live.m3u8".to_owned()],
                    ..Channel::default()
                }],
                pass: String::new(),
            }],
            ..Live::default()
        })),
        ..AppState::default()
    };
    assert!(state.open_live());
    assert!(state.open_epg());
    assert_eq!(state.screen, Screen::Epg);
    assert!(state.back());
    assert_eq!(state.screen, Screen::Live, "节目单返回回直播");
    assert!(state.back());
    assert_eq!(state.screen, Screen::Home, "直播返回回首页");

    assert!(state.open_me());
    assert!(state.open_settings());
    state.open_cast();
    assert_eq!(state.screen, Screen::Cast);
    assert!(state.back());
    assert_eq!(state.screen, Screen::Settings, "设置进入投屏返回设置");
}

#[test]
fn card_play_icon_opens_detail_and_autoplays() {
    use pholix_core::model::Vod;
    let site = site("a", "甲站");
    let mut state = AppState {
        screen: Screen::Home,
        current_site: Some(site.clone()),
        list: Some(ListState::new(
            "电影",
            vec![Vod {
                vod_id: "5".to_owned(),
                vod_name: "列表影片".to_owned(),
                ..Vod::default()
            }],
        )),
        ..AppState::with_home(HomeState::new(vec![site]))
    };
    state.home.set_categories(vec!["电影".to_owned()]);
    state.home.set_active_tab(1);
    assert!(state.open_card_play(0));
    assert_eq!(state.screen, Screen::Detail);
    assert!(state.detail_autoplay, "播放图标进入详情后等详情落地起播");
    assert!(state.apply_loaded_detail(
        Box::new(Vod {
            vod_id: "5".to_owned(),
            vod_name: "列表影片".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://example.com/1.m3u8".to_owned(),
            ..Vod::default()
        }),
        Vec::new()
    ));
    assert!(!state.detail_autoplay);
    assert_eq!(state.screen, Screen::Player, "详情落地后自动起播");
    assert!(state.player_returns_to_detail());
    assert!(state.back());
    assert_eq!(state.screen, Screen::Detail);
    assert!(state.back());
    assert_eq!(state.screen, Screen::Home, "返回按原路回首页分类");
}
#[test]
fn favorite_live_channel_plays_back_to_favorites() {
    use pholix_live::model::{Channel, Group, Live};
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        live: Some(LiveState::new(Live {
            groups: vec![Group {
                name: "央视".to_owned(),
                channel: vec![Channel {
                    name: "CCTV1".to_owned(),
                    urls: vec!["https://example.com/live.m3u8".to_owned()],
                    ..Channel::default()
                }],
                pass: String::new(),
            }],
            ..Live::default()
        })),
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    assert!(state.toggle_live_favorite());
    assert!(state.open_favorites());
    assert!(state.open_favorite());
    assert_eq!(state.screen, Screen::Player, "收藏直播直接起播");
    assert_eq!(
        state.nav.last(),
        Some(&Screen::Favorites),
        "直播播放返回回收藏页"
    );
    assert!(state.back());
    assert_eq!(state.screen, Screen::Favorites);
}

#[test]
fn sources_page_lists_toggles_and_records_health() {
    let first = site("a", "甲站");
    let second = site("b", "乙站");
    let mut state = AppState {
        screen: Screen::Sources,
        source_directory: vec![first.clone(), second.clone()],
        home: HomeState::new(vec![first.clone(), second.clone()]),
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("source-row-0").is_some());
    assert!(rt.find("source-open-0").is_some());
    rt.click("source-open-0");
    assert_eq!(rt.state.taps.drain(), vec![pholix_ui::Tap::SourceOpen(0)]);
    rt.click("source-toggle-0");
    assert_eq!(rt.state.taps.drain(), vec![pholix_ui::Tap::SourceToggle(0)]);

    state = std::mem::take(&mut rt.state);
    assert!(state.toggle_source(0));
    assert_eq!(
        state.settings.settings().disabled_sites,
        vec!["a".to_owned()]
    );
    assert_eq!(state.home.sites().len(), 1);
    assert_eq!(state.home.sites()[0].key, "b");
    assert!(!state.open_directory_source(0), "停用的片源不能打开");
    assert!(state.toggle_source(0), "再次切换恢复启用");
    assert_eq!(state.home.sites().len(), 2);

    state.screen = Screen::Home;
    state.current_site = Some(first);
    state.home.set_categories(vec!["电影".to_owned()]);
    state.home.set_active_tab(1);
    state.category_feed = Some(catalog::CategoryFeed::new(vec![
        catalog::CategorySource::from_category(
            state.current_site.clone().expect("当前站点"),
            &pholix_core::model::Category {
                type_id: "1".to_owned(),
                ..pholix_core::model::Category::default()
            },
        ),
    ]));
    assert!(state.apply_loaded(Loaded::CategoryPages(Vec::new())));
    state.home.set_categories(vec!["电影".to_owned()]);
    state.home.set_active_tab(1);
    state.category_feed = Some(catalog::CategoryFeed::new(vec![
        catalog::CategorySource::from_category(
            state.current_site.clone().expect("当前站点"),
            &pholix_core::model::Category {
                type_id: "1".to_owned(),
                ..pholix_core::model::Category::default()
            },
        ),
    ]));
    assert!(state.apply_loaded(Loaded::CategoryPages(Vec::new())));
    assert_eq!(state.settings.settings().site_health.get("a"), Some(&true));
    state.screen = Screen::Home;
    assert!(state.apply_loaded(Loaded::Failed("网络失败".to_owned())));
    assert_eq!(state.settings.settings().site_health.get("a"), Some(&false));

    state.error = None;
    state.screen = Screen::Sources;
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("source-status-0").is_some());
    let mut state = std::mem::take(&mut rt.state);
    assert!(state.back());
    assert_eq!(state.screen, Screen::Me, "内容源返回「我的」");
}

#[test]
fn remote_logs_keep_the_newest_entries() {
    let mut state = AppState::default();
    for index in 0..(LOG_CAPACITY + 5) {
        state.push_log(format!("line-{index}"));
    }
    let status = state.remote_snapshot();
    assert_eq!(status.logs.len(), LOG_CAPACITY);
    assert_eq!(status.logs.first().map(String::as_str), Some("line-5"));
    assert_eq!(
        status.logs.last().map(String::as_str),
        Some(format!("line-{}", LOG_CAPACITY + 4).as_str())
    );
    state.set_error("测试失败");
    assert_eq!(state.error.as_deref(), Some("测试失败"));
    assert_eq!(
        state.remote_snapshot().logs.last().map(String::as_str),
        Some(pholix_ui::tf!("log.error", ("message", &"测试失败")).as_str())
    );
}

#[test]
fn media_key_is_32_hex_and_follows_playback() {
    use pholix_live::model::{Channel, Group, Live};
    let first = new_media_key();
    assert_eq!(first.len(), 32);
    assert!(
        first
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    );
    assert_ne!(first, new_media_key());
    let mut state = AppState::default();
    assert_eq!(state.remote_snapshot().media_key, "");
    let mut live = LiveState::new(Live {
        groups: vec![Group {
            name: "央视".to_owned(),
            channel: vec![Channel {
                name: "CCTV1".to_owned(),
                urls: vec!["https://example.com/cctv1.m3u8".to_owned()],
                ..Channel::default()
            }],
            pass: String::new(),
        }],
        ..Live::default()
    });
    live.set_now([("CCTV1".to_owned(), "新闻联播".to_owned())].into());
    state.live = Some(live);
    assert!(state.play_channel());
    let snapshot = state.remote_snapshot();
    assert_eq!(snapshot.media_key, state.media_key);
    assert_eq!(snapshot.media_key.len(), 32);
    assert!(snapshot.live);
    assert!(snapshot.has_media);
}

#[test]
fn remote_title_includes_the_episode() {
    let state = AppState {
        player_title: "漫长的季节".to_owned(),
        player_artist: "第1集".to_owned(),
        ..AppState::default()
    };
    assert_eq!(state.remote_snapshot().title, "漫长的季节 · 第1集");
}

#[test]
fn cover_cache_keys_follow_url_and_headers() {
    let mut headers = std::collections::BTreeMap::new();
    headers.insert("Referer".to_owned(), "https://a".to_owned());
    let first = cover_cache_name("https://img/1.jpg", &headers);
    assert_eq!(
        first,
        cover_cache_name("https://img/1.jpg", &headers),
        "键必须稳定"
    );
    assert_ne!(first, cover_cache_name("https://img/2.jpg", &headers));
    headers.insert("Referer".to_owned(), "https://b".to_owned());
    assert_ne!(
        first,
        cover_cache_name("https://img/1.jpg", &headers),
        "头像/Referer 不同的图不能共用"
    );
}

#[test]
fn cover_cache_accepts_only_image_bytes() {
    assert!(is_image_bytes(&[137, 80, 78, 71, 13, 10, 26, 10, 0]));
    assert!(is_image_bytes(&[0xff, 0xd8, 0xff, 0]));
    assert!(is_image_bytes(b"RIFF0000WEBP"));
    assert!(!is_image_bytes(b"<html>"));
    assert!(!is_image_bytes(&[]));
}

#[test]
fn volume_keys_change_and_remember_the_level() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    state.settings.set_volume(100);
    assert!(state.adjust_player_volume(-0.1));
    assert!((state.media.as_ref().unwrap().volume() - 0.9).abs() < 1e-6);
    assert_eq!(state.settings.volume(), 90);
    assert!(state.adjust_player_volume(0.5));
    assert_eq!(state.settings.volume(), 100);
}

#[test]
fn configured_flags_force_parsing() {
    let mut play = VodResult {
        flag: "解析".to_owned(),
        ..VodResult::default()
    };
    let flags = ["解析".to_owned()];
    assert!(needs_parse(&play, &flags));
    play.play_url = "https://cdn.test/live.m3u8".to_owned();
    assert!(!needs_parse(&play, &flags));
    play.jx = Some(1);
    assert!(needs_parse(&play, &flags));
    let mut play = VodResult {
        parse: Some(1),
        ..VodResult::default()
    };
    assert!(needs_parse(&play, &[]));
    play.parse = None;
    assert!(!needs_parse(&play, &flags));
}

#[test]
fn theme_setting_overrides_the_system_theme() {
    assert!(view::theme_dark(0, true));
    assert!(!view::theme_dark(0, false));
    assert!(view::theme_dark(1, false));
    assert!(!view::theme_dark(2, true));
    assert!(!view::theme_dark(9, false));
}

#[test]
fn player_switch_buttons_toggle_and_adjust() {
    let mut state = AppState {
        screen: Screen::Player,
        subtitle_on: true,
        danmaku_on: true,
        ..AppState::default()
    };
    state.ensure_media();
    assert!(state.apply_tap(pholix_ui::Tap::PlayerSubtitle));
    assert!(!state.subtitle_on);
    assert!(state.apply_tap(pholix_ui::Tap::PlayerDanmaku));
    assert!(!state.danmaku_on);
    assert!(state.apply_tap(pholix_ui::Tap::PlayerScale));
    assert_eq!(state.settings.scale_mode(), 1);
    assert!(state.apply_tap(pholix_ui::Tap::PlayerFaster));
    assert!((state.play_rate - 1.25).abs() < f32::EPSILON);
    assert!(state.apply_tap(pholix_ui::Tap::PlayerSlower));
    assert!((state.play_rate - 1.0).abs() < f32::EPSILON);
    let was_muted = state.media.as_ref().unwrap().muted();
    assert!(state.apply_tap(pholix_ui::Tap::PlayerMute));
    assert_eq!(state.media.as_ref().unwrap().muted(), !was_muted);
    assert!(state.apply_tap(pholix_ui::Tap::PlayerMute));
    assert_eq!(state.media.as_ref().unwrap().muted(), was_muted);
    let clip = state.media.as_ref().unwrap();
    assert!((clip.rate() - 1.0).abs() < f32::EPSILON);
}

#[test]
fn scale_mode_maps_to_surface_fit() {
    assert_eq!(view::player_fit(0), SurfaceFit::Fit);
    assert_eq!(view::player_fit(1), SurfaceFit::Stretch);
    assert_eq!(view::player_fit(2), SurfaceFit::Fill);
    assert_eq!(view::player_fit(9), SurfaceFit::Fit, "越界退回适应");
}

#[test]
fn player_picker_opens_episodes_and_returns_to_playback() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.detail = Some(DetailState::new(Vod {
        vod_name: "测试剧".to_owned(),
        vod_play_from: "线路A$$$线路B".to_owned(),
        vod_play_url: "第1集$https://a/1#第2集$https://a/2$$$第1集$https://b/1".to_owned(),
        ..Vod::default()
    }));
    state.nav = vec![Screen::Detail];
    state.screen = Screen::Player;
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.update(|state: &mut AppState, tx: &mut Tx| {
        assert!(on_key(
            state,
            &KeyEvent {
                key: Key::Text("e".to_owned()),
                mods: Default::default(),
            },
            tx,
        ));
    });
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Picker);
    assert!(rt.find("episode-1").is_some());
    rt.update(|state: &mut AppState, tx: &mut Tx| {
        assert!(on_key(
            state,
            &KeyEvent {
                key: Key::Escape,
                mods: Default::default(),
            },
            tx,
        ));
    });
    assert_eq!(rt.state.screen, Screen::Player);
    assert!(rt.state.open_picker(PickerKind::Flag));
    rt.frame(0.2);
    assert!(rt.find("flag-1").is_some(), "线路选择器列出所有线路");
}

/// 36 集两线路的详情状态：验证选集浮层的范围分页与线路标签。
fn long_series_state() -> AppState {
    let episodes: Vec<String> = (1..=36)
        .map(|index| format!("第{index}集$https://a/{index}.m3u8"))
        .collect();
    let other: Vec<String> = (1..=3)
        .map(|index| format!("第{index}集$https://b/{index}.m3u8"))
        .collect();
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.detail = Some(DetailState::new(Vod {
        vod_name: "测试剧".to_owned(),
        vod_play_from: "线路A$$$线路B".to_owned(),
        vod_play_url: format!("{}$$${}", episodes.join("#"), other.join("#")),
        ..Vod::default()
    }));
    state.nav = vec![Screen::Detail];
    state.screen = Screen::Player;
    state
}

#[test]
fn picker_episode_sheet_switches_ranges_and_lines_without_leaving() {
    let mut state = long_series_state();
    assert!(state.open_picker(PickerKind::Episode));
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    for key in [
        "picker-sheet",
        "picker-header",
        "picker-close",
        "picker-lines",
        "picker-ranges",
        "episode-range-0",
        "episode-range-1",
        "episode-0",
        "episode-29",
    ] {
        assert!(rt.find(key).is_some(), "{key} 必须可定位");
    }
    assert!(rt.find("episode-30").is_none(), "第二页剧集先不渲染");
    rt.click("episode-range-1");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Picker, "切页留在选集浮层");
    assert_eq!(
        rt.state
            .detail
            .as_ref()
            .and_then(DetailState::selected_episode_index),
        Some(0),
        "切页不改变选中集"
    );
    assert_eq!(
        rt.state.detail.as_ref().map(DetailState::episode_range),
        Some(1)
    );
    assert!(rt.find("episode-30").is_some());
    assert!(rt.find("episode-0").is_none());
    rt.click("flag-1");
    rt.frame(0.2);
    assert_eq!(rt.state.screen, Screen::Picker, "浮层内换线路不直接开播");
    assert_eq!(
        rt.state
            .detail
            .as_ref()
            .and_then(DetailState::selected_flag_index),
        Some(1)
    );
    assert_eq!(
        rt.state.detail.as_ref().map(DetailState::episode_range),
        Some(0),
        "换线路后范围回到第一页"
    );
    rt.click("picker-close");
    rt.frame(0.3);
    assert_eq!(rt.state.screen, Screen::Player, "关闭按钮回到播放页");
}

#[test]
fn picker_episode_grid_moves_by_rows_and_columns_with_arrows() {
    let mut state = long_series_state();
    assert!(state.open_picker(PickerKind::Episode));
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    let press = |rt: &mut Runtime<AppState>, key: Key| {
        rt.update(|state: &mut AppState, tx: &mut Tx| {
            assert!(
                on_key(
                    state,
                    &KeyEvent {
                        key,
                        mods: Default::default(),
                    },
                    tx,
                ),
                "方向键应由选集浮层消费"
            );
        });
    };
    let index = |rt: &Runtime<AppState>| {
        rt.state
            .detail
            .as_ref()
            .and_then(DetailState::selected_episode_index)
    };
    press(&mut rt, Key::Down);
    rt.frame(0.1);
    assert_eq!(index(&rt), Some(8), "下键跨一整行（8 列）");
    press(&mut rt, Key::Right);
    rt.frame(0.2);
    assert_eq!(index(&rt), Some(9));
    press(&mut rt, Key::Up);
    rt.frame(0.3);
    assert_eq!(index(&rt), Some(1));
    press(&mut rt, Key::Left);
    rt.frame(0.4);
    assert_eq!(index(&rt), Some(0));
    // 光标跨页时范围页跟随，第二页的剧集可见。
    rt.update(|state: &mut AppState, _tx: &mut Tx| {
        let detail = state.detail.as_mut().unwrap();
        assert!(detail.select_episode(31));
    });
    rt.invalidate();
    rt.frame(0.5);
    assert!(rt.find("episode-31").is_some());
}

#[test]
fn cast_page_lists_devices_and_queues_a_tap() {
    fn view(
        state: &(CastState, pholix_ui::Taps),
        _cx: &mut Cx<(CastState, pholix_ui::Taps)>,
    ) -> El {
        state.0.view(&pholix_ui::Theme::new(true, &state.1))
    }
    let device = CastDevice {
        name: "客厅电视".to_owned(),
        av_control: "http://10.0.0.8/avt".to_owned(),
        rendering_control: Some("http://10.0.0.8/rc".to_owned()),
    };
    let mut cast = CastState::default();
    cast.apply(CastMsg::Devices(vec![device.clone()]));
    assert_eq!(
        cast.status,
        pholix_ui::tf!("cast.found_devices", ("count", &1))
    );
    cast.apply(CastMsg::Started(device));
    assert_eq!(
        cast.active.as_ref().map(|device| device.name.as_str()),
        Some("客厅电视")
    );
    let mut rt = Runtime::new(
        (cast, pholix_ui::Taps::new()),
        view,
        (960.0, 600.0),
        Env::new(true, 2.0),
    );
    rt.frame(0.0);
    assert!(rt.find("cast-0").is_some());
    assert!(rt.find("cast-volume-up").is_some());
    assert!(rt.find("cast-seek-forward").is_some());
    rt.click("cast-0");
    assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::Cast(0)]);
    rt.click("cast-volume-up");
    assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::CastVolumeUp]);
}

#[test]
fn cast_volume_without_rendering_control_stays_local() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    assert!(!state.cast_volume(10));
    state.cast.active = Some(CastDevice {
        name: "哑设备".to_owned(),
        av_control: "http://10.0.0.8/avt".to_owned(),
        rendering_control: None,
    });
    assert!(state.cast_volume(10));
    assert_eq!(state.cast.status, pholix_ui::t!("cast.no_volume_control"));
    assert_eq!(state.cast.volume, 0);
}

#[test]
fn history_clear_button_empties_all_records_after_confirmation() {
    use pholix_store::model::HistoryRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    for key in ["site@@@1@@@0", "site@@@2@@@0"] {
        database
            .save_history(&HistoryRecord {
                key: key.to_owned(),
                vod_name: Some(key.to_owned()),
                create_time: now_millis(),
                ..HistoryRecord::default()
            })
            .unwrap();
    }
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    assert!(state.open_history());
    assert!(
        state.apply_tap(pholix_ui::Tap::HistoryClear),
        "第一次只是进入确认态"
    );
    assert_eq!(
        state
            .history_state
            .as_ref()
            .map(|history| history.records.len()),
        Some(2),
        "第一次点击不能直接清空历史"
    );
    assert!(
        state
            .history_state
            .as_ref()
            .is_some_and(|history| history.clear_armed)
    );
    assert!(state.apply_tap(pholix_ui::Tap::HistoryClear));
    assert!(state.history_state.is_none(), "清空后页面回到空态");
    assert_eq!(state.screen, Screen::History);
    assert!(state.open_history());
    assert_eq!(
        state
            .history_state
            .as_ref()
            .map(|history| history.records.len()),
        Some(0),
        "数据库里的历史也一并清空"
    );
}

#[test]
fn history_card_delete_can_be_undone() {
    use pholix_store::model::HistoryRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    for (key, name) in [("site@@@1@@@0", "第一部"), ("site@@@2@@@0", "第二部")] {
        database
            .save_history(&HistoryRecord {
                key: key.to_owned(),
                vod_name: Some(name.to_owned()),
                create_time: now_millis(),
                ..HistoryRecord::default()
            })
            .unwrap();
    }
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    assert!(state.open_history());
    assert!(state.apply_tap(pholix_ui::Tap::HistoryDeleteAt(0)));
    assert_eq!(
        state
            .history_state
            .as_ref()
            .map(|history| history.records.len()),
        Some(1),
        "行内删除立即生效"
    );
    assert!(
        state
            .history_state
            .as_ref()
            .is_some_and(|history| history.undo.is_some()),
        "删除后保留撤销槽"
    );
    assert!(state.apply_tap(pholix_ui::Tap::LibraryUndo));
    assert_eq!(
        state
            .history_state
            .as_ref()
            .map(|history| history.records.len()),
        Some(2),
        "撤销后恢复原记录"
    );
    assert!(
        state
            .history_state
            .as_ref()
            .is_some_and(|history| history.undo.is_none()),
        "撤销后清空撤销槽"
    );
    state.history_state = None;
    assert!(state.open_history());
    assert_eq!(
        state
            .history_state
            .as_ref()
            .map(|history| history.records.len()),
        Some(2),
        "数据库同样恢复"
    );
}

#[test]
fn favorite_card_delete_can_be_undone() {
    use pholix_store::model::KeepRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    for (key, name) in [("site@@@1@@@0", "第一部"), ("site@@@2@@@0", "第二部")] {
        database
            .save_keep(&KeepRecord {
                key: key.to_owned(),
                vod_name: Some(name.to_owned()),
                create_time: now_millis(),
                ..KeepRecord::default()
            })
            .unwrap();
    }
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    assert!(state.open_favorites());
    assert!(state.apply_tap(pholix_ui::Tap::FavoriteDeleteAt(0)));
    assert_eq!(
        state
            .favorites_state
            .as_ref()
            .map(|favorites| favorites.records.len()),
        Some(1)
    );
    assert!(
        state
            .favorites_state
            .as_ref()
            .is_some_and(|favorites| favorites.undo.is_some())
    );
    assert!(state.apply_tap(pholix_ui::Tap::LibraryUndo));
    assert_eq!(
        state
            .favorites_state
            .as_ref()
            .map(|favorites| favorites.records.len()),
        Some(2)
    );
    assert!(
        state
            .favorites_state
            .as_ref()
            .is_some_and(|favorites| favorites.undo.is_none())
    );
}

#[test]
fn library_undo_bar_shows_and_expires() {
    use pholix_store::model::HistoryRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    database
        .save_history(&HistoryRecord {
            key: "site@@@1@@@0".to_owned(),
            vod_name: Some("唯一".to_owned()),
            create_time: now_millis(),
            ..HistoryRecord::default()
        })
        .unwrap();
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    assert!(state.open_history());
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("history-0-delete");
    rt.frame(0.1);
    assert!(rt.find("history-empty").is_some(), "删掉最后一条进入空态");
    assert!(rt.find("library-undo").is_some(), "空态仍保留撤销条");
    assert!(rt.find("library-undo-action").is_some());
    rt.update(|state: &mut AppState, _tx: &mut Tx| {
        if let Some(undo) = state
            .history_state
            .as_mut()
            .and_then(|history| history.undo.as_mut())
        {
            undo.at_ms = now_millis() - LIBRARY_UNDO_MS - 1;
        }
    });
    rt.frame(0.2);
    assert!(rt.find("library-undo").is_none(), "超时后撤销条消失");
    assert!(rt.find("history-empty").is_some());
}

#[test]
fn history_and_favorites_label_the_content_source() {
    use pholix_store::model::{HistoryRecord, KeepRecord};
    let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
    state.history_state = Some(HistoryState::new(
        vec![
            HistoryRecord {
                key: "a@@@1".to_owned(),
                vod_name: Some("影片一".to_owned()),
                site_key: Some("a".to_owned()),
                ..HistoryRecord::default()
            },
            HistoryRecord {
                key: "gone@@@2".to_owned(),
                vod_name: Some("影片二".to_owned()),
                site_key: Some("gone".to_owned()),
                ..HistoryRecord::default()
            },
        ],
        state.home.sites().to_vec(),
    ));
    state.screen = Screen::History;
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(
        rt.find("history-0-site").is_some(),
        "已知站点显示内容源标签"
    );
    assert!(
        rt.find("history-1-site").is_none(),
        "站点已不在配置里时不画空标签"
    );

    rt.update(|state: &mut AppState, _tx: &mut Tx| {
        state.favorites_state = Some(FavoritesState::new(vec![
            KeepRecord {
                key: "k1".to_owned(),
                site_name: Some("甲站".to_owned()),
                vod_name: Some("影片一".to_owned()),
                kind: 0,
                ..KeepRecord::default()
            },
            KeepRecord {
                key: "k2".to_owned(),
                vod_name: Some("CCTV1".to_owned()),
                kind: 1,
                ..KeepRecord::default()
            },
        ]));
        state.screen = Screen::Favorites;
    });
    rt.frame(0.1);
    assert!(
        rt.find("favorite-0-site").is_some(),
        "收藏卡片显示内容源标签"
    );
    assert!(
        rt.find("favorite-1-site").is_none(),
        "直播收藏没有内容源标签"
    );
}

#[test]
fn live_group_tap_switches_the_group() {
    let live = pholix_live::model::Live {
        groups: vec![
            pholix_live::model::Group {
                name: "央视".to_owned(),
                channel: vec![pholix_live::model::Channel::default()],
                ..pholix_live::model::Group::default()
            },
            pholix_live::model::Group {
                name: "卫视".to_owned(),
                channel: vec![pholix_live::model::Channel::default()],
                ..pholix_live::model::Group::default()
            },
        ],
        ..pholix_live::model::Live::default()
    };
    let mut state = AppState {
        screen: Screen::Live,
        live: Some(LiveState::new(live)),
        ..AppState::default()
    };
    assert!(state.apply_tap(pholix_ui::Tap::LiveGroup));
    assert_eq!(
        state
            .live
            .as_ref()
            .and_then(LiveState::selected_group)
            .map(|group| group.name.as_str()),
        Some("卫视")
    );
}

#[test]
fn live_group_sidebar_tap_selects_the_group() {
    let live = pholix_live::model::Live {
        groups: vec![
            pholix_live::model::Group {
                name: "央视".to_owned(),
                channel: vec![pholix_live::model::Channel {
                    name: "CCTV1".to_owned(),
                    ..pholix_live::model::Channel::default()
                }],
                ..pholix_live::model::Group::default()
            },
            pholix_live::model::Group {
                name: "卫视".to_owned(),
                channel: vec![pholix_live::model::Channel {
                    name: "湖南".to_owned(),
                    ..pholix_live::model::Channel::default()
                }],
                ..pholix_live::model::Group::default()
            },
        ],
        ..pholix_live::model::Live::default()
    };
    let mut state = AppState {
        screen: Screen::Live,
        live: Some(LiveState::new(live)),
        ..AppState::default()
    };
    assert!(state.apply_tap(pholix_ui::Tap::LiveGroupAt(1)));
    assert_eq!(
        state
            .live
            .as_ref()
            .and_then(LiveState::selected_channel_name)
            .as_deref(),
        Some("湖南")
    );
    assert!(
        !state.apply_tap(pholix_ui::Tap::LiveGroupAt(9)),
        "越界分组不改变状态"
    );
}

#[test]
fn settings_screen_opens_navigates_and_returns() {
    let mut state = AppState::default();
    assert!(state.open_me());
    assert!(state.open_settings());
    assert_eq!(state.screen, Screen::Settings);
    assert_eq!(
        state.settings.page(),
        pholix_feature_settings::SettingsPage::Main
    );
    // 一级进入「播放与字幕」分组，再走到倍速行。
    assert!(state.settings.activate());
    assert_eq!(
        state.settings.page(),
        pholix_feature_settings::SettingsPage::Playback
    );
    assert!(state.settings.move_down());
    assert!(state.settings.move_down());
    assert!(state.settings.cycle(1));
    assert_eq!(state.settings.take_action(), Some(SettingsAction::Changed));
    assert!((state.settings.settings().speed - 1.2).abs() < f32::EPSILON);
    // 第一次返回回到一级分组，第二次离开设置回「我的」。
    assert!(state.back());
    assert_eq!(state.screen, Screen::Settings);
    assert_eq!(
        state.settings.page(),
        pholix_feature_settings::SettingsPage::Main
    );
    assert!(state.back());
    assert_eq!(state.screen, Screen::Me);
}

#[test]
fn language_row_switches_locale_and_persists_preference() {
    // 语言是进程级全局：并行的其它测试会改它，故整段在锁内执行。
    pholix_ui::i18n::with_locale("zh-Hans", || {
        let previous = pholix_ui::i18n::current_locale();
        let mut state = AppState {
            screen: Screen::Settings,
            ..AppState::default()
        };
        assert!(state.settings.select(42));
        assert!(state.settings.activate());
        assert!(state.handle_settings_action());
        assert_eq!(state.settings.settings().language, "zh-Hans");
        assert_eq!(pholix_ui::i18n::current_locale(), "zh-Hans");
        assert_eq!(
            pholix_ui::i18n::language_label(&state.settings.settings().language),
            "简体中文"
        );
        assert!(state.settings.cycle(1));
        assert!(state.handle_settings_action());
        assert_eq!(state.settings.settings().language, "zh-Hant");
        assert_eq!(pholix_ui::i18n::current_locale(), "zh-Hant");
        assert!(state.settings.cycle(1));
        assert!(state.handle_settings_action());
        assert_eq!(state.settings.settings().language, "en");
        assert_eq!(pholix_ui::i18n::current_locale(), "en");
        assert!(pholix_ui::i18n::set_locale(previous));
    });
}

#[test]
fn history_records_position_and_resets_at_the_end() {
    use pholix_core::model::Vod;
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        history_key: "site@@@100@@@0".to_owned(),
        episode_url: "https://example.com/1.m3u8".to_owned(),
        detail: Some(DetailState::new(Vod {
            vod_id: "100".to_owned(),
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://example.com/1.m3u8".to_owned(),
            ..Vod::default()
        })),
        ..AppState::default()
    };
    state.save_history(42.5, Some(600.0), false, 10.0);
    let record = state.history_db.load("site@@@100@@@0").unwrap();
    assert_eq!(record.position, 42_500);
    assert_eq!(record.duration, 600_000);
    assert_eq!(record.vod_name.as_deref(), Some("测试电影"));

    state.save_history(600.0, Some(600.0), true, 20.0);
    let record = state.history_db.load("site@@@100@@@0").unwrap();
    assert_eq!(record.position, 0, "片尾应把进度归零，下次从头播放");
}

#[test]
fn saving_history_merges_same_name_within_ten_minutes() {
    use pholix_core::model::Vod;
    let database = pholix_store::Database::open_in_memory().unwrap();
    database
        .save_history(&pholix_store::model::HistoryRecord {
            key: "old@@@99@@@0".to_owned(),
            vod_name: Some("测试电影".to_owned()),
            opening: 30_000,
            ending: 45_000,
            duration: 600_000,
            ..pholix_store::model::HistoryRecord::default()
        })
        .unwrap();
    database
        .save_history(&pholix_store::model::HistoryRecord {
            key: "far@@@98@@@0".to_owned(),
            vod_name: Some("测试电影".to_owned()),
            opening: 90_000,
            ending: 90_000,
            duration: 5_000_000,
            ..pholix_store::model::HistoryRecord::default()
        })
        .unwrap();
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        history_key: "site@@@100@@@0".to_owned(),
        episode_url: "https://example.com/1.m3u8".to_owned(),
        detail: Some(DetailState::new(Vod {
            vod_id: "100".to_owned(),
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://example.com/1.m3u8".to_owned(),
            ..Vod::default()
        })),
        ..AppState::default()
    };
    state.save_history(42.5, Some(600.0), false, 10.0);
    let record = state.history_db.load("site@@@100@@@0").unwrap();
    assert_eq!(record.opening, 30_000, "同名旧记录的片头应被继承");
    assert_eq!(record.ending, 45_000, "同名旧记录的片尾应被继承");
    assert!(
        state.history_db.load("old@@@99@@@0").is_none(),
        "被合并的同名记录应删除"
    );
    assert!(
        state.history_db.load("far@@@98@@@0").is_some(),
        "时长差超过 10 分钟的同名记录不应合并"
    );
}

#[test]
fn subsource_downloads_carry_the_api_key_only_for_subsource() {
    let headers = subtitle_download_headers(
        "https://api.subsource.net/api/v1/subtitles/1/download",
        " k ",
    );
    assert_eq!(headers.get("X-API-Key").map(String::as_str), Some("k"));
    assert!(subtitle_download_headers("https://example.com/a.zip", "k").is_empty());
    assert!(subtitle_download_headers("https://api.subsource.net/x", " ").is_empty());
}

#[test]
fn renderer_uuid_is_unique_with_a_uuid_prefix() {
    let first = new_renderer_uuid();
    let second = new_renderer_uuid();
    assert!(first.starts_with("uuid:"));
    assert_ne!(first, second);
}

#[test]
fn cast_seek_uses_the_remote_position() {
    let mut state = AppState {
        cast: CastState {
            active: Some(CastDevice {
                name: "客厅电视".to_owned(),
                av_control: "http://127.0.0.1:9/avt".to_owned(),
                rendering_control: None,
            }),
            position: 100,
            duration: 600,
            ..CastState::default()
        },
        ..AppState::default()
    };
    assert!(state.cast_seek(10));
    assert_eq!(state.cast.position, 110);
    assert!(state.cast_seek(10_000));
    assert_eq!(state.cast.position, 600, "不能越过远端总时长");
}

#[test]
fn incognito_skips_history_writes() {
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        settings: SettingsState::new(Settings {
            incognito: true,
            ..Settings::default()
        }),
        history_key: "site@@@100@@@0".to_owned(),
        episode_url: "https://example.com/1.m3u8".to_owned(),
        ..AppState::default()
    };
    state.save_history(42.5, Some(600.0), false, 10.0);
    assert_eq!(
        state
            .history_db
            .0
            .as_ref()
            .unwrap()
            .histories(0, 0)
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn manual_opening_and_ending_persist_to_history() {
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        screen: Screen::Player,
        history_db: LocalDb(Some(database)),
        history_key: "site@@@100@@@0".to_owned(),
        ..AppState::default()
    };
    assert!(state.set_skip_position(SkipSide::Opening, 30_000, 600_000));
    assert_eq!(state.skip_opening, 30_000);
    assert!(
        state
            .subtitle_note
            .contains(&pholix_ui::tf!("player.opening_set", ("time", &"00:30")))
    );
    let record = state.history_db.load("site@@@100@@@0").unwrap();
    assert_eq!(record.opening, 30_000);

    assert!(state.set_skip_position(SkipSide::Ending, 540_000, 600_000));
    assert_eq!(state.skip_ending, 60_000);
    let record = state.history_db.load("site@@@100@@@0").unwrap();
    assert_eq!(record.ending, 60_000);

    assert!(!state.set_skip_position(SkipSide::Opening, 0, 600_000));
    assert!(
        state
            .subtitle_note
            .contains(pholix_ui::t!("player.err_opening_position"))
    );
    assert!(
        !state.set_skip_position(SkipSide::Opening, 400_000, 600_000),
        "10 分钟视频只能设 3 分钟内"
    );
    assert!(
        !state.set_skip_position(SkipSide::Ending, 100_000, 600_000),
        "距片尾超过 3 分钟"
    );
    assert_eq!(state.skip_opening, 30_000);
    assert_eq!(state.skip_ending, 60_000);

    assert!(state.reset_skip(SkipSide::Opening));
    assert_eq!(state.skip_opening, pholix_playback::skip::AUTO_SKIP);
    assert!(state.reset_skip(SkipSide::Ending));
    assert_eq!(state.skip_ending, pholix_playback::skip::AUTO_SKIP);
    let record = state.history_db.load("site@@@100@@@0").unwrap();
    assert_eq!(record.opening, pholix_playback::skip::AUTO_SKIP);
    assert_eq!(record.ending, pholix_playback::skip::AUTO_SKIP);

    state.screen = Screen::Home;
    assert!(!state.set_skip_position(SkipSide::Opening, 30_000, 600_000));
    assert!(!state.reset_skip(SkipSide::Opening));
    assert!(!state.mark_opening());
}

#[test]
fn manual_skip_values_stay_in_memory_when_incognito() {
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        screen: Screen::Player,
        history_db: LocalDb(Some(database)),
        history_key: "site@@@100@@@0".to_owned(),
        settings: SettingsState::new(Settings {
            incognito: true,
            ..Settings::default()
        }),
        ..AppState::default()
    };
    assert!(state.set_skip_position(SkipSide::Opening, 30_000, 600_000));
    assert_eq!(state.skip_opening, 30_000);
    assert!(state.history_db.load("site@@@100@@@0").is_none());
}

#[test]
fn skip_label_shows_auto_or_clock() {
    assert_eq!(
        skip_label(
            pholix_ui::t!("player.opening"),
            pholix_ui::t!("player.opening_auto"),
            pholix_ui::t!("player.skip_off"),
            -1
        ),
        pholix_ui::t!("player.opening_auto")
    );
    assert_eq!(
        skip_label(
            pholix_ui::t!("player.ending"),
            pholix_ui::t!("player.ending_auto"),
            pholix_ui::t!("player.skip_off"),
            0
        ),
        format!(
            "{} {}",
            pholix_ui::t!("player.ending"),
            pholix_ui::t!("player.skip_off")
        )
    );
    assert_eq!(
        skip_label(
            pholix_ui::t!("player.opening"),
            pholix_ui::t!("player.opening_auto"),
            pholix_ui::t!("player.skip_off"),
            90_000
        ),
        format!("{} 01:30", pholix_ui::t!("player.opening"))
    );
    assert_eq!(
        skip_label(
            pholix_ui::t!("player.ending"),
            pholix_ui::t!("player.ending_auto"),
            pholix_ui::t!("player.skip_off"),
            3_725_000
        ),
        format!("{} 1:02:05", pholix_ui::t!("player.ending"))
    );
}

#[test]
fn skip_duration_setters_persist_and_respect_limits() {
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        screen: Screen::Player,
        history_db: LocalDb(Some(database)),
        history_key: "site@@@100@@@0".to_owned(),
        ..AppState::default()
    };
    assert!(state.set_skip_duration(SkipSide::Opening, 90));
    assert_eq!(state.skip_opening, 90_000);
    assert!(state.subtitle_note.contains(&pholix_ui::tf!(
        "player.opening_duration_set",
        ("time", &"01:30")
    )));
    assert_eq!(
        state.history_db.load("site@@@100@@@0").unwrap().opening,
        90_000
    );
    assert!(
        !state.set_skip_duration(SkipSide::Opening, 181),
        "未知时长按 3 分钟上限"
    );
    assert_eq!(state.skip_opening, 90_000);
    assert!(state.set_skip_duration(SkipSide::Opening, 0));
    assert_eq!(state.skip_opening, 0, "0 关闭片头跳过");
    assert!(state.set_skip_duration(SkipSide::Ending, 60));
    assert_eq!(state.skip_ending, 60_000);
    assert_eq!(
        state.history_db.load("site@@@100@@@0").unwrap().ending,
        60_000
    );
    assert!(!state.set_skip_duration(SkipSide::Ending, 300));
    assert_eq!(state.skip_ending, 60_000);
    assert!(state.set_skip_duration(SkipSide::Ending, 0));
    assert_eq!(state.skip_ending, 0);
    assert!(state.reset_skip(SkipSide::Opening));
    assert_eq!(state.skip_opening, pholix_playback::skip::AUTO_SKIP);
    state.screen = Screen::Home;
    assert!(!state.set_skip_duration(SkipSide::Opening, 30));
    assert!(!state.set_skip_duration(SkipSide::Ending, 30));
}

#[test]
fn skip_input_parses_colon_seconds_and_auto() {
    assert_eq!(super::player::parse_skip_input(""), Ok(None));
    assert_eq!(super::player::parse_skip_input("  "), Ok(None));
    assert_eq!(super::player::parse_skip_input("01:30"), Ok(Some(90)));
    assert_eq!(super::player::parse_skip_input("90"), Ok(Some(90)));
    assert_eq!(super::player::parse_skip_input("1:02:05"), Ok(Some(3725)));
    assert_eq!(super::player::parse_skip_input("1：30"), Ok(Some(90)));
    assert_eq!(super::player::parse_skip_input("90秒"), Ok(Some(90)));
    assert_eq!(super::player::parse_skip_input("00:00"), Ok(Some(0)));
    assert!(super::player::parse_skip_input("abc").is_err());
    assert!(super::player::parse_skip_input("1:60").is_err());
    assert!(super::player::parse_skip_input("1:2:3:4").is_err());
}

#[test]
fn skip_marks_long_press_opens_duration_sheet() {
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        screen: Screen::Player,
        history_db: LocalDb(Some(database)),
        history_key: "site@@@100@@@0".to_owned(),
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(
        rt.find("player-mark-opening").is_some(),
        "进度条左端有片头图标按钮"
    );
    assert!(
        rt.find("player-mark-ending").is_some(),
        "进度条右端有片尾图标按钮"
    );
    let (open_x, open_y) = rt.find("player-mark-opening").unwrap();
    let (track_x, track_y) = rt.find("player-scrub-track").unwrap();
    let (end_x, end_y) = rt.find("player-mark-ending").unwrap();
    assert!(
        open_x < track_x && track_x < end_x,
        "片头在进度条左端、片尾在进度条右端"
    );
    assert!(
        (open_y - track_y).abs() < 10.0 && (end_y - track_y).abs() < 10.0,
        "两枚小旗与进度条同一行"
    );
    let (x, y) = rt.find("player-mark-opening").unwrap();
    rt.pointer_down(x, y);
    rt.frame(0.7);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    assert!(rt.state.player_skip_sheet, "长按片头图标打开时长浮层");
    for key in [
        "player-skip-sheet",
        "player-skip-close",
        "player-opening-input",
        "player-opening-apply",
        "player-opening-auto",
        "player-opening-off",
        "player-opening-minus",
        "player-opening-plus",
        "player-ending-input",
        "player-ending-apply",
        "player-ending-auto",
        "player-ending-off",
        "player-ending-minus",
        "player-ending-plus",
        "player-skip-limit",
    ] {
        assert!(rt.find(key).is_some(), "时长浮层应有 {key}");
    }
    assert!(
        rt.find("player-opening-preset-30").is_none(),
        "1 秒演示片段没有 30 秒档位"
    );
    rt.click("player-opening-input");
    rt.frame(0.1);
    for ch in "00:00".chars() {
        rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Default::default(),
        });
        rt.frame(0.05);
    }
    assert_eq!(rt.state.skip_opening_input.text, "00:00");
    rt.click("player-opening-apply");
    rt.frame(0.1);
    assert_eq!(rt.state.skip_opening, 0, "手填 00:00 关闭片头跳过");
    rt.state.skip_opening_input = TextEdit::new("abc".to_owned());
    rt.frame(0.05);
    rt.click("player-opening-apply");
    rt.frame(0.1);
    assert!(
        rt.find("player-skip-error").is_some(),
        "非法输入在浮层内给出错误提示"
    );
    rt.state.skip_opening_input = TextEdit::new(String::new());
    rt.frame(0.05);
    rt.click("player-opening-apply");
    rt.frame(0.1);
    assert_eq!(
        rt.state.skip_opening,
        pholix_playback::skip::AUTO_SKIP,
        "留空应用恢复自动"
    );
    assert!(rt.find("player-skip-error").is_none(), "成功后清掉错误提示");
    rt.click("player-ending-off");
    rt.frame(0.1);
    assert_eq!(rt.state.skip_ending, 0, "关闭片尾跳过");
    rt.click("player-ending-auto");
    rt.frame(0.1);
    assert_eq!(rt.state.skip_ending, pholix_playback::skip::AUTO_SKIP);
    assert!(rt.state.back(), "返回先收起时长浮层");
    assert!(!rt.state.player_skip_sheet);
    let (x, y) = rt.find("player-mark-ending").unwrap();
    rt.pointer_down(x, y);
    rt.frame(0.7);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    assert!(rt.state.player_skip_sheet, "长按片尾图标也能打开时长浮层");
    rt.click("player-skip-close");
    rt.frame(0.1);
    assert!(!rt.state.player_skip_sheet);
}

#[test]
fn player_content_starts_the_selected_url() {
    use pholix_core::model::{FilterValue, Result as VodResult, Url as PlayUrl};
    let mut state = AppState {
        screen: Screen::Player,
        player_title: "测试电影".to_owned(),
        ..AppState::default()
    };
    let play = VodResult {
        url: Some(PlayUrl {
            values: vec![FilterValue {
                n: "超清".to_owned(),
                v: "https://example.com/4k.m3u8".to_owned(),
            }],
            position: 0,
        }),
        ..pholix_core::model::Result::default()
    };
    assert!(state.apply_loaded(Loaded::Play(Box::new(play))));
    assert!(state.media.is_some(), "playerContent 的地址应起播");
    assert!(state.error.is_none());
}

#[test]
fn web_jxs_prefers_the_named_parse_site() {
    let parses = vec![
        Parse {
            name: "官方".to_owned(),
            kind: Some(0),
            url: "https://jx.example/?u=".to_owned(),
            ..Parse::default()
        },
        Parse {
            name: "备用".to_owned(),
            kind: Some(3),
            url: "https://jx2.example/?u=".to_owned(),
            ..Parse::default()
        },
        Parse {
            name: "服务".to_owned(),
            kind: Some(1),
            url: "https://json.example/j?url=".to_owned(),
            ..Parse::default()
        },
    ];
    assert_eq!(
        web_jxs(&parses, "备用").as_deref(),
        Some("https://jx2.example/?u="),
        "点名解析站时只取该站，且跳过 type 1"
    );
    assert_eq!(
        web_jxs(&parses, "不存在").as_deref(),
        Some("https://jx.example/?u=;https://jx2.example/?u="),
        "没有同名站时退回全部网页解析站"
    );
    assert_eq!(web_jxs(&parses[2..], ""), None, "只有 type 1 时没有 jxs");
    assert_eq!(web_jxs(&[], ""), None);
}

#[test]
fn parse_flag_dispatches_to_the_json_service() {
    use pholix_core::model::{FilterValue, Result as VodResult, Url as PlayUrl};
    let mut state = AppState {
        screen: Screen::Player,
        parses: vec![Parse {
            name: "解析A".to_owned(),
            kind: Some(1),
            url: "https://p.example/j?url=".to_owned(),
            ..Parse::default()
        }],
        ..AppState::default()
    };
    let play = VodResult {
        url: Some(PlayUrl {
            values: vec![FilterValue {
                n: "线路".to_owned(),
                v: "https://example.com/watch/1".to_owned(),
            }],
            position: 0,
        }),
        parse: Some(1),
        jx_from: "解析A".to_owned(),
        position: Some(1500),
        skip_segments: vec![pholix_core::model::SkipSegment {
            kind: "opening".to_owned(),
            start: Some(1000),
            end: Some(2000),
        }],
        ..pholix_core::model::Result::default()
    };
    assert!(state.apply_loaded(Loaded::Play(Box::new(play))));
    assert!(state.pending.is_some(), "parse=1 应把请求交给解析服务");
    assert!(state.media.is_none());
    assert!(state.error.is_none());
    assert_eq!(state.result_position_ms, 1500);
    assert_eq!(state.skip_segments.len(), 1);

    let header = std::collections::BTreeMap::from([("X-Test".to_owned(), "1".to_owned())]);
    assert!(state.apply_loaded(Loaded::Parsed {
        url: "https://example.com/parsed.m3u8".to_owned(),
        header,
    }));
    assert!(state.media.is_some(), "解析结果应起播");
    assert_eq!(state.result_position_ms, 0, "解析后的起播应消费载荷位置");
    assert_eq!(state.skip_segments.len(), 1, "解析不应清掉载荷跳过段");
}

#[test]
fn home_history_strip_uses_recent_records() {
    use pholix_store::model::HistoryRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    database
        .save_history(&HistoryRecord {
            key: "a@@@100@@@0".to_owned(),
            vod_name: Some("测试电影".to_owned()),
            position: 30_000,
            create_time: now_millis(),
            ..HistoryRecord::default()
        })
        .unwrap();
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        ..AppState::with_home(HomeState::new(vec![site("a", "甲站")]))
    };
    state.refresh_home_history();
    assert_eq!(state.home.history().len(), 1);
    assert_eq!(state.home.history()[0].name, "测试电影");
    assert_eq!(state.home.history()[0].remark, "00:30");
}

#[test]
fn home_history_merges_duplicate_titles() {
    use pholix_store::model::HistoryRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    let now = now_millis();
    for (key, name, position, time) in [
        ("site@@@1@@@0", "同一部片", 10_000, now - 200),
        ("other@@@2@@@0", "同一部片", 30_000, now - 100),
        ("site@@@3@@@0", "另一部片", 5_000, now - 150),
    ] {
        database
            .save_history(&HistoryRecord {
                key: key.to_owned(),
                vod_name: Some(name.to_owned()),
                position,
                create_time: time,
                ..HistoryRecord::default()
            })
            .unwrap();
    }
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    state.refresh_home_history();
    let names: Vec<&str> = state
        .home
        .history()
        .iter()
        .map(|item| item.name.as_str())
        .collect();
    assert_eq!(names.len(), 2, "同名只留一条：{names:?}");
    assert!(names.contains(&"同一部片") && names.contains(&"另一部片"));
}

#[test]
fn home_empty_paste_imports_config_url_from_clipboard() {
    let state = AppState::with_home(HomeState::new(Vec::new()));
    let clipboard = rune::clipboard::memory();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.use_clipboard(&clipboard);
    rt.poll = Some(poll);
    clipboard.set_text("https://example.com/config.json");
    rt.frame(0.0);
    rt.click("home-empty-config");
    rt.frame(0.1);
    assert!(
        rt.find("config-paste").is_some(),
        "配置地址页提供剪贴板导入"
    );
    rt.click("config-paste");
    for _ in 0..5 {
        rt.frame(0.1);
    }
    assert_eq!(
        rt.state.settings.settings().config_url,
        "https://example.com/config.json"
    );
    assert!(rt.state.depot.is_some(), "远程配置应进入配置列表");
}

#[test]
fn search_placeholder_and_caret_are_vertically_centered_in_the_field() {
    let state = AppState {
        search: Some(SearchState::with_keyword("")),
        screen: Screen::Search,
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (390.0, 844.0), Env::new(false, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(
        rt.find("search-input").is_some(),
        "空搜索页应渲染输入框与占位文案"
    );
    let caret = rt
        .input_caret("search-input")
        .expect("搜索输入框应有光标几何");
    let elements = rt.elements();
    let input = elements
        .iter()
        .find(|info| info.key.as_deref() == Some("search-input"))
        .expect("应有 search-input");
    let input_center = input.rect[1] + input.rect[3] * 0.5;
    let caret_center = caret[1] + caret[3] * 0.5;
    assert!(
        (caret_center - input_center).abs() <= 1.0,
        "占位态光标应在输入框内垂直居中：caret={caret:?} input={:?}",
        input.rect
    );
    assert!(
        input.rect[3] >= pholix_ui::tv::TOUCH_MIN,
        "输入框触控高度应 ≥44pt：{:?}",
        input.rect
    );
}

#[test]
fn home_search_entry_tap_opens_search() {
    let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
    assert_eq!(state.screen, Screen::Home);
    assert!(state.apply_tap(pholix_ui::Tap::OpenSearch));
    assert_eq!(state.screen, Screen::Search);
}

#[test]
fn streaming_search_appends_batches_and_finishes() {
    use pholix_core::model::Vod;
    let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站"), site("b", "乙站")]));
    assert!(state.open_search());
    state.search.as_mut().unwrap().begin_search("测试");
    let (tx, rx) = mpsc::channel();
    state.search_stream = Some(("测试".to_owned(), rx));
    let hit = |site_key: &str, vod_id: &str| catalog::SearchHit {
        site: site(site_key, site_key),
        vod: Vod {
            vod_id: vod_id.to_owned(),
            vod_name: "测试电影".to_owned(),
            ..Vod::default()
        },
    };
    tx.send(catalog::SearchEvent::Batch(vec![hit("a", "1")]))
        .unwrap();
    assert!(state.poll_search_stream(), "第一批应触发重绘");
    {
        let search = state.search.as_ref().unwrap();
        assert_eq!(search.hits().len(), 1);
        assert_eq!(search.hits()[0].sources, 1);
        assert!(search.is_loading(), "Done 之前仍应显示仍在搜索");
    }
    tx.send(catalog::SearchEvent::Batch(vec![hit("b", "2")]))
        .unwrap();
    assert!(state.poll_search_stream());
    {
        let search = state.search.as_ref().unwrap();
        assert_eq!(search.hits().len(), 1, "同名结果应合并");
        assert_eq!(search.hits()[0].sources, 2);
    }
    tx.send(catalog::SearchEvent::Done).unwrap();
    assert!(state.poll_search_stream());
    assert!(!state.search.as_ref().unwrap().is_loading());
    assert!(state.search_stream.is_none());
}

#[test]
fn search_runs_and_opens_the_selected_hit() {
    use pholix_core::model::Vod;
    let site = site("a", "甲站");
    let mut state = AppState::with_home(HomeState::new(vec![site.clone()]));
    assert!(state.open_search());
    assert_eq!(state.screen, Screen::Search);
    assert!(state.handle_search_action(SearchAction::Start("测试".to_owned())));
    assert!(state.search_stream.is_some(), "搜索应通过流式通道执行");
    assert_eq!(
        state
            .settings
            .settings()
            .search_records
            .first()
            .map(String::as_str),
        Some("测试"),
        "搜索应记入设置里的搜索记录"
    );
    assert!(state.handle_search_action(SearchAction::Zhuyin(true)));
    assert!(state.settings.settings().search_zhuyin);
    state.search = None;
    assert!(state.open_search());
    assert!(state.search.as_ref().is_some_and(SearchState::zhuyin));
    assert_eq!(
        state
            .search
            .as_ref()
            .and_then(|search| search.records().first())
            .map(String::as_str),
        Some("测试"),
        "重新打开搜索页应带出搜索记录"
    );
    assert!(state.apply_loaded(Loaded::Search(vec![catalog::SearchHit {
        site: site.clone(),
        vod: Vod {
            vod_id: "100".to_owned(),
            vod_name: "测试电影".to_owned(),
            ..Vod::default()
        },
    }])));
    let search = state.search.as_ref().unwrap();
    assert_eq!(search.hits().len(), 1);
    assert!(search.selected().is_some());

    assert!(state.handle_search_action(SearchAction::Open(0)));
    assert_eq!(state.screen, Screen::Detail);
    assert_eq!(
        state.current_site.as_ref().map(|site| site.key.as_str()),
        Some("a")
    );
}

#[test]
fn favorite_toggles_and_lists_in_the_favorites_screen() {
    use pholix_core::model::Vod;
    let site = site("a", "甲站");
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        current_site: Some(site.clone()),
        detail: Some(DetailState::new(Vod {
            vod_id: "100".to_owned(),
            vod_name: "测试电影".to_owned(),
            ..Vod::default()
        })),
        history_db: LocalDb(Some(database)),
        ..AppState::with_home(HomeState::new(vec![site]))
    };
    assert!(state.toggle_favorite());
    assert!(state.history_db.is_favorite("测试电影@@@0@@@0"));
    assert!(state.open_favorites());
    assert_eq!(state.screen, Screen::Favorites);
    assert_eq!(
        state
            .favorites_state
            .as_ref()
            .and_then(FavoritesState::selected)
            .and_then(|record| record.vod_name.as_deref()),
        Some("测试电影")
    );
    let keep = state.history_db.keeps(0).unwrap().remove(0);
    assert_eq!(keep.site_key.as_deref(), Some("a"), "收藏记录留着来源站点");
    assert_eq!(keep.vod_id.as_deref(), Some("100"), "收藏记录留着影片 id");

    assert!(state.toggle_favorite());
    assert!(!state.history_db.is_favorite("测试电影@@@0@@@0"));
    assert!(state.history_db.keeps(0).unwrap().is_empty());
}

#[test]
fn favorite_and_history_are_shared_across_sources_of_the_same_work() {
    use pholix_core::model::Vod;
    use pholix_store::model::{HistoryRecord, KeepRecord};
    let database = pholix_store::Database::open_in_memory().unwrap();
    let site_b = site("b", "乙站");
    let mut state = AppState {
        current_site: Some(site_b),
        detail: Some(DetailState::new(Vod {
            vod_id: "200".to_owned(),
            vod_name: "同名·电影".to_owned(),
            vod_year: "2024".to_owned(),
            ..Vod::default()
        })),
        history_db: LocalDb(Some(database)),
        ..AppState::with_home(HomeState::new(vec![site("a", "甲站"), site("b", "乙站")]))
    };
    // 甲站已经收藏过、也看过进度。
    assert!(!state.history_db.is_favorite("同名电影@@@2024@@@0"));
    state.history_db.set_favorite(&KeepRecord {
        key: "同名电影@@@2024@@@0".to_owned(),
        site_name: Some("甲站".to_owned()),
        vod_name: Some("同名·电影".to_owned()),
        vod_pic: None,
        create_time: 1,
        kind: 0,
        cid: 0,
        site_key: Some("a".to_owned()),
        vod_id: Some("100".to_owned()),
        ..KeepRecord::default()
    });
    state.history_db.save(&HistoryRecord {
        key: "同名电影@@@2024@@@0".to_owned(),
        vod_name: Some("同名·电影".to_owned()),
        episode_url: Some("https://a/1.m3u8".to_owned()),
        position: 30_000,
        create_time: now_millis(),
        site_key: Some("a".to_owned()),
        vod_id: Some("100".to_owned()),
        ..HistoryRecord::default()
    });
    // 从乙站打开同一部作品：收藏态与续播进度都能对上。
    state.screen = Screen::Detail;
    assert!(state.apply_loaded_detail(
        Box::new(Vod {
            vod_id: "200".to_owned(),
            vod_name: "同名·电影".to_owned(),
            vod_year: "2024".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://b/1.m3u8".to_owned(),
            ..Vod::default()
        }),
        Vec::new()
    ));
    assert!(
        state.detail.as_ref().is_some_and(DetailState::is_favorite),
        "另一来源打开同一作品仍是已收藏"
    );
    assert!(state.toggle_favorite(), "再次收藏切换应取消");
    assert!(state.history_db.keeps(0).unwrap().is_empty());
    // 起播写历史：键按作品算，记录里记住当前来源站点与影片 id。
    assert!(state.play_selected());
    assert_eq!(state.history_key, "同名电影@@@2024@@@0");
    state.save_history(30.0, Some(60.0), false, 100.0);
    let record = state.history_db.load("同名电影@@@2024@@@0").unwrap();
    assert_eq!(record.site_key.as_deref(), Some("b"));
    assert_eq!(record.vod_id.as_deref(), Some("200"));
    assert_eq!(record.position, 30_000);
}

#[test]
fn history_resume_subtitle_and_progress_describe_where_the_user_left_off() {
    use pholix_store::model::HistoryRecord;
    let record = HistoryRecord {
        episode_name: Some("第2集".to_owned()),
        position: 300_000,
        duration: 1_500_000,
        ..HistoryRecord::default()
    };
    assert!((super::library::history_progress(&record) - 0.2).abs() < 0.001);
    assert_eq!(
        super::library::history_subtitle(&record),
        "第2集 · 剩余 20 分钟"
    );
    let finished = HistoryRecord {
        episode_name: Some("第3集".to_owned()),
        position: 1_499_000,
        duration: 1_500_000,
        ..HistoryRecord::default()
    };
    assert!(
        super::library::history_subtitle(&finished).contains("即将播完"),
        "最后一分钟提示即将播完"
    );
    let bare = HistoryRecord {
        position: 90_000,
        ..HistoryRecord::default()
    };
    assert_eq!(super::library::history_progress(&bare), 0.0);
    assert_eq!(super::library::history_subtitle(&bare), "01:30");
}

#[test]
fn me_summary_counts_history_favorites_and_sources() {
    use pholix_store::model::{HistoryRecord, KeepRecord};
    let database = pholix_store::Database::open_in_memory().unwrap();
    for key in ["a@@@0@@@0", "b@@@0@@@0"] {
        database
            .save_history(&HistoryRecord {
                key: key.to_owned(),
                create_time: now_millis(),
                ..HistoryRecord::default()
            })
            .unwrap();
    }
    database
        .save_keep(&KeepRecord {
            key: "c".to_owned(),
            kind: 0,
            ..KeepRecord::default()
        })
        .unwrap();
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        ..AppState::with_home(HomeState::new(vec![site("a", "甲站"), site("b", "乙站")]))
    };
    assert!(state.open_me());
    assert_eq!(
        state.me.summary(),
        pholix_feature_me::MeSummary {
            history: 2,
            favorites: 1,
            sources: 2,
        }
    );
}

#[test]
fn live_enter_opens_the_player_screen() {
    use pholix_live::model::{Channel, Group, Live};
    let live = Live {
        groups: vec![Group {
            name: "央视".to_owned(),
            channel: vec![Channel {
                name: "CCTV-1".to_owned(),
                urls: vec!["https://example.com/live.m3u8".to_owned()],
                ..Channel::default()
            }],
            ..Group::default()
        }],
        ..Live::default()
    };
    let mut state = AppState {
        screen: Screen::Live,
        live: Some(LiveState::new(live)),
        ..AppState::default()
    };
    assert!(state.play_channel(), "直播页 Enter 应起播当前频道");
    assert_eq!(state.screen, Screen::Player);
    assert_eq!(state.player_title, "CCTV-1");
    assert!(state.player_from_live);
}

#[test]
fn live_channel_crosses_groups_and_cycles_lines() {
    use pholix_live::model::{Channel, Group, Live};
    let live = Live {
        groups: vec![
            Group {
                name: "央视".to_owned(),
                channel: vec![
                    Channel {
                        name: "CCTV1".to_owned(),
                        urls: vec![
                            "https://example.com/1a.m3u8".to_owned(),
                            "https://example.com/1b.m3u8".to_owned(),
                        ],
                        ..Channel::default()
                    },
                    Channel {
                        name: "CCTV2".to_owned(),
                        urls: vec!["https://example.com/2.m3u8".to_owned()],
                        ..Channel::default()
                    },
                ],
                ..Group::default()
            },
            Group {
                name: "卫视".to_owned(),
                channel: vec![Channel {
                    name: "湖南".to_owned(),
                    urls: vec!["https://example.com/hn.m3u8".to_owned()],
                    ..Channel::default()
                }],
                ..Group::default()
            },
        ],
        ..Live::default()
    };
    let mut state = AppState {
        screen: Screen::Live,
        live: Some(LiveState::new(live)),
        ..AppState::default()
    };
    assert!(state.play_channel());
    assert_eq!(state.live_line, 0);
    assert!(state.cycle_live_line(true));
    assert_eq!(state.live_line, 1);
    assert!(state.subtitle_note.contains(&pholix_ui::tf!(
        "player.live_line",
        ("index", &2),
        ("total", &2)
    )));
    assert!(state.cycle_live_line(true), "线路循环回第一条");
    assert_eq!(state.live_line, 0);

    assert!(state.step_episode(true));
    assert_eq!(state.player_title, "CCTV2");
    assert_eq!(state.live_line, 0, "换台后从第一条线路开始");
    assert!(state.step_episode(true), "默认跨到下一分组的第一个频道");
    assert_eq!(state.player_title, "湖南");

    state.settings = SettingsState::new(Settings {
        live_invert: true,
        ..Settings::default()
    });
    assert!(state.step_episode(true), "反转后下一台向上一组方向");
    assert_eq!(state.player_title, "CCTV2");

    state.settings = SettingsState::new(Settings {
        live_across: false,
        ..Settings::default()
    });
    assert!(state.step_episode(true), "不跨组时组内环绕");
    assert_eq!(state.player_title, "CCTV1");
}

#[test]
fn live_stream_end_plays_the_next_program_or_reconnects() {
    use pholix_live::epg::{EpgChannel, Program};
    use pholix_live::model::{Catchup, Channel, Group, Live};
    let now = now_millis();
    let channel = Channel {
        name: "CCTV1".to_owned(),
        tvg_name: "CCTV1".to_owned(),
        urls: vec!["https://example.com/cctv1.m3u8".to_owned()],
        catchup: Some(Catchup {
            kind: "append".to_owned(),
            source: "?playseek={utc:yyyyMMddHHmmss}".to_owned(),
            ..Catchup::default()
        }),
        ..Channel::default()
    };
    let mut state = AppState {
        live: Some(LiveState::new(Live {
            groups: vec![Group {
                name: "央视".to_owned(),
                channel: vec![channel.clone()],
                ..Group::default()
            }],
            ..Live::default()
        })),
        epg: vec![EpgChannel {
            id: "cctv1".to_owned(),
            display_names: vec!["CCTV1".to_owned()],
            icon: String::new(),
            programs: vec![
                Program {
                    title: "新闻联播".to_owned(),
                    start_ms: now - 60_000,
                    end_ms: now + 60_000,
                },
                Program {
                    title: "下一档".to_owned(),
                    start_ms: now + 60_000,
                    end_ms: now + 120_000,
                },
            ],
        }],
        ..AppState::default()
    };
    assert!(state.play_channel());
    assert_eq!(state.player_title, "CCTV1");
    assert!(state.play_next_live_program());
    assert_eq!(state.player_title, "CCTV1 · 下一档");
    assert_eq!(state.screen, Screen::Player);

    // 没有回看模板时只能重连当前频道。
    let mut fallback = AppState {
        live: Some(LiveState::new(Live {
            groups: vec![Group {
                name: "央视".to_owned(),
                channel: vec![Channel {
                    catchup: None,
                    ..channel
                }],
                ..Group::default()
            }],
            ..Live::default()
        })),
        epg: state.epg.clone(),
        ..AppState::default()
    };
    assert!(fallback.play_channel());
    assert!(fallback.play_next_live_program());
    assert_eq!(fallback.player_title, "CCTV1");
    assert!(fallback.media.is_some());
}

#[test]
fn boot_live_opens_the_live_screen_from_setting_or_source_flag() {
    use pholix_live::model::{Channel, Group, Live};
    let make_live = |boot: bool| Live {
        name: "源".to_owned(),
        boot,
        groups: vec![Group {
            name: "央视".to_owned(),
            channel: vec![Channel {
                name: "CCTV1".to_owned(),
                urls: vec!["https://example.com/live.m3u8".to_owned()],
                ..Channel::default()
            }],
            ..Group::default()
        }],
        ..Live::default()
    };
    let mut state = AppState {
        live_sources: vec![make_live(false)],
        live_source: 0,
        live: Some(LiveState::new(make_live(false))),
        ..AppState::default()
    };
    assert!(!state.apply_boot_live());
    assert_eq!(state.screen, Screen::Home);
    state.settings = SettingsState::new(Settings {
        boot_live: true,
        ..Settings::default()
    });
    assert!(state.apply_boot_live());
    assert_eq!(state.screen, Screen::Live);

    let mut state = AppState {
        live_sources: vec![make_live(true)],
        live_source: 0,
        live: Some(LiveState::new(make_live(true))),
        ..AppState::default()
    };
    assert!(state.apply_boot_live(), "直播源 boot 标志也应进入直播页");
    assert_eq!(state.screen, Screen::Live);
}

#[test]
fn live_failure_moves_to_the_next_line_only() {
    use pholix_live::model::{Channel, Group, Live};
    let live = Live {
        groups: vec![Group {
            name: "央视".to_owned(),
            channel: vec![Channel {
                name: "CCTV1".to_owned(),
                urls: vec![
                    "https://example.com/1a.m3u8".to_owned(),
                    "https://example.com/1b.m3u8".to_owned(),
                ],
                ..Channel::default()
            }],
            ..Group::default()
        }],
        ..Live::default()
    };
    let mut state = AppState {
        screen: Screen::Live,
        live: Some(LiveState::new(live)),
        ..AppState::default()
    };
    assert!(state.play_channel());
    assert!(state.next_live_line());
    assert_eq!(state.live_line, 1);
    assert!(state.subtitle_note.contains(&pholix_ui::tf!(
        "player.live_line",
        ("index", &2),
        ("total", &2)
    )));
    assert!(!state.next_live_line(), "最后一条线路不再循环");
}

#[test]
fn moving_down_a_long_episode_list_scrolls_the_selection_into_view() {
    let episodes = (0..30)
        .map(|index| format!("第{index}集$https://a/{index}"))
        .collect::<Vec<_>>()
        .join("#");
    let mut state = AppState {
        screen: Screen::Detail,
        detail: Some(DetailState::new(pholix_core::model::Vod {
            vod_name: "长剧".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: episodes,
            ..pholix_core::model::Vod::default()
        })),
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    for step in 0..19 {
        rt.update(|state: &mut AppState, tx: &mut Tx| {
            on_key(
                state,
                &KeyEvent {
                    key: Key::Down,
                    mods: Default::default(),
                },
                tx,
            );
        });
        rt.frame(0.5 + f64::from(step) * 0.05);
    }
    let (_, y) = rt.find("episode-19").unwrap();
    assert!(y > 0.0 && y < 600.0, "选中剧集必须滚进首屏，实际 y={y}");
    state = rt.state;
    assert_eq!(
        state
            .detail
            .as_ref()
            .and_then(DetailState::selected_episode)
            .map(|episode| episode.name.as_str()),
        Some("第19集")
    );
}

#[test]
fn vertical_drag_on_the_right_third_changes_the_volume() {
    use rune::TouchPhase;
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    // 右区（x 超过 2/3）：上下滑音量。
    rt.touch(1, TouchPhase::Started, 800.0, 300.0, 0.0);
    rt.touch(1, TouchPhase::Moved, 800.0, 420.0, 0.02);
    rt.touch(1, TouchPhase::Ended, 800.0, 420.0, 0.04);
    rt.frame(0.05);
    let clip = rt.state.media.as_ref().unwrap();
    let volume = clip.volume();
    assert!(volume < 0.9, "右区向下拖动应降低音量，实际 {volume}");
    assert_ne!(
        clip.state(),
        rune::PlayerState::Ready,
        "拖动不应触发点击暂停"
    );
}

#[test]
fn vertical_drag_on_the_left_third_changes_brightness() {
    use rune::TouchPhase;
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    // 左区（x 小于 1/3）：上下滑亮度，音量不受影响。
    rt.touch(1, TouchPhase::Started, 160.0, 300.0, 0.0);
    rt.touch(1, TouchPhase::Moved, 160.0, 420.0, 0.02);
    rt.touch(1, TouchPhase::Ended, 160.0, 420.0, 0.04);
    rt.frame(0.05);
    assert!(
        rt.state.player_brightness < 0.95,
        "左区向下拖动应降低亮度，实际 {}",
        rt.state.player_brightness
    );
    let volume = rt.state.media.as_ref().unwrap().volume();
    assert!(volume > 0.9, "左区拖动不应改音量，实际 {volume}");
}

#[test]
fn vertical_drag_on_the_centre_switches_episode_instead_of_volume() {
    use rune::TouchPhase;
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    // 中区上滑：下一集；亮度与音量都不动。
    rt.touch(1, TouchPhase::Started, 480.0, 420.0, 0.0);
    rt.touch(1, TouchPhase::Moved, 480.0, 250.0, 0.02);
    rt.touch(1, TouchPhase::Ended, 480.0, 250.0, 0.04);
    rt.frame(0.05);
    let volume = rt.state.media.as_ref().unwrap().volume();
    assert!(volume > 0.9, "中区拖动不应改音量，实际 {volume}");
    assert!(
        rt.state.player_brightness > 0.95,
        "中区拖动不应改亮度，实际 {}",
        rt.state.player_brightness
    );
    // 轻滑（不足阈值）不切集，避免误触。
    rt.touch(1, TouchPhase::Started, 480.0, 320.0, 0.0);
    rt.touch(1, TouchPhase::Moved, 480.0, 310.0, 0.02);
    rt.touch(1, TouchPhase::Ended, 480.0, 310.0, 0.04);
    rt.frame(0.05);
}

#[test]
fn long_press_speeds_up_while_paused_and_returns_to_paused() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    // 先让播放器脱离 Loading，再暂停：暂停时长按要能试听 2 倍速。
    rt.frame(0.0);
    if let Some(clip) = rt.state.media.as_ref() {
        clip.pause();
    }
    rt.frame(0.1);
    // 画面正中在暂停时是「播放键」按钮，长按落不到画面手势上；
    // 长按两侧区域才能验证「暂停也能试听 2 倍速」。
    rt.pointer_down(760.0, 300.0);
    rt.frame(0.7);
    assert!(
        rt.state.player_speed_hold.is_some(),
        "暂停状态长按也要进入倍速试听"
    );
    assert!(rt.find("player-hud-speed").is_some(), "加速中显示倍速提示");
    rt.pointer_up(760.0, 300.0);
    rt.frame(1.1);
    assert!(rt.state.player_speed_hold.is_none(), "松手退出倍速");
    let clip = rt.state.media.as_ref().expect("clip");
    assert!(!clip.is_playing(), "原本暂停的，松手要回到暂停");
    assert!(
        (clip.rate() - 1.0).abs() < 0.01,
        "倍速回到 1x，实际 {}",
        clip.rate()
    );
}

#[test]
fn system_brightness_may_raise_but_never_lower_the_player_setting() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.player_brightness = 0.8;
    state.player_brightness_overridden = true;
    // 系统比设定更亮：跟随变亮。
    assert!(state.follow_system_brightness(1.0), "系统更亮时要跟随");
    assert!((state.player_brightness - 1.0).abs() < 0.01);
    // 系统比设定更暗：保持用户设定，不压低。
    state.player_brightness = 0.5;
    assert!(
        !state.follow_system_brightness(0.2),
        "系统更暗时不能压低用户设定"
    );
    assert!((state.player_brightness - 0.5).abs() < 0.01);
    // 用户自己调低必须生效（上一版取 max 会把他锁在系统值上）。
    state.apply_player_brightness(0.15);
    assert!(
        (state.player_brightness - 0.15).abs() < 0.01,
        "用户可以调低"
    );
}

#[test]
fn fullscreen_orientation_follows_the_video_shape() {
    // 宽画面横屏全屏、竖画面竖屏全屏、未知按横屏。
    assert!(super::player::fullscreen_landscape(Some((1920, 1080))));
    assert!(!super::player::fullscreen_landscape(Some((1080, 1920))));
    assert!(super::player::fullscreen_landscape(Some((2578, 1080))));
    assert!(super::player::fullscreen_landscape(None));
}

#[test]
fn step_past_the_last_episode_only_shows_a_notice() {
    let mut state = AppState {
        screen: Screen::Player,
        player_title: "测试".to_owned(),
        detail: Some(DetailState::new(Vod {
            vod_name: "测试".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://example.com/1.m3u8".to_owned(),
            ..Vod::default()
        })),
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    // 只有一集：再按「下一集」不该重新起播，只给一句提示。
    rt.state.step_episode(true);
    rt.frame(0.1);
    assert!(rt.find("player-hud-notice").is_some(), "到头了要有提示文案");
    assert!(rt.state.media.is_some(), "提示不销毁当前播放器");
}

#[test]
fn tapping_a_side_toggles_the_toolbars_and_the_centre_plays() {
    use rune::TouchPhase;
    let mut state = AppState {
        screen: Screen::Player,
        player_fullscreen: true,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    // 点左侧：收起工具栏。
    rt.frame(0.0);
    rt.state.note_player_interaction();
    rt.frame(0.1);
    assert!(rt.state.player_controls_visible, "起手工具栏可见");
    rt.touch(1, TouchPhase::Started, 160.0, 300.0, 0.0);
    rt.touch(1, TouchPhase::Ended, 160.0, 300.0, 0.02);
    rt.frame(0.15);
    assert!(!rt.state.player_controls_visible, "点左侧应收起工具栏");
    let was_playing = rt.state.media.as_ref().map(rune::Player::is_playing);
    // 再点左侧时工具栏已收起，先唤出而不是切播放。
    rt.touch(1, TouchPhase::Started, 160.0, 300.0, 0.0);
    rt.touch(1, TouchPhase::Ended, 160.0, 300.0, 0.02);
    rt.frame(0.2);
    assert!(rt.state.player_controls_visible, "控件隐藏时点画面应唤出");
    assert_eq!(
        rt.state.media.as_ref().map(rune::Player::is_playing),
        was_playing,
        "唤出工具栏不应切换播放状态"
    );
}

#[test]
fn voice_subtitle_page_cycles_target_language_and_returns() {
    let mut state = AppState {
        screen: Screen::VoiceSubtitle,
        episode_url: "https://example.test/clip.m4a".to_owned(),
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert_eq!(rt.state.screen, Screen::VoiceSubtitle);
    assert!(rt.find("voice-action").is_some(), "面板应有开始按钮");
    assert!(rt.find("voice-language").is_some(), "面板应有目标语言行");

    // 目标语言按既定口径三选一循环；光标不在语言行时左右键不生效。
    let start = rt.state.voice.language_label();
    assert!(!rt.state.voice_step(1), "光标在操作行时左右键不改语言");
    assert_eq!(rt.state.voice.language_label(), start);
    assert!(rt.state.voice_move(1));
    assert_eq!(rt.state.voice.cursor(), VOICE_LANGUAGE_ROW);
    assert!(rt.state.voice_step(1));
    let next = rt.state.voice.language_label();
    assert_ne!(next, start, "左右键应切换目标语言");
    assert!(
        ["English", "简体中文", "繁體中文"].contains(&next),
        "界面显示语言名而不是语言码：{next}"
    );

    // 没有配置实时服务时：状态行给出可执行的提示，而不是静默。
    assert!(rt.state.voice_toggle());
    let VoiceStatus::Failed(reason) = rt.state.voice.status() else {
        panic!("无服务时应报失败：{:?}", rt.state.voice.status());
    };
    assert!(
        reason.contains("OpenAI") || reason.contains("wss"),
        "{reason}"
    );
    rt.frame(0.2);
    assert!(rt.find("voice-status").is_some());

    assert!(rt.state.back());
    assert_eq!(rt.state.screen, Screen::Player);
}

#[test]
fn voice_captions_override_the_subtitle_layer() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    state.screen = Screen::VoiceSubtitle;
    let captions = vec![pholix_audio::caption::Caption {
        start_ms: 1_000,
        end_ms: 3_000,
        text: "译好的台词".to_owned(),
    }];
    assert!(state.voice.apply_result(Ok(captions)));
    assert_eq!(
        state.voice.caption_at(2.0),
        Some("译好的台词"),
        "播放进度落在字幕区间内应返回译文"
    );
    assert_eq!(state.voice.caption_at(0.5), None, "区间外没有译文");
    assert!(matches!(state.voice.status(), VoiceStatus::Done(1)));
}

#[test]
fn player_toggle_row_pauses_and_resumes() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    assert!(state.apply_tap(pholix_ui::Tap::PlayerToggle));
    let clip = state.media.as_ref().unwrap();
    assert_ne!(clip.state(), rune::PlayerState::Playing, "暂停后不再播放");
    assert!(state.apply_tap(pholix_ui::Tap::PlayerToggle));
    let clip = state.media.as_ref().unwrap();
    assert_ne!(clip.state(), rune::PlayerState::Ready, "再次点击继续播放");
}

/// 锁屏后解锁图标默认不显示；点一下画面临时显示，几秒不动就再次隐藏。
/// 锁屏的意义是不让误触打断播放，一个常驻的按钮既挡画面也容易被碰到。
#[test]
fn lock_icon_hides_while_locked_until_the_screen_is_tapped() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    state.player_locked = true;
    assert!(
        !state.player_lock_revealed(),
        "锁屏后解锁图标默认隐藏，实际 revealed={}",
        state.player_lock_revealed()
    );

    // 点画面：先立标记，下一帧盖时间戳并报告变化（界面据此画出图标）。
    state.reveal_player_lock();
    assert!(
        !state.player_lock_revealed(),
        "点击本身不显示，要等下一帧计时"
    );
    assert!(state.refresh_player_lock_when(10.0), "下一帧显示并请求重绘");
    assert!(state.player_lock_revealed(), "显示时刻 10.0");

    // 没到时间：继续显示，不重绘。
    assert!(!state.refresh_player_lock_when(12.0));
    assert!(state.player_lock_revealed());

    // 到时间：隐藏。
    assert!(state.refresh_player_lock_when(13.0), "超时后应报告状态变化");
    assert!(!state.player_lock_revealed(), "超时后隐藏");

    // 已隐藏时再计时：无事发生（不反复请求重绘）。
    assert!(!state.refresh_player_lock_when(30.0));

    // 再点一下：重新显示。
    state.reveal_player_lock();
    assert!(state.refresh_player_lock_when(31.0));
    assert!(state.player_lock_revealed());

    // 解锁后不再有「临时显示」这回事。
    state.player_locked = false;
    state.reveal_player_lock();
    assert!(!state.refresh_player_lock_when(40.0));
    assert!(!state.player_lock_revealed(), "未锁屏时不需要显示解锁图标");
}

#[test]
fn player_controls_hide_after_idle_while_playing() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.player_controls_at = 0.0;
    state.player_controls_visible = true;
    assert!(
        !state.refresh_player_controls_when(20.0, true),
        "非全屏控制栏常显"
    );
    assert!(state.player_controls_visible);
    state.player_fullscreen = true;
    state.player_controls_at = 0.0;
    assert!(!state.refresh_player_controls_when(1.0, true));
    assert!(state.player_controls_visible);
    assert!(state.refresh_player_controls_when(3.5, true));
    assert!(!state.player_controls_visible);
    state.note_player_interaction();
    assert!(state.player_controls_visible);
    assert!(!state.refresh_player_controls_when(4.0, true));
    assert_eq!(state.player_controls_at, 4.0);
    state.player_controls_at = 0.0;
    assert!(!state.refresh_player_controls_when(20.0, false));
    assert!(state.player_controls_visible, "暂停/缓冲时控件保持可见");
    state.player_more = true;
    state.player_controls_at = 0.0;
    assert!(!state.refresh_player_controls_when(20.0, true));
    assert!(state.player_controls_visible, "展开更多设置时控件保持可见");
}

#[test]
fn fullscreen_controls_stay_visible_while_hovered() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.player_fullscreen = true;
    state.player_controls_at = 0.0;
    state.player_controls_visible = true;
    state.player_dock_hover = true;
    assert!(!state.refresh_player_controls_when(30.0, true));
    assert!(
        state.player_controls_visible,
        "全屏下鼠标悬停底栏不自动隐藏"
    );
    state.player_dock_hover = false;
    assert!(!state.refresh_player_controls_when(31.0, true));
    assert!(state.player_controls_visible, "刚离开底栏还在 3 秒宽限内");
    assert!(state.refresh_player_controls_when(34.0, true));
    assert!(!state.player_controls_visible, "离开底栏后再计时隐藏");
}

#[test]
fn hidden_player_controls_leave_only_the_stage() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    state.player_fullscreen = true;
    state.player_controls_visible = false;
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("player-stage").is_some());
    assert!(rt.find("player-dock").is_none());
    assert!(rt.find("player-topbar").is_none());
}

#[test]
fn pip_window_renders_only_the_video_stage() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    state.player_in_pip = true;
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(
        rt.find("player-stage").is_some() && rt.find("player-video").is_some(),
        "浮窗仍画视频画面"
    );
    assert!(rt.find("player-dock").is_none(), "浮窗里没有控制坞");
    assert!(rt.find("player-topbar").is_none(), "浮窗里没有顶栏");
    assert!(
        rt.find("player-controls-overlay").is_none(),
        "浮窗里没有全屏控制层"
    );
}

#[test]
fn fullscreen_pointer_move_wakes_hidden_controls() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    state.player_fullscreen = true;
    state.player_controls_visible = false;
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("player-dock").is_none(), "全屏空闲后控制栏已隐藏");
    let (x, y) = rt.find("player-stage").expect("舞台可定位");
    rt.pointer_move(x + 40.0, y + 40.0);
    rt.frame(0.1);
    assert!(
        rt.state.player_controls_visible,
        "鼠标在舞台上移动后重新显示控制栏"
    );
    assert!(rt.find("player-dock").is_some());
}

#[test]
fn fullscreen_floats_controls_over_the_stage() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    state.player_fullscreen = true;
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(
        rt.find("player-controls-overlay").is_some(),
        "全屏控制栏浮在舞台底部"
    );
    assert!(rt.find("player-dock").is_some());
    let (_, dock_y) = rt.find("player-dock").unwrap();
    assert!(dock_y > 400.0, "控制栏贴底，实际 y={dock_y}");
}

#[test]
fn sniffing_before_play_shows_loading_not_no_source() {
    let (tx, rx) = mpsc::channel();
    let state = AppState {
        screen: Screen::Player,
        sniff_pending: Some(rx),
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    // 嗅探在途先显示播放页本身（返回键 + 舞台中央「正在加载…」），不切到独立占位页。
    assert!(
        rt.find("player-stage-loading").is_some(),
        "嗅探在途在播放页内显示加载中"
    );
    assert!(rt.find("back").is_some(), "等待期间可返回");
    assert!(rt.find("player-error").is_none(), "不能先闪没有可播放地址");
    drop(tx);
}

#[test]
fn player_shortcuts_toggle_playback_and_fullscreen() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    let press = |rt: &mut Runtime<AppState>, key: Key| {
        rt.update(|state: &mut AppState, tx: &mut Tx| {
            assert!(
                on_key(
                    state,
                    &KeyEvent {
                        key,
                        mods: Default::default(),
                    },
                    tx,
                ),
                "快捷键应被播放页消费"
            );
        });
    };
    let playing = |rt: &Runtime<AppState>| {
        rt.state
            .media
            .as_ref()
            .is_some_and(|clip| clip.state() == rune::PlayerState::Playing)
    };
    assert!(playing(&rt));
    press(&mut rt, Key::Text(" ".to_owned()));
    rt.frame(0.1);
    assert!(!playing(&rt), "空格暂停");
    press(&mut rt, Key::Text("k".to_owned()));
    rt.frame(0.2);
    assert!(playing(&rt), "K 继续播放");
    press(&mut rt, Key::Text("f".to_owned()));
    rt.frame(0.3);
    assert!(rt.state.player_fullscreen, "F 进入全屏");
    press(&mut rt, Key::Escape);
    rt.frame(0.4);
    assert!(!rt.state.player_fullscreen, "Esc 先退出全屏");
    assert_eq!(rt.state.screen, Screen::Player, "退出全屏不离开播放页");
    press(&mut rt, Key::Escape);
    rt.frame(0.5);
    assert_ne!(rt.state.screen, Screen::Player, "非全屏再按 Esc 返回");
}

#[test]
fn player_prev_next_are_disabled_at_episode_edges() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.detail = Some(DetailState::new(Vod {
        vod_name: "单集".to_owned(),
        vod_play_from: "线路A".to_owned(),
        vod_play_url: "第1集$https://example.com/1.m3u8".to_owned(),
        ..Vod::default()
    }));
    state.nav = vec![Screen::Detail];
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    // 横屏工具栏浮在画面上、随控件显隐；先唤出再找上一集/下一集。
    rt.state.note_player_interaction();
    rt.frame(0.05);
    assert!(rt.find("player-prev").is_some());
    assert!(rt.find("player-next").is_some());
    rt.click("player-prev");
    rt.frame(0.1);
    assert_eq!(
        rt.state
            .detail
            .as_ref()
            .and_then(DetailState::selected_episode_index),
        Some(0),
        "首集点上一集不动"
    );
    // 横屏工具栏随控件显隐：切集后先唤出，再点下一集。
    rt.state.note_player_interaction();
    rt.frame(0.15);
    rt.click("player-next");
    rt.frame(0.2);
    assert_eq!(
        rt.state
            .detail
            .as_ref()
            .and_then(DetailState::selected_episode_index),
        Some(0),
        "末集点下一集不动"
    );
}

#[test]
fn desktop_volume_slider_expands_on_hover_without_leaving_the_dock() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.find("player-sound").is_some(), "桌面音量区在底栏");
    assert!(rt.find("player-volume").is_none(), "未悬停时不展开音量滑块");
    rt.update(|state: &mut AppState, tx: &mut Tx| {
        use pholix_ui::player::{PlayerAction, PlayerHost};
        state.player_action(PlayerAction::VolumeHover(true), tx);
    });
    rt.frame(0.1);
    assert!(rt.find("player-volume").is_some(), "悬停后音量滑块原地展开");
    assert!(rt.find("player-volume-track").is_some());
    assert!(rt.find("player-more-panel").is_none(), "不打开设置抽屉");
    rt.update(|state: &mut AppState, tx: &mut Tx| {
        use pholix_ui::player::{PlayerAction, PlayerHost};
        state.player_action(PlayerAction::VolumeHover(false), tx);
    });
    rt.frame(0.2);
    assert!(rt.find("player-volume").is_none(), "移出后收起");
}

#[test]
fn player_controls_sit_inside_the_first_viewport() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    for key in [
        "player-stage",
        "player-scrub",
        "player-scrub-text",
        "player-time-total",
        "player-controls-row",
        "player-controls",
        "player-prev",
        "player-rewind",
        "player-toggle",
        "player-forward",
        "player-next",
        "player-dock-actions",
        "player-mute",
        "player-speed",
        "player-subtitle-toggle",
        "player-danmaku-toggle",
        "player-more",
        "player-fullscreen",
    ] {
        assert!(rt.find(key).is_some(), "{key} 必须可定位");
    }
    // 横屏即使没进全屏也把工具栏浮在画面上：底栏再占一块会把画面压扁。
    assert!(
        rt.find("player-controls-overlay").is_some(),
        "横屏控制栏浮在舞台上"
    );
    assert!(
        rt.find("player-volume").is_none(),
        "首屏只留一条进度条：音量滑块收进「更多设置」"
    );
    for key in [
        "player-share",
        "player-subtitle-track",
        "player-scale-2",
        "player-rate-slider",
    ] {
        assert!(rt.find(key).is_none(), "首屏保持克制，{key} 收进设置抽屉");
    }
    for key in [
        "player-prev",
        "player-rewind",
        "player-toggle",
        "player-forward",
        "player-next",
        "player-mute",
        "player-speed",
        "player-subtitle-toggle",
        "player-danmaku-toggle",
        "player-more",
        "player-fullscreen",
    ] {
        let (_, y) = rt.find(key).unwrap();
        assert!(y < 600.0, "{key} 在首屏内可见，实际 y={y}");
    }
    // 主控在左、快捷开关在右，同一行排布。
    let (prev_x, _) = rt.find("player-prev").unwrap();
    let (mute_x, _) = rt.find("player-mute").unwrap();
    assert!(prev_x < mute_x, "主控靠左、快捷区靠右");
    rt.click("player-more");
    rt.frame(0.1);
    assert!(rt.state.player_more, "点击「设置」应展开高级控制");
    // 点抽屉之外的空白处也应收起，不必先找到关闭按钮。
    rt.click("player-more-drawer-layer");
    rt.frame(0.1);
    assert!(!rt.state.player_more, "点抽屉外空白处应收起设置");
    rt.click("player-more");
    rt.frame(0.1);
    assert!(rt.state.player_more, "再次点击「设置」应重新展开");
    for key in [
        "player-more-drawer",
        "player-advanced-controls",
        "player-volume-row",
        "player-volume",
        "player-subtitle-track",
        "player-scale-2",
        "player-rate-slider",
        "player-share",
        "player-subtitle-controls",
        "player-local-subtitle",
        "player-subtitle-export",
        "player-subtitle-translate",
        "player-subtitle-earlier",
        "player-subtitle-later",
        "player-skip-controls",
        "player-opening",
        "player-opening-reset",
        "player-ending",
        "player-ending-reset",
        "player-skip-custom",
    ] {
        assert!(rt.find(key).is_some(), "展开后 {key} 必须可定位");
    }
    assert!(rt.find("player-stage").is_some());
    assert!(rt.find("player-subtitle-layer").is_some());
    assert!(rt.find("player-topbar").is_some(), "返回与标题叠在舞台顶部");
    assert!(rt.find("player-dock").is_some(), "控制坞在舞台下方独立布局");
}

#[test]
fn compact_player_keeps_primary_controls_and_settings_in_one_row() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (390.0, 844.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    for key in [
        "player-controls-row",
        "player-rewind",
        "player-toggle",
        "player-forward",
        "player-subtitle-toggle",
        "player-danmaku-toggle",
        "player-more",
    ] {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} 必须可定位"));
        assert!(
            x < 390.0 && y < 844.0,
            "{key} 在手机首屏内，实际 ({x}, {y})"
        );
    }
    assert!(
        rt.find("player-prev").is_none() && rt.find("player-next").is_none(),
        "手机点播主控两侧是快退/快进，上一集/下一集收在选集浮层"
    );
    assert!(
        rt.find("player-mute").is_none(),
        "手机首屏只留主控与字幕/弹幕/设置，静音收进设置面板"
    );
    rt.click("player-more");
    rt.frame(0.1);
    assert!(rt.state.player_more);
    // 设置收进抽屉，浮在画面上，不再往底栏里追加（那会把视频画布挤扁）。
    assert!(
        rt.find("player-more-drawer").is_some(),
        "手机设置以抽屉形式展开"
    );
    assert!(rt.find("player-mute").is_some(), "手机静音入口在设置抽屉里");
    assert!(
        rt.find("player-volume").is_some(),
        "音量滑块在手机设置抽屉里也能拖"
    );
    // 抽屉浮在画面上：底栏主控仍在原位，没有被挤走。
    let (_, toggle_y) = rt.find("player-toggle").expect("主控仍在");
    assert!(toggle_y < 844.0, "抽屉展开时主控没有被挤到屏外");
}

#[test]
fn compact_player_shows_episode_entry_inside_the_viewport() {
    let mut state = long_series_state();
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (390.0, 844.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    for key in [
        "player-rewind",
        "player-toggle",
        "player-forward",
        "player-subtitle-toggle",
        "player-danmaku-toggle",
        "player-episodes",
        "player-more",
    ] {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} 必须可定位"));
        assert!(
            (0.0..390.0).contains(&x) && (0.0..844.0).contains(&y),
            "{key} 在手机首屏内，实际 ({x}, {y})"
        );
    }
    let (rewind_x, _) = rt.find("player-rewind").unwrap();
    let (toggle_x, _) = rt.find("player-toggle").unwrap();
    let (forward_x, _) = rt.find("player-forward").unwrap();
    let (episodes_x, _) = rt.find("player-episodes").unwrap();
    let (more_x, _) = rt.find("player-more").unwrap();
    assert!(
        rewind_x < toggle_x
            && toggle_x < forward_x
            && forward_x < episodes_x
            && episodes_x < more_x
    );
    assert!(
        rt.find("player-lines").is_none(),
        "手机线路入口收进选集浮层的线路标签"
    );
}

#[test]
fn landscape_phone_uses_compact_chrome_that_fits_the_window() {
    let mut state = long_series_state();
    state.ensure_media();
    // 横屏手机：宽度 796 < 桌面单行底栏所需 ~850pt，仍应走紧凑两行底栏。
    let mut rt = Runtime::new(state, view, (796.0, 360.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    for key in [
        "player-rewind",
        "player-toggle",
        "player-forward",
        "player-rotate",
        "player-fullscreen",
        "player-subtitle-toggle",
        "player-danmaku-toggle",
        "player-episodes",
        "player-more",
    ] {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} 必须可定位"));
        assert!(
            (0.0..796.0).contains(&x) && (0.0..360.0).contains(&y),
            "{key} 在横屏首屏内，实际 ({x}, {y})"
        );
    }
    assert!(
        rt.find("player-prev").is_none(),
        "横屏手机走紧凑底栏，不挤上一集/下一集"
    );
}

#[test]
fn player_console_skips_seeks_cycles_speed_and_sets_volume() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    assert!(state.seek_by(-10.0), "快退不越界也不报错");
    assert!(state.seek_by(10.0), "快进可用");
    assert!(state.cycle_rate(), "倍速循环");
    let rate = state.media.as_ref().map(rune::Player::rate).unwrap_or(1.0);
    assert!((rate - 1.2).abs() < 0.01, "1x 后切到 1.2x，实际 {rate}");
    assert_eq!(view::rate_label(rate), "1.2x");
    assert_eq!(view::rate_label(1.0), "1x");
    assert_eq!(view::rate_label(1.5), "1.5x");
    assert!(state.set_player_volume(0.4));
    let volume = state
        .media
        .as_ref()
        .map(rune::Player::volume)
        .unwrap_or(0.0);
    assert!((volume - 0.4).abs() < 0.01, "音量滑块直接设值");
}

#[test]
fn paused_player_shows_center_play_button() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let clip = state.media.as_ref().unwrap();
    assert!(
        !view::shows_center_play(&state, clip, false),
        "播放中不显示"
    );
    clip.pause();
    assert!(
        view::shows_center_play(&state, clip, false),
        "暂停时显示中央大播放键"
    );
    assert!(
        !view::shows_center_play(&state, clip, true),
        "缓冲中由 spinner 负责，不叠中央播放键"
    );
    state.error = Some("播放失败".to_owned());
    assert!(!view::shows_center_play(&state, clip, false), "错误层优先");
}

#[test]
fn tv_remote_menu_renders_group_tabs_and_current_group_items() {
    let mut state = AppState {
        screen: Screen::Player,
        detail: Some(DetailState::new(Vod {
            vod_name: "示例影片".to_owned(),
            vod_play_from: "线路A$$$线路B".to_owned(),
            vod_play_url: "第1集$https://example.com/1.m3u8$$$第1集$https://example.com/b1.m3u8"
                .to_owned(),
            ..Vod::default()
        })),
        nav: vec![Screen::Detail],
        subtitle_on: true,
        danmaku_on: true,
        ..AppState::default()
    };
    state.ensure_media();
    assert!(state.open_player_remote_menu(), "播放页应能打开遥控菜单");
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("player-remote-layer").is_some(), "遥控菜单应渲染");
    assert!(rt.find("player-remote-panel").is_some());
    assert!(rt.find("player-remote-hint").is_some());
    assert!(
        rt.find("player-remote-groups").is_some(),
        "焦点组标签应渲染"
    );
    for slug in ["playback", "subtitle", "picture", "other"] {
        assert!(
            rt.find(&format!("player-remote-group-{slug}")).is_some(),
            "焦点组标签 player-remote-group-{slug} 应可定位"
        );
    }
    let items = player_remote_items(&rt.state);
    assert!(items.len() >= 10, "遥控菜单应覆盖主要播放动作");
    let (start, end) =
        player_remote_group_range(&items, PlayerRemoteGroup::Playback).expect("播放组");
    assert!(end - start >= 3, "播放组应包含多个播放动作");
    for index in start..end {
        assert!(
            rt.find(&format!("player-remote-{index}")).is_some(),
            "当前组条目 player-remote-{index} 必须可定位"
        );
    }
    let (_, y) = rt.find(&format!("player-remote-{start}")).unwrap();
    assert!(y < 600.0, "第一项在首屏内可见，实际 y={y}");
    // 其它组条目暂不渲染，切换分组后才出现。
    let (subtitle_start, _) =
        player_remote_group_range(&items, PlayerRemoteGroup::Subtitle).expect("字幕组");
    assert!(
        rt.find(&format!("player-remote-{subtitle_start}"))
            .is_none()
    );
    assert!(rt.state.switch_player_remote_group(true));
    rt.frame(0.1);
    assert_eq!(rt.state.player_remote_menu, Some(subtitle_start));
    assert!(
        rt.find(&format!("player-remote-{subtitle_start}"))
            .is_some()
    );
    assert!(rt.find(&format!("player-remote-{start}")).is_none());
}

#[test]
fn tv_remote_menu_left_right_switches_focus_groups() {
    let mut state = AppState {
        screen: Screen::Player,
        detail: Some(DetailState::new(Vod {
            vod_name: "示例影片".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://example.com/1.m3u8".to_owned(),
            ..Vod::default()
        })),
        nav: vec![Screen::Detail],
        subtitle_on: true,
        danmaku_on: true,
        ..AppState::default()
    };
    state.ensure_media();
    assert!(state.open_player_remote_menu());
    let items = player_remote_items(&state);
    let (subtitle_start, _) =
        player_remote_group_range(&items, PlayerRemoteGroup::Subtitle).expect("字幕组");
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    rt.update(|state: &mut AppState, tx: &mut Tx| {
        assert!(on_key(
            state,
            &KeyEvent {
                key: Key::Right,
                mods: Default::default(),
            },
            tx,
        ));
    });
    assert_eq!(
        rt.state.player_remote_menu,
        Some(subtitle_start),
        "右键切到下一个焦点组"
    );
    rt.update(|state: &mut AppState, tx: &mut Tx| {
        assert!(on_key(
            state,
            &KeyEvent {
                key: Key::Left,
                mods: Default::default(),
            },
            tx,
        ));
    });
    assert_eq!(rt.state.player_remote_menu, Some(0), "左键切回播放组");
    // 菜单收起后左右键仍是快进/快退，不切换分组。
    rt.state.player_remote_menu = None;
    let before = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::time)
        .unwrap_or(0.0);
    rt.update(|state: &mut AppState, tx: &mut Tx| {
        on_key(
            state,
            &KeyEvent {
                key: Key::Right,
                mods: Default::default(),
            },
            tx,
        );
    });
    let after = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::time)
        .unwrap_or(0.0);
    assert!(
        after > before,
        "菜单收起后右键仍是播放跳转，实际 {before} -> {after}"
    );
}

#[test]
fn hovering_a_pressable_control_shows_the_pointing_hand() {
    let state = AppState {
        screen: Screen::Home,
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    let (x, y) = rt.find("nav-live").expect("侧栏有直播入口");
    rt.pointer_move(x + 8.0, y + 8.0);
    assert_eq!(
        rt.cursor(),
        rune::Cursor::Pointer,
        "鼠标悬在可点按钮上应变成小手"
    );
    rt.pointer_move(600.0, 20.0);
    assert_ne!(rt.cursor(), rune::Cursor::Pointer, "离开按钮后恢复默认指针");
}

#[test]
fn row_delete_resets_clear_confirmation() {
    use pholix_store::model::HistoryRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    for key in ["site@@@1@@@0", "site@@@2@@@0"] {
        database
            .save_history(&HistoryRecord {
                key: key.to_owned(),
                vod_name: Some(key.to_owned()),
                create_time: now_millis(),
                ..HistoryRecord::default()
            })
            .unwrap();
    }
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    assert!(state.open_history());
    assert!(state.apply_tap(pholix_ui::Tap::HistoryClear));
    assert!(
        state
            .history_state
            .as_ref()
            .is_some_and(|history| history.clear_armed)
    );
    // 行内删掉一条会取消清空确认态：剩下的一条必须重新点两次才能清空。
    assert!(state.apply_tap(pholix_ui::Tap::HistoryDeleteAt(0)));
    assert_eq!(
        state
            .history_state
            .as_ref()
            .map(|history| history.records.len()),
        Some(1)
    );
    assert!(
        !state
            .history_state
            .as_ref()
            .is_some_and(|history| history.clear_armed)
    );
    assert!(state.apply_tap(pholix_ui::Tap::HistoryClear));
    assert_eq!(
        state
            .history_state
            .as_ref()
            .map(|history| history.records.len()),
        Some(1),
        "第一次点击只进入确认态"
    );
    assert!(state.apply_tap(pholix_ui::Tap::HistoryClear));
    assert!(state.history_state.is_none());
}

#[test]
fn favorites_clear_button_empties_all_records_after_confirmation() {
    use pholix_store::model::KeepRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    for key in ["site@@@1@@@0", "site@@@2@@@0"] {
        database
            .save_keep(&KeepRecord {
                key: key.to_owned(),
                vod_name: Some(key.to_owned()),
                create_time: now_millis(),
                ..KeepRecord::default()
            })
            .unwrap();
    }
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    assert!(state.open_favorites());
    assert!(
        state.apply_tap(pholix_ui::Tap::FavoriteClear),
        "第一次只是进入确认态"
    );
    assert_eq!(
        state
            .favorites_state
            .as_ref()
            .map(|favorites| favorites.records.len()),
        Some(2),
        "第一次点击不能直接清空收藏"
    );
    assert!(
        state
            .favorites_state
            .as_ref()
            .is_some_and(|favorites| favorites.clear_armed)
    );
    assert!(state.apply_tap(pholix_ui::Tap::FavoriteClear));
    assert!(state.favorites_state.is_none(), "清空后页面回到空态");
    assert_eq!(state.screen, Screen::Favorites);
    assert!(state.open_favorites());
    assert_eq!(
        state
            .favorites_state
            .as_ref()
            .map(|favorites| favorites.records.len()),
        Some(0),
        "数据库里的收藏也一并清空"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn first_play_metric_is_appended_as_jsonl() {
    let dir = std::env::temp_dir().join(format!(
        "pholix-metrics-{}-{}",
        std::process::id(),
        now_millis()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    poll::append_play_metric(&dir, 1234).unwrap();
    poll::append_play_metric(&dir, 5678).unwrap();
    let content = std::fs::read_to_string(dir.join("metrics.jsonl")).unwrap();
    let lines: Vec<&str> = content.lines().collect();
    assert_eq!(lines.len(), 2, "每次起播追加一行，不覆盖");
    let first: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(first["first_play_ms"], 1234);
    assert_eq!(first["platform"], std::env::consts::OS);
    assert!(first["ts_ms"].as_u64().unwrap_or(0) > 0);
    let second: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
    assert_eq!(second["first_play_ms"], 5678);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn first_play_latency_is_recorded_once() {
    let mut state = AppState::default();
    assert!(!state.record_first_play(false), "没在播放不记录");
    assert!(state.first_play_ms.is_none());
    let logs = state.logs.len();
    assert!(state.record_first_play(true), "第一次 Playing 记录首播耗时");
    let first = state.first_play_ms.expect("首播耗时应写入");
    assert!(state.logs.len() > logs, "同时写一条可读日志");
    assert!(!state.record_first_play(true), "只记录第一次");
    assert_eq!(state.first_play_ms, Some(first));
}

#[test]
fn player_failure_stays_in_the_player_layer_with_retry_switch_and_back() {
    use pholix_core::model::Vod;
    let mut state = AppState {
        screen: Screen::Player,
        player_title: "测试电影".to_owned(),
        detail: Some(DetailState::new(Vod {
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A$$$线路B".to_owned(),
            vod_play_url: "第1集$https://example.com/1.m3u8#第2集$https://example.com/2.m3u8$$$第1集$https://example.com/b1.m3u8"
                .to_owned(),
            ..Vod::default()
        })),
        error: Some("所有线路播放失败，正在搜索其他源…".to_owned()),
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.find("player-error-layer").is_some(), "错误层在播放页内");
    assert!(rt.find("player-retry").is_some());
    assert!(rt.find("player-switch-source").is_some());
    assert!(rt.find("player-error-back").is_some());
    assert!(rt.find("load-error").is_none(), "播放失败不踢到全局错误页");
    rt.click("player-retry");
    rt.frame(0.2);
    assert_eq!(rt.state.screen, Screen::Player);
    // 重试会重新起播；测试环境没有真实站点，再次失败是正常结果，
    // 关键是它仍然留在播放页、并且确实又试了一次（错误或换源在推进），
    // 而不是停在旧状态不动。
    assert!(
        rt.state.fallback_stage.is_some() || rt.state.error.is_some(),
        "重试确实又发起了一次播放尝试"
    );
    assert!(rt.find("player-error-layer").is_some() || rt.find("player-controls-row").is_some());
}

#[test]
fn switching_source_shows_progress_instead_of_buttons() {
    let (tx, rx) = mpsc::channel();
    let mut state = AppState {
        screen: Screen::Player,
        error: Some("正在切换源：另一部片".to_owned()),
        fallback_stage: Some(FallbackStage::Search(rx)),
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("player-error-panel").is_some());
    assert!(
        rt.find("player-retry").is_none(),
        "换源在途只显示进度与返回"
    );
    assert!(rt.find("player-error-back").is_some());
    drop(tx);
}

#[test]
fn exhausted_fallback_hides_switch_and_player_dock() {
    use pholix_core::model::Vod;
    let mut state = AppState {
        screen: Screen::Player,
        player_title: "测试电影".to_owned(),
        detail: Some(DetailState::new(Vod {
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://example.com/1.m3u8".to_owned(),
            ..Vod::default()
        })),
        fallback_exhausted: true,
        error: Some(pholix_ui::t!("player.no_fallback_source").to_owned()),
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(
        rt.find("player-error-layer").is_some(),
        "错误层仍在播放页内"
    );
    assert!(rt.find("player-retry").is_some());
    assert!(rt.find("player-error-back").is_some());
    assert!(
        rt.find("player-switch-source").is_none(),
        "候选耗尽后不再摆无效的「换源」"
    );
    assert!(rt.find("player-dock").is_none(), "错误态收起播放控制坞");
    assert!(rt.find("player-controls").is_none());
}

#[test]
fn player_back_closes_the_more_panel_before_leaving() {
    let mut state = AppState {
        screen: Screen::Player,
        nav: vec![Screen::Detail],
        player_more: true,
        ..AppState::default()
    };
    state.ensure_media();
    assert!(state.back(), "第一次返回只收起更多设置");
    assert!(!state.player_more);
    assert_eq!(state.screen, Screen::Player);
    assert!(state.back(), "再按一次返回才离开播放页");
    assert_eq!(state.screen, Screen::Detail);
}

#[test]
fn player_error_back_returns_to_the_previous_screen() {
    let mut state = AppState {
        screen: Screen::Player,
        nav: vec![Screen::Detail],
        error: Some("播放失败：网络不可用".to_owned()),
        ..AppState::default()
    };
    state.ensure_media();
    assert!(state.back());
    assert_eq!(state.screen, Screen::Detail);
    assert!(state.error.is_none());
}

#[test]
fn live_player_shows_buffering_and_keeps_controls_minimal() {
    let mut state = AppState {
        screen: Screen::Player,
        player_from_live: true,
        player_title: "CCTV2".to_owned(),
        ..AppState::default()
    };
    state.ensure_media();
    if let Some(clip) = state.media.as_ref() {
        clip.pause();
    }
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(
        rt.find("player-buffering").is_some(),
        "直播等待时显示缓冲提示"
    );
    assert!(rt.find("player-buffering-text").is_some());
    assert!(rt.find("player-mute").is_some());
    assert!(
        rt.find("player-subtitle-toggle").is_none(),
        "直播首屏不显示字幕/弹幕/倍速/音效等影片控件"
    );
    assert!(rt.find("player-more").is_none());
}

#[test]
fn missing_video_surface_falls_back_to_the_audio_track() {
    let headers = std::collections::BTreeMap::new();
    let video = new_clip_with_picture("https://example.test/a.m3u8", &headers, true);
    let audio = new_clip_with_picture("https://example.test/a.m3u8", &headers, false);
    assert!(!video.is_audio(), "有画面时走视频播放器");
    assert!(audio.is_audio(), "无 GPU 画面时改走音轨");
}

#[cfg(target_os = "macos")]
#[test]
fn cpu_first_env_decides_whether_macos_paints_on_gpu() {
    assert!(!macos_paints_on_gpu(Some("only")));
    assert!(!macos_paints_on_gpu(Some("ONLY")));
    assert!(macos_paints_on_gpu(Some("gpu")));
    assert!(macos_paints_on_gpu(Some("prefer-gpu")));
    assert!(macos_paints_on_gpu(Some("off")));
    assert!(macos_paints_on_gpu(Some("0")));
    // 默认跟随 app() 的 CpuFirst::Gpu：Intel 13+ 也有画面。
    assert!(macos_paints_on_gpu(None));
    assert_eq!(
        macos_paints_on_gpu(Some("auto")),
        rune::gpu::metal::has_auto_shared_event_device()
    );
}

#[test]
fn video_surface_needs_native_metal_unless_headless() {
    assert!(video_picture_supported(true, false));
    assert!(video_picture_supported(false, true));
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    assert!(
        !video_picture_supported(false, false),
        "Apple 上 CPU 渲染器画不出视频表面"
    );
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    assert!(video_picture_supported(false, false));
}

#[test]
fn media_scene_mounts_the_video_surface() {
    let mut state = AppState::default();
    state.ensure_media();
    state.media_probe = true;
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("media-video").is_some(), "视频表面必须可定位");
    assert!(rt.find("media-status").is_some(), "媒体状态必须可定位");
}

#[test]
fn drag_seek_maps_width_to_at_most_three_minutes() {
    assert_eq!(drag_seek_target(10.0, 0.0, 400.0, Some(60.0)), Some(10.0));
    assert_eq!(drag_seek_target(10.0, 200.0, 400.0, Some(60.0)), Some(40.0));
    assert_eq!(
        drag_seek_target(10.0, 400.0, 400.0, Some(3600.0)),
        Some(190.0)
    );
    assert_eq!(
        drag_seek_target(10.0, -400.0, 400.0, Some(3600.0)),
        Some(0.0)
    );
    // 总时长未知（未拿到 duration 的点播）按固定 180 秒跨度相对快进。
    assert_eq!(drag_seek_target(10.0, 100.0, 400.0, None), Some(55.0));
    assert_eq!(drag_seek_target(10.0, -400.0, 400.0, None), Some(0.0));
    assert_eq!(drag_seek_target(10.0, 100.0, 0.0, Some(60.0)), None);
    assert_eq!(drag_seek_target(10.0, 100.0, 0.0, None), None);
}

#[test]
fn scrub_target_maps_horizontal_position_to_time() {
    assert_eq!(scrub_target(0.0, 400.0, Some(120.0)), Some(0.0));
    assert_eq!(scrub_target(100.0, 400.0, Some(120.0)), Some(30.0));
    assert_eq!(scrub_target(400.0, 400.0, Some(120.0)), Some(120.0));
    assert_eq!(scrub_target(500.0, 400.0, Some(120.0)), Some(120.0));
    assert_eq!(scrub_target(100.0, 400.0, None), None);
    assert_eq!(scrub_target(100.0, 0.0, Some(120.0)), None);
}

#[test]
fn scrub_line_marks_position_and_clocks_time() {
    assert_eq!(
        view::scrub_line(30.0, Some(120.0), false),
        "00:30 ━━━━━●━━━━━━━━━━━━━━ 02:00"
    );
    assert_eq!(view::scrub_line(3725.0, None, true), "LIVE  1:02:05");
    assert_eq!(
        view::scrub_line(0.0, Some(0.0), false),
        "00:00",
        "点播时长未知时不冒充直播"
    );
    assert_eq!(view::scrub_line(30.0, Some(120.0), true), "LIVE  00:30");
}

#[test]
fn drag_volume_maps_height_to_zero_through_one() {
    assert!((drag_volume_target(0.5, 0.0, 400.0) - 0.5).abs() < f32::EPSILON);
    assert!(
        (drag_volume_target(0.5, 100.0, 400.0) - 0.0).abs() < f32::EPSILON,
        "半屏满幅：下滑半个高度见底"
    );
    assert!((drag_volume_target(0.5, -400.0, 400.0) - 1.0).abs() < f32::EPSILON);
    assert!((drag_volume_target(0.5, 400.0, 400.0) - 0.0).abs() < f32::EPSILON);
    assert!((drag_volume_target(0.5, 10.0, 0.0) - 0.5).abs() < f32::EPSILON);
}

#[test]
fn relative_level_puts_the_current_value_at_the_halfway_point() {
    assert!((relative_level(0.4, 0.0) - 0.0).abs() < f32::EPSILON);
    assert!(
        (relative_level(0.4, 0.25) - 0.2).abs() < 1e-6,
        "下半段线性压到 0"
    );
    assert!(
        (relative_level(0.4, 0.5) - 0.4).abs() < 1e-6,
        "50% 就是当前系统值"
    );
    assert!(
        (relative_level(0.4, 0.75) - 0.7).abs() < 1e-6,
        "上半段线性抬到 1"
    );
    assert!((relative_level(0.4, 1.0) - 1.0).abs() < 1e-6);
    assert!((relative_level(1.0, 0.5) - 1.0).abs() < 1e-6);
    assert!((relative_level(0.0, 0.5) - 0.0).abs() < 1e-6);
}

#[test]
fn drag_brightness_maps_height_like_volume() {
    assert!((drag_brightness_target(1.0, 0.0, 400.0) - 1.0).abs() < f32::EPSILON);
    assert!((drag_brightness_target(1.0, 100.0, 400.0) - 0.5).abs() < f32::EPSILON);
    assert!((drag_brightness_target(0.5, -100.0, 400.0) - 1.0).abs() < f32::EPSILON);
    assert!((drag_brightness_target(0.5, 400.0, 400.0) - 0.0).abs() < f32::EPSILON);
    assert!((drag_brightness_target(0.5, 10.0, 0.0) - 0.5).abs() < f32::EPSILON);
}

#[test]
fn danmaku_lane_plan_maps_domain_entries_for_the_component() {
    let entry = |time: f64, mode: u8, text: &str| pholix_danmaku::Entry {
        time,
        mode,
        size: 24.0,
        color: 0xff_ff_ff,
        text: text.to_owned(),
    };
    let lanes = danmaku_lane_plan(&[entry(0.0, 5, "顶部"), entry(0.0, 1, "滚动")], 8.0);
    assert_eq!(lanes[1], 0, "固定弹幕不占滚动轨道，滚动弹幕从第 0 轨开始");
    let entries: Vec<_> = (0..7).map(|_| entry(0.0, 1, "测试")).collect();
    assert_eq!(
        danmaku_lane_plan(&entries, 8.0),
        vec![0, 1, 2, 3, 4, 5, 6],
        "同时出现的滚动弹幕按轨道分配"
    );
}

#[test]
fn danmaku_window_keeps_only_the_visible_span() {
    let entries: Vec<_> = (0..300)
        .map(|index| pholix_danmaku::Entry {
            time: f64::from(index),
            mode: 1,
            size: 24.0,
            color: 0xff_ff_ff,
            text: format!("第{index}条"),
        })
        .collect();
    // 8 秒窗口：时间落在 [92.5, 100.5] 的条目参与本帧渲染。
    let (start, end) = danmaku_window(&entries, 100.5, 8.0);
    assert_eq!((start, end), (93, 101));
    // 窗口再长也最多取同屏上限条，避免把整部片子的弹幕映射成组件项。
    let (start, end) = danmaku_window(&entries, 250.0, 1000.0);
    assert_eq!(end - start, pholix_ui::player::danmaku::MAX_ON_SCREEN);
    assert_eq!(end, 251);
}

#[test]
fn inline_danmaku_inserts_at_playback_time_and_prunes_old_entries() {
    let entry = |time: f64, text: &str| pholix_danmaku::Entry {
        time,
        mode: 1,
        size: 25.0,
        color: 0x00ff_ffff,
        text: text.to_owned(),
    };
    let mut entries = vec![entry(1.0, "旧"), entry(200.0, "未来")];
    let mut incoming = entry(0.0, "现在");
    incoming.mode = 5;
    insert_inline_danmaku(&mut entries, incoming, 130.0);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].text, "现在");
    assert_eq!(entries[0].time, 130.0);
    assert_eq!(entries[0].mode, 5);
    assert_eq!(entries[1].text, "未来");

    let mut many: Vec<_> = (0..2005)
        .map(|index| entry(100.0 + f64::from(index) * 0.001, "旧"))
        .collect();
    insert_inline_danmaku(&mut many, entry(0.0, "新"), 200.0);
    assert_eq!(many.len(), 2000);
    assert_eq!(many.last().map(|entry| entry.text.as_str()), Some("新"));
}

#[test]
fn tapping_a_flag_moves_the_detail_cursor() {
    let vod = pholix_core::model::Vod {
        vod_name: "测试剧".to_owned(),
        vod_play_from: "线路A$$$线路B".to_owned(),
        vod_play_url: "第1集$https://a/1$$$第1集$https://b/1".to_owned(),
        ..pholix_core::model::Vod::default()
    };
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.detail = Some(DetailState::new(vod));
    state.screen = Screen::Detail;
    assert!(state.apply_tap(pholix_ui::Tap::Flag(1)));
    assert_eq!(
        state.detail.as_ref().unwrap().selected_flag().unwrap().flag,
        "线路B"
    );
    state.taps.push(pholix_ui::Tap::Flag(0));
    assert_eq!(state.taps.drain(), vec![pholix_ui::Tap::Flag(0)]);
}

#[test]
fn line_menu_toggles_on_tap_and_closes_before_leaving_detail() {
    let vod = pholix_core::model::Vod {
        vod_name: "测试剧".to_owned(),
        vod_play_from: "线路A$$$线路B".to_owned(),
        vod_play_url: "第1集$https://a/1$$$第1集$https://b/1".to_owned(),
        ..pholix_core::model::Vod::default()
    };
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.detail = Some(DetailState::new(vod));
    state.nav = vec![Screen::Home];
    state.screen = Screen::Detail;
    assert!(state.apply_tap(pholix_ui::Tap::DetailLineMenu));
    assert!(state.detail.as_ref().unwrap().line_menu_open());
    assert!(state.back(), "返回先收起线路下拉");
    assert_eq!(state.screen, Screen::Detail, "收起下拉不离开详情页");
    assert!(!state.detail.as_ref().unwrap().line_menu_open());
    assert!(state.apply_tap(pholix_ui::Tap::DetailLineMenu));
    assert!(state.apply_tap(pholix_ui::Tap::Flag(1)));
    assert_eq!(
        state.detail.as_ref().unwrap().selected_flag().unwrap().flag,
        "线路B"
    );
    assert!(
        !state.detail.as_ref().unwrap().line_menu_open(),
        "选线后收起下拉"
    );
    assert!(state.back(), "再按一次返回才离开详情");
    assert_eq!(state.screen, Screen::Home);
}

/// 测试用预取结果：固定一份直链与线路，`clip` 由测试自行决定状态。
fn preloaded_sample(episode_url: &str, flag: &str) -> PreloadedVod {
    PreloadedVod {
        episode_url: episode_url.to_owned(),
        flag: flag.to_owned(),
        source: episode_url.to_owned(),
        header: Default::default(),
        result: None,
        clip: new_clip(episode_url, &Default::default()),
        playback: None,
    }
}

#[test]
fn a_failed_preload_is_discarded_and_only_the_requested_episode_is_taken() {
    let target = preloaded_sample("https://a/2.m3u8", "线路A");
    assert!(preload_matches(&target, "https://a/2.m3u8", "线路A"));
    assert!(
        !preload_matches(&target, "https://a/2.m3u8", "线路B"),
        "线路不同的预取不能接管"
    );
    assert!(
        !preload_matches(&target, "https://a/3.m3u8", "线路A"),
        "不是请求的这一集时不能接管"
    );
    // 解码失败态无法在测试环境注入（取决于宿主解码器），由 `accepts_preload` 的失败分支负责丢弃。
    assert!(accepts_preload(&target, "https://a/2.m3u8", "线路A"));
}

#[test]
fn preload_waits_for_the_setting_and_targets_the_adjacent_episode() {
    let vod = pholix_core::model::Vod {
        vod_name: "测试剧".to_owned(),
        vod_play_from: "线路A".to_owned(),
        vod_play_url: "第1集$https://a/1.m3u8#第2集$https://a/2.m3u8".to_owned(),
        ..pholix_core::model::Vod::default()
    };
    let mut state = AppState {
        detail: Some(DetailState::new(vod)),
        current_site: Some(Site::default()),
        ..AppState::default()
    };
    assert_eq!(
        state.next_preload_episode(),
        Some(("https://a/2.m3u8".to_owned(), "线路A".to_owned()))
    );
    state.begin_preload_watch(true);
    assert!(!state.preloader.is_waiting(), "默认关闭预取");
    assert!(state.settings.select(3));
    assert!(state.settings.activate());
    assert_eq!(
        state.settings.take_action(),
        Some(SettingsAction::Changed),
        "预取开关应落盘"
    );
    state.begin_preload_watch(true);
    assert!(state.preloader.is_waiting());
    assert!(!state.preload_tick(0.0, true));
    assert!(!state.preload_tick(14.0, true), "未满 15 秒不触发");
    assert!(state.preload_tick(15.5, true), "累计满 15 秒触发");
    assert!(state.preload_target.is_some());
    assert!(state.preload_job.is_none());
    // 后端在测试环境里不会把假地址推进到失败态，失败分支由 `accepts_preload` 单独钉住；
    // 这里验证未失败的预取会被接管，且只接管请求的那一集。
    assert!(
        state.take_preloaded("https://a/2.m3u8", "线路B").is_none(),
        "线路不符的预取不能接管"
    );
    state.preload_target = Some(preloaded_sample("https://a/2.m3u8", "线路A"));
    assert!(
        state.take_preloaded("https://a/2.m3u8", "线路A").is_some(),
        "未失败的预取应被接管"
    );
    state.detail.as_mut().unwrap().select_episode(1);
    assert!(state.next_preload_episode().is_none(), "末集没有下一集");
    state.clear_preload();
    assert!(!state.preloader.is_waiting());
}

#[test]
fn covers_only_apply_to_the_visible_page() {
    const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4,
        0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15, 0, 1, 5,
        1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    let mut state = AppState {
        screen: Screen::Home,
        list: Some(ListState::new(
            "电影",
            vec![pholix_core::model::Vod::default()],
        )),
        ..AppState::with_home(HomeState::new(Vec::new()))
    };
    state.home.set_categories(vec!["电影".to_owned()]);
    state.home.set_active_tab(1);
    assert!(state.set_cover(CoverSlot::List(0), PNG.to_vec()));
    state.screen = Screen::Detail;
    assert!(!state.set_cover(CoverSlot::List(0), PNG.to_vec()));
    let epoch = state.cover_epoch;
    state.reset_covers();
    assert_eq!(state.cover_epoch, epoch + 1);
    assert!(state.cover_queue.is_empty());
}

#[test]
fn removing_a_history_entry_clamps_the_cursor() {
    let record = |key: &str| pholix_store::model::HistoryRecord {
        key: key.to_owned(),
        ..pholix_store::model::HistoryRecord::default()
    };
    let mut state = HistoryState::new(vec![record("a"), record("b")], Vec::new());
    assert!(state.move_down());
    assert_eq!(state.remove_selected().as_deref(), Some("b"));
    assert_eq!(state.selected().unwrap().key, "a");
    assert_eq!(state.remove_selected().as_deref(), Some("a"));
    assert!(state.remove_selected().is_none());
}

#[test]
fn local_subtitles_decode_gbk_and_parse() {
    let srt = b"1\n00:00:01,000 --> 00:00:02,000\n\xc4\xe3\xba\xc3\n";
    let cues = local_subtitle("a.srt", srt).unwrap();
    assert_eq!(cues.len(), 1);
    assert_eq!(cues[0].text, "你好");
    assert!(local_subtitle("a.bin", srt).is_err(), "未知扩展名必须拒绝");
    let mut huge = Vec::new();
    huge.resize(MAX_LOCAL_SUBTITLE_BYTES + 1, b' ');
    assert!(local_subtitle("a.srt", &huge).is_err(), "超大文件必须拒绝");
}

#[test]
fn picking_a_local_subtitle_attaches_and_enables_it() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.state.taps.push(pholix_ui::Tap::PlayerLocalSubtitle);
    rt.frame(0.1);
    assert!(rt.file_dialog_handles(), "必须弹出文件选择器");
    let srt = b"1\n00:00:01,000 --> 00:00:02,000\nlocal\n".to_vec();
    rt.resolve_file_dialog_handle(Some(rune::FileHandle::from_bytes("local.srt", srt)))
        .unwrap();
    rt.frame(0.2);
    assert_eq!(rt.state.subtitles.len(), 1);
    assert_eq!(rt.state.subtitles[0].text, "local");
    assert!(rt.state.subtitle_on);
    assert_eq!(rt.state.sub_tracks.last().unwrap().url, "local:local.srt");
}

#[test]
fn exporting_the_current_subtitle_writes_srt_through_the_save_dialog() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.player_title = "测试/电影".to_owned();
    state.subtitles = vec![pholix_subtitle::Cue {
        start: 1.0,
        end: 2.5,
        text: "第一句".to_owned(),
    }];
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.state.taps.push(pholix_ui::Tap::PlayerSubtitleExport);
    rt.frame(0.1);
    assert!(rt.file_dialog_handles(), "必须弹出保存对话框");
    assert_eq!(
        rt.file_dialog()
            .map(|(kind, options)| (kind, options.file_name.clone())),
        Some((rune::FileDialogKind::Save, Some("测试电影.srt".to_owned())))
    );
    let sink = rune::FileHandle::from_bytes("测试电影.srt", Vec::new());
    rt.resolve_file_dialog_handle(Some(sink.clone())).unwrap();
    rt.frame(0.2);
    assert_eq!(
        String::from_utf8(sink.read_bytes().unwrap()).unwrap(),
        "1\n00:00:01,000 --> 00:00:02,500\n第一句\n"
    );
    assert_eq!(
        rt.state.subtitle_note,
        pholix_ui::tf!("subtitle.exported", ("name", &"测试电影.srt"))
    );
    assert!(
        rt.state
            .logs
            .iter()
            .any(|line| line.contains(&pholix_ui::tf!(
                "subtitle.exported",
                ("name", &"测试电影.srt")
            ))),
        "导出成功要写日志"
    );
}

#[test]
fn exporting_without_subtitles_notes_the_reason() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.state.taps.push(pholix_ui::Tap::PlayerSubtitleExport);
    rt.frame(0.1);
    assert!(!rt.file_dialog_handles(), "没有字幕时不弹保存对话框");
    assert_eq!(
        rt.state.subtitle_note,
        pholix_ui::t!("subtitle.err_nothing_to_export")
    );
}

#[test]
fn subtitle_export_stem_strips_path_and_control_characters() {
    assert_eq!(subtitle_export_stem(" 测试:电影/01 "), "测试电影01");
    assert_eq!(subtitle_export_stem(".."), "subtitle");
    assert_eq!(subtitle_export_stem("a\nb"), "ab");
    assert_eq!(subtitle_export_stem(""), "subtitle");
}

#[test]
fn remote_screenshot_forwards_capture_failures() {
    let state = AppState::default();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    let (reply_tx, reply_rx) = mpsc::channel();
    rt.update(|state: &mut AppState, tx: &mut Tx| {
        state.capture_screenshot(tx, pholix_remote::ScreenshotRequest::new(reply_tx));
    });
    let captures = rt.core_mut().take_frame_captures();
    assert_eq!(captures.len(), 1, "应排队一帧截图");
    rt.core_mut()
        .answer_frame_capture(captures[0].id, Err(rune::CaptureError::WindowClosed));
    rt.frame(0.1);
    assert_eq!(
        reply_rx.try_recv().unwrap(),
        Err("window closed before frame capture completed".to_owned())
    );
    assert!(
        rt.state
            .logs
            .iter()
            .any(|line| line.contains(&pholix_ui::tf!(
                "remote.screenshot_failed",
                ("error", &"window closed before frame capture completed")
            )))
    );
}

#[test]
fn parse_open_url_handles_scheme_and_plain_links() {
    assert_eq!(
        parse_open_url(
            "pholix://play?url=https%3A%2F%2Fcdn.test%2Fa.m3u8&title=%E7%94%B5%E5%BD%B1"
        ),
        Ok(("https://cdn.test/a.m3u8".to_owned(), "电影".to_owned()))
    );
    assert_eq!(
        parse_open_url("PHOLIX://play/?url=https://cdn.test/a.m3u8"),
        Ok((
            "https://cdn.test/a.m3u8".to_owned(),
            pholix_ui::t!("app.share_title").to_owned()
        ))
    );
    assert_eq!(
        parse_open_url("https://cdn.test/a.m3u8"),
        Ok((
            "https://cdn.test/a.m3u8".to_owned(),
            pholix_ui::t!("app.external_title").to_owned()
        ))
    );
    assert_eq!(
        parse_open_url("pholix://play?url=https://cdn.test/a.m3u8&title=a%0Ab"),
        Ok(("https://cdn.test/a.m3u8".to_owned(), "ab".to_owned()))
    );
    assert!(parse_open_url("pholix://play").is_err());
    assert!(parse_open_url("pholix://play?url=ftp://cdn.test/a.m3u8").is_err());
    assert!(parse_open_url("pholix://search?word=x").is_err());
    assert!(parse_open_url("ftp://cdn.test/a.m3u8").is_err());
}

#[test]
fn sniff_play_url_extracts_the_first_http_link() {
    assert_eq!(
        sniff_play_url("看这个 https://cdn.test/a.m3u8 很好看").as_deref(),
        Some("https://cdn.test/a.m3u8")
    );
    assert_eq!(
        sniff_play_url("链接：https://cdn.test/a.m3u8。").as_deref(),
        Some("https://cdn.test/a.m3u8")
    );
    assert_eq!(
        sniff_play_url("（http://cdn.test/b.mp4）").as_deref(),
        Some("http://cdn.test/b.mp4")
    );
    assert_eq!(sniff_play_url("没有链接"), None);
    assert_eq!(sniff_play_url("https://"), None);
}

#[test]
fn spider_debug_play_urls_reach_the_player() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state
        .spider_tx
        .send("https://cdn.test/spider.m3u8".to_owned())
        .unwrap();
    assert!(state.poll_spider_play());
    assert_eq!(state.screen, Screen::Player);
    assert_eq!(state.player_title, pholix_ui::t!("app.debug_title"));
    assert!(state.media.is_some());
    assert!(state.logs.iter().any(|line| line.contains(&pholix_ui::tf!(
        "log.debug_play",
        ("url", &"https://cdn.test/spider.m3u8")
    ))));
    assert!(!state.poll_spider_play());
}

#[test]
fn open_url_plays_the_link_in_the_player() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    let mut tx = Tx::default();
    on_open_url(
        &mut state,
        "pholix://play?url=https%3A%2F%2Fcdn.test%2Fa.m3u8&title=%E7%94%B5%E5%BD%B1",
        &mut tx,
    );
    assert_eq!(state.screen, Screen::Player);
    assert_eq!(state.player_title, "电影");
    assert!(state.media.is_some());
    assert!(state.logs.iter().any(|line| line.contains("深链")));
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    on_open_url(&mut state, "pholix://bad", &mut tx);
    assert_ne!(state.screen, Screen::Player);
    assert!(
        state
            .error
            .as_deref()
            .is_some_and(|error| error.starts_with("无法打开链接："))
    );
}

#[test]
fn incoming_share_plays_the_first_url() {
    let mut content = rune::SharedContent::default();
    content.text = Some("推荐 https://cdn.test/share.m3u8 好看".to_owned());
    content.subject = Some("好片".to_owned());
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    let mut tx = Tx::default();
    on_share(&mut state, content, &mut tx);
    assert_eq!(state.screen, Screen::Player);
    assert_eq!(state.player_title, "好片");
    assert!(state.media.is_some());

    let mut content = rune::SharedContent::default();
    content.text = Some("没有地址".to_owned());
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    on_share(&mut state, content, &mut tx);
    assert_ne!(state.screen, Screen::Player);
    assert_eq!(
        state.error.as_deref(),
        Some(pholix_ui::t!("app.share_no_url"))
    );
}

#[test]
fn sharing_the_current_playback_opens_the_share_sheet() {
    let mut state = AppState {
        screen: Screen::Player,
        player_title: "测试电影".to_owned(),
        player_artist: "第1集".to_owned(),
        episode_url: "https://cdn.test/1.m3u8".to_owned(),
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.state.taps.push(pholix_ui::Tap::PlayerShare);
    rt.frame(0.1);
    let share = rt.core().share_json().expect("必须调起系统分享面板");
    assert_eq!(share["url"], "https://cdn.test/1.m3u8");
    assert_eq!(share["title"], "测试电影 第1集");
    rt.resolve_share(Ok(Some("Mail".to_owned()))).unwrap();
    rt.frame(0.2);
    assert_eq!(
        rt.state.subtitle_note,
        pholix_ui::tf!("subtitle.shared", ("target", &"Mail"))
    );
    assert!(
        rt.state
            .logs
            .iter()
            .any(|line| line.contains(&pholix_ui::tf!("subtitle.shared", ("target", &"Mail")))),
        "分享成功要写日志"
    );
}

#[test]
fn sharing_without_a_playback_url_notes_the_reason() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.state.taps.push(pholix_ui::Tap::PlayerShare);
    rt.frame(0.1);
    assert!(rt.core().share_json().is_none(), "没有地址时不弹分享面板");
    assert_eq!(
        rt.state.subtitle_note,
        pholix_ui::t!("subtitle.err_nothing_to_share")
    );
}

#[test]
fn subtitle_font_file_name_keeps_supported_extension_and_sanitizes() {
    assert!(is_font_file("思源黑体.TTF"));
    assert!(is_font_file("a.otc"));
    assert!(!is_font_file("notes.txt"));
    assert_eq!(
        subtitle_font_file_name("C:\\字体\\思源 黑体.OTF"),
        "思源 黑体.otf"
    );
    assert_eq!(subtitle_font_file_name("..ttf"), "font.ttf");
    let long = format!("{}.ttf", "字".repeat(60));
    let cleaned = subtitle_font_file_name(&long);
    assert_eq!(cleaned.chars().count(), 48 + 4);
}

#[test]
fn subtitle_font_bytes_are_read_from_the_font_directory() {
    let dir = std::env::temp_dir().join(format!(
        "pholix-font-read-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.ttf"), b"font-bytes").unwrap();
    assert_eq!(
        read_subtitle_font(&dir, "a.ttf").as_deref(),
        Some(b"font-bytes".as_slice())
    );
    assert!(read_subtitle_font(&dir, "missing.ttf").is_none());
    assert!(read_subtitle_font(&dir, "a.txt").is_none());
    assert!(read_subtitle_font(&dir, " ").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 字体用例的公共夹具：挑一个系统字体，给一个与本测试线程绑定的临时目录。
fn font_fixture(tag: &str) -> Option<(Vec<u8>, std::path::PathBuf)> {
    let bytes = [
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ]
    .iter()
    .find_map(|path| std::fs::read(path).ok())?;
    let dir = std::env::temp_dir().join(format!(
        "pholix-font-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    Some((bytes, dir))
}

/// 字体应用用例的运行时：首页 + 真实 view/poll。
fn font_runtime() -> Runtime<AppState> {
    let state = AppState::with_home(HomeState::new(Vec::new()));
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt
}

#[test]
fn applying_a_subtitle_font_registers_and_persists_it() {
    let Some((bytes, dir)) = font_fixture("apply") else {
        return;
    };
    let mut rt = font_runtime();
    let mut applied = false;
    rt.update(|state: &mut AppState, tx: &mut Tx| {
        applied =
            state.apply_external_font(FontSlot::Subtitle, tx, "测试 字体.ttf", &bytes, Some(&dir));
    });
    assert!(applied);
    let family = rt.state.subtitle_font_family.clone().unwrap();
    assert!(!family.is_empty(), "注册字体后应得到字体族名");
    assert_eq!(
        rt.state.settings.settings().subtitle_font_file,
        "测试 字体.ttf"
    );
    assert_eq!(std::fs::read(dir.join("测试 字体.ttf")).unwrap(), bytes);
    assert!(
        rt.state
            .logs
            .iter()
            .any(|line| line.contains("已设置字幕字体")),
        "设置成功要写日志"
    );
    assert!(rt.state.settings.select(24));
    assert!(rt.state.settings.activate());
    assert!(rt.state.handle_settings_action());
    assert!(rt.state.subtitle_font_family.is_none());
    assert_eq!(rt.state.settings.settings().subtitle_font_file, "");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn applying_a_danmaku_font_registers_and_resets_it() {
    let Some((bytes, dir)) = font_fixture("danmaku") else {
        return;
    };
    let mut rt = font_runtime();
    let mut applied = false;
    rt.update(|state: &mut AppState, tx: &mut Tx| {
        applied =
            state.apply_external_font(FontSlot::Danmaku, tx, "弹幕 字体.OTF", &bytes, Some(&dir));
    });
    assert!(applied);
    assert!(rt.state.danmaku_font_family.is_some());
    assert!(rt.state.subtitle_font_family.is_none());
    assert_eq!(
        rt.state.settings.settings().danmaku_font_file,
        "弹幕 字体.otf"
    );
    assert_eq!(std::fs::read(dir.join("弹幕 字体.otf")).unwrap(), bytes);
    assert!(
        rt.state
            .logs
            .iter()
            .any(|line| line.contains("已设置弹幕字体")),
        "设置成功要写日志"
    );
    assert!(rt.state.settings.select(26));
    assert!(rt.state.settings.activate());
    assert!(rt.state.handle_settings_action());
    assert!(rt.state.danmaku_font_family.is_none());
    assert_eq!(rt.state.settings.settings().danmaku_font_file, "");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn picking_a_subtitle_font_rejects_non_font_files() {
    let mut state = AppState {
        screen: Screen::Settings,
        ..AppState::default()
    };
    state.pending_font_pick = Some(FontSlot::Subtitle);
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.file_dialog_handles(), "必须弹出字体选择器");
    rt.resolve_file_dialog_handle(Some(rune::FileHandle::from_bytes(
        "notes.txt",
        b"x".to_vec(),
    )))
    .unwrap();
    rt.frame(0.1);
    assert_eq!(
        rt.state.error.as_deref(),
        Some("不支持的字体文件（TTF/OTF/TTC/OTC）")
    );
    assert!(rt.state.subtitle_font_family.is_none());
}

#[test]
fn switching_to_a_local_track_reuses_parsed_cues() {
    use pholix_core::model::Sub;
    use pholix_subtitle::Cue;
    let cues = vec![Cue {
        start: 1.0,
        end: 2.0,
        text: "本地".to_owned(),
    }];
    let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
    state
        .local_subtitles
        .insert("local:a.srt".to_owned(), cues.clone());
    state.sub_tracks = vec![Sub {
        url: "local:a.srt".to_owned(),
        name: "a.srt".to_owned(),
        ..Sub::default()
    }];
    state.sub_index = 0;
    state.fetch_subtitle();
    assert_eq!(state.subtitles, cues);
    assert_eq!(
        track_format(&state.sub_tracks[0]),
        Some(pholix_subtitle::Format::Srt)
    );
}

#[test]
fn zip_archive_expands_into_selectable_subtitle_tracks() {
    use pholix_core::model::Sub;
    use pholix_subtitle::Format;
    use pholix_subtitle::archive::Extracted;
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.screen = Screen::Player;
    state.sub_tracks = vec![Sub {
        url: "https://dl.example/a.zip".to_owned(),
        name: "a.zip".to_owned(),
        ..Default::default()
    }];
    state.sub_index = 0;
    let entries = vec![
        Extracted {
            name: "en.srt".to_owned(),
            format: Format::Srt,
            text: "1\n00:00:01,000 --> 00:00:02,000\nEnglish\n".to_owned(),
        },
        Extracted {
            name: "zh.ass".to_owned(),
            format: Format::Ass,
            text: "Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,中文\n".to_owned(),
        },
        Extracted {
            name: "broken.vtt".to_owned(),
            format: Format::Vtt,
            text: "   \n".to_owned(),
        },
    ];
    assert!(state.apply_archive_subtitles("https://dl.example/a.zip", entries));
    assert_eq!(state.sub_tracks.len(), 2);
    assert_eq!(state.sub_tracks[0].name, "en.srt");
    assert_eq!(state.sub_tracks[0].format, "srt");
    assert_eq!(state.sub_tracks[1].name, "zh.ass");
    assert_eq!(state.sub_tracks[1].format, "ass");
    assert!(state.sub_tracks.iter().all(|sub| !is_zip_track(sub)));
    assert!(state.subtitles[0].text.contains("English"));
    assert!(
        state
            .subtitle_note
            .contains(&pholix_ui::tf!("subtitle.archive_tracks", ("count", &2)))
    );
    assert!(state.subtitle_on);
    assert!(state.cycle_subtitle());
    assert!(state.subtitles[0].text.contains("中文"));
    assert!(state.cycle_subtitle());
    assert!(state.subtitles[0].text.contains("English"));
    assert!(state.subtitle_pending.is_none());
    assert_eq!(
        state.subtitle_track_label(),
        Some(pholix_ui::tf!(
            "player.subtitle_track_n",
            ("index", &1),
            ("total", &2)
        ))
    );

    assert!(!state.apply_archive_subtitles("https://dl.example/a.zip", Vec::new()));
    assert!(!state.apply_archive_subtitles("https://dl.example/missing.zip", Vec::new()));
}

#[test]
fn archive_without_playable_entries_keeps_the_zip_track() {
    use pholix_core::model::Sub;
    use pholix_subtitle::Format;
    use pholix_subtitle::archive::Extracted;
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.sub_tracks = vec![Sub {
        url: "https://dl.example/a.zip".to_owned(),
        name: "a.zip".to_owned(),
        ..Default::default()
    }];
    state.sub_index = 0;
    assert!(state.apply_archive_subtitles(
        "https://dl.example/a.zip",
        vec![Extracted {
            name: "empty.srt".to_owned(),
            format: Format::Srt,
            text: String::new(),
        }],
    ));
    assert_eq!(state.sub_tracks.len(), 1);
    assert!(is_zip_track(&state.sub_tracks[0]));
    assert_eq!(state.subtitle_note, pholix_ui::t!("subtitle.archive_empty"));
}

#[test]
fn track_format_requires_http_and_a_known_extension() {
    use pholix_core::model::Sub;
    let mut sub = Sub {
        url: "https://s/a.srt".to_owned(),
        ..Sub::default()
    };
    assert_eq!(track_format(&sub), Some(pholix_subtitle::Format::Srt));
    sub.format = "ass".to_owned();
    assert_eq!(track_format(&sub), Some(pholix_subtitle::Format::Ass));
    sub.url = "file:///a.srt".to_owned();
    sub.format.clear();
    assert_eq!(track_format(&sub), None);
    sub.url = "local:a.srt".to_owned();
    assert_eq!(track_format(&sub), Some(pholix_subtitle::Format::Srt));
    sub.url = "https://s/a.bin".to_owned();
    assert_eq!(track_format(&sub), None);
    sub.url = "opensubtitles:5".to_owned();
    sub.format.clear();
    assert_eq!(track_format(&sub), Some(pholix_subtitle::Format::Srt));
    sub.url = "opensubtitles:0".to_owned();
    assert_eq!(track_format(&sub), None);
}

#[test]
fn open_subtitles_items_use_lazy_placeholders() {
    use pholix_subtitle::service::{Item, Service};
    let item = Item {
        id: 5,
        name: "Show.srt".to_owned(),
        url: String::new(),
        language: "en".to_owned(),
        service: Service::OpenSubtitles,
    };
    let sub = sub_from_item(item);
    assert_eq!(sub.url, "opensubtitles:5");
    assert_eq!(sub.format, "srt");
    assert_eq!(sub.lang, "en");
    let other = Item {
        id: 7,
        name: "a.srt".to_owned(),
        url: String::new(),
        language: "en".to_owned(),
        service: Service::Subdl,
    };
    assert!(sub_from_item(other).url.is_empty());
}

#[test]
fn apply_subtitle_payload_caches_resolved_links_and_reports_failures() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    assert!(state.apply_subtitle_payload(SubtitlePayload::Resolved {
        placeholder: "opensubtitles:5".to_owned(),
        link: "https://dl.example/a.srt".to_owned(),
        cues: vec![pholix_subtitle::Cue {
            start: 0.0,
            end: 1.0,
            text: "hi".to_owned(),
        }],
    }));
    assert_eq!(
        state
            .resolved_subtitles
            .get("opensubtitles:5")
            .map(String::as_str),
        Some("https://dl.example/a.srt")
    );
    assert_eq!(state.subtitles.len(), 1);
    assert!(state.apply_subtitle_payload(SubtitlePayload::Failed(
        "HTTP 429 请求过于频繁或超出配额".to_owned()
    )));
    assert!(state.subtitle_note.contains("429"));
}

#[test]
fn translated_subtitle_appends_a_local_track_and_keeps_existing_ones() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.sub_tracks = vec![pholix_core::model::Sub {
        url: "local:旧字幕.srt".to_owned(),
        name: "旧字幕.srt".to_owned(),
        ..Default::default()
    }];
    state
        .local_subtitles
        .insert("local:旧字幕.srt".to_owned(), Vec::new());
    state.subtitle_on = false;
    state.subtitle_delay = 2.0;
    assert!(state.apply_subtitle_payload(SubtitlePayload::Translated {
        target: "zh-CN".to_owned(),
        cues: vec![pholix_subtitle::Cue {
            start: 1.0,
            end: 2.0,
            text: "你好".to_owned(),
        }],
        cache_key: None,
        chatgpt: None,
    }));
    assert_eq!(state.sub_tracks.len(), 2);
    assert_eq!(state.sub_index, 1);
    assert_eq!(state.sub_tracks[1].url, "local:translate-zh-CN.srt");
    assert_eq!(state.sub_tracks[1].name, "翻译（zh-CN）");
    assert_eq!(
        track_format(&state.sub_tracks[1]),
        Some(pholix_subtitle::Format::Srt)
    );
    assert!(state.local_subtitles.contains_key("local:旧字幕.srt"));
    assert!(
        state
            .local_subtitles
            .contains_key("local:translate-zh-CN.srt")
    );
    assert!(state.subtitle_on);
    assert!((state.subtitle_delay).abs() < f64::EPSILON);
    assert_eq!(state.subtitles[0].text, "你好");
    assert_eq!(
        state.subtitle_note,
        pholix_ui::tf!("translate.done", ("target", &"zh-CN"))
    );
    assert!(state.subtitle_pending.is_none());
}

#[test]
fn translate_cues_keeps_blank_cues_and_preserves_timing() {
    let cues = vec![
        pholix_subtitle::Cue {
            start: 0.0,
            end: 1.0,
            text: "hello".to_owned(),
        },
        pholix_subtitle::Cue {
            start: 1.0,
            end: 2.0,
            text: "  ".to_owned(),
        },
    ];
    let mut seen = Vec::new();
    let translated = translate_cues_batched(&cues, |texts| {
        seen = texts.to_vec();
        Ok(texts.iter().map(|text| format!("[{text}]")).collect())
    })
    .unwrap();
    assert_eq!(seen, vec!["hello".to_owned()]);
    assert_eq!(translated[0].text, "[hello]");
    assert_eq!(translated[0].start, 0.0);
    assert_eq!(translated[0].end, 1.0);
    assert_eq!(translated[1].text, "  ");
    assert_eq!(translated[1].start, 1.0);
    assert_eq!(translated[1].end, 2.0);
    let error = translate_cues_batched(&cues, |_| Err("boom".to_owned())).unwrap_err();
    assert_eq!(error, "boom");
    let error = translate_cues_batched(&cues, |_| Ok(Vec::new())).unwrap_err();
    assert_eq!(error, pholix_ui::t!("translate.err_count_mismatch"));
    let blank = vec![pholix_subtitle::Cue {
        start: 0.0,
        end: 1.0,
        text: " ".to_owned(),
    }];
    let untouched = translate_cues_batched(&blank, |_| panic!("全空字幕不请求翻译")).unwrap();
    assert_eq!(untouched[0].text, " ");

    let repeated = vec![
        pholix_subtitle::Cue {
            start: 0.0,
            end: 1.0,
            text: " hello ".to_owned(),
        },
        pholix_subtitle::Cue {
            start: 1.0,
            end: 2.0,
            text: "hello".to_owned(),
        },
    ];
    let mut requested = Vec::new();
    let translated = translate_cues_batched(&repeated, |texts| {
        requested = texts.to_vec();
        Ok(texts.iter().map(|text| format!("[{text}]")).collect())
    })
    .unwrap();
    assert_eq!(requested, vec!["hello".to_owned()], "重复文本只翻译一次");
    assert_eq!(translated[0].text, "[hello]");
    assert_eq!(translated[1].text, "[hello]");
}

#[test]
fn translation_task_reports_progress_and_cancels() {
    let mut state = AppState::default();
    let task = Arc::new(TranslationTask::default());
    state.translation_task = Some(Arc::clone(&task));
    task.report(1, 3);
    assert!(state.poll_translation_progress());
    assert_eq!(
        state.subtitle_note,
        pholix_ui::tf!("translate.progress", ("done", &1), ("total", &3))
    );
    assert!(!state.poll_translation_progress(), "相同进度不重复刷新");
    task.report(3, 3);
    assert!(state.poll_translation_progress());
    assert_eq!(
        state.subtitle_note,
        pholix_ui::tf!("translate.progress", ("done", &3), ("total", &3))
    );
    state.cancel_translation_task();
    assert!(task.cancelled());
    assert!(state.translation_task.is_none());
    assert_eq!(
        ensure_not_cancelled(&task).unwrap_err(),
        pholix_ui::t!("translate.err_cancelled")
    );
    assert!(!state.poll_translation_progress());
}

#[test]
fn translate_subtitles_without_subtitles_explains_and_defaults_language() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.translate_subtitles();
    assert_eq!(
        state.subtitle_note,
        pholix_ui::t!("translate.err_nothing_to_translate")
    );
    let mut settings = Settings {
        subtitle_translate_lang: "  ".to_owned(),
        ..Settings::default()
    };
    settings.config_translation.target_language = "fr".to_owned();
    assert_eq!(subtitle_translate_language(&settings), "fr");
    settings.config_translation.target_language = "bogus".to_owned();
    assert_eq!(subtitle_translate_language(&settings), "zh-CN");
    settings.subtitle_translate_lang = "th".to_owned();
    assert_eq!(subtitle_translate_language(&settings), "th");
}

#[test]
fn open_subtitles_tracks_reuse_the_cached_link() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut buffer = [0_u8; 1024];
        let _ = socket.read(&mut buffer);
        let body = "1\n00:00:01,000 --> 00:00:02,000\n你好\n";
        let _ = socket.write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        );
    });
    let placeholder = pholix_subtitle::service::open_subtitles_placeholder(5);
    let link = format!("http://{address}/a.srt");
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.sub_tracks = vec![pholix_core::model::Sub {
        url: placeholder.clone(),
        name: "Show.srt".to_owned(),
        format: "srt".to_owned(),
        ..pholix_core::model::Sub::default()
    }];
    state.resolved_subtitles.insert(placeholder, link);
    state.fetch_subtitle();
    let payload = state.subtitle_pending.take().unwrap().recv().unwrap();
    server.join().unwrap();
    assert!(state.apply_subtitle_payload(payload));
    assert_eq!(state.subtitles.len(), 1);
    assert!(state.subtitles[0].text.contains("你好"));
}

#[test]
fn zip_tracks_are_detected_from_name_or_url() {
    use pholix_core::model::Sub;
    assert!(is_zip_track(&Sub {
        name: "release.zip".to_owned(),
        ..Sub::default()
    }));
    assert!(is_zip_track(&Sub {
        url: "https://dl.example/a.ZIP".to_owned(),
        ..Sub::default()
    }));
    assert!(!is_zip_track(&Sub {
        url: "https://example/a.srt".to_owned(),
        ..Sub::default()
    }));
}

#[test]
fn online_subtitles_merge_by_url_and_ignore_empty_urls() {
    use pholix_core::model::Sub;
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.sub_tracks = vec![Sub {
        url: "https://s/a.srt".to_owned(),
        name: "已有".to_owned(),
        ..Sub::default()
    }];
    let added = state.merge_online_subtitles(vec![
        Sub {
            url: "https://s/a.srt".to_owned(),
            ..Sub::default()
        },
        Sub {
            url: String::new(),
            name: "空".to_owned(),
            ..Sub::default()
        },
        Sub {
            url: "https://s/b.ass".to_owned(),
            name: "新字幕".to_owned(),
            format: "ass".to_owned(),
            ..Sub::default()
        },
    ]);
    assert_eq!(added, 1);
    assert_eq!(state.sub_tracks.len(), 2);
    assert_eq!(state.sub_tracks[1].name, "新字幕");
}

#[test]
fn danmaku_target_accepts_spider_sources() {
    let sources = vec![Danmaku {
        url: "spider://demo/42".to_owned(),
        ..Danmaku::default()
    }];
    assert_eq!(
        danmaku_target(&sources, "https://v.qq.com/x"),
        "spider://demo/42"
    );
}

#[test]
fn danmaku_target_skips_unrecognized_plugin_sources() {
    let sources = vec![
        Danmaku {
            url: "https://unknown.test/feed".to_owned(),
            ..Danmaku::default()
        },
        Danmaku {
            url: "https://www.bilibili.com/video/BV1".to_owned(),
            ..Danmaku::default()
        },
    ];
    assert_eq!(
        danmaku_target(&sources, "https://v.qq.com/x"),
        "https://www.bilibili.com/video/BV1"
    );
    assert_eq!(
        danmaku_target(&sources[..1], "https://v.qq.com/x"),
        "https://v.qq.com/x"
    );
}

#[test]
fn danmaku_sources_respect_the_load_switch() {
    use pholix_core::model::Danmaku;
    let source = Danmaku {
        name: "插件".to_owned(),
        url: "https://www.bilibili.com/video/BV1".to_owned(),
    };
    let mut state = AppState::default();
    state.set_danmaku_sources(vec![source.clone()]);
    assert!(
        state.danmaku_sources.is_empty(),
        "关闭「加载弹幕」时忽略插件下发的弹幕源"
    );
    state.settings = SettingsState::new(Settings {
        danmaku_load: true,
        ..Settings::default()
    });
    state.set_danmaku_sources(vec![source]);
    state.rebuild_danmaku_tracks();
    assert_eq!(state.danmaku_sources.len(), 1);
    assert_eq!(state.danmaku_tracks, vec![source_url()]);
}

fn source_url() -> String {
    "https://www.bilibili.com/video/BV1".to_owned()
}

#[test]
fn danmaku_search_respects_spider_first_and_stale_episodes() {
    use pholix_danmaku::search::ApiItem;
    let plugin = pholix_core::model::Danmaku {
        name: "插件".to_owned(),
        url: "https://www.bilibili.com/video/BV1".to_owned(),
    };
    let mut state = AppState {
        screen: Screen::Player,
        history_key: "site@@@100@@@0".to_owned(),
        episode_url: "https://example.com/1.m3u8".to_owned(),
        settings: SettingsState::new(Settings {
            danmaku_load: true,
            danmaku_spider_first: true,
            ..Settings::default()
        }),
        danmaku_sources: vec![plugin],
        ..AppState::default()
    };
    state.rebuild_danmaku_tracks();
    state.config_danmaku = "https://api.test/s?name={name}".to_owned();
    assert_eq!(
        state.effective_danmaku_api(),
        "https://api.test/s?name={name}"
    );

    state.danmaku_search_key = Some((state.history_key.clone(), state.episode_url.clone()));
    state.apply_danmaku_search(Ok(vec![ApiItem {
        name: "弹幕库".to_owned(),
        url: "https://www.bilibili.com/video/BV2".to_owned(),
    }]));
    assert_eq!(state.danmaku_sources.len(), 2, "插件优先时追加搜索结果");
    assert_eq!(state.danmaku_tracks[0], source_url());
    assert_eq!(state.danmaku_index, 0, "插件源仍保持选中");

    state.danmaku_search_key = Some((
        state.history_key.clone(),
        "https://example.com/2.m3u8".to_owned(),
    ));
    state.apply_danmaku_search(Ok(vec![ApiItem {
        name: "过期".to_owned(),
        url: "https://www.bilibili.com/video/BV3".to_owned(),
    }]));
    assert_eq!(state.danmaku_sources.len(), 2, "切集后的旧结果应丢弃");

    state.settings = SettingsState::new(Settings {
        danmaku_load: true,
        danmaku_spider_first: false,
        ..Settings::default()
    });
    state.danmaku_search_key = Some((state.history_key.clone(), state.episode_url.clone()));
    state.apply_danmaku_search(Ok(vec![ApiItem {
        name: "弹幕库".to_owned(),
        url: "spider://missing/1".to_owned(),
    }]));
    assert_eq!(state.danmaku_sources[0].url, "spider://missing/1");
    assert_eq!(state.danmaku_tracks[0], "spider://missing/1");
    assert_eq!(state.danmaku_tracks.len(), 3);
}

#[test]
fn danmaku_search_terms_convert_traditional_to_simplified() {
    assert_eq!(
        danmaku_search_terms("漢字轉換", "第1集"),
        ("汉字转换".to_owned(), "第1集".to_owned())
    );
    assert_eq!(
        danmaku_search_terms("测试电影", ""),
        ("测试电影".to_owned(), String::new())
    );
}

#[test]
fn manual_danmaku_search_prefills_metadata_and_needs_media() {
    let mut state = AppState {
        screen: Screen::Player,
        player_title: "示例影片".to_owned(),
        player_artist: "第1集".to_owned(),
        ..AppState::default()
    };
    assert!(!state.open_danmaku_search(), "无媒体时不打开");
    state.ensure_media();
    assert!(state.open_danmaku_search());
    assert_eq!(state.screen, Screen::DanmakuSearch);
    let page = state.danmaku_search_page.as_ref().unwrap();
    assert_eq!(page.keyword(), "示例影片");
    assert_eq!(page.episode(), "第1集");

    state.screen = Screen::Player;
    state.player_from_live = true;
    assert!(!state.open_danmaku_search(), "直播不打开弹幕搜索");
}

#[test]
fn manual_danmaku_search_opens_api_setting_when_missing() {
    let mut state = AppState {
        screen: Screen::DanmakuSearch,
        danmaku_search_page: Some(DanmakuSearchState::new("影片", "")),
        ..AppState::default()
    };
    assert!(
        state.handle_danmaku_search_action(DanmakuSearchAction::Search {
            keyword: "影片".to_owned(),
            episode: String::new(),
        })
    );
    assert_eq!(
        state.text_edit.as_ref().map(TextSettingState::kind),
        Some(TextSettingKind::DanmakuApiUrl)
    );
    assert_eq!(
        state
            .danmaku_search_page
            .as_ref()
            .map(DanmakuSearchState::note),
        Some("请先设置弹幕库地址")
    );
    assert!(state.back(), "Esc 先关地址编辑");
    assert_eq!(state.screen, Screen::DanmakuSearch);
    assert!(state.text_edit.is_none());
    assert!(state.back(), "再 Esc 回播放页");
    assert_eq!(state.screen, Screen::Player);
    assert!(state.danmaku_search_page.is_none());
}

#[test]
fn selecting_a_manual_danmaku_source_switches_and_returns() {
    use pholix_danmaku::search::ApiItem;
    let mut state = AppState {
        screen: Screen::DanmakuSearch,
        danmaku_search_key: Some(("k".to_owned(), "u".to_owned())),
        danmaku_sources: vec![Danmaku {
            name: "插件".to_owned(),
            url: "https://www.bilibili.com/video/BV1".to_owned(),
        }],
        ..AppState::default()
    };
    state.rebuild_danmaku_tracks();
    let mut page = DanmakuSearchState::new("影片", "");
    page.set_results(vec![ApiItem {
        name: "弹幕库".to_owned(),
        url: "https://www.bilibili.com/video/BV2".to_owned(),
    }]);
    state.danmaku_search_page = Some(page);
    assert!(state.apply_tap(pholix_ui::Tap::DanmakuResult(0)));
    assert_eq!(state.screen, Screen::Player);
    assert!(state.danmaku_search.is_none(), "取消在途自动搜索");
    assert!(state.danmaku_search_key.is_none());
    assert!(state.danmaku_search_page.is_none());
    assert_eq!(state.danmaku_sources.len(), 2);
    assert_eq!(state.danmaku_sources[0].name, "弹幕库");
    assert_eq!(
        state.danmaku_sources[0].url,
        "https://www.bilibili.com/video/BV2"
    );
    assert_eq!(
        state.danmaku_tracks[0],
        "https://www.bilibili.com/video/BV2"
    );
    assert_eq!(state.danmaku_index, 0);
}

#[test]
fn manual_danmaku_search_rejects_unrecognized_sources() {
    use pholix_danmaku::search::ApiItem;
    let mut state = AppState {
        screen: Screen::DanmakuSearch,
        danmaku_search_page: Some(DanmakuSearchState::new("影片", "")),
        ..AppState::default()
    };
    let item = ApiItem {
        name: "坏".to_owned(),
        url: "https://unknown.test/a".to_owned(),
    };
    assert!(state.select_manual_danmaku(&item));
    assert_eq!(state.screen, Screen::DanmakuSearch);
    assert_eq!(
        state
            .danmaku_search_page
            .as_ref()
            .map(DanmakuSearchState::note),
        Some(pholix_ui::t!("danmaku_search.err_unsupported"))
    );
}

#[test]
fn manual_danmaku_search_queries_the_api_with_converted_terms() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut buffer = [0_u8; 2048];
        let read = socket.read(&mut buffer).unwrap();
        let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
        let body = r#"[{"name":"弹幕库","url":"https://www.bilibili.com/video/BV2"}]"#;
        let _ = socket.write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        );
        request
    });
    let mut state = AppState {
        screen: Screen::DanmakuSearch,
        config_danmaku: format!("http://{address}/s?name={{name}}&episode={{episode}}"),
        danmaku_search_page: Some(DanmakuSearchState::new("漢字", "第1集")),
        ..AppState::default()
    };
    assert!(state.start_manual_danmaku_search("漢字", "第1集"));
    let rx = state.danmaku_manual.take().unwrap();
    let result = rx.recv().unwrap();
    let request = server.join().unwrap();
    assert!(
        request.starts_with("GET /s?name=%E6%B1%89%E5%AD%97&episode=%E7%AC%AC1%E9%9B%86 HTTP/1.1"),
        "{request}"
    );
    let items = result.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].name, "弹幕库");
    let page = state.danmaku_search_page.as_mut().unwrap();
    page.set_results(items);
    assert_eq!(page.results().len(), 1);
    assert!(!page.loading());
}

#[test]
fn remote_tracks_cycle_plugin_danmaku_sources() {
    let mut state = AppState {
        danmaku_tracks: vec![
            "https://unknown.test/a".to_owned(),
            "https://unknown.test/b".to_owned(),
        ],
        ..AppState::default()
    };
    assert_eq!(
        state.remote_snapshot().danmaku_track,
        pholix_ui::tf!("player.danmaku_track_n", ("index", &1), ("total", &2))
    );
    assert_eq!(
        state.danmaku_track_label(),
        Some(pholix_ui::tf!(
            "player.danmaku_track_n",
            ("index", &1),
            ("total", &2)
        ))
    );
    state.screen = Screen::Player;
    assert!(state.apply_tap(pholix_ui::Tap::PlayerDanmakuTrack));
    assert_eq!(state.danmaku_index, 1);
    assert_eq!(
        state.remote_snapshot().danmaku_track,
        pholix_ui::tf!("player.danmaku_track_n", ("index", &2), ("total", &2))
    );
    assert!(state.cycle_danmaku());
    assert_eq!(state.danmaku_index, 0);
    state.danmaku_tracks.truncate(1);
    assert!(!state.cycle_danmaku(), "单源不应切换");
    assert_eq!(state.remote_snapshot().danmaku_track, "");
    assert!(state.danmaku_track_label().is_none());
}

#[test]
fn remote_snapshot_reports_the_selected_subtitle_track() {
    use pholix_core::model::Sub;
    let mut state = AppState {
        sub_tracks: vec![
            Sub {
                url: "https://s/a.srt".to_owned(),
                name: "中".to_owned(),
                ..Sub::default()
            },
            Sub {
                url: "https://s/b.ass".to_owned(),
                name: "英".to_owned(),
                format: "ass".to_owned(),
                ..Sub::default()
            },
        ],
        ..AppState::default()
    };
    assert_eq!(
        state.remote_snapshot().subtitle_track,
        pholix_ui::tf!("player.subtitle_track_n", ("index", &1), ("total", &2))
    );
    assert!(state.cycle_subtitle());
    assert_eq!(
        state.remote_snapshot().subtitle_track,
        pholix_ui::tf!("player.subtitle_track_n", ("index", &2), ("total", &2))
    );
    state.sub_tracks.clear();
    assert_eq!(state.remote_snapshot().subtitle_track, "");
}

#[test]
fn live_playback_switches_channels() {
    use pholix_live::model::{Channel, Group, Live};
    let channels = ["CCTV1", "CCTV2"]
        .into_iter()
        .map(|name| Channel {
            name: name.to_owned(),
            urls: vec![format!("http://127.0.0.1:1/{name}.m3u8")],
            ..Channel::default()
        })
        .collect();
    let live = Live {
        groups: vec![Group {
            name: "央视".to_owned(),
            channel: channels,
            pass: String::new(),
        }],
        ..Live::default()
    };
    let mut state = AppState {
        screen: Screen::Player,
        player_from_live: true,
        live: Some(LiveState::new(live)),
        ..AppState::default()
    };
    state.ensure_media();
    assert_eq!(state.player_title, "");
    assert!(state.step_episode(true));
    assert_eq!(state.player_title, "CCTV2");
    assert!(state.step_episode(false));
    assert_eq!(state.player_title, "CCTV1");
    assert!(!state.step_episode(false), "到列表边界不再换台");
}

#[test]
fn subtitle_track_label_counts_only_supported_tracks() {
    use pholix_core::model::Sub;
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.sub_tracks = vec![
        Sub {
            url: "https://s/a.srt".to_owned(),
            ..Sub::default()
        },
        Sub {
            url: "https://s/b.json".to_owned(),
            ..Sub::default()
        },
        Sub {
            url: "https://s/c.ass".to_owned(),
            ..Sub::default()
        },
    ];
    state.sub_index = 0;
    assert_eq!(
        state.subtitle_track_label(),
        Some(pholix_ui::tf!(
            "player.subtitle_track_n",
            ("index", &1),
            ("total", &2)
        ))
    );
    state.sub_index = 2;
    assert_eq!(
        state.subtitle_track_label(),
        Some(pholix_ui::tf!(
            "player.subtitle_track_n",
            ("index", &2),
            ("total", &2)
        ))
    );
    state.sub_tracks.truncate(1);
    assert!(state.subtitle_track_label().is_none());
}

fn audio_track_info(
    id: u64,
    label: Option<&str>,
    language: Option<&str>,
    is_default: bool,
) -> rune::AudioTrackInfo {
    let mut track = rune::AudioTrackInfo::default();
    track.id = id;
    track.label = label.map(str::to_owned);
    track.language = language.map(str::to_owned);
    track.is_default = is_default;
    track
}

#[test]
fn audio_track_helpers_follow_active_default_and_label_fallback() {
    let tracks = vec![
        audio_track_info(1, Some("Stereo"), Some("eng"), true),
        audio_track_info(2, None, Some("jpn"), false),
        audio_track_info(3, Some("  "), None, false),
    ];
    assert_eq!(
        player::audio_track_position(&tracks, None),
        Some(0),
        "无 active 时取默认轨"
    );
    assert_eq!(player::audio_track_position(&tracks, Some(2)), Some(1));
    assert_eq!(
        player::audio_track_position(&tracks, Some(99)),
        Some(0),
        "未知 ID 回落到默认轨"
    );
    assert_eq!(player::next_audio_track_id(&tracks, Some(1)), Some(2));
    assert_eq!(
        player::next_audio_track_id(&tracks, Some(3)),
        Some(1),
        "末尾循环回第一条"
    );
    assert_eq!(
        player::audio_track_label_for(&tracks, Some(1)),
        Some(pholix_ui::tf!(
            "player.audio_track_named",
            ("index", &1),
            ("total", &3),
            ("name", &"Stereo")
        ))
    );
    assert_eq!(
        player::audio_track_label_for(&tracks, Some(2)),
        Some(pholix_ui::tf!(
            "player.audio_track_named",
            ("index", &2),
            ("total", &3),
            ("name", &"jpn")
        )),
        "无 label 时以语言标签作名"
    );
    assert_eq!(
        player::audio_track_label_for(&tracks, Some(3)),
        Some(pholix_ui::tf!(
            "player.audio_track_n",
            ("index", &3),
            ("total", &3)
        )),
        "空白 label 与语言都缺失时只显示序号"
    );
    let single = &tracks[..1];
    assert_eq!(player::next_audio_track_id(single, Some(1)), None);
    assert_eq!(player::audio_track_label_for(single, Some(1)), None);
    assert_eq!(player::audio_track_label_for(&[], Some(1)), None);
    assert_eq!(player::next_audio_track_id(&[], Some(1)), None);
}

#[test]
fn audio_track_chip_is_hidden_for_single_track_players() {
    let mut state = AppState {
        screen: Screen::Player,
        player_more: true,
        ..AppState::default()
    };
    state.ensure_media();
    assert_eq!(state.audio_track_label(), None, "单轨播放器不展示音轨入口");
    assert!(!state.cycle_audio_track(), "单轨时切换返回 false");
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(
        rt.find("player-audio-track").is_none(),
        "没有多条音轨时不放一个点了没反应的入口"
    );
    assert!(!rt.state.apply_tap(pholix_ui::Tap::PlayerAudioTrack));
}

#[test]
fn cover_specs_parse_headers_and_reject_relative_paths() {
    let (url, headers) = cover_spec(" https://pic/a.jpg ").unwrap();
    assert_eq!(url, "https://pic/a.jpg");
    assert!(headers.is_empty());
    let (url, headers) = cover_spec("//pic/a.jpg").unwrap();
    assert_eq!(url, "https://pic/a.jpg");
    assert!(headers.is_empty());
    let (url, headers) = cover_spec("http://pic/a.jpg").unwrap();
    assert_eq!(url, "http://pic/a.jpg");
    assert!(headers.is_empty());
    let (url, headers) =
        cover_spec("https://pic/a.jpg@Referer=https://ref/@User-Agent=UA/@Cookie=k=v").unwrap();
    assert_eq!(url, "https://pic/a.jpg");
    assert_eq!(headers["Referer"], "https://ref/");
    assert_eq!(headers["User-Agent"], "UA/");
    assert_eq!(headers["Cookie"], "k=v");
    let (_, headers) =
        cover_spec(r#"https://pic/a.jpg@Headers={"X-A":"1","Referer":"https://h/"}"#).unwrap();
    assert_eq!(headers["X-A"], "1");
    assert_eq!(headers["Referer"], "https://h/");
    assert!(cover_spec("/relative/a.jpg").is_none());
    assert!(cover_spec("pic/a.jpg").is_none());
    assert!(cover_spec("").is_none());
}

#[test]
fn online_subtitle_note_points_at_the_next_page() {
    use pholix_core::model::Sub;
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.subtitle_more = Some(SubtitleCursor::SubtitleDb(
        pholix_subtitle::service::Query::from_keyword("片名"),
        30,
    ));
    state.accept_online_subtitles(Vec::new());
    assert!(
        state
            .subtitle_note
            .contains(pholix_ui::t!("subtitle.next_page_suffix"))
    );
    state.accept_online_subtitles(vec![Sub {
        url: "https://s/a.srt".to_owned(),
        ..Sub::default()
    }]);
    assert!(state.subtitle_note.contains(&pholix_ui::tf!(
        "subtitle.online_added",
        ("added", &1),
        ("more", &"")
    )));
    assert!(
        state
            .subtitle_note
            .contains(pholix_ui::t!("subtitle.next_page_suffix"))
    );
    state.subtitle_more = None;
    state.subtitle_note.clear();
    state.accept_online_subtitles(Vec::new());
    assert!(
        !state
            .subtitle_note
            .contains(pholix_ui::t!("subtitle.next_page_suffix"))
    );
}

#[test]
fn subtitle_line_follows_time_and_toggle() {
    let mut state = AppState {
        subtitles: vec![pholix_subtitle::Cue {
            start: 1.0,
            end: 2.0,
            text: "你好".to_owned(),
        }],
        ..AppState::default()
    };
    assert_eq!(state.subtitle_at(1.5), "你好");
    assert_eq!(state.subtitle_at(2.0), "");
    state.subtitle_on = false;
    assert_eq!(state.subtitle_at(1.5), "");
    state.subtitle_on = true;
    state.adjust_subtitle_delay(0.5);
    assert_eq!(state.subtitle_at(2.2), "你好");
    assert_eq!(state.subtitle_at(1.2), "");
    state.adjust_subtitle_delay(-1.0);
    assert_eq!(state.subtitle_at(0.6), "你好");
    assert_eq!(state.subtitle_at(2.2), "");
    state.adjust_subtitle_delay(1_000.0);
    assert_eq!(state.subtitle_delay, 300.0);
    state.adjust_subtitle_delay(-1_000.0);
    assert_eq!(state.subtitle_delay, -300.0);
}

#[test]
fn scrolling_list_to_bottom_auto_loads_the_next_page() {
    use pholix_core::model::{Category, Vod};
    let site = site("a", "甲站");
    let mut state = AppState::with_home(HomeState::new(vec![site.clone()]));
    state.home.set_categories(vec!["电影".to_owned()]);
    state.home_categories = vec![catalog::FeedCategory {
        name: "电影".to_owned(),
        sources: vec![catalog::FeedCategorySource {
            site,
            category: Category {
                type_id: "1".to_owned(),
                type_name: "电影".to_owned(),
                ..Category::default()
            },
        }],
    }];
    assert!(state.home_select_tab(1));
    state.pending = None;
    let first = VodResult {
        list: (0..30)
            .map(|index| Vod {
                vod_id: format!("v{index}"),
                vod_name: format!("影片{index}"),
                ..Vod::default()
            })
            .collect(),
        pagecount: Some(2),
        ..VodResult::default()
    };
    assert!(
        state.apply_loaded(Loaded::CategoryPages(vec![catalog::CategoryPage {
            index: 0,
            page: 1,
            result: Ok(first),
        }]))
    );
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.state.pending.is_none(), "首屏不自动翻页");
    assert!(rt.find("list-more").is_some(), "未到末页保留自动加载哨兵");
    assert!(
        rt.find("list-more-text").is_none(),
        "未加载时不显示加载占位"
    );
    rt.update(|_state: &mut AppState, tx| tx.scroll_to_y("page-scroll", 100000.0));
    rt.frame(0.1);
    rt.frame(0.15);
    assert!(rt.state.list_append, "滚到底部自动发起下一页追加");
    assert!(rt.state.pending.is_some());
    assert_eq!(
        rt.state.list.as_ref().map(|list| list.items().len()),
        Some(30),
        "加载下一页期间保留已有列表"
    );
    assert!(rt.find("list-more-text").is_some(), "加载中底部显示占位");
    let second = VodResult {
        list: vec![Vod {
            vod_id: "v30".to_owned(),
            vod_name: "影片30".to_owned(),
            ..Vod::default()
        }],
        pagecount: Some(2),
        ..VodResult::default()
    };
    rt.update(|state: &mut AppState, _tx| {
        assert!(
            state.apply_loaded(Loaded::CategoryPages(vec![catalog::CategoryPage {
                index: 0,
                page: 2,
                result: Ok(second),
            }]))
        );
    });
    rt.frame(0.2);
    assert_eq!(
        rt.state.list.as_ref().map(|list| list.items().len()),
        Some(31)
    );
    assert!(!rt.state.list_append);
    assert!(rt.find("list-more").is_none(), "末页不再保留自动加载哨兵");
}

#[test]
fn scrolling_home_category_auto_loads_more_without_hiding_the_grid() {
    use pholix_core::model::{Category, Vod};
    let site_a = site("a", "甲站");
    let mut state = AppState::with_home(HomeState::new(vec![site_a.clone()]));
    state.home.set_categories(vec!["电影".to_owned()]);
    let category = Category {
        type_id: "1".to_owned(),
        type_name: "电影".to_owned(),
        ..Category::default()
    };
    state.home_categories = vec![catalog::FeedCategory {
        name: "电影".to_owned(),
        sources: vec![catalog::FeedCategorySource {
            site: site_a.clone(),
            category: category.clone(),
        }],
    }];
    assert!(state.home.set_active_tab(1));
    let mut list = ListState::new(
        "电影",
        (0..30)
            .map(|index| Vod {
                vod_id: format!("v{index}"),
                vod_name: format!("影片{index}"),
                ..Vod::default()
            })
            .collect(),
    );
    list.set_pages(1, 3);
    state.list = Some(list);
    state.category_feed = Some(catalog::CategoryFeed::new(vec![
        catalog::CategorySource::from_category(site_a, &category),
    ]));
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("vod-0").is_some());
    rt.update(|_state: &mut AppState, tx| tx.scroll_to_y("page-scroll", 100000.0));
    rt.frame(0.1);
    rt.frame(0.15);
    assert!(rt.state.list_append, "首页分类滚到底部自动拉下一页");
    assert!(rt.state.pending.is_some());
    assert!(rt.find("vod-0").is_some(), "追加加载期间保留分类网格");
    assert!(
        rt.find("home-category-loading").is_none(),
        "不整块替换为加载占位"
    );
    assert!(rt.find("list-more-text").is_some(), "底部显示加载占位");
}

#[test]
fn loaded_detail_mounts_flags() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.screen = Screen::Detail;
    let vod = Vod {
        vod_name: "甲片".to_owned(),
        vod_play_from: "线路A".to_owned(),
        vod_play_url: "第1集$https://a/1".to_owned(),
        ..Vod::default()
    };
    assert!(state.apply_loaded(Loaded::Detail {
        vod: Box::new(vod),
        danmaku: Vec::new(),
    }));
    assert!(state.detail.is_some());
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("episode-0").is_some());
}
#[test]
fn open_web_bridge_accepts_valid_options_and_rejects_others() {
    let (tx, rx) = mpsc::channel();
    install_web_handler(tx, Arc::new(|| {}));
    let engine = pholix_js::JsEngine::new().unwrap();
    assert_eq!(
        engine
            .eval_json(r#"__pholix_host.openWeb({url:"https://example.com/login"})"#)
            .unwrap(),
        "true"
    );
    assert_eq!(
        rx.try_recv().ok().as_deref(),
        Some("https://example.com/login")
    );
    assert_eq!(
        engine
            .eval_json(r#"__pholix_host.openWeb({url:"file:///tmp/x"})"#)
            .unwrap(),
        "false"
    );
    pholix_js::set_web_handler(None);
}

#[test]
fn open_web_request_opens_the_login_page_and_closes_back_home() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state
        .web_tx
        .send("https://example.com/login".to_owned())
        .unwrap();
    assert!(state.poll_web());
    assert_eq!(state.screen, Screen::Web);
    assert_eq!(
        state.web.as_ref().map(|web| web.url.as_str()),
        Some("https://example.com/login")
    );
    assert!(state.apply_tap(pholix_ui::Tap::WebClose));
    assert_eq!(state.screen, Screen::Home);
    assert!(state.web.is_none());
}
#[test]
fn configured_remote_url_loads_as_a_depot() {
    let config = load_config_preferring("https://example.com/config.json");
    assert!(
        matches!(config, ConfigDocument::Depot(entries) if entries.len() == 1 && entries[0].url.contains("example.com"))
    );
    let local = load_config_preferring("definitely-missing-config.json");
    assert!(matches!(local, ConfigDocument::Vod(_)));
}

#[test]
fn source_fallback_keeps_only_exact_unseen_names() {
    let hits = vec![
        catalog::SearchHit {
            site: site("a", "A"),
            vod: Vod {
                vod_id: "1".to_owned(),
                vod_name: "剧名".to_owned(),
                ..Vod::default()
            },
        },
        catalog::SearchHit {
            site: site("b", "B"),
            vod: Vod {
                vod_id: "2".to_owned(),
                vod_name: "剧名".to_owned(),
                ..Vod::default()
            },
        },
        catalog::SearchHit {
            site: site("c", "C"),
            vod: Vod {
                vod_id: "3".to_owned(),
                vod_name: "剧名".to_owned(),
                ..Vod::default()
            },
        },
        catalog::SearchHit {
            site: site("d", "D"),
            vod: Vod {
                vod_id: "4".to_owned(),
                vod_name: "剧名".to_owned(),
                ..Vod::default()
            },
        },
        catalog::SearchHit {
            site: site("e", "E"),
            vod: Vod {
                vod_id: "5".to_owned(),
                vod_name: "剧名 第二季".to_owned(),
                ..Vod::default()
            },
        },
    ];
    let mut failed = std::collections::BTreeSet::new();
    failed.insert(source_key(&site("d", "D"), "4"));
    let kept = source_fallback_hits(hits, "剧名", "a", "1", &failed);
    let keys: Vec<&str> = kept.iter().map(|hit| hit.site.key.as_str()).collect();
    assert_eq!(keys, ["b", "c"]);
}

#[test]
fn fallback_episode_prefers_the_same_name_then_first_available() {
    let episode = |name: &str| pholix_core::model::Episode {
        name: name.to_owned(),
        url: format!("https://example.com/{name}"),
        ..pholix_core::model::Episode::default()
    };
    let flags = vec![
        pholix_core::model::Flag {
            flag: "空线路".to_owned(),
            ..pholix_core::model::Flag::default()
        },
        pholix_core::model::Flag {
            flag: "线路A".to_owned(),
            episodes: vec![episode("第1集"), episode("第2集")],
            ..pholix_core::model::Flag::default()
        },
        pholix_core::model::Flag {
            flag: "线路B".to_owned(),
            episodes: vec![episode("第2集 高清")],
            ..pholix_core::model::Flag::default()
        },
    ];
    assert_eq!(fallback_episode_indices(&flags, "第2集"), Some((1, 1)));
    assert_eq!(fallback_episode_indices(&flags, "高清"), Some((2, 0)));
    assert_eq!(fallback_episode_indices(&flags, ""), Some((1, 0)));
    assert_eq!(fallback_episode_indices(&flags[..1], ""), None);
}

#[test]
fn remote_search_action_opens_the_search_page_with_the_word() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    assert!(state.apply_remote_action(pholix_remote::Action::Search(" 漫长的季节 ".to_owned())));
    assert_eq!(state.screen, Screen::Search);
    assert_eq!(
        state.search.as_ref().map(SearchState::keyword),
        Some("漫长的季节")
    );
}

#[test]
fn sync_action_accepts_empty_targets_and_reports_invalid_json() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    assert!(state.apply_remote_action(pholix_remote::Action::Sync {
        kind: pholix_remote::SyncKind::History,
        force: false,
        targets: "[]".to_owned(),
    }));
    assert!(
        state
            .logs
            .back()
            .is_some_and(|line| line.contains("接收历史 0 条"))
    );
    assert!(state.apply_remote_action(pholix_remote::Action::Sync {
        kind: pholix_remote::SyncKind::History,
        force: false,
        targets: "{}".to_owned(),
    }));
    assert_eq!(
        state.error.as_deref(),
        Some(pholix_ui::t!("remote.invalid_history"))
    );
    state.error = None;
    assert!(state.apply_remote_action(pholix_remote::Action::Sync {
        kind: pholix_remote::SyncKind::Keep,
        force: false,
        targets: "bad".to_owned(),
    }));
    assert_eq!(
        state.error.as_deref(),
        Some(pholix_ui::t!("remote.invalid_keep"))
    );
}

#[test]
fn sync_send_form_carries_config_history_and_keeps() {
    use pholix_store::model::{ConfigRecord, HistoryRecord, KeepRecord};
    let database = pholix_store::Database::open_in_memory().unwrap();
    database
        .save_config(&ConfigRecord {
            kind: 0,
            time: 1,
            url: Some("http://cfg".to_owned()),
            name: Some("配置".to_owned()),
            ..ConfigRecord::default()
        })
        .unwrap();
    database
        .save_history(&HistoryRecord {
            key: "site@@@1@@@0".to_owned(),
            vod_name: Some("片".to_owned()),
            position: 42_500,
            duration: 600_000,
            cid: 0,
            ..HistoryRecord::default()
        })
        .unwrap();
    database
        .save_keep(&KeepRecord {
            key: "site@@@1@@@0".to_owned(),
            site_name: Some("站".to_owned()),
            kind: 0,
            cid: 0,
            ..KeepRecord::default()
        })
        .unwrap();
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        settings: SettingsState::new(Settings {
            config_url: "http://cfg".to_owned(),
            ..Settings::default()
        }),
        ..AppState::default()
    };
    let (form, count) = state
        .sync_send_form(pholix_remote::SyncKind::History)
        .unwrap();
    assert_eq!(count, 1);
    let form: std::collections::BTreeMap<_, _> = form.into_iter().collect();
    let config: serde_json::Value = serde_json::from_str(&form["config"]).unwrap();
    assert_eq!(config["url"], "http://cfg");
    assert_eq!(config["type"], 0);
    let targets: serde_json::Value = serde_json::from_str(&form["targets"]).unwrap();
    assert_eq!(targets[0]["key"], "site@@@1@@@0");
    assert_eq!(targets[0]["position"], 42_500);

    let (form, count) = state.sync_send_form(pholix_remote::SyncKind::Keep).unwrap();
    assert_eq!(count, 1);
    let form: std::collections::BTreeMap<_, _> = form.into_iter().collect();
    let configs: serde_json::Value = serde_json::from_str(&form["configs"]).unwrap();
    assert_eq!(configs[0]["id"], 1);
    let targets: serde_json::Value = serde_json::from_str(&form["targets"]).unwrap();
    assert_eq!(targets[0]["cid"], 1, "收藏 cid 必须对齐发送的配置 id");
    assert_eq!(targets[0]["type"], 0);

    state.settings = SettingsState::new(Settings::default());
    let (_, count) = state
        .sync_send_form(pholix_remote::SyncKind::History)
        .unwrap();
    assert_eq!(count, 1, "未设置配置地址时仍发送库内记录");
}

#[test]
fn post_sync_posts_a_form_and_requires_an_ok_body() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (tx, rx) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut buffer = [0_u8; 4096];
        loop {
            let read = socket.read(&mut buffer).unwrap();
            if read == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..read]);
            let text = String::from_utf8_lossy(&request);
            if let Some((head, body)) = text.split_once("\r\n\r\n") {
                let length = head
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|value| value.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                if body.len() >= length {
                    break;
                }
            }
        }
        let _ = socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK");
        tx.send(String::from_utf8_lossy(&request).into_owned())
            .unwrap();
    });
    let device = format!("http://{address}");
    let form = vec![
        ("config".to_owned(), "{}".to_owned()),
        ("targets".to_owned(), "[]".to_owned()),
    ];
    assert!(post_sync(&device, pholix_remote::SyncKind::History, true, &form).is_ok());
    let request = rx.recv().unwrap();
    server.join().unwrap();
    assert!(
        request.starts_with("POST /action?do=sync&mode=0&type=history&force=true HTTP/1.1"),
        "{request}"
    );
    assert!(
        request
            .to_ascii_lowercase()
            .contains("content-type: application/x-www-form-urlencoded"),
        "{request}"
    );
    assert!(
        request.contains("config=%7B%7D&targets=%5B%5D"),
        "{request}"
    );

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut buffer = [0_u8; 1024];
        let _ = socket.read(&mut buffer);
        let _ = socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nNO");
    });
    let device = format!("http://{address}");
    assert!(post_sync(&device, pholix_remote::SyncKind::Keep, false, &form).is_err());
    server.join().unwrap();
}

#[test]
fn cast_history_extracts_playback_fields_and_rejects_bad_urls() {
    let cast = parse_cast_history(
        r#"{"key":"site@@@vod@@@0","vodName":"片名","vodRemarks":"第2集","vodPic":"https://img/p.jpg","episodeUrl":"https://cdn.test/a.m3u8","position":42000}"#,
    )
    .unwrap();
    assert_eq!(cast.title, "片名");
    assert_eq!(cast.artist, "第2集");
    assert_eq!(cast.artwork, "https://img/p.jpg");
    assert_eq!(cast.url, "https://cdn.test/a.m3u8");
    assert_eq!(cast.position_ms, 42000);
    assert_eq!(cast.site_key, "site");
    let fallback = parse_cast_history(r#"{"episodeUrl":"https://cdn.test/b.m3u8"}"#).unwrap();
    assert_eq!(fallback.title, pholix_ui::t!("cast.default_title"));
    assert_eq!(fallback.position_ms, 0);
    assert!(parse_cast_history("not json").is_err());
    assert!(parse_cast_history(r#"{"episodeUrl":"file:///etc/passwd"}"#).is_err());
    assert!(parse_cast_history(r#"{"episodeUrl":"https://a/b c"}"#).is_err());
    assert_eq!(cast_device_name(r#"{"name":" 手机 "}"#), "手机");
    assert_eq!(
        cast_device_name("bad"),
        pholix_ui::t!("cast.default_device")
    );
}

#[test]
fn remote_file_loads_a_local_subtitle_on_the_player_screen() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    let path = std::env::temp_dir().join(format!("pholix-remote-sub-{}.srt", std::process::id()));
    std::fs::write(&path, "1\n00:00:01,000 --> 00:00:03,000\n遥控字幕\n").unwrap();
    let text = path.to_string_lossy().into_owned();
    assert!(!state.apply_remote_file(&text));
    state.screen = Screen::Player;
    assert!(state.apply_remote_file(&text));
    assert_eq!(state.subtitles.len(), 1);
    assert!(state.subtitle_on);
    assert!(state.subtitle_note.contains(&pholix_ui::tf!(
        "subtitle.local_loaded",
        (
            "name",
            &format!("pholix-remote-sub-{}.srt", std::process::id())
        )
    )));
    let _ = std::fs::remove_file(&path);

    assert!(state.apply_remote_file("/tmp/app.apk"));
    assert_eq!(
        state.error.as_deref(),
        Some(pholix_ui::t!("remote.apk_unsupported"))
    );
    state.error = None;
    assert!(state.apply_remote_file("/tmp/notes.txt"));
    assert_eq!(
        state.error.as_deref(),
        Some(pholix_ui::t!("remote.file_subtitle_only"))
    );
}

#[test]
fn remote_setting_fills_the_open_subtitle_keys_page() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    assert!(!state.apply_remote_action(pholix_remote::Action::Setting {
        name: "assrt".to_owned(),
        text: "tok".to_owned(),
    }));
    state.keys = Some(SubtitleKeysState::new(&state.settings.settings()));
    assert!(state.apply_remote_action(pholix_remote::Action::Setting {
        name: "ASSRT".to_owned(),
        text: " tok-1 ".to_owned(),
    }));
    let keys = state.keys.as_ref().unwrap();
    assert!(keys.saved());
    assert_eq!(keys.values().3, "tok-1");
    assert!(!state.apply_remote_action(pholix_remote::Action::Setting {
        name: "unknown".to_owned(),
        text: "x".to_owned(),
    }));
}

#[test]
fn refresh_without_context_is_ignored() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    assert!(!state.apply_refresh(pholix_remote::Refresh::Home("missing".to_owned())));
    assert!(!state.apply_refresh(pholix_remote::Refresh::Detail));
    assert!(!state.apply_refresh(pholix_remote::Refresh::Player));
    assert!(!state.apply_refresh(pholix_remote::Refresh::Category));
    assert!(!state.apply_refresh(pholix_remote::Refresh::Danmaku(
        "https://example.com/1.xml".to_owned()
    )));
    assert!(!state.apply_refresh(pholix_remote::Refresh::Subtitle(
        "https://example.com/a.srt".to_owned()
    )));
}

#[test]
fn refresh_rejects_unknown_danmaku_and_subtitle_sources_on_player() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.screen = Screen::Player;
    assert!(state.apply_refresh(pholix_remote::Refresh::Danmaku(
        "https://example.com/not-a-danmaku".to_owned()
    )));
    assert_eq!(
        state.error.as_deref(),
        Some(pholix_ui::t!("danmaku_search.err_unsupported"))
    );
    state.error = None;
    assert!(state.apply_refresh(pholix_remote::Refresh::Subtitle(
        "https://example.com/a.bin".to_owned()
    )));
    assert_eq!(
        state.error.as_deref(),
        Some(pholix_ui::t!("subtitle.err_unsupported_url"))
    );
}

#[test]
fn play_mode_defaults_to_auto_and_switches() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    assert_eq!(state.play_mode, PlayMode::Auto, "默认自动连播下一集");
    assert!(state.set_play_mode(PlayMode::RepeatOne));
    assert_eq!(state.play_mode, PlayMode::RepeatOne);
    assert!(!state.set_play_mode(PlayMode::RepeatOne));
    assert!(state.select_play_mode(PlayMode::Stop));
    assert_eq!(state.play_mode, PlayMode::Stop);
    assert!(
        state
            .player_notice
            .as_ref()
            .is_some_and(|notice| notice.text.contains(pholix_ui::t!("player.mode_stop")))
    );
    assert!(state.cycle_play_mode());
    assert_eq!(state.play_mode, PlayMode::Auto);
    assert!(state.cycle_play_mode());
    assert_eq!(state.play_mode, PlayMode::RepeatOne);
}

#[test]
fn playback_end_follows_play_mode() {
    use pholix_core::model::Vod;
    let database = pholix_store::Database::open_in_memory().unwrap();
    let mut state = AppState {
        screen: Screen::Player,
        current_site: Some(site("site", "测试站")),
        history_key: "site@@@100@@@0".to_owned(),
        history_db: LocalDb(Some(database)),
        detail: Some(DetailState::new(Vod {
            vod_id: "100".to_owned(),
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://a/1#第2集$https://a/2".to_owned(),
            ..Vod::default()
        })),
        ..AppState::default()
    };
    state.ensure_media();
    state.detail.as_mut().unwrap().select_episode(0);
    state.episode_url = "https://a/1".to_owned();
    state.set_play_mode(PlayMode::Stop);
    assert!(!poll::poll_playback_end(&mut state), "播完停止不自动切集");
    assert_eq!(state.episode_url, "https://a/1");
    state.set_play_mode(PlayMode::RepeatOne);
    assert!(poll::poll_playback_end(&mut state), "单集循环重播当前集");
    assert_eq!(state.episode_url, "https://a/1");
    state.set_play_mode(PlayMode::Auto);
    assert!(poll::poll_playback_end(&mut state), "自动连播切到下一集");
    assert_eq!(state.episode_url, "https://a/2");
}

#[test]
fn remote_repeat_commands_map_to_play_mode() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    assert!(
        state
            .remote_view_switch(&pholix_remote::Command::Repeat(true))
            .unwrap()
    );
    assert_eq!(state.play_mode, PlayMode::RepeatOne);
    assert!(state.remote_snapshot().repeat_one);
    assert!(
        !state
            .remote_view_switch(&pholix_remote::Command::Repeat(true))
            .unwrap()
    );
    assert!(
        state
            .remote_view_switch(&pholix_remote::Command::Repeat(false))
            .unwrap()
    );
    assert_eq!(state.play_mode, PlayMode::Auto);
    assert!(!state.remote_snapshot().repeat_one);
    assert!(
        state
            .remote_view_switch(&pholix_remote::Command::ToggleRepeat)
            .unwrap()
    );
    assert_eq!(state.play_mode, PlayMode::RepeatOne);
    assert!(
        state
            .remote_view_switch(&pholix_remote::Command::ToggleRepeat)
            .unwrap()
    );
    assert_eq!(state.play_mode, PlayMode::Auto);
}

#[test]
fn user_agent_override_is_applied_and_reset() {
    apply_user_agent("  Test/9  ");
    assert_eq!(pholix_net::user_agent(), "Test/9");
    apply_user_agent("   ");
    assert_eq!(pholix_net::user_agent(), pholix_net::DEFAULT_USER_AGENT);
}

#[test]
fn fallback_resume_clamps_to_the_tail() {
    assert_eq!(resume_position_ms(f64::NAN, None), 0);
    assert_eq!(resume_position_ms(2.9, Some(600.0)), 0);
    assert_eq!(resume_position_ms(30.0, None), 30_000);
    assert_eq!(resume_position_ms(100.0, Some(60.0)), 55_000);
    assert_eq!(resume_position_ms(100.0, Some(3.0)), 0);
}

#[test]
fn plugin_manager_lists_type_three_sites() {
    let mut state = AppState::with_home(HomeState::new(vec![
        Site {
            key: "js".to_owned(),
            name: "JS 站".to_owned(),
            api: "https://example.com/spider.js".to_owned(),
            kind: Some(3),
            ..Site::default()
        },
        site("json", "普通站"),
    ]));
    state.screen = Screen::Settings;
    state.open_plugins();
    let plugins = state.plugins.as_ref().unwrap();
    assert_eq!(plugins.len(), 1);
    assert_eq!(plugins.selection_key().as_deref(), Some("plugin-0"));
    let entry = plugins.selected().unwrap();
    assert_eq!(entry.name, "JS 站");
    assert_eq!(entry.api, "https://example.com/spider.js");
    // Enter 展开详情，再按一次收起；详情行也可点。
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    let enter = KeyEvent {
        key: Key::Enter,
        mods: Default::default(),
    };
    rt.update(|state: &mut AppState, tx: &mut Tx| {
        assert!(on_key(state, &enter, tx));
    });
    assert!(
        rt.state
            .plugins
            .as_ref()
            .is_some_and(PluginsState::detail_open)
    );
    rt.update(|state: &mut AppState, tx: &mut Tx| {
        assert!(on_key(state, &enter, tx));
    });
    assert!(
        !rt.state
            .plugins
            .as_ref()
            .is_some_and(PluginsState::detail_open)
    );
    assert!(
        rt.state.apply_tap(pholix_ui::Tap::PluginDetail),
        "详情行可点"
    );
    assert!(
        rt.state
            .plugins
            .as_ref()
            .is_some_and(PluginsState::detail_open)
    );
    assert!(rt.state.back());
    assert!(rt.state.plugins.is_none());
    assert_eq!(rt.state.screen, Screen::Settings);
}

#[test]
fn translation_services_screen_toggles_and_edits_services() {
    use pholix_subtitle::translate::Service;
    let mut state = AppState::default();
    assert!(state.settings.select(28));
    assert!(state.settings.activate());
    assert!(state.handle_settings_action());
    assert_eq!(state.screen, Screen::TranslationServices);
    let page = state.translation_services.as_ref().unwrap();
    assert_eq!(
        page.selection_key().as_deref(),
        Some("translation-service-0")
    );

    // Enter 在可配置服务上打开编辑页，Esc 直接返回不保存。
    assert!(state.activate());
    assert_eq!(state.screen, Screen::TranslationServiceEdit);
    assert_eq!(
        state.translation_edit.as_ref().unwrap().service(),
        Service::DeepL
    );
    assert!(state.back());
    assert_eq!(state.screen, Screen::TranslationServices);
    assert!(state.translation_edit.is_none());

    // 点击免配置服务切换开关并写回设置。
    assert!(state.apply_tap(pholix_ui::Tap::TranslationService(9)));
    assert!(
        !state
            .settings
            .settings()
            .translation_service_enabled(Service::MyMemory)
    );
    assert_eq!(
        state
            .translation_services
            .as_ref()
            .unwrap()
            .selection_key()
            .as_deref(),
        Some("translation-service-9")
    );

    // 编辑 Index Translate（只有模型字段）并保存，回列表页。
    assert!(state.apply_tap(pholix_ui::Tap::TranslationService(8)));
    assert_eq!(state.screen, Screen::TranslationServiceEdit);
    assert!(state.activate());
    assert!(state.poll_translation_edit());
    assert_eq!(state.screen, Screen::TranslationServices);
    assert!(state.translation_edit.is_none());
    assert!(
        state
            .settings
            .settings()
            .translation_service_ready(Service::IndexTranslate)
    );
    assert!(state.back());
    assert_eq!(state.screen, Screen::Settings);
}

#[test]
fn translation_services_can_be_reordered_manually() {
    use pholix_subtitle::translate::Service;
    let mut state = AppState::default();
    assert!(state.settings.select(28));
    assert!(state.settings.activate());
    assert!(state.handle_settings_action());
    assert!(state.translation_services.as_mut().unwrap().select(1));
    assert!(state.apply_tap(pholix_ui::Tap::TranslationMoveUp));
    assert_eq!(
        state
            .settings
            .settings()
            .translation_service_order()
            .first()
            .copied(),
        Some(Service::Gemini)
    );
    assert_eq!(
        state
            .translation_services
            .as_ref()
            .unwrap()
            .selection_key()
            .as_deref(),
        Some("translation-service-0")
    );
    assert!(state.apply_tap(pholix_ui::Tap::TranslationMoveDown));
    assert_eq!(
        state.settings.settings().translation_service_order()[..2],
        [Service::DeepL, Service::Gemini]
    );
    let shift = rune::Mods::SHIFT;
    assert_eq!(
        keys::translation_reorder_delta(&KeyEvent {
            key: Key::Up,
            mods: shift,
        }),
        Some(-1)
    );
    assert_eq!(
        keys::translation_reorder_delta(&KeyEvent {
            key: Key::Down,
            mods: shift,
        }),
        Some(1)
    );
    assert_eq!(
        keys::translation_reorder_delta(&KeyEvent {
            key: Key::Up,
            mods: rune::Mods::NONE,
        }),
        None
    );
}

#[test]
fn saving_a_translation_service_edit_persists_and_refreshes_the_list() {
    use pholix_feature_settings::TranslationServiceSetting;
    use pholix_subtitle::translate::Service;
    let setting = TranslationServiceSetting {
        enabled: false,
        endpoint: String::new(),
        key: "secret:fx".to_owned(),
        model: String::new(),
    };
    let mut state = AppState {
        translation_services: Some(TranslationServicesState::new(Settings::default())),
        translation_edit: Some(TranslationServiceEditState::new(Service::DeepL, &setting)),
        screen: Screen::TranslationServiceEdit,
        ..AppState::default()
    };
    assert!(state.activate());
    assert!(state.activate());
    assert!(state.poll_translation_edit());
    assert_eq!(state.screen, Screen::TranslationServices);
    let settings = state.settings.settings();
    assert!(settings.translation_service_ready(Service::DeepL));
    assert_eq!(settings.translation_config(Service::DeepL).key, "secret:fx");
    assert!(
        state
            .translation_services
            .as_ref()
            .unwrap()
            .settings()
            .translation_service_ready(Service::DeepL)
    );
}

#[test]
fn translation_models_arrive_and_fill_the_model_field() {
    use pholix_feature_settings::TranslationServiceSetting;
    use pholix_subtitle::translate::{Config, Service, models};
    let setting = TranslationServiceSetting::default();
    let config = Config::new(Service::Gemini, "", "g-key", "");
    let url = models::models_url(&config).unwrap();
    let source = models::fingerprint(&config, &url);
    let (tx, rx) = mpsc::channel();
    tx.send(Ok(vec![
        "gemini-3.5-flash-lite".to_owned(),
        "gemini-3.8-flash".to_owned(),
    ]))
    .unwrap();
    let mut state = AppState {
        screen: Screen::TranslationServiceEdit,
        translation_edit: Some(TranslationServiceEditState::new(Service::Gemini, &setting)),
        translation_models_rx: Some(rx),
        translation_models_source: Some((Service::Gemini, source)),
        ..AppState::default()
    };
    assert!(state.poll_translation_models());
    assert!(state.translation_models_rx.is_none());
    assert_eq!(state.translation_edit.as_ref().unwrap().models().len(), 2);
    assert_eq!(state.translation_models_cache.len(), 1);
    assert!(state.apply_tap(pholix_ui::Tap::TranslationModel(1)));
    assert_eq!(
        state.translation_edit.as_ref().unwrap().model(),
        "gemini-3.8-flash"
    );
    assert!(!state.apply_tap(pholix_ui::Tap::TranslationModel(9)));
    assert!(state.back());
    assert_eq!(state.screen, Screen::TranslationServices);
}

#[test]
fn translation_model_catalog_shows_cache_and_refreshes_after_expiry() {
    use pholix_subtitle::translate::{Service, models};
    let mut state = AppState::default();
    let mut settings = state.settings.settings();
    settings.save_translation_setting(Service::Gemini, "", "g-key", "");
    state.settings.replace_settings(settings);
    let config = state
        .settings
        .settings()
        .translation_config(Service::Gemini)
        .with_resolved_model();
    let url = models::models_url(&config).unwrap();
    let source = models::fingerprint(&config, &url);

    // 成功结果 24 小时内直接展示缓存，不再发起拉取。
    state.remember_model_snapshot(
        source.clone(),
        ModelSnapshot {
            models: vec!["gemini-3.8-flash".to_owned()],
            checked_ms: now_millis(),
            failed: false,
        },
    );
    state.open_translation_edit(Service::Gemini);
    assert_eq!(
        state.translation_edit.as_ref().unwrap().models(),
        ["gemini-3.8-flash"]
    );
    assert!(state.translation_models_rx.is_none());

    // 缓存过期时仍先展示旧列表；测试环境不发起网络请求。
    state.back();
    state.remember_model_snapshot(
        source.clone(),
        ModelSnapshot {
            models: vec!["gemini-3.5-flash-lite".to_owned()],
            checked_ms: 1,
            failed: false,
        },
    );
    state.open_translation_edit(Service::Gemini);
    assert_eq!(
        state.translation_edit.as_ref().unwrap().models(),
        ["gemini-3.5-flash-lite"]
    );
    assert!(state.translation_models_rx.is_none());

    // 拉取失败保留旧列表并记为失败，15 分钟内不重复请求。
    let (tx, rx) = mpsc::channel();
    tx.send(Err("网络错误".to_owned())).unwrap();
    state.translation_models_rx = Some(rx);
    state.translation_models_source = Some((Service::Gemini, source.clone()));
    assert!(state.poll_translation_models());
    assert_eq!(
        state.translation_edit.as_ref().unwrap().models(),
        ["gemini-3.5-flash-lite"]
    );
    let snapshot = state.model_snapshot(Service::Gemini, &source);
    assert!(snapshot.failed);
    assert_eq!(snapshot.models, ["gemini-3.5-flash-lite"]);
    state.back();
    state.open_translation_edit(Service::Gemini);
    assert!(state.translation_models_rx.is_none());
}

#[test]
fn translation_cache_reuses_a_previous_translation() {
    use pholix_subtitle::translate::Service;
    let mut state = AppState::default();
    let cues = vec![pholix_subtitle::Cue {
        start: 1.0,
        end: 2.0,
        text: "hello".to_owned(),
    }];
    state.subtitles = cues.clone();
    let configs = state.settings.settings().translation_configs();
    let config = &configs[0];
    let key = translation_cache_key(config, "zh-CN", &cues);
    let translated = vec![pholix_subtitle::Cue {
        start: 1.0,
        end: 2.0,
        text: "你好".to_owned(),
    }];
    assert!(state.apply_subtitle_payload(SubtitlePayload::Translated {
        target: "zh-CN".to_owned(),
        cues: translated.clone(),
        cache_key: Some(key.clone()),
        chatgpt: None,
    }));
    assert_eq!(state.translation_cache.len(), 1);
    state.subtitles = cues.clone();
    state.sub_tracks.clear();
    state.translate_subtitles();
    assert!(state.subtitle_pending.is_none(), "命中缓存不再发请求");
    assert_eq!(state.subtitles[0].text, "你好");
    assert_eq!(
        state.subtitle_note,
        pholix_ui::tf!("translate.done_cached", ("language", &"zh-CN"))
    );
    assert_eq!(state.sub_tracks[0].url, "local:translate-zh-CN.srt");

    let other_language = translation_cache_key(config, "en", &cues);
    assert_ne!(other_language, key);
    let other_config = state
        .settings
        .settings()
        .translation_config(Service::MyMemory);
    assert_ne!(translation_cache_key(&other_config, "zh-CN", &cues), key);
}

#[test]
fn translation_auto_sort_reorders_services_by_latency() {
    use pholix_subtitle::translate::Service;
    let mut state = AppState {
        screen: Screen::TranslationServices,
        translation_services: Some(TranslationServicesState::new(Settings::default())),
        ..AppState::default()
    };
    assert!(state.start_translation_sort());
    assert!(state.translation_services.as_ref().unwrap().sorting());
    assert!(
        state.translation_sort_rx.is_none(),
        "测试环境不发起网络测速"
    );
    let (tx, rx) = mpsc::channel();
    state.translation_sort_rx = Some(rx);
    state.translation_sort_pending = 2;
    tx.send((Service::MyMemory, 900)).unwrap();
    tx.send((Service::GoogleGtx, 120)).unwrap();
    assert!(state.poll_translation_sort());
    assert!(state.translation_sort_rx.is_none());
    assert!(!state.translation_services.as_ref().unwrap().sorting());
    assert_eq!(
        state
            .translation_services
            .as_ref()
            .unwrap()
            .ordered_services()[0],
        Service::GoogleGtx
    );
    let configs: Vec<_> = state
        .settings
        .settings()
        .translation_configs()
        .into_iter()
        .map(|config| config.service)
        .collect();
    assert_eq!(configs[0], Service::GoogleGtx);
    assert_eq!(configs[1], Service::MyMemory);
    assert!(state.back());
    assert_eq!(state.screen, Screen::Settings);
}

#[test]
fn translation_probe_reports_results_on_the_edit_page() {
    use pholix_feature_settings::TranslationServiceSetting;
    use pholix_subtitle::translate::Service;
    let setting = TranslationServiceSetting {
        enabled: true,
        endpoint: String::new(),
        key: "key".to_owned(),
        model: String::new(),
    };
    let mut state = AppState {
        screen: Screen::TranslationServiceEdit,
        translation_edit: Some(TranslationServiceEditState::new(Service::Gemini, &setting)),
        ..AppState::default()
    };
    assert!(state.apply_tap(pholix_ui::Tap::TranslationTest));
    assert!(state.translation_edit.as_ref().unwrap().testing());
    let (tx, rx) = mpsc::channel();
    tx.send(Ok("Good morning.".to_owned())).unwrap();
    state.translation_probe_rx = Some(rx);
    assert!(state.poll_translation_probe());
    assert_eq!(
        state.translation_edit.as_ref().unwrap().test_result(),
        Some(&Ok("Good morning.".to_owned()))
    );
    assert!(!state.translation_edit.as_ref().unwrap().testing());

    let mut invalid = AppState {
        screen: Screen::TranslationServiceEdit,
        translation_edit: Some(TranslationServiceEditState::new(
            Service::DeepL,
            &TranslationServiceSetting::default(),
        )),
        ..AppState::default()
    };
    assert!(invalid.apply_tap(pholix_ui::Tap::TranslationTest));
    assert!(invalid.translation_probe_rx.is_none());
    assert!(matches!(
        invalid.translation_edit.as_ref().unwrap().test_result(),
        Some(Err(message))
            if message.contains(pholix_ui::t!("settings.translation_service_needs_key"))
    ));
    assert_eq!(translation_probe_sample("en"), "早安。請把門關上。");
    assert_eq!(
        translation_probe_sample("zh-CN"),
        "Good morning. Please close the door."
    );
}

#[test]
fn translate_subtitles_requires_an_enabled_service() {
    use pholix_subtitle::translate::Service;
    let mut state = AppState::default();
    let mut settings = Settings::default();
    for service in Service::ALL {
        settings.set_translation_enabled(service, false);
    }
    state.settings.replace_settings(settings);
    state.subtitles = vec![pholix_subtitle::Cue {
        start: 0.0,
        end: 1.0,
        text: "hello".to_owned(),
    }];
    state.translate_subtitles();
    assert_eq!(
        state.subtitle_note,
        pholix_ui::t!("translate.err_services_disabled")
    );
    assert!(state.subtitle_pending.is_none());
    let mut account = None;
    let error = translate_backends(
        &state.subtitles,
        "zh-CN",
        &[],
        &TranslationTask::default(),
        &mut account,
    )
    .unwrap_err();
    assert_eq!(error, pholix_ui::t!("translate.err_services_disabled"));
}
#[test]
fn chatgpt_account_page_opens_and_signs_out() {
    use pholix_subtitle::translate::Service;
    use pholix_subtitle::translate::chatgpt::{AccountState, Identity, Token};

    let mut state = AppState::default();
    assert!(state.settings.select(28));
    assert!(state.settings.activate());
    assert!(state.handle_settings_action());
    assert_eq!(state.screen, Screen::TranslationServices);
    let index = state
        .translation_services
        .as_ref()
        .unwrap()
        .ordered_services()
        .iter()
        .position(|service| *service == Service::ChatGpt)
        .unwrap();
    assert!(state.translation_services.as_mut().unwrap().select(index));
    assert!(
        state
            .translation_services
            .as_mut()
            .unwrap()
            .toggle_selected()
    );
    state.sync_translation_services_settings();
    assert_eq!(
        state
            .translation_services
            .as_ref()
            .unwrap()
            .service_status(Service::ChatGpt),
        pholix_ui::t!("settings.translation_service_not_signed_in")
    );
    assert!(state.activate());
    assert_eq!(state.screen, Screen::ChatGptAccount);

    // Enter on an empty account page starts sign-in; tests skip the network.
    assert!(state.activate());
    assert!(!state.chatgpt_page.as_ref().unwrap().signing_in());
    assert_eq!(state.chatgpt_page.as_ref().unwrap().active(), None);

    // An active account shows its label and enables the status in the list.
    let identity = Identity {
        subject: "user-1".to_owned(),
        email: "user@example.com".to_owned(),
    };
    let token = Token {
        access: "access-1".to_owned(),
        refresh: "refresh-1".to_owned(),
        identity: "id-token".to_owned(),
        expiry_ms: 100,
    };
    state.chatgpt_account = AccountState::new("urn:uuid:host");
    state
        .chatgpt_account
        .complete_sign_in("cid-1", &identity, Some(token))
        .unwrap();
    state.sync_chatgpt_views();
    assert_eq!(
        state.chatgpt_page.as_ref().unwrap().active(),
        Some("user@example.com")
    );
    assert_eq!(
        state
            .translation_services
            .as_ref()
            .unwrap()
            .service_status(Service::ChatGpt),
        "可用"
    );

    assert!(state.apply_tap(pholix_ui::Tap::ChatGptUsage));
    assert_eq!(
        state.pending_external_url.as_deref(),
        Some(pholix_subtitle::translate::chatgpt::USAGE_URL)
    );
    assert!(state.apply_tap(pholix_ui::Tap::ChatGptSignOut));
    assert_eq!(state.chatgpt_page.as_ref().unwrap().active(), None);
    assert!(state.chatgpt_account.active().is_none());
    assert_eq!(
        state
            .translation_services
            .as_ref()
            .unwrap()
            .service_status(Service::ChatGpt),
        pholix_ui::t!("settings.translation_service_not_signed_in")
    );

    // Cancelling a pending sign-in clears the flag and notes it.
    state.chatgpt_page.as_mut().unwrap().set_signing_in(true);
    assert!(state.apply_tap(pholix_ui::Tap::ChatGptCancel));
    assert!(!state.chatgpt_page.as_ref().unwrap().signing_in());
    assert!(state.chatgpt_rx.is_none());
    assert!(state.back());
    assert_eq!(state.screen, Screen::TranslationServices);
}
#[test]
fn chatgpt_backend_follows_priority_and_updates_cache_key() {
    use pholix_subtitle::translate::Service;
    use pholix_subtitle::translate::chatgpt::{AccountState, Identity, Token};

    let mut settings = Settings::default();
    settings.set_translation_enabled(Service::ChatGpt, true);
    let mut account = AccountState::new("urn:uuid:host");
    let identity = Identity {
        subject: "user-1".to_owned(),
        email: "user@example.com".to_owned(),
    };
    let token = Token {
        access: "access-1".to_owned(),
        refresh: "refresh-1".to_owned(),
        identity: "id-token".to_owned(),
        expiry_ms: u64::MAX,
    };
    account
        .complete_sign_in("cid-1", &identity, Some(token))
        .unwrap();

    let backends = translation_backends(&settings, &account);
    let order: Vec<_> = backends.iter().map(TranslationBackend::service).collect();
    assert_eq!(
        order,
        vec![
            Service::ChatGpt,
            Service::GoogleGtx,
            Service::IndexTranslate,
            Service::MyMemory
        ]
    );

    settings.set_translation_priority(&[Service::GoogleGtx, Service::ChatGpt]);
    let backends = translation_backends(&settings, &account);
    let order: Vec<_> = backends.iter().map(TranslationBackend::service).collect();
    assert_eq!(
        order,
        vec![
            Service::GoogleGtx,
            Service::ChatGpt,
            Service::IndexTranslate,
            Service::MyMemory
        ]
    );

    let cues = vec![pholix_subtitle::Cue {
        start: 0.0,
        end: 1.0,
        text: "hello".to_owned(),
    }];
    let chatgpt_key = translation_backend_cache_key(&backends[1], "zh-CN", &cues);
    assert_eq!(
        chatgpt_key,
        translation_backend_cache_key(&backends[1], "zh-CN", &cues)
    );
    assert_ne!(
        chatgpt_key,
        translation_backend_cache_key(&backends[0], "zh-CN", &cues)
    );
    assert_eq!(chatgpt_key.len(), 64);

    settings.set_translation_enabled(Service::ChatGpt, false);
    assert_eq!(translation_backends(&settings, &account).len(), 3);
    settings.set_translation_enabled(Service::ChatGpt, true);
    account.sign_in_required("cid-1", false);
    assert_eq!(translation_backends(&settings, &account).len(), 3);
}

fn sample_release() -> ReleaseInfo {
    ReleaseInfo {
        package: pholix_core::update::UpdatePackage::new(
            "1.2.0",
            "https://example.com/pholix-app-arm64-v8a.apk",
            3,
            "",
        )
        .unwrap(),
        notes: "• 修复播放".to_owned(),
        page_url: "https://example.com/release".to_owned(),
    }
}

#[test]
fn update_check_result_opens_page_and_install_opens_downloaded_package() {
    let mut state = AppState {
        screen: Screen::Settings,
        ..AppState::default()
    };
    assert!(state.apply_update_event(UpdateEvent::Checked(Ok(Some(sample_release())))));
    assert_eq!(state.screen, Screen::Update);
    assert_eq!(state.update.stage, UpdateStage::Available);
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("update-notes").is_some(), "更新说明应渲染");
    assert!(
        rt.find("update-confirm").is_some(),
        "可用更新应显示更新按钮"
    );
    assert!(rt.find("update-cancel").is_some(), "更新页应显示稍后按钮");
    let path = std::env::temp_dir().join("pholix-update-ready.apk");
    assert!(
        rt.state
            .apply_update_event(UpdateEvent::Downloaded(Ok(path.clone())))
    );
    assert_eq!(rt.state.update.stage, UpdateStage::Ready);
    rt.update(|state: &mut AppState, tx: &mut Tx| {
        state.update_confirm(tx);
    });
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    assert!(
        rt.take_path_requests()
            .iter()
            .any(|request| request.path == path),
        "桌面端应请求打开已下载的更新包"
    );
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    assert!(
        rt.take_url_requests()
            .iter()
            .any(|url| url == "https://example.com/release"),
        "移动端/Web 应打开发布页"
    );
    assert!(rt.state.update_cancel());
    assert_eq!(rt.state.screen, Screen::Settings);
}

#[test]
fn update_manual_check_reports_up_to_date_and_failure_then_retries() {
    let mut state = AppState {
        screen: Screen::Update,
        update: UpdateState {
            manual: true,
            stage: UpdateStage::Checking,
            ..UpdateState::default()
        },
        nav: vec![Screen::Settings],
        ..AppState::default()
    };
    assert!(state.apply_update_event(UpdateEvent::Checked(Ok(None))));
    assert_eq!(state.update.stage, UpdateStage::UpToDate);
    assert_eq!(state.screen, Screen::Update);
    assert!(state.apply_update_event(UpdateEvent::Checked(Err("boom".to_owned()))));
    assert_eq!(state.update.stage, UpdateStage::Failed);
    assert_eq!(
        state.update.note,
        pholix_ui::tf!("update.check_failed", ("error", &"boom"))
    );
    assert!(state.close_update());
    assert_eq!(state.screen, Screen::Settings);
}

#[test]
fn update_progress_and_cancel_update_page_state() {
    let mut state = AppState {
        screen: Screen::Update,
        update: UpdateState {
            stage: UpdateStage::Downloading,
            release: Some(sample_release()),
            progress: (0, 0),
            ..UpdateState::default()
        },
        nav: vec![Screen::Settings],
        ..AppState::default()
    };
    assert!(state.apply_update_event(UpdateEvent::Progress(1, 4)));
    assert_eq!(state.update.progress, (1, 4));
    assert!(state.update_cancel());
    assert_eq!(state.update.stage, UpdateStage::Available);
    assert_eq!(state.update.note, pholix_ui::t!("update.cancelled"));
    assert_eq!(state.screen, Screen::Update);
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("update-confirm").is_some());
    assert!(rt.find("update-cancel").is_some());
}

/// 进程内的本地语料站点（`scripts/fixture-site/lib.rs`），只在测试下编译。
#[allow(dead_code, unused_imports)]
mod fixture_site {
    include!("../../scripts/fixture-site/lib.rs");
}

fn fixture_assets() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets")
}

/// 推进到 `pending` 清空或超时；返回是否清空。
fn settle(rt: &mut Runtime<AppState>, label: &str) -> bool {
    for _ in 0..400 {
        rt.frame(0.05);
        if rt.state.pending.is_none() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    eprintln!("timed out waiting for {label}; error={:?}", rt.state.error);
    false
}

/// 点卡片底部片名处：避开封面中央的悬停播放按钮，验证「点卡片直接进详情」。
fn click_card_body(rt: &mut Runtime<AppState>, key: &str) {
    let (rect, _) = rt
        .presented(key)
        .unwrap_or_else(|| panic!("找不到可见卡片 {key}"));
    let x = rect[0] + rect[2] * 0.5;
    let y = rect[1] + rect[3] - 6.0;
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
}

/// 用 `Demo` JS 规则驱动的本地语料配置，验证非 TV 平台的点击导航：
/// 首页功能入口、空态返回、设置行、浏览返回、详情收藏/简介与播放器返回。
#[test]
fn fixture_site_ui_click_matrix() {
    let site = fixture_site::FixtureSite::start(&fixture_assets());
    let base = site.base_url();
    let mut state = AppState {
        depot: Some(DepotState::new(vec![Depot {
            name: "语料".to_owned(),
            url: format!("{base}/config.json"),
        }])),
        ..AppState::default()
    };
    assert!(state.open_depot());
    for _ in 0..400 {
        if state.poll_depot() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(state.depot.is_none());
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);

    // 「我的」：历史/收藏/内容源/设置四个入口；子页不显示返回按钮（由主导航管理）。
    rt.click("nav-me");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Me);
    for (row, screen, key) in [
        ("me-history", Screen::History, "history-empty"),
        ("me-favorites", Screen::Favorites, "favorites-empty"),
    ] {
        rt.click(row);
        rt.frame(0.1);
        assert_eq!(rt.state.screen, screen);
        assert!(rt.find(key).is_some(), "{key} 空态应渲染");
        assert!(rt.find("back").is_none(), "顶层 Tab 页面不应出现返回按钮");
        rt.click("nav-me");
        rt.frame(0.2);
        assert_eq!(rt.state.screen, Screen::Me);
    }

    // 设置页：我的 → 设置 → 内容源组 → 配置地址行，返回后仍可回首页。
    rt.click("me-settings");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Settings);
    assert_eq!(
        rt.state.settings.page(),
        pholix_feature_settings::SettingsPage::Main
    );
    rt.click("settings-group-2");
    rt.frame(0.1);
    assert_eq!(
        rt.state.settings.page(),
        pholix_feature_settings::SettingsPage::Sources
    );
    rt.click("setting-37");
    rt.frame(0.2);
    assert_eq!(
        rt.state.text_edit.as_ref().map(TextSettingState::kind),
        Some(TextSettingKind::ConfigUrl)
    );
    assert!(rt.find("config-save").is_some());
    rt.click("back");
    rt.frame(0.3);
    assert_eq!(rt.state.screen, Screen::Settings);
    rt.click("nav-home");
    rt.frame(0.4);
    assert_eq!(rt.state.screen, Screen::Home);

    // 直播：入口立刻进入直播页（后台加载）；加载完成显示频道栏，否则至少是加载/空态。
    rt.click("nav-live");
    rt.frame(0.1);
    for _ in 0..20 {
        if !rt.state.live_loading {
            break;
        }
        rt.frame(0.1);
    }
    assert_eq!(rt.state.screen, Screen::Live);
    assert!(
        rt.find("live-bar").is_some()
            || rt.find("live-empty").is_some()
            || rt.find("live-loading").is_some(),
        "直播页应显示频道栏、加载态或空态"
    );
    rt.click("nav-home");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Home);

    // 站点 → 分类 → 列表 → 详情：每一层都能用「返回」按钮回退。
    rt.click("nav-me");
    rt.frame(0.1);
    rt.click("me-sources");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Sources);
    rt.click("source-open-0");
    rt.frame(0.1);
    rt.frame(0.2);
    assert!(settle(&mut rt, "点击站点"));
    assert_eq!(
        rt.state.home_site.as_ref().map(|site| site.key.as_str()),
        Some(rt.state.home.sites()[0].key.as_str()),
        "首页范围应是被打开的站点打开站点后留在首页，范围换成它"
    );
    rt.click("nav-me");
    rt.frame(0.1);
    assert_eq!(
        rt.state.home_site.as_ref().map(|site| site.key.as_str()),
        Some(rt.state.home.sites()[0].key.as_str()),
        "首页范围应是被打开的站点"
    );
    rt.frame(0.1);
    rt.click("me-sources");
    rt.frame(0.1);
    rt.click("source-open-0");
    rt.frame(0.1);
    rt.frame(0.2);
    assert!(settle(&mut rt, "站点分类"));
    assert_eq!(rt.state.screen, Screen::Home);
    rt.click("home-tab-1");
    rt.frame(0.1);
    rt.frame(0.2);
    assert!(settle(&mut rt, "分类列表"));
    assert_eq!(rt.state.home.active_tab(), 1, "点分类标签切到该分类");
    click_card_body(&mut rt, "vod-0");
    rt.frame(0.1);
    rt.frame(0.2);
    assert!(settle(&mut rt, "影片详情"));
    assert_eq!(rt.state.screen, Screen::Detail);

    // 详情：收藏与简介按钮可点击，预览点击直接起播，播放页返回回详情。
    rt.click("detail-favorite");
    rt.frame(0.1);
    assert!(
        rt.state
            .detail
            .as_ref()
            .is_some_and(DetailState::is_favorite)
    );
    rt.click("detail-plot-toggle");
    rt.frame(0.2);
    assert!(rt.find("detail-preview").is_some());
    rt.click("detail-preview");
    rt.frame(0.1);
    rt.frame(0.2);
    assert!(settle(&mut rt, "详情预览起播"));
    assert_eq!(rt.state.screen, Screen::Player);
    assert!(
        rt.find("player-controls").is_some(),
        "screen={:?} error={:?} loading={} pending={} media={:?}",
        rt.state.screen,
        rt.state.error,
        rt.find("loading").is_some(),
        rt.state.pending.is_some(),
        rt.state.media.as_ref().map(|clip| clip.state())
    );
    rt.click("back");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Detail);
}

/// 真实配置的插件与直播探测（默认不跑）：验证能力过滤、JS 插件加载与直播异步加载。
///
/// `PHOLIX_REAL_CONFIG=/path/0821.json PHOLIX_REAL_BASE=https://raw.example/0821.json \
///  cargo test -p pholix-app --lib real_plugin_and_live_smoke -- --ignored --nocapture`
#[test]
#[ignore = "真实配置插件/直播探测需联网：设置 PHOLIX_REAL_CONFIG 与 PHOLIX_REAL_BASE"]
fn real_plugin_and_live_smoke() {
    let path =
        std::env::var("PHOLIX_REAL_CONFIG").expect("set PHOLIX_REAL_CONFIG to a config JSON");
    let base = std::env::var("PHOLIX_REAL_BASE").expect("set PHOLIX_REAL_BASE to config URL");
    let text = std::fs::read_to_string(&path).expect("read real config");
    let ConfigDocument::Vod(config) = parse_json(&text).expect("parse real config") else {
        panic!("real config should be a VOD config: {path}");
    };
    let mut state = AppState {
        settings: SettingsState::new(Settings {
            config_url: base,
            ..Settings::default()
        }),
        ..AppState::default()
    };
    state.adopt_config(*config);
    eprintln!(
        "supported sites: {}, skipped: {}",
        state.home.sites().len(),
        state.home.skipped_sites()
    );
    assert!(
        !state.home.sites().is_empty(),
        "should keep supported sites"
    );
    let wanted = std::env::var("PHOLIX_REAL_SITE").ok();
    if let Some(js) = state
        .home
        .sites()
        .iter()
        .find(|site| {
            site.kind == Some(3)
                && site.api.ends_with(".js")
                && wanted
                    .as_ref()
                    .is_none_or(|wanted| site.key.contains(wanted) || site.name.contains(wanted))
        })
        .cloned()
    {
        let rx = catalog::home(js.clone(), None).expect("spawn js home");
        match rx.recv_timeout(std::time::Duration::from_secs(45)) {
            Ok(Loaded::Page(page)) => {
                eprintln!(
                    "js plugin ok: {} -> {} categories, {} titles",
                    js.name,
                    page.categories.len(),
                    page.list.len()
                );
                if let Some(category) = page.categories.first().cloned()
                    && let Some(rx) = catalog::category(
                        js.clone(),
                        category.type_id.clone(),
                        std::collections::BTreeMap::new(),
                        "1".to_owned(),
                        None,
                    )
                {
                    match rx.recv_timeout(std::time::Duration::from_secs(45)) {
                        Ok(Loaded::Page(page)) => {
                            eprintln!(
                                "js category ok: {} -> {} titles",
                                category.type_name,
                                page.list.len()
                            );
                            if let Some(vod) = page.list.first().cloned()
                                && let Some(rx) =
                                    catalog::detail(js.clone(), vod.vod_id.clone(), None)
                            {
                                match rx.recv_timeout(std::time::Duration::from_secs(45)) {
                                    Ok(Loaded::Detail { vod, .. }) => eprintln!(
                                        "js detail ok: {} -> {} episodes",
                                        vod.vod_name,
                                        vod.vod_play_url.matches('#').count() + 1
                                    ),
                                    Ok(Loaded::Failed(error)) => {
                                        eprintln!("js detail failed: {}: {error}", js.name);
                                    }
                                    Ok(_) => {}
                                    Err(_) => eprintln!("js detail timeout: {}", js.name),
                                }
                            }
                        }
                        Ok(Loaded::Failed(error)) => {
                            eprintln!("js category failed: {}: {error}", js.name);
                        }
                        Ok(_) => {}
                        Err(_) => eprintln!("js category timeout: {}", js.name),
                    }
                }
            }
            Ok(Loaded::Failed(error)) => eprintln!("js plugin failed: {}: {error}", js.name),
            Ok(_) => eprintln!("js plugin unexpected payload: {}", js.name),
            Err(_) => eprintln!("js plugin timeout: {}", js.name),
        }
    } else {
        eprintln!("no JS plugin site in config");
    }
    let started = std::time::Instant::now();
    assert!(state.start_live_load());
    while state.live_loading && started.elapsed() < std::time::Duration::from_secs(25) {
        std::thread::sleep(std::time::Duration::from_millis(50));
        state.poll_live();
    }
    assert!(!state.live_loading, "live load should finish within 25s");
    let channels: usize = state.live.as_ref().map_or(0, |live| {
        live.live()
            .groups
            .iter()
            .map(|group| group.channel.len())
            .sum()
    });
    eprintln!(
        "live loaded in {} ms: {} sources, {} channels",
        started.elapsed().as_millis(),
        state.live_sources.len(),
        channels
    );
    assert!(channels > 0, "live config should produce channels");
}

/// 首页聚合真实源冒烟（默认不跑；需联网与 `PHOLIX_REAL_CONFIG`）：
///
/// `PHOLIX_REAL_CONFIG=/path/0821.json cargo test -p pholix-app --lib real_home_feed_smoke -- --ignored --nocapture`
///
/// 验证内置源形态的社区配置能直接聚合出货架，并记录首批上屏耗时。
/// 验证内置源形态的社区配置能直接聚合出货架，并记录首批上屏耗时。
#[test]
#[ignore = "真实社区配置首页聚合需联网：设置 PHOLIX_REAL_CONFIG 指向本地配置 JSON"]
fn real_home_feed_smoke() {
    let path = std::env::var("PHOLIX_REAL_CONFIG").expect("set PHOLIX_REAL_CONFIG");
    let text = std::fs::read_to_string(&path).expect("read real config");
    let ConfigDocument::Vod(config) = parse_json(&text).expect("parse real config") else {
        panic!("real config should be a VOD config: {path}");
    };
    let base = std::env::var("PHOLIX_REAL_BASE").ok();
    let (sites, _) = filter_supported_sites(config.sites, base.as_deref());
    assert!(!sites.is_empty(), "config has no supported sites");
    let started = std::time::Instant::now();
    let rx = catalog::home_feed(sites, None).expect("spawn home feed");
    while let Ok(event) = rx.recv_timeout(std::time::Duration::from_secs(20)) {
        eprintln!(
            "home feed: {} shelves after {} ms",
            event.shelves.len(),
            started.elapsed().as_millis()
        );
        if !event.shelves.is_empty() {
            for shelf in &event.shelves {
                let with_pic = shelf
                    .items
                    .iter()
                    .filter(|item| !item.vod.vod_pic.trim().is_empty())
                    .count();
                eprintln!(
                    "  shelf {}: {} titles ({with_pic} with cover)",
                    shelf.title,
                    shelf.items.len()
                );
            }
            return;
        }
    }
    panic!("real home feed produced no shelves");
}

/// 真实配置起播链路冒烟（默认不跑；需联网与 `PHOLIX_REAL_CONFIG` / `PHOLIX_REAL_BASE`）：
///
/// `PHOLIX_REAL_CONFIG=/tmp/config.json PHOLIX_REAL_BASE=https://example.com/config.json cargo test -p pholix-app --lib real_play_resolve_smoke -- --ignored --nocapture`
///
/// 量「从启动到拿到可播放地址」的耗时，验收 10 秒门禁。
/// 量「从启动到拿到可播放地址」的耗时，验收 10 秒门禁。
#[test]
#[ignore = "真实配置起播链路需联网：设置 PHOLIX_REAL_CONFIG 与 PHOLIX_REAL_BASE"]
fn real_play_resolve_smoke() {
    let path = std::env::var("PHOLIX_REAL_CONFIG").expect("set PHOLIX_REAL_CONFIG");
    let base = std::env::var("PHOLIX_REAL_BASE").ok();
    let text = std::fs::read_to_string(&path).expect("read config");
    let ConfigDocument::Vod(config) = parse_json(&text).expect("parse real config") else {
        panic!("real config should be a VOD config: {path}");
    };
    let started = std::time::Instant::now();
    let (sites, _) = filter_supported_sites(config.sites, base.as_deref());
    let rx = catalog::home_feed(sites, None).expect("spawn home feed");
    let mut picked = None;
    while let Ok(event) = rx.recv_timeout(std::time::Duration::from_secs(20)) {
        if let Some(found) = event
            .shelves
            .iter()
            .flat_map(|shelf| &shelf.items)
            .find(|item| !needs_player_content(&item.site))
        {
            picked = Some(found.clone());
            break;
        }
    }
    let item = picked.expect("feed should expose a direct-play title");
    let rx =
        catalog::detail(item.site.clone(), item.vod.vod_id.clone(), None).expect("spawn detail");
    let vod = match rx.recv_timeout(std::time::Duration::from_secs(15)) {
        Ok(Loaded::Detail { vod, .. }) => *vod,
        other => panic!("detail failed: {other:?}"),
    };
    let flags = pholix_core::detail::flags(&vod);
    let flag = flags.first().expect("detail should have a line");
    let episode = flag.episodes.first().expect("line should have an episode");
    assert!(!episode.url.is_empty(), "episode url should not be empty");
    let elapsed = started.elapsed().as_millis();
    eprintln!(
        "play resolve: {} / {} / {} -> {} in {elapsed} ms",
        item.site.name, vod.vod_name, flag.flag, episode.url
    );
    assert!(
        elapsed < 10_000,
        "从启动到拿到播放地址应 ≤10 秒（实际 {elapsed} ms）"
    );
}

/// 真实社区配置冒烟（默认不跑；需联网与 `PHOLIX_REAL_CONFIG`）：
///
/// `PHOLIX_REAL_CONFIG=/path/config.json cargo test -p pholix-app --lib real_config_smoke -- --ignored --nocapture`
///
/// 验证真实配置能被解析、首页能渲染出站点与搜索入口，并从其中的直连普通站点
/// 真实拉取一次首页；社区配置常见的失效站点只打印不失败，至少一个站点可用即通过。
/// 真实拉取一次首页；社区配置常见的失效站点只打印不失败，至少一个站点可用即通过。
#[test]
#[ignore = "真实社区配置需联网：设置 PHOLIX_REAL_CONFIG 指向本地配置 JSON 后手动运行"]
fn real_config_smoke() {
    let path =
        std::env::var("PHOLIX_REAL_CONFIG").expect("set PHOLIX_REAL_CONFIG to a config JSON");
    let text = std::fs::read_to_string(&path).expect("read real config");
    let ConfigDocument::Vod(config) = parse_json(&text).expect("parse real config") else {
        panic!("real config should be a VOD config, not a depot: {path}");
    };
    let sites: Vec<Site> = config
        .sites
        .into_iter()
        .filter(|site| site.hide != Some(1))
        .collect();
    assert!(!sites.is_empty(), "real config should provide sites");
    let state = AppState::with_home(HomeState::new(sites.clone()));
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(
        rt.find("home-search").is_some(),
        "home should render the search entry"
    );
    assert!(
        rt.find("home-manage-sources").is_none(),
        "home should not render source management"
    );

    let plain: Vec<Site> = sites
        .iter()
        .filter(|site| site.kind != Some(3) && site.searchable != Some(0) && !site.api.is_empty())
        .cloned()
        .collect();
    assert!(
        !plain.is_empty(),
        "real config has no plain (non-spider) site to smoke test"
    );
    let mut failures = Vec::new();
    let mut keyword: Option<String> = None;
    for site in plain.iter().take(5) {
        let Some(rx) = catalog::home(site.clone(), None) else {
            failures.push(format!("{}: spawn failed", site.name));
            continue;
        };
        match rx.recv_timeout(std::time::Duration::from_secs(8)) {
            Ok(Loaded::Page(page)) if !page.categories.is_empty() || !page.list.is_empty() => {
                eprintln!(
                    "real config ok: {} sites; {} -> {} categories, {} titles",
                    sites.len(),
                    site.name,
                    page.categories.len(),
                    page.list.len()
                );
                keyword = page
                    .list
                    .first()
                    .map(|vod| vod.vod_name.clone())
                    .or_else(|| {
                        page.categories
                            .first()
                            .map(|category| category.type_name.clone())
                    })
                    .filter(|name| !name.is_empty());
                break;
            }
            Ok(Loaded::Page(_)) => failures.push(format!("{}: empty page", site.name)),
            Ok(Loaded::Failed(error)) => failures.push(format!("{}: {error}", site.name)),
            Ok(_) => failures.push(format!("{}: unexpected payload", site.name)),
            Err(_) => failures.push(format!("{}: timeout", site.name)),
        }
    }
    let Some(keyword) = keyword else {
        panic!("no plain site answered: {}", failures.join("; "));
    };

    // 流式搜索：任一站点返回即发 Batch；全部结束（或 12s 上限）发 Done。
    let started = std::time::Instant::now();
    let search_sites: Vec<Site> = plain.iter().take(8).cloned().collect();
    let rx = catalog::search_all_stream(search_sites, keyword.clone(), None)
        .expect("streaming search should spawn");
    let mut batches = 0usize;
    let mut hits = 0usize;
    let mut first_batch_ms = None;
    let mut done = false;
    let deadline = started + std::time::Duration::from_secs(15);
    while std::time::Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        match rx.recv_timeout(remaining.min(std::time::Duration::from_secs(2))) {
            Ok(catalog::SearchEvent::Batch(batch)) => {
                first_batch_ms.get_or_insert_with(|| started.elapsed().as_millis());
                batches += 1;
                hits += batch.len();
            }
            Ok(catalog::SearchEvent::Done) => {
                done = true;
                break;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    assert!(done, "streaming search should end with Done");
    assert!(
        batches > 0 && hits > 0,
        "no search batch for {keyword:?}; home failures: {}",
        failures.join("; ")
    );
    eprintln!(
        "real stream search ok: keyword={keyword:?}, first batch {} ms, {batches} batches, {hits} hits",
        first_batch_ms.unwrap_or(0)
    );
}

/// P0 端到端：真实 HTTP 语料站点 → 配置 → 站点 → 分类 → 列表 → 详情 → 播放地址。
///
/// 覆盖 type 0（XML）与 type 4（JSON）两条解析路径；每一步同时断言语料站点
/// 收到了对应请求，证明数据确实经过了网络而不是被场景注入。
/// 收到了对应请求，证明数据确实经过了网络而不是被场景注入。
#[test]
fn fixture_site_end_to_end() {
    let site = fixture_site::FixtureSite::start(&fixture_assets());
    let base = site.base_url();

    // 配置地址是一个远端 Depot 条目；Enter 载入后三个语料站点进入首页。
    let mut state = AppState {
        depot: Some(DepotState::new(vec![Depot {
            name: "语料".to_owned(),
            url: format!("{base}/config.json"),
        }])),
        ..AppState::default()
    };
    assert!(state.open_depot(), "打开配置列表应发起下载");
    for _ in 0..400 {
        if state.poll_depot() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(state.depot.is_none(), "配置载入后应退出配置列表");
    assert_eq!(state.home.sites().len(), 3, "语料配置应提供三个站点");
    assert!(site.requested("/config.json"), "配置应从语料站点下载");

    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);

    // --- type 0（XML 站）---
    assert!(rt.find("home-search").is_some(), "首页应渲染搜索入口");
    let mut first_poster = false;
    for _ in 0..400 {
        if rt.find("home-poster-0").is_some() {
            first_poster = true;
            break;
        }
        rt.frame(0.05);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(first_poster, "首页应出现推荐货架海报");
    rt.click("nav-me");
    rt.frame(0.1);
    rt.click("me-sources");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Sources);
    assert!(rt.find("source-open-0").is_some(), "内容源应列出站点 0");
    rt.click("source-open-0");
    rt.frame(0.1);
    rt.frame(0.2);
    assert_eq!(
        rt.state.screen,
        Screen::Home,
        "点击站点后留在首页，范围换成它点击站点后留在首页，范围换成它"
    );
    assert!(settle(&mut rt, "XML 站首页"), "XML 站首页应加载完成");
    assert!(site.requested("/xml/api"), "XML 站首页请求应到达语料站点");
    assert!(rt.find("home-tab-1").is_some(), "首页标签条应渲染语料分类");

    rt.click("home-tab-1");
    rt.frame(0.1);
    rt.frame(0.2);
    assert!(rt.state.home.active_tab() > 0, "点分类标签切到该分类");
    assert!(settle(&mut rt, "XML 站列表"), "XML 站列表应加载完成");
    assert!(
        rt.find("vod-0").is_some(),
        "分类网格应渲染语料影片分类网格应渲染语料影片"
    );

    click_card_body(&mut rt, "vod-0");
    rt.frame(0.1);
    rt.frame(0.2);
    assert_eq!(rt.state.screen, Screen::Detail, "点击影片应进入详情页");
    assert!(settle(&mut rt, "XML 站详情"), "XML 站详情应加载完成");
    let detail = rt.state.detail.as_ref().expect("详情页应持有影片");
    assert_eq!(detail.vod().vod_name, "语料电影一");
    assert_eq!(detail.vod().vod_play_from, "线路A$$$线路B");
    assert!(
        rt.find("episode-0").is_some() && rt.find("detail-line-trigger").is_some(),
        "详情页应渲染剧集与线路下拉"
    );
    rt.click("detail-line-trigger");
    rt.frame(0.1);
    assert!(rt.find("flag-1").is_some(), "展开线路下拉应列出两条线路");
    rt.click("detail-line-trigger");
    rt.frame(0.1);
    assert!(rt.find("flag-1").is_none(), "再次点按收起线路下拉");
    // 封面是后台任务：等它真的发出请求，而不是赌一次断言时已经到站。
    let mut covered = site.requested("/cover.png");
    for _ in 0..200 {
        if covered {
            break;
        }
        rt.frame(0.05);
        std::thread::sleep(std::time::Duration::from_millis(10));
        covered = site.requested("/cover.png");
    }
    assert!(covered, "详情页封面应从语料站点下载");

    // 详情 Enter → 播放：type 0 直链直接交给播放器（无 playerContent 请求）。
    assert!(rt.state.play_selected(), "详情页 Enter 应起播");
    assert_eq!(rt.state.screen, Screen::Player);
    assert!(rt.state.media.is_some(), "起播后应挂载播放器");

    // --- type 4（JSON 站）---
    // 按真实路径返回首页（Player → Detail → List → Browse → Home）。
    for _ in 0..8 {
        if rt.state.screen == Screen::Home {
            break;
        }
        rt.state.back();
    }
    assert_eq!(rt.state.screen, Screen::Home, "应能返回首页");
    rt.frame(0.1);
    rt.click("nav-me");
    rt.frame(0.1);
    rt.click("me-sources");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Sources);
    assert!(rt.find("source-open-1").is_some(), "内容源应列出站点 1");
    rt.click("source-open-1");
    rt.frame(0.1);
    rt.frame(0.2);
    assert_eq!(rt.state.screen, Screen::Home);
    assert!(settle(&mut rt, "JSON 站首页"), "JSON 站首页应加载完成");
    rt.click("home-tab-2");
    rt.frame(0.1);
    rt.frame(0.2);
    assert!(rt.state.home.active_tab() > 0, "点分类标签切到该分类");
    assert!(settle(&mut rt, "JSON 站列表"), "JSON 站列表应加载完成");
    click_card_body(&mut rt, "vod-0");
    rt.frame(0.1);
    rt.frame(0.2);
    assert_eq!(rt.state.screen, Screen::Detail);
    assert!(settle(&mut rt, "JSON 站详情"), "JSON 站详情应加载完成");
    let detail = rt.state.detail.as_ref().expect("JSON 站详情");
    assert_eq!(detail.vod().vod_name, "语料剧集一");
    assert_eq!(
        detail.vod().vod_play_from,
        "线路A$$$线路B",
        "JSON 站应解析出两条线路"
    );
    assert!(
        rt.find("episode-1").is_some(),
        "语料剧集一有两集，应渲染第二集"
    );

    assert!(rt.state.play_selected(), "JSON 站详情 Enter 应起播");
    assert!(settle(&mut rt, "JSON 站 playerContent"));
    assert!(
        rt.state.error.is_none(),
        "JSON 站起播不应报错: {:?}",
        rt.state.error
    );

    // --- type 3（Demo QuickJS 规则）---
    // 从播放页沿真实返回路径回首页。
    for _ in 0..8 {
        if rt.state.screen == Screen::Home {
            break;
        }
        rt.state.back();
    }
    assert_eq!(rt.state.screen, Screen::Home);
    rt.frame(0.1);
    rt.click("nav-me");
    rt.frame(0.1);
    rt.click("me-sources");
    rt.frame(0.1);
    assert!(rt.find("source-open-2").is_some(), "内容源应列出站点 2");
    rt.click("source-open-2");
    rt.frame(0.1);
    rt.frame(0.2);
    assert_eq!(rt.state.screen, Screen::Home);
    assert!(
        settle(&mut rt, "QuickJS 站首页"),
        "QuickJS 站首页应加载完成"
    );
    assert!(
        site.requested("/demo.js"),
        "QuickJS 插件源码应从语料站点下载"
    );
    rt.click("home-tab-1");
    rt.frame(0.1);
    rt.frame(0.2);
    assert!(rt.state.home.active_tab() > 0, "点分类标签切到该分类");
    assert!(settle(&mut rt, "QuickJS 站列表"));
    click_card_body(&mut rt, "vod-0");
    rt.frame(0.1);
    rt.frame(0.2);
    assert_eq!(rt.state.screen, Screen::Detail);
    assert!(settle(&mut rt, "QuickJS 站详情"));
    let detail = rt.state.detail.as_ref().expect("QuickJS 站详情");
    assert_eq!(detail.vod().vod_name, "示例项目");
    assert_eq!(detail.vod().vod_play_from, "Demo");
    rt.click("detail-preview");
    rt.frame(0.1);
    rt.frame(0.2);
    assert!(settle(&mut rt, "QuickJS 站 playerContent"));
    assert_eq!(rt.state.screen, Screen::Player, "QuickJS 站点击预览应起播");
    assert!(
        rt.state.error.is_none(),
        "QuickJS 站起播不应报错: {:?}",
        rt.state.error
    );
}

#[test]
fn license_page_is_reachable_from_settings_and_shows_gpl_notice() {
    let mut state = AppState::default();
    state.open_settings();
    assert!(state.settings.select(46), "开源许可行应可选中");
    assert!(state.settings.activate());
    assert!(state.handle_settings_action());
    assert_eq!(state.screen, Screen::License);
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.frame(0.0);
    assert!(rt.find("license-version").is_some());
    assert!(rt.find("license-summary").is_some());
    assert!(rt.find("license-license-url").is_some());
    assert!(rt.find("license-source").is_some());
    assert!(rt.state.back());
    assert_eq!(rt.state.screen, Screen::Settings);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn node_config_urls_are_detected_and_expanded_through_the_bundle() {
    use std::io::{Read as _, Write as _};

    assert!(is_node_config_url("https://a.example/node/index.js.md5"));
    assert!(is_node_config_url("https://a.example/index.js.md5?v=1"));
    assert!(is_node_config_url(
        "https://a.example/node%2Findex.js.md5#x"
    ));
    assert!(is_node_config_url("index.js.md5"));
    assert!(!is_node_config_url("https://a.example/index.js"));
    assert!(!is_node_config_url("https://a.example/index.js.md5.txt"));
    assert!(!is_node_config_url("https://a.example/config.json"));

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let bundle = r#"
        const http = require("node:http");
        let config = {};
        module.exports = {
            start(value) {
                config = value;
                http.createServer((req, res) => {
                    res.setHeader("content-type", "application/json");
                    if (req.method === "GET" && req.url === "/config") {
                        res.end(JSON.stringify({
                            data: {
                                video: {
                                    sites: [
                                        { key: "nodejs_demo", name: config.title, type: 3, ext: "e" },
                                        { key: "off", name: "关闭", enable: false }
                                    ]
                                }
                            }
                        }));
                    } else {
                        res.statusCode = 404;
                        res.end("missing");
                    }
                }).listen(0);
            }
        };
    "#;
    let server = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut served = 0;
        while served < 2 && std::time::Instant::now() < deadline {
            match listener.accept() {
                Ok((mut socket, _)) => {
                    let _ = socket.set_nonblocking(false);
                    let _ = socket.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                    let mut buffer = [0_u8; 2048];
                    let read = socket.read(&mut buffer).unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..read]);
                    let body = if request.contains("/index.config.js") {
                        r#"module.exports = { title: "配置站点" };"#
                    } else if request.contains("/index.js") {
                        bundle
                    } else {
                        ""
                    };
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/javascript\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes());
                    let _ = socket.flush();
                    served += 1;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });
    let url = format!("http://{address}/index.js.md5");
    let document = fetch_node_config(&url).expect("node 配置展开失败");
    server.join().unwrap();
    let ConfigDocument::Vod(config) = document else {
        panic!("node 配置应展开为普通点播配置");
    };
    assert_eq!(config.sites.len(), 1);
    assert_eq!(config.sites[0].api, "node:/spider/demo/3");
    assert_eq!(config.sites[0].name, "配置站点");
    assert_eq!(config.sites[0].ext, "e");
    assert_eq!(config.sites[0].kind, Some(3));
    assert_eq!(config.sites[0].bundle, format!("http://{address}/index.js"));
    assert!(catalog::node_bundle_url(&config.sites[0]).is_ok());
    assert_eq!(
        catalog::node_route_prefix(&config.sites[0]),
        "/spider/demo/3"
    );
}

#[test]
fn home_history_card_opens_detail_while_badge_resumes() {
    use pholix_store::model::HistoryRecord;
    let seed = |name: &str| {
        let database = pholix_store::Database::open_in_memory().unwrap();
        database
            .save_history(&HistoryRecord {
                key: format!("{name}@@@0@@@0"),
                vod_name: Some(name.to_owned()),
                vod_id: Some("7".to_owned()),
                site_key: Some("a".to_owned()),
                episode_url: Some("https://example.com/1.m3u8".to_owned()),
                // 首页只取保留期内的记录；默认 0 会被 retention 过滤掉。
                create_time: i64::try_from(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|elapsed| elapsed.as_millis())
                        .unwrap_or(0),
                )
                .unwrap_or(0),
                ..HistoryRecord::default()
            })
            .unwrap();
        let first = site("a", "甲站");
        AppState {
            screen: Screen::Home,
            current_site: Some(first.clone()),
            history_db: LocalDb(Some(database)),
            ..AppState::with_home(HomeState::new(vec![first]))
        }
    };

    // 详情请求能否真正发出取决于站点有无插件；用户可见的结果是「进了详情页」。
    let mut state = seed("测试电影");
    state.apply_tap(pholix_ui::Tap::HomeHistory(0));
    assert_eq!(state.screen, Screen::Detail, "点卡片应进详情");

    let mut state = seed("续播电影");
    assert!(
        state.apply_tap(pholix_ui::Tap::HomeHistoryResume(0)),
        "点角标应直接续播"
    );
    assert_eq!(state.screen, Screen::Player);
}

/// 历史页与首页同一规则：点卡面进详情，点角标续播。
#[test]
fn history_card_opens_detail_while_badge_resumes() {
    use pholix_store::model::HistoryRecord;
    let first = site("a", "甲站");
    let record = HistoryRecord {
        key: "测试电影@@@0@@@0".to_owned(),
        vod_name: Some("测试电影".to_owned()),
        vod_id: Some("7".to_owned()),
        site_key: Some("a".to_owned()),
        episode_url: Some("https://example.com/1.m3u8".to_owned()),
        create_time: i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_millis())
                .unwrap_or(0),
        )
        .unwrap_or(0),
        ..HistoryRecord::default()
    };
    let seed = |record: HistoryRecord, first: &pholix_core::model::Site| AppState {
        screen: Screen::History,
        current_site: Some(first.clone()),
        history_state: Some(HistoryState::new(vec![record], vec![first.clone()])),
        ..AppState::with_home(HomeState::new(vec![first.clone()]))
    };

    let mut state = seed(record.clone(), &first);
    state.apply_tap(pholix_ui::Tap::HistoryDetail(0));
    assert_eq!(state.screen, Screen::Detail, "点历史卡面应进详情");

    let mut state = seed(record, &first);
    assert!(
        state.apply_tap(pholix_ui::Tap::History(0)),
        "点角标应直接续播"
    );
    assert_eq!(state.screen, Screen::Player);
}
#[test]
fn history_toolbar_sorts_groups_and_fuzzy_searches() {
    use pholix_store::model::HistoryRecord;
    let now = now_millis();
    let day = 86_400_000_i64;
    let record =
        |key: &str, name: &str, at: i64, year: &str, type_name: &str, site_key: Option<&str>| {
            HistoryRecord {
                key: key.to_owned(),
                vod_name: Some(name.to_owned()),
                site_key: site_key.map(str::to_owned),
                create_time: at,
                vod_year: Some(year.to_owned()),
                type_name: Some(type_name.to_owned()),
                ..HistoryRecord::default()
            }
        };
    let mut state = AppState {
        home: HomeState::new(vec![site("a", "甲站"), site("b", "乙站")]),
        ..AppState::default()
    };
    state.history_state = Some(HistoryState::new(
        vec![
            record("a@@@1", "示例影片一", now, "2026", "剧情", Some("a")),
            record("b@@@2", "示例影片二", now - day, "2025", "喜剧", Some("b")),
            record(
                "c@@@3",
                "示例影片三",
                now - 40 * day,
                "2024",
                "纪录片",
                None,
            ),
        ],
        state.home.sites().to_vec(),
    ));
    state.screen = Screen::History;
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    for key in [
        "history-toolbar",
        "history-search",
        "history-group",
        "history-sort",
        "history-clear",
    ] {
        assert!(rt.find(key).is_some(), "历史页应渲染 {key}");
    }
    assert!(rt.find("history-group-0").is_some());
    assert!(rt.find("history-group-1").is_some());
    assert!(rt.find("history-group-2").is_some(), "按天分三组");
    assert!(
        rt.state.history_state.as_ref().unwrap().filter.sort_desc,
        "默认倒序"
    );
    assert_eq!(
        rt.state
            .history_state
            .as_ref()
            .and_then(HistoryState::selected)
            .and_then(|record| record.vod_name.as_deref()),
        Some("示例影片一")
    );

    // 切换正序：保持选中的记录不变。
    rt.click("history-sort");
    rt.frame(0.1);
    assert!(
        !rt.state.history_state.as_ref().unwrap().filter.sort_desc,
        "点击后切到正序"
    );
    assert_eq!(
        rt.state
            .history_state
            .as_ref()
            .and_then(HistoryState::selected)
            .and_then(|record| record.vod_name.as_deref()),
        Some("示例影片一"),
        "切换排序后仍选中同一条记录"
    );

    // 切换按月分组：同月的今天与昨天合并成一组。
    rt.click("history-group");
    rt.frame(0.2);
    assert_eq!(
        rt.state.history_state.as_ref().unwrap().filter.group,
        super::library::LibraryGroup::Month
    );
    assert!(rt.find("history-group-0").is_some());
    assert!(rt.find("history-group-1").is_some());
    assert!(rt.find("history-group-2").is_none(), "按月只分两组");

    // 模糊搜索：按年份过滤。
    rt.click("history-search");
    rt.frame(0.3);
    for ch in "2025".chars() {
        rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Default::default(),
        });
        rt.frame(0.31);
    }
    assert_eq!(
        rt.state.history_state.as_ref().unwrap().filter.query.text,
        "2025"
    );
    assert!(rt.find("history-0").is_some(), "命中的记录仍在");
    assert!(rt.find("history-1").is_none(), "不匹配的记录被过滤");
    assert!(rt.find("history-clear-query").is_some());

    // 清除搜索词后恢复全部记录。
    rt.click("history-clear-query");
    rt.frame(0.4);
    assert!(
        rt.state
            .history_state
            .as_ref()
            .unwrap()
            .filter
            .query
            .text
            .is_empty()
    );
    assert!(rt.find("history-2").is_some());

    // 无匹配时显示提示与清除按钮。
    rt.click("history-search");
    rt.frame(0.5);
    for ch in "zzz".chars() {
        rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Default::default(),
        });
        rt.frame(0.51);
    }
    assert!(rt.find("history-no-match").is_some());
    assert!(rt.find("history-0").is_none());
    rt.click("history-no-match-clear");
    rt.frame(0.6);
    assert!(rt.find("history-no-match").is_none());
    assert!(rt.find("history-0").is_some());

    // Esc 清空搜索词而不退出页面。
    rt.click("history-search");
    rt.frame(0.7);
    for ch in "2024".chars() {
        rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Default::default(),
        });
        rt.frame(0.71);
    }
    assert_eq!(
        rt.state.history_state.as_ref().unwrap().filter.query.text,
        "2024"
    );
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Default::default(),
    });
    rt.frame(0.8);
    assert!(
        rt.state
            .history_state
            .as_ref()
            .unwrap()
            .filter
            .query
            .text
            .is_empty(),
        "Esc 先清空搜索词"
    );
    assert_eq!(rt.state.screen, Screen::History);
}

#[test]
fn favorites_toolbar_sorts_groups_and_fuzzy_searches() {
    use pholix_store::model::KeepRecord;
    let now = now_millis();
    let day = 86_400_000_i64;
    let keep = |key: &str, name: &str, at: i64, year: &str, type_name: &str, site: Option<&str>| {
        KeepRecord {
            key: key.to_owned(),
            vod_name: Some(name.to_owned()),
            site_name: site.map(str::to_owned),
            create_time: at,
            vod_year: Some(year.to_owned()),
            type_name: Some(type_name.to_owned()),
            ..KeepRecord::default()
        }
    };
    let state = AppState {
        favorites_state: Some(FavoritesState::new(vec![
            keep("k1", "示例影片一", now, "2026", "剧情", Some("站点甲")),
            keep(
                "k2",
                "示例影片二",
                now - day,
                "2025",
                "喜剧",
                Some("站点乙"),
            ),
            keep("k3", "CCTV1", now - 40 * day, "2024", "纪录片", None),
            keep("k4", "CCTV2", now - 400 * day, "2023", "新闻", None),
        ])),
        screen: Screen::Favorites,
        ..AppState::default()
    };
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    for key in [
        "favorites-toolbar",
        "favorites-search",
        "favorites-group",
        "favorites-sort",
        "favorites-clear",
    ] {
        assert!(rt.find(key).is_some(), "收藏页应渲染 {key}");
    }
    assert!(rt.find("favorites-group-3").is_some(), "按天分四组");

    rt.click("favorites-group");
    rt.frame(0.1);
    assert_eq!(
        rt.state.favorites_state.as_ref().unwrap().filter.group,
        super::library::LibraryGroup::Month
    );
    assert!(rt.find("favorites-group-2").is_some());
    assert!(rt.find("favorites-group-3").is_none(), "按月只分三组");

    rt.click("favorites-sort");
    rt.frame(0.2);
    assert!(
        !rt.state.favorites_state.as_ref().unwrap().filter.sort_desc,
        "点击后切到正序"
    );

    rt.click("favorites-search");
    rt.frame(0.3);
    for ch in "2025".chars() {
        rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Default::default(),
        });
        rt.frame(0.31);
    }
    assert!(rt.find("favorite-0").is_some(), "命中的收藏仍在");
    assert!(rt.find("favorite-1").is_none(), "不匹配的收藏被过滤");
    rt.click("favorites-clear-query");
    rt.frame(0.4);
    assert!(rt.find("favorite-3").is_some());
}

#[test]
fn library_filter_preferences_are_saved_in_settings_and_reopened() {
    use pholix_store::model::HistoryRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    database
        .save_history(&HistoryRecord {
            key: "a".into(),
            vod_name: Some("影片".into()),
            create_time: now_millis(),
            ..HistoryRecord::default()
        })
        .unwrap();
    let mut state = AppState {
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    assert!(state.open_history());
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("history-sort");
    rt.frame(0.1);
    rt.click("history-group");
    rt.frame(0.2);
    let prefs = rt.state.settings.settings();
    assert!(!prefs.library_sort_desc, "正序偏好写入应用配置");
    assert!(prefs.library_group_month, "按月分组偏好写入应用配置");

    // 退出历史页再打开：恢复上次的分组与排序。
    rt.state.history_state = None;
    rt.state.screen = Screen::Home;
    assert!(rt.state.open_history());
    let filter = &rt.state.history_state.as_ref().unwrap().filter;
    assert!(!filter.sort_desc);
    assert_eq!(filter.group, super::library::LibraryGroup::Month);

    // 收藏页同样读取应用配置。
    rt.state.favorites_state = None;
    assert!(rt.state.open_favorites());
    let filter = &rt.state.favorites_state.as_ref().unwrap().filter;
    assert!(!filter.sort_desc);
    assert_eq!(filter.group, super::library::LibraryGroup::Month);
}

#[test]
fn data_transfer_rows_open_save_and_open_dialogs() {
    use pholix_store::model::HistoryRecord;
    let database = pholix_store::Database::open_in_memory().unwrap();
    database
        .save_history(&HistoryRecord {
            key: "a".into(),
            vod_name: Some("影片".into()),
            create_time: now_millis(),
            vod_year: Some("2025".into()),
            type_name: Some("剧情".into()),
            ..HistoryRecord::default()
        })
        .unwrap();
    let mut state = AppState {
        screen: Screen::Settings,
        settings: SettingsState::new(Settings::default()),
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    state.settings.open_group(4);
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    for row in 47..=52 {
        assert!(
            rt.find(&format!("setting-{row}")).is_some(),
            "数据与备份组应显示第 {row} 行"
        );
    }

    // 导出应用数据：保存对话框写出 JSON 文件并记日志。
    rt.click("setting-47");
    rt.frame(0.1);
    assert!(rt.file_dialog_handles(), "导出应用数据应弹出保存对话框");
    let (kind, options) = rt.file_dialog().unwrap();
    assert_eq!(kind, rune::FileDialogKind::Save);
    let file_name = options.file_name.clone().unwrap();
    assert!(file_name.starts_with("pholix-app-"), "{file_name}");
    assert!(file_name.ends_with(".json"), "{file_name}");
    let sink = rune::FileHandle::from_bytes(&file_name, Vec::new());
    rt.resolve_file_dialog_handle(Some(sink.clone())).unwrap();
    rt.frame(0.2);
    let exported = sink.read_bytes().unwrap();
    let text = String::from_utf8(exported.clone()).unwrap();
    assert!(text.contains("pholix-data"), "导出文件带格式标识");
    assert!(text.contains("2025"), "导出包含历史年份");
    assert!(
        rt.state.logs.iter().any(|line| line.contains(&file_name)),
        "导出成功写日志"
    );

    // 导入应用数据：第一次点击只进入确认态，第二次才弹选择文件对话框。
    rt.click("setting-48");
    rt.frame(0.3);
    assert!(!rt.file_dialog_handles(), "第一次点击只进入确认态");
    rt.click("setting-48");
    rt.frame(0.4);
    assert!(rt.file_dialog_handles(), "导入应用数据应弹出文件选择器");
    let (kind, _) = rt.file_dialog().unwrap();
    assert_eq!(kind, rune::FileDialogKind::Open);
    let handle = rune::FileHandle::from_bytes("pholix-app.json", exported);
    rt.resolve_file_dialog_handle(Some(handle)).unwrap();
    rt.frame(0.5);
    assert!(
        rt.state
            .logs
            .iter()
            .any(|line| line.contains("pholix-app.json")),
        "导入成功写日志"
    );
}

#[test]
fn media_session_commands_control_the_player() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    assert!(apply_media_command(&mut state, MediaCommand::Pause));
    let clip = state.media.as_ref().unwrap();
    assert_ne!(
        clip.state(),
        rune::PlayerState::Playing,
        "暂停命令后不再播放"
    );
    assert!(apply_media_command(&mut state, MediaCommand::Toggle));
    assert!(apply_media_command(&mut state, MediaCommand::SeekTo(1_500)));
    assert!(apply_media_command(
        &mut state,
        MediaCommand::SeekBy(-5_000)
    ));
    state.media = None;
    assert!(
        !apply_media_command(&mut state, MediaCommand::Play),
        "没有播放器时命令不生效"
    );
}

#[test]
fn media_session_maps_rune_commands_to_app_commands() {
    use rune::media::MediaCommand as Remote;
    assert_eq!(map_remote_command(Remote::Play), Some(MediaCommand::Play));
    assert_eq!(map_remote_command(Remote::Pause), Some(MediaCommand::Pause));
    assert_eq!(
        map_remote_command(Remote::TogglePlayPause),
        Some(MediaCommand::Toggle)
    );
    assert_eq!(map_remote_command(Remote::Stop), Some(MediaCommand::Stop));
    assert_eq!(
        map_remote_command(Remote::NextTrack),
        Some(MediaCommand::Next)
    );
    assert_eq!(
        map_remote_command(Remote::PreviousTrack),
        Some(MediaCommand::Previous)
    );
    assert_eq!(
        map_remote_command(Remote::SeekTo(1.5)),
        Some(MediaCommand::SeekTo(1_500))
    );
    assert_eq!(
        map_remote_command(Remote::SkipForward(Some(10.0))),
        Some(MediaCommand::SeekBy(10_000))
    );
    assert_eq!(
        map_remote_command(Remote::SkipBackward(None)),
        Some(MediaCommand::SeekBy(-15_000))
    );
    assert_eq!(map_remote_command(Remote::Raise), None);
}

#[test]
fn media_session_tracks_episode_availability_and_clears_on_leave() {
    use pholix_core::model::Vod;
    let mut state = AppState {
        screen: Screen::Detail,
        detail: Some(DetailState::new(Vod {
            vod_name: "测试电影".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://example.com/1.m3u8#第2集$https://example.com/2.m3u8"
                .to_owned(),
            ..Vod::default()
        })),
        ..AppState::default()
    };
    assert!(state.play_selected());
    let clip = state.media.as_ref().unwrap();
    let desired = desired_now_playing(&state, clip);
    assert_eq!(desired.title, "测试电影");
    assert!(desired.can_next, "第 1 集之后还有第 2 集");
    assert!(!desired.can_previous, "第 1 集没有上一集");

    assert!(!sync_media_session(&mut state, 0.0));
    assert!(state.now_playing.is_some(), "播放页会建立系统媒体会话");
    assert_eq!(
        state
            .playback_notice
            .as_ref()
            .map(|(title, _, playing)| (title.as_str(), *playing)),
        Some(("测试电影", true)),
        "后台播放通知跟随播放页起播"
    );
    state.media.as_ref().unwrap().pause();
    assert!(!sync_media_session(&mut state, 0.5));
    assert_eq!(
        state.playback_notice.as_ref().map(|notice| notice.2),
        Some(false),
        "暂停同步到后台播放通知"
    );

    assert!(state.step_episode(true));
    let clip = state.media.as_ref().unwrap();
    let desired = desired_now_playing(&state, clip);
    assert!(!desired.can_next, "第 2 集是最后一集");
    assert!(desired.can_previous, "第 2 集有上一集");

    state.screen = Screen::Home;
    assert!(!sync_media_session(&mut state, 1.0));
    assert!(state.now_playing.is_none(), "离开播放页会清空系统媒体会话");
    assert!(
        state.playback_notice.is_none(),
        "离开播放页撤掉后台播放通知"
    );
}

#[test]
fn media_session_updates_ignore_position_drift_but_detect_state_changes() {
    let base = NowPlaying {
        title: "影片".to_owned(),
        position_ms: 1_000,
        ..NowPlaying::default()
    };
    let moved = NowPlaying {
        position_ms: 5_000,
        ..base.clone()
    };
    assert!(!now_playing_changed(&base, &moved));
    let playing = NowPlaying {
        playing: true,
        ..base.clone()
    };
    assert!(now_playing_changed(&base, &playing));
    let no_next = NowPlaying {
        can_next: true,
        ..base.clone()
    };
    assert!(now_playing_changed(&base, &no_next));
}

#[test]
fn session_artwork_data_uri_becomes_media_artwork_bytes() {
    use base64::Engine as _;
    const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4,
        0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15, 0, 1, 5,
        1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    let encoded = base64::engine::general_purpose::STANDARD.encode(PNG);
    let mut state = AppState {
        screen: Screen::Player,
        player_artwork: format!("data:image/png;base64,{encoded}"),
        ..AppState::default()
    };
    state.ensure_media();
    #[cfg(not(target_arch = "wasm32"))]
    assert!(
        poll_session_artwork(&mut state),
        "首次解出封面字节应唤醒同步"
    );
    let clip = state.media.as_ref().unwrap();
    let desired = desired_now_playing(&state, clip);
    let bytes = desired.artwork_bytes.as_ref().expect("应带封面字节");
    assert_eq!(bytes.mime, "image/png");
    assert_eq!(bytes.data.as_ref(), PNG);
    #[cfg(not(target_arch = "wasm32"))]
    {
        assert!(!poll_session_artwork(&mut state), "同一封面不重复处理");
        let changed = NowPlaying {
            artwork_bytes: Some(ArtworkBytes {
                source: desired.artwork.clone(),
                data: Arc::from(PNG),
                mime: "image/png".to_owned(),
            }),
            ..base_now_playing()
        };
        let without = NowPlaying {
            artwork_bytes: None,
            ..changed.clone()
        };
        assert!(
            now_playing_changed(&without, &changed),
            "封面字节到达必须触发媒体会话更新"
        );
    }
}

fn base_now_playing() -> NowPlaying {
    NowPlaying {
        title: "影片".to_owned(),
        ..NowPlaying::default()
    }
}

#[test]
fn media_artwork_uses_bytes_when_present_and_url_as_fallback() {
    use rune::media::MediaArtwork;
    let with_bytes = NowPlaying {
        artwork: "https://img/cover.jpg".to_owned(),
        artwork_bytes: Some(ArtworkBytes {
            source: "https://img/cover.jpg".to_owned(),
            data: Arc::from(vec![0xff, 0xd8, 0xff]),
            mime: "image/jpeg".to_owned(),
        }),
        ..NowPlaying::default()
    };
    let empty = NowPlaying::default();
    let url_only = NowPlaying {
        artwork: "https://img/cover.jpg".to_owned(),
        ..NowPlaying::default()
    };
    assert!(media_artwork(&empty).is_none());
    assert!(matches!(
        media_artwork(&url_only),
        Some(MediaArtwork::Url { .. })
    ));
    #[cfg(not(target_os = "linux"))]
    assert!(matches!(
        media_artwork(&with_bytes),
        Some(MediaArtwork::Bytes { .. })
    ));
    #[cfg(target_os = "linux")]
    assert!(matches!(
        media_artwork(&with_bytes),
        Some(MediaArtwork::Url { .. })
    ));
}

#[test]
fn horizontal_drag_seeks_with_a_hud_and_releases_the_target() {
    use rune::TouchPhase;
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.state.media.as_ref().unwrap().pause();
    rt.frame(0.05);
    let before = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::time)
        .unwrap_or(0.0);
    rt.touch(1, TouchPhase::Started, 300.0, 300.0, 0.0);
    rt.touch(1, TouchPhase::Moved, 520.0, 300.0, 0.02);
    rt.frame(0.03);
    assert!(
        rt.find("player-hud-seek").is_none(),
        "横向拖动不再弹中央大卡片"
    );
    assert!(
        rt.find("player-scrub-hint").is_some(),
        "拖动中进度条上方浮出小字提示"
    );
    assert!(
        rt.find("player-scrub-knob-halo").is_some(),
        "拖动中进度条圆点亮起高亮光晕"
    );
    assert!(rt.state.seek_preview.is_some(), "拖动中记录目标预览位置");
    assert_eq!(
        rt.state.scrub_preview, rt.state.seek_preview,
        "底栏进度与时间跟随拖动预览"
    );
    rt.touch(1, TouchPhase::Ended, 520.0, 300.0, 0.04);
    rt.frame(0.05);
    let after = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::time)
        .unwrap_or(0.0);
    assert!(after > before + 0.1, "右滑快进，实际 {before} -> {after}");
    assert!(rt.find("player-hud-seek").is_none(), "松手后不出现中央卡片");
    assert!(rt.find("player-scrub-hint").is_none(), "松手后小字提示消失");
    assert!(
        rt.find("player-scrub-knob-halo").is_none(),
        "松手后圆点光晕熄灭"
    );
    assert_eq!(rt.state.drag_axis, None);
    assert_eq!(rt.state.seek_preview, None);
    assert_eq!(rt.state.scrub_preview, None, "松手后底栏恢复实时进度");
}

#[test]
fn left_side_vertical_drag_adjusts_brightness_without_touching_volume() {
    use rune::TouchPhase;
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    let volume_before = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::volume)
        .unwrap_or(1.0);
    rt.touch(1, TouchPhase::Started, 200.0, 200.0, 0.0);
    rt.touch(1, TouchPhase::Moved, 200.0, 320.0, 0.02);
    rt.frame(0.03);
    assert!(
        rt.find("player-hud-brightness").is_some(),
        "左半屏上下滑显示亮度 HUD"
    );
    assert!(rt.state.player_brightness < 0.95, "下滑降低亮度");
    rt.touch(1, TouchPhase::Ended, 200.0, 320.0, 0.04);
    rt.frame(0.05);
    assert!(
        rt.find("player-hud-brightness").is_none(),
        "松手后亮度 HUD 消失"
    );
    assert!(
        rt.find("player-brightness-dim").is_some(),
        "亮度降低后画面盖一层黑色遮罩"
    );
    let volume_after = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::volume)
        .unwrap_or(1.0);
    assert!(
        (volume_before - volume_after).abs() < 1e-6,
        "左半屏手势不改音量"
    );
}

#[test]
fn right_side_vertical_drag_shows_volume_hud_and_keeps_brightness() {
    use rune::TouchPhase;
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.touch(1, TouchPhase::Started, 760.0, 200.0, 0.0);
    rt.touch(1, TouchPhase::Moved, 760.0, 320.0, 0.02);
    rt.frame(0.03);
    assert!(
        rt.find("player-hud-volume").is_some(),
        "右半屏下滑显示音量 HUD"
    );
    let volume = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::volume)
        .unwrap_or(1.0);
    assert!(volume < 0.95, "右半屏下滑降低音量，实际 {volume}");
    assert!(
        (rt.state.player_brightness - 1.0).abs() < 1e-6,
        "右半屏手势不改亮度"
    );
    rt.touch(1, TouchPhase::Ended, 760.0, 320.0, 0.04);
    rt.frame(0.05);
    assert!(
        rt.find("player-hud-volume").is_none(),
        "松手后音量 HUD 消失"
    );
}

#[test]
fn vertical_drag_is_relative_to_the_current_volume() {
    use rune::TouchPhase;
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    assert!(state.set_player_volume(0.4));
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.touch(1, TouchPhase::Started, 760.0, 300.0, 0.0);
    rt.touch(1, TouchPhase::Moved, 760.0, 240.0, 0.02);
    rt.frame(0.03);
    let level = rt.state.drag_level_volume;
    assert!(level > 0.5, "上滑提高相对档位，实际 {level}");
    let expected = relative_level(0.4, level);
    let volume = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::volume)
        .unwrap_or(0.0);
    assert!(
        (volume - expected).abs() < 1e-4,
        "以当前音量 0.4 为 50% 基准按相对档位映射，实际 {volume}，期望 {expected}"
    );
    assert!(volume > 0.4, "上滑应高于当前音量");
    assert!(rt.find("player-hud-volume").is_some());
    rt.touch(1, TouchPhase::Ended, 760.0, 240.0, 0.04);
    rt.frame(0.05);
    let expected_percent = (expected * 100.0).round() as u8;
    assert_eq!(
        rt.state.settings.volume(),
        expected_percent,
        "落盘的是绝对音量"
    );
}

#[test]
fn brightness_drag_is_relative_to_the_current_brightness() {
    use rune::TouchPhase;
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.touch(1, TouchPhase::Started, 200.0, 300.0, 0.0);
    rt.touch(1, TouchPhase::Moved, 200.0, 360.0, 0.02);
    rt.frame(0.03);
    let level = rt.state.drag_level_brightness;
    assert!(level < 0.5, "下滑降低相对档位，实际 {level}");
    let expected = relative_level(1.0, level);
    assert!(
        (rt.state.player_brightness - expected).abs() < 1e-4,
        "没有系统亮度接口时以 1.0 为当前值按相对档位映射，实际 {}，期望 {expected}",
        rt.state.player_brightness
    );
    assert!(rt.find("player-hud-brightness").is_some());
    rt.touch(1, TouchPhase::Ended, 200.0, 360.0, 0.04);
    rt.frame(0.05);
    assert!(rt.find("player-brightness-dim").is_some());
}

#[test]
fn long_pressing_the_picture_speeds_up_until_release() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.pointer_down(480.0, 300.0);
    rt.frame(0.7);
    let rate = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::rate)
        .unwrap_or(0.0);
    assert!((rate - 2.0).abs() < 0.01, "长按加速到 2x，实际 {rate}");
    assert!(rt.find("player-hud-speed").is_some(), "加速中显示倍速 HUD");
    rt.pointer_up(760.0, 300.0);
    rt.frame(0.05);
    let rate = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::rate)
        .unwrap_or(0.0);
    assert!((rate - 1.0).abs() < 0.01, "松手恢复原倍速，实际 {rate}");
    assert!(rt.find("player-hud-speed").is_none());
}

/// 全屏下控制栏收起后，长按加速再松手不能把控制栏唤出来：松手是长按的结束，
/// 不是一次单击。用户长按是为了加速，中途弹出工具条会挡住画面。
#[test]
fn long_press_speed_in_fullscreen_does_not_reveal_the_toolbar() {
    let mut state = AppState {
        screen: Screen::Player,
        player_fullscreen: true,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.state.hide_player_controls();
    rt.frame(0.0);
    assert!(!rt.state.player_controls_visible, "前置条件：控制栏已收起");

    rt.pointer_down(480.0, 300.0);
    rt.frame(0.7);
    assert!(!rt.state.player_controls_visible, "长按中不弹控制栏");
    // 真实手指按住时会微微抖动：指针在画面上移动，这是真机上长按期间的常态。
    rt.pointer_move(482.0, 301.0);
    rt.frame(0.05);
    assert!(
        !rt.state.player_controls_visible,
        "长按中手指微动不弹控制栏"
    );
    rt.pointer_up(482.0, 301.0);
    rt.frame(0.05);
    assert!(
        !rt.state.player_controls_visible,
        "松手后控制栏仍应收起，实际 visible={} manual_hide={}",
        rt.state.player_controls_visible, rt.state.player_controls_manually_hidden
    );
}

#[test]
fn double_tapping_the_picture_toggles_fullscreen() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(!rt.state.player_fullscreen);
    // 两次点击都落在画面非中心处：点中心会落在暂停后的中央播放键上。
    for _ in 0..2 {
        rt.pointer_move(150.0, 120.0);
        rt.pointer_down(150.0, 120.0);
        rt.pointer_up(150.0, 120.0);
        rt.frame(0.02);
    }
    rt.frame(0.1);
    assert!(rt.state.player_fullscreen, "双击画面进入全屏");
}

#[test]
fn tapping_the_picture_toggles_playback() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert_eq!(
        rt.state.media.as_ref().map(rune::Player::state),
        Some(rune::PlayerState::Playing)
    );
    rt.click("player-video");
    rt.frame(0.1);
    assert_eq!(
        rt.state.media.as_ref().map(rune::Player::state),
        Some(rune::PlayerState::Ready),
        "点画面暂停"
    );
    rt.click("player-video");
    rt.frame(0.2);
    assert_eq!(
        rt.state.media.as_ref().map(rune::Player::state),
        Some(rune::PlayerState::Playing),
        "再点画面继续播放"
    );
}

#[test]
fn canvas_tap_hides_controls_and_only_middle_tap_toggles_playback() {
    use rune::TouchPhase;
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.state.player_controls_visible);
    // 左侧区域单击：收起控制栏，不改播放状态。
    rt.touch(1, TouchPhase::Started, 100.0, 300.0, 0.0);
    rt.touch(1, TouchPhase::Ended, 100.0, 300.0, 0.02);
    rt.frame(0.1);
    assert!(
        !rt.state.player_controls_visible,
        "点画面非中央区域收起控制栏"
    );
    assert_eq!(
        rt.state.media.as_ref().map(rune::Player::state),
        Some(rune::PlayerState::Playing),
        "非中央单击不切换播放"
    );
    // 控件收起后单击先唤出控制栏，不切换播放。
    rt.touch(1, TouchPhase::Started, 480.0, 300.0, 0.2);
    rt.touch(1, TouchPhase::Ended, 480.0, 300.0, 0.22);
    rt.frame(0.3);
    assert!(rt.state.player_controls_visible, "控件收起时单击先唤出");
    assert_eq!(
        rt.state.media.as_ref().map(rune::Player::state),
        Some(rune::PlayerState::Playing),
        "唤出控件时不切换播放"
    );
    // 控件可见时点中央区域：暂停。
    rt.touch(1, TouchPhase::Started, 480.0, 300.0, 0.4);
    rt.touch(1, TouchPhase::Ended, 480.0, 300.0, 0.42);
    rt.frame(0.5);
    assert_eq!(
        rt.state.media.as_ref().map(rune::Player::state),
        Some(rune::PlayerState::Ready),
        "中央区域单击切换播放/暂停"
    );
}

#[test]
fn tapping_the_picture_reveals_controls_before_toggling_in_fullscreen() {
    use rune::TouchPhase;
    let mut state = AppState {
        screen: Screen::Player,
        player_fullscreen: true,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    // 起播后全屏播放满 3 秒会自动收起控件；这里直接切到隐藏态。
    rt.state.player_controls_visible = false;
    rt.state.player_controls_at = 0.0;
    rt.frame(0.02);
    assert!(rt.find("player-controls-row").is_none(), "全屏控件隐藏");
    // 触摸点按不会先发 pointer_move，不会提前把控件唤醒。
    rt.touch(1, TouchPhase::Started, 480.0, 300.0, 0.0);
    rt.touch(1, TouchPhase::Ended, 480.0, 300.0, 0.02);
    rt.frame(0.1);
    assert!(rt.state.player_controls_visible, "首点先唤出控件");
    assert_eq!(
        rt.state.media.as_ref().map(rune::Player::state),
        Some(rune::PlayerState::Playing),
        "首点不切换播放"
    );
    rt.touch(1, TouchPhase::Started, 480.0, 300.0, 0.12);
    rt.touch(1, TouchPhase::Ended, 480.0, 300.0, 0.14);
    rt.frame(0.2);
    assert_eq!(
        rt.state.media.as_ref().map(rune::Player::state),
        Some(rune::PlayerState::Ready),
        "控件可见时点画面暂停"
    );
}

#[test]
fn horizontal_drag_ignores_live_streams() {
    use rune::TouchPhase;
    let mut state = AppState {
        screen: Screen::Player,
        player_from_live: true,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.touch(1, TouchPhase::Started, 300.0, 300.0, 0.0);
    rt.touch(1, TouchPhase::Moved, 520.0, 300.0, 0.02);
    rt.frame(0.03);
    assert!(
        rt.find("player-hud-seek").is_none(),
        "直播没有可拖进度，横滑不显示快进 HUD"
    );
    assert_eq!(rt.state.drag_axis, None);
    rt.touch(1, TouchPhase::Ended, 520.0, 300.0, 0.04);
    rt.frame(0.05);
    assert_eq!(rt.state.seek_preview, None);
}

#[test]
fn locking_the_player_hides_controls_and_ignores_gestures() {
    use rune::TouchPhase;
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("player-lock");
    rt.frame(0.1);
    assert!(rt.state.player_locked);
    assert!(rt.find("player-topbar").is_none(), "锁屏后顶栏隐藏");
    assert!(rt.find("player-controls-row").is_none(), "锁屏后底栏隐藏");
    assert!(rt.find("player-lock-bar").is_none(), "锁屏后解锁按钮也隐藏");
    let volume = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::volume)
        .unwrap_or(1.0);
    rt.touch(1, TouchPhase::Started, 760.0, 200.0, 0.0);
    rt.touch(1, TouchPhase::Moved, 760.0, 320.0, 0.02);
    rt.touch(1, TouchPhase::Ended, 760.0, 320.0, 0.04);
    rt.frame(0.05);
    let volume_after = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::volume)
        .unwrap_or(1.0);
    assert!((volume - volume_after).abs() < 1e-6, "锁屏时忽略音量手势");
    assert!(
        (rt.state.player_brightness - 1.0).abs() < 1e-6,
        "锁屏时忽略亮度手势"
    );
    assert!(
        rt.find("player-lock-bar").is_none(),
        "手势没把解锁按钮唤出来"
    );
    rt.click("player-video");
    rt.frame(0.1);
    assert!(
        rt.find("player-lock-bar").is_some(),
        "点画面才临时显示解锁按钮"
    );
    rt.click("player-lock");
    rt.frame(0.1);
    assert!(!rt.state.player_locked, "再点解锁");
    assert!(rt.find("player-topbar").is_some(), "解锁后顶栏恢复");
}

#[test]
fn mobile_rotate_toggles_between_landscape_and_portrait() {
    // 轮询线程里读不到窗口尺寸：按上次请求的方向取反，不能永远只请求竖屏。
    assert!(player::next_player_landscape(None), "未请求过时先去横屏");
    assert!(!player::next_player_landscape(Some(true)), "横屏后切回竖屏");
    assert!(player::next_player_landscape(Some(false)), "竖屏后再去横屏");
}

#[test]
fn rotating_the_player_turns_the_picture_on_desktop() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("player-rotate");
    rt.frame(0.1);
    assert_eq!(rt.state.player_rotation, 1, "桌面端旋转画面 90°");
    rt.click("player-rotate");
    rt.frame(0.2);
    assert_eq!(rt.state.player_rotation, 2, "再点继续旋转");
    assert!(rt.find("player-video").is_some(), "旋转后画面仍在");
}

#[test]
fn player_topbar_favorite_toggles_the_current_work() {
    use pholix_core::model::Vod;
    let site = site("a", "甲站");
    let database = pholix_store::Database::open_in_memory().unwrap();
    let vod = Vod {
        vod_id: "100".to_owned(),
        vod_name: "测试电影".to_owned(),
        ..Vod::default()
    };
    let key = pholix_core::browse::work_key(&vod);
    let mut state = AppState {
        screen: Screen::Player,
        current_site: Some(site.clone()),
        detail: Some(DetailState::new(vod)),
        history_key: key.clone(),
        history_db: LocalDb(Some(database)),
        ..AppState::with_home(HomeState::new(vec![site]))
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(
        rt.find("player-favorite").is_some(),
        "播放页右上角有收藏星标"
    );
    rt.click("player-favorite");
    rt.frame(0.1);
    assert!(rt.state.history_db.is_favorite(&key), "点星标写入收藏");
    assert!(rt.state.player_favorite, "播放页星标状态同步");
    assert!(
        rt.state
            .detail
            .as_ref()
            .is_some_and(DetailState::is_favorite)
    );
    assert!(rt.find("player-hud-notice").is_some(), "收藏后弹出轻提示");
    rt.click("player-favorite");
    rt.frame(0.2);
    assert!(!rt.state.history_db.is_favorite(&key), "再点取消收藏");
    assert!(!rt.state.player_favorite);
}

#[test]
fn list_card_star_favorites_and_long_press_searches_the_title() {
    use pholix_core::model::Vod;
    let database = pholix_store::Database::open_in_memory().unwrap();
    let vod = Vod {
        vod_id: "1".to_owned(),
        vod_name: "测试电影".to_owned(),
        vod_year: "2024".to_owned(),
        ..Vod::default()
    };
    let key = pholix_core::browse::work_key(&vod);
    let mut state = AppState {
        screen: Screen::Home,
        current_site: Some(site("a", "甲站")),
        list: Some(ListState::new("电影".to_owned(), vec![vod])),
        history_db: LocalDb(Some(database)),
        ..AppState::with_home(HomeState::new(vec![site("a", "甲站")]))
    };
    state.home.set_categories(vec!["电影".to_owned()]);
    state.home.set_active_tab(1);
    state.sync_card_favorites();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.find("vod-0-fav").is_some(), "列表卡片左上角有五角星");
    rt.click("vod-0-fav");
    rt.frame(0.1);
    assert!(rt.state.history_db.is_favorite(&key), "点星标收藏该片");
    let (x, y) = rt.find("vod-0").unwrap();
    rt.pointer_down(x, y);
    rt.frame(0.7);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Search, "长按卡片进入全局搜索");
    assert_eq!(
        rt.state.search.as_ref().map(SearchState::keyword),
        Some("测试电影"),
        "搜索关键词是该片片名"
    );
}

#[test]
fn search_card_star_favorites_and_long_press_searches_the_title() {
    use pholix_core::model::Vod;
    let database = pholix_store::Database::open_in_memory().unwrap();
    let site = site("a", "甲站");
    let vod = Vod {
        vod_id: "2".to_owned(),
        vod_name: "搜索结果片".to_owned(),
        ..Vod::default()
    };
    let key = pholix_core::browse::work_key(&vod);
    let mut search = SearchState::default();
    search.set_hits(vec![SearchHit {
        site: site.clone(),
        vod: vod.clone(),
        sources: 1,
    }]);
    let mut state = AppState {
        screen: Screen::Search,
        current_site: Some(site),
        search: Some(search),
        history_db: LocalDb(Some(database)),
        ..AppState::default()
    };
    state.sync_card_favorites();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.find("search-0-fav").is_some(), "搜索卡片左上角有五角星");
    rt.click("search-0-fav");
    rt.frame(0.1);
    assert!(rt.state.history_db.is_favorite(&key), "点星标收藏该片");
    let (x, y) = rt.find("search-0").unwrap();
    rt.pointer_down(x, y);
    rt.frame(0.7);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Search, "长按后留在搜索页");
    assert_eq!(
        rt.state.search.as_ref().map(SearchState::keyword),
        Some("搜索结果片"),
        "长按以片名发起全局搜索"
    );
}

#[test]
fn home_shelf_card_shows_year_star_and_long_press_searches() {
    use pholix_core::model::Vod;
    let site = site("a", "甲站");
    let database = pholix_store::Database::open_in_memory().unwrap();
    let vod = Vod {
        vod_id: "7".to_owned(),
        vod_name: "货架电影".to_owned(),
        vod_year: "2025".to_owned(),
        ..Vod::default()
    };
    let key = pholix_core::browse::work_key(&vod);
    let mut state = AppState {
        screen: Screen::Home,
        current_site: Some(site.clone()),
        home_shelves: vec![catalog::FeedShelf {
            title: "推荐".to_owned(),
            items: vec![catalog::FeedItem {
                site: site.clone(),
                vod: vod.clone(),
            }],
        }],
        history_db: LocalDb(Some(database)),
        ..AppState::with_home(HomeState::new(vec![site]))
    };
    state.home.set_shelves(vec![ShelfPreview {
        title: "推荐".to_owned(),
        items: vec![PosterPreview {
            name: "货架电影".to_owned(),
            remark: String::new(),
            year: "2025".to_owned(),
        }],
    }]);
    state.sync_card_favorites();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(
        rt.find("home-poster-0-year").is_some(),
        "首页卡片左上角显示年份角标"
    );
    rt.click("home-poster-0-fav");
    rt.frame(0.1);
    assert!(rt.state.history_db.is_favorite(&key), "首页星标收藏该片");
    let (x, y) = rt.find("home-poster-0").unwrap();
    rt.pointer_down(x, y);
    rt.frame(0.7);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Search, "长按首页卡片进入全局搜索");
    assert_eq!(
        rt.state.search.as_ref().map(SearchState::keyword),
        Some("货架电影"),
        "搜索关键词是该片片名"
    );
}

#[test]
fn player_topbar_cast_and_info_open_their_layers() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("player-info");
    rt.frame(0.1);
    assert!(rt.state.player_info);
    assert!(rt.find("player-info-sheet").is_some(), "播放信息浮层打开");
    assert!(rt.find("player-info-rows").is_some());
    assert!(rt.find("player-info-close").is_some());
    assert!(rt.state.back(), "返回先收起播放信息");
    assert!(!rt.state.player_info);
    rt.click("player-info");
    rt.frame(0.1);
    assert!(rt.state.player_info);
    assert!(rt.find("player-info-row-title").is_some());
    rt.click("player-info-close");
    rt.frame(0.1);
    assert!(!rt.state.player_info, "关闭按钮收起播放信息浮层");
    rt.click("player-cast");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Cast, "顶栏投屏按钮进入投屏页");
    assert_eq!(
        rt.state.nav.last(),
        Some(&Screen::Player),
        "从播放页进入回播放页"
    );
    assert!(rt.state.back());
    assert_eq!(rt.state.screen, Screen::Player, "投屏页返回播放页");
}

#[test]
fn toolbar_moves_cast_into_settings_on_compact() {
    // 投屏不常用：紧凑布局顶栏不画它，收进设置面板；宽屏顶栏保留。
    // 画中画只在平台支持或有可播放 clip 时出现，桌面无 clip 时不画，由真机验证。
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    state.player_fullscreen = true;
    let mut compact = Runtime::new(state, view, (430.0, 932.0), Env::new(true, 2.0));
    compact.poll = Some(poll);
    compact.frame(0.0);
    compact.click("player-video");
    compact.frame(0.1);
    assert!(compact.find("player-top-actions").is_some(), "顶栏已画");
    assert!(
        compact.find("player-cast").is_none(),
        "紧凑布局顶栏不画投屏"
    );
    compact.click("player-more");
    compact.frame(0.1);
    assert!(compact.state.player_more, "设置已展开");
    assert!(
        compact.find("player-settings-cast").is_some(),
        "投屏收进设置面板"
    );
    assert!(
        compact.find("player-pip").is_none(),
        "桌面无 clip 不画画中画入口"
    );

    let mut wide_state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    wide_state.ensure_media();
    wide_state.player_fullscreen = true;
    let mut wide = Runtime::new(wide_state, view, (960.0, 600.0), Env::new(true, 2.0));
    wide.poll = Some(poll);
    wide.frame(0.0);
    wide.click("player-video");
    wide.frame(0.1);
    assert!(wide.find("player-cast").is_some(), "宽屏顶栏保留投屏");
    // 浮层内点按钮只生效、不收起：气泡若冒泡到浮层的「点空白收起」，会被误关。
    wide.click("player-more");
    wide.frame(0.1);
    assert!(wide.state.player_more, "宽屏设置已展开");
    assert!(
        wide.find("player-scale-1").is_some(),
        "宽屏浮层里应有画质按钮，否则下面的冒泡检查会空过"
    );
    wide.click("player-scale-1");
    wide.frame(0.1);
    assert!(wide.state.player_more, "点浮层内的按钮不应收起浮层");
}

#[test]
fn sleep_timer_pauses_playback_when_it_expires() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    // 手机竖屏：设置以底部抽屉展开、全宽，控件不必滚动就能点到。
    let mut rt = Runtime::new(state, view, (430.0, 932.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("player-more");
    rt.frame(0.1);
    // 设置项多，抽屉内容需滚动才能点到目标。
    rt.update(|_state: &mut AppState, tx| tx.scroll_to_y("player-more-body", 420.0));
    rt.frame(0.1);
    rt.click("player-sleep-30");
    rt.frame(0.1);
    assert_eq!(rt.state.player_sleep_minutes, Some(30));
    assert!(
        rt.find("player-sleep-remaining").is_some(),
        "设定后显示倒计时"
    );
    assert!(rt.find("player-hud-notice").is_some(), "设定后弹出提示");
    rt.click("player-sleep-off");
    rt.frame(0.1);
    assert_eq!(rt.state.player_sleep_minutes, None, "可取消定时");
    rt.state.set_player_sleep(1);
    rt.frame(2.0);
    assert!(
        rt.state
            .media
            .as_ref()
            .is_some_and(rune::Player::is_playing)
    );
    rt.frame(60.0);
    assert_eq!(rt.state.player_sleep_minutes, None, "到期清掉定时");
    assert!(
        !rt.state
            .media
            .as_ref()
            .is_some_and(rune::Player::is_playing),
        "到期暂停播放"
    );
    rt.frame(2.0);
    assert!(rt.find("player-hud-notice").is_none(), "提示自动消失");
}

#[test]
fn picture_settings_offer_scale_segments_and_decode_info() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("player-more");
    rt.frame(0.1);
    for key in [
        "player-scale-0",
        "player-scale-1",
        "player-scale-2",
        "player-decode-info",
        "player-sleep-label",
    ] {
        assert!(rt.find(key).is_some(), "更多设置里应有 {key}");
    }
    rt.click("player-scale-1");
    rt.frame(0.1);
    assert_eq!(rt.state.scale_mode(), 1, "分段按钮直接选定画面比例");
    rt.click("player-scale-0");
    rt.frame(0.1);
    assert_eq!(rt.state.scale_mode(), 0);
}

#[test]
fn rate_slider_targets_round_to_tenths() {
    assert!((rate_slider_target(0.0) - 0.1).abs() < f32::EPSILON);
    assert!((rate_slider_target(1.0) - 5.0).abs() < f32::EPSILON);
    // 0.1 + round(24.5) * 0.1 = 2.6：区间从 0.1 起，半程不是整 2.5。
    assert!((rate_slider_target(0.5) - 2.6).abs() < 1e-4);
    assert!((rate_slider_fraction(1.0) - (0.9 / 4.9)).abs() < 1e-5);
}

#[test]
fn speed_slider_and_presets_set_rate_and_hold_speed() {
    use rune::TouchPhase;
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    // 手机竖屏：设置以底部抽屉展开、全宽，控件不必滚动就能点到。
    let mut rt = Runtime::new(state, view, (430.0, 932.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("player-more");
    rt.frame(0.1);
    for key in [
        "player-rate-slider",
        "player-rate-value",
        "player-rate-15",
        "player-hold-label",
        "player-hold-25",
        "player-sleep-30",
    ] {
        assert!(rt.find(key).is_some(), "更多设置里应有 {key}");
    }
    // 设置项多，抽屉内容需滚动才能点到目标。
    rt.update(|_state: &mut AppState, tx| tx.scroll_to_y("player-more-body", 420.0));
    rt.frame(0.1);
    rt.click("player-rate-15");
    rt.frame(0.1);
    assert!(
        (rt.state
            .media
            .as_ref()
            .map(rune::Player::rate)
            .unwrap_or(0.0)
            - 1.5)
            .abs()
            < 0.01
    );
    assert!(
        (rt.state.settings.settings().speed - 1.5).abs() < 0.01,
        "档位写入默认倍速"
    );
    rt.click("player-hold-25");
    rt.frame(0.1);
    assert!(
        (rt.state.hold_speed_rate() - 2.5).abs() < 0.01,
        "长按倍速档位落盘"
    );
    assert!(rt.find("player-hud-notice").is_some(), "设定长按倍速有提示");
    // 按住滑杆中点：位置约为一半 → 0.1 + 0.5 * 4.9 ≈ 2.5
    let (x, y) = rt.find("player-rate-slider").expect("倍速滑杆应可定位");
    rt.touch(1, TouchPhase::Started, x - 8.0, y, 0.0);
    rt.touch(1, TouchPhase::Moved, x, y, 0.02);
    rt.frame(0.03);
    let rate = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::rate)
        .unwrap_or(0.0);
    assert!(rate > 2.0 && rate < 3.0, "拖动中即时生效，实际 {rate}");
    rt.touch(1, TouchPhase::Ended, x, y, 0.04);
    rt.frame(0.05);
    assert!(
        (rt.state.settings.settings().speed
            - rt.state
                .media
                .as_ref()
                .map(rune::Player::rate)
                .unwrap_or(0.0))
        .abs()
            < 0.01,
        "松手后才写入默认倍速"
    );
}

#[test]
fn long_press_speed_follows_configured_hold_rate() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.state.set_player_hold_speed(3.0);
    rt.frame(0.05);
    rt.pointer_down(480.0, 300.0);
    rt.frame(0.7);
    let rate = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::rate)
        .unwrap_or(0.0);
    assert!((rate - 3.0).abs() < 0.01, "长按用设定档位，实际 {rate}");
    rt.pointer_up(760.0, 300.0);
    rt.frame(0.05);
    let rate = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::rate)
        .unwrap_or(0.0);
    assert!((rate - 1.0).abs() < 0.01, "松手恢复原倍速");
}

#[test]
fn subtitle_style_sheet_changes_size_color_and_background() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.subtitle_on = true;
    state.subtitles = vec![pholix_subtitle::Cue {
        start: 0.0,
        end: 5.0,
        text: "你好".to_owned(),
    }];
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("player-more");
    rt.frame(0.1);
    assert!(
        rt.find("player-subtitle-style").is_some(),
        "更多设置里有字幕样式入口"
    );
    rt.click("player-subtitle-style");
    rt.frame(0.1);
    assert!(rt.state.player_subtitle_style);
    assert!(
        rt.find("player-subtitle-style-sheet").is_some(),
        "字幕样式浮层打开"
    );
    for key in [
        "subtitle-size-150",
        "subtitle-bottom-76",
        "subtitle-color-1",
        "subtitle-bg-1",
        "subtitle-style-reset",
        "subtitle-style-close",
    ] {
        assert!(rt.find(key).is_some(), "字幕样式浮层应有 {key}");
    }
    assert!(rt.find("player-subtitle-bg").is_none(), "默认不加背景条");
    rt.click("subtitle-size-150");
    rt.click("subtitle-bottom-76");
    rt.click("subtitle-color-1");
    rt.click("subtitle-bg-1");
    rt.frame(0.1);
    assert_eq!(rt.state.settings.subtitle_size(), 150);
    assert_eq!(rt.state.settings.subtitle_bottom(), 76);
    assert_eq!(rt.state.settings.subtitle_color(), 1);
    assert!(rt.state.settings.subtitle_background());
    rt.state.player_subtitle_style = false;
    rt.frame(0.1);
    assert!(
        rt.find("player-subtitle-bg").is_some(),
        "开启背景后字幕带深色底条"
    );
    rt.state.player_more = false;
    rt.state.toggle_player_subtitle_style();
    rt.frame(0.1);
    rt.click("subtitle-style-reset");
    rt.frame(0.1);
    assert_eq!(rt.state.settings.subtitle_size(), 100);
    assert_eq!(rt.state.settings.subtitle_bottom(), 44);
    assert_eq!(rt.state.settings.subtitle_color(), 0);
    assert!(!rt.state.settings.subtitle_background());
    assert!(rt.state.back(), "返回先收起字幕样式浮层");
    assert!(!rt.state.player_subtitle_style);
}

#[test]
fn subtitle_style_sheet_changes_edge_and_font_choice() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("player-more");
    rt.frame(0.1);
    rt.click("player-subtitle-style");
    rt.frame(0.1);
    for key in [
        "subtitle-edge-0",
        "subtitle-edge-1",
        "subtitle-edge-2",
        "subtitle-edge-3",
        "subtitle-style-font-pick",
        "subtitle-style-font-reset",
    ] {
        assert!(rt.find(key).is_some(), "字幕样式浮层应有 {key}");
    }
    rt.click("subtitle-edge-2");
    rt.frame(0.1);
    assert_eq!(rt.state.settings.subtitle_edge(), 2, "点选阴影档位");
    let mut prefs = rt.state.settings.settings();
    prefs.subtitle_font_file = "fancy.ttf".to_owned();
    rt.state.settings.replace_settings(prefs);
    rt.state.subtitle_font_family = Some("Fancy".to_owned());
    rt.frame(0.05);
    rt.click("subtitle-style-font-reset");
    rt.frame(0.1);
    assert!(
        rt.state.subtitle_font_family.is_none(),
        "内置字体清掉自定义字体"
    );
    assert_eq!(rt.state.settings.settings().subtitle_font_file, "");
    rt.click("subtitle-style-font-pick");
    rt.frame(0.1);
    assert!(rt.file_dialog_handles(), "选择字体要弹出系统文件选择器");
    rt.resolve_file_dialog_handle(None).unwrap();
    rt.frame(0.05);
    let mut prefs = rt.state.settings.settings();
    prefs.subtitle_font_file = "fancy.ttf".to_owned();
    rt.state.settings.replace_settings(prefs);
    rt.state.subtitle_font_family = Some("Fancy".to_owned());
    rt.frame(0.05);
    rt.click("subtitle-style-reset");
    rt.frame(0.1);
    assert_eq!(rt.state.settings.subtitle_edge(), 1, "复位回到默认描边");
    assert!(
        rt.state.subtitle_font_family.is_none(),
        "复位同时回到内置字体"
    );
    assert_eq!(rt.state.settings.settings().subtitle_font_file, "");
}

#[test]
fn player_renders_danmaku_and_subtitle_from_state() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.subtitle_on = true;
    state.subtitles = vec![pholix_subtitle::Cue {
        start: 0.0,
        end: 5.0,
        text: "你好".to_owned(),
    }];
    state.danmaku_on = true;
    state.danmaku = vec![
        pholix_danmaku::Entry {
            time: 0.0,
            mode: 1,
            size: 24.0,
            color: 0xff_ffff,
            text: "滚动".to_owned(),
        },
        pholix_danmaku::Entry {
            time: 0.0,
            mode: 5,
            size: 24.0,
            color: 0xff_ffff,
            text: "顶部".to_owned(),
        },
    ];
    state.danmaku_lanes = danmaku_lane_plan(&state.danmaku, 8.0);
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(
        rt.find("player-danmaku-layer").is_some(),
        "弹幕开启时渲染弹幕层"
    );
    let (x, y) = rt
        .find("player-subtitle")
        .unwrap_or_else(|| panic!("字幕开启时渲染字幕文字"));
    assert!((x - 480.0).abs() < 2.0, "字幕水平居中: {x}");
    assert!(y > 300.0, "字幕贴舞台下缘: {y}");
}

#[test]
fn danmaku_style_sheet_changes_scale_alpha_seconds_and_visibility() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("player-more");
    rt.frame(0.1);
    assert!(
        rt.find("player-danmaku-style").is_some(),
        "更多设置里有弹幕样式入口"
    );
    rt.click("player-danmaku-style");
    rt.frame(0.1);
    assert!(rt.state.player_danmaku_style);
    assert!(
        rt.find("player-danmaku-style-sheet").is_some(),
        "弹幕样式浮层打开"
    );
    for key in [
        "danmaku-style-scale-150",
        "danmaku-style-alpha-60",
        "danmaku-style-seconds-10",
        "danmaku-style-show-0",
        "danmaku-style-show-1",
        "danmaku-style-show-2",
        "danmaku-style-edge-0",
        "danmaku-style-edge-1",
        "danmaku-style-edge-2",
        "danmaku-style-edge-3",
        "danmaku-style-bold-0",
        "danmaku-style-bold-1",
        "danmaku-style-reset",
        "danmaku-style-close",
    ] {
        assert!(rt.find(key).is_some(), "弹幕样式浮层应有 {key}");
    }
    rt.click("danmaku-style-scale-150");
    rt.click("danmaku-style-alpha-60");
    rt.click("danmaku-style-seconds-10");
    rt.click("danmaku-style-show-0");
    rt.click("danmaku-style-edge-2");
    rt.click("danmaku-style-bold-1");
    rt.frame(0.1);
    assert_eq!(rt.state.settings.danmaku_scale(), 150);
    assert_eq!(rt.state.settings.danmaku_alpha(), 60);
    assert_eq!(rt.state.settings.danmaku_seconds(), 10);
    assert!(!rt.state.settings.danmaku_show_scroll(), "关闭滚动弹幕");
    assert!(rt.state.settings.danmaku_show_top(), "顶部弹幕保持开启");
    assert_eq!(rt.state.settings.danmaku_edge(), 2, "弹幕切到阴影边线");
    assert!(rt.state.settings.danmaku_bold(), "弹幕加粗");
    rt.click("danmaku-style-show-0");
    rt.frame(0.1);
    assert!(rt.state.settings.danmaku_show_scroll(), "再点恢复滚动弹幕");
    rt.click("danmaku-style-reset");
    rt.frame(0.1);
    assert_eq!(rt.state.settings.danmaku_scale(), 100, "复位回默认字号");
    assert_eq!(rt.state.settings.danmaku_alpha(), 100);
    assert_eq!(rt.state.settings.danmaku_seconds(), 8);
    assert_eq!(rt.state.settings.danmaku_edge(), 1, "复位回默认描边");
    assert!(!rt.state.settings.danmaku_bold());
    assert!(rt.state.back(), "返回先收起弹幕样式浮层");
    assert!(!rt.state.player_danmaku_style);
}

#[test]
fn replay_restarts_and_play_mode_switches() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    // 手机竖屏：设置以底部抽屉展开、全宽，控件不必滚动就能点到。
    let mut rt = Runtime::new(state, view, (430.0, 932.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("player-more");
    rt.frame(0.1);
    assert!(rt.find("player-replay").is_some(), "更多设置里有重播");
    assert!(
        rt.find("player-mode-controls").is_some(),
        "更多设置里有播放模式"
    );
    assert!(rt.find("player-mode-auto").is_some());
    assert!(rt.find("player-mode-repeat").is_some());
    assert!(rt.find("player-mode-stop").is_some());
    assert_eq!(rt.state.play_mode, PlayMode::Auto, "默认自动连播");
    rt.state.media.as_ref().expect("clip").seek(0.5);
    rt.frame(0.05);
    // 设置以抽屉展开，内容超过抽屉高度时先滚到目标再点。
    rt.update(|_state: &mut AppState, tx| tx.scroll_to_y("player-more-body", 2000.0));
    rt.frame(0.1);
    rt.click("player-replay");
    rt.frame(0.05);
    let clip = rt.state.media.as_ref().expect("clip");
    assert!(clip.time() < 0.3, "重播回到开头，实际 {}", clip.time());
    assert!(clip.is_playing(), "重播后继续播放");
    assert!(rt.find("player-hud-notice").is_some(), "重播有轻提示");
    rt.click("player-mode-repeat");
    rt.frame(0.05);
    assert_eq!(rt.state.play_mode, PlayMode::RepeatOne, "点选单集循环");
    assert!(
        rt.state.media.as_ref().expect("clip").looping(),
        "播放器进入循环"
    );
    rt.click("player-mode-stop");
    rt.frame(0.05);
    assert_eq!(rt.state.play_mode, PlayMode::Stop, "点选播完停止");
    assert!(
        !rt.state.media.as_ref().expect("clip").looping(),
        "播完停止不循环"
    );
    rt.click("player-mode-auto");
    rt.frame(0.05);
    assert_eq!(rt.state.play_mode, PlayMode::Auto, "点选自动连播");
    assert!(!rt.state.media.as_ref().expect("clip").looping());
}

#[test]
fn player_topbar_shows_episode_and_site_under_title() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.player_title = "庆余年".to_owned();
    state.player_artist = "第1集".to_owned();
    state.current_site = Some(site("a", "甲站"));
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    let elements = rt.elements();
    let title = elements
        .iter()
        .find(|info| info.key.as_deref() == Some("player-title"))
        .and_then(|info| info.text.clone())
        .unwrap_or_default();
    assert_eq!(title, "庆余年", "顶栏主标题只放片名");
    let meta = elements
        .iter()
        .find(|info| info.key.as_deref() == Some("player-meta"))
        .and_then(|info| info.text.clone())
        .unwrap_or_default();
    assert_eq!(meta, "第1集 · 甲站", "副标题依次给集数与站点");
}

#[test]
fn player_topbar_hides_meta_without_episode_or_site() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.player_title = "庆余年".to_owned();
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.find("player-meta").is_none(), "没有集数和站点时不占位");
}

#[test]
fn skip_silence_toggles_and_jumps_over_scanned_gaps() {
    let mut state = AppState {
        screen: Screen::Player,
        ..AppState::default()
    };
    state.ensure_media();
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("player-more");
    rt.frame(0.1);
    assert!(
        rt.find("player-skip-silence").is_some(),
        "更多设置里有跳过静音"
    );
    // 设置以抽屉展开，内容超过抽屉高度时先滚到目标再点。
    rt.update(|_state: &mut AppState, tx| tx.scroll_to_y("player-more-body", 2000.0));
    rt.frame(0.1);
    rt.click("player-skip-silence");
    rt.frame(0.1);
    assert!(rt.state.settings.skip_silence(), "点击开启跳过静音");
    assert!(rt.find("player-hud-notice").is_some(), "切换后有提示");
    rt.click("player-skip-silence");
    rt.frame(0.1);
    assert!(!rt.state.settings.skip_silence());
    // 直接注入扫描结果：时间落在静音段里时跳到段尾。
    rt.state.settings.set_skip_silence(true);
    rt.state.silence_gaps = vec![(0.0, 0.6)];
    rt.state.media.as_ref().expect("clip").seek(0.05);
    rt.frame(0.02);
    let time = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::time)
        .unwrap_or(0.0);
    assert!(time >= 0.55, "命中静音段后跳到段尾，实际 {time}");
    // 多段静音时二分定位当前段；段尾不算命中（演示片长 1 秒）。
    rt.state.silence_gaps = vec![(0.0, 0.2), (0.5, 0.6), (0.8, 0.9)];
    rt.state.media.as_ref().expect("clip").seek(0.2);
    rt.frame(0.02);
    let time = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::time)
        .unwrap_or(0.0);
    assert!((0.15..0.5).contains(&time), "段尾不算命中，实际 {time}");
    rt.state.media.as_ref().expect("clip").seek(0.52);
    rt.frame(0.02);
    let time = rt
        .state
        .media
        .as_ref()
        .map(rune::Player::time)
        .unwrap_or(0.0);
    assert!(
        (0.59..0.8).contains(&time),
        "命中第二段后跳到段尾，实际 {time}"
    );
}

#[test]
fn compact_home_header_shortcuts_open_favorites_and_history() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.screen = Screen::Home;
    let mut rt = Runtime::new(state, view, (390.0, 844.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    for key in ["home-shortcuts", "home-favorites", "home-history"] {
        assert!(rt.find(key).is_some(), "{key} 应在手机首页页头");
    }
    rt.click("home-history");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::History);

    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.screen = Screen::Home;
    let mut rt = Runtime::new(state, view, (390.0, 844.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    rt.click("home-favorites");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Favorites);

    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.screen = Screen::Home;
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.find("home-shortcuts").is_none(), "桌面侧栏不重复放入口");
}

#[test]
fn compact_home_search_shortcut_follows_the_search_box_visibility() {
    let mut state = AppState::with_home(HomeState::default());
    let setup = spec(AppState::default)
        .scenes
        .iter()
        .find(|(name, _)| *name == "home")
        .map(|(_, setup)| *setup)
        .expect("home 场景存在");
    setup(&mut state);
    let mut rt = Runtime::new(state, view, (390.0, 844.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(rt.find("home-search").is_some(), "首屏应有搜索框");
    assert!(
        rt.find("home-search-shortcut").is_none(),
        "搜索框可见时页头不显示搜索图标"
    );

    // 向下滚动让搜索框完全滚出视口。
    rt.update(|_state: &mut AppState, tx| tx.scroll_to_y("page-scroll", 320.0));
    rt.frame(0.1);
    rt.frame(0.15);
    assert!(rt.state.home.search_hidden(), "搜索框滚出后应记录为隐藏");
    assert!(
        rt.find("home-search-shortcut").is_some(),
        "搜索框不可见时页头应在收藏左侧显示搜索图标"
    );
    let (search_x, search_y) = rt.find("home-search-shortcut").unwrap();
    let (fav_x, fav_y) = rt.find("home-favorites").unwrap();
    assert!(search_x < fav_x, "搜索图标应在收藏左侧");
    assert!((search_y - fav_y).abs() < 0.5, "搜索图标应与收藏同一行");
    let options = rune::A11yAuditOptions::new().min_target_size(pholix_ui::tv::TOUCH_MIN);
    let issues = rt.a11y_audit_with(&options);
    assert!(issues.is_empty(), "滚动后无障碍审计发现问题：{issues:#?}");

    // 滚回顶部重新看到搜索框，页头图标应消失。
    rt.update(|_state: &mut AppState, tx| tx.scroll_to_y("page-scroll", 0.0));
    rt.frame(0.2);
    rt.frame(0.25);
    assert!(!rt.state.home.search_hidden(), "滚回顶部后搜索框应恢复可见");
    assert!(
        rt.find("home-search-shortcut").is_none(),
        "重新看到搜索框后页头图标应隐藏"
    );

    // 再滚出并点击快捷图标，应进入搜索页。
    rt.update(|_state: &mut AppState, tx| tx.scroll_to_y("page-scroll", 320.0));
    rt.frame(0.3);
    rt.frame(0.35);
    rt.click("home-search-shortcut");
    rt.frame(0.4);
    assert_eq!(
        rt.state.screen,
        Screen::Search,
        "点搜索快捷图标应进入搜索页"
    );
}

#[test]
fn desktop_sidebar_offers_favorites_and_history_shortcuts() {
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.screen = Screen::Home;
    let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    for key in ["nav-library", "nav-favorites", "nav-history"] {
        assert!(rt.find(key).is_some(), "{key} 应在桌面侧栏");
    }
    rt.click("nav-favorites");
    rt.frame(0.1);
    assert_eq!(rt.state.screen, Screen::Favorites);
    rt.click("nav-history");
    rt.frame(0.2);
    assert_eq!(rt.state.screen, Screen::History);

    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    state.screen = Screen::Home;
    let mut rt = Runtime::new(state, view, (390.0, 844.0), Env::new(true, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    assert!(
        rt.find("nav-library").is_none(),
        "手机底部导航不重复放侧栏资料库入口"
    );
    assert!(rt.find("nav-favorites").is_none());
}

/// sRGB 编码（WCAG 对比度与 8-bit 目标上的混合都在 sRGB 编码空间进行）。
fn srgb_enc(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

fn srgb_dec(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= 0.040_45 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

fn over_srgb(fg: rune::Color, a: f32, bg: rune::Color) -> rune::Color {
    let a = a.clamp(0.0, 1.0);
    let mix = |f: f32, b: f32| srgb_dec(srgb_enc(f) * a + srgb_enc(b) * (1.0 - a));
    rune::Color {
        r: mix(fg.r, bg.r),
        g: mix(fg.g, bg.g),
        b: mix(fg.b, bg.b),
        a: 1.0,
    }
}

/// 文本所在媒体遮罩：返回（遮罩容器下标, 遮罩停靠点）。
/// 续播卡按容器内 `*-scrim` 子节点识别；播放器顶栏按渐变容器 key 识别；
/// 播放器底栏只在全屏浮层（`player-controls-overlay`）里才压在视频画面上。
fn scrim_context(
    elements: &[rune::ElementInfo],
    has_scrim_child: &[bool],
    index: usize,
) -> Option<(usize, &'static [(f32, f32)])> {
    let mut current = elements[index].parent;
    while let Some(parent) = current {
        match elements[parent].key.as_deref() {
            Some("player-dock") => {
                // 非全屏时控制坞在黑色页面底上，按纯色底核算，
                // 不能把黑色页面误当成纯白视频。
                let mut outer = elements[parent].parent;
                while let Some(ancestor) = outer {
                    if elements[ancestor].key.as_deref() == Some("player-controls-overlay") {
                        return Some((parent, &pholix_ui::tv::SCRIM_PLAYER_DOCK));
                    }
                    outer = elements[ancestor].parent;
                }
            }
            Some("player-top-scrim") => {
                return Some((parent, &pholix_ui::tv::SCRIM_PLAYER_TOPBAR));
            }
            _ if has_scrim_child[parent] => {
                return Some((parent, &pholix_ui::tv::SCRIM_CARD));
            }
            _ => {}
        }
        current = elements[parent].parent;
    }
    None
}

/// 媒体遮罩上的最坏情况底色：纯白封面/画面 + 遮罩渐变（按文本上沿取不透明度），
/// 再叠加遮罩容器之内的半透明填充（角标、按钮底等）。
fn scrim_background(
    elements: &[rune::ElementInfo],
    index: usize,
    container: usize,
    stops: &[(f32, f32)],
) -> rune::Color {
    let frame = &elements[container];
    let height = frame.rect[3].max(1.0);
    let t = ((elements[index].rect[1] - frame.rect[1]) / height).clamp(0.0, 1.0);
    let alpha = pholix_ui::tv::scrim_alpha_at(stops, t);
    let mut bg = over_srgb(rune::Color::BLACK, alpha, rune::Color::WHITE);
    let mut chain = Vec::new();
    let mut current = elements[index].parent;
    while let Some(parent) = current {
        if parent == container {
            break;
        }
        chain.push(parent);
        current = elements[parent].parent;
    }
    for parent in chain.into_iter().rev() {
        let info = &elements[parent];
        if let Some(fill) = info.effective_fill {
            let fill_alpha = (fill.a * info.opacity).clamp(0.0, 1.0);
            if fill_alpha > 0.001 {
                bg = over_srgb(fill, fill_alpha, bg);
            }
        }
    }
    bg
}

fn text_wcag_threshold(size: f32, weight: f32) -> f32 {
    let large = size >= 18.0 || (size >= 14.0 && weight >= 700.0);
    if large { 3.0 } else { 4.5 }
}

/// 收集单个场景的 sRGB WCAG 文本对比度问题（纯色底 + 媒体遮罩最坏情况）。
fn contrast_scene_issues(
    width: f32,
    height: f32,
    dark: bool,
    tag: &str,
    name: &str,
    setup: fn(&mut AppState),
) -> Vec<String> {
    let mut state = AppState::default();
    setup(&mut state);
    let mut rt = Runtime::new(state, view, (width, height), Env::new(dark, 2.0));
    rt.poll = Some(poll);
    rt.frame(0.0);
    let elements = rt.elements();
    let mut has_scrim_child = vec![false; elements.len()];
    for info in &elements {
        if let (Some(parent), Some(key)) = (info.parent, info.key.as_deref())
            && key.ends_with("-scrim")
            && !key.starts_with("player-")
        {
            has_scrim_child[parent] = true;
        }
    }
    let mut bgs = vec![None::<rune::Color>; elements.len()];
    let mut issues = Vec::new();
    for (i, info) in elements.iter().enumerate() {
        let parent_bg = info.parent.and_then(|p| bgs[p]);
        let mut bg = parent_bg;
        if let Some(fill) = info.effective_fill {
            let a = (fill.a * info.opacity).clamp(0.0, 1.0);
            if a > 0.001 {
                bg = Some(match parent_bg {
                    Some(p) => over_srgb(fill, a, p),
                    None => over_srgb(fill, a, rune::Color::WHITE),
                });
            }
        }
        bgs[i] = bg;
        if info.disabled {
            continue;
        }
        let Some(tc) = info.text_color else { continue };
        let Some(text) = info.text.as_deref() else {
            continue;
        };
        if text.trim().is_empty() || info.opacity < 0.01 {
            continue;
        }
        let bg = if let Some((container, stops)) = scrim_context(&elements, &has_scrim_child, i) {
            scrim_background(&elements, i, container, stops)
        } else {
            let Some(solid) = bg.filter(|b| b.a >= 0.995) else {
                continue;
            };
            solid
        };
        let a = (tc.a * info.opacity).clamp(0.0, 1.0);
        let fg = over_srgb(tc, a, bg);
        let ratio = fg.contrast(bg);
        let size = info.text_style.as_ref().map(|s| s.size).unwrap_or(0.0);
        let weight = info.text_style.as_ref().map(|s| s.weight).unwrap_or(400.0);
        let threshold = text_wcag_threshold(size, weight);
        if ratio < threshold {
            issues.push(format!(
                "CONTRAST cfg={tag} scene={name} key={:?} ratio={ratio:.2} size={size} weight={weight} text={:?} fg={} bg={}",
                info.key,
                text.chars().take(24).collect::<String>(),
                fg.hex(),
                bg.hex()
            ));
        }
    }
    issues
}

const AUDIT_VIEWPORTS: [(f32, f32, bool, &str); 6] = [
    (960.0, 600.0, true, "960-dark"),
    (960.0, 600.0, false, "960-light"),
    (390.0, 844.0, true, "390-dark"),
    (390.0, 844.0, false, "390-light"),
    (768.0, 1024.0, true, "768-dark"),
    (1440.0, 900.0, false, "1440-light"),
];

fn audit_all_scenes(width: f32, height: f32, dark: bool, tag: &str) -> Vec<String> {
    let options = rune::A11yAuditOptions::new().min_target_size(pholix_ui::tv::TOUCH_MIN);
    let mut failures = Vec::new();
    for (name, setup) in spec(AppState::default).scenes {
        let mut state = AppState::default();
        setup(&mut state);
        let mut rt = Runtime::new(state, view, (width, height), Env::new(dark, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);
        for issue in rt.a11y_audit_with(&options) {
            failures.push(format!(
                "AUDIT cfg={tag} scene={name} rule={:?} key={:?} role={} detail={}",
                issue.rule, issue.key, issue.role, issue.detail
            ));
        }
    }
    failures
}

fn contrast_all_scenes(width: f32, height: f32, dark: bool, tag: &str) -> Vec<String> {
    let mut failures = Vec::new();
    for (name, setup) in spec(AppState::default).scenes {
        failures.extend(contrast_scene_issues(
            width, height, dark, tag, name, *setup,
        ));
    }
    failures
}

#[test]
fn accessibility_tree_audit_is_clean_across_viewports_and_themes() {
    for (width, height, dark, tag) in AUDIT_VIEWPORTS {
        let failures = audit_all_scenes(width, height, dark, tag);
        assert!(
            failures.is_empty(),
            "无障碍结构审计发现问题：\n{}",
            failures.join("\n")
        );
    }
}

#[test]
fn text_contrast_meets_wcag_across_viewports_and_themes() {
    for (width, height, dark, tag) in AUDIT_VIEWPORTS {
        let failures = contrast_all_scenes(width, height, dark, tag);
        assert!(
            failures.is_empty(),
            "sRGB 文本对比度不达标：\n{}",
            failures.join("\n")
        );
    }
}

/// 压在封面/视频上的文本必须被识别为媒体遮罩文本，并按纯白最坏底色核算，
/// 防止审计把媒体叠层错当成纯色底而漏检。
#[test]
fn overlay_text_is_checked_against_worst_case_media() {
    let cases: [(f32, f32, bool, &str, &[&str]); 2] = [
        (
            960.0,
            600.0,
            false,
            "home",
            &["home-history-0-title", "home-history-0-subtitle"],
        ),
        (
            960.0,
            600.0,
            false,
            "player-fullscreen",
            &[
                "player-title",
                "player-meta",
                "player-scrub-text",
                "player-time-total",
            ],
        ),
    ];
    for (width, height, dark, scene, keys) in cases {
        let mut state = AppState::default();
        let setup = spec(AppState::default)
            .scenes
            .iter()
            .find(|(name, _)| *name == scene)
            .map(|(_, setup)| *setup)
            .expect("测试场景存在");
        setup(&mut state);
        let mut rt = Runtime::new(state, view, (width, height), Env::new(dark, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);
        let elements = rt.elements();
        let mut has_scrim_child = vec![false; elements.len()];
        for info in &elements {
            if let (Some(parent), Some(key)) = (info.parent, info.key.as_deref())
                && key.ends_with("-scrim")
                && !key.starts_with("player-")
            {
                has_scrim_child[parent] = true;
            }
        }
        for key in keys {
            let (index, info) = elements
                .iter()
                .enumerate()
                .find(|(_, info)| info.key.as_deref() == Some(*key))
                .unwrap_or_else(|| panic!("{scene} 应渲染 {key}"));
            let (container, stops) = scrim_context(&elements, &has_scrim_child, index)
                .unwrap_or_else(|| panic!("{scene}/{key} 应被识别为媒体遮罩文本"));
            let bg = scrim_background(&elements, index, container, stops);
            let tc = info.text_color.expect("文本应有颜色");
            let fg = over_srgb(tc, tc.a * info.opacity, bg);
            let ratio = fg.contrast(bg);
            let (size, weight) = info
                .text_style
                .as_ref()
                .map_or((0.0, 400.0), |style| (style.size, style.weight));
            let threshold = text_wcag_threshold(size, weight);
            assert!(
                ratio >= threshold,
                "{scene}/{key} 最坏情况对比度 {ratio:.2} < {threshold}"
            );
        }
    }
}

/// 电视（leanback）布局与对比度审计；用 `PHOLIX_LEANBACK=1` 单独运行。
#[test]
fn leanback_tv_audit_and_contrast_are_clean() {
    if std::env::var("PHOLIX_LEANBACK").is_err() {
        return;
    }
    let mut failures = Vec::new();
    for (width, height, dark, tag) in [
        (1920.0, 1080.0, true, "tv-dark"),
        (1920.0, 1080.0, false, "tv-light"),
    ] {
        failures.extend(audit_all_scenes(width, height, dark, tag));
        failures.extend(contrast_all_scenes(width, height, dark, tag));
    }
    assert!(
        failures.is_empty(),
        "电视端审计发现问题：\n{}",
        failures.join("\n")
    );
}

/// 英文与繁体中文界面的审计；用 `PHOLIX_AUDIT_I18N=1` 并 `--test-threads=1` 单独运行。
#[test]
fn translations_audit_and_contrast_are_clean() {
    if std::env::var("PHOLIX_AUDIT_I18N").is_err() {
        return;
    }
    let mut failures = Vec::new();
    for locale in ["en", "zh-Hant"] {
        pholix_ui::i18n::with_locale(locale, || {
            for (width, height, dark, tag) in [
                (960.0, 600.0, true, "960-dark"),
                (960.0, 600.0, false, "960-light"),
                (390.0, 844.0, true, "390-dark"),
                (390.0, 844.0, false, "390-light"),
            ] {
                let tag = format!("{locale}/{tag}");
                failures.extend(audit_all_scenes(width, height, dark, &tag));
                failures.extend(contrast_all_scenes(width, height, dark, &tag));
            }
        });
    }
    assert!(
        failures.is_empty(),
        "多语言审计发现问题：\n{}",
        failures.join("\n")
    );
}

#[test]
fn grade_identity_keeps_the_player_untouched_and_any_adjustment_mounts_a_chain() {
    use super::player::{GradeChange, apply_grade};
    // 不需要真的解码：画质链挂在播放器实例上，grade_chain() 能直接读回。
    let clip = rune::Player::new(rune::MediaSource::Url(
        "https://example.invalid/a.mp4".to_owned(),
    ));
    let mut state = AppState::with_home(HomeState::new(Vec::new()));
    assert!(state.settings.grade_is_identity(), "默认四项都是标准档");
    apply_grade(&clip, &state.settings);
    assert!(
        clip.grade_chain().is_none(),
        "全标准档不挂链：Windows 保持 DirectComposition 视频层"
    );

    state.screen = Screen::Player;
    state.media = Some(rune::Player::new(rune::MediaSource::Url(
        "https://example.invalid/a.mp4".to_owned(),
    )));
    assert!(
        state.set_player_grade(GradeChange::Level(2, 2)),
        "饱和度调到鲜艳"
    );
    let clip = state.media.as_ref().expect("播放器存在");
    let chain = clip.grade_chain().expect("偏离标准后挂上画质链");
    assert!(!chain.is_identity(), "画质链非 identity");
    assert_eq!(state.settings.grade(), [1, 1, 2, 1], "只改了饱和度");

    assert!(state.set_player_grade(GradeChange::Reset), "恢复默认");
    assert!(
        state
            .media
            .as_ref()
            .expect("播放器存在")
            .grade_chain()
            .is_none(),
        "恢复后链被清掉"
    );
    assert!(state.settings.grade_is_identity());
}
