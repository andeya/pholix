//! Android 系统媒体会话：`android.media.session.MediaSession` 播报播放状态与元数据。
//!
//! 传输键回调需要 `MediaSession.Callback` 的 Java 子类，JNI 无法凭空创建，因此这里只做
//! 状态播报（锁屏/控制中心显示当前条目与进度）；按钮按下后的回传留给上游宿主接口。

#![allow(unsafe_code, reason = "Android 媒体会话只能经 JNI 调用框架 API")]

use std::sync::{Mutex, PoisonError};

use jni::JNIEnv;
use jni::objects::{GlobalRef, JObject, JValue};

use super::NowPlaying;

use crate::android::imp::{BridgeError, application, vm};

const STATE_PLAYING: i32 = 3;
const STATE_PAUSED: i32 = 2;
const ACTION_STOP: i64 = 1;
const ACTION_PAUSE: i64 = 2;
const ACTION_PLAY: i64 = 4;
const ACTION_SKIP_TO_PREVIOUS: i64 = 16;
const ACTION_SKIP_TO_NEXT: i64 = 32;
const ACTION_SEEK_TO: i64 = 256;
const ACTION_PLAY_PAUSE: i64 = 512;

const KEY_TITLE: &str = "android.media.metadata.TITLE";
const KEY_ARTIST: &str = "android.media.metadata.ARTIST";
const KEY_ALBUM: &str = "android.media.metadata.ALBUM";
const KEY_ALBUM_ART_URI: &str = "android.media.metadata.ALBUM_ART_URI";
const KEY_DURATION: &str = "android.media.metadata.DURATION";

static SESSION: Mutex<Option<GlobalRef>> = Mutex::new(None);

pub(super) fn available() -> bool {
    true
}

pub(super) fn update(state: &NowPlaying) {
    let Ok(vm) = vm() else {
        return;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return;
    };
    let _ = update_inner(&mut env, state);
}

pub(super) fn clear() {
    let Ok(vm) = vm() else {
        return;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return;
    };
    let mut guard = SESSION.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(session) = guard.take() {
        let _ = env.call_method(&session, "setActive", "(Z)V", &[JValue::Bool(0)]);
        let _ = env.call_method(&session, "release", "()V", &[]);
    }
}

fn update_inner(env: &mut JNIEnv<'_>, state: &NowPlaying) -> Result<(), BridgeError> {
    let session = ensure_session(env)?;
    let playback = build_playback_state(env, state)?;
    env.call_method(
        &session,
        "setPlaybackState",
        "(Landroid/media/session/PlaybackState;)V",
        &[JValue::Object(&playback)],
    )?;
    let metadata = build_metadata(env, state)?;
    env.call_method(
        &session,
        "setMetadata",
        "(Landroid/media/MediaMetadata;)V",
        &[JValue::Object(&metadata)],
    )?;
    Ok(())
}

/// 取或创建进程内唯一的 `MediaSession`；首次创建后立即激活。
fn ensure_session(env: &mut JNIEnv<'_>) -> Result<GlobalRef, BridgeError> {
    let mut guard = SESSION.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(session) = guard.as_ref() {
        return Ok(session.clone());
    }
    let context = application(env)?;
    let tag = env.new_string("Pholix")?;
    let session = env.new_object(
        "android/media/session/MediaSession",
        "(Landroid/content/Context;Ljava/lang/String;)V",
        &[
            JValue::Object(&context),
            JValue::Object(&JObject::from(tag)),
        ],
    )?;
    env.call_method(&session, "setActive", "(Z)V", &[JValue::Bool(1)])?;
    let global = env.new_global_ref(session)?;
    *guard = Some(global.clone());
    Ok(global)
}

fn build_playback_state<'local>(
    env: &mut JNIEnv<'local>,
    state: &NowPlaying,
) -> Result<JObject<'local>, BridgeError> {
    let builder = env.new_object("android/media/session/PlaybackState$Builder", "()V", &[])?;
    let code = if state.playing {
        STATE_PLAYING
    } else {
        STATE_PAUSED
    };
    let speed = if state.playing { 1.0_f32 } else { 0.0_f32 };
    let position = i64::try_from(state.position_ms).unwrap_or(i64::MAX);
    env.call_method(
        &builder,
        "setState",
        "(IJF)Landroid/media/session/PlaybackState$Builder;",
        &[
            JValue::Int(code),
            JValue::Long(position),
            JValue::Float(speed),
        ],
    )?;
    let mut actions = ACTION_STOP | ACTION_PAUSE | ACTION_PLAY | ACTION_PLAY_PAUSE;
    if state.can_next {
        actions |= ACTION_SKIP_TO_NEXT;
    }
    if state.can_previous {
        actions |= ACTION_SKIP_TO_PREVIOUS;
    }
    if state.duration_ms.is_some_and(|duration| duration > 0) {
        actions |= ACTION_SEEK_TO;
    }
    env.call_method(
        &builder,
        "setActions",
        "(J)Landroid/media/session/PlaybackState$Builder;",
        &[JValue::Long(actions)],
    )?;
    Ok(env
        .call_method(
            &builder,
            "build",
            "()Landroid/media/session/PlaybackState;",
            &[],
        )?
        .l()?)
}

fn build_metadata<'local>(
    env: &mut JNIEnv<'local>,
    state: &NowPlaying,
) -> Result<JObject<'local>, BridgeError> {
    let builder = env.new_object("android/media/MediaMetadata$Builder", "()V", &[])?;
    for (key, value) in [
        (KEY_TITLE, state.title.as_str()),
        (KEY_ARTIST, state.artist.as_str()),
        (KEY_ALBUM, state.album.as_str()),
        (KEY_ALBUM_ART_URI, state.artwork.as_str()),
    ] {
        if value.is_empty() {
            continue;
        }
        put_string(env, &builder, key, value)?;
    }
    if let Some(duration_ms) = state.duration_ms {
        let key = env.new_string(KEY_DURATION)?;
        let duration = i64::try_from(duration_ms).unwrap_or(i64::MAX);
        env.call_method(
            &builder,
            "putLong",
            "(Ljava/lang/String;J)Landroid/media/MediaMetadata$Builder;",
            &[JValue::Object(&JObject::from(key)), JValue::Long(duration)],
        )?;
    }
    Ok(env
        .call_method(&builder, "build", "()Landroid/media/MediaMetadata;", &[])?
        .l()?)
}

fn put_string<'local>(
    env: &mut JNIEnv<'local>,
    builder: &JObject<'local>,
    key: &str,
    value: &str,
) -> Result<(), BridgeError> {
    let key = env.new_string(key)?;
    let value = env.new_string(value)?;
    env.call_method(
        builder,
        "putString",
        "(Ljava/lang/String;Ljava/lang/String;)Landroid/media/MediaMetadata$Builder;",
        &[
            JValue::Object(&JObject::from(key)),
            JValue::Object(&JObject::from(value)),
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_available_on_android() {
        assert!(available());
    }

    #[test]
    fn clear_without_session_is_a_no_op() {
        // 非 Android 目标不会走到这里；Android 单测里没有会话时清空不应 panic。
        clear();
    }
}
