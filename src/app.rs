//! 应用外壳：窗口配置、路由状态与首帧。
//!
//! M0 只提供可打包的空壳与媒体自检页：首页标题与构建信息；`media` 场景用
//! 内置的 1.6 KB 测试片段驱动 `Player`，证明各平台媒体后端确实出画。

use std::sync::Arc;

use pholix_core::config::{ConfigDocument, parse_json};
use pholix_core::model::Site;
use pholix_feature_browse::BrowseState;
use pholix_feature_home::HomeState;
use rune::tok::{self, type_};
use rune::{App, AppSpec, Cx, El, Key, KeyEvent, MediaStream, Player, SurfaceFit, Tx, el, text};

/// 内置测试片段：四个色块循环，用来判定媒体后端是否可用。
const DEMO_CLIP: &[u8] = include_bytes!("../assets/media/rgbw.mp4");

/// 当前页面。2.3 只走首页与分类；详情/直播在 2.4 接入。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Home,
    Browse,
}

/// 根状态：路由、各 feature 状态与自检播放器。
#[derive(Debug)]
pub struct AppState {
    screen: Screen,
    home: HomeState,
    browse: BrowseState,
    media: Option<Player>,
}

impl Default for AppState {
    /// 启动时同步读取配置；读不到就显示空态，不阻塞首帧。
    fn default() -> Self {
        Self::with_home(HomeState::new(load_sites()))
    }
}

impl AppState {
    fn with_home(home: HomeState) -> Self {
        Self {
            screen: Screen::Home,
            home,
            browse: BrowseState::default(),
            media: None,
        }
    }

    fn open_selected_site(&mut self) -> bool {
        let Some(site) = self.home.selected() else {
            return false;
        };
        self.browse = BrowseState::new(site.name.clone(), site.categories.clone());
        self.screen = Screen::Browse;
        true
    }

    fn back(&mut self) -> bool {
        if self.screen == Screen::Home {
            return false;
        }
        self.screen = Screen::Home;
        true
    }
}

/// 配置路径：`PHOLIX_CONFIG` 优先，其次工作目录的 `config.json`。
fn config_path() -> Option<std::path::PathBuf> {
    if let Ok(path) = std::env::var("PHOLIX_CONFIG")
        && !path.trim().is_empty()
    {
        return Some(path.into());
    }
    let local = std::path::PathBuf::from("config.json");
    local.is_file().then_some(local)
}

fn load_sites() -> Vec<Site> {
    let Some(path) = config_path() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    match parse_json(&text) {
        Ok(ConfigDocument::Vod(config)) => config.sites,
        Ok(ConfigDocument::Depot(_)) | Err(_) => Vec::new(),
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
    let mut root = match state.screen {
        Screen::Home => state.home.view(dark),
        Screen::Browse => state.browse.view(dark),
    };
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

fn on_key(state: &mut AppState, event: &KeyEvent, _tx: &mut Tx) -> bool {
    match event.key {
        Key::Down => match state.screen {
            Screen::Home => state.home.move_down(),
            Screen::Browse => state.browse.move_down(),
        },
        Key::Up => match state.screen {
            Screen::Home => state.home.move_up(),
            Screen::Browse => state.browse.move_up(),
        },
        Key::Enter if state.screen == Screen::Home => state.open_selected_site(),
        Key::Escape => state.back(),
        _ => false,
    }
}

fn spec(init: fn() -> AppState) -> AppSpec<AppState> {
    AppSpec {
        scenes: &[
            ("home", |_s: &mut AppState| {}),
            ("media", |s: &mut AppState| {
                s.ensure_media();
            }),
        ],
        on_key: Some(on_key),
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

    fn site(key: &str, name: &str) -> Site {
        Site {
            key: key.to_owned(),
            name: name.to_owned(),
            ..Site::default()
        }
    }

    #[test]
    fn home_renders_sites_and_opens_browse() {
        let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("page-title").is_some(), "标题必须可定位");
        assert!(rt.find("site-0").is_some(), "站点必须可定位");
        state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
        assert!(state.open_selected_site());
        assert_eq!(state.screen, Screen::Browse);
        assert!(state.back());
        assert_eq!(state.screen, Screen::Home);
    }

    #[test]
    fn empty_home_renders_the_missing_config_hint() {
        let state = AppState::with_home(HomeState::new(Vec::new()));
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("home-empty").is_some());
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
