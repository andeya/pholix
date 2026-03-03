use regex::Regex;
use reqwest::Client;
use tracing::{debug, info, warn};

use crate::error::AppError;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                   (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

/// Check whether the URL belongs to Lanzou Cloud.
pub fn is_lanzou_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    host == "lanzou.com"
        || host.ends_with(".lanzou.com")
        || Regex::new(r"^(?:www\.)?lanzou[a-z]+\.com$")
            .map(|re| re.is_match(host))
            .unwrap_or(false)
}

// ── public entry ───────────────────────────────────────────────────

/// Download rule files reachable from a Lanzou URL.
/// Supports both `.json` and `.txt` (Legado often stores JSON in .txt).
/// Returns `Vec<(filename, file_text)>`.
pub async fn download_json_files(
    url: &str,
    password: Option<&str>,
) -> Result<Vec<(String, String)>, AppError> {
    let parsed = url::Url::parse(url)
        .map_err(|e| AppError::InvalidInput(format!("无效的URL: {}", e)))?;
    let base = format!(
        "{}://{}",
        parsed.scheme(),
        parsed.host_str().unwrap_or("www.lanzoux.com")
    );

    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::limited(10))
        .danger_accept_invalid_certs(true)
        .cookie_store(true)
        .gzip(true)
        .build()
        .map_err(|e| AppError::Network(e.to_string()))?;

    let path = parsed.path();
    if path.starts_with("/b") {
        download_folder(&client, &base, url, password).await
    } else {
        let r = download_one_file(&client, &base, url, password).await?;
        Ok(vec![r])
    }
}

// ── folder handling ────────────────────────────────────────────────

#[derive(Debug)]
struct FileEntry {
    name: String,
    id: String,
}

struct FolderParams {
    fid: String,
    uid: String,
    t: String,
    k: String,
}

async fn download_folder(
    client: &Client,
    base: &str,
    url: &str,
    pwd: Option<&str>,
) -> Result<Vec<(String, String)>, AppError> {
    let html = fetch_text(client, url, base).await?;
    let params = extract_folder_params(&html)?;

    let mut entries: Vec<FileEntry> = Vec::new();
    for pg in 1..=50 {
        let pg_str = pg.to_string();
        let form = [
            ("lx", "2"),
            ("fid", params.fid.as_str()),
            ("uid", params.uid.as_str()),
            ("pg", pg_str.as_str()),
            ("rep", "0"),
            ("t", params.t.as_str()),
            ("k", params.k.as_str()),
            ("up", "1"),
            ("pwd", pwd.unwrap_or("")),
        ];

        let ajax_url = format!("{}/filemoreajax.php?file={}", base, params.fid);
        debug!(ajax_url = %ajax_url, pg = pg, "Fetching folder page");

        let body: serde_json::Value = client
            .post(&ajax_url)
            .header("User-Agent", UA)
            .header("Referer", url)
            .form(&form)
            .send()
            .await
            .map_err(|e| AppError::Network(format!("获取文件列表失败: {}", e)))?
            .json()
            .await
            .map_err(|e| AppError::Parse(format!("解析文件列表失败: {}", e)))?;

        let zt = zt_value(&body);
        if zt != 1 {
            if entries.is_empty() {
                let inf = body
                    .get("info")
                    .or_else(|| body.get("inf"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if inf.contains("密码") || inf.contains("pwd") {
                    return Err(AppError::InvalidInput("该蓝奏云链接需要访问密码".into()));
                }
                return Err(AppError::Parse(format!(
                    "获取蓝奏云文件列表失败 (zt={}){}",
                    zt,
                    if inf.is_empty() {
                        String::new()
                    } else {
                        format!(": {}", inf)
                    }
                )));
            }
            break;
        }

        // Lanzou uses "text" for file array in folder responses
        let arr = body
            .get("text")
            .and_then(|v| v.as_array())
            .or_else(|| body.get("info").and_then(|v| v.as_array()));

        match arr {
            Some(arr) if !arr.is_empty() => {
                for item in arr {
                    let name = item
                        .get("name_all")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let id = item
                        .get("id")
                        .and_then(|v| {
                            v.as_str()
                                .map(String::from)
                                .or_else(|| v.as_i64().map(|n| n.to_string()))
                        })
                        .unwrap_or_default();
                    if !name.is_empty() && !id.is_empty() {
                        entries.push(FileEntry { name, id });
                    }
                }
            }
            _ => break,
        }
    }

    info!(total = entries.len(), "Lanzou folder listing done");

    let rule_files: Vec<_> = entries
        .into_iter()
        .filter(|f| {
            let lower = f.name.to_lowercase();
            lower.ends_with(".json") || lower.ends_with(".txt")
        })
        .collect();

    if rule_files.is_empty() {
        return Err(AppError::Parse(
            "蓝奏云文件夹中没有找到可导入的文件（.json / .txt）".into(),
        ));
    }

    info!(count = rule_files.len(), "Rule files to download");

    let mut results = Vec::new();
    for f in &rule_files {
        let file_url = format!("{}/{}", base, f.id);
        match download_one_file(client, base, &file_url, pwd).await {
            Ok(pair) => {
                debug!(name = %pair.0, "Downloaded");
                results.push(pair);
            }
            Err(e) => {
                warn!(name = %f.name, error = %e, "Skipping file");
            }
        }
    }

    if results.is_empty() {
        return Err(AppError::Network(
            "未能从蓝奏云成功下载任何文件".into(),
        ));
    }
    Ok(results)
}

fn extract_folder_params(html: &str) -> Result<FolderParams, AppError> {
    // fid: 'fid':1468477  or  'fid':'1468477'
    let fid = js_var(html, r"'fid'\s*:\s*'?(\d+)'?")
        .ok_or_else(|| AppError::Parse("无法从蓝奏云页面提取文件夹 ID (fid)".into()))?;

    // uid: 'uid':'786661'
    let uid = js_var(html, r"'uid'\s*:\s*'([^']+)'").unwrap_or_default();

    // t and k use variable indirection:
    //   var ib25nv = '1772566814';
    //   ...  't':ib25nv,
    let t = resolve_indirect_var(html, r"'t'\s*:\s*(\w+)");
    let k = resolve_indirect_var(html, r"'k'\s*:\s*(\w+)");

    debug!(fid = %fid, uid = %uid, t = %t, k = %k, "Extracted folder params");

    Ok(FolderParams { fid, uid, t, k })
}

/// Resolve a JS variable that uses indirection:
///   'key': varName   →  find `var varName = 'VALUE'`  →  return VALUE
/// Falls back to the raw capture if it looks like a literal string/number.
fn resolve_indirect_var(html: &str, ref_pattern: &str) -> String {
    let Some(var_name) = js_var(html, ref_pattern) else {
        return String::new();
    };

    // If the captured value is already a quoted string literal, return it
    if var_name.starts_with('\'') || var_name.starts_with('"') {
        return var_name
            .trim_matches('\'')
            .trim_matches('"')
            .to_string();
    }

    // Try to resolve: var <var_name> = '...'
    let resolve_pat = format!(r"var\s+{}\s*=\s*'([^']*)'", regex::escape(&var_name));
    js_var(html, &resolve_pat).unwrap_or(var_name)
}

// ── single-file handling ───────────────────────────────────────────

async fn download_one_file(
    client: &Client,
    base: &str,
    url: &str,
    pwd: Option<&str>,
) -> Result<(String, String), AppError> {
    let html = fetch_text(client, url, base).await?;
    let filename = extract_filename(&html).unwrap_or_else(|| "unknown.txt".into());

    let dl_url = if let Some(iframe_path) = iframe_src(&html) {
        resolve_via_iframe(client, base, &iframe_path).await?
    } else if let Some(p) = pwd.filter(|s| !s.is_empty()) {
        resolve_with_password(client, url, &html, p).await?
    } else {
        resolve_direct(client, base, &html).await.map_err(|_| {
            AppError::Parse(
                "无法解析蓝奏云下载链接。可能需要密码，或页面结构已变更".into(),
            )
        })?
    };

    let content = resolve_download(client, &dl_url).await?;

    Ok((filename, content))
}

fn extract_filename(html: &str) -> Option<String> {
    if let Some(cap) = Regex::new(r"<title>\s*(.+?)\s*[-–—]\s*蓝奏")
        .ok()?
        .captures(html)
    {
        return Some(cap[1].trim().to_string());
    }
    Regex::new(r#"class="(?:n_box_fn|md_title)"[^>]*>\s*([^<]+?)\s*<"#)
        .ok()?
        .captures(html)
        .map(|c| c[1].to_string())
}

fn iframe_src(html: &str) -> Option<String> {
    Regex::new(r#"<iframe[^>]+src="(/fn\?[^"]+)""#)
        .ok()?
        .captures(html)
        .map(|c| c[1].to_string())
}

async fn resolve_via_iframe(
    client: &Client,
    base: &str,
    iframe_path: &str,
) -> Result<String, AppError> {
    let url = format!("{}{}", base, iframe_path);
    let html = fetch_text(client, &url, base).await?;
    resolve_direct(client, base, &html).await
}

async fn resolve_direct(
    client: &Client,
    base: &str,
    html: &str,
) -> Result<String, AppError> {
    // wp_sign → used as 'sign' in POST
    let sign = js_var(html, r"var\s+wp_sign\s*=\s*'([^']+)'")
        .or_else(|| js_var(html, r"'sign'\s*:\s*'([^']+)'"))
        .ok_or_else(|| AppError::Parse("无法提取蓝奏云下载签名 (wp_sign)".into()))?;

    // ajaxdata → used as both 'websignkey' and 'signs'
    let ajaxdata = js_var(html, r"var\s+ajaxdata\s*=\s*'([^']+)'").unwrap_or_default();

    // file ID from the AJAX URL: url : '/ajaxm.php?file=XXXXX'
    // Require newline before `url` to skip the commented-out `//url` line
    let file_id = js_var(html, r"\n\s*url\s*:\s*'/ajaxm\.php\?file=(\d+)'").unwrap_or_default();

    let kdns = js_var(html, r"var\s+kdns\s*=\s*(\d+)").unwrap_or_else(|| "1".into());

    post_ajaxm(client, base, &sign, &ajaxdata, &file_id, &kdns, None).await
}

async fn resolve_with_password(
    client: &Client,
    referer: &str,
    html: &str,
    pwd: &str,
) -> Result<String, AppError> {
    let sign = js_var(html, r"var\s+wp_sign\s*=\s*'([^']+)'")
        .or_else(|| js_var(html, r"var\s+skdklds\s*=\s*'([^']+)'"))
        .or_else(|| js_var(html, r"'sign'\s*:\s*'([^']+)'"))
        .ok_or_else(|| AppError::Parse("无法提取蓝奏云签名（密码页）".into()))?;

    let ajaxdata = js_var(html, r"var\s+ajaxdata\s*=\s*'([^']+)'").unwrap_or_default();
    let file_id = js_var(html, r"\n\s*url\s*:\s*'/ajaxm\.php\?file=(\d+)'").unwrap_or_default();
    let kdns = js_var(html, r"var\s+kdns\s*=\s*(\d+)").unwrap_or_else(|| "1".into());

    post_ajaxm(client, referer, &sign, &ajaxdata, &file_id, &kdns, Some(pwd)).await
}

async fn post_ajaxm(
    client: &Client,
    referer: &str,
    sign: &str,
    ajaxdata: &str,
    file_id: &str,
    kd: &str,
    pwd: Option<&str>,
) -> Result<String, AppError> {
    let base = {
        let u = url::Url::parse(referer)
            .unwrap_or_else(|_| url::Url::parse("https://www.lanzoux.com").unwrap());
        format!(
            "{}://{}",
            u.scheme(),
            u.host_str().unwrap_or("www.lanzoux.com")
        )
    };

    let ajax_url = if file_id.is_empty() {
        format!("{}/ajaxm.php", base)
    } else {
        format!("{}/ajaxm.php?file={}", base, file_id)
    };

    let mut form: Vec<(&str, &str)> = vec![
        ("action", "downprocess"),
        ("sign", sign),
        ("signs", ajaxdata),
        ("websign", ""),
        ("websignkey", ajaxdata),
        ("kd", kd),
        ("ves", "1"),
    ];
    if let Some(p) = pwd {
        form.push(("p", p));
    }

    debug!(url = %ajax_url, sign_len = sign.len(), "POST ajaxm");

    let resp: serde_json::Value = client
        .post(&ajax_url)
        .header("User-Agent", UA)
        .header("Referer", referer)
        .form(&form)
        .send()
        .await
        .map_err(|e| AppError::Network(format!("请求下载地址失败: {}", e)))?
        .json()
        .await
        .map_err(|e| AppError::Parse(format!("解析下载地址失败: {}", e)))?;

    let zt = zt_value(&resp);
    if zt != 1 {
        let inf = resp
            .get("inf")
            .and_then(|v| v.as_str())
            .unwrap_or("未知错误");
        return Err(AppError::Network(format!("蓝奏云: {}", inf)));
    }

    let dom = resp.get("dom").and_then(|v| v.as_str()).unwrap_or("");
    let url_path = resp.get("url").and_then(|v| v.as_str()).unwrap_or("");
    if dom.is_empty() || url_path.is_empty() {
        return Err(AppError::Parse("蓝奏云返回的下载地址为空".into()));
    }

    // Download URL = dom + "/file/" + url
    Ok(format!("{}/file/{}", dom, url_path))
}

// ── download: resolve the CDN URL to the real file ─────────────────

const MOBILE_UA: &str = "Mozilla/5.0 (Linux; U; Android 4.0.4; es-mx; \
                          HTC_One_X Build/IMM76D) AppleWebKit/534.30 \
                          (KHTML, like Gecko) Version/4.0";

fn fake_ip() -> String {
    let prefixes = [218, 66, 60, 202, 204, 59, 61, 222, 221, 122, 211];
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    format!(
        "{}.{}.{}.{}",
        prefixes[(ts % prefixes.len() as u128) as usize],
        60 + (ts / 7 % 190) as u8,
        60 + (ts / 13 % 190) as u8,
        60 + (ts / 17 % 190) as u8,
    )
}

/// Resolve `dom/file/token` → actual file content.
///
/// Lanzou CDN anti-bot: desktop UA + plain GET → JS challenge page.
/// Workaround (from PHP reference implementations):
///   1. HEAD with mobile UA + X-Forwarded-For → follow redirects → final URL
///   2. GET the final URL to download the file
async fn resolve_download(_client: &Client, dl_url: &str) -> Result<String, AppError> {
    let xff = fake_ip();

    // Client that follows redirects (up to 10 hops)
    let follow = Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::limited(10))
        .danger_accept_invalid_certs(true)
        .gzip(true)
        .build()
        .map_err(|e| AppError::Network(e.to_string()))?;

    // ── Attempt 1: HEAD + mobile UA + follow redirects ──
    let head_resp = follow
        .head(dl_url)
        .header("User-Agent", MOBILE_UA)
        .header("Accept", "*/*")
        .header("Accept-Encoding", "gzip,deflate,sdch")
        .header("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8")
        .header("X-Forwarded-For", &xff)
        .send()
        .await
        .map_err(|e| AppError::Network(format!("HEAD 请求失败: {}", e)))?;

    let final_url = head_resp.url().to_string();
    debug!(final_url = %final_url, status = %head_resp.status(), "HEAD resolved");

    if final_url != dl_url && !final_url.contains("text/html") {
        debug!("HEAD redirected to a different URL, downloading");
        let text = follow
            .get(&final_url)
            .header("User-Agent", MOBILE_UA)
            .header("X-Forwarded-For", &xff)
            .send()
            .await
            .map_err(|e| AppError::Network(format!("下载文件失败: {}", e)))?
            .text()
            .await
            .map_err(|e| AppError::Network(format!("读取文件内容失败: {}", e)))?;
        if !text.trim_start().starts_with('<') {
            return Ok(text);
        }
        debug!("HEAD redirect target also returned HTML, trying GET approach");
    }

    // ── Attempt 2: GET with full browser headers + X-Forwarded-For ──
    let no_redir = Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .danger_accept_invalid_certs(true)
        .gzip(true)
        .build()
        .map_err(|e| AppError::Network(e.to_string()))?;

    let resp = no_redir
        .get(dl_url)
        .header("User-Agent", MOBILE_UA)
        .header(
            "Accept",
            "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,*/*;q=0.8",
        )
        .header("Accept-Encoding", "gzip, deflate")
        .header("Accept-Language", "zh-CN,zh;q=0.9")
        .header("Cache-Control", "no-cache")
        .header("Pragma", "no-cache")
        .header("Upgrade-Insecure-Requests", "1")
        .header("X-Forwarded-For", &xff)
        .send()
        .await
        .map_err(|e| AppError::Network(format!("GET 请求失败: {}", e)))?;

    let status = resp.status();
    debug!(status = %status, url = %dl_url, "GET no-redirect response");

    if status.is_redirection() {
        let loc = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        debug!(location = %loc, "Got 302 redirect");
        if !loc.is_empty() {
            return follow
                .get(&loc)
                .header("User-Agent", MOBILE_UA)
                .header("X-Forwarded-For", &xff)
                .send()
                .await
                .map_err(|e| AppError::Network(format!("下载文件失败: {}", e)))?
                .text()
                .await
                .map_err(|e| AppError::Network(format!("读取文件内容失败: {}", e)));
        }
    }

    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    if !ct.contains("text/html") {
        return resp
            .text()
            .await
            .map_err(|e| AppError::Network(format!("读取文件内容失败: {}", e)));
    }

    let body = resp
        .text()
        .await
        .map_err(|e| AppError::Network(format!("读取下载页失败: {}", e)))?;

    let snippet: String = body.chars().take(300).collect();
    warn!(snippet = %snippet, "CDN returned HTML challenge page");
    Err(AppError::Parse(
        "下载地址返回了 HTML 反爬页面（CDN 保护）".into(),
    ))
}

// ── helpers ────────────────────────────────────────────────────────

/// Extract first regex capture group from text.
fn js_var(html: &str, pattern: &str) -> Option<String> {
    Regex::new(pattern)
        .ok()?
        .captures(html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

/// Lanzou returns `zt` as either integer `1` or string `"1"`.
fn zt_value(v: &serde_json::Value) -> i64 {
    v.get("zt")
        .and_then(|z| {
            z.as_i64()
                .or_else(|| z.as_str().and_then(|s| s.parse::<i64>().ok()))
        })
        .unwrap_or(0)
}

async fn fetch_text(client: &Client, url: &str, referer: &str) -> Result<String, AppError> {
    client
        .get(url)
        .header("User-Agent", UA)
        .header("Referer", referer)
        .send()
        .await
        .map_err(|e| AppError::Network(format!("请求蓝奏云页面失败: {}", e)))?
        .text()
        .await
        .map_err(|e| AppError::Network(format!("读取蓝奏云页面失败: {}", e)))
}
