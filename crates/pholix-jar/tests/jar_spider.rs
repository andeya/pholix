//! 进程内 DEX 宿主端到端测试：加载 `fixtures/catvod-demo.dex`，调用 CatVod `Spider` 方法。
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
const OKHTTP_DEX: &[u8] = include_bytes!("fixtures/catvod-okhttp.dex");
const GSON_DEX: &[u8] = include_bytes!("fixtures/catvod-gson.dex");
const HOSTAPI_DEX: &[u8] = include_bytes!("fixtures/catvod-hostapi.dex");
const NET_DEX: &[u8] = include_bytes!("fixtures/catvod-net.dex");
const NET_ADVANCED_DEX: &[u8] = include_bytes!("fixtures/catvod-net-advanced.dex");
const UTIL_DEX: &[u8] = include_bytes!("fixtures/catvod-util.dex");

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

/// 回显本地 HTTP 服务：响应 `方法|X-Test 头|正文`，处理 `count` 个请求后退出。
fn serve_echo(count: usize) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut handled = 0;
        while handled < count && Instant::now() < deadline {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut raw = Vec::new();
                    let mut buffer = [0_u8; 1024];
                    loop {
                        let read = stream.read(&mut buffer).unwrap_or(0);
                        if read == 0 {
                            break;
                        }
                        raw.extend_from_slice(&buffer[..read]);
                        if raw.windows(4).any(|window| window == b"\r\n\r\n") {
                            break;
                        }
                    }
                    let text = String::from_utf8_lossy(&raw).into_owned();
                    let (head, rest) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
                    let mut lines = head.split("\r\n");
                    let method = lines
                        .next()
                        .and_then(|line| line.split(' ').next())
                        .unwrap_or_default()
                        .to_owned();
                    let mut header = String::new();
                    let mut length = 0_usize;
                    for line in lines {
                        if let Some((name, value)) = line.split_once(':') {
                            if name.eq_ignore_ascii_case("x-test") {
                                header = value.trim().to_owned();
                            }
                            if name.eq_ignore_ascii_case("content-length") {
                                length = value.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    let mut body = rest.to_owned();
                    while body.len() < length {
                        let read = stream.read(&mut buffer).unwrap_or(0);
                        if read == 0 {
                            break;
                        }
                        body.push_str(&String::from_utf8_lossy(&buffer[..read]));
                    }
                    let payload = format!("{method}|{header}|{body}");
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                        payload.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.flush();
                    handled += 1;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => return,
            }
        }
    });
    (format!("http://{address}/echo"), handle)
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
fn okhttp3_requests_go_through_pholix_net() {
    let (url, server) = serve_echo(2);
    let mut spider = JarSpider::spawn(
        OKHTTP_DEX,
        JarSpiderOptions {
            api: "csp_OkHttpDemo".to_owned(),
            class: None,
            init: Some(url),
        },
    )
    .unwrap();
    let home = spider.home_content(true).unwrap();
    assert_eq!(home, r#"{"code":200,"ok":true,"body":"GET|ok|"}"#);
    let search = spider.search_content("kw", false, "1").unwrap();
    assert_eq!(search, r#"POST||{"key":"kw"}"#);
    server.join().unwrap();
}

#[test]
fn gson_and_catvod_json_parse_build_and_iterate_through_host_shims() {
    let mut spider = JarSpider::spawn(
        GSON_DEX,
        JarSpiderOptions {
            api: "csp_GsonDemo".to_owned(),
            class: None,
            init: None,
        },
    )
    .unwrap();
    let home = spider.home_content(true).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&home).unwrap();
    assert_eq!(parsed["total"], 2);
    assert_eq!(parsed["names"], "a:1,b:2");
    assert_eq!(parsed["first"], serde_json::json!({"name": "a", "id": 1}));
    assert_eq!(parsed["tags"], serde_json::json!(["x", "y", 3]));
    assert_eq!(parsed["k"], "v");
    assert_eq!(parsed["wrapped"], 42);
    assert_eq!(parsed["flag"], true);
    assert_eq!(parsed["long"], 200);
    assert_eq!(parsed["double"], 200.0);
    assert_eq!(parsed["has"], true);
    assert_eq!(parsed["shape"], true);
    let text: serde_json::Value = serde_json::from_str(parsed["text"].as_str().unwrap()).unwrap();
    assert_eq!(text["names"], "a:1,b:2");
    assert_eq!(text["tags"], serde_json::json!(["x", "y", 3]));
    let search = spider.search_content("kw", false, "3").unwrap();
    assert_eq!(search, "3|true|2|false");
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

#[test]
fn gson_builder_to_json_tree_reflection_and_android_shims() {
    let mut spider = JarSpider::spawn(
        HOSTAPI_DEX,
        JarSpiderOptions {
            api: "csp_HostApiDemo".to_owned(),
            class: None,
            init: None,
        },
    )
    .unwrap();
    let home = spider.home_content(true).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&home).unwrap();
    let map: serde_json::Value = serde_json::from_str(parsed["map"].as_str().unwrap()).unwrap();
    assert_eq!(map["k"], "v");
    assert_eq!(map["n"], 3);
    assert_eq!(map["items"], serde_json::json!([1, "two"]));
    assert_eq!(parsed["treeN"], 3);
    let bean: serde_json::Value = serde_json::from_str(parsed["bean"].as_str().unwrap()).unwrap();
    assert_eq!(
        bean,
        serde_json::json!({"renamed": "n", "count": 2, "flag": true})
    );
    let restored: serde_json::Value =
        serde_json::from_str(parsed["restored"].as_str().unwrap()).unwrap();
    assert_eq!(
        restored,
        serde_json::json!({"renamed": "z", "count": 5, "flag": false})
    );
    assert_eq!(parsed["host"], "example.com");
    assert_eq!(parsed["port"], 8443);
    assert_eq!(parsed["path"], "/a/b");
    assert_eq!(parsed["x"], "1");
    assert_eq!(parsed["encoded"], "a%20b%2Fc");
    assert_eq!(parsed["decoded"], "a b");
    assert_eq!(
        parsed["built"],
        "https://example.com:8443/a/b/c?x=1&y=2&z=9#frag"
    );
    assert_eq!(parsed["posted"], true);
    assert_eq!(parsed["replaced"], "https://a.example|demo-01");
    assert_eq!(parsed["sorted"], "a,b,c");
    assert_eq!(parsed["reversed"], "c,b,a");
    assert_eq!(parsed["joined"], "ALPHA,GAMMA");
    assert_eq!(parsed["matched"], true);
    assert_eq!(parsed["link"], r#"[a=cr:{"id":"d1"}/]導演[/a]"#);
    assert_eq!(parsed["safe"], "d1|true|true");
    assert_eq!(parsed["emptySize"], 0);
    assert_eq!(parsed["typed"], "2:b:2");
    assert_eq!(parsed["typedMap"], "m:3");
    assert_eq!(parsed["fromElement"], "t:7");
    assert_eq!(parsed["holder"], "1:h:9");
}

#[test]
fn catvod_crypto_net_local_and_uriutil_shims() {
    let (echo_url, echo) = serve_echo(4);
    let echo_base = echo_url.strip_suffix("/echo").unwrap().to_owned();
    let (json_url, json_server) = serve_text(r#"{"ok":true}"#);
    let mut spider = JarSpider::spawn(
        NET_DEX,
        JarSpiderOptions {
            api: "csp_CatvodNetDemo".to_owned(),
            class: None,
            init: Some(format!("{echo_base}|{json_url}")),
        },
    )
    .unwrap();
    let raw_home = spider.home_content(true).unwrap();
    let home: serde_json::Value = serde_json::from_str(&raw_home).unwrap();
    assert_eq!(
        home["sha256"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(home["md5"], "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(home["random"], true);
    assert_eq!(home["gcm"], "AAAAAAAAAAAAAAAAAAAAAA==");
    assert_eq!(home["cbc"], "hello pholix");
    assert_eq!(home["decrypted"], "hello pholix");
    assert_eq!(
        home["digest"],
        "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="
    );
    assert_eq!(home["resolve"], "https://a.example/z?q=1");
    assert_eq!(home["host"], "a.example");
    assert_eq!(home["path"], "y");
    assert_eq!(home["strip"], "https://a.example/x");
    assert_eq!(home["name"], "file.m3u8");
    assert_eq!(home["local"], r#"{"a":1}"#);
    assert_eq!(home["deleted"], true);

    let category = spider
        .category_content("demo", "1", true, &BTreeMap::new())
        .unwrap();
    let category: serde_json::Value = serde_json::from_str(&category).unwrap();
    assert_eq!(category["get"], "GET||");
    assert_eq!(category["getHeaders"], "GET|net|");
    assert_eq!(category["post"], r#"POST||{"k":1}"#);
    let req: serde_json::Value = serde_json::from_str(category["req"].as_str().unwrap()).unwrap();
    assert_eq!(req["code"], 200);
    assert_eq!(req["content"], "POST|req|raw");
    assert_eq!(category["json"], r#"{"ok":true}"#);
    assert_eq!(category["session"], true);

    let search = spider.search_content("kw", false, "1").unwrap();
    let search: serde_json::Value = serde_json::from_str(&search).unwrap();
    assert_eq!(search["cached"], r#"{"value":1}"#);
    assert_eq!(search["peek"], r#"{"value":1}"#);
    assert_eq!(search["invalidated"], true);
    assert_eq!(search["peekAfter"], true);
    assert_eq!(search["cookie"], "sid=42");
    assert_eq!(search["closed"], true);
    echo.join().unwrap();
    json_server.join().unwrap();
}

#[test]
fn catvod_net_options_result_batch_and_map_shims() {
    let (echo_url, echo) = serve_echo(4);
    let echo_base = echo_url.strip_suffix("/echo").unwrap().to_owned();
    let mut spider = JarSpider::spawn(
        NET_ADVANCED_DEX,
        JarSpiderOptions {
            api: "csp_NetAdvancedDemo".to_owned(),
            class: None,
            init: Some(echo_base),
        },
    )
    .unwrap();
    let home: serde_json::Value =
        serde_json::from_str(&spider.home_content(true).unwrap()).unwrap();
    assert_eq!(home["method"], "post");
    assert_eq!(home["postType"], "json");
    assert_eq!(home["body"], "raw");
    assert_eq!(home["timeout"], 5000);
    assert_eq!(home["redirect"], 0);
    assert_eq!(home["isRedirect"], false);
    assert_eq!(home["buffer"], 0);
    assert_eq!(home["charset"], "UTF-8");
    assert_eq!(home["header"], "adv");
    assert_eq!(home["maxBytes"], i64::MAX);
    assert_eq!(home["size"], -1);
    assert_eq!(home["threads"], 0);
    assert_eq!(home["callTimeout"], 0);
    assert_eq!(home["ping"], 0);
    assert_eq!(home["idle"], 0);
    assert_eq!(home["reconnect"], false);
    assert_eq!(home["cookie"], false);
    assert_eq!(home["dataNull"], true);
    assert_eq!(home["paramsNull"], true);
    assert_eq!(home["code"], "200");
    assert_eq!(home["errorNull"], true);
    assert_eq!(home["text"], "POST|adv|raw");
    assert_eq!(home["bodyLength"], 12);
    assert_eq!(home["contentType"], "text/plain");
    let json: serde_json::Value = serde_json::from_str(home["json"].as_str().unwrap()).unwrap();
    assert_eq!(json["code"], 200);
    assert_eq!(json["content"], "UE9TVHxhZHZ8cmF3");
    assert!(json.get("error").is_none());
    let meta: serde_json::Value = serde_json::from_str(home["meta"].as_str().unwrap()).unwrap();
    assert_eq!(meta["code"], 200);
    assert!(meta.get("error").is_none());
    assert_eq!(home["partBytes"], 12);
    let req_meta: serde_json::Value =
        serde_json::from_str(home["reqMeta"].as_str().unwrap()).unwrap();
    assert_eq!(req_meta["code"], 200);
    assert_eq!(home["reqContent"], "POST|parts|p");

    let category: serde_json::Value = serde_json::from_str(
        &spider
            .category_content("demo", "1", true, &BTreeMap::new())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(category["batchLength"], 2);
    assert_eq!(category["batchFirst"], "GET||");
    assert_eq!(category["batchSecond"], "POST||b2");
    assert_eq!(category["batchLimit"], true);
    assert_eq!(category["batchInvalid"], true);
    assert_eq!(category["mapSize"], 2);
    assert_eq!(category["mapFirst"], "a0");
    assert_eq!(category["mapSecond"], "b1");
    assert_eq!(category["mapLimit"], true);

    let search: serde_json::Value =
        serde_json::from_str(&spider.search_content("kw", false, "1").unwrap()).unwrap();
    assert_eq!(search["failedError"], true);
    assert_eq!(search["failedCode"], "");
    assert_eq!(search["failedText"], "");
    assert_eq!(search["failedBody"], 0);
    let failed: serde_json::Value =
        serde_json::from_str(search["failedJson"].as_str().unwrap()).unwrap();
    assert_eq!(failed["code"], "");
    assert_eq!(failed["content"], "");
    assert!(
        failed["error"].as_str().unwrap().starts_with("Exception: "),
        "{}",
        failed["error"]
    );
    assert_eq!(search["closedError"], "InterruptedIOException: Canceled");
    assert_eq!(search["bufferInvalid"], true);
    assert_eq!(search["fromInvalid"], true);
    echo.join().unwrap();
}

#[test]
fn catvod_util_shims_cover_base64_hex_regex_and_substring() {
    let mut spider = JarSpider::spawn(
        UTIL_DEX,
        JarSpiderOptions {
            api: "csp_UtilDemo".to_owned(),
            class: None,
            init: None,
        },
    )
    .unwrap();
    let home: serde_json::Value =
        serde_json::from_str(&spider.home_content(true).unwrap()).unwrap();
    assert_eq!(home["okhttp"], "okhttp/5.5.1");
    assert_eq!(home["chrome"], true);
    assert_eq!(home["urlSafe"], 10);
    assert_eq!(home["b64"], "aGVsbG8=");
    assert_eq!(home["b64Flags"], "Pz8-");
    assert_eq!(home["b64Bytes"], "AQID");
    assert_eq!(home["decoded"], "hello");
    assert_eq!(home["decodedFlags"], 3);
    assert_eq!(home["hexLength"], 2);
    assert_eq!(home["hexFirst"], -1);
    assert_eq!(home["contain"], true);
    assert_eq!(home["match"], true);
    assert_eq!(home["noMatch"], false);
    assert_eq!(home["badRegex"], false);
    assert_eq!(home["sub"], "abcd");
    assert_eq!(home["subDefault"], "ab");
    assert_eq!(home["subShort"], "a");
    assert_eq!(home["nullSub"], true);
    assert_eq!(home["ip"], true);
}

/// 真实社区 jar 冒烟：`PHOLIX_TEST_JAR=<路径>`、`PHOLIX_TEST_JAR_API=csp_<类名>`、
/// 可选 `PHOLIX_TEST_JAR_EXT=<init 的 extend>`。
#[test]
#[ignore = "需要 PHOLIX_TEST_JAR 指定真实社区 jar 样本"]
fn real_community_jar_loads_and_answers_home() {
    let path = std::env::var("PHOLIX_TEST_JAR").unwrap();
    let api = std::env::var("PHOLIX_TEST_JAR_API").unwrap_or_else(|_| "csp_Demo".to_owned());
    let ext = std::env::var("PHOLIX_TEST_JAR_EXT").ok();
    let jar = std::fs::read(&path).unwrap();
    let mut spider = JarSpider::spawn(
        &jar,
        JarSpiderOptions {
            api,
            class: None,
            init: ext,
        },
    )
    .unwrap();
    let home = spider.home_content(true).unwrap();
    println!("home => {}", home.chars().take(400).collect::<String>());
    assert!(!home.trim().is_empty(), "home_content 返回空");
    let probe = |label: &str, result: Result<String, pholix_spider::SpiderError>| match result {
        Ok(text) => println!("{label} => {}", text.chars().take(300).collect::<String>()),
        Err(error) => println!("{label} !! {error}"),
    };
    probe(
        "category",
        spider.category_content("vod_portrait", "1", true, &BTreeMap::new()),
    );
    probe("search", spider.search_content("示範", false, "1"));
    probe("detail", spider.detail_content(&["vod/demo-01".to_owned()]));
    probe(
        "play",
        spider.player_content("main", "play/demo-01/1/main", &[]),
    );
}

/// 真实社区 JAR 单站点探针（开发用，不进默认 CI）。
///
/// `PHOLIX_JAR_PROBE=<jar 路径>|<csp_类名>|<ext 原文>`：加载后依次跑 home → 分类 → 详情 → 播放，
/// 每一步打印结果长度或错误，便于对着一个 jar 迭代宿主垫片。
#[test]
#[ignore = "需要本地 jar 文件：PHOLIX_JAR_PROBE=<jar>|<api>|<ext>"]
fn probe_real_jar() {
    let Ok(spec) = std::env::var("PHOLIX_JAR_PROBE") else {
        eprintln!("跳过：未设置 PHOLIX_JAR_PROBE");
        return;
    };
    let mut parts = spec.splitn(3, '|');
    let path = parts.next().unwrap_or_default();
    let api = parts.next().unwrap_or_default().to_owned();
    let ext = parts.next().unwrap_or_default().to_owned();
    let jar = std::fs::read(path).expect("read jar");
    eprintln!("classes: {:?}", pholix_jar::spider_classes(&jar));
    let mut spider = match JarSpider::spawn(
        &jar,
        JarSpiderOptions {
            api: api.clone(),
            class: None,
            init: (!ext.is_empty()).then_some(ext),
        },
    ) {
        Ok(spider) => spider,
        Err(error) => {
            eprintln!("SPAWN FAIL {error}");
            return;
        }
    };
    let home = spider.home_content(true);
    report("home", &home);
    let tid = home.as_ref().ok().and_then(|text| {
        serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .and_then(|value| value["class"][0]["type_id"].as_str().map(str::to_owned))
            .or_else(|| Some("1".to_owned()))
    });
    let mut vid = None;
    if let Some(tid) = tid {
        let category = spider.category_content(&tid, "1", true, &BTreeMap::new());
        vid = category.as_ref().ok().and_then(|text| {
            serde_json::from_str::<serde_json::Value>(text)
                .ok()
                .and_then(|value| value["list"][0]["vod_id"].as_str().map(str::to_owned))
        });
        report("category", &category);
    }
    if let Some(id) = vid.clone().or_else(|| Some("1".to_owned())) {
        let detail = spider.detail_content(&[id]);
        report("detail", &detail);
    }
    let play = spider.player_content("", "https://example.com/a.m3u8", &[]);
    report("play", &play);
}

fn report(stage: &str, result: &Result<String, pholix_spider::SpiderError>) {
    match result {
        Ok(text) => eprintln!(
            "{stage}: ok {} bytes | {}",
            text.len(),
            text.chars()
                .take(160)
                .collect::<String>()
                .replace('\n', " ")
        ),
        Err(error) => eprintln!("{stage}: FAIL {error}"),
    }
}
