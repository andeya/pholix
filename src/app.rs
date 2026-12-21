//! 应用外壳：窗口配置、路由状态与首帧。
//!
//! M0 只提供可打包的空壳：首页标题与构建信息。播放、浏览等页面在后续阶段
//! 以 `features/*` 加入，根包只负责装配。

use rune::tok::{self, type_};
use rune::{App, AppSpec, Cx, El, col, text};

/// 根状态。页面状态将由各 feature 通过 `StateSlots` 注册；现在只有启动标记。
#[derive(Debug, Default)]
pub struct AppState {
    ready: bool,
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
    col()
        .w_full()
        .h_full()
        .center()
        .gap(12.0)
        .fill(t.bg)
        .child(title)
        .child(subtitle)
}

fn spec(init: fn() -> AppState) -> AppSpec<AppState> {
    AppSpec {
        scenes: &[("home", |s: &mut AppState| s.ready = true)],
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
}
