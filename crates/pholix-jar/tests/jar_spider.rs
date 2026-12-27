//! 进程内 DEX 宿主端到端测试：加载 `fixtures/catvod-demo.dex`，调用CatVod `Spider` 方法。
//!
//! 夹具只含 `com.github.catvod.spider.Demo` 一个类（`extends com.github.catvod.crawler.Spider`），
//! 依赖宿主提供的 `Spider` 基类、`OkHttp.string`、`android.util.Base64`；源码见
//! `fixtures/demo.java.txt`，用 javac + d8 编译（命令见 `fixtures/README.md`）。

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

use pholix_jar::{JarSpider, JarSpiderOptions};
use pholix_spider::Spider;

const DEMO_DEX: &[u8] = include_bytes!("fixtures/catvod-demo.dex");

/// 本地一次性 HTTP 服务：返回固定正文，`Connection: close` 让客户端立即断开。
fn serve_text(body: &'static str) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let mut buffer = [0_u8; 2048];
                    let _ = stream.read(&mut buffer);
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.flush();
                    return;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => return,
            }
        }
    });
    (format!("http://{address}/home"), handle)
}

fn demo(init: String) -> JarSpider {
    JarSpider::spawn(
        DEMO_DEX,
        JarSpiderOptions {
            api: "csp_Demo".to_owned(),
            class: None,
            init: Some(init),
        },
    )
    .unwrap()
}

#[test]
fn home_content_runs_host_okhttp_and_base64_shims() {
    let (url, server) = serve_text("pong");
    let mut spider = demo(url);
    let home = spider.home_content(true).unwrap();
    server.join().unwrap();
    assert_eq!(home, r#"{"class":[],"extend":"aGk=|pong"}"#);
}

#[test]
fn category_search_and_player_receive_typed_arguments() {
    let mut spider = demo("http://127.0.0.1:9/unused".to_owned());
    let extend = BTreeMap::from([("token".to_owned(), "abc".to_owned())]);
    let category = spider.category_content("1", "2", true, &extend).unwrap();
    assert_eq!(
        category,
        r#"{"tid":"1","pg":"2","filter":true,"token":"abc"}"#
    );
    let search = spider.search_content("kw", false, "1").unwrap();
    assert_eq!(search, r#"{"key":"kw","quick":false,"pg":"1"}"#);
    let player = spider.player_content("flag", "id", &[]).unwrap();
    assert_eq!(player, r#"{"flag":"flag","id":"id"}"#);
    // 未覆盖的方法走 trait 默认值，而不是去调宿主基类的空实现。
    assert_eq!(spider.live_content("x").unwrap(), "");
}

#[test]
fn missing_class_reports_a_load_error() {
    let error = JarSpider::spawn(
        DEMO_DEX,
        JarSpiderOptions {
            api: "csp_Missing".to_owned(),
            class: None,
            init: None,
        },
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("com.github.catvod.spider.Missing"),
        "{error}"
    );
}
