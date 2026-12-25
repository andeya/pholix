//! ChatGPT 账号登录：OAuth 授权、回调监听与令牌吊销。
//!
//! 桌面端在临时端口起回调监听；Web 端把授权地址交给宿主打开。
//!
//! 从 `app.rs` 拆出；对 `app` 内其它子模块经 `app.rs` 再导出可见。

use super::*;

/// ChatGPT 账号存储键（Web）。
#[cfg(target_arch = "wasm32")]
pub(crate) const WEB_CHATGPT_KEY: &str = "pholix.chatgpt";

/// ChatGPT 账号线程事件。
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) enum ChatGptEvent {
    /// 打开浏览器完成授权。
    Url(String),
    /// 登录结束：带回最新账号状态与结果。
    Done {
        account: pholix_subtitle::translate::chatgpt::AccountState,
        result: Result<(), String>,
    },
    /// 退出登录后吊销刷新令牌的结果。
    Revoked(bool),
}

/// 当前账号显示名；未登录返回 `None`。
pub(crate) fn chatgpt_active_label(
    state: &pholix_subtitle::translate::chatgpt::AccountState,
) -> Option<String> {
    let (client_id, _) = state.active()?;
    state
        .profiles()
        .into_iter()
        .find(|profile| profile.client_id == client_id)
        .map(|profile| profile.label)
        .or_else(|| Some(client_id.to_owned()))
}

/// 已保存账号列表（`client_id`、显示名）。
pub(crate) fn chatgpt_profile_pairs(
    state: &pholix_subtitle::translate::chatgpt::AccountState,
) -> Vec<(String, String)> {
    state
        .profiles()
        .into_iter()
        .map(|profile| (profile.client_id, profile.label))
        .collect()
}

/// 随机字节（OS 随机种子的 `RandomState` 哈希链）。
pub(crate) fn random_bytes(len: usize) -> Vec<u8> {
    use std::hash::{BuildHasher, Hasher};

    let mut out = Vec::with_capacity(len);
    let mut seed = u64::try_from(now_millis()).unwrap_or(0);
    while out.len() < len {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u64(seed);
        #[cfg(not(target_arch = "wasm32"))]
        hasher.write_u32(std::process::id());
        seed = hasher.finish();
        out.extend_from_slice(&seed.to_be_bytes());
    }
    out.truncate(len);
    out
}

/// base64url（无填充）随机串（PKCE 验证码 / OAuth state、nonce）。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn random_token(len: usize) -> String {
    use base64::Engine as _;

    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes(len))
}

/// ChatGPT 账号的 host_id（`urn:uuid:` + 随机 UUID v4）。
pub(crate) fn new_chatgpt_host_id() -> String {
    let mut bytes = random_bytes(16);
    if let Some(first) = bytes.first_mut() {
        *first = (*first & 0x0f) | 0x40;
    }
    if let Some(sixth) = bytes.get_mut(6) {
        *sixth = (*sixth & 0x3f) | 0x80;
    }
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// 启动 ChatGPT 登录线程：本地回调监听 → 浏览器授权 → 换令牌 → 校验 ID token。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn_chatgpt_sign_in(
    account: pholix_subtitle::translate::chatgpt::AccountState,
    client_id: Option<String>,
    consent: bool,
    tx: mpsc::Sender<ChatGptEvent>,
) -> Arc<AtomicBool> {
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    std::thread::spawn(move || {
        let (account, result) =
            run_chatgpt_sign_in(&account, client_id.as_deref(), consent, &tx, &flag);
        let _ = tx.send(ChatGptEvent::Done { account, result });
    });
    cancel
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn run_chatgpt_sign_in(
    account: &pholix_subtitle::translate::chatgpt::AccountState,
    client_id: Option<&str>,
    consent: bool,
    tx: &mpsc::Sender<ChatGptEvent>,
    cancel: &AtomicBool,
) -> (
    pholix_subtitle::translate::chatgpt::AccountState,
    Result<(), String>,
) {
    match sign_in_flow(account, client_id, consent, tx, cancel) {
        Ok(signed_in) => signed_in,
        Err(error) => (account.clone(), Err(error)),
    }
}

/// OAuth 回调流程；任一步失败都整体回滚到原账号。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn sign_in_flow(
    account: &pholix_subtitle::translate::chatgpt::AccountState,
    client_id: Option<&str>,
    consent: bool,
    tx: &mpsc::Sender<ChatGptEvent>,
    cancel: &AtomicBool,
) -> Result<
    (
        pholix_subtitle::translate::chatgpt::AccountState,
        Result<(), String>,
    ),
    String,
> {
    use pholix_subtitle::translate::chatgpt;

    let (listener, port) = bind_callback_listener()?;
    let redirect_uri = format!("http://127.0.0.1:{port}/auth/callback");
    let state = random_token(32);
    let nonce = random_token(32);
    let verifier = random_token(32);
    let url = chatgpt::authorize_url(
        &account.host_id,
        client_id,
        consent,
        &redirect_uri,
        &state,
        &nonce,
        &verifier,
    );
    let _ = tx.send(ChatGptEvent::Url(url));
    let code = wait_for_callback(&listener, &redirect_uri, &state, client_id, cancel)?;
    let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        .map_err(|error| error.to_string())?;
    let form = chatgpt::code_form(&code.client_id, &code.code, &verifier, &redirect_uri);
    let (status, token_body) = chatgpt_http(
        &client,
        &chatgpt::oauth_url("token"),
        Some((&form, "application/x-www-form-urlencoded")),
    )?;
    ensure_oauth_ok(status, &token_body)?;
    let (keys_status, jwks) = chatgpt_http(&client, &chatgpt::jwks_url(), None)?;
    if !(200..300).contains(&keys_status) {
        return Err(pholix_ui::tf!(
            "chatgpt.keys_failed",
            ("status", &keys_status)
        ));
    }
    let id_token = chatgpt::id_token(&token_body).map_err(|error| error.to_string())?;
    let now_ms = u64::try_from(now_millis()).unwrap_or(0);
    let identity = chatgpt::verify_id_token(&id_token, &jwks, &code.client_id, &nonce, now_ms)
        .map_err(|error| error.to_string())?;
    let grant = chatgpt::parse_token_response(&token_body, &id_token, now_ms)
        .map_err(|error| error.to_string())?;
    let (token, result) = match grant {
        chatgpt::TokenGrant::Granted(token) => (Some(token), Ok(())),
        chatgpt::TokenGrant::PermissionMissing => {
            (None, Err(pholix_ui::t!("chatgpt.no_permission").to_owned()))
        }
    };
    let mut next = account.clone();
    next.complete_sign_in(&code.client_id, &identity, token)
        .map_err(|error| error.to_string())?;
    Ok((next, result))
}

/// 本机回调端口：失败时统一报「监听失败」。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn bind_callback_listener() -> Result<(std::net::TcpListener, u16), String> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
        .map_err(|error| pholix_ui::tf!("chatgpt.listen_failed", ("error", &error)))?;
    let port = listener
        .local_addr()
        .map_err(|error| pholix_ui::tf!("chatgpt.listen_failed", ("error", &error)))?
        .port();
    Ok((listener, port))
}

/// 换 token 的响应必须是 2xx；否则按 OAuth 错误码还原失败原因。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn ensure_oauth_ok(status: u16, body: &str) -> Result<(), String> {
    use pholix_subtitle::translate::chatgpt;
    if (200..300).contains(&status) {
        return Ok(());
    }
    Err(chatgpt::AuthError::OAuth {
        status,
        code: chatgpt::oauth_error_code(body),
    }
    .to_string())
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn wait_for_callback(
    listener: &std::net::TcpListener,
    redirect_uri: &str,
    expected_state: &str,
    client_id: Option<&str>,
    cancel: &AtomicBool,
) -> Result<pholix_subtitle::translate::chatgpt::CallbackCode, String> {
    use pholix_subtitle::translate::chatgpt::{self, CallbackError};

    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(pholix_ui::t!("chatgpt.cancelled").to_owned());
        }
        if std::time::Instant::now() >= deadline {
            return Err(pholix_ui::t!("chatgpt.timeout").to_owned());
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let line = read_callback_line(&mut stream);
                let outcome = line.map(|line| {
                    chatgpt::parse_callback(&line, redirect_uri, expected_state, client_id)
                });
                match outcome {
                    Some(Ok(Some(code))) => {
                        respond_callback(&mut stream, true);
                        return Ok(code);
                    }
                    Some(Ok(None)) => respond_callback(&mut stream, false),
                    Some(Err(CallbackError::Denied)) => {
                        respond_callback(&mut stream, false);
                        return Err(pholix_ui::t!("chatgpt.denied").to_owned());
                    }
                    Some(Err(CallbackError::Invalid)) => {
                        respond_callback(&mut stream, false);
                        return Err(pholix_ui::t!("chatgpt.invalid_callback").to_owned());
                    }
                    None => respond_callback(&mut stream, false),
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(error) => return Err(pholix_ui::tf!("chatgpt.listen_failed", ("error", &error))),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_callback_line(stream: &mut std::net::TcpStream) -> Option<String> {
    use std::io::{BufRead, Read};

    let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(2500)));
    let mut reader = std::io::BufReader::new((&mut *stream).take(16384));
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    Some(line.trim_end_matches(['\r', '\n']).to_owned())
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn respond_callback(stream: &mut std::net::TcpStream, accepted: bool) {
    use std::io::Write;

    let body = if accepted {
        "Continue in the app. You can close this page."
    } else {
        "This sign-in request was not accepted. Return to the app."
    };
    let status = if accepted {
        "200 OK"
    } else {
        "400 Bad Request"
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn chatgpt_http(
    client: &pholix_net::http::HttpClient,
    url: &str,
    form: Option<(&str, &str)>,
) -> Result<(u16, String), String> {
    let mut options = pholix_net::options::RequestOptions {
        method: if form.is_some() { "POST" } else { "GET" }.to_owned(),
        timeout_ms: 15_000,
        redirect: false,
        ..pholix_net::options::RequestOptions::default()
    };
    if let Some((body, content_type)) = form {
        options
            .headers
            .insert("content-type".to_owned(), content_type.to_owned());
        options.body = Some(body.to_owned());
    }
    let response = client
        .execute(&pholix_net::http::Request {
            url: url.to_owned(),
            options,
        })
        .map_err(|error| error.to_string())?;
    Ok((response.status, response.text()))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn revoke_chatgpt_token(client_id: &str, refresh: &str) -> bool {
    let Ok(client) = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
    else {
        return false;
    };
    let form = pholix_subtitle::translate::chatgpt::revoke_form(client_id, refresh);
    let url = pholix_subtitle::translate::chatgpt::oauth_url("revoke");
    matches!(
        chatgpt_http(
            &client,
            &url,
            Some((&form, "application/x-www-form-urlencoded")),
        ),
        Ok((200, _))
    )
}
