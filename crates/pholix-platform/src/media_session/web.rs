//! Web 系统媒体会话：`navigator.mediaSession` 同步元数据、播放状态与进度，
//! 并把浏览器媒体控件/媒体键的动作回传成 [`MediaCommand`]。
//!
//! web-sys 的 MediaSession 绑定要求 `--cfg=web_sys_unstable_apis`，这里直接用 js-sys
//! 调同一组标准 API。

#![allow(unsafe_code, reason = "wasm-bindgen 回调需要把闭包转成 JS 函数")]

use std::cell::{Cell, RefCell};

use js_sys::{Array, Function, Object, Reflect};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use super::{MediaCommand, NowPlaying, push_command};

/// 除 `seekto`（需要读事件参数）外的动作与对应命令。
const ACTIONS: [(&str, MediaCommand); 5] = [
    ("play", MediaCommand::Play),
    ("pause", MediaCommand::Pause),
    ("stop", MediaCommand::Stop),
    ("nexttrack", MediaCommand::Next),
    ("previoustrack", MediaCommand::Previous),
];

thread_local! {
    /// 注册给 `setActionHandler` 的闭包：丢掉会被浏览器回收，必须一直持有到清空。
    static HANDLERS: RefCell<Vec<Closure<dyn FnMut(JsValue)>>> = const { RefCell::new(Vec::new()) };
    /// 是否已注册过动作回调。
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn available() -> bool {
    media_session().is_some()
}

pub(super) fn update(state: &NowPlaying) {
    let Some(session) = media_session() else {
        return;
    };
    install(&session);
    set_metadata(&session, state);
    let playback = if state.playing { "playing" } else { "paused" };
    set_property(&session, "playbackState", &JsValue::from_str(playback));
    set_position(&session, state);
}

pub(super) fn clear() {
    let Some(session) = media_session() else {
        return;
    };
    set_property(&session, "metadata", &JsValue::NULL);
    set_property(&session, "playbackState", &JsValue::from_str("none"));
    if INSTALLED.with(|installed| installed.replace(false)) {
        for (action, _) in ACTIONS {
            set_handler(&session, action, None);
        }
        set_handler(&session, "seekto", None);
        HANDLERS.with(|handlers| handlers.borrow_mut().clear());
    }
}

/// `navigator.mediaSession`；浏览器不支持时返回 `None`。
fn media_session() -> Option<JsValue> {
    let global = js_sys::global();
    let navigator = Reflect::get(&global, &JsValue::from_str("navigator")).ok()?;
    if !navigator.is_object() {
        return None;
    }
    let session = Reflect::get(&navigator, &JsValue::from_str("mediaSession")).ok()?;
    (!session.is_undefined() && !session.is_null()).then_some(session)
}

fn set_property(target: &JsValue, key: &str, value: &JsValue) {
    let _ = Reflect::set(target, &JsValue::from_str(key), value);
}

fn install(session: &JsValue) {
    INSTALLED.with(|installed| {
        if installed.replace(true) {
            return;
        }
        let mut keep: Vec<Closure<dyn FnMut(JsValue)>> = Vec::new();
        for (action, command) in ACTIONS {
            let closure = Closure::<dyn FnMut(JsValue)>::new(move |_details: JsValue| {
                push_command(command);
            });
            set_handler(session, action, Some(closure.as_ref().unchecked_ref()));
            keep.push(closure);
        }
        let seek = Closure::<dyn FnMut(JsValue)>::new(|details: JsValue| {
            let time = Reflect::get(&details, &JsValue::from_str("seekTime"))
                .ok()
                .and_then(|value| value.as_f64());
            if let Some(seconds) = time
                && seconds.is_finite()
                && seconds >= 0.0
            {
                push_command(MediaCommand::SeekTo((seconds * 1000.0).round() as u64));
            }
        });
        set_handler(session, "seekto", Some(seek.as_ref().unchecked_ref()));
        keep.push(seek);
        HANDLERS.with(|handlers| *handlers.borrow_mut() = keep);
    });
}

fn set_handler(session: &JsValue, action: &str, handler: Option<&Function>) {
    let Ok(function) = Reflect::get(session, &JsValue::from_str("setActionHandler"))
        .and_then(|value| value.dyn_into::<Function>().map_err(|_| JsValue::NULL))
    else {
        return;
    };
    let handler: JsValue = match handler {
        Some(handler) => AsRef::<JsValue>::as_ref(handler).clone(),
        None => JsValue::NULL,
    };
    let _ = function.call2(session, &JsValue::from_str(action), &handler);
}

fn set_metadata(session: &JsValue, state: &NowPlaying) {
    let global = js_sys::global();
    let Ok(ctor) = Reflect::get(&global, &JsValue::from_str("MediaMetadata"))
        .and_then(|value| value.dyn_into::<Function>().map_err(|_| JsValue::NULL))
    else {
        return;
    };
    let init = Object::new();
    let init_value: &JsValue = init.as_ref();
    set_property(init_value, "title", &JsValue::from_str(&state.title));
    set_property(init_value, "artist", &JsValue::from_str(&state.artist));
    set_property(init_value, "album", &JsValue::from_str(&state.album));
    if !state.artwork.is_empty() {
        let image = Object::new();
        set_property(image.as_ref(), "src", &JsValue::from_str(&state.artwork));
        let artwork = Array::of1(image.as_ref());
        set_property(init_value, "artwork", artwork.as_ref());
    }
    let Ok(metadata) = Reflect::construct(&ctor, &Array::of1(init_value)) else {
        return;
    };
    set_property(session, "metadata", &metadata);
}

fn set_position(session: &JsValue, state: &NowPlaying) {
    let Some(duration_ms) = state.duration_ms.filter(|duration| *duration > 0) else {
        return;
    };
    let Ok(function) = Reflect::get(session, &JsValue::from_str("setPositionState"))
        .and_then(|value| value.dyn_into::<Function>().map_err(|_| JsValue::NULL))
    else {
        return;
    };
    let position = Object::new();
    let position_value: &JsValue = position.as_ref();
    set_property(
        position_value,
        "duration",
        &JsValue::from_f64(duration_ms as f64 / 1000.0),
    );
    set_property(position_value, "playbackRate", &JsValue::from_f64(1.0));
    set_property(
        position_value,
        "position",
        &JsValue::from_f64(state.position_ms.min(duration_ms) as f64 / 1000.0),
    );
    let _ = function.call1(session, position_value);
}
