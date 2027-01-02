//! 播放页手势：横向三区划分与点击 / 拖动语义，集中一处便于维护与测试。
//!
//! 业界标准（B 站、爱奇艺、YouTube、红果一致）：画面横向三等分。
//! - 左区上下滑调亮度，右区上下滑调音量，中区上下滑切上一集 / 下一集；
//! - 任意区横滑拖进度；
//! - 点击中间切播放 / 暂停，点击两侧显隐工具栏。
//!
//! 起手方向决定手势类型，判定之后整条手势不再改判，避免滑动中途跳到别的功能。

use super::*;

/// 画面横向三区。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Zone {
    Left,
    Center,
    Right,
}

impl Zone {
    /// 按画面宽度三等分。宽度无效（没有坐标）时按中区处理。
    pub(crate) fn of(x: f32, width: f32) -> Self {
        if width.is_nan() || width <= 0.0 {
            return Zone::Center;
        }
        let edge = width / 3.0;
        if x < edge {
            Zone::Left
        } else if x > edge * 2.0 {
            Zone::Right
        } else {
            Zone::Center
        }
    }
}

/// 中区上下滑切集：滑动超过画面高度的这个比例才触发，避免误切。
const EPISODE_DRAG_RATIO: f32 = 0.08;

/// 点击画面：中间切播放 / 暂停，两侧显隐工具栏；锁屏与设置展开时另有优先语义。
pub(crate) fn tap(state: &mut AppState, tx: &mut Tx) {
    if state.screen != Screen::Player {
        return;
    }
    if state.player_locked {
        // 锁屏时点画面不切播放、不动控制栏，只临时唤出解锁图标。
        state.reveal_player_lock();
        tx.request_poll();
        return;
    }
    // 高级设置展开时，点面板之外的画面只收起面板，不触发播放/暂停。
    if state.player_more {
        state.player_more = false;
        tx.request_poll();
        return;
    }
    if !state.player_controls_visible {
        state.note_player_interaction();
        tx.request_poll();
        return;
    }
    match tx
        .press_point()
        .map(|point| Zone::of(point.x, point.w))
        .unwrap_or(Zone::Center)
    {
        Zone::Center => {
            state.note_player_interaction();
            state.taps.push(pholix_ui::Tap::PlayerToggle);
        }
        Zone::Left | Zone::Right => state.toggle_player_controls(),
    }
    tx.request_poll();
}

/// 画面拖动：横向拖进度；纵向按起手所在区走亮度 / 音量 / 切集；锁屏时全部忽略。
pub(crate) fn drag(state: &mut AppState, drag: &mut Drag, _tx: &mut Tx) {
    if state.screen != Screen::Player || state.player_locked {
        return;
    }
    match drag.phase {
        Phase::Down => {
            state.drag_axis = None;
            state.seek_preview = None;
            state.drag_start_time = state.media.as_ref().map_or(0.0, rune::Player::time);
            state.refresh_system_volume();
            state.drag_start_volume = state.output_volume();
            state.drag_start_brightness = state.brightness_base();
            // 手势起手 50% = 系统当前值：往下拖到最小、往上拖到最大。
            state.drag_level_volume = 0.5;
            state.drag_level_brightness = 0.5;
            state.drag_episode = 0;
        }
        Phase::Move => {
            if state.drag_axis.is_none() {
                if drag.dx.abs().max(drag.dy.abs()) < 8.0 {
                    return;
                }
                let horizontal = drag.dx.abs() >= drag.dy.abs();
                if horizontal && state.player_from_live {
                    // 直播没有可拖的进度，横滑不抢亮度/音量。
                    return;
                }
                let zone = Zone::of(drag.start_x, drag.w);
                state.drag_axis = Some(if horizontal {
                    DragAxis::Seek
                } else {
                    match zone {
                        Zone::Left => DragAxis::Brightness,
                        Zone::Right => DragAxis::Volume,
                        Zone::Center => DragAxis::Episode,
                    }
                });
            }
            let Some(clip) = state.media.as_ref() else {
                return;
            };
            match state.drag_axis {
                Some(DragAxis::Seek) => {
                    state.seek_preview =
                        drag_seek_target(state.drag_start_time, drag.dx, drag.w, clip.duration());
                    // 底栏进度条与时间读数跟着拖动预览走，与拖进度条时的表现一致。
                    state.scrub_preview = state.seek_preview;
                }
                Some(DragAxis::Brightness) => {
                    let level = drag_brightness_target(0.5, drag.dy, drag.h);
                    state.drag_level_brightness = level;
                    let target = relative_level(state.drag_start_brightness, level);
                    state.apply_player_brightness(target);
                }
                Some(DragAxis::Volume) => {
                    let level = drag_volume_target(0.5, drag.dy, drag.h);
                    state.drag_level_volume = level;
                    let target = relative_level(state.drag_start_volume, level);
                    state.set_output_volume(target);
                }
                Some(DragAxis::Episode) => {
                    // 只记录方向，松手才切集：中途切会让画面连续跳集。
                    let threshold = drag.h * EPISODE_DRAG_RATIO;
                    state.drag_episode = if drag.dy <= -threshold {
                        1
                    } else if drag.dy >= threshold {
                        -1
                    } else {
                        0
                    };
                }
                None => {}
            }
        }
        Phase::Up => {
            let episode = state.drag_episode;
            state.drag_episode = 0;
            let target = state.seek_preview.take();
            state.scrub_preview = None;
            let axis = state.drag_axis.take();
            if drag.cancelled() {
                if axis == Some(DragAxis::Volume) {
                    let volume = state.drag_start_volume;
                    state.set_output_volume(volume);
                }
                if axis == Some(DragAxis::Brightness) {
                    let brightness = state.drag_start_brightness;
                    state.apply_player_brightness(brightness);
                }
                return;
            }
            match axis {
                Some(DragAxis::Episode) => {
                    // 上滑下一集、下滑上一集，与主流播放器一致。
                    match episode {
                        1 => {
                            state.taps.push(pholix_ui::Tap::PlayerNext);
                        }
                        -1 => {
                            state.taps.push(pholix_ui::Tap::PlayerPrev);
                        }
                        _ => {}
                    }
                }
                Some(DragAxis::Seek) => {
                    if let Some(target) = target
                        && let Some(clip) = state.media.as_ref()
                    {
                        clip.seek(target);
                    }
                }
                Some(_) => {}
                None => {}
            }
            if axis == Some(DragAxis::Volume) {
                state.persist_volume();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_splits_the_picture_into_thirds() {
        assert_eq!(Zone::of(10.0, 900.0), Zone::Left);
        assert_eq!(Zone::of(299.9, 900.0), Zone::Left);
        assert_eq!(Zone::of(300.0, 900.0), Zone::Center);
        assert_eq!(Zone::of(450.0, 900.0), Zone::Center);
        assert_eq!(Zone::of(600.0, 900.0), Zone::Center);
        assert_eq!(Zone::of(600.1, 900.0), Zone::Right);
        assert_eq!(Zone::of(899.0, 900.0), Zone::Right);
        // 没有坐标宽度时按中区处理，保持「键盘/无障碍激活 = 播放暂停」的旧语义。
        assert_eq!(Zone::of(10.0, 0.0), Zone::Center);
    }
}
