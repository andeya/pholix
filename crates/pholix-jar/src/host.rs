//! CatVod（CatVod）宿主原生表。
//!
//! 插件 JAR 只带自己的类，`com.github.catvod.*`、`android.*` 由宿主提供。这里用
//! dexvm 的宿主原生函数补齐最小可用面：`Spider` 基类默认实现、`SpiderDebug`、
//! `OkHttp`（接 `pholix-net`）、`android.util.Base64`、`android.text.TextUtils`、
//! `android.util.Log` 与 `android.content.Context`。

use std::collections::BTreeMap;
use std::sync::OnceLock;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use dexvm::vm::object::{ArrayData, Native};
use dexvm::vm::value::JValue;
use dexvm::vm::{NatErr, NativeEntry, Vm};
use pholix_net::http::{ClientConfig, HttpClient, Request};
use pholix_net::options::RequestOptions;

const IO_EXCEPTION: &str = "Ljava/io/IOException;";
const ILLEGAL_ARGUMENT: &str = "Ljava/lang/IllegalArgumentException;";

/// `Spider` 基类与宿主类的方法表；`Context` 用 dexvm 的默认 shim 构造。
pub static HOST_NATIVES: &[NativeEntry] = &[
    // com.github.catvod.crawler.Spider：基类默认实现，插件只覆盖需要的方法。
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "<init>",
        "()V",
        true,
        null,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "init",
        "()V",
        true,
        null,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "init",
        "(Ljava/lang/String;)V",
        true,
        null,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "init",
        "(Landroid/content/Context;Ljava/lang/String;)V",
        true,
        null,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "homeContent",
        "(Z)Ljava/lang/String;",
        true,
        empty_text,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "homeVideoContent",
        "()Ljava/lang/String;",
        true,
        empty_text,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "categoryContent",
        "(Ljava/lang/String;Ljava/lang/String;ZLjava/util/HashMap;)Ljava/lang/String;",
        true,
        empty_text,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "detailContent",
        "(Ljava/util/List;)Ljava/lang/String;",
        true,
        empty_text,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "searchContent",
        "(Ljava/lang/String;ZLjava/lang/String;)Ljava/lang/String;",
        true,
        empty_text,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "playerContent",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/util/List;)Ljava/lang/String;",
        true,
        empty_player,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "liveContent",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        empty_text,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "action",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        empty_text,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "proxy",
        "(Ljava/util/HashMap;)Ljava/lang/String;",
        true,
        empty_text,
    ),
    // com.github.catvod.crawler.SpiderDebug：日志空操作，避免插件打日志失败。
    entry(
        "Lcom/github/catvod/crawler/SpiderDebug;",
        "log",
        "(Ljava/lang/String;)V",
        false,
        null,
    ),
    entry(
        "Lcom/github/catvod/crawler/SpiderDebug;",
        "log",
        "(Ljava/lang/String;Ljava/lang/String;)V",
        false,
        null,
    ),
    entry(
        "Lcom/github/catvod/crawler/SpiderDebug;",
        "log",
        "(Ljava/lang/String;Ljava/lang/Throwable;)V",
        false,
        null,
    ),
    // com.github.catvod.net.OkHttp：静态文本请求，走 pholix-net。
    entry(
        "Lcom/github/catvod/net/OkHttp;",
        "string",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        okhttp_get,
    ),
    entry(
        "Lcom/github/catvod/net/OkHttp;",
        "string",
        "(Ljava/lang/String;Ljava/util/Map;)Ljava/lang/String;",
        false,
        okhttp_get,
    ),
    entry(
        "Lcom/github/catvod/net/OkHttp;",
        "post",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        false,
        okhttp_post,
    ),
    entry(
        "Lcom/github/catvod/net/OkHttp;",
        "post",
        "(Ljava/lang/String;Ljava/util/Map;Ljava/lang/String;)Ljava/lang/String;",
        false,
        okhttp_post,
    ),
    // android.util.Base64。
    entry(
        "Landroid/util/Base64;",
        "encodeToString",
        "([BI)Ljava/lang/String;",
        false,
        base64_encode_to_string,
    ),
    entry(
        "Landroid/util/Base64;",
        "encode",
        "([BI)[B",
        false,
        base64_encode,
    ),
    entry(
        "Landroid/util/Base64;",
        "decode",
        "(Ljava/lang/String;I)[B",
        false,
        base64_decode_text,
    ),
    entry(
        "Landroid/util/Base64;",
        "decode",
        "([BI)[B",
        false,
        base64_decode_bytes,
    ),
    // android.text.TextUtils。
    entry(
        "Landroid/text/TextUtils;",
        "isEmpty",
        "(Ljava/lang/CharSequence;)Z",
        false,
        text_is_empty,
    ),
    entry(
        "Landroid/text/TextUtils;",
        "equals",
        "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Z",
        false,
        text_equals,
    ),
    entry(
        "Landroid/text/TextUtils;",
        "join",
        "(Ljava/lang/CharSequence;Ljava/lang/Iterable;)Ljava/lang/String;",
        false,
        text_join,
    ),
    // android.util.Log：日志空操作，返回 0 字节数。
    entry(
        "Landroid/util/Log;",
        "v",
        "(Ljava/lang/String;Ljava/lang/String;)I",
        false,
        zero,
    ),
    entry(
        "Landroid/util/Log;",
        "d",
        "(Ljava/lang/String;Ljava/lang/String;)I",
        false,
        zero,
    ),
    entry(
        "Landroid/util/Log;",
        "i",
        "(Ljava/lang/String;Ljava/lang/String;)I",
        false,
        zero,
    ),
    entry(
        "Landroid/util/Log;",
        "w",
        "(Ljava/lang/String;Ljava/lang/String;)I",
        false,
        zero,
    ),
    entry(
        "Landroid/util/Log;",
        "e",
        "(Ljava/lang/String;Ljava/lang/String;)I",
        false,
        zero,
    ),
    entry(
        "Landroid/util/Log;",
        "e",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/Throwable;)I",
        false,
        zero,
    ),
    // android.content.Context：插件 init(Context, String) 只拿到一个可用的占位对象。
    entry(
        "Landroid/content/Context;",
        "getApplicationContext",
        "()Landroid/content/Context;",
        true,
        return_self,
    ),
    entry(
        "Landroid/content/Context;",
        "getPackageName",
        "()Ljava/lang/String;",
        true,
        package_name,
    ),
];

const fn entry(
    class: &'static str,
    name: &'static str,
    sig: &'static str,
    instance: bool,
    f: fn(&mut Vm, &[JValue]) -> Result<JValue, NatErr>,
) -> NativeEntry {
    NativeEntry {
        class,
        name,
        sig,
        instance,
        f,
    }
}

fn null(_vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(JValue::Null)
}

fn zero(_vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(JValue::Int(0))
}

fn empty_text(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(vm.alloc_string(""))
}

fn empty_player(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(vm.alloc_string("{}"))
}

fn return_self(_vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(args.first().copied().unwrap_or(JValue::Null))
}

fn package_name(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(vm.alloc_string("dev.pholix.app"))
}

fn text_arg(vm: &Vm, args: &[JValue], index: usize) -> String {
    args.get(index)
        .and_then(|value| vm.str_of_jvalue(*value))
        .unwrap_or_default()
}

fn text_is_empty(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(JValue::Int(i32::from(text_arg(vm, args, 0).is_empty())))
}

fn text_equals(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let left = args.first().and_then(|value| vm.str_of_jvalue(*value));
    let right = args.get(1).and_then(|value| vm.str_of_jvalue(*value));
    Ok(JValue::Int(i32::from(left == right)))
}

fn text_join(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let separator = text_arg(vm, args, 0);
    let parts: Vec<String> = args
        .get(1)
        .and_then(|value| match vm.payload_of(*value) {
            Some(Native::List(items)) => Some(
                items
                    .iter()
                    .filter_map(|item| vm.str_of_jvalue(*item))
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_default();
    Ok(vm.alloc_string(&parts.join(&separator)))
}

fn flags_arg(args: &[JValue], index: usize) -> i32 {
    match args.get(index) {
        Some(JValue::Int(flags)) => *flags,
        _ => 0,
    }
}

const FLAG_NO_PADDING: i32 = 1;
const FLAG_URL_SAFE: i32 = 8;

fn base64_encode_to_string(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let bytes = args
        .first()
        .and_then(|value| vm.object_bytes(*value))
        .unwrap_or_default();
    let text = encode_base64(&bytes, flags_arg(args, 1));
    Ok(vm.alloc_string(&text))
}

fn base64_encode(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let bytes = args
        .first()
        .and_then(|value| vm.object_bytes(*value))
        .unwrap_or_default();
    let encoded = encode_base64(&bytes, flags_arg(args, 1));
    byte_array(vm, encoded.as_bytes())
}

fn base64_decode_text(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 0);
    let decoded = decode_base64(&text, flags_arg(args, 1))
        .map_err(|message| NatErr::Throw(vm.throwable_of(ILLEGAL_ARGUMENT, message)))?;
    byte_array(vm, &decoded)
}

fn base64_decode_bytes(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let bytes = args
        .first()
        .and_then(|value| vm.object_bytes(*value))
        .unwrap_or_default();
    let decoded = decode_base64(&String::from_utf8_lossy(&bytes), flags_arg(args, 1))
        .map_err(|message| NatErr::Throw(vm.throwable_of(ILLEGAL_ARGUMENT, message)))?;
    byte_array(vm, &decoded)
}

/// Android `Base64` 标志位：只区分 NO_PADDING 与 URL_SAFE；换行标志忽略。
fn encode_base64(bytes: &[u8], flags: i32) -> String {
    let no_padding = flags & FLAG_NO_PADDING != 0;
    let url_safe = flags & FLAG_URL_SAFE != 0;
    match (url_safe, no_padding) {
        (false, false) => STANDARD.encode(bytes),
        (false, true) => STANDARD_NO_PAD.encode(bytes),
        (true, false) => URL_SAFE.encode(bytes),
        (true, true) => URL_SAFE_NO_PAD.encode(bytes),
    }
}

fn decode_base64(text: &str, flags: i32) -> Result<Vec<u8>, String> {
    let trimmed = text.trim();
    let url_safe = flags & FLAG_URL_SAFE != 0;
    let no_padding = flags & FLAG_NO_PADDING != 0;
    let result = match (url_safe, no_padding) {
        (false, false) => STANDARD.decode(trimmed),
        (false, true) => STANDARD_NO_PAD.decode(trimmed),
        (true, false) => URL_SAFE.decode(trimmed),
        (true, true) => URL_SAFE_NO_PAD.decode(trimmed),
    };
    result.map_err(|error| format!("base64 decode failed: {error}"))
}

fn byte_array(vm: &mut Vm, bytes: &[u8]) -> Result<JValue, NatErr> {
    let data = ArrayData::Byte(bytes.iter().map(|&byte| byte as i8).collect());
    vm.alloc_native("[B", Native::Array(data))
        .map_err(NatErr::Fatal)
}

fn jvalue_text(vm: &Vm, value: JValue) -> Option<String> {
    match value {
        JValue::Null => None,
        JValue::Int(number) => Some(number.to_string()),
        JValue::Long(number) => Some(number.to_string()),
        JValue::Float(number) => Some(number.to_string()),
        JValue::Double(number) => Some(number.to_string()),
        JValue::Obj(_) => vm.str_of_jvalue(value),
    }
}

fn string_map(vm: &Vm, value: JValue) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(Native::Map(entries)) = vm.payload_of(value) {
        for (key, item) in entries {
            if let (Some(key), Some(item)) = (jvalue_text(vm, key), jvalue_text(vm, item)) {
                out.insert(key, item);
            }
        }
    }
    out
}

fn http_client() -> Result<&'static HttpClient, String> {
    static CLIENT: OnceLock<Result<HttpClient, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            HttpClient::new(&ClientConfig::default()).map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn send_text(
    method: &str,
    url: &str,
    headers: BTreeMap<String, String>,
    body: Option<String>,
) -> Result<String, String> {
    let client = http_client()?;
    let options = RequestOptions {
        method: method.to_owned(),
        headers,
        body,
        cookie: true,
        ..RequestOptions::default()
    };
    client
        .execute(&Request {
            url: url.to_owned(),
            options,
        })
        .map(|response| response.text())
        .map_err(|error| error.to_string())
}

fn okhttp_get(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let url = text_arg(vm, args, 0);
    let headers = args
        .get(1)
        .map_or_else(BTreeMap::new, |value| string_map(vm, *value));
    match send_text("GET", &url, headers, None) {
        Ok(text) => Ok(vm.alloc_string(&text)),
        Err(message) => Err(NatErr::Throw(vm.throwable_of(IO_EXCEPTION, message))),
    }
}

fn okhttp_post(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let url = text_arg(vm, args, 0);
    let (headers, body) = if args.len() >= 3 {
        (string_map(vm, args[1]), text_arg(vm, args, 2))
    } else {
        (BTreeMap::new(), text_arg(vm, args, 1))
    };
    match send_text("POST", &url, headers, Some(body)) {
        Ok(text) => Ok(vm.alloc_string(&text)),
        Err(message) => Err(NatErr::Throw(vm.throwable_of(IO_EXCEPTION, message))),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn base64_flags_match_android_semantics() {
        assert_eq!(encode_base64(b"hi", 2), "aGk=");
        assert_eq!(encode_base64(b"hi", FLAG_NO_PADDING), "aGk");
        assert_eq!(encode_base64(b"\xff\xfe", FLAG_URL_SAFE), "__4=");
        assert_eq!(decode_base64("aGk=", 2).unwrap(), b"hi");
        assert_eq!(decode_base64("aGk", FLAG_NO_PADDING).unwrap(), b"hi");
        assert!(decode_base64("!!!", 0).is_err());
    }
}
