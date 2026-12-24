//! P0 端到端验收用的本地语料站点（独立进程入口）。
//!
//! 用法：`fixture-site <资产目录> [端口]`，端口缺省 `18800`。每次请求在 stdout
//! 打一行 `<method> <path>`，供 `scripts/e2e.sh` 断言应用实际发出了哪些请求。
//! 路由与载荷在 `lib.rs`，与根包端到端测试共用。

#[path = "lib.rs"]
#[allow(dead_code)]
mod fixture_site;

use std::io::Write;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use fixture_site::{RequestLog, serve};

const PORT: u16 = 18_800;

fn main() {
    let mut args = std::env::args_os().skip(1);
    let assets = PathBuf::from(args.next().unwrap_or_else(|| "assets".into()));
    let port = args
        .next()
        .and_then(|arg| arg.into_string().ok())
        .and_then(|arg| arg.parse().ok())
        .unwrap_or(PORT);

    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("fixture-site: cannot bind 127.0.0.1:{port}: {error}");
            std::process::exit(1);
        }
    };
    println!("fixture-site: http://127.0.0.1:{port}");
    let _ = std::io::stdout().flush();

    let log = RequestLog::stdout();
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let assets = assets.clone();
        let log = Arc::clone(&log);
        thread::spawn(move || {
            let _ = serve(stream, &assets, port, &log);
        });
    }
}
