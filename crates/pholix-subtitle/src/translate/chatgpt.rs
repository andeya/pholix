//! ChatGPT 账号登录（TV `ChatGptSignIn`、`ChatGptIdentity`、`ChatGptAccount` 的纯协议部分）。
//!
//! 只构造授权/令牌/吊销请求、解析回调与令牌响应、校验 ID token；
//! 本地回调监听、凭据落盘、网络与令牌刷新编排由调用方负责。

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rsa::pkcs1v15::Pkcs1v15Sign;
use rsa::{BigUint, RsaPublicKey};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use super::{Error, instruction};
use crate::service::{Method, Request, RequestBody};

const CALLBACK_PATH: &str = "/auth/callback";
const CALLBACK_QUERY_PREFIX: &str = "/auth/callback?";

/// OpenAI 账号服务源（TV `ChatGptSignIn.ISSUER`）。
pub const ISSUER: &str = "https://auth.openai.com";
/// 令牌授权的资源（TV `ChatGptSignIn.RESOURCE`）。
pub const RESOURCE: &str = "https://api.openai.com/v1";
/// 翻译可用的套餐权限（TV `ChatGptSignIn.PLAN_SCOPE`）。
pub const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
/// 动态注册的客户端 ID（TV `ChatGptSignIn.NEW_CLIENT`）。
pub const NEW_CLIENT: &str = "dynamic_agent_client";
/// 用量页面（TV `ChatGptAccount.USAGE_URL`）。
pub const USAGE_URL: &str = "https://chatgpt.com/settings/usage";
/// 动态客户端的名称提示（TV `agent_name_hint`）。
pub const AGENT_NAME_HINT: &str = "影視 TV";
/// 令牌有效期上限（秒，TV `TimeUnit.DAYS.toSeconds(1)`）。
pub const MAX_EXPIRES_SECS: u64 = 86_400;

/// 刷新令牌失效错误码（TV `ChatGptAccount.INVALID_REFRESH_CODES`）。
pub const INVALID_REFRESH_CODES: [&str; 6] = [
    "invalid_grant",
    "invalid_refresh_token",
    "token_expired",
    "refresh_token_expired",
    "refresh_token_invalidated",
    "refresh_token_reused",
];

/// 登录协议错误（TV `ChatGptAccount`/`ChatGptIdentity` 的异常文案）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthError {
    /// 响应不是合法 JSON 对象（TV `Invalid ChatGPT account response`）。
    InvalidResponse,
    /// 令牌字段缺失或非法（TV `Invalid ChatGPT credentials`）。
    InvalidCredentials,
    /// ID token 签名或声明无效（TV `Invalid ChatGPT ID token`）。
    InvalidIdentity,
    /// 账号未连接或刷新令牌已失效（TV `NotConnectedException`）。
    NotConnected,
    /// 缺少套餐权限（TV `PermissionException`）。
    PermissionMissing,
    /// 已有账号处于激活状态（TV `Another ChatGPT account is active`）。
    AccountActive,
    /// 登录流程结束时账号状态已变化（TV `ChatGPT sign-in closed`）。
    SignInClosed,
    /// 重新登录的账号与已保存账号不一致（TV `Unexpected ChatGPT account`）。
    UnexpectedAccount,
    /// OAuth 端点返回非 2xx（TV `OAuthException`）。
    OAuth { status: u16, code: String },
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidResponse => f.write_str("Invalid ChatGPT account response"),
            Self::InvalidCredentials => f.write_str("Invalid ChatGPT credentials"),
            Self::InvalidIdentity => f.write_str("Invalid ChatGPT ID token"),
            Self::NotConnected => f.write_str("ChatGPT account is not connected"),
            Self::PermissionMissing => f.write_str("ChatGPT plan does not allow translation"),
            Self::AccountActive => f.write_str("Another ChatGPT account is active"),
            Self::SignInClosed => f.write_str("ChatGPT sign-in closed"),
            Self::UnexpectedAccount => f.write_str("Unexpected ChatGPT account"),
            Self::OAuth { status, .. } => write!(f, "ChatGPT authorization HTTP {status}"),
        }
    }
}

impl std::error::Error for AuthError {}

/// 回调被用户拒绝（TV `ChatGptSignIn.DeniedException`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallbackError {
    Denied,
    Invalid,
}

impl fmt::Display for CallbackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Denied => f.write_str("ChatGPT sign-in was denied"),
            Self::Invalid => f.write_str("Invalid ChatGPT authorization callback"),
        }
    }
}

impl std::error::Error for CallbackError {}

/// 回调换到的授权码与注册客户端（TV `ChatGptSignIn.Code`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallbackCode {
    pub code: String,
    pub client_id: String,
}

/// 已校验的账号身份（TV `ChatGptIdentity`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub subject: String,
    pub email: String,
}

/// 账号令牌（TV `ChatGptAccount.Token`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub access: String,
    pub refresh: String,
    pub identity: String,
    pub expiry_ms: u64,
}

/// 令牌响应里的 ID token（TV `ChatGptAccount.completeSignIn` 的 `id_token` 字段）。
///
/// # Errors
/// 响应不是 JSON 对象（[`AuthError::InvalidResponse`]）；字段缺失返回空串，由
/// [`verify_id_token`] 判为无效。
pub fn id_token(body: &str) -> Result<String, AuthError> {
    let value: Value = serde_json::from_str(body).map_err(|_| AuthError::InvalidResponse)?;
    let object = value.as_object().ok_or(AuthError::InvalidResponse)?;
    Ok(string_field(object, "id_token").to_owned())
}

/// 令牌响应解析结果：授权成功或缺少套餐权限。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenGrant {
    Granted(Token),
    PermissionMissing,
}

/// PKCE 校验串（TV `ChatGptSignIn.challenge`）：验证码的 SHA-256，base64url 无填充。
#[must_use]
pub fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// 构造账号授权地址（TV `ChatGptSignIn.buildAuthorization`）。
///
/// `client_id` 为空时使用动态客户端并带上 `agent_name_hint`；`consent` 为真时强制同意页。
#[must_use]
pub fn authorize_url(
    host_id: &str,
    client_id: Option<&str>,
    consent: bool,
    redirect_uri: &str,
    state: &str,
    nonce: &str,
    verifier: &str,
) -> String {
    let base = format!("{ISSUER}/api/accounts/authorize");
    let Ok(mut url) = Url::parse(&base) else {
        return base;
    };
    {
        let mut pairs = url.query_pairs_mut();
        pairs
            .append_pair("client_id", client_id.unwrap_or(NEW_CLIENT))
            .append_pair("ext_agent_host_id", host_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", redirect_uri)
            .append_pair(
                "scope",
                &format!("openid profile email offline_access resource.invoke {PLAN_SCOPE}"),
            )
            .append_pair("resource", RESOURCE)
            .append_pair("state", state)
            .append_pair("nonce", nonce)
            .append_pair("code_challenge_method", "S256")
            .append_pair("code_challenge", &challenge(verifier));
        if client_id.is_none() {
            pairs.append_pair("agent_name_hint", AGENT_NAME_HINT);
        }
        if consent {
            pairs.append_pair("prompt", "consent");
        }
    }
    url.into()
}

/// 解析本地回调的请求行（TV `ChatGptSignIn.readCallback`）。
///
/// 返回 `Ok(None)` 表示忽略这次连接（非回调请求或 `state` 不匹配），
/// 调用方应继续等待；`Err(Denied)` 是用户拒绝；`Err(Invalid)` 是回调内容非法。
///
/// # Errors
/// 用户在同意页拒绝，或回调缺少授权码、客户端 ID 冲突、`state` 缺失。
pub fn parse_callback(
    request_line: &str,
    redirect_uri: &str,
    expected_state: &str,
    client_id: Option<&str>,
) -> Result<Option<CallbackCode>, CallbackError> {
    let mut parts = request_line.splitn(3, ' ');
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    let rest = parts.next().unwrap_or_default();
    if method != "GET" || !target.starts_with(CALLBACK_QUERY_PREFIX) || rest.is_empty() {
        return Ok(None);
    }
    let Some(base) = Url::parse(redirect_uri).ok() else {
        return Ok(None);
    };
    let Ok(callback) = base.join(target) else {
        return Ok(None);
    };
    if callback.path() != CALLBACK_PATH
        || single_param(&callback, "state").as_deref() != Some(expected_state)
    {
        return Ok(None);
    }
    if callback.query_pairs().any(|(name, _)| name == "error") {
        return Err(CallbackError::Denied);
    }
    let issued = single_param(&callback, "client_id");
    let code = single_param(&callback, "code");
    let registration = client_id.or(issued.as_deref());
    if code.is_none()
        || registration.is_none()
        || registration == Some(NEW_CLIENT)
        || invalid_client_id(&callback, client_id, issued.as_deref())
    {
        return Err(CallbackError::Invalid);
    }
    let (Some(code), Some(registration)) = (code, registration) else {
        return Err(CallbackError::Invalid);
    };
    Ok(Some(CallbackCode {
        code,
        client_id: registration.to_owned(),
    }))
}

/// `invalid_client_id`：回调带了 `client_id` 却不是当前注册的客户端。
fn invalid_client_id(callback: &Url, expected: Option<&str>, issued: Option<&str>) -> bool {
    let Some(issued) = issued else {
        return callback.query_pairs().any(|(name, _)| name == "client_id");
    };
    expected.is_some_and(|expected| expected != issued)
}

/// 单个非空查询参数；出现多次或为空都视为缺失（TV `ChatGptSignIn.parameter`）。
fn single_param(url: &Url, name: &str) -> Option<String> {
    let mut values = url
        .query_pairs()
        .filter(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned());
    let value = values.next()?;
    if values.next().is_some() || value.is_empty() {
        return None;
    }
    Some(value)
}

/// 授权码换令牌的表单（TV `ChatGptAccount.completeSignIn` 的 `tokenForm`）。
#[must_use]
pub fn code_form(client_id: &str, code: &str, verifier: &str, redirect_uri: &str) -> String {
    token_form(
        "authorization_code",
        client_id,
        &[
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect_uri),
        ],
    )
}

/// 刷新令牌的表单（TV `ChatGptAccount.refresh`）。
#[must_use]
pub fn refresh_form(client_id: &str, refresh_token: &str) -> String {
    token_form(
        "refresh_token",
        client_id,
        &[("refresh_token", refresh_token)],
    )
}

/// 吊销令牌的表单（TV `ChatGptAccount.revoke`）。
#[must_use]
pub fn revoke_form(client_id: &str, token: &str) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("client_id", client_id)
        .append_pair("token", token)
        .append_pair("token_type_hint", "refresh_token")
        .finish()
}

/// `grant_type` + `client_id` + `resource` 加额外字段的表单（TV `ChatGptAccount.tokenForm`）。
#[must_use]
pub fn token_form(grant: &str, client_id: &str, extra: &[(&str, &str)]) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    serializer
        .append_pair("grant_type", grant)
        .append_pair("client_id", client_id)
        .append_pair("resource", RESOURCE);
    for (name, value) in extra {
        serializer.append_pair(name, value);
    }
    serializer.finish()
}

/// 令牌端点地址（TV `ChatGptAccount.OAUTH` + `path`）。
#[must_use]
pub fn oauth_url(path: &str) -> String {
    format!("{ISSUER}/api/accounts/oauth/{path}")
}

/// JWKS 地址（TV `ChatGptAccount.completeSignIn`）。
#[must_use]
pub fn jwks_url() -> String {
    format!("{ISSUER}/.well-known/jwks.json")
}

/// 解析令牌响应（TV `ChatGptAccount.hasPlanPermission` + `readToken`）。
///
/// 响应没有 `PLAN_SCOPE` 时返回 [`TokenGrant::PermissionMissing`]；
/// 有权限但令牌字段缺失或非法返回 [`AuthError::InvalidCredentials`]。
///
/// # Errors
/// 响应不是 JSON 对象，或令牌字段缺失、`token_type` 不是 Bearer、`expires_in` 越界。
pub fn parse_token_response(
    body: &str,
    identity: &str,
    now_ms: u64,
) -> Result<TokenGrant, AuthError> {
    let value: Value = serde_json::from_str(body).map_err(|_| AuthError::InvalidResponse)?;
    let Value::Object(result) = value else {
        return Err(AuthError::InvalidResponse);
    };
    if !has_plan_scope(string_field(&result, "scope")) {
        return Ok(TokenGrant::PermissionMissing);
    }
    let access = string_field(&result, "access_token");
    let refresh = string_field(&result, "refresh_token");
    let token_type = string_field(&result, "token_type");
    let expires = result.get("expires_in").and_then(Value::as_u64);
    let valid = !access.is_empty()
        && !refresh.is_empty()
        && token_type.eq_ignore_ascii_case("Bearer")
        && expires.is_some_and(|seconds| seconds > 0 && seconds <= MAX_EXPIRES_SECS);
    if !valid {
        return Err(AuthError::InvalidCredentials);
    }
    let seconds = expires.unwrap_or_default();
    Ok(TokenGrant::Granted(Token {
        access: access.to_owned(),
        refresh: refresh.to_owned(),
        identity: identity.to_owned(),
        expiry_ms: now_ms.saturating_add(seconds.saturating_mul(1000)),
    }))
}

/// 响应体里的 OAuth 错误码（TV `ChatGptAccount.errorCode`）；非 JSON 或缺字段为空串。
#[must_use]
pub fn oauth_error_code(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| {
            value
                .as_object()
                .map(|object| string_field(object, "error").to_owned())
        })
        .unwrap_or_default()
}

/// 刷新失败是否表示刷新令牌已失效（TV `INVALID_REFRESH_CODES`）。
#[must_use]
pub fn is_invalid_refresh(code: &str) -> bool {
    INVALID_REFRESH_CODES.contains(&code)
}

/// 令牌响应的 `scope` 是否包含套餐权限（TV `ChatGptAccount.hasPlanPermission`）。
#[must_use]
pub fn has_plan_scope(scope: &str) -> bool {
    scope.split_whitespace().any(|item| item == PLAN_SCOPE)
}

/// 校验 ID token 并取账号身份（TV `ChatGptIdentity.verify`）。
///
/// `jwks` 是 `/.well-known/jwks.json` 的响应正文；`audience` 是注册的客户端 ID，
/// `nonce` 是本次登录生成的值，`now_ms` 为当前毫秒时间。
///
/// # Errors
/// JWKS 不是 JSON 对象（[`AuthError::InvalidResponse`]），或 token 结构、签名、
/// 声明（`iss`/`aud`/`nonce`/`exp`/`iat`/`nbf`/`sub`）任一无效（[`AuthError::InvalidIdentity`]）。
pub fn verify_id_token(
    token: &str,
    jwks: &str,
    audience: &str,
    nonce: &str,
    now_ms: u64,
) -> Result<Identity, AuthError> {
    let keys: Value = serde_json::from_str(jwks).map_err(|_| AuthError::InvalidResponse)?;
    let Value::Object(keys) = keys else {
        return Err(AuthError::InvalidResponse);
    };
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return Err(AuthError::InvalidIdentity);
    }
    let header = decode_json(parts[0]).ok_or(AuthError::InvalidIdentity)?;
    if string_field(&header, "alg") != "RS256" {
        return Err(AuthError::InvalidIdentity);
    }
    let kid = string_field(&header, "kid");
    let key = find_key(&keys, kid).ok_or(AuthError::InvalidIdentity)?;
    let modulus = decode_base64url(string_field(key, "n")).ok_or(AuthError::InvalidIdentity)?;
    let exponent = decode_base64url(string_field(key, "e")).ok_or(AuthError::InvalidIdentity)?;
    let public = RsaPublicKey::new(
        BigUint::from_bytes_be(&modulus),
        BigUint::from_bytes_be(&exponent),
    )
    .map_err(|_| AuthError::InvalidIdentity)?;
    let signature = decode_base64url(parts[2]).ok_or(AuthError::InvalidIdentity)?;
    let signing_input = format!("{}.{}", parts[0], parts[1]);
    let digest = Sha256::digest(signing_input.as_bytes());
    public
        .verify(Pkcs1v15Sign::new::<Sha256>(), &digest, &signature)
        .map_err(|_| AuthError::InvalidIdentity)?;
    let claims = decode_json(parts[1]).ok_or(AuthError::InvalidIdentity)?;
    read_claims(&claims, audience, nonce, now_ms / 1000)
}

fn read_claims(
    claims: &Map<String, Value>,
    audience: &str,
    nonce: &str,
    seconds: u64,
) -> Result<Identity, AuthError> {
    if string_field(claims, "iss") != ISSUER
        || !matches_audience(claims, audience)
        || string_field(claims, "nonce") != nonce
    {
        return Err(AuthError::InvalidIdentity);
    }
    let seconds = i64::try_from(seconds).map_err(|_| AuthError::InvalidIdentity)?;
    let exp = claims
        .get("exp")
        .and_then(Value::as_i64)
        .ok_or(AuthError::InvalidIdentity)?;
    let iat = claims
        .get("iat")
        .and_then(Value::as_i64)
        .ok_or(AuthError::InvalidIdentity)?;
    if exp <= seconds || iat > seconds + 60 {
        return Err(AuthError::InvalidIdentity);
    }
    if let Some(nbf) = claims.get("nbf") {
        let nbf = nbf.as_i64().ok_or(AuthError::InvalidIdentity)?;
        if nbf > seconds + 60 {
            return Err(AuthError::InvalidIdentity);
        }
    }
    let subject = string_field(claims, "sub");
    if subject.trim().is_empty() {
        return Err(AuthError::InvalidIdentity);
    }
    let email = string_field(claims, "email");
    let email = if email.trim().is_empty() {
        string_field(claims, "name")
    } else {
        email
    };
    Ok(Identity {
        subject: subject.to_owned(),
        email: email.to_owned(),
    })
}

fn matches_audience(claims: &Map<String, Value>, expected: &str) -> bool {
    let authorized_party = string_field(claims, "azp");
    if !authorized_party.is_empty() && authorized_party != expected {
        return false;
    }
    let Some(audience) = claims.get("aud") else {
        return false;
    };
    match audience {
        Value::String(value) => value == expected,
        Value::Array(values) => {
            if values.len() > 1 && authorized_party != expected {
                return false;
            }
            values.iter().any(|value| value.as_str() == Some(expected))
        }
        _ => false,
    }
}

fn find_key<'a>(jwks: &'a Map<String, Value>, kid: &str) -> Option<&'a Map<String, Value>> {
    if kid.is_empty() {
        return None;
    }
    let keys = jwks.get("keys")?.as_array()?;
    keys.iter().find_map(|key| {
        let key = key.as_object()?;
        let matches = string_field(key, "kid") == kid
            && string_field(key, "kty") == "RSA"
            && (!key.contains_key("use") || string_field(key, "use") == "sig");
        matches.then_some(key)
    })
}

fn string_field<'a>(object: &'a Map<String, Value>, name: &str) -> &'a str {
    object.get(name).and_then(Value::as_str).unwrap_or("")
}

fn decode_base64url(value: &str) -> Option<Vec<u8>> {
    let valid = !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    if !valid {
        return None;
    }
    URL_SAFE_NO_PAD.decode(value).ok()
}

fn decode_json(part: &str) -> Option<Map<String, Value>> {
    let bytes = decode_base64url(part)?;
    let text = String::from_utf8(bytes).ok()?;
    match serde_json::from_str(&text).ok()? {
        Value::Object(object) => Some(object),
        _ => None,
    }
}

/// 一个注册客户端的登录记录（TV `ChatGptAccount.Registration`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registration {
    pub subject: String,
    pub email: String,
    pub declined: bool,
    pub token: Option<Token>,
}

/// 账号列表里显示的一项（TV `ChatGptAccount.Profile`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub client_id: String,
    pub label: String,
}

/// 本地保存的账号状态（TV `ChatGptAccount.State`）。
///
/// `registrations` 保持插入顺序；`active_id` 指向当前可用的账号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountState {
    pub host_id: String,
    pub active_id: Option<String>,
    pub registrations: Vec<(String, Registration)>,
}

impl AccountState {
    /// 新建空状态（TV `new State("urn:uuid:" + UUID, null, Map.of())` 的纯状态部分）。
    #[must_use]
    pub fn new(host_id: &str) -> Self {
        Self {
            host_id: host_id.to_owned(),
            active_id: None,
            registrations: Vec::new(),
        }
    }

    /// 解析保存的 JSON（TV `ChatGptAccount.load`）；`hostId` 与 `registrations` 缺失时返回 `None`。
    #[must_use]
    pub fn from_json(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        let object = value.as_object()?;
        let host_id = object.get("hostId")?.as_str()?.to_owned();
        let active_id = match object.get("activeId") {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_str()?.to_owned()),
        };
        let registrations = object.get("registrations")?.as_object()?;
        let registrations = registrations
            .iter()
            .map(|(client_id, registration)| {
                let registration = registration.as_object()?;
                Some((
                    client_id.clone(),
                    Registration {
                        subject: string_field(registration, "subject").to_owned(),
                        email: string_field(registration, "email").to_owned(),
                        declined: registration
                            .get("declined")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        token: registration.get("token").and_then(parse_saved_token),
                    },
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            host_id,
            active_id,
            registrations,
        })
    }

    /// 序列化为保存用的 JSON（TV `ChatGptAccount.save` 的 Gson 字段名，空值省略）。
    #[must_use]
    pub fn to_json(&self) -> String {
        let registrations: Map<String, Value> = self
            .registrations
            .iter()
            .map(|(client_id, registration)| {
                let mut entry = Map::new();
                entry.insert(
                    "subject".to_owned(),
                    Value::String(registration.subject.clone()),
                );
                entry.insert(
                    "email".to_owned(),
                    Value::String(registration.email.clone()),
                );
                entry.insert("declined".to_owned(), Value::Bool(registration.declined));
                if let Some(token) = &registration.token {
                    entry.insert(
                        "token".to_owned(),
                        json!({
                            "access": token.access,
                            "refresh": token.refresh,
                            "identity": token.identity,
                            "expiry": token.expiry_ms,
                        }),
                    );
                }
                (client_id.clone(), Value::Object(entry))
            })
            .collect();
        let mut state = Map::new();
        state.insert("hostId".to_owned(), Value::String(self.host_id.clone()));
        if let Some(active_id) = &self.active_id {
            state.insert("activeId".to_owned(), Value::String(active_id.clone()));
        }
        state.insert("registrations".to_owned(), Value::Object(registrations));
        Value::Object(state).to_string()
    }

    /// 当前可用账号的客户端 ID 与令牌（TV `ChatGptAccount.active`）。
    #[must_use]
    pub fn active(&self) -> Option<(&str, &Token)> {
        let active_id = self.active_id.as_deref()?;
        let (_, registration) = self.registration(active_id)?;
        let token = registration.token.as_ref()?;
        Some((active_id, token))
    }

    /// 账号列表的显示项（TV `ChatGptAccount.profiles`）：邮箱为空显示 ChatGPT，
    /// 同一邮箱出现多次时追加客户端 ID 末 8 位。
    #[must_use]
    pub fn profiles(&self) -> Vec<Profile> {
        self.registrations
            .iter()
            .map(|(client_id, registration)| {
                let mut label = if registration.email.trim().is_empty() {
                    "ChatGPT".to_owned()
                } else {
                    registration.email.clone()
                };
                let duplicate = self
                    .registrations
                    .iter()
                    .filter(|(_, item)| item.email == registration.email)
                    .count()
                    > 1;
                if duplicate {
                    let suffix: String = client_id
                        .chars()
                        .rev()
                        .take(8)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect();
                    label.push_str(&format!(" ({suffix})"));
                }
                Profile {
                    client_id: client_id.clone(),
                    label,
                }
            })
            .collect()
    }

    /// 开始登录前的检查（TV `ChatGptAccount.begin`）；返回是否需要强制同意页。
    ///
    /// # Errors
    /// 已有激活账号（[`AuthError::AccountActive`]），或指定客户端未保存（[`AuthError::NotConnected`]）。
    pub fn begin(&self, client_id: Option<&str>) -> Result<bool, AuthError> {
        if self.active_id.is_some() {
            return Err(AuthError::AccountActive);
        }
        let Some(client_id) = client_id else {
            return Ok(false);
        };
        let Some((_, saved)) = self.registration(client_id) else {
            return Err(AuthError::NotConnected);
        };
        Ok(saved.declined)
    }

    /// 登录完成后的状态更新（TV `ChatGptAccount.completeSignIn`）。
    ///
    /// `token` 为 `None` 表示缺少套餐权限：记录 `declined` 且不激活。
    ///
    /// # Errors
    /// 已有激活账号（[`AuthError::SignInClosed`]），或同一客户端换了账号（[`AuthError::UnexpectedAccount`]）。
    pub fn complete_sign_in(
        &mut self,
        client_id: &str,
        identity: &Identity,
        token: Option<Token>,
    ) -> Result<(), AuthError> {
        if self.active_id.is_some() {
            return Err(AuthError::SignInClosed);
        }
        if let Some((_, saved)) = self.registration(client_id)
            && saved.subject != identity.subject
        {
            return Err(AuthError::UnexpectedAccount);
        }
        let declined = token.is_none();
        let active_id = token.as_ref().map(|_| client_id.to_owned());
        self.update(
            client_id,
            Registration {
                subject: identity.subject.clone(),
                email: identity.email.clone(),
                declined,
                token,
            },
            active_id,
        );
        Ok(())
    }

    /// 当前可用账号的令牌（TV `ChatGptAccount.activeRegistration`）。
    ///
    /// # Errors
    /// 指定客户端不是当前激活账号，或没有令牌（[`AuthError::NotConnected`]）。
    pub fn active_token(&self, client_id: &str) -> Result<&Token, AuthError> {
        if self.active_id.as_deref() != Some(client_id) {
            return Err(AuthError::NotConnected);
        }
        self.registration(client_id)
            .and_then(|(_, registration)| registration.token.as_ref())
            .ok_or(AuthError::NotConnected)
    }

    /// 刷新成功后的状态更新（TV `ChatGptAccount.refresh` 成功分支）。
    pub fn refreshed(&mut self, client_id: &str, token: Token) {
        let subject = self
            .registration(client_id)
            .map_or_else(String::new, |(_, saved)| saved.subject.clone());
        let email = self
            .registration(client_id)
            .map_or_else(String::new, |(_, saved)| saved.email.clone());
        self.update(
            client_id,
            Registration {
                subject,
                email,
                declined: false,
                token: Some(token),
            },
            Some(client_id.to_owned()),
        );
    }

    /// 刷新令牌失效或缺少套餐权限后的状态更新（TV `ChatGptAccount.refresh` 失败分支）。
    ///
    /// `declined` 为真表示缺少套餐权限，否则是刷新令牌失效；两者都清除令牌与激活账号。
    pub fn sign_in_required(&mut self, client_id: &str, declined: bool) {
        let Some((_, saved)) = self.registration(client_id) else {
            return;
        };
        let registration = Registration {
            subject: saved.subject.clone(),
            email: saved.email.clone(),
            declined,
            token: None,
        };
        self.update(client_id, registration, None);
    }

    /// 访问令牌被服务端拒绝时清零过期时间（TV `ChatGptAccount.expireAccessToken`）。
    ///
    /// # Errors
    /// 指定客户端不是当前激活账号，或没有令牌（[`AuthError::NotConnected`]）。
    pub fn expire_access_token(
        &mut self,
        client_id: &str,
        access_token: &str,
    ) -> Result<(), AuthError> {
        if self.active_id.as_deref() != Some(client_id) {
            return Err(AuthError::NotConnected);
        }
        let Some(registration) = self.registration_mut(client_id) else {
            return Err(AuthError::NotConnected);
        };
        let Some(token) = registration.token.as_mut() else {
            return Err(AuthError::NotConnected);
        };
        if token.access != access_token || token.expiry_ms == 0 {
            return Ok(());
        }
        token.expiry_ms = 0;
        Ok(())
    }

    /// 退出登录：清除令牌与激活账号，返回待吊销的刷新令牌（TV `ChatGptAccount.signOut`）。
    ///
    /// # Errors
    /// 指定客户端不是当前激活账号，或没有令牌（[`AuthError::NotConnected`]）。
    pub fn sign_out(&mut self, client_id: &str) -> Result<String, AuthError> {
        let refresh = self
            .active_token(client_id)
            .map(|token| token.refresh.clone())?;
        self.sign_in_required(client_id, false);
        Ok(refresh)
    }

    fn registration(&self, client_id: &str) -> Option<&(String, Registration)> {
        self.registrations.iter().find(|(key, _)| key == client_id)
    }

    fn registration_mut(&mut self, client_id: &str) -> Option<&mut Registration> {
        self.registrations
            .iter_mut()
            .find(|(key, _)| key == client_id)
            .map(|(_, registration)| registration)
    }

    fn update(&mut self, client_id: &str, registration: Registration, active_id: Option<String>) {
        if let Some((_, existing)) = self
            .registrations
            .iter_mut()
            .find(|(key, _)| key == client_id)
        {
            *existing = registration;
        } else {
            self.registrations
                .push((client_id.to_owned(), registration));
        }
        self.active_id = active_id;
    }
}

fn parse_saved_token(value: &Value) -> Option<Token> {
    let token = value.as_object()?;
    Some(Token {
        access: string_field(token, "access").to_owned(),
        refresh: string_field(token, "refresh").to_owned(),
        identity: string_field(token, "identity").to_owned(),
        expiry_ms: token.get("expiry").and_then(Value::as_u64).unwrap_or(0),
    })
}

/// ChatGPT 账号翻译接口地址（TV `ChatGptSubtitleTranslation.API`）。
const API: &str = "https://api.openai.com/v1";
/// 流式事件与译文的长度上限（TV `MAX_EVENT_LENGTH`）。
pub const MAX_EVENT_LENGTH: usize = 512 * 1024;

/// 模型列表请求（TV `ChatGptSubtitleTranslation.selectModel`）。
#[must_use]
pub fn models_request(access: &str) -> Request {
    Request {
        method: Method::Get,
        url: format!("{API}/models"),
        headers: vec![("Authorization".to_owned(), format!("Bearer {access}"))],
        body: None,
    }
}

/// 流式翻译请求（TV `ChatGptSubtitleTranslation.translate`）。
///
/// 请求官方 `/responses`：不存储、流式返回，指令来自当前目标语言。
#[must_use]
pub fn translate_request(access: &str, model: &str, text: &str, language: &str) -> Request {
    let body = json!({
        "model": model,
        "store": false,
        "stream": true,
        "instructions": instruction(language),
        "input": [{"role": "user", "content": text}],
    });
    Request {
        method: Method::Post,
        url: format!("{API}/responses"),
        headers: vec![
            ("Authorization".to_owned(), format!("Bearer {access}")),
            ("Accept".to_owned(), "text/event-stream".to_owned()),
        ],
        body: Some(RequestBody::Json(body.to_string())),
    }
}

/// 从模型目录里选第一个可见模型（TV `ChatGptSubtitleTranslation.readModel`）。
///
/// # Errors
/// 响应不是合法模型目录，或没有 `visibility == "list"` 的非空 `slug`。
pub fn parse_models(body: &str) -> Result<String, Error> {
    let value: Value =
        serde_json::from_str(body).map_err(|_| super::error("Invalid ChatGPT model catalog"))?;
    let models = value
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(|| super::error("Invalid ChatGPT model catalog"))?;
    for model in models {
        let slug = model.get("slug").and_then(Value::as_str).unwrap_or("");
        let visibility = model
            .get("visibility")
            .and_then(Value::as_str)
            .unwrap_or("");
        if visibility == "list" && !slug.is_empty() {
            return Ok(slug.to_owned());
        }
    }
    Err(super::error("No ChatGPT model available"))
}

/// 解析流式翻译的完整 SSE 响应（TV `ChatGptSubtitleTranslation.readStream`）。
///
/// 累加 `response.output_text.delta` 的增量，`response.completed` 时返回全文；
/// 失败/不完整事件与超长事件直接报错。
///
/// # Errors
/// 事件非法或超长、译文为空或超长、响应未完成，以及服务端限流/额度/套餐错误。
pub fn parse_stream(body: &str) -> Result<String, Error> {
    let mut text = String::new();
    let mut data = String::new();
    for line in body.lines() {
        if line.len() > MAX_EVENT_LENGTH {
            return Err(super::error("ChatGPT stream event is too large"));
        }
        if let Some(rest) = line.strip_prefix("data:") {
            if data.len() + line.len() > MAX_EVENT_LENGTH {
                return Err(super::error("ChatGPT stream event is too large"));
            }
            let value = rest.strip_prefix(' ').unwrap_or(rest);
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(value);
        } else if line.is_empty() && !data.is_empty() {
            if append_event(&mut text, &data)? {
                return Ok(text);
            }
            data.clear();
        }
    }
    Err(super::error("ChatGPT stream ended before completion"))
}

fn append_event(text: &mut String, data: &str) -> Result<bool, Error> {
    let event: Value =
        serde_json::from_str(data).map_err(|_| super::error("Invalid ChatGPT stream event"))?;
    let Value::Object(event) = event else {
        return Err(super::error("Invalid ChatGPT stream event"));
    };
    match string_field(&event, "type") {
        "response.output_text.delta" => {
            let delta = string_field(&event, "delta");
            if text.len() + delta.len() > MAX_EVENT_LENGTH {
                return Err(super::error("ChatGPT translation is too large"));
            }
            text.push_str(delta);
            Ok(false)
        }
        "response.completed" => {
            if text.trim().is_empty() {
                return Err(super::error("Empty ChatGPT translation"));
            }
            Ok(true)
        }
        "response.failed" => {
            let code = event
                .get("response")
                .and_then(|response| response.get("error"))
                .and_then(|error| error.get("code"))
                .and_then(Value::as_str)
                .unwrap_or("");
            Err(stream_error(code))
        }
        "response.incomplete" => Err(super::error("Incomplete ChatGPT translation")),
        "error" => Err(stream_error(string_field(&event, "code"))),
        _ => Ok(false),
    }
}

fn stream_error(code: &str) -> Error {
    match code {
        "subscription_sharing_usage_limit_exceeded" => super::error("ChatGPT usage limit exceeded"),
        "rate_limit_exceeded" => Error::RateLimited,
        "subscription_sharing_user_not_eligible"
        | "subscription_sharing_not_enabled"
        | "chatpass_v2_scope_not_authorized"
        | "chatpass_v2_invalid_authorization_context" => super::error("ChatGPT plan unavailable"),
        _ => super::error("ChatGPT stream failed"),
    }
}

/// 非流式响应的错误映射（TV `ChatGptSubtitleTranslation.body` + `serviceError`）。
///
/// 先看响应体 `error.code`，再看 HTTP 状态：401 由调用方先作废访问令牌并提示未连接。
#[must_use]
pub fn error_for(status: u16, body: &str) -> Error {
    let code = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| {
            value
                .get("error")
                .and_then(|error| error.get("code"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_default();
    match code.as_str() {
        "subscription_sharing_usage_limit_exceeded" => super::error("ChatGPT usage limit exceeded"),
        "rate_limit_exceeded" => Error::RateLimited,
        "subscription_sharing_user_not_eligible"
        | "subscription_sharing_not_enabled"
        | "chatpass_v2_scope_not_authorized"
        | "chatpass_v2_invalid_authorization_context" => super::error("ChatGPT plan unavailable"),
        _ => match status {
            403 => super::error("ChatGPT account is not available"),
            429 => Error::RateLimited,
            _ => super::error(format!("ChatGPT translation HTTP {status}")),
        },
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::collections::BTreeMap;

    use super::*;
    use rsa::RsaPrivateKey;
    use rsa::pkcs8::DecodePrivateKey;
    use rsa::traits::PublicKeyParts;
    use serde_json::json;

    const PRIVATE_PEM: &str = "\
-----BEGIN PRIVATE KEY-----
MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC/dD+bIrwbFl+T
XvUTlW5DM0BoeO2mvGAIFIult3FP+R4TSuCCcL0LH77AFlXZeCa08yys0Yi7hD+x
qbHx86TChJFGkXPklEuHB9dd6qc06lGsOCgen4a4zS5D37+hWrrrtvaOll11m8db
Lr04qeQ0ro3z5Lo0Xr+tSfPtaGY6oU1YuyY27Yv+nKszqnx62VtUycIM9yhWZd51
JlCnZwWRojhOomrCwQaUojwpuzVtuBjRZbAoft9pENR2DckSCvvwxVKJhVuZu1Xx
O5U4eE3huRTD1SSjs0uSeuQ7lTlwrnYEEWV6UtKmLlyrDboIEEvLvUaYWLMFZocq
mGpyytkvAgMBAAECggEAMo8lePeMS272IHn0KI7OxopTWQOOZvjaN2gNlN7D2sXD
7n5YmbniAn0Ip7t+Qmbbee+5/Y18GWEMXQOeTXH1MbVGlCc3Psb2xxsIAfJE49F5
bgyKc8PXFRiCPkRpW9gVAsiXhgIpfjR8ShUmvT8IV+086YqerdPTtJSSCUEHtjWL
d6K5iw5fYcIAmfygapSmHqc0i4j9LyL2H/CY+eusFuzbmQfJJDSFL8kQYo5wY8H7
k71m1JjWTuTbNy7Hcc0WJcJIxRgnrlF6mk07syTeGEGJV/w34QB413Obh6pIGLnn
F3QYCr1eewQHKtPST4MIBSykytmYZc0+TNp+HX9BYQKBgQDt1jM+xh8iJ27UdIOY
+cYTAEvNa5xGPKJAZWBgq/MVNFYu+wn5H6pzvbQE5mafgA15crfhsDEBzHSg7Fnx
WIBgm9qDWZfXSRmX+JCXv7K8Feps+O4iSN4qAQlPsRmLqPnff3jKDSD4YDsMfEBg
pNstR+Tzgt96mIxShXOrquqR8QKBgQDOE0ADhL8r59+KgqpOl9LxbKCUfPHZ+mdQ
Nt8sXn0QtH6wtgsbTEuj8vUEfRwCGOHhH4D+eBKJnRiJ673zb5M3XyWN3IiFviWv
a2jbPPmtWeqlswFmTJFyVPu8KfSLnHRZrKY5FDdwzX58Uspfvjc9yBlR3Ri7AB+1
2WQRqKj9HwKBgQCx+rBAkpxrv5yVileMW6XZREh1gcjhWrCEhhiYXzS6Mn8oCx6M
eiDhGh4j6JL1Wys6Lhni3yndUbYZUqWAER2IrjjYQGx7Y62uZwk1NfQ4AiJ6x9HU
gDkYr8vbAgm+1IWgtdCbSzXYCJNHpZe7esK14O45OD+qi4u+mTVVSsLc0QKBgAeJ
grTePRPBBlcNkmcPfIKiA3mK3Fmpo++2IhGAXzimMWALOHrGHpoff8CrRsP43wIZ
4eDsyVjJKyWYPrlRomPLEhePMlsZ6kzxM8OZBlTFziRDWNDCCivRWee27R/SGBtT
ijzaNXDlwzOO36IC1ghnci2hVY85YO+IxPU0YwHnAoGAOlDiaYQGWP9z1Vj3ahx8
wAodnxuzqsCBBbGTTPjmgSL5Qt94jZdhmO/vyWOMGdDVRP5YrZYRTtyQQJkMlFHp
jumkdi94w6N8ykXxtowRiszVYVUfIq1j3UYWS7dlvVm+L0+KuwfYYjQ0Ln7a2fkS
PNppWv2gq7T2dblMw6YuPP4=
-----END PRIVATE KEY-----
";

    fn private_key() -> RsaPrivateKey {
        RsaPrivateKey::from_pkcs8_pem(PRIVATE_PEM).unwrap()
    }

    fn jwks_for(key: &RsaPrivateKey, kid: &str) -> String {
        let public = RsaPublicKey::from(key);
        let n = URL_SAFE_NO_PAD.encode(public.n().to_bytes_be());
        let e = URL_SAFE_NO_PAD.encode(public.e().to_bytes_be());
        json!({"keys": [{"kid": kid, "kty": "RSA", "use": "sig", "n": n, "e": e}]}).to_string()
    }

    fn sign_jwt(key: &RsaPrivateKey, header: &Value, claims: &Value) -> String {
        let encode = |value: &Value| URL_SAFE_NO_PAD.encode(serde_json::to_vec(value).unwrap());
        let signing_input = format!("{}.{}", encode(header), encode(claims));
        let digest = Sha256::digest(signing_input.as_bytes());
        let signature = key.sign(Pkcs1v15Sign::new::<Sha256>(), &digest).unwrap();
        format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(signature))
    }

    #[test]
    fn challenge_matches_the_rfc7636_vector() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn authorize_url_matches_the_tv_flow() {
        let url = Url::parse(&authorize_url(
            "urn:uuid:host-1",
            None,
            false,
            "http://127.0.0.1:5000/auth/callback",
            "state-1",
            "nonce-1",
            "verifier-1",
        ))
        .unwrap();
        assert_eq!(
            format!(
                "{}://{}{}",
                url.scheme(),
                url.host_str().unwrap(),
                url.path()
            ),
            "https://auth.openai.com/api/accounts/authorize"
        );
        let params: BTreeMap<String, String> = url
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        assert_eq!(params["client_id"], NEW_CLIENT);
        assert_eq!(params["ext_agent_host_id"], "urn:uuid:host-1");
        assert_eq!(params["response_type"], "code");
        assert_eq!(
            params["redirect_uri"],
            "http://127.0.0.1:5000/auth/callback"
        );
        assert_eq!(
            params["scope"],
            format!("openid profile email offline_access resource.invoke {PLAN_SCOPE}")
        );
        assert_eq!(params["resource"], RESOURCE);
        assert_eq!(params["state"], "state-1");
        assert_eq!(params["nonce"], "nonce-1");
        assert_eq!(params["code_challenge_method"], "S256");
        assert_eq!(params["code_challenge"], challenge("verifier-1"));
        assert_eq!(params["agent_name_hint"], AGENT_NAME_HINT);
        assert!(!params.contains_key("prompt"));

        let reconnect = Url::parse(&authorize_url(
            "urn:uuid:host-1",
            Some("client-1"),
            true,
            "http://127.0.0.1:5000/auth/callback",
            "state-2",
            "nonce-2",
            "verifier-2",
        ))
        .unwrap();
        let params: BTreeMap<String, String> = reconnect
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        assert_eq!(params["client_id"], "client-1");
        assert_eq!(params["prompt"], "consent");
        assert!(!params.contains_key("agent_name_hint"));
    }

    #[test]
    fn callback_parsing_handles_code_denial_and_mismatch() {
        let redirect = "http://127.0.0.1:5000/auth/callback";
        let line = "GET /auth/callback?code=abc&state=s1&client_id=issued-1 HTTP/1.1";
        assert_eq!(
            parse_callback(line, redirect, "s1", None).unwrap(),
            Some(CallbackCode {
                code: "abc".to_owned(),
                client_id: "issued-1".to_owned(),
            })
        );
        let known = "GET /auth/callback?code=abc&state=s1 HTTP/1.1";
        assert_eq!(
            parse_callback(known, redirect, "s1", Some("known")).unwrap(),
            Some(CallbackCode {
                code: "abc".to_owned(),
                client_id: "known".to_owned(),
            })
        );
        let conflict = "GET /auth/callback?code=abc&state=s1&client_id=other HTTP/1.1";
        assert_eq!(
            parse_callback(conflict, redirect, "s1", Some("known")),
            Err(CallbackError::Invalid)
        );
        let empty_client = "GET /auth/callback?code=abc&state=s1&client_id= HTTP/1.1";
        assert_eq!(
            parse_callback(empty_client, redirect, "s1", Some("known")),
            Err(CallbackError::Invalid)
        );
        let dynamic =
            "GET /auth/callback?code=abc&state=s1&client_id=dynamic_agent_client HTTP/1.1";
        assert_eq!(
            parse_callback(dynamic, redirect, "s1", None),
            Err(CallbackError::Invalid)
        );
        let missing_client = "GET /auth/callback?code=abc&state=s1 HTTP/1.1";
        assert_eq!(
            parse_callback(missing_client, redirect, "s1", None),
            Err(CallbackError::Invalid)
        );
        let denied = "GET /auth/callback?error=access_denied&state=s1 HTTP/1.1";
        assert_eq!(
            parse_callback(denied, redirect, "s1", Some("known")),
            Err(CallbackError::Denied)
        );
        let mismatch = "GET /auth/callback?code=abc&state=other&client_id=issued-1 HTTP/1.1";
        assert_eq!(
            parse_callback(mismatch, redirect, "s1", None).unwrap(),
            None
        );
        let duplicated =
            "GET /auth/callback?code=abc&state=s1&state=s1&client_id=issued-1 HTTP/1.1";
        assert_eq!(
            parse_callback(duplicated, redirect, "s1", None).unwrap(),
            None
        );
        let favicon = "GET /favicon.ico HTTP/1.1";
        assert_eq!(parse_callback(favicon, redirect, "s1", None).unwrap(), None);
        let post = "POST /auth/callback?code=abc&state=s1&client_id=issued-1 HTTP/1.1";
        assert_eq!(parse_callback(post, redirect, "s1", None).unwrap(), None);
    }

    #[test]
    fn token_forms_and_responses_follow_the_tv_account_flow() {
        assert_eq!(
            code_form(
                "cid",
                "abc",
                "verifier",
                "http://127.0.0.1:5000/auth/callback"
            ),
            "grant_type=authorization_code&client_id=cid&resource=https%3A%2F%2Fapi.openai.com%2Fv1&code=abc&code_verifier=verifier&redirect_uri=http%3A%2F%2F127.0.0.1%3A5000%2Fauth%2Fcallback"
        );
        assert_eq!(
            refresh_form("cid", "refresh-1"),
            "grant_type=refresh_token&client_id=cid&resource=https%3A%2F%2Fapi.openai.com%2Fv1&refresh_token=refresh-1"
        );
        assert_eq!(
            revoke_form("cid", "refresh-1"),
            "client_id=cid&token=refresh-1&token_type_hint=refresh_token"
        );
        assert_eq!(
            oauth_url("token"),
            "https://auth.openai.com/api/accounts/oauth/token"
        );
        assert_eq!(jwks_url(), "https://auth.openai.com/.well-known/jwks.json");

        let body = json!({
            "scope": format!("openid {PLAN_SCOPE} offline_access"),
            "access_token": "access-1",
            "refresh_token": "refresh-1",
            "token_type": "Bearer",
            "expires_in": 3600,
        })
        .to_string();
        assert_eq!(
            parse_token_response(&body, "identity-1", 1_000).unwrap(),
            TokenGrant::Granted(Token {
                access: "access-1".to_owned(),
                refresh: "refresh-1".to_owned(),
                identity: "identity-1".to_owned(),
                expiry_ms: 3_601_000,
            })
        );

        let no_plan = json!({"scope": "openid offline_access"}).to_string();
        assert_eq!(
            parse_token_response(&no_plan, "identity-1", 0).unwrap(),
            TokenGrant::PermissionMissing
        );
        for (field, value) in [
            ("access_token", json!("")),
            ("refresh_token", json!("")),
            ("token_type", json!("MAC")),
            ("expires_in", json!(0)),
            ("expires_in", json!(MAX_EXPIRES_SECS + 1)),
            ("expires_in", json!("3600")),
        ] {
            let mut response: Value = serde_json::from_str(&body).unwrap();
            response[field] = value;
            assert_eq!(
                parse_token_response(&response.to_string(), "identity-1", 0),
                Err(AuthError::InvalidCredentials),
                "{field}"
            );
        }
        assert_eq!(
            id_token(r#"{"id_token":"id-1","access_token":"a"}"#).unwrap(),
            "id-1"
        );
        assert_eq!(id_token(r#"{"access_token":"a"}"#).unwrap(), "");
        assert_eq!(id_token("[]"), Err(AuthError::InvalidResponse));
        assert_eq!(
            parse_token_response("not json", "identity-1", 0),
            Err(AuthError::InvalidResponse)
        );
        assert_eq!(
            parse_token_response("[]", "identity-1", 0),
            Err(AuthError::InvalidResponse)
        );

        assert_eq!(
            oauth_error_code(r#"{"error":"invalid_grant"}"#),
            "invalid_grant"
        );
        assert_eq!(oauth_error_code("not json"), "");
        assert!(is_invalid_refresh("invalid_grant"));
        assert!(is_invalid_refresh("refresh_token_reused"));
        assert!(!is_invalid_refresh("server_error"));
        assert_eq!(
            AuthError::OAuth {
                status: 400,
                code: "invalid_grant".to_owned()
            }
            .to_string(),
            "ChatGPT authorization HTTP 400"
        );
    }

    #[test]
    fn verifies_id_tokens_against_the_jwks() {
        let key = private_key();
        let jwks = jwks_for(&key, "k1");
        let now_ms = 1_700_000_000_000_u64;
        let seconds = (now_ms / 1000) as i64;
        let header = json!({"alg": "RS256", "kid": "k1"});
        let claims = json!({
            "iss": ISSUER,
            "aud": "client-1",
            "nonce": "nonce-1",
            "sub": "user-1",
            "email": "user@example.com",
            "iat": seconds,
            "exp": seconds + 3600,
        });
        let token = sign_jwt(&key, &header, &claims);
        assert_eq!(
            verify_id_token(&token, &jwks, "client-1", "nonce-1", now_ms).unwrap(),
            Identity {
                subject: "user-1".to_owned(),
                email: "user@example.com".to_owned(),
            }
        );

        let wrong_nonce = verify_id_token(&token, &jwks, "client-1", "nonce-2", now_ms);
        assert_eq!(wrong_nonce, Err(AuthError::InvalidIdentity));
        assert_eq!(
            verify_id_token(&token, &jwks, "client-2", "nonce-1", now_ms),
            Err(AuthError::InvalidIdentity)
        );
        assert_eq!(
            verify_id_token(&token, &jwks, "client-1", "nonce-1", now_ms + 3_600_000),
            Err(AuthError::InvalidIdentity)
        );

        let mut tampered = token.clone();
        let last = tampered.pop().unwrap();
        tampered.push(if last == 'A' { 'B' } else { 'A' });
        assert_eq!(
            verify_id_token(&tampered, &jwks, "client-1", "nonce-1", now_ms),
            Err(AuthError::InvalidIdentity)
        );
        assert_eq!(
            verify_id_token("a.b", &jwks, "client-1", "nonce-1", now_ms),
            Err(AuthError::InvalidIdentity)
        );
        assert_eq!(
            verify_id_token(&token, "not json", "client-1", "nonce-1", now_ms),
            Err(AuthError::InvalidResponse)
        );
        let hs256 = sign_jwt(&key, &json!({"alg": "HS256", "kid": "k1"}), &claims);
        assert_eq!(
            verify_id_token(&hs256, &jwks, "client-1", "nonce-1", now_ms),
            Err(AuthError::InvalidIdentity)
        );
        let unknown_kid = sign_jwt(&key, &json!({"alg": "RS256", "kid": "k2"}), &claims);
        assert_eq!(
            verify_id_token(&unknown_kid, &jwks, "client-1", "nonce-1", now_ms),
            Err(AuthError::InvalidIdentity)
        );

        let fallback_name = json!({
            "iss": ISSUER,
            "aud": ["other", "client-1"],
            "azp": "client-1",
            "nonce": "nonce-1",
            "sub": "user-2",
            "name": "User Two",
            "iat": seconds,
            "exp": seconds + 3600,
            "nbf": seconds + 30,
        });
        let token = sign_jwt(&key, &header, &fallback_name);
        assert_eq!(
            verify_id_token(&token, &jwks, "client-1", "nonce-1", now_ms).unwrap(),
            Identity {
                subject: "user-2".to_owned(),
                email: "User Two".to_owned(),
            }
        );

        let multi_without_azp = json!({
            "iss": ISSUER,
            "aud": ["other", "client-1"],
            "nonce": "nonce-1",
            "sub": "user-3",
            "iat": seconds,
            "exp": seconds + 3600,
        });
        let token = sign_jwt(&key, &header, &multi_without_azp);
        assert_eq!(
            verify_id_token(&token, &jwks, "client-1", "nonce-1", now_ms),
            Err(AuthError::InvalidIdentity)
        );

        let future_iat = json!({
            "iss": ISSUER,
            "aud": "client-1",
            "nonce": "nonce-1",
            "sub": "user-1",
            "iat": seconds + 61,
            "exp": seconds + 3600,
        });
        let token = sign_jwt(&key, &header, &future_iat);
        assert_eq!(
            verify_id_token(&token, &jwks, "client-1", "nonce-1", now_ms),
            Err(AuthError::InvalidIdentity)
        );

        let future_nbf = json!({
            "iss": ISSUER,
            "aud": "client-1",
            "nonce": "nonce-1",
            "sub": "user-1",
            "iat": seconds,
            "exp": seconds + 3600,
            "nbf": seconds + 61,
        });
        let token = sign_jwt(&key, &header, &future_nbf);
        assert_eq!(
            verify_id_token(&token, &jwks, "client-1", "nonce-1", now_ms),
            Err(AuthError::InvalidIdentity)
        );

        let blank_subject = json!({
            "iss": ISSUER,
            "aud": "client-1",
            "nonce": "nonce-1",
            "sub": " ",
            "iat": seconds,
            "exp": seconds + 3600,
        });
        let token = sign_jwt(&key, &header, &blank_subject);
        assert_eq!(
            verify_id_token(&token, &jwks, "client-1", "nonce-1", now_ms),
            Err(AuthError::InvalidIdentity)
        );
    }
    #[test]
    fn builds_chatgpt_account_requests() {
        let models = models_request("access-1");
        assert_eq!(models.method, Method::Get);
        assert_eq!(models.url, "https://api.openai.com/v1/models");
        assert_eq!(
            models.headers,
            vec![("Authorization".to_owned(), "Bearer access-1".to_owned())]
        );
        assert_eq!(models.body, None);

        let request = translate_request("access-2", "gpt-5-codex", "hello", "zh-CN");
        assert_eq!(request.method, Method::Post);
        assert_eq!(request.url, "https://api.openai.com/v1/responses");
        assert_eq!(
            request.headers,
            vec![
                ("Authorization".to_owned(), "Bearer access-2".to_owned()),
                ("Accept".to_owned(), "text/event-stream".to_owned()),
            ]
        );
        let body: Value = serde_json::from_str(&request.body.unwrap().as_text()).unwrap();
        assert_eq!(body["model"], "gpt-5-codex");
        assert_eq!(body["store"], false);
        assert_eq!(body["stream"], true);
        assert_eq!(body["instructions"], instruction("zh-CN"));
        assert_eq!(body["input"], json!([{"role": "user", "content": "hello"}]));
    }

    #[test]
    fn parses_chatgpt_models_and_streams() {
        let catalog = json!({
            "models": [
                {"slug": "hidden", "visibility": "hidden"},
                {"slug": "", "visibility": "list"},
                {"slug": "gpt-5-codex", "visibility": "list"},
                {"slug": "later", "visibility": "list"},
            ]
        })
        .to_string();
        assert_eq!(parse_models(&catalog).unwrap(), "gpt-5-codex");
        assert_eq!(
            parse_models(r#"{"models":[{"slug":"x","visibility":"hidden"}]}"#)
                .unwrap_err()
                .to_string(),
            "No ChatGPT model available"
        );
        assert_eq!(
            parse_models("not json").unwrap_err().to_string(),
            "Invalid ChatGPT model catalog"
        );

        let stream = "data: {\"type\":\"response.output_text.delta\",\"delta\":\"你好\"}\n\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"，世界\"}\n\ndata: {\"type\":\"response.completed\"}\n\n";
        assert_eq!(parse_stream(stream).unwrap(), "你好，世界");

        let multiline = "data: {\"type\":\"response.output_text.delta\",\ndata: \"delta\":\"ok\"}\n\ndata:{\"type\":\"response.completed\"}\n\n";
        assert_eq!(parse_stream(multiline).unwrap(), "ok");

        let empty = "data: {\"type\":\"response.completed\"}\n\n";
        assert_eq!(
            parse_stream(empty).unwrap_err().to_string(),
            "Empty ChatGPT translation"
        );
        let truncated = "data: {\"type\":\"response.output_text.delta\",\"delta\":\"hi\"}\n\n";
        assert_eq!(
            parse_stream(truncated).unwrap_err().to_string(),
            "ChatGPT stream ended before completion"
        );
        let incomplete = "data: {\"type\":\"response.incomplete\"}\n\n";
        assert_eq!(
            parse_stream(incomplete).unwrap_err().to_string(),
            "Incomplete ChatGPT translation"
        );
        let invalid = "data: not json\n\n";
        assert_eq!(
            parse_stream(invalid).unwrap_err().to_string(),
            "Invalid ChatGPT stream event"
        );
        let failed = "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"subscription_sharing_usage_limit_exceeded\"}}}\n\n";
        assert_eq!(
            parse_stream(failed).unwrap_err().to_string(),
            "ChatGPT usage limit exceeded"
        );
        let limited = "data: {\"type\":\"error\",\"code\":\"rate_limit_exceeded\"}\n\n";
        assert_eq!(parse_stream(limited), Err(Error::RateLimited));
        let unavailable =
            "data: {\"type\":\"error\",\"code\":\"chatpass_v2_scope_not_authorized\"}\n\n";
        assert_eq!(
            parse_stream(unavailable).unwrap_err().to_string(),
            "ChatGPT plan unavailable"
        );
        let oversized = format!(
            "data: {{\"type\":\"response.output_text.delta\",\"delta\":\"{}\"}}\n\n",
            "a".repeat(MAX_EVENT_LENGTH + 1)
        );
        assert_eq!(
            parse_stream(&oversized).unwrap_err().to_string(),
            "ChatGPT stream event is too large"
        );
        let half = format!(
            "data: {{\"type\":\"response.output_text.delta\",\"delta\":\"{}\"}}\n\n",
            "a".repeat(MAX_EVENT_LENGTH / 2 + 1)
        );
        let too_long = format!("{half}{half}");
        assert_eq!(
            parse_stream(&too_long).unwrap_err().to_string(),
            "ChatGPT translation is too large"
        );

        assert_eq!(error_for(429, "{}"), Error::RateLimited);
        assert_eq!(
            error_for(403, "{}").to_string(),
            "ChatGPT account is not available"
        );
        assert_eq!(
            error_for(500, "{}").to_string(),
            "ChatGPT translation HTTP 500"
        );
        assert_eq!(
            error_for(
                400,
                r#"{"error":{"code":"chatpass_v2_invalid_authorization_context"}}"#
            )
            .to_string(),
            "ChatGPT plan unavailable"
        );
        assert_eq!(
            error_for(400, r#"{"error":{"code":"rate_limit_exceeded"}}"#),
            Error::RateLimited
        );
    }
    #[test]
    fn account_state_round_trips_and_builds_profiles() {
        let mut state = AccountState::new("urn:uuid:host-1");
        let token = Token {
            access: "access-1".to_owned(),
            refresh: "refresh-1".to_owned(),
            identity: "id-token".to_owned(),
            expiry_ms: 42,
        };
        state.registrations = vec![
            (
                "cid-1".to_owned(),
                Registration {
                    subject: "s1".to_owned(),
                    email: "a@example.com".to_owned(),
                    declined: false,
                    token: Some(token.clone()),
                },
            ),
            (
                "cid-2".to_owned(),
                Registration {
                    subject: "s2".to_owned(),
                    email: "a@example.com".to_owned(),
                    declined: true,
                    token: None,
                },
            ),
            (
                "cid-3".to_owned(),
                Registration {
                    subject: "s3".to_owned(),
                    email: String::new(),
                    declined: false,
                    token: None,
                },
            ),
        ];
        state.active_id = Some("cid-1".to_owned());

        let json = state.to_json();
        let value: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["hostId"], "urn:uuid:host-1");
        assert_eq!(value["activeId"], "cid-1");
        assert_eq!(value["registrations"]["cid-1"]["token"]["expiry"], 42);
        assert!(value["registrations"]["cid-2"].get("token").is_none());
        assert_eq!(AccountState::from_json(&json).unwrap(), state);

        let mut idle = state.clone();
        idle.active_id = None;
        let idle_json = idle.to_json();
        assert!(!idle_json.contains("activeId"));
        assert_eq!(AccountState::from_json(&idle_json).unwrap(), idle);

        let profiles = state.profiles();
        assert_eq!(
            profiles,
            vec![
                Profile {
                    client_id: "cid-1".to_owned(),
                    label: "a@example.com (cid-1)".to_owned(),
                },
                Profile {
                    client_id: "cid-2".to_owned(),
                    label: "a@example.com (cid-2)".to_owned(),
                },
                Profile {
                    client_id: "cid-3".to_owned(),
                    label: "ChatGPT".to_owned(),
                },
            ]
        );
        assert_eq!(state.active(), Some(("cid-1", &token)));

        for invalid in [
            "not json",
            "{}",
            r#"{"hostId":"h"}"#,
            r#"{"hostId":"h","registrations":[]}"#,
            r#"{"hostId":1,"registrations":{}}"#,
        ] {
            assert!(AccountState::from_json(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn account_state_enforces_sign_in_transitions() {
        let identity = Identity {
            subject: "user-1".to_owned(),
            email: "user@example.com".to_owned(),
        };
        let token = |access: &str| Token {
            access: access.to_owned(),
            refresh: "refresh-1".to_owned(),
            identity: "id-token".to_owned(),
            expiry_ms: 100,
        };
        let mut state = AccountState::new("urn:uuid:host-1");
        assert_eq!(state.begin(None), Ok(false));
        assert_eq!(state.begin(Some("cid-1")), Err(AuthError::NotConnected));

        state
            .complete_sign_in("cid-1", &identity, Some(token("access-1")))
            .unwrap();
        assert_eq!(state.begin(None), Err(AuthError::AccountActive));
        assert_eq!(
            state.complete_sign_in("cid-2", &identity, Some(token("access-2"))),
            Err(AuthError::SignInClosed)
        );
        assert_eq!(state.active_token("cid-1").unwrap().access, "access-1");
        assert_eq!(
            state.active_token("cid-2").unwrap_err(),
            AuthError::NotConnected
        );
        let other = Identity {
            subject: "user-2".to_owned(),
            ..identity.clone()
        };
        let mut fresh = AccountState::new("urn:uuid:host-1");
        assert_eq!(fresh.complete_sign_in("cid-1", &identity, None), Ok(()));
        assert_eq!(fresh.active(), None);
        assert_eq!(fresh.begin(Some("cid-1")), Ok(true));
        assert_eq!(
            fresh.complete_sign_in("cid-1", &other, Some(token("access-1"))),
            Err(AuthError::UnexpectedAccount)
        );
        fresh
            .complete_sign_in("cid-1", &identity, Some(token("access-1")))
            .unwrap();
        assert_eq!(fresh.begin(Some("cid-1")), Err(AuthError::AccountActive));

        state.expire_access_token("cid-1", "other-access").unwrap();
        assert_eq!(state.active_token("cid-1").unwrap().expiry_ms, 100);
        state.expire_access_token("cid-1", "access-1").unwrap();
        assert_eq!(state.active_token("cid-1").unwrap().expiry_ms, 0);
        assert_eq!(
            state.expire_access_token("cid-2", "access-1").unwrap_err(),
            AuthError::NotConnected
        );

        state.refreshed("cid-1", token("access-2"));
        assert_eq!(state.active_token("cid-1").unwrap().access, "access-2");
        let refresh = state.sign_out("cid-1").unwrap();
        assert_eq!(refresh, "refresh-1");
        assert_eq!(state.active(), None);
        assert_eq!(state.sign_out("cid-1"), Err(AuthError::NotConnected));
        assert!(!state.registrations[0].1.declined);

        state.sign_in_required("cid-1", true);
        assert!(state.registrations[0].1.declined);
        assert_eq!(state.begin(Some("cid-1")), Ok(true));
        assert_eq!(state.active(), None);
    }
}
