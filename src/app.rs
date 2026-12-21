//! 应用外壳：窗口配置、路由状态与首帧。
//!
//! M0 只提供可打包的空壳与媒体自检页：首页标题与构建信息；`media` 场景用
//! 内置的 1.6 KB 测试片段驱动 `Player`，证明各平台媒体后端确实出画。

use std::sync::Arc;

use rune::tok::{self, type_};
use rune::{App, AppSpec, Cx, El, MediaStream, Player, SurfaceFit, col, el, text};

/// 内置测试片段：四个色块循环，用来判定媒体后端是否可用。
const DEMO_CLIP: &[u8] = include_bytes!("../assets/media/rgbw.mp4");

/// 根状态。页面状态将由各 feature 通过 `StateSlots` 注册；现在只有启动标记与自检播放器。
#[derive(Debug)]
pub struct AppState {
    ready: bool,
    media: Option<Player>,
}

impl Default for AppState {
    /// 真实运行没有 `--scene`，默认即视为就绪；`home` 场景只用于 headless 快照。
    fn default() -> Self {
        Self {
            ready: true,
            media: None,
        }
    }
}

impl AppState {
    /// 只创建一次播放器：场景可重复进入，重复 `play` 不会叠加解码线程。
    fn ensure_media(&mut self) {
        if self.media.is_some() {
            return;
        }
        let bytes: Arc<[u8]> = Arc::from(DEMO_CLIP);
        let clip = Player::stream(MediaStream::from_bytes(bytes, "video/mp4", "mp4"));
        clip.set_looping(true);
        clip.play();
        self.media = Some(clip);
    }
}

fn view(state: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let title = text("Pholix")
        .key("home-title")
        .font(type_::TITLE)
        .color(t.text);
    let subtitle = text(if state.ready {
        "基础骨架已就绪"
    } else {
        "正在启动"
    })
    .key("home-status")
    .font(type_::BODY)
    .color(t.text_secondary);
    let mut root = col()
        .w_full()
        .h_full()
        .center()
        .gap(12.0)
        .fill(t.bg)
        .child(title)
        .child(subtitle);
    if let Some(clip) = &state.media {
        root = root
            .child(
                el().key("media-video")
                    .w_full()
                    .h(320.0)
                    .radius(8.0)
                    .video(clip, SurfaceFit::Fit),
            )
            .child(
                text(format!("媒体状态：{:?}", clip.state()))
                    .key("media-status")
                    .font(type_::LABEL)
                    .color(t.text_secondary),
            );
    }
    root
}

fn spec(init: fn() -> AppState) -> AppSpec<AppState> {
    AppSpec {
        scenes: &[
            ("home", |s: &mut AppState| s.ready = true),
            ("media", |s: &mut AppState| {
                s.ready = true;
                s.ensure_media();
            }),
        ],
        ..AppSpec::new("Pholix", (960.0, 600.0), init, view)
    }
}

/// 构造应用；桌面 `run`、wasm `try_run` 与 iOS `view_app` 共用。
pub fn app() -> App<AppState> {
    App::new(spec(AppState::default))
}

/// 启动桌面/移动端事件循环。
pub fn run() {
    app().run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn home_renders_title_and_status() {
        let mut rt = Runtime::new(
            AppState::default(),
            view,
            (960.0, 600.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("home-title").is_some(), "标题必须可定位");
        assert!(rt.find("home-status").is_some(), "状态行必须可定位");
    }

    #[test]
    fn media_scene_mounts_the_video_surface() {
        let mut state = AppState::default();
        state.ensure_media();
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("media-video").is_some(), "视频表面必须可定位");
        assert!(rt.find("media-status").is_some(), "媒体状态必须可定位");
    }
}
