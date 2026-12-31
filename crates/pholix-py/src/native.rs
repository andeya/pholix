//! Python 生态垫片的原生能力：HTTP、HTML/CSS 与密码学。
//!
//! Python 层（`requests` / `bs4` / `pyquery` / `Crypto` / `cryptography`）只做对象模型，
//! 网络、解析和块加密都在 Rust 侧完成，避免在 RustPython 里重新实现一遍生态。

use std::cell::RefCell;

use rustpython_vm::pymodule;
use scraper::Html;

/// 缓存的 HTML 文档上限：超过后不保留（避免把超大页面常驻在内存里）。
const DOCUMENT_CACHE_MAX_BYTES: usize = 2 * 1024 * 1024;

thread_local! {
    /// 最近一次解析的 HTML 文档：bs4/pyquery 垫片常对同一份页面反复查询
    /// （`find`/`find_all`/`select`），源串相同就不必重跑 HTML 解析。
    static LAST_DOCUMENT: RefCell<Option<(String, Html)>> = const { RefCell::new(None) };
}

/// 用源串对应的解析文档执行 `run`；连续相同源串直接复用上次的解析结果。
fn with_document<T>(html: &str, run: impl FnOnce(&Html) -> T) -> T {
    if html.len() > DOCUMENT_CACHE_MAX_BYTES {
        return run(&Html::parse_document(html));
    }
    LAST_DOCUMENT.with(|slot| {
        let mut slot = slot.borrow_mut();
        if !slot
            .as_ref()
            .is_some_and(|(cached, _)| cached.as_str() == html)
        {
            *slot = Some((html.to_owned(), Html::parse_document(html)));
        }
        if let Some((_, document)) = &*slot {
            run(document)
        } else {
            run(&Html::parse_document(html))
        }
    })
}

pub(crate) use pholix_shim::module_def;

#[pymodule]
mod pholix_shim {
    use std::collections::BTreeMap;
    use std::sync::LazyLock;

    use aes::{Aes128, Aes192, Aes256};
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use cipher::block_padding::NoPadding;
    use cipher::{BlockDecryptMut, BlockEncryptMut, KeyInit, KeyIvInit};
    use des::{Des, TdesEde3};
    use md5::Md5;
    use pholix_net::http::{HttpClient, Request};
    use pholix_net::options::RequestOptions;
    use rand::RngCore;
    use rustpython_vm::PyResult;
    use rustpython_vm::VirtualMachine;
    use rustpython_vm::builtins::PyStrRef;
    use scraper::Selector;

    use super::with_document;
    use serde_json::{Map, Value};
    use sha1::Sha1;
    use sha2::{Digest as _, Sha256, Sha512};

    fn text_arg(value: &PyStrRef, vm: &VirtualMachine, name: &str) -> PyResult<String> {
        value
            .to_str()
            .map(str::to_owned)
            .ok_or_else(|| vm.new_value_error(format!("{name} 必须是合法 UTF-8 字符串")))
    }

    fn client() -> Result<&'static HttpClient, String> {
        static CLIENT: LazyLock<Result<HttpClient, String>> = LazyLock::new(|| {
            HttpClient::new(&pholix_net::http::ClientConfig::default())
                .map_err(|error| error.to_string())
        });
        CLIENT.as_ref().map_err(Clone::clone)
    }

    /// 执行一次 HTTP 请求并返回 JSON：`{status,url,headers,text,content}` 或 `{error}`。
    #[pyfunction]
    pub fn http_request(
        method: PyStrRef,
        url: PyStrRef,
        headers_json: PyStrRef,
        body: PyStrRef,
        timeout_ms: u64,
        vm: &VirtualMachine,
    ) -> PyResult<String> {
        let method = text_arg(&method, vm, "method")?;
        let url = text_arg(&url, vm, "url")?;
        let headers = text_arg(&headers_json, vm, "headers")?;
        let body = text_arg(&body, vm, "body")?;
        let headers: BTreeMap<String, String> = if headers.trim().is_empty() {
            BTreeMap::new()
        } else {
            serde_json::from_str(&headers)
                .map_err(|error| vm.new_value_error(format!("headers 必须是 JSON 对象：{error}")))?
        };
        let mut request = Request::new(url);
        request.options = RequestOptions {
            method: method.trim().to_ascii_uppercase(),
            headers,
            body: (!body.is_empty()).then_some(body),
            timeout_ms: timeout_ms.clamp(100, 120_000),
            redirect: true,
            cookie: false,
        };
        let client = client().map_err(|error| vm.new_runtime_error(error))?;
        let response = match client.execute(&request) {
            Ok(response) => response,
            Err(error) => {
                return Ok(serde_json::json!({ "error": error.to_string() }).to_string());
            }
        };
        let headers: Map<String, Value> = response
            .headers
            .iter()
            .map(|(name, values)| (name.clone(), Value::String(values.join(", "))))
            .collect();
        Ok(serde_json::json!({
            "status": response.status,
            "url": response.url,
            "headers": headers,
            "text": response.text(),
            "content": STANDARD.encode(&response.body),
        })
        .to_string())
    }

    /// 按 CSS 选择器返回所有命中节点的 JSON 数组。
    #[pyfunction]
    pub fn html_select(
        html: PyStrRef,
        selector: PyStrRef,
        vm: &VirtualMachine,
    ) -> PyResult<String> {
        let html = text_arg(&html, vm, "html")?;
        let selector = text_arg(&selector, vm, "selector")?;
        let selector = Selector::parse(selector.trim())
            .map_err(|error| vm.new_value_error(format!("无效 CSS 选择器：{error:?}")))?;
        let nodes: Vec<Value> = with_document(&html, |document| {
            document
                .select(&selector)
                .take(2000)
                .map(node_json)
                .collect()
        });
        Ok(Value::Array(nodes).to_string())
    }

    /// 按标签与属性条件查找节点（BeautifulSoup `find_all` 的后端）。
    #[pyfunction]
    pub fn html_find_all(
        html: PyStrRef,
        tag: PyStrRef,
        attrs_json: PyStrRef,
        vm: &VirtualMachine,
    ) -> PyResult<String> {
        let html = text_arg(&html, vm, "html")?;
        let tag = text_arg(&tag, vm, "tag")?;
        let attrs = text_arg(&attrs_json, vm, "attrs")?;
        let attrs: Map<String, Value> = if attrs.trim().is_empty() {
            Map::new()
        } else {
            serde_json::from_str(&attrs)
                .map_err(|error| vm.new_value_error(format!("attrs 必须是 JSON 对象：{error}")))?
        };
        let selector = build_selector(tag.trim(), &attrs);
        let selector = Selector::parse(&selector)
            .map_err(|error| vm.new_value_error(format!("无效查找条件：{error:?}")))?;
        let nodes: Vec<Value> = with_document(&html, |document| {
            document
                .select(&selector)
                .take(2000)
                .map(node_json)
                .collect()
        });
        Ok(Value::Array(nodes).to_string())
    }

    fn node_json(node: scraper::ElementRef<'_>) -> Value {
        let attrs: Map<String, Value> = node
            .value()
            .attrs()
            .map(|(name, value)| (name.to_owned(), Value::String(value.to_owned())))
            .collect();
        serde_json::json!({
            "tag": node.value().name(),
            "attrs": attrs,
            "text": node.text().collect::<String>(),
            "html": node.html(),
        })
    }

    fn build_selector(tag: &str, attrs: &Map<String, Value>) -> String {
        let mut selector = if tag.is_empty() || tag == "None" {
            "*".to_owned()
        } else {
            tag.to_owned()
        };
        for (name, value) in attrs {
            let attr = if name == "class_" { "class" } else { name };
            match value {
                Value::Bool(true) => {
                    selector.push_str(&format!("[{attr}]"));
                }
                Value::String(text) if attr == "class" => {
                    selector.push_str(&format!("[class~=\"{}\"]", css_escape(text)));
                }
                Value::String(text) => {
                    selector.push_str(&format!("[{attr}=\"{}\"]", css_escape(text)));
                }
                other => {
                    selector.push_str(&format!(
                        "[{attr}=\"{}\"]",
                        css_escape(other.to_string().trim_matches('"'))
                    ));
                }
            }
        }
        selector
    }

    fn css_escape(text: &str) -> String {
        text.replace('\\', "\\\\").replace('"', "\\\"")
    }

    /// 块加密：`{ok: base64}` 或 `{err}`；语义对齐 PyCryptodome（不自动补 padding）。
    #[pyfunction]
    pub fn crypto_crypt(
        algorithm: PyStrRef,
        mode: u64,
        encrypt: bool,
        data_b64: PyStrRef,
        key_b64: PyStrRef,
        iv_b64: PyStrRef,
        vm: &VirtualMachine,
    ) -> PyResult<String> {
        let algorithm = text_arg(&algorithm, vm, "algorithm")?;
        let data = decode(&text_arg(&data_b64, vm, "data")?, vm, "data")?;
        let key = decode(&text_arg(&key_b64, vm, "key")?, vm, "key")?;
        let iv_text = text_arg(&iv_b64, vm, "iv")?;
        let iv = if iv_text.is_empty() {
            None
        } else {
            Some(decode(&iv_text, vm, "iv")?)
        };
        let result = match algorithm.to_ascii_lowercase().as_str() {
            "aes" | "aes128" | "aes192" | "aes256" => {
                aes_crypt(mode, encrypt, &data, &key, iv.as_deref())
            }
            "des" => des_crypt(mode, encrypt, &data, &key, iv.as_deref()),
            "des3" | "tripledes" => des3_crypt(mode, encrypt, &data, &key, iv.as_deref()),
            other => Err(format!("不支持的加密算法：{other}")),
        };
        Ok(match result {
            Ok(bytes) => serde_json::json!({ "ok": STANDARD.encode(bytes) }).to_string(),
            Err(error) => serde_json::json!({ "err": error }).to_string(),
        })
    }

    fn decode(text: &str, vm: &VirtualMachine, name: &str) -> PyResult<Vec<u8>> {
        STANDARD
            .decode(text.trim())
            .map_err(|error| vm.new_value_error(format!("{name} 不是合法 base64：{error}")))
    }

    fn aes_crypt(
        mode: u64,
        encrypt: bool,
        data: &[u8],
        key: &[u8],
        iv: Option<&[u8]>,
    ) -> Result<Vec<u8>, String> {
        match key.len() {
            16 => block_crypt::<Aes128>(mode, encrypt, data, key, iv, 16),
            24 => block_crypt::<Aes192>(mode, encrypt, data, key, iv, 16),
            32 => block_crypt::<Aes256>(mode, encrypt, data, key, iv, 16),
            other => Err(format!("AES 密钥长度必须是 16/24/32 字节，实际 {other}")),
        }
    }

    fn des_crypt(
        mode: u64,
        encrypt: bool,
        data: &[u8],
        key: &[u8],
        iv: Option<&[u8]>,
    ) -> Result<Vec<u8>, String> {
        if key.len() != 8 {
            return Err(format!("DES 密钥长度必须是 8 字节，实际 {}", key.len()));
        }
        block_crypt::<Des>(mode, encrypt, data, key, iv, 8)
    }

    fn des3_crypt(
        mode: u64,
        encrypt: bool,
        data: &[u8],
        key: &[u8],
        iv: Option<&[u8]>,
    ) -> Result<Vec<u8>, String> {
        if !matches!(key.len(), 16 | 24) {
            return Err(format!(
                "DES3 密钥长度必须是 16/24 字节，实际 {}",
                key.len()
            ));
        }
        block_crypt::<TdesEde3>(mode, encrypt, data, key, iv, 8)
    }

    fn block_crypt<C>(
        mode: u64,
        encrypt: bool,
        data: &[u8],
        key: &[u8],
        iv: Option<&[u8]>,
        block: usize,
    ) -> Result<Vec<u8>, String>
    where
        C: BlockEncryptMut + BlockDecryptMut + KeyInit + Clone + cipher::BlockCipher,
    {
        if !data.len().is_multiple_of(block) {
            return Err(format!("密文/明文长度必须是 {block} 的倍数"));
        }
        match mode {
            1 => {
                if encrypt {
                    let cipher = ecb::Encryptor::<C>::new_from_slice(key)
                        .map_err(|_| "密钥长度不合法".to_owned())?;
                    Ok(cipher.encrypt_padded_vec_mut::<NoPadding>(data))
                } else {
                    let cipher = ecb::Decryptor::<C>::new_from_slice(key)
                        .map_err(|_| "密钥长度不合法".to_owned())?;
                    cipher
                        .decrypt_padded_vec_mut::<NoPadding>(data)
                        .map_err(|_| "解密失败".to_owned())
                }
            }
            2 => {
                let iv = iv.ok_or_else(|| "CBC 需要 iv".to_owned())?;
                if iv.len() != block {
                    return Err(format!("iv 长度必须是 {block} 字节"));
                }
                if encrypt {
                    let cipher = cbc::Encryptor::<C>::new_from_slices(key, iv)
                        .map_err(|_| "密钥/iv 长度不合法".to_owned())?;
                    Ok(cipher.encrypt_padded_vec_mut::<NoPadding>(data))
                } else {
                    let cipher = cbc::Decryptor::<C>::new_from_slices(key, iv)
                        .map_err(|_| "密钥/iv 长度不合法".to_owned())?;
                    cipher
                        .decrypt_padded_vec_mut::<NoPadding>(data)
                        .map_err(|_| "解密失败".to_owned())
                }
            }
            other => Err(format!("不支持的加密模式：{other}（支持 ECB=1/CBC=2）")),
        }
    }

    /// 摘要（md5/sha1/sha256/sha512）的十六进制结果；输入是 base64。
    #[pyfunction]
    pub fn digest(
        algorithm: PyStrRef,
        data_b64: PyStrRef,
        vm: &VirtualMachine,
    ) -> PyResult<String> {
        let algorithm = text_arg(&algorithm, vm, "algorithm")?;
        let data = decode(&text_arg(&data_b64, vm, "data")?, vm, "data")?;
        let bytes = match algorithm.to_ascii_lowercase().as_str() {
            "md5" => {
                let mut hasher = Md5::new();
                hasher.update(&data);
                hex(&hasher.finalize())
            }
            "sha1" => {
                let mut hasher = Sha1::new();
                hasher.update(&data);
                hex(&hasher.finalize())
            }
            "sha256" => {
                let mut hasher = Sha256::new();
                hasher.update(&data);
                hex(&hasher.finalize())
            }
            "sha512" => {
                let mut hasher = Sha512::new();
                hasher.update(&data);
                hex(&hasher.finalize())
            }
            other => return Err(vm.new_value_error(format!("不支持的摘要算法：{other}"))),
        };
        Ok(bytes)
    }

    /// 安全随机字节（base64）；长度上限 4096。
    #[pyfunction]
    pub fn random_bytes(length: u64, vm: &VirtualMachine) -> PyResult<String> {
        let length = usize::try_from(length).unwrap_or(usize::MAX);
        if length > 4096 {
            return Err(vm.new_value_error("随机字节长度上限为 4096".to_owned()));
        }
        let mut bytes = vec![0_u8; length];
        rand::thread_rng().fill_bytes(&mut bytes);
        Ok(STANDARD.encode(bytes))
    }

    fn hex(bytes: &[u8]) -> String {
        use std::fmt::Write as _;
        let mut out = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            let _ = write!(out, "{byte:02x}");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use scraper::Selector;

    #[test]
    fn document_cache_reuses_identical_source_and_refreshes_on_change() {
        let selector = Selector::parse(".item").unwrap();
        let text = |html: &str| -> String {
            with_document(html, |document| {
                document
                    .select(&selector)
                    .next()
                    .map(|node| node.text().collect::<String>())
                    .unwrap_or_default()
            })
        };
        assert_eq!(text(r#"<li class="item">旧</li>"#), "旧");
        assert_eq!(text(r#"<li class="item">旧</li>"#), "旧");
        // 同长度但内容不同的页面不能误用缓存。
        assert_eq!(text(r#"<li class="item">新</li>"#), "新");
    }
}
