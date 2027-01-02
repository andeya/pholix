//! CatVod 宿主原生表。
//!
//! 插件 JAR 只带自己的类，`com.github.catvod.*`、`android.*` 由宿主提供。这里用
//! dexvm 的宿主原生函数补齐最小可用面：`Spider` 基类默认实现、`SpiderDebug`、
//! `OkHttp`（接 `pholix-net`）、`okhttp3.*` 最小同步客户端、`com.google.gson.*`
//!（含 `GsonBuilder`、`toJsonTree` 与普通对象的字段反射序列化）与 `com.github.catvod.utils.Json`
//!（底层 `serde_json`，保留键序）、`android.util.Base64`、`android.text.TextUtils`、
//! `android.util.Log`、`android.content.Context`、`android.net.Uri`、`android.os.Handler`/`Looper`、
//! `com.github.catvod.utils.{Crypto,Local,UriUtil}` 与 `com.github.catvod.net.Net` 最小可用面，
//! 以及真实插件 `implements` 所需的 JDK/Android/CatVod 接口 stub。

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::annotations::{ClassAnnotations, FieldSignatures, SerializedNames};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use dexvm::vm::object::{ArrayData, Native};
use dexvm::vm::value::JValue;
use dexvm::vm::{NatErr, NativeEntry, Vm};
use pholix_net::http::{ClientConfig, HttpClient, Request};
use pholix_net::options::{RequestOptions, form_encode};

pub(crate) const IO_EXCEPTION: &str = "Ljava/io/IOException;";
pub(crate) const ILLEGAL_ARGUMENT: &str = "Ljava/lang/IllegalArgumentException;";

thread_local! {
    /// 当前工作线程加载的 JAR 的 `@SerializedName` 映射（`dex.rs` 在启动插件前写入）。
    static SERIALIZED_NAMES: RefCell<SerializedNames> = RefCell::new(HashMap::new());
    /// 当前工作线程加载的 JAR 的字段泛型签名（`Ldalvik/annotation/Signature;`）。
    static FIELD_SIGNATURES: RefCell<FieldSignatures> = RefCell::new(HashMap::new());
}

/// 写入当前工作线程的类注解（`@SerializedName` 与字段泛型签名）。
pub(crate) fn set_class_annotations(annotations: ClassAnnotations) {
    SERIALIZED_NAMES.with(|cell| *cell.borrow_mut() = annotations.serialized_names);
    FIELD_SIGNATURES.with(|cell| *cell.borrow_mut() = annotations.field_signatures);
}

fn serialized_name(class: &str, field: &str) -> Option<String> {
    SERIALIZED_NAMES.with(|cell| {
        cell.borrow()
            .get(class)
            .and_then(|fields| fields.get(field))
            .cloned()
    })
}

fn field_signature(class: &str, field: &str) -> Option<String> {
    FIELD_SIGNATURES.with(|cell| {
        cell.borrow()
            .get(class)
            .and_then(|fields| fields.get(field))
            .cloned()
    })
}

/// `Interceptor`/`CookieJar`/`Dns` 等接口：`dex.rs` 把它们标记为 interface。
pub static OKHTTP_INTERFACES: &[&str] = &[
    "Lokhttp3/Interceptor;",
    "Lokhttp3/CookieJar;",
    "Lokhttp3/Dns;",
    "Ljavax/net/ssl/X509TrustManager;",
    "Ljavax/net/ssl/HostnameVerifier;",
];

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
        "client",
        "()Lokhttp3/OkHttpClient;",
        true,
        spider_client,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "safeDns",
        "()Lokhttp3/Dns;",
        true,
        spider_safe_dns,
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
        "client",
        "()Lokhttp3/OkHttpClient;",
        true,
        spider_client,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "safeDns",
        "()Lokhttp3/Dns;",
        true,
        spider_safe_dns,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "proxy",
        "(Ljava/util/Map;)[Ljava/lang/Object;",
        true,
        proxy_not_found,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "proxyUrl",
        "()Ljava/lang/String;",
        true,
        spider_proxy_url_no_args,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "proxyUrl",
        "(Ljava/util/Map;)Ljava/lang/String;",
        true,
        spider_proxy_url,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "proxyUrl",
        "(Ljava/util/Map;Z)Ljava/lang/String;",
        true,
        spider_proxy_url,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "danmakuUrl",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        spider_danmaku_url,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "danmakuUrl",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        false,
        spider_danmaku_url_static,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "isVideoFormat",
        "(Ljava/lang/String;)Z",
        true,
        false_value,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "manualVideoCheck",
        "()Z",
        true,
        false_value,
    ),
    entry(
        "Lcom/github/catvod/crawler/Spider;",
        "close",
        "()V",
        true,
        null,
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
    // okhttp3.*：最小同步客户端（OkHttpClient/Request/Call/Response），网络走 pholix-net。
    entry("Lokhttp3/OkHttpClient;", "<init>", "()V", true, map_init),
    entry(
        "Lokhttp3/OkHttpClient;",
        "newCall",
        "(Lokhttp3/Request;)Lokhttp3/Call;",
        true,
        okhttp_new_call,
    ),
    entry(
        "Lokhttp3/OkHttpClient;",
        "newBuilder",
        "()Lokhttp3/OkHttpClient$Builder;",
        true,
        okhttp_new_builder,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "<init>",
        "()V",
        true,
        map_init,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "build",
        "()Lokhttp3/OkHttpClient;",
        true,
        okhttp_build_client,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "connectTimeout",
        "(JLjava/util/concurrent/TimeUnit;)Lokhttp3/OkHttpClient$Builder;",
        true,
        return_self,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "readTimeout",
        "(JLjava/util/concurrent/TimeUnit;)Lokhttp3/OkHttpClient$Builder;",
        true,
        return_self,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "writeTimeout",
        "(JLjava/util/concurrent/TimeUnit;)Lokhttp3/OkHttpClient$Builder;",
        true,
        return_self,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "callTimeout",
        "(JLjava/util/concurrent/TimeUnit;)Lokhttp3/OkHttpClient$Builder;",
        true,
        return_self,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "followRedirects",
        "(Z)Lokhttp3/OkHttpClient$Builder;",
        true,
        return_self,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "retryOnConnectionFailure",
        "(Z)Lokhttp3/OkHttpClient$Builder;",
        true,
        return_self,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "addInterceptor",
        "(Lokhttp3/Interceptor;)Lokhttp3/OkHttpClient$Builder;",
        true,
        okhttp_add_interceptor,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "addNetworkInterceptor",
        "(Lokhttp3/Interceptor;)Lokhttp3/OkHttpClient$Builder;",
        true,
        okhttp_add_interceptor,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "dns",
        "(Lokhttp3/Dns;)Lokhttp3/OkHttpClient$Builder;",
        true,
        return_self,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "cookieJar",
        "(Lokhttp3/CookieJar;)Lokhttp3/OkHttpClient$Builder;",
        true,
        return_self,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "sslSocketFactory",
        "(Ljavax/net/ssl/SSLSocketFactory;Ljavax/net/ssl/X509TrustManager;)Lokhttp3/OkHttpClient$Builder;",
        true,
        return_self,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "hostnameVerifier",
        "(Ljavax/net/ssl/HostnameVerifier;)Lokhttp3/OkHttpClient$Builder;",
        true,
        return_self,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "proxy",
        "(Ljava/net/Proxy;)Lokhttp3/OkHttpClient$Builder;",
        true,
        return_self,
    ),
    entry(
        "Lokhttp3/OkHttpClient$Builder;",
        "<init>",
        "(Lokhttp3/OkHttpClient;)V",
        true,
        okhttp_builder_from,
    ),
    entry(
        "Lokhttp3/OkHttpClient;",
        "interceptors",
        "()Ljava/util/List;",
        true,
        okhttp_client_interceptors,
    ),
    entry(
        "Lokhttp3/Interceptor;",
        "intercept",
        "(Lokhttp3/Interceptor$Chain;)Lokhttp3/Response;",
        true,
        null,
    ),
    entry(
        "Lokhttp3/Interceptor$Chain;",
        "request",
        "()Lokhttp3/Request;",
        true,
        chain_request,
    ),
    entry(
        "Lokhttp3/Interceptor$Chain;",
        "proceed",
        "(Lokhttp3/Request;)Lokhttp3/Response;",
        true,
        chain_proceed,
    ),
    entry(
        "Lokhttp3/Interceptor$Chain;",
        "call",
        "()Lokhttp3/Call;",
        true,
        chain_call,
    ),
    entry(
        "Lokhttp3/Interceptor$Chain;",
        "connection",
        "()Lokhttp3/Connection;",
        true,
        null,
    ),
    entry(
        "Lokhttp3/CookieJar;",
        "loadForRequest",
        "(Ljava/lang/String;)Ljava/util/List;",
        true,
        empty_list,
    ),
    entry(
        "Lokhttp3/CookieJar;",
        "saveFromResponse",
        "(Ljava/lang/String;Ljava/util/List;)V",
        true,
        null,
    ),
    entry(
        "Lokhttp3/Dns;",
        "lookup",
        "(Ljava/lang/String;)Ljava/util/List;",
        true,
        empty_list,
    ),
    entry(
        "Lokhttp3/HttpUrl;",
        "parse",
        "(Ljava/lang/String;)Lokhttp3/HttpUrl;",
        false,
        http_url_parse,
    ),
    entry(
        "Lokhttp3/HttpUrl;",
        "toString",
        "()Ljava/lang/String;",
        true,
        jvalue_text_of,
    ),
    entry(
        "Lokhttp3/HttpUrl;",
        "host",
        "()Ljava/lang/String;",
        true,
        http_url_host,
    ),
    entry(
        "Lokhttp3/HttpUrl;",
        "encodedPath",
        "()Ljava/lang/String;",
        true,
        http_url_encoded_path,
    ),
    entry(
        "Lokhttp3/HttpUrl;",
        "query",
        "()Ljava/lang/String;",
        true,
        http_url_query,
    ),
    entry(
        "Lokhttp3/HttpUrl;",
        "url",
        "()Ljava/lang/String;",
        true,
        jvalue_text_of,
    ),
    entry(
        "Lokhttp3/Request;",
        "url",
        "()Lokhttp3/HttpUrl;",
        true,
        request_url_object,
    ),
    entry(
        "Lokhttp3/Response;",
        "request",
        "()Lokhttp3/Request;",
        true,
        response_request,
    ),
    entry(
        "Lokhttp3/Response;",
        "header",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        okhttp_headers_get,
    ),
    entry(
        "Lokhttp3/Response;",
        "headers",
        "()Lokhttp3/Headers;",
        true,
        response_headers,
    ),
    entry(
        "Lokhttp3/Response;",
        "message",
        "()Ljava/lang/String;",
        true,
        empty_text,
    ),
    entry(
        "Lokhttp3/Response;",
        "isSuccessful",
        "()Z",
        true,
        okhttp_response_successful,
    ),
    entry(
        "Lokhttp3/Response;",
        "body",
        "()Lokhttp3/ResponseBody;",
        true,
        okhttp_response_body,
    ),
    entry(
        "Lokhttp3/ResponseBody;",
        "string",
        "()Ljava/lang/String;",
        true,
        response_body_string,
    ),
    entry(
        "Lokhttp3/ResponseBody;",
        "bytes",
        "()[B",
        true,
        response_body_bytes,
    ),
    entry(
        "Lokhttp3/ResponseBody;",
        "contentType",
        "()Lokhttp3/MediaType;",
        true,
        null,
    ),
    entry(
        "Lokhttp3/Call;",
        "request",
        "()Lokhttp3/Request;",
        true,
        call_request,
    ),
    entry("Lokhttp3/Call;", "cancel", "()V", true, null),
    entry("Lokhttp3/Call;", "isCanceled", "()Z", true, zero),
    entry("Lokhttp3/Request$Builder;", "<init>", "()V", true, map_init),
    entry(
        "Lokhttp3/Request$Builder;",
        "url",
        "(Ljava/lang/String;)Lokhttp3/Request$Builder;",
        true,
        okhttp_request_url,
    ),
    entry(
        "Lokhttp3/Request$Builder;",
        "url",
        "(Lokhttp3/HttpUrl;)Lokhttp3/Request$Builder;",
        true,
        okhttp_request_url,
    ),
    entry(
        "Lokhttp3/Request$Builder;",
        "get",
        "()Lokhttp3/Request$Builder;",
        true,
        okhttp_request_get,
    ),
    entry(
        "Lokhttp3/Request$Builder;",
        "post",
        "(Lokhttp3/RequestBody;)Lokhttp3/Request$Builder;",
        true,
        okhttp_request_post,
    ),
    entry(
        "Lokhttp3/Request$Builder;",
        "method",
        "(Ljava/lang/String;Lokhttp3/RequestBody;)Lokhttp3/Request$Builder;",
        true,
        okhttp_request_method,
    ),
    entry(
        "Lokhttp3/Request$Builder;",
        "header",
        "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/Request$Builder;",
        true,
        okhttp_request_header,
    ),
    entry(
        "Lokhttp3/Request$Builder;",
        "addHeader",
        "(Ljava/lang/String;Ljava/lang/String;)Lokhttp3/Request$Builder;",
        true,
        okhttp_request_header,
    ),
    entry(
        "Lokhttp3/Request$Builder;",
        "build",
        "()Lokhttp3/Request;",
        true,
        okhttp_request_build,
    ),
    entry(
        "Lokhttp3/Request;",
        "method",
        "()Ljava/lang/String;",
        true,
        okhttp_request_method_get,
    ),
    entry(
        "Lokhttp3/Request;",
        "header",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        okhttp_request_header_get,
    ),
    entry(
        "Lokhttp3/RequestBody;",
        "create",
        "(Lokhttp3/MediaType;Ljava/lang/String;)Lokhttp3/RequestBody;",
        false,
        okhttp_body_create_text,
    ),
    entry(
        "Lokhttp3/RequestBody;",
        "create",
        "(Lokhttp3/MediaType;[B)Lokhttp3/RequestBody;",
        false,
        okhttp_body_create_bytes,
    ),
    entry(
        "Lokhttp3/MediaType;",
        "parse",
        "(Ljava/lang/String;)Lokhttp3/MediaType;",
        false,
        okhttp_media_type_parse,
    ),
    entry(
        "Lokhttp3/MediaType;",
        "toString",
        "()Ljava/lang/String;",
        true,
        return_self,
    ),
    entry(
        "Lokhttp3/Call;",
        "execute",
        "()Lokhttp3/Response;",
        true,
        okhttp_call_execute,
    ),
    entry("Lokhttp3/Call;", "cancel", "()V", true, null),
    entry(
        "Lokhttp3/Response;",
        "code",
        "()I",
        true,
        okhttp_response_code,
    ),
    entry(
        "Lokhttp3/Response;",
        "isSuccessful",
        "()Z",
        true,
        okhttp_response_successful,
    ),
    entry(
        "Lokhttp3/Response;",
        "body",
        "()Lokhttp3/ResponseBody;",
        true,
        okhttp_response_body,
    ),
    entry(
        "Lokhttp3/Response;",
        "header",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        okhttp_headers_get,
    ),
    entry(
        "Lokhttp3/Response;",
        "headers",
        "()Lokhttp3/Headers;",
        true,
        okhttp_headers_get_all,
    ),
    entry(
        "Lokhttp3/Headers;",
        "get",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        okhttp_headers_get,
    ),
    entry(
        "Lokhttp3/ResponseBody;",
        "string",
        "()Ljava/lang/String;",
        true,
        okhttp_body_string,
    ),
    entry(
        "Lokhttp3/ResponseBody;",
        "bytes",
        "()[B",
        true,
        okhttp_body_bytes,
    ),
    entry("Lokhttp3/ResponseBody;", "close", "()V", true, null),
    // com.google.gson.* 与 com.github.catvod.utils.Json 的方法表在 HOST_NATIVES 之后
    // 按类单独登记（dexvm 宿主类没有继承链，JsonElement 的方法要逐类重复）。
];

/// `JsonElement` 及其子类的公共方法：dexvm 的宿主类只继承 `Object`，
/// 所以 `JsonObject`/`JsonArray`/`JsonPrimitive` 需要各自再登记一份。
macro_rules! gson_element_entries {
    ($class:literal $(, $extra:expr)* $(,)?) => {
        &[
            entry($class, "getAsString", "()Ljava/lang/String;", true, gson_element_string),
            entry($class, "getAsInt", "()I", true, gson_element_int),
            entry($class, "getAsLong", "()J", true, gson_element_long),
            entry($class, "getAsDouble", "()D", true, gson_element_double),
            entry($class, "getAsBoolean", "()Z", true, gson_element_boolean),
            entry(
                $class,
                "getAsJsonObject",
                "()Lcom/google/gson/JsonObject;",
                true,
                gson_element_object,
            ),
            entry(
                $class,
                "getAsJsonArray",
                "()Lcom/google/gson/JsonArray;",
                true,
                gson_element_array,
            ),
            entry(
                $class,
                "getAsJsonPrimitive",
                "()Lcom/google/gson/JsonPrimitive;",
                true,
                gson_element_primitive,
            ),
            entry($class, "isJsonObject", "()Z", true, gson_element_is_object),
            entry($class, "isJsonArray", "()Z", true, gson_element_is_array),
            entry($class, "isJsonNull", "()Z", true, gson_element_is_null),
            entry($class, "isJsonPrimitive", "()Z", true, gson_element_is_primitive),
            entry($class, "toString", "()Ljava/lang/String;", true, gson_to_string),
            $($extra,)*
        ]
    };
}

pub static GSON_ELEMENT_NATIVES: &[NativeEntry] =
    gson_element_entries!("Lcom/google/gson/JsonElement;");

pub static GSON_OBJECT_NATIVES: &[NativeEntry] = gson_element_entries!(
    "Lcom/google/gson/JsonObject;",
    entry(
        "Lcom/google/gson/JsonObject;",
        "<init>",
        "()V",
        true,
        gson_init_object,
    ),
    entry(
        "Lcom/google/gson/JsonObject;",
        "get",
        "(Ljava/lang/String;)Lcom/google/gson/JsonElement;",
        true,
        gson_object_get,
    ),
    entry(
        "Lcom/google/gson/JsonObject;",
        "getAsJsonObject",
        "(Ljava/lang/String;)Lcom/google/gson/JsonObject;",
        true,
        gson_object_get_object,
    ),
    entry(
        "Lcom/google/gson/JsonObject;",
        "getAsJsonArray",
        "(Ljava/lang/String;)Lcom/google/gson/JsonArray;",
        true,
        gson_object_get_array,
    ),
    entry(
        "Lcom/google/gson/JsonObject;",
        "has",
        "(Ljava/lang/String;)Z",
        true,
        gson_object_has,
    ),
    entry(
        "Lcom/google/gson/JsonObject;",
        "size",
        "()I",
        true,
        gson_size
    ),
    entry(
        "Lcom/google/gson/JsonObject;",
        "addProperty",
        "(Ljava/lang/String;Ljava/lang/String;)Lcom/google/gson/JsonObject;",
        true,
        gson_object_add_string,
    ),
    entry(
        "Lcom/google/gson/JsonObject;",
        "addProperty",
        "(Ljava/lang/String;Ljava/lang/String;)V",
        true,
        gson_object_add_string,
    ),
    entry(
        "Lcom/google/gson/JsonObject;",
        "addProperty",
        "(Ljava/lang/String;Ljava/lang/Number;)Lcom/google/gson/JsonObject;",
        true,
        gson_object_add_value,
    ),
    entry(
        "Lcom/google/gson/JsonObject;",
        "addProperty",
        "(Ljava/lang/String;Ljava/lang/Number;)V",
        true,
        gson_object_add_value,
    ),
    entry(
        "Lcom/google/gson/JsonObject;",
        "addProperty",
        "(Ljava/lang/String;Ljava/lang/Boolean;)Lcom/google/gson/JsonObject;",
        true,
        gson_object_add_value,
    ),
    entry(
        "Lcom/google/gson/JsonObject;",
        "addProperty",
        "(Ljava/lang/String;Ljava/lang/Boolean;)V",
        true,
        gson_object_add_value,
    ),
    entry(
        "Lcom/google/gson/JsonObject;",
        "add",
        "(Ljava/lang/String;Lcom/google/gson/JsonElement;)Lcom/google/gson/JsonObject;",
        true,
        gson_object_add_element,
    ),
    entry(
        "Lcom/google/gson/JsonObject;",
        "add",
        "(Ljava/lang/String;Lcom/google/gson/JsonElement;)V",
        true,
        gson_object_add_element,
    ),
    entry(
        "Lcom/google/gson/JsonObject;",
        "remove",
        "(Ljava/lang/String;)Lcom/google/gson/JsonElement;",
        true,
        gson_object_remove,
    ),
    entry(
        "Lcom/google/gson/JsonObject;",
        "keySet",
        "()Ljava/util/Set;",
        true,
        gson_object_key_set,
    ),
);

pub static GSON_ARRAY_NATIVES: &[NativeEntry] = gson_element_entries!(
    "Lcom/google/gson/JsonArray;",
    entry(
        "Lcom/google/gson/JsonArray;",
        "<init>",
        "()V",
        true,
        gson_init_array,
    ),
    entry(
        "Lcom/google/gson/JsonArray;",
        "size",
        "()I",
        true,
        gson_size
    ),
    entry(
        "Lcom/google/gson/JsonArray;",
        "get",
        "(I)Lcom/google/gson/JsonElement;",
        true,
        gson_array_get,
    ),
    entry(
        "Lcom/google/gson/JsonArray;",
        "getAsJsonObject",
        "(I)Lcom/google/gson/JsonObject;",
        true,
        gson_array_get_object,
    ),
    entry(
        "Lcom/google/gson/JsonArray;",
        "getAsJsonArray",
        "(I)Lcom/google/gson/JsonArray;",
        true,
        gson_array_get_array,
    ),
    entry(
        "Lcom/google/gson/JsonArray;",
        "add",
        "(Lcom/google/gson/JsonElement;)Lcom/google/gson/JsonArray;",
        true,
        gson_array_add,
    ),
    entry(
        "Lcom/google/gson/JsonArray;",
        "add",
        "(Lcom/google/gson/JsonElement;)V",
        true,
        gson_array_add,
    ),
    entry(
        "Lcom/google/gson/JsonArray;",
        "add",
        "(Ljava/lang/String;)Lcom/google/gson/JsonArray;",
        true,
        gson_array_add_scalar,
    ),
    entry(
        "Lcom/google/gson/JsonArray;",
        "add",
        "(Ljava/lang/String;)V",
        true,
        gson_array_add_scalar,
    ),
    entry(
        "Lcom/google/gson/JsonArray;",
        "add",
        "(Ljava/lang/Number;)Lcom/google/gson/JsonArray;",
        true,
        gson_array_add_scalar,
    ),
    entry(
        "Lcom/google/gson/JsonArray;",
        "add",
        "(Ljava/lang/Number;)V",
        true,
        gson_array_add_scalar,
    ),
    entry(
        "Lcom/google/gson/JsonArray;",
        "add",
        "(Ljava/lang/Boolean;)Lcom/google/gson/JsonArray;",
        true,
        gson_array_add_scalar,
    ),
    entry(
        "Lcom/google/gson/JsonArray;",
        "add",
        "(Ljava/lang/Boolean;)V",
        true,
        gson_array_add_scalar,
    ),
    entry(
        "Lcom/google/gson/JsonArray;",
        "iterator",
        "()Ljava/util/Iterator;",
        true,
        gson_array_iterator,
    ),
);

pub static GSON_PRIMITIVE_NATIVES: &[NativeEntry] = gson_element_entries!(
    "Lcom/google/gson/JsonPrimitive;",
    entry(
        "Lcom/google/gson/JsonPrimitive;",
        "<init>",
        "(Ljava/lang/String;)V",
        true,
        gson_init_primitive_string,
    ),
    entry(
        "Lcom/google/gson/JsonPrimitive;",
        "<init>",
        "(Ljava/lang/Number;)V",
        true,
        gson_init_primitive_number,
    ),
    entry(
        "Lcom/google/gson/JsonPrimitive;",
        "<init>",
        "(Ljava/lang/Boolean;)V",
        true,
        gson_init_primitive_boolean,
    ),
);

pub static GSON_OTHER_NATIVES: &[NativeEntry] = &[
    entry(
        "Lcom/google/gson/JsonParser;",
        "parseString",
        "(Ljava/lang/String;)Lcom/google/gson/JsonElement;",
        false,
        gson_parse_string,
    ),
    entry(
        "Lcom/google/gson/JsonElement;",
        "<init>",
        "()V",
        true,
        gson_init_null,
    ),
    entry("Lcom/google/gson/Gson;", "<init>", "()V", true, null),
    entry(
        "Lcom/google/gson/Gson;",
        "fromJson",
        "(Ljava/lang/String;Ljava/lang/Class;)Ljava/lang/Object;",
        true,
        gson_from_json_class,
    ),
    entry(
        "Lcom/google/gson/Gson;",
        "fromJson",
        "(Ljava/lang/String;Ljava/lang/reflect/Type;)Ljava/lang/Object;",
        true,
        gson_from_json_type,
    ),
    entry(
        "Lcom/google/gson/Gson;",
        "fromJson",
        "(Lcom/google/gson/JsonElement;Ljava/lang/Class;)Ljava/lang/Object;",
        true,
        gson_from_json_element_class,
    ),
    entry(
        "Lcom/google/gson/Gson;",
        "fromJson",
        "(Lcom/google/gson/JsonElement;Ljava/lang/reflect/Type;)Ljava/lang/Object;",
        true,
        gson_from_json_element_type,
    ),
    entry(
        "Lcom/google/gson/reflect/TypeToken;",
        "<init>",
        "()V",
        true,
        type_token_init,
    ),
    entry(
        "Lcom/google/gson/reflect/TypeToken;",
        "getParameterized",
        "(Ljava/lang/reflect/Type;[Ljava/lang/reflect/Type;)Lcom/google/gson/reflect/TypeToken;",
        false,
        type_token_parameterized,
    ),
    entry(
        "Lcom/google/gson/reflect/TypeToken;",
        "get",
        "(Ljava/lang/reflect/Type;)Lcom/google/gson/reflect/TypeToken;",
        false,
        type_token_get,
    ),
    entry(
        "Lcom/google/gson/reflect/TypeToken;",
        "getType",
        "()Ljava/lang/reflect/Type;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/Gson;",
        "fromJson",
        "(Ljava/lang/String;)Lcom/google/gson/JsonElement;",
        true,
        gson_parse_string,
    ),
    entry(
        "Lcom/google/gson/Gson;",
        "toJson",
        "(Lcom/google/gson/JsonElement;)Ljava/lang/String;",
        true,
        gson_to_string_arg,
    ),
    entry(
        "Lcom/google/gson/Gson;",
        "toJson",
        "(Ljava/lang/Object;)Ljava/lang/String;",
        true,
        gson_to_string_arg,
    ),
    entry(
        "Lcom/google/gson/Gson;",
        "toJsonTree",
        "(Ljava/lang/Object;)Lcom/google/gson/JsonElement;",
        true,
        gson_to_json_tree,
    ),
    entry(
        "Lcom/github/catvod/utils/Json;",
        "parse",
        "(Ljava/lang/String;)Lcom/google/gson/JsonObject;",
        false,
        gson_parse_object,
    ),
    entry(
        "Lcom/github/catvod/utils/Json;",
        "toJson",
        "(Ljava/lang/Object;)Ljava/lang/String;",
        false,
        gson_to_string_arg,
    ),
    entry(
        "Lcom/github/catvod/utils/Json;",
        "strict",
        "(Ljava/lang/String;)Lcom/google/gson/JsonElement;",
        false,
        catvod_json_strict,
    ),
    entry(
        "Lcom/github/catvod/utils/Json;",
        "link",
        "(Ljava/lang/String;Lcom/google/gson/JsonObject;)Ljava/lang/String;",
        false,
        catvod_json_link,
    ),
    entry(
        "Lcom/github/catvod/utils/Json;",
        "isObj",
        "(Ljava/lang/String;)Z",
        false,
        catvod_json_is_obj,
    ),
    entry(
        "Lcom/github/catvod/utils/Json;",
        "isArray",
        "(Ljava/lang/String;)Z",
        false,
        catvod_json_is_array,
    ),
    entry(
        "Lcom/github/catvod/utils/Json;",
        "isEmpty",
        "(Lcom/google/gson/JsonObject;Ljava/lang/String;)Z",
        false,
        catvod_json_is_empty,
    ),
    entry(
        "Lcom/github/catvod/utils/Json;",
        "safeString",
        "(Lcom/google/gson/JsonObject;Ljava/lang/String;)Ljava/lang/String;",
        false,
        catvod_json_safe_string,
    ),
    entry(
        "Lcom/github/catvod/utils/Json;",
        "safeListString",
        "(Lcom/google/gson/JsonObject;Ljava/lang/String;)Ljava/util/List;",
        false,
        catvod_json_safe_list_string,
    ),
    entry(
        "Lcom/github/catvod/utils/Json;",
        "safeListElement",
        "(Lcom/google/gson/JsonObject;Ljava/lang/String;)Ljava/util/List;",
        false,
        catvod_json_safe_list_element,
    ),
    entry(
        "Lcom/github/catvod/utils/Json;",
        "safeObject",
        "(Lcom/google/gson/JsonElement;)Lcom/google/gson/JsonObject;",
        false,
        catvod_json_safe_object,
    ),
    entry(
        "Lcom/github/catvod/utils/Json;",
        "toMap",
        "(Ljava/lang/String;)Ljava/util/Map;",
        false,
        catvod_json_to_map,
    ),
    entry(
        "Lcom/github/catvod/utils/Json;",
        "toMap",
        "(Lcom/google/gson/JsonElement;)Ljava/util/Map;",
        false,
        catvod_json_to_map,
    ),
];

const URI_CLASS: &str = "Landroid/net/Uri;";
const URI_BUILDER_CLASS: &str = "Landroid/net/Uri$Builder;";
const LOOPER_CLASS: &str = "Landroid/os/Looper;";
const HANDLER_CLASS: &str = "Landroid/os/Handler;";

/// 真实插件常用的 Android 基础类：`Uri`（解析/编解码/Builder）与 `Handler`/`Looper`
/// （`post` 在当前线程同步执行 Runnable）。
pub static ANDROID_NATIVES: &[NativeEntry] = &[
    entry(
        URI_CLASS,
        "parse",
        "(Ljava/lang/String;)Landroid/net/Uri;",
        false,
        uri_parse,
    ),
    entry(
        URI_CLASS,
        "encode",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        uri_encode,
    ),
    entry(
        URI_CLASS,
        "decode",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        uri_decode,
    ),
    entry(
        URI_CLASS,
        "getScheme",
        "()Ljava/lang/String;",
        true,
        uri_scheme,
    ),
    entry(URI_CLASS, "getHost", "()Ljava/lang/String;", true, uri_host),
    entry(URI_CLASS, "getPort", "()I", true, uri_port),
    entry(URI_CLASS, "getPath", "()Ljava/lang/String;", true, uri_path),
    entry(
        URI_CLASS,
        "getQuery",
        "()Ljava/lang/String;",
        true,
        uri_query,
    ),
    entry(
        URI_CLASS,
        "getFragment",
        "()Ljava/lang/String;",
        true,
        uri_fragment,
    ),
    entry(
        URI_CLASS,
        "getAuthority",
        "()Ljava/lang/String;",
        true,
        uri_authority,
    ),
    entry(
        URI_CLASS,
        "getUserInfo",
        "()Ljava/lang/String;",
        true,
        uri_user_info,
    ),
    entry(
        URI_CLASS,
        "getLastPathSegment",
        "()Ljava/lang/String;",
        true,
        uri_last_path_segment,
    ),
    entry(
        URI_CLASS,
        "getQueryParameter",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        uri_query_parameter,
    ),
    entry(
        URI_CLASS,
        "buildUpon",
        "()Landroid/net/Uri$Builder;",
        true,
        uri_build_upon,
    ),
    entry(
        URI_CLASS,
        "toString",
        "()Ljava/lang/String;",
        true,
        text_receiver,
    ),
    entry(
        URI_BUILDER_CLASS,
        "scheme",
        "(Ljava/lang/String;)Landroid/net/Uri$Builder;",
        true,
        uri_builder_scheme,
    ),
    entry(
        URI_BUILDER_CLASS,
        "authority",
        "(Ljava/lang/String;)Landroid/net/Uri$Builder;",
        true,
        uri_builder_authority,
    ),
    entry(
        URI_BUILDER_CLASS,
        "appendPath",
        "(Ljava/lang/String;)Landroid/net/Uri$Builder;",
        true,
        uri_builder_append_path,
    ),
    entry(
        URI_BUILDER_CLASS,
        "appendQueryParameter",
        "(Ljava/lang/String;Ljava/lang/String;)Landroid/net/Uri$Builder;",
        true,
        uri_builder_append_query,
    ),
    entry(
        URI_BUILDER_CLASS,
        "clearQuery",
        "()Landroid/net/Uri$Builder;",
        true,
        uri_builder_clear_query,
    ),
    entry(
        URI_BUILDER_CLASS,
        "build",
        "()Landroid/net/Uri;",
        true,
        uri_builder_build,
    ),
    entry(
        URI_BUILDER_CLASS,
        "toString",
        "()Ljava/lang/String;",
        true,
        text_receiver,
    ),
    entry(
        LOOPER_CLASS,
        "getMainLooper",
        "()Landroid/os/Looper;",
        false,
        looper_main,
    ),
    entry(
        LOOPER_CLASS,
        "myLooper",
        "()Landroid/os/Looper;",
        false,
        looper_main,
    ),
    entry(LOOPER_CLASS, "prepare", "()V", false, null),
    entry(LOOPER_CLASS, "loop", "()V", false, null),
    entry(HANDLER_CLASS, "<init>", "()V", true, null),
    entry(
        HANDLER_CLASS,
        "<init>",
        "(Landroid/os/Looper;)V",
        true,
        null,
    ),
    entry(
        HANDLER_CLASS,
        "post",
        "(Ljava/lang/Runnable;)Z",
        true,
        handler_post,
    ),
    entry(
        HANDLER_CLASS,
        "postDelayed",
        "(Ljava/lang/Runnable;J)Z",
        true,
        handler_post,
    ),
    entry(
        HANDLER_CLASS,
        "removeCallbacks",
        "(Ljava/lang/Runnable;)V",
        true,
        null,
    ),
    entry(
        HANDLER_CLASS,
        "sendEmptyMessage",
        "(I)Z",
        true,
        handler_send_message,
    ),
];

fn text_receiver(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = args
        .first()
        .and_then(|value| vm.str_of_jvalue(*value))
        .unwrap_or_default();
    Ok(vm.alloc_string(&text))
}

pub(crate) fn receiver_text(vm: &Vm, args: &[JValue]) -> String {
    args.first()
        .and_then(|value| vm.str_of_jvalue(*value))
        .unwrap_or_default()
}

pub(crate) fn set_receiver_text(vm: &mut Vm, receiver: JValue, text: String) {
    if let JValue::Obj(id) = receiver
        && let Some(object) = vm.arena.objects.get_mut(id as usize)
    {
        object.native = Some(Native::Str(text));
    }
}

struct ParsedUri {
    scheme: Option<String>,
    user_info: Option<String>,
    host: Option<String>,
    port: i32,
    authority: Option<String>,
    path: Option<String>,
    query: Option<String>,
    fragment: Option<String>,
}

fn parse_uri(text: &str) -> ParsedUri {
    let (head, fragment) = match text.split_once('#') {
        Some((head, fragment)) => (head, Some(fragment.to_owned())),
        None => (text, None),
    };
    let (head, query) = match head.split_once('?') {
        Some((head, query)) => (head, Some(query.to_owned())),
        None => (head, None),
    };
    let (scheme, rest) = match head.find("://") {
        Some(index) => (Some(head[..index].to_owned()), &head[index + 3..]),
        None => (None, head),
    };
    let (authority, path) = if scheme.is_some() {
        match rest.split_once('/') {
            Some((authority, path)) => (Some(authority.to_owned()), Some(format!("/{path}"))),
            None => (Some(rest.to_owned()), None),
        }
    } else if rest.is_empty() {
        (None, None)
    } else {
        (None, Some(rest.to_owned()))
    };
    let (user_info, host, port) = match authority.as_deref() {
        Some(authority) => {
            let (user_info, host_port) = match authority.rsplit_once('@') {
                Some((user_info, host_port)) => (Some(user_info.to_owned()), host_port),
                None => (None, authority),
            };
            let (host, port) = match host_port.rsplit_once(':') {
                Some((host, port))
                    if !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()) =>
                {
                    (host.to_owned(), port.parse::<i32>().unwrap_or(-1))
                }
                _ => (host_port.to_owned(), -1),
            };
            (user_info, Some(host), port)
        }
        None => (None, None, -1),
    };
    ParsedUri {
        scheme,
        user_info,
        host,
        port,
        authority,
        path,
        query,
        fragment,
    }
}

fn compose_uri(parts: &ParsedUri) -> String {
    let mut out = String::new();
    if let Some(scheme) = &parts.scheme {
        out.push_str(scheme);
        out.push_str("://");
        if let Some(user_info) = &parts.user_info {
            out.push_str(user_info);
            out.push('@');
        }
        if let Some(authority) = &parts.authority {
            out.push_str(authority);
        }
    }
    if let Some(path) = &parts.path {
        out.push_str(path);
    }
    if let Some(query) = &parts.query {
        out.push('?');
        out.push_str(query);
    }
    if let Some(fragment) = &parts.fragment {
        out.push('#');
        out.push_str(fragment);
    }
    out
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            );
        if keep {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                out.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn uri_alloc(vm: &mut Vm, text: &str) -> Result<JValue, NatErr> {
    vm.alloc_native(URI_CLASS, Native::Str(text.to_owned()))
        .map_err(NatErr::Fatal)
}

fn uri_parse(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 0);
    uri_alloc(vm, &text)
}

fn uri_encode(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = percent_encode(&text_arg(vm, args, 0));
    Ok(vm.alloc_string(&text))
}

fn uri_decode(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = percent_decode(&text_arg(vm, args, 0));
    Ok(vm.alloc_string(&text))
}

fn uri_part_string(
    vm: &mut Vm,
    args: &[JValue],
    pick: fn(&ParsedUri) -> Option<String>,
) -> Result<JValue, NatErr> {
    let parsed = parse_uri(&receiver_text(vm, args));
    match pick(&parsed) {
        Some(text) => Ok(vm.alloc_string(&text)),
        None => Ok(JValue::Null),
    }
}

fn uri_scheme(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    uri_part_string(vm, args, |parsed| parsed.scheme.clone())
}

fn uri_host(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    uri_part_string(vm, args, |parsed| parsed.host.clone())
}

fn uri_path(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    uri_part_string(vm, args, |parsed| parsed.path.clone())
}

fn uri_query(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    uri_part_string(vm, args, |parsed| parsed.query.clone())
}

fn uri_fragment(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    uri_part_string(vm, args, |parsed| parsed.fragment.clone())
}

fn uri_authority(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    uri_part_string(vm, args, |parsed| parsed.authority.clone())
}

fn uri_user_info(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    uri_part_string(vm, args, |parsed| parsed.user_info.clone())
}

fn uri_last_path_segment(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    uri_part_string(vm, args, |parsed| {
        let path = parsed.path.as_deref()?;
        let trimmed = path.trim_end_matches('/');
        let segment = trimmed.rsplit('/').next()?;
        if segment.is_empty() {
            None
        } else {
            Some(segment.to_owned())
        }
    })
}

fn uri_port(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let parsed = parse_uri(&receiver_text(vm, args));
    Ok(JValue::Int(parsed.port))
}

fn uri_query_parameter(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let parsed = parse_uri(&receiver_text(vm, args));
    let name = text_arg(vm, args, 1);
    let Some(query) = parsed.query else {
        return Ok(JValue::Null);
    };
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if percent_decode(key) == name {
            let text = percent_decode(value);
            return Ok(vm.alloc_string(&text));
        }
    }
    Ok(JValue::Null)
}

fn uri_build_upon(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = receiver_text(vm, args);
    vm.alloc_native(URI_BUILDER_CLASS, Native::Str(text))
        .map_err(NatErr::Fatal)
}

fn mutate_uri_builder(
    vm: &mut Vm,
    args: &[JValue],
    change: impl FnOnce(&mut ParsedUri),
) -> Result<JValue, NatErr> {
    let mut parts = parse_uri(&receiver_text(vm, args));
    change(&mut parts);
    let text = compose_uri(&parts);
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    set_receiver_text(vm, receiver, text);
    Ok(receiver)
}

fn uri_builder_scheme(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let scheme = text_arg(vm, args, 1);
    mutate_uri_builder(vm, args, move |parts| {
        parts.scheme = Some(scheme.clone());
    })
}

fn uri_builder_authority(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let authority = text_arg(vm, args, 1);
    mutate_uri_builder(vm, args, move |parts| {
        parts.authority = Some(authority.clone());
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port))
                if port.bytes().all(|byte| byte.is_ascii_digit()) && !port.is_empty() =>
            {
                (host.to_owned(), port.parse::<i32>().unwrap_or(-1))
            }
            _ => (authority.clone(), -1),
        };
        parts.host = Some(host);
        parts.port = port;
    })
}

fn uri_builder_append_path(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let segment = percent_encode(&text_arg(vm, args, 1));
    mutate_uri_builder(vm, args, move |parts| {
        let base = parts.path.clone().unwrap_or_default();
        let base = base.trim_end_matches('/');
        parts.path = Some(format!("{base}/{segment}"));
    })
}

fn uri_builder_append_query(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let key = percent_encode(&text_arg(vm, args, 1));
    let value = percent_encode(&text_arg(vm, args, 2));
    mutate_uri_builder(vm, args, move |parts| {
        let pair = format!("{key}={value}");
        parts.query = Some(match &parts.query {
            Some(query) if !query.is_empty() => format!("{query}&{pair}"),
            _ => pair,
        });
    })
}

fn uri_builder_clear_query(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    mutate_uri_builder(vm, args, |parts| {
        parts.query = None;
    })
}

fn uri_builder_build(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = receiver_text(vm, args);
    uri_alloc(vm, &text)
}

fn looper_main(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    vm.alloc_native(LOOPER_CLASS, Native::Str("main".to_owned()))
        .map_err(NatErr::Fatal)
}

fn handler_post(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    if let Some(runnable @ JValue::Obj(_)) = args.get(1).copied() {
        vm.invoke_virtual(runnable, "run", "()V")
            .map_err(NatErr::Fatal)?;
    }
    Ok(JValue::Int(1))
}

fn handler_send_message(_vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(JValue::Int(1))
}

/// `GsonBuilder` 链式 API：宿主只关心配置后的 `create()`，所有 setter 返回自身。
pub static GSON_BUILDER_NATIVES: &[NativeEntry] = &[
    entry("Lcom/google/gson/GsonBuilder;", "<init>", "()V", true, null),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "create",
        "()Lcom/google/gson/Gson;",
        true,
        gson_builder_create,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "disableHtmlEscaping",
        "()Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "serializeNulls",
        "()Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "setPrettyPrinting",
        "()Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "enableComplexMapKeySerialization",
        "()Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "excludeFieldsWithoutExposeAnnotation",
        "()Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "setLenient",
        "()Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "setDateFormat",
        "(Ljava/lang/String;)Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "setDateFormat",
        "(II)Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "setVersion",
        "(D)Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "setFieldNamingPolicy",
        "(Lcom/google/gson/FieldNamingPolicy;)Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "setFieldNamingStrategy",
        "(Lcom/google/gson/FieldNamingStrategy;)Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "registerTypeAdapter",
        "(Ljava/lang/reflect/Type;Ljava/lang/Object;)Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "registerTypeHierarchyAdapter",
        "(Ljava/lang/Class;Ljava/lang/Object;)Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "registerTypeAdapterFactory",
        "(Lcom/google/gson/TypeAdapterFactory;)Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "addSerializationExclusionStrategy",
        "(Lcom/google/gson/ExclusionStrategy;)Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/GsonBuilder;",
        "addDeserializationExclusionStrategy",
        "(Lcom/google/gson/ExclusionStrategy;)Lcom/google/gson/GsonBuilder;",
        true,
        return_self,
    ),
    entry(
        "Lcom/google/gson/Gson;",
        "newBuilder",
        "()Lcom/google/gson/GsonBuilder;",
        true,
        gson_new_builder,
    ),
];

/// 真实插件会实现或引用的 JDK/Android/CatVod 接口：dexvm 只内置了少量核心接口，
/// 这里登记后由 `dex.rs` 标记为 interface，让 `implements` 解析通过。
pub static INTERFACE_STUBS: &[NativeEntry] = &[
    entry("Ljava/lang/Runnable;", "run", "()V", true, null),
    entry(
        "Ljava/util/function/Function;",
        "apply",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        null,
    ),
    entry(
        "Ljava/util/function/BiFunction;",
        "apply",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        null,
    ),
    entry(
        "Ljava/util/function/Predicate;",
        "test",
        "(Ljava/lang/Object;)Z",
        true,
        null,
    ),
    entry(
        "Ljava/util/function/Consumer;",
        "accept",
        "(Ljava/lang/Object;)V",
        true,
        null,
    ),
    entry(
        "Ljava/util/function/Supplier;",
        "get",
        "()Ljava/lang/Object;",
        true,
        null,
    ),
    entry(
        "Ljava/util/function/ToIntFunction;",
        "applyAsInt",
        "(Ljava/lang/Object;)I",
        true,
        null,
    ),
    entry(
        "Ljava/util/concurrent/Callable;",
        "call",
        "()Ljava/lang/Object;",
        true,
        null,
    ),
    entry(
        "Lcom/github/catvod/utils/Dialog$Callback;",
        "onAction",
        "(Lorg/json/JSONObject;)Lorg/json/JSONObject;",
        true,
        null,
    ),
    entry(
        "Landroid/content/DialogInterface$OnDismissListener;",
        "onDismiss",
        "(Landroid/content/DialogInterface;)V",
        true,
        null,
    ),
    entry(
        "Landroid/content/DialogInterface$OnClickListener;",
        "onClick",
        "(Landroid/content/DialogInterface;I)V",
        true,
        null,
    ),
    entry(
        "Landroid/view/View$OnClickListener;",
        "onClick",
        "(Landroid/view/View;)V",
        true,
        null,
    ),
    entry(
        NET_COOKIES_CLASS,
        "getCookie",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        null,
    ),
    entry(
        NET_COOKIES_CLASS,
        "setCookie",
        "(Ljava/lang/String;Ljava/lang/String;)Z",
        true,
        null,
    ),
    entry(
        NET_MAPPER_CLASS,
        "apply",
        "(Ljava/lang/Object;I)Ljava/lang/Object;",
        true,
        null,
    ),
];

fn gson_builder_create(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    vm.alloc_native("Lcom/google/gson/Gson;", Native::Str(String::new()))
        .map_err(NatErr::Fatal)
}

fn gson_new_builder(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    vm.alloc_native("Lcom/google/gson/GsonBuilder;", Native::Str(String::new()))
        .map_err(NatErr::Fatal)
}

/// `java.lang.String` 上 dexvm 未提供的常用方法（正则替换）。
pub static STRING_NATIVES: &[NativeEntry] = &[
    entry(
        "Ljava/lang/String;",
        "replaceAll",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        true,
        string_replace_all,
    ),
    entry(
        "Ljava/lang/String;",
        "replaceFirst",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        true,
        string_replace_first,
    ),
];

fn string_replace(vm: &mut Vm, args: &[JValue], limit: usize) -> Result<JValue, NatErr> {
    let source = text_arg(vm, args, 0);
    let pattern = text_arg(vm, args, 1);
    let replacement = text_arg(vm, args, 2);
    let Some(regex) = crate::regex_cache::compiled(&pattern) else {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, format!("非法正则：{pattern}")),
        ));
    };
    let result = regex
        .replacen(&source, limit, replacement.as_str())
        .into_owned();
    Ok(vm.alloc_string(&result))
}

fn string_replace_all(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    string_replace(vm, args, 0)
}

fn string_replace_first(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    string_replace(vm, args, 1)
}

fn catvod_json_strict(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 0);
    if text.trim().is_empty() {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "Value must be JSON"),
        ));
    }
    let value = json_parse(vm, &text)?;
    json_element(vm, &value)
}

fn catvod_json_link(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let name = text_arg(vm, args, 0);
    let target = args.get(1).copied().unwrap_or(JValue::Null);
    let Some(value) = json_of(vm, target) else {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "Link requires a target object"),
        ));
    };
    let text = format!("[a=cr:{value}/]{name}[/a]");
    Ok(vm.alloc_string(&text))
}

fn catvod_json_is_obj(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 0);
    let flag = !text.trim().is_empty()
        && serde_json::from_str::<serde_json::Value>(&text).is_ok_and(|value| value.is_object());
    Ok(JValue::Int(i32::from(flag)))
}

fn catvod_json_is_array(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 0);
    let flag = !text.trim().is_empty()
        && serde_json::from_str::<serde_json::Value>(&text).is_ok_and(|value| value.is_array());
    Ok(JValue::Int(i32::from(flag)))
}

fn catvod_json_is_empty(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let key = text_arg(vm, args, 1);
    let empty = match args.first().copied().and_then(|value| json_of(vm, value)) {
        Some(serde_json::Value::Object(map)) => match map.get(&key) {
            None | Some(serde_json::Value::Null) => true,
            Some(serde_json::Value::Array(items)) => items.is_empty(),
            Some(serde_json::Value::String(text)) => text.is_empty(),
            Some(serde_json::Value::Object(object)) => object.is_empty(),
            _ => false,
        },
        _ => true,
    };
    Ok(JValue::Int(i32::from(empty)))
}

fn catvod_json_safe_string(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let key = text_arg(vm, args, 1);
    let text = match args.first().copied().and_then(|value| json_of(vm, value)) {
        Some(serde_json::Value::Object(map)) => match map.get(&key) {
            Some(serde_json::Value::String(text)) => text.clone(),
            Some(serde_json::Value::Number(number)) => number.to_string(),
            Some(serde_json::Value::Bool(flag)) => flag.to_string(),
            _ => String::new(),
        },
        _ => String::new(),
    };
    Ok(vm.alloc_string(&text))
}

fn catvod_json_safe_list_string(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let key = text_arg(vm, args, 1);
    let items = match args.first().copied().and_then(|value| json_of(vm, value)) {
        Some(serde_json::Value::Object(mut map)) => match map.remove(&key) {
            Some(serde_json::Value::Array(items)) => items
                .into_iter()
                .filter_map(|item| match item {
                    serde_json::Value::String(text) => Some(text),
                    serde_json::Value::Number(number) => Some(number.to_string()),
                    serde_json::Value::Bool(flag) => Some(flag.to_string()),
                    _ => None,
                })
                .map(|text| vm.alloc_string(&text))
                .collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    vm.alloc_native("Ljava/util/ArrayList;", Native::List(items))
        .map_err(NatErr::Fatal)
}

fn catvod_json_safe_list_element(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let key = text_arg(vm, args, 1);
    let values = match args.first().copied().and_then(|value| json_of(vm, value)) {
        Some(serde_json::Value::Object(mut map)) => match map.remove(&key) {
            Some(serde_json::Value::Array(items)) => items,
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    let mut elements = Vec::with_capacity(values.len());
    for value in &values {
        elements.push(json_element(vm, value)?);
    }
    vm.alloc_native("Ljava/util/ArrayList;", Native::List(elements))
        .map_err(NatErr::Fatal)
}

fn catvod_json_safe_object(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = args
        .first()
        .copied()
        .and_then(|value| json_of(vm, value))
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new()));
    json_alloc(vm, "Lcom/google/gson/JsonObject;", &value)
}

fn catvod_json_to_map(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = match args.first().copied() {
        Some(value)
            if vm
                .str_of_jvalue(value)
                .is_some_and(|text| text.trim_start().starts_with('{')) =>
        {
            vm.str_of_jvalue(value)
                .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                .unwrap_or(serde_json::Value::Null)
        }
        Some(value) => json_of(vm, value).unwrap_or(serde_json::Value::Null),
        None => serde_json::Value::Null,
    };
    let mut entries = Vec::new();
    if let serde_json::Value::Object(map) = value {
        for (key, item) in map {
            let text = match item {
                serde_json::Value::String(text) => text,
                serde_json::Value::Null => String::new(),
                other => other.to_string(),
            };
            let key = vm.alloc_string(&key);
            let text = vm.alloc_string(&text);
            entries.push((key, text));
        }
    }
    vm.alloc_native("Ljava/util/HashMap;", Native::Map(entries))
        .map_err(NatErr::Fatal)
}

const COMPARATOR_CLASS: &str = "Ljava/util/Comparator;";
const STREAM_CLASS: &str = "Ljava/util/stream/Stream;";
const COLLECTOR_CLASS: &str = "Ljava/util/stream/Collector;";
const COLLECTORS_CLASS: &str = "Ljava/util/stream/Collectors;";

/// 由宿主垫片提供、但语义上是接口的类（`dex.rs` 会把它们标成 interface）。
pub const STREAM_INTERFACES: &[&str] = &[STREAM_CLASS, COLLECTOR_CLASS];

/// `java.util.Comparator` 链式比较器（`comparing`/`thenComparing`/`reversed`）与
/// `java.util.stream` 最小实现（`stream`/`filter`/`map`/`anyMatch`/`collect`）。
pub static FUNCTIONAL_NATIVES: &[NativeEntry] = &[
    entry(
        COMPARATOR_CLASS,
        "comparing",
        "(Ljava/util/function/Function;)Ljava/util/Comparator;",
        false,
        comparator_comparing,
    ),
    entry(
        COMPARATOR_CLASS,
        "comparingInt",
        "(Ljava/util/function/ToIntFunction;)Ljava/util/Comparator;",
        false,
        comparator_comparing_int,
    ),
    entry(
        COMPARATOR_CLASS,
        "naturalOrder",
        "()Ljava/util/Comparator;",
        false,
        comparator_natural,
    ),
    entry(
        COMPARATOR_CLASS,
        "thenComparing",
        "(Ljava/util/function/Function;)Ljava/util/Comparator;",
        true,
        comparator_then_comparing,
    ),
    entry(
        COMPARATOR_CLASS,
        "reversed",
        "()Ljava/util/Comparator;",
        true,
        comparator_reversed,
    ),
    entry(
        COMPARATOR_CLASS,
        "compare",
        "(Ljava/lang/Object;Ljava/lang/Object;)I",
        true,
        comparator_compare,
    ),
    entry(
        STREAM_CLASS,
        "filter",
        "(Ljava/util/function/Predicate;)Ljava/util/stream/Stream;",
        true,
        stream_filter,
    ),
    entry(
        STREAM_CLASS,
        "map",
        "(Ljava/util/function/Function;)Ljava/util/stream/Stream;",
        true,
        stream_map,
    ),
    entry(
        STREAM_CLASS,
        "anyMatch",
        "(Ljava/util/function/Predicate;)Z",
        true,
        stream_any_match,
    ),
    entry(
        STREAM_CLASS,
        "allMatch",
        "(Ljava/util/function/Predicate;)Z",
        true,
        stream_all_match,
    ),
    entry(
        STREAM_CLASS,
        "noneMatch",
        "(Ljava/util/function/Predicate;)Z",
        true,
        stream_none_match,
    ),
    entry(
        STREAM_CLASS,
        "forEach",
        "(Ljava/util/function/Consumer;)V",
        true,
        stream_for_each,
    ),
    entry(
        STREAM_CLASS,
        "collect",
        "(Ljava/util/stream/Collector;)Ljava/lang/Object;",
        true,
        stream_collect,
    ),
    entry(
        STREAM_CLASS,
        "toList",
        "()Ljava/util/List;",
        true,
        stream_to_list,
    ),
    entry(STREAM_CLASS, "count", "()J", true, stream_count),
    entry(
        STREAM_CLASS,
        "sorted",
        "()Ljava/util/stream/Stream;",
        true,
        stream_sorted,
    ),
    entry(
        STREAM_CLASS,
        "sorted",
        "(Ljava/util/Comparator;)Ljava/util/stream/Stream;",
        true,
        stream_sorted_by,
    ),
    entry(
        COLLECTOR_CLASS,
        "characteristics",
        "()Ljava/util/Set;",
        true,
        null,
    ),
    entry(
        COLLECTORS_CLASS,
        "toList",
        "()Ljava/util/stream/Collector;",
        false,
        collectors_to_list,
    ),
    entry(
        COLLECTORS_CLASS,
        "toSet",
        "()Ljava/util/stream/Collector;",
        false,
        collectors_to_set,
    ),
    entry(
        COLLECTORS_CLASS,
        "joining",
        "()Ljava/util/stream/Collector;",
        false,
        collectors_joining,
    ),
    entry(
        COLLECTORS_CLASS,
        "joining",
        "(Ljava/lang/CharSequence;)Ljava/util/stream/Collector;",
        false,
        collectors_joining_delimiter,
    ),
    entry(
        "Ljava/util/List;",
        "stream",
        "()Ljava/util/stream/Stream;",
        true,
        list_stream,
    ),
    entry(
        "Ljava/util/Collection;",
        "stream",
        "()Ljava/util/stream/Stream;",
        true,
        list_stream,
    ),
    entry(
        "Ljava/util/ArrayList;",
        "stream",
        "()Ljava/util/stream/Stream;",
        true,
        list_stream,
    ),
    entry(
        "Ljava/util/Set;",
        "stream",
        "()Ljava/util/stream/Stream;",
        true,
        list_stream,
    ),
];

fn comparator_alloc(vm: &mut Vm, steps: Vec<JValue>) -> Result<JValue, NatErr> {
    vm.alloc_native(COMPARATOR_CLASS, Native::List(steps))
        .map_err(NatErr::Fatal)
}

fn comparator_comparing(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let function = args.first().copied().unwrap_or(JValue::Null);
    comparator_alloc(vm, vec![JValue::Int(0), function])
}

fn comparator_comparing_int(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let function = args.first().copied().unwrap_or(JValue::Null);
    comparator_alloc(vm, vec![JValue::Int(4), function])
}

fn comparator_natural(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    comparator_alloc(vm, vec![JValue::Int(3)])
}

fn comparator_then_comparing(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let function = args.get(1).copied().unwrap_or(JValue::Null);
    comparator_alloc(vm, vec![JValue::Int(2), receiver, function])
}

fn comparator_reversed(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    comparator_alloc(vm, vec![JValue::Int(1), receiver])
}

fn comparator_compare(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let comparator = args.first().copied().unwrap_or(JValue::Null);
    let left = args.get(1).copied().unwrap_or(JValue::Null);
    let right = args.get(2).copied().unwrap_or(JValue::Null);
    Ok(JValue::Int(compare_comparator(
        vm, comparator, left, right,
    )?))
}

fn compare_comparator(
    vm: &mut Vm,
    comparator: JValue,
    left: JValue,
    right: JValue,
) -> Result<i32, NatErr> {
    let steps = match vm.payload_of(comparator) {
        Some(Native::List(items)) => items.clone(),
        _ => return Ok(0),
    };
    let Some(JValue::Int(tag)) = steps.first().copied() else {
        return Ok(0);
    };
    match tag {
        0 => compare_by_function(vm, steps.get(1).copied(), left, right),
        1 => Ok(-compare_comparator(
            vm,
            steps.get(1).copied().unwrap_or(JValue::Null),
            left,
            right,
        )?),
        2 => {
            let first = compare_comparator(
                vm,
                steps.get(1).copied().unwrap_or(JValue::Null),
                left,
                right,
            )?;
            if first != 0 {
                return Ok(first);
            }
            compare_by_function(vm, steps.get(2).copied(), left, right)
        }
        3 => Ok(compare_jvalues(vm, left, right)),
        4 => {
            let function = steps.get(1).copied().unwrap_or(JValue::Null);
            let first = invoke_int_function(vm, function, left)?;
            let second = invoke_int_function(vm, function, right)?;
            Ok(ordering_to_int(first.cmp(&second)))
        }
        _ => Ok(0),
    }
}

fn compare_by_function(
    vm: &mut Vm,
    function: Option<JValue>,
    left: JValue,
    right: JValue,
) -> Result<i32, NatErr> {
    let Some(function) = function else {
        return Ok(0);
    };
    let first = vm
        .invoke_virtual_args(
            function,
            "apply",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            vec![left],
        )
        .map_err(NatErr::Fatal)?;
    let second = vm
        .invoke_virtual_args(
            function,
            "apply",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            vec![right],
        )
        .map_err(NatErr::Fatal)?;
    Ok(compare_jvalues(vm, first, second))
}

fn invoke_int_function(vm: &mut Vm, function: JValue, value: JValue) -> Result<i32, NatErr> {
    match vm
        .invoke_virtual_args(function, "applyAsInt", "(Ljava/lang/Object;)I", vec![value])
        .map_err(NatErr::Fatal)?
    {
        JValue::Int(number) => Ok(number),
        JValue::Long(number) => Ok(i32::try_from(number).unwrap_or(i32::MAX)),
        _ => Ok(0),
    }
}

fn compare_jvalues(vm: &Vm, left: JValue, right: JValue) -> i32 {
    let ordering = match (left, right) {
        (JValue::Int(first), JValue::Int(second)) => first.cmp(&second),
        (JValue::Long(first), JValue::Long(second)) => first.cmp(&second),
        (JValue::Double(first), JValue::Double(second)) => first.total_cmp(&second),
        (JValue::Float(first), JValue::Float(second)) => first.total_cmp(&second),
        (JValue::Int(first), JValue::Long(second)) => i64::from(first).cmp(&second),
        (JValue::Long(first), JValue::Int(second)) => first.cmp(&i64::from(second)),
        _ => {
            let first = vm.str_of_jvalue(left).unwrap_or_default();
            let second = vm.str_of_jvalue(right).unwrap_or_default();
            first.cmp(&second)
        }
    };
    ordering_to_int(ordering)
}

fn ordering_to_int(ordering: Ordering) -> i32 {
    match ordering {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

fn stream_alloc(vm: &mut Vm, items: Vec<JValue>) -> Result<JValue, NatErr> {
    vm.alloc_native(STREAM_CLASS, Native::List(items))
        .map_err(NatErr::Fatal)
}

fn stream_items(vm: &Vm, value: JValue) -> Vec<JValue> {
    match vm.payload_of(value) {
        Some(Native::List(items)) | Some(Native::Set(items)) => items.clone(),
        _ => Vec::new(),
    }
}

fn list_stream(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let items = args
        .first()
        .map(|value| stream_items(vm, *value))
        .unwrap_or_default();
    stream_alloc(vm, items)
}

fn stream_test(vm: &mut Vm, predicate: JValue, item: JValue) -> Result<bool, NatErr> {
    match vm
        .invoke_virtual_args(predicate, "test", "(Ljava/lang/Object;)Z", vec![item])
        .map_err(NatErr::Fatal)?
    {
        JValue::Int(flag) => Ok(flag != 0),
        _ => Ok(false),
    }
}

fn stream_filter(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let items = stream_items(vm, args.first().copied().unwrap_or(JValue::Null));
    let predicate = args.get(1).copied().unwrap_or(JValue::Null);
    let mut kept = Vec::new();
    for item in items {
        if stream_test(vm, predicate, item)? {
            kept.push(item);
        }
    }
    stream_alloc(vm, kept)
}

fn stream_map(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let items = stream_items(vm, args.first().copied().unwrap_or(JValue::Null));
    let function = args.get(1).copied().unwrap_or(JValue::Null);
    let mut mapped = Vec::with_capacity(items.len());
    for item in items {
        mapped.push(
            vm.invoke_virtual_args(
                function,
                "apply",
                "(Ljava/lang/Object;)Ljava/lang/Object;",
                vec![item],
            )
            .map_err(NatErr::Fatal)?,
        );
    }
    stream_alloc(vm, mapped)
}

fn stream_match(vm: &mut Vm, args: &[JValue], mode: u8) -> Result<JValue, NatErr> {
    let items = stream_items(vm, args.first().copied().unwrap_or(JValue::Null));
    let predicate = args.get(1).copied().unwrap_or(JValue::Null);
    let mut result = match mode {
        0 => false,
        1 => true,
        _ => true,
    };
    for item in items {
        let matched = stream_test(vm, predicate, item)?;
        match mode {
            0 if matched => {
                result = true;
                break;
            }
            1 if !matched => {
                result = false;
                break;
            }
            2 if matched => {
                result = false;
                break;
            }
            _ => {}
        }
    }
    Ok(JValue::Int(i32::from(result)))
}

fn stream_any_match(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    stream_match(vm, args, 0)
}

fn stream_all_match(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    stream_match(vm, args, 1)
}

fn stream_none_match(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    stream_match(vm, args, 2)
}

fn stream_for_each(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let items = stream_items(vm, args.first().copied().unwrap_or(JValue::Null));
    let consumer = args.get(1).copied().unwrap_or(JValue::Null);
    for item in items {
        vm.invoke_virtual_args(consumer, "accept", "(Ljava/lang/Object;)V", vec![item])
            .map_err(NatErr::Fatal)?;
    }
    Ok(JValue::Null)
}

fn stream_collect(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let items = stream_items(vm, args.first().copied().unwrap_or(JValue::Null));
    let collector = args.get(1).copied().unwrap_or(JValue::Null);
    let tag = vm.str_of_jvalue(collector).unwrap_or_default().to_owned();
    if tag == "toList" {
        return vm
            .alloc_native("Ljava/util/ArrayList;", Native::List(items))
            .map_err(NatErr::Fatal);
    }
    if tag == "toSet" {
        return vm
            .alloc_native("Ljava/util/HashSet;", Native::Set(items))
            .map_err(NatErr::Fatal);
    }
    if let Some(delimiter) = tag.strip_prefix("joining:") {
        let mut parts = Vec::with_capacity(items.len());
        for item in items {
            let text = match vm.str_of_jvalue(item) {
                Some(text) => text.to_owned(),
                None => match vm.invoke_virtual(item, "toString", "()Ljava/lang/String;") {
                    Ok(result) => vm.str_of_jvalue(result).unwrap_or_default().to_owned(),
                    Err(_) => String::new(),
                },
            };
            parts.push(text);
        }
        return Ok(vm.alloc_string(&parts.join(delimiter)));
    }
    Ok(JValue::Null)
}

fn stream_to_list(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let items = stream_items(vm, args.first().copied().unwrap_or(JValue::Null));
    vm.alloc_native("Ljava/util/ArrayList;", Native::List(items))
        .map_err(NatErr::Fatal)
}

fn stream_count(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let items = stream_items(vm, args.first().copied().unwrap_or(JValue::Null));
    Ok(JValue::Long(items.len() as i64))
}

fn stream_sorted(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let mut items = stream_items(vm, args.first().copied().unwrap_or(JValue::Null));
    items.sort_by(|left, right| ordering_from_int(compare_jvalues(vm, *left, *right)));
    stream_alloc(vm, items)
}

fn stream_sorted_by(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let mut items = stream_items(vm, args.first().copied().unwrap_or(JValue::Null));
    let comparator = args.get(1).copied().unwrap_or(JValue::Null);
    let mut error = None;
    items.sort_by(
        |left, right| match compare_comparator(vm, comparator, *left, *right) {
            Ok(result) => ordering_from_int(result),
            Err(failure) => {
                error = Some(failure);
                Ordering::Equal
            }
        },
    );
    if let Some(failure) = error {
        return Err(failure);
    }
    stream_alloc(vm, items)
}

fn ordering_from_int(value: i32) -> Ordering {
    value.cmp(&0)
}

fn collectors_to_list(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    vm.alloc_native(COLLECTOR_CLASS, Native::Str("toList".to_owned()))
        .map_err(NatErr::Fatal)
}

fn collectors_to_set(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    vm.alloc_native(COLLECTOR_CLASS, Native::Str("toSet".to_owned()))
        .map_err(NatErr::Fatal)
}

fn collectors_joining(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    vm.alloc_native(COLLECTOR_CLASS, Native::Str("joining:".to_owned()))
        .map_err(NatErr::Fatal)
}

fn collectors_joining_delimiter(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let delimiter = text_arg(vm, args, 0);
    vm.alloc_native(COLLECTOR_CLASS, Native::Str(format!("joining:{delimiter}")))
        .map_err(NatErr::Fatal)
}

pub(crate) const fn entry(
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

pub(crate) fn null(_vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(JValue::Null)
}

pub(crate) fn zero(_vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(JValue::Int(0))
}

fn empty_text(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(vm.alloc_string(""))
}

fn empty_player(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(vm.alloc_string("{}"))
}

pub(crate) fn return_self(_vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(args.first().copied().unwrap_or(JValue::Null))
}

fn package_name(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(vm.alloc_string("dev.pholix.app"))
}

pub(crate) fn text_arg(vm: &Vm, args: &[JValue], index: usize) -> String {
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

pub(crate) fn byte_array(vm: &mut Vm, bytes: &[u8]) -> Result<JValue, NatErr> {
    let data = ArrayData::Byte(bytes.iter().map(|&byte| byte as i8).collect());
    vm.alloc_native("[B", Native::Array(data))
        .map_err(NatErr::Fatal)
}

pub(crate) fn jvalue_text(vm: &Vm, value: JValue) -> Option<String> {
    match value {
        JValue::Null => None,
        JValue::Int(number) => Some(number.to_string()),
        JValue::Long(number) => Some(number.to_string()),
        JValue::Float(number) => Some(number.to_string()),
        JValue::Double(number) => Some(number.to_string()),
        JValue::Obj(_) => vm.str_of_jvalue(value),
    }
}

pub(crate) fn string_map(vm: &Vm, value: JValue) -> BTreeMap<String, String> {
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

pub(crate) fn http_client() -> Result<&'static HttpClient, String> {
    static CLIENT: OnceLock<Result<HttpClient, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            HttpClient::new(&ClientConfig::default()).map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

pub(crate) fn send_response(
    method: &str,
    url: &str,
    headers: BTreeMap<String, String>,
    body: Option<String>,
) -> Result<pholix_net::http::HttpResponse, String> {
    send_response_with(method, url, headers, body, 10_000, true)
}

pub(crate) fn send_response_with(
    method: &str,
    url: &str,
    headers: BTreeMap<String, String>,
    body: Option<String>,
    timeout_ms: u64,
    redirect: bool,
) -> Result<pholix_net::http::HttpResponse, String> {
    let client = http_client()?;
    let options = RequestOptions {
        method: method.to_owned(),
        headers,
        body,
        timeout_ms,
        redirect,
        cookie: true,
    };
    client
        .execute(&Request {
            url: url.to_owned(),
            options,
        })
        .map_err(|error| error.to_string())
}

fn send_text(
    method: &str,
    url: &str,
    headers: BTreeMap<String, String>,
    body: Option<String>,
) -> Result<String, String> {
    send_response(method, url, headers, body).map(|response| response.text())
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

// ---- okhttp3 最小宿主 shim ----
//
// dexvm 自带的 okhttp 特性需要同时启用 `tachiyomi`（其执行入口依赖 keiyoushi 模块），
// 这里用 `Native::Map` 作为对象状态自己实现最小同步链：Request$Builder → Request →
// OkHttpClient.newCall → Call.execute → Response/ResponseBody，网络走 pholix-net。

pub(crate) fn set_payload(vm: &mut Vm, value: JValue, native: Native) {
    if let JValue::Obj(id) = value
        && let Some(object) = vm.arena.objects.get_mut(id as usize)
    {
        object.native = Some(native);
    }
}

pub(crate) fn payload_entries(vm: &Vm, value: JValue) -> Vec<(JValue, JValue)> {
    match vm.payload_of(value) {
        Some(Native::Map(entries)) => entries,
        _ => Vec::new(),
    }
}

pub(crate) fn map_get(vm: &Vm, value: JValue, key: &str) -> Option<JValue> {
    payload_entries(vm, value)
        .into_iter()
        .find(|(name, _)| vm.str_of_jvalue(*name).as_deref() == Some(key))
        .map(|(_, item)| item)
}

pub(crate) fn map_put(vm: &mut Vm, value: JValue, key: &str, item: JValue) {
    let mut entries = payload_entries(vm, value);
    if let Some(slot) = entries
        .iter_mut()
        .find(|(name, _)| vm.str_of_jvalue(*name).as_deref() == Some(key))
    {
        slot.1 = item;
    } else {
        let name = vm.alloc_string(key);
        entries.push((name, item));
    }
    set_payload(vm, value, Native::Map(entries));
}

pub(crate) fn map_object(
    vm: &mut Vm,
    class: &str,
    entries: Vec<(JValue, JValue)>,
) -> Result<JValue, NatErr> {
    vm.alloc_native(class, Native::Map(entries))
        .map_err(NatErr::Fatal)
}

fn map_init(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    if let Some(&receiver) = args.first() {
        set_payload(vm, receiver, Native::Map(Vec::new()));
    }
    Ok(JValue::Null)
}

fn okhttp_request_url(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "Request.Builder 缺少接收者"),
        ));
    };
    let text = args
        .get(1)
        .and_then(|value| {
            vm.str_of_jvalue(*value)
                .or_else(|| map_get(vm, *value, "url").and_then(|url| vm.str_of_jvalue(url)))
        })
        .unwrap_or_default();
    let value = vm.alloc_string(&text);
    map_put(vm, receiver, "url", value);
    Ok(receiver)
}

fn request_body_text(vm: &Vm, body: JValue) -> Option<String> {
    map_get(vm, body, "body").and_then(|value| vm.str_of_jvalue(value))
}

fn okhttp_request_get(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let value = vm.alloc_string("GET");
    map_put(vm, receiver, "method", value);
    Ok(receiver)
}

fn okhttp_request_post(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let value = vm.alloc_string("POST");
    map_put(vm, receiver, "method", value);
    let text = args
        .get(1)
        .and_then(|body| request_body_text(vm, *body))
        .unwrap_or_default();
    let value = vm.alloc_string(&text);
    map_put(vm, receiver, "body", value);
    Ok(receiver)
}

fn okhttp_request_method(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let method = args
        .get(1)
        .and_then(|value| vm.str_of_jvalue(*value))
        .unwrap_or_else(|| "GET".to_owned());
    let value = vm.alloc_string(&method);
    map_put(vm, receiver, "method", value);
    let body = args.get(2).copied().unwrap_or(JValue::Null);
    match request_body_text(vm, body) {
        Some(text) => {
            let value = vm.alloc_string(&text);
            map_put(vm, receiver, "body", value);
        }
        None => map_put(vm, receiver, "body", JValue::Null),
    }
    Ok(receiver)
}

fn okhttp_request_header(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let name = text_arg(vm, args, 1).to_ascii_lowercase();
    let value = text_arg(vm, args, 2);
    let key = format!("header:{name}");
    let value = vm.alloc_string(&value);
    map_put(vm, receiver, &key, value);
    Ok(receiver)
}

fn okhttp_request_build(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "Request.Builder 缺少接收者"),
        ));
    };
    let entries = payload_entries(vm, receiver);
    map_object(vm, "Lokhttp3/Request;", entries)
}

fn okhttp_request_method_get(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(vm.alloc_string(""));
    };
    let method = map_get(vm, receiver, "method").and_then(|value| vm.str_of_jvalue(value));
    Ok(vm.alloc_string(method.as_deref().unwrap_or("GET")))
}

fn okhttp_request_header_get(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let key = format!("header:{}", text_arg(vm, args, 1).to_ascii_lowercase());
    match map_get(vm, receiver, &key).and_then(|value| vm.str_of_jvalue(value)) {
        Some(text) => Ok(vm.alloc_string(&text)),
        None => Ok(JValue::Null),
    }
}

fn okhttp_body_create_text(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 1);
    let key = vm.alloc_string("body");
    let value = vm.alloc_string(&text);
    map_object(vm, "Lokhttp3/RequestBody;", vec![(key, value)])
}

fn okhttp_body_create_bytes(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let bytes = args
        .get(1)
        .and_then(|value| vm.object_bytes(*value))
        .unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let key = vm.alloc_string("body");
    let value = vm.alloc_string(&text);
    map_object(vm, "Lokhttp3/RequestBody;", vec![(key, value)])
}

fn okhttp_media_type_parse(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 0);
    vm.alloc_native("Lokhttp3/MediaType;", Native::Str(text))
        .map_err(NatErr::Fatal)
}

fn spider_client(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    map_object(vm, "Lokhttp3/OkHttpClient;", Vec::new())
}

fn spider_safe_dns(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    spider_safe_dns_static(vm, &[])
}

fn spider_safe_dns_static(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    map_object(vm, "Lokhttp3/Dns;", Vec::new())
}

/// `Interceptor.intercept(Chain)` 的宿主侧：按顺序把插件拦截器串成链。
fn okhttp_new_call(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let client = args.first().copied().unwrap_or(JValue::Null);
    let request = args.get(1).copied().unwrap_or(JValue::Null);
    let request_key = vm.alloc_string("request");
    let client_key = vm.alloc_string("client");
    map_object(
        vm,
        "Lokhttp3/Call;",
        vec![(request_key, request), (client_key, client)],
    )
}

fn okhttp_new_builder(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&client) = args.first() else {
        return Ok(JValue::Null);
    };
    map_object(
        vm,
        "Lokhttp3/OkHttpClient$Builder;",
        payload_entries(vm, client),
    )
}

fn okhttp_builder_from(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    if let Some(&client) = args.get(1) {
        set_payload(vm, receiver, Native::Map(payload_entries(vm, client)));
    }
    Ok(JValue::Null)
}

fn okhttp_build_client(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&builder) = args.first() else {
        return Ok(JValue::Null);
    };
    map_object(vm, "Lokhttp3/OkHttpClient;", payload_entries(vm, builder))
}

fn okhttp_add_interceptor(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&builder) = args.first() else {
        return Ok(JValue::Null);
    };
    if let Some(&interceptor) = args.get(1) {
        let key = vm.alloc_string("interceptor");
        let mut entries = payload_entries(vm, builder);
        entries.push((key, interceptor));
        set_payload(vm, builder, Native::Map(entries));
    }
    Ok(builder)
}

/// `Call`/`Chain` 的拦截器列表（按 `addInterceptor` 的顺序）。
fn interceptors_of(vm: &Vm, value: JValue) -> Vec<JValue> {
    payload_entries(vm, value)
        .into_iter()
        .filter(|(name, _)| vm.str_of_jvalue(*name).as_deref() == Some("interceptor"))
        .map(|(_, item)| item)
        .collect()
}

fn okhttp_client_interceptors(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&client) = args.first() else {
        return Ok(JValue::Null);
    };
    let items = interceptors_of(vm, client);
    object_array(vm, items)
}

fn chain_request(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(args
        .first()
        .and_then(|chain| map_get(vm, *chain, "request"))
        .unwrap_or(JValue::Null))
}

fn chain_call(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(args
        .first()
        .and_then(|chain| map_get(vm, *chain, "call"))
        .unwrap_or(JValue::Null))
}

/// `Chain.proceed(request)`：交给下一个拦截器，没有下一个就真正发请求。
fn chain_proceed(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&chain) = args.first() else {
        return Ok(JValue::Null);
    };
    let request = args.get(1).copied().unwrap_or(JValue::Null);
    let index = map_get(vm, chain, "index")
        .and_then(|value| match value {
            JValue::Int(index) => usize::try_from(index).ok(),
            _ => None,
        })
        .unwrap_or(0);
    run_chain(vm, chain, request, index)
}

/// 从第 `index` 个拦截器开始跑；每个拦截器拿到一个 `Chain`，它的 `proceed` 走向下一个。
fn run_chain(vm: &mut Vm, chain: JValue, request: JValue, index: usize) -> Result<JValue, NatErr> {
    let client = map_get(vm, chain, "client").unwrap_or(JValue::Null);
    let interceptors = interceptors_of(vm, client);
    let Some(&interceptor) = interceptors.get(index) else {
        return network_execute(vm, request);
    };
    let call = map_get(vm, chain, "call").unwrap_or(JValue::Null);
    let next_index = JValue::Int(i32::try_from(index + 1).unwrap_or(i32::MAX));
    let request_key = vm.alloc_string("request");
    let client_key = vm.alloc_string("client");
    let call_key = vm.alloc_string("call");
    let index_key = vm.alloc_string("index");
    let next = map_object(
        vm,
        "Lokhttp3/Interceptor$Chain;",
        vec![
            (request_key, request),
            (client_key, client),
            (call_key, call),
            (index_key, next_index),
        ],
    )?;
    let response = vm
        .invoke_virtual_args(
            interceptor,
            "intercept",
            "(Lokhttp3/Interceptor$Chain;)Lokhttp3/Response;",
            vec![next],
        )
        .map_err(NatErr::Fatal)?;
    Ok(response)
}

fn call_request(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(args
        .first()
        .and_then(|call| map_get(vm, *call, "request"))
        .unwrap_or(JValue::Null))
}

fn response_request(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(args
        .first()
        .and_then(|response| map_get(vm, *response, "request"))
        .unwrap_or(JValue::Null))
}

fn response_headers(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(args
        .first()
        .and_then(|response| map_get(vm, *response, "headers"))
        .unwrap_or(JValue::Null))
}

fn response_body_string(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(args
        .first()
        .and_then(|body| map_get(vm, *body, "body"))
        .unwrap_or_else(|| vm.alloc_string("")))
}

fn response_body_bytes(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = response_body_string(vm, args)?;
    byte_array(vm, vm.str_of_jvalue(text).unwrap_or_default().as_bytes())
}

fn jvalue_text_of(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(
        jvalue_text(vm, args.first().copied().unwrap_or(JValue::Null))
            .map(|text| vm.alloc_string(&text))
            .unwrap_or(JValue::Null),
    )
}

fn http_url_parse(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 0);
    if text.starts_with("http://") || text.starts_with("https://") {
        http_url_of(vm, &text)
    } else {
        Ok(JValue::Null)
    }
}

fn http_url_host(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = jvalue_text(vm, args.first().copied().unwrap_or(JValue::Null)).unwrap_or_default();
    let host = url::Url::parse(&text)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default();
    Ok(vm.alloc_string(&host))
}

fn http_url_encoded_path(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = jvalue_text(vm, args.first().copied().unwrap_or(JValue::Null)).unwrap_or_default();
    let path = url::Url::parse(&text)
        .map(|url| url.path().to_owned())
        .unwrap_or_else(|_| "/".to_owned());
    Ok(vm.alloc_string(&path))
}

fn http_url_query(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = jvalue_text(vm, args.first().copied().unwrap_or(JValue::Null)).unwrap_or_default();
    match url::Url::parse(&text)
        .ok()
        .and_then(|url| url.query().map(str::to_owned))
    {
        Some(query) => Ok(vm.alloc_string(&query)),
        None => Ok(JValue::Null),
    }
}

fn request_url_object(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&request) = args.first() else {
        return Ok(JValue::Null);
    };
    let text = map_get(vm, request, "url")
        .and_then(|value| vm.str_of_jvalue(value))
        .unwrap_or_default();
    http_url_of(vm, &text)
}

fn empty_list(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    object_array(vm, Vec::new())
}

/// 宿主代理服务的基址（如 `http://127.0.0.1:9978/proxy`），由宿主在启动代理时告知。
/// 规则契约里不能写死端口：Android 与其他平台的代理监听可能不同。
static PROXY_BASE: OnceLock<String> = OnceLock::new();

/// 告知站点 `proxyUrl()` 应指向的代理基址；进程内只设一次，之后忽略。
pub fn set_proxy_base(base: &str) {
    let base = base.trim_end_matches('/');
    let _ = PROXY_BASE.set(base.to_owned());
}

/// 站点代理地址的基址；宿主没设过时为空串（此时 `proxyUrl` 拼出的地址不可用，但不会 panic）。
#[must_use]
pub fn proxy_base() -> &'static str {
    PROXY_BASE.get().map_or("", String::as_str)
}

/// 站点 `proxyUrl(Map)` 的地址：基址 + `do=jar` + `siteKey` + 调用方参数。
///
/// `do` / `siteKey` 是保留参数，调用方传了也跳过——否则站点能把请求转到别的站点。
/// 参数顺序保持调用方给出的顺序，便于站点与代理两边对同一地址达成一致。
#[must_use]
pub fn proxy_url(base: &str, site_key: &str, params: &[(String, String)]) -> String {
    let mut pairs: Vec<(String, String)> = vec![
        ("do".to_owned(), "jar".to_owned()),
        ("siteKey".to_owned(), site_key.to_owned()),
    ];
    pairs.extend(
        params
            .iter()
            .filter(|(name, _)| name != "do" && name != "siteKey")
            .cloned(),
    );
    format!("{base}?{}", form_encode(&pairs))
}

/// 弹幕地址 `spider://<siteKey>/<id>`；缺任一半边都是调用方错误。
///
/// # Errors
/// `site_key` 或 `id` 为空。
pub fn danmaku_url(site_key: &str, id: &str) -> Result<String, &'static str> {
    if site_key.is_empty() || id.is_empty() {
        return Err("Danmaku requires a site key and ID");
    }
    Ok(format!("spider://{site_key}/{id}"))
}

/// 读接收者（站点实例）的 `siteKey` 字段。
fn receiver_site_key(vm: &Vm, args: &[JValue]) -> String {
    let Some(JValue::Obj(obj)) = args.first() else {
        return String::new();
    };
    vm.instance_field(*obj, "siteKey")
        .and_then(|value| vm.str_of_jvalue(value))
        .unwrap_or_default()
}

/// 把 Java `Map<String,String>`（dexvm 里是 `Native::Map`）的条目按原顺序读出来。
fn map_entries(vm: &Vm, args: &[JValue], index: usize) -> Vec<(String, String)> {
    let Some(map) = args.get(index).copied() else {
        return Vec::new();
    };
    payload_entries(vm, map)
        .into_iter()
        .map(|(key, value)| {
            let key = vm.str_of_jvalue(key).unwrap_or_default();
            let value = vm.str_of_jvalue(value).unwrap_or_default();
            (key, value)
        })
        .collect()
}

fn spider_proxy_url(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let site_key = receiver_site_key(vm, args);
    let params = map_entries(vm, args, 1);
    let url = proxy_url(proxy_base(), &site_key, &params);
    Ok(vm.alloc_string(&url))
}

fn spider_danmaku_url(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let site_key = receiver_site_key(vm, args);
    let id = text_arg(vm, args, 1);
    match danmaku_url(&site_key, &id) {
        Ok(url) => Ok(vm.alloc_string(&url)),
        Err(message) => Err(NatErr::Throw(vm.throwable_of(ILLEGAL_ARGUMENT, message))),
    }
}

fn spider_danmaku_url_static(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let site_key = text_arg(vm, args, 0);
    let id = text_arg(vm, args, 1);
    match danmaku_url(&site_key, &id) {
        Ok(url) => Ok(vm.alloc_string(&url)),
        Err(message) => Err(NatErr::Throw(vm.throwable_of(ILLEGAL_ARGUMENT, message))),
    }
}

fn false_value(_vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(JValue::Int(0))
}

/// `proxyUrl()` 无参版本：等价于 `proxyUrl(空表)`。
fn spider_proxy_url_no_args(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let site_key = receiver_site_key(vm, args);
    let url = proxy_url(proxy_base(), &site_key, &[]);
    Ok(vm.alloc_string(&url))
}

/// 基类 `proxy(Map)` 的默认实现：与 TV 一致，回 `404 text/plain` 空流（`Object[]{status, mime, stream}`）。
/// 站点自己覆盖这个方法来处理代理请求；宿主的代理服务只会把请求分发给覆盖了它的站点。
fn proxy_not_found(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    let mime = vm.alloc_string("text/plain");
    let stream = byte_array(vm, &[])?;
    object_array(vm, vec![JValue::Int(404), mime, stream])
}

fn http_url_of(vm: &mut Vm, text: &str) -> Result<JValue, NatErr> {
    let key = vm.alloc_string("url");
    let value = vm.alloc_string(text);
    map_object(vm, "Lokhttp3/HttpUrl;", vec![(key, value)])
}

/// `Object[]`：dexvm 用 `Native::Array(ArrayData::Obj)` 表示对象数组。
fn object_array(vm: &mut Vm, items: Vec<JValue>) -> Result<JValue, NatErr> {
    let class = vm
        .ensure_class_by_desc("[Ljava/lang/Object;")
        .map_err(NatErr::Fatal)?;
    Ok(JValue::Obj(vm.arena.alloc(
        class,
        Vec::new(),
        Some(Native::Array(ArrayData::Obj(items))),
    )))
}

fn okhttp_call_execute(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&call) = args.first() else {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "Call 缺少接收者"),
        ));
    };
    let request = map_get(vm, call, "request").unwrap_or(JValue::Null);
    run_chain(vm, call, request, 0)
}

/// 拦截器链末端：按 `Request` 真正发请求（走 pholix-net），结果存进 `Response` Map。
fn network_execute(vm: &mut Vm, request: JValue) -> Result<JValue, NatErr> {
    let call = JValue::Null;
    let url = map_get(vm, request, "url")
        .and_then(|value| vm.str_of_jvalue(value))
        .unwrap_or_default();
    if url.is_empty() {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "okhttp3 请求缺少 url"),
        ));
    }
    let method = map_get(vm, request, "method")
        .and_then(|value| vm.str_of_jvalue(value))
        .unwrap_or_else(|| "GET".to_owned());
    let body = map_get(vm, request, "body").and_then(|value| vm.str_of_jvalue(value));
    let mut headers = BTreeMap::new();
    for (name, value) in payload_entries(vm, request) {
        if let Some(key) = vm.str_of_jvalue(name)
            && let Some(header) = key.strip_prefix("header:")
            && let Some(text) = vm.str_of_jvalue(value)
        {
            headers.insert(header.to_owned(), text);
        }
    }
    let response = match send_response(&method, &url, headers, body) {
        Ok(response) => response,
        Err(message) => {
            return Err(NatErr::Throw(vm.throwable_of(IO_EXCEPTION, message)));
        }
    };
    let mut header_entries = Vec::new();
    for (name, values) in &response.headers {
        for value in values {
            let key = vm.alloc_string(&name.to_ascii_lowercase());
            let text = vm.alloc_string(value);
            header_entries.push((key, text));
        }
    }
    let headers_object = map_object(vm, "Lokhttp3/Headers;", header_entries)?;
    let code_key = vm.alloc_string("code");
    let body_key = vm.alloc_string("body");
    let headers_key = vm.alloc_string("headers");
    let body_value = vm.alloc_string(&response.text());
    let request_key = vm.alloc_string("request");
    let _ = call;
    map_object(
        vm,
        "Lokhttp3/Response;",
        vec![
            (code_key, JValue::Int(i32::from(response.status))),
            (body_key, body_value),
            (headers_key, headers_object),
            (request_key, request),
        ],
    )
}

fn okhttp_response_code(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let code = args
        .first()
        .and_then(|response| map_get(vm, *response, "code"))
        .map_or(0, |value| match value {
            JValue::Int(code) => code,
            _ => 0,
        });
    Ok(JValue::Int(code))
}

fn okhttp_response_successful(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let code = args
        .first()
        .and_then(|response| map_get(vm, *response, "code"))
        .map_or(0, |value| match value {
            JValue::Int(code) => code,
            _ => 0,
        });
    Ok(JValue::Int(i32::from((200..300).contains(&code))))
}

fn okhttp_response_body(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&response) = args.first() else {
        return Ok(JValue::Null);
    };
    let body = match map_get(vm, response, "body") {
        Some(value) => value,
        None => vm.alloc_string(""),
    };
    let key = vm.alloc_string("body");
    map_object(vm, "Lokhttp3/ResponseBody;", vec![(key, body)])
}

fn okhttp_headers_get(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&owner) = args.first() else {
        return Ok(JValue::Null);
    };
    let headers = map_get(vm, owner, "headers").unwrap_or(owner);
    let key = text_arg(vm, args, 1).to_ascii_lowercase();
    match map_get(vm, headers, &key).and_then(|value| vm.str_of_jvalue(value)) {
        Some(text) => Ok(vm.alloc_string(&text)),
        None => Ok(JValue::Null),
    }
}

fn okhttp_headers_get_all(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&owner) = args.first() else {
        return Ok(JValue::Null);
    };
    Ok(map_get(vm, owner, "headers").unwrap_or(JValue::Null))
}

fn okhttp_body_string(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&body) = args.first() else {
        return Ok(vm.alloc_string(""));
    };
    let text = map_get(vm, body, "body")
        .and_then(|value| vm.str_of_jvalue(value))
        .unwrap_or_default();
    Ok(vm.alloc_string(&text))
}

fn okhttp_body_bytes(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&body) = args.first() else {
        return byte_array(vm, &[]);
    };
    let text = map_get(vm, body, "body")
        .and_then(|value| vm.str_of_jvalue(value))
        .unwrap_or_default();
    byte_array(vm, text.as_bytes())
}

// ---- com.google.gson 最小宿主 shim ----
//
// 节点对象以 `Native::Str(自身 JSON 文本)` 存储，所有方法用 serde_json 按需解析，
// 覆盖 `JsonParser.parseString(...).getAsJsonObject()`、`getAsJsonArray`、增强 for 遍历、
// `addProperty`/`add` 与 `Gson.fromJson(text, JsonObject.class)`。

fn json_alloc(vm: &mut Vm, class: &str, value: &serde_json::Value) -> Result<JValue, NatErr> {
    vm.alloc_native(class, Native::Str(value.to_string()))
        .map_err(NatErr::Fatal)
}

fn json_of(vm: &Vm, value: JValue) -> Option<serde_json::Value> {
    let text = vm.str_of_jvalue(value)?;
    serde_json::from_str(&text).ok()
}

fn json_element(vm: &mut Vm, value: &serde_json::Value) -> Result<JValue, NatErr> {
    let class = match value {
        serde_json::Value::Object(_) => "Lcom/google/gson/JsonObject;",
        serde_json::Value::Array(_) => "Lcom/google/gson/JsonArray;",
        _ => "Lcom/google/gson/JsonElement;",
    };
    json_alloc(vm, class, value)
}

fn json_parse(vm: &mut Vm, text: &str) -> Result<serde_json::Value, NatErr> {
    serde_json::from_str(text)
        .map_err(|error| NatErr::Throw(vm.throwable_of(ILLEGAL_ARGUMENT, error.to_string())))
}

fn json_put_payload(vm: &mut Vm, receiver: JValue, value: &serde_json::Value) {
    if let JValue::Obj(id) = receiver
        && let Some(object) = vm.arena.objects.get_mut(id as usize)
    {
        object.native = Some(Native::Str(value.to_string()));
    }
}

fn gson_parse_string(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 0);
    let value = json_parse(vm, &text)?;
    json_element(vm, &value)
}

fn gson_parse_object(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 0);
    let value = json_parse(vm, &text)?;
    match value {
        value @ serde_json::Value::Object(_) => {
            json_alloc(vm, "Lcom/google/gson/JsonObject;", &value)
        }
        _ => Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "JSON 根不是对象"),
        )),
    }
}

fn gson_to_string(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = args
        .first()
        .and_then(|value| vm.str_of_jvalue(*value))
        .unwrap_or_default();
    Ok(vm.alloc_string(&text))
}

fn gson_to_string_arg(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = args
        .get(1)
        .or_else(|| args.first())
        .copied()
        .unwrap_or(JValue::Null);
    let json = jvalue_to_json(vm, value);
    Ok(vm.alloc_string(&json.to_string()))
}

fn gson_to_json_tree(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = args.get(1).copied().unwrap_or(JValue::Null);
    let json = jvalue_to_json(vm, value);
    json_element(vm, &json)
}

/// 反射序列化/反序列化时嵌套对象的最大深度，防止循环引用把宿主栈打爆。
const MAX_JSON_DEPTH: usize = 64;

/// 把 Java 值（字符串/包装类型/List/Map/数组/Gson 节点/普通对象）转成 `serde_json::Value`，
/// 供 `Gson.toJson`/`toJsonTree` 与宿主 JSON 工具复用。
fn jvalue_to_json(vm: &Vm, value: JValue) -> serde_json::Value {
    jvalue_to_json_at(vm, value, 0)
}

fn jvalue_to_json_at(vm: &Vm, value: JValue, depth: usize) -> serde_json::Value {
    if depth >= MAX_JSON_DEPTH {
        return serde_json::Value::Null;
    }
    match value {
        JValue::Null => serde_json::Value::Null,
        JValue::Int(number) => serde_json::json!(number),
        JValue::Long(number) => serde_json::json!(number),
        JValue::Float(number) => f64_to_json(f64::from(number)),
        JValue::Double(number) => f64_to_json(number),
        JValue::Obj(id) => object_to_json_at(vm, id, depth),
    }
}

fn f64_to_json(value: f64) -> serde_json::Value {
    serde_json::Number::from_f64(value).map_or(serde_json::Value::Null, serde_json::Value::Number)
}

fn object_to_json_at(vm: &Vm, id: u32, depth: usize) -> serde_json::Value {
    let Some(object) = vm.arena.objects.get(id as usize) else {
        return serde_json::Value::Null;
    };
    let descriptor = vm
        .classes
        .get(object.class as usize)
        .map(|class| vm.str_of(class.descriptor))
        .unwrap_or_default();
    let Some(native) = &object.native else {
        return reflect_object_to_json(vm, object, depth);
    };
    match native {
        Native::Str(text) => {
            if descriptor == "Ljava/lang/String;" || descriptor == "Ljava/lang/CharSequence;" {
                serde_json::Value::String(text.clone())
            } else {
                serde_json::from_str(text)
                    .unwrap_or_else(|_| serde_json::Value::String(text.clone()))
            }
        }
        Native::StringBuilder(text) => serde_json::Value::String(text.clone()),
        Native::IntBox(number) => serde_json::json!(number),
        Native::LongBox(number) => serde_json::json!(number),
        Native::FloatBox(number) => f64_to_json(f64::from(*number)),
        Native::DoubleBox(number) => f64_to_json(*number),
        Native::BoolBox(flag) => serde_json::Value::Bool(*flag),
        Native::CharBox(character) => serde_json::Value::String(
            char::from_u32(u32::from(*character)).map_or_else(String::new, |ch| ch.to_string()),
        ),
        Native::List(items) | Native::Set(items) => serde_json::Value::Array(
            items
                .iter()
                .map(|item| jvalue_to_json_at(vm, *item, depth + 1))
                .collect(),
        ),
        Native::Map(entries) => {
            let mut map = serde_json::Map::new();
            for (key, item) in entries {
                let key = match jvalue_to_json_at(vm, *key, depth + 1) {
                    serde_json::Value::String(text) => text,
                    other => other.to_string(),
                };
                map.insert(key, jvalue_to_json_at(vm, *item, depth + 1));
            }
            serde_json::Value::Object(map)
        }
        Native::Array(data) => array_to_json(vm, data, depth),
        _ => serde_json::Value::Null,
    }
}

/// 没有宿主 payload 的普通 Java 对象（如插件/宿主 bean）：按实例字段做 Gson 风格反射序列化，
/// 字段名优先取 `@SerializedName`，跳过 `transient`/`synthetic` 与 `$` 开头的字段。
fn reflect_object_to_json(
    vm: &Vm,
    object: &dexvm::vm::object::JObject,
    depth: usize,
) -> serde_json::Value {
    let Some(class) = vm.classes.get(object.class as usize) else {
        return serde_json::Value::Null;
    };
    let class_desc = vm.str_of(class.descriptor);
    let mut map = serde_json::Map::new();
    for (index, (name, ty, access)) in class.instance_fields.iter().enumerate() {
        if access & 0x0080 != 0 || access & 0x1000 != 0 {
            continue;
        }
        let field_name = vm.str_of(*name);
        if field_name.starts_with('$') {
            continue;
        }
        let key = serialized_name(class_desc, field_name).unwrap_or_else(|| field_name.to_owned());
        let field_ty = vm.str_of(*ty);
        let value = object
            .fields
            .get(index)
            .copied()
            .map_or(serde_json::Value::Null, |value| {
                field_value_to_json(vm, field_ty, value, depth + 1)
            });
        map.insert(key, value);
    }
    serde_json::Value::Object(map)
}

/// 实例字段值转换：DEX 把 `boolean`/`char` 与空引用都存在整型寄存器里，
/// 需要按字段类型描述符还原。
fn field_value_to_json(vm: &Vm, ty: &str, value: JValue, depth: usize) -> serde_json::Value {
    if (ty.starts_with('L') || ty.starts_with('[')) && value.is_null_ref() {
        return serde_json::Value::Null;
    }
    match (ty, value) {
        ("Z", JValue::Int(flag)) => serde_json::Value::Bool(flag != 0),
        ("C", JValue::Int(code)) => serde_json::Value::String(
            char::from_u32(u32::try_from(code).unwrap_or(0))
                .map_or_else(String::new, |ch| ch.to_string()),
        ),
        _ => jvalue_to_json_at(vm, value, depth),
    }
}

/// 按 Gson 反射把 JSON 对象填进 Java bean（字段名优先匹配 `@SerializedName`）。
fn json_to_bean(
    vm: &mut Vm,
    desc: &str,
    value: &serde_json::Value,
) -> Result<JValue, dexvm::vm::error::JvmError> {
    let class_id = vm.ensure_class_by_desc(desc)?;
    let instance = vm.alloc_instance(class_id)?;
    fill_bean(vm, instance, class_id, desc, value)?;
    Ok(JValue::Obj(instance))
}

fn fill_bean(
    vm: &mut Vm,
    instance: u32,
    class_id: u32,
    desc: &str,
    value: &serde_json::Value,
) -> Result<(), dexvm::vm::error::JvmError> {
    let Some(map) = value.as_object() else {
        return Ok(());
    };
    let Some(fields) = vm
        .classes
        .get(class_id as usize)
        .map(|class| class.instance_fields.clone())
    else {
        return Ok(());
    };
    for (index, (name, ty, access)) in fields.iter().enumerate() {
        if access & 0x0080 != 0 || access & 0x1000 != 0 {
            continue;
        }
        let field_name = vm.str_of(*name).to_owned();
        if field_name.starts_with('$') {
            continue;
        }
        let key = serialized_name(desc, &field_name).unwrap_or_else(|| field_name.clone());
        let Some(json_value) = map.get(&key).or_else(|| map.get(&field_name)) else {
            continue;
        };
        let field_ty = vm.str_of(*ty).to_owned();
        let converted = match field_signature(desc, &field_name)
            .and_then(|signature| parse_full_type_spec(&signature))
        {
            Some(spec)
                if matches!(
                    field_ty.as_str(),
                    "Ljava/util/List;"
                        | "Ljava/util/ArrayList;"
                        | "Ljava/util/Collection;"
                        | "Ljava/util/Map;"
                        | "Ljava/util/HashMap;"
                        | "Ljava/util/Set;"
                        | "Ljava/util/HashSet;"
                ) =>
            {
                json_to_type(vm, &spec, json_value).map_err(nat_to_jvm)?
            }
            _ => json_to_jvalue(vm, &field_ty, json_value)?,
        };
        if let Some(object) = vm.arena.objects.get_mut(instance as usize)
            && let Some(slot) = object.fields.get_mut(index)
        {
            *slot = converted;
        }
    }
    Ok(())
}

fn nat_to_jvm(error: NatErr) -> dexvm::vm::error::JvmError {
    match error {
        NatErr::Fatal(error) => error,
        NatErr::Throw(_) => dexvm::vm::error::JvmError::Fatal("JSON 值转换失败".into()),
    }
}

fn json_to_jvalue(
    vm: &mut Vm,
    ty: &str,
    value: &serde_json::Value,
) -> Result<JValue, dexvm::vm::error::JvmError> {
    if value.is_null() {
        return Ok(JValue::Null);
    }
    match ty {
        "Ljava/lang/String;" | "Ljava/lang/CharSequence;" => Ok(match value {
            serde_json::Value::String(text) => vm.alloc_string(text),
            other => vm.alloc_string(&other.to_string()),
        }),
        "Z" => Ok(JValue::Int(i32::from(value.as_bool().unwrap_or(false)))),
        "I" | "S" | "B" => Ok(JValue::Int(
            value
                .as_i64()
                .and_then(|number| i32::try_from(number).ok())
                .unwrap_or(0),
        )),
        "J" => Ok(JValue::Long(value.as_i64().unwrap_or(0))),
        "F" => Ok(JValue::Float(value.as_f64().unwrap_or(0.0) as f32)),
        "D" => Ok(JValue::Double(value.as_f64().unwrap_or(0.0))),
        "Ljava/util/List;" | "Ljava/util/ArrayList;" | "Ljava/util/Collection;" => match value {
            serde_json::Value::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(json_element(vm, item).map_err(nat_to_jvm)?);
                }
                Ok(vm
                    .alloc_native("Ljava/util/ArrayList;", Native::List(out))
                    .map_err(NatErr::Fatal)
                    .map_err(nat_to_jvm)?)
            }
            _ => Ok(JValue::Null),
        },
        "Ljava/util/Map;" | "Ljava/util/HashMap;" | "Ljava/util/LinkedHashMap;" => match value {
            serde_json::Value::Object(object) => {
                let mut out = Vec::with_capacity(object.len());
                for (name, item) in object {
                    let key = vm.alloc_string(name);
                    let item = json_element(vm, item).map_err(nat_to_jvm)?;
                    out.push((key, item));
                }
                Ok(vm
                    .alloc_native("Ljava/util/HashMap;", Native::Map(out))
                    .map_err(NatErr::Fatal)
                    .map_err(nat_to_jvm)?)
            }
            _ => Ok(JValue::Null),
        },
        "Ljava/util/Set;" | "Ljava/util/HashSet;" => match value {
            serde_json::Value::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(json_element(vm, item).map_err(nat_to_jvm)?);
                }
                Ok(vm
                    .alloc_native("Ljava/util/HashSet;", Native::Set(out))
                    .map_err(NatErr::Fatal)
                    .map_err(nat_to_jvm)?)
            }
            _ => Ok(JValue::Null),
        },
        _ if ty.starts_with("Lcom/google/gson/") => match value {
            serde_json::Value::Object(_) | serde_json::Value::Array(_) => {
                json_element(vm, value).map_err(nat_to_jvm)
            }
            _ => json_alloc(vm, "Lcom/google/gson/JsonPrimitive;", value).map_err(nat_to_jvm),
        },
        _ if ty.starts_with('L') => match json_to_bean(vm, ty, value) {
            Ok(bean) => Ok(bean),
            Err(_) => Ok(JValue::Null),
        },
        _ => Ok(JValue::Null),
    }
}

fn array_to_json(vm: &Vm, data: &ArrayData, depth: usize) -> serde_json::Value {
    match data {
        ArrayData::Byte(items) => serde_json::json!(items),
        ArrayData::Char(items) => serde_json::json!(items),
        ArrayData::Short(items) => serde_json::json!(items),
        ArrayData::Int(items) => serde_json::json!(items),
        ArrayData::Long(items) => serde_json::json!(items),
        ArrayData::Float(items) => serde_json::Value::Array(
            items
                .iter()
                .map(|item| f64_to_json(f64::from(*item)))
                .collect(),
        ),
        ArrayData::Double(items) => {
            serde_json::Value::Array(items.iter().map(|item| f64_to_json(*item)).collect())
        }
        ArrayData::Bool(items) => serde_json::json!(items),
        ArrayData::Obj(items) => serde_json::Value::Array(
            items
                .iter()
                .map(|item| jvalue_to_json_at(vm, *item, depth + 1))
                .collect(),
        ),
    }
}

fn gson_init_null(_vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    Ok(JValue::Null)
}

fn gson_init_object(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    if let Some(&receiver) = args.first() {
        json_put_payload(
            vm,
            receiver,
            &serde_json::Value::Object(serde_json::Map::new()),
        );
    }
    Ok(JValue::Null)
}

fn gson_init_array(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    if let Some(&receiver) = args.first() {
        json_put_payload(vm, receiver, &serde_json::Value::Array(Vec::new()));
    }
    Ok(JValue::Null)
}

fn gson_init_primitive_string(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    if let Some(&receiver) = args.first() {
        let text = text_arg(vm, args, 1);
        json_put_payload(vm, receiver, &serde_json::Value::String(text));
    }
    Ok(JValue::Null)
}

fn gson_init_primitive_value(vm: &mut Vm, args: &[JValue]) {
    if let Some(&receiver) = args.first() {
        let value = args
            .get(1)
            .map_or(serde_json::Value::Null, |item| json_from_jvalue(vm, *item));
        json_put_payload(vm, receiver, &value);
    }
}

fn gson_init_primitive_number(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    gson_init_primitive_value(vm, args);
    Ok(JValue::Null)
}

fn gson_init_primitive_boolean(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    gson_init_primitive_value(vm, args);
    Ok(JValue::Null)
}

fn gson_element_string(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(vm.alloc_string(""));
    };
    let text = match json_of(vm, receiver) {
        Some(serde_json::Value::String(text)) => text,
        Some(serde_json::Value::Null) => "null".to_owned(),
        Some(value) => value.to_string(),
        None => vm.str_of_jvalue(receiver).unwrap_or_default(),
    };
    Ok(vm.alloc_string(&text))
}

fn gson_number(vm: &Vm, receiver: JValue) -> f64 {
    match json_of(vm, receiver) {
        Some(serde_json::Value::Number(number)) => number.as_f64().unwrap_or(0.0),
        Some(serde_json::Value::String(text)) => text.trim().parse().unwrap_or(0.0),
        Some(serde_json::Value::Bool(flag)) => f64::from(i32::from(flag)),
        _ => 0.0,
    }
}

fn gson_element_int(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = args.first().copied().unwrap_or(JValue::Null);
    #[expect(clippy::cast_possible_truncation, reason = "Java int 语义即截断")]
    let number = gson_number(vm, value) as i32;
    Ok(JValue::Int(number))
}

fn gson_element_long(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = args.first().copied().unwrap_or(JValue::Null);
    #[expect(clippy::cast_possible_truncation, reason = "Java long 语义即截断")]
    let number = gson_number(vm, value) as i64;
    Ok(JValue::Long(number))
}

fn gson_element_double(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = args.first().copied().unwrap_or(JValue::Null);
    Ok(JValue::Double(gson_number(vm, value)))
}

fn gson_element_boolean(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = args.first().copied().unwrap_or(JValue::Null);
    let flag = match json_of(vm, value) {
        Some(serde_json::Value::Bool(flag)) => flag,
        Some(serde_json::Value::Number(number)) => number.as_f64().unwrap_or(0.0) != 0.0,
        Some(serde_json::Value::String(text)) => text.eq_ignore_ascii_case("true"),
        _ => false,
    };
    Ok(JValue::Int(i32::from(flag)))
}

fn gson_element_object(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    match json_of(vm, receiver) {
        Some(value @ serde_json::Value::Object(_)) => {
            json_alloc(vm, "Lcom/google/gson/JsonObject;", &value)
        }
        _ => Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "不是 JSON 对象"),
        )),
    }
}

fn gson_element_array(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    match json_of(vm, receiver) {
        Some(value @ serde_json::Value::Array(_)) => {
            json_alloc(vm, "Lcom/google/gson/JsonArray;", &value)
        }
        _ => Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "不是 JSON 数组"),
        )),
    }
}

fn gson_element_primitive(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let value = json_of(vm, receiver).unwrap_or(serde_json::Value::Null);
    json_alloc(vm, "Lcom/google/gson/JsonPrimitive;", &value)
}

fn gson_element_is_object(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = args.first().copied().unwrap_or(JValue::Null);
    let flag = matches!(json_of(vm, value), Some(serde_json::Value::Object(_)));
    Ok(JValue::Int(i32::from(flag)))
}

fn gson_element_is_array(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = args.first().copied().unwrap_or(JValue::Null);
    let flag = matches!(json_of(vm, value), Some(serde_json::Value::Array(_)));
    Ok(JValue::Int(i32::from(flag)))
}

fn gson_element_is_null(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = args.first().copied().unwrap_or(JValue::Null);
    let flag = matches!(json_of(vm, value), Some(serde_json::Value::Null));
    Ok(JValue::Int(i32::from(flag)))
}

fn gson_element_is_primitive(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = args.first().copied().unwrap_or(JValue::Null);
    let flag = matches!(
        json_of(vm, value),
        Some(
            serde_json::Value::String(_)
                | serde_json::Value::Number(_)
                | serde_json::Value::Bool(_)
        )
    );
    Ok(JValue::Int(i32::from(flag)))
}

fn gson_object_member(vm: &Vm, receiver: JValue, key: &str) -> Option<serde_json::Value> {
    match json_of(vm, receiver)? {
        serde_json::Value::Object(map) => map.get(key).cloned(),
        _ => None,
    }
}

fn gson_object_get(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let key = text_arg(vm, args, 1);
    match gson_object_member(vm, receiver, &key) {
        Some(value) => json_element(vm, &value),
        None => Ok(JValue::Null),
    }
}

fn gson_object_get_object(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let key = text_arg(vm, args, 1);
    match gson_object_member(vm, receiver, &key) {
        Some(value @ serde_json::Value::Object(_)) => {
            json_alloc(vm, "Lcom/google/gson/JsonObject;", &value)
        }
        _ => Err(NatErr::Throw(vm.throwable_of(
            ILLEGAL_ARGUMENT,
            format!("字段 {key} 不是 JSON 对象"),
        ))),
    }
}

fn gson_object_get_array(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let key = text_arg(vm, args, 1);
    match gson_object_member(vm, receiver, &key) {
        Some(value @ serde_json::Value::Array(_)) => {
            json_alloc(vm, "Lcom/google/gson/JsonArray;", &value)
        }
        _ => Err(NatErr::Throw(vm.throwable_of(
            ILLEGAL_ARGUMENT,
            format!("字段 {key} 不是 JSON 数组"),
        ))),
    }
}

fn gson_object_has(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Int(0));
    };
    let key = text_arg(vm, args, 1);
    Ok(JValue::Int(i32::from(
        gson_object_member(vm, receiver, &key).is_some(),
    )))
}

fn gson_size(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let value = args.first().copied().unwrap_or(JValue::Null);
    let size = match json_of(vm, value) {
        Some(serde_json::Value::Object(map)) => map.len(),
        Some(serde_json::Value::Array(items)) => items.len(),
        _ => 0,
    };
    Ok(JValue::Int(i32::try_from(size).unwrap_or(i32::MAX)))
}

fn gson_object_add_string(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let key = text_arg(vm, args, 1);
    let value = text_arg(vm, args, 2);
    gson_object_insert(vm, receiver, &key, serde_json::Value::String(value))
}

fn json_from_jvalue(vm: &Vm, value: JValue) -> serde_json::Value {
    match value {
        JValue::Int(number) => serde_json::Value::from(number),
        JValue::Long(number) => serde_json::Value::from(number),
        JValue::Float(number) => serde_json::Value::from(number),
        JValue::Double(number) => serde_json::Value::from(number),
        JValue::Null => serde_json::Value::Null,
        JValue::Obj(_) => match vm.payload_of(value) {
            Some(Native::IntBox(number)) => serde_json::Value::from(number),
            Some(Native::LongBox(number)) => serde_json::Value::from(number),
            Some(Native::FloatBox(number)) => serde_json::Value::from(number),
            Some(Native::DoubleBox(number)) => serde_json::Value::from(number),
            Some(Native::BoolBox(flag)) => serde_json::Value::from(flag),
            Some(Native::Str(text)) => {
                serde_json::from_str(&text).unwrap_or(serde_json::Value::String(text))
            }
            _ => serde_json::Value::Null,
        },
    }
}

fn gson_object_add_value(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let key = text_arg(vm, args, 1);
    let value = args
        .get(2)
        .map_or(serde_json::Value::Null, |item| json_from_jvalue(vm, *item));
    gson_object_insert(vm, receiver, &key, value)
}

fn gson_object_add_element(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let key = text_arg(vm, args, 1);
    let value = args
        .get(2)
        .and_then(|item| json_of(vm, *item))
        .unwrap_or(serde_json::Value::Null);
    gson_object_insert(vm, receiver, &key, value)
}

fn gson_object_insert(
    vm: &mut Vm,
    receiver: JValue,
    key: &str,
    value: serde_json::Value,
) -> Result<JValue, NatErr> {
    let mut object = match json_of(vm, receiver) {
        Some(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    object.insert(key.to_owned(), value);
    json_put_payload(vm, receiver, &serde_json::Value::Object(object));
    Ok(receiver)
}

fn gson_object_remove(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let key = text_arg(vm, args, 1);
    let mut object = match json_of(vm, receiver) {
        Some(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    let removed = object.remove(&key);
    json_put_payload(vm, receiver, &serde_json::Value::Object(object));
    match removed {
        Some(value) => json_element(vm, &value),
        None => Ok(JValue::Null),
    }
}

fn gson_object_key_set(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let keys: Vec<JValue> = match json_of(vm, receiver) {
        Some(serde_json::Value::Object(map)) => map
            .keys()
            .map(|key| vm.alloc_string(key))
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    vm.alloc_native("Ljava/util/HashSet;", Native::Set(keys))
        .map_err(NatErr::Fatal)
}

fn gson_array_items(vm: &Vm, receiver: JValue) -> Vec<serde_json::Value> {
    match json_of(vm, receiver) {
        Some(serde_json::Value::Array(items)) => items,
        _ => Vec::new(),
    }
}

fn gson_array_index(args: &[JValue]) -> Option<usize> {
    match args.get(1) {
        Some(JValue::Int(index)) if *index >= 0 => Some(*index as usize),
        _ => None,
    }
}

fn gson_array_get(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let items = gson_array_items(vm, receiver);
    match gson_array_index(args).and_then(|index| items.get(index)) {
        Some(value) => json_element(vm, value),
        None => Ok(JValue::Null),
    }
}

fn gson_array_get_object(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let items = gson_array_items(vm, receiver);
    match gson_array_index(args).and_then(|index| items.get(index)) {
        Some(value @ serde_json::Value::Object(_)) => {
            json_alloc(vm, "Lcom/google/gson/JsonObject;", value)
        }
        _ => Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "数组元素不是 JSON 对象"),
        )),
    }
}

fn gson_array_get_array(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let items = gson_array_items(vm, receiver);
    match gson_array_index(args).and_then(|index| items.get(index)) {
        Some(value @ serde_json::Value::Array(_)) => {
            json_alloc(vm, "Lcom/google/gson/JsonArray;", value)
        }
        _ => Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "数组元素不是 JSON 数组"),
        )),
    }
}

fn gson_array_add(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let item = args
        .get(1)
        .and_then(|value| json_of(vm, *value))
        .unwrap_or(serde_json::Value::Null);
    let mut items = gson_array_items(vm, receiver);
    items.push(item);
    json_put_payload(vm, receiver, &serde_json::Value::Array(items));
    Ok(receiver)
}

fn gson_array_add_scalar(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let item = args.get(1).map_or(serde_json::Value::Null, |value| {
        json_from_jvalue(vm, *value)
    });
    let mut items = gson_array_items(vm, receiver);
    items.push(item);
    json_put_payload(vm, receiver, &serde_json::Value::Array(items));
    Ok(receiver)
}

fn gson_array_iterator(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let items = gson_array_items(vm, receiver);
    let mut elements = Vec::with_capacity(items.len());
    for item in &items {
        elements.push(json_element(vm, item)?);
    }
    let list = vm
        .alloc_native("Ljava/util/ArrayList;", Native::List(elements))
        .map_err(NatErr::Fatal)?;
    let JValue::Obj(list_id) = list else {
        return Ok(JValue::Null);
    };
    vm.alloc_native(
        "Ljava/util/Iterator;",
        Native::Iter(dexvm::vm::object::IterKind::List {
            list: list_id,
            idx: 0,
        }),
    )
    .map_err(NatErr::Fatal)
}

fn gson_from_json_class(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 1);
    let value = json_parse(vm, &text)?;
    let class_desc = args.get(2).and_then(|class| match vm.payload_of(*class) {
        Some(Native::ClassObj(dexvm::vm::object::ClassOrPrim::Class(id))) => vm
            .classes
            .get(id as usize)
            .map(|class| vm.str_of(class.descriptor).to_owned()),
        _ => None,
    });
    gson_convert(vm, class_desc.as_deref(), &value)
}

fn gson_convert(
    vm: &mut Vm,
    class_desc: Option<&str>,
    value: &serde_json::Value,
) -> Result<JValue, NatErr> {
    match (class_desc, value) {
        (Some("Lcom/google/gson/JsonObject;"), value @ serde_json::Value::Object(_)) => {
            json_alloc(vm, "Lcom/google/gson/JsonObject;", value)
        }
        (Some("Lcom/google/gson/JsonArray;"), value @ serde_json::Value::Array(_)) => {
            json_alloc(vm, "Lcom/google/gson/JsonArray;", value)
        }
        (Some("Ljava/lang/String;"), serde_json::Value::String(text)) => Ok(vm.alloc_string(text)),
        (Some(desc), value) if desc.starts_with('L') && !desc.starts_with("Lcom/google/gson/") => {
            match json_to_bean(vm, desc, value) {
                Ok(bean) => Ok(bean),
                Err(_) => json_element(vm, value),
            }
        }
        _ => json_element(vm, value),
    }
}

fn gson_from_json_type(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 1);
    let value = json_parse(vm, &text)?;
    match args.get(2).and_then(|value| type_spec_of(vm, *value)) {
        Some(spec) => json_to_type(vm, &spec, &value),
        None => json_element(vm, &value),
    }
}

fn gson_from_json_element_class(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(value) = args.get(1).and_then(|value| json_of(vm, *value)) else {
        return Ok(JValue::Null);
    };
    let class_desc = args.get(2).and_then(|class| match vm.payload_of(*class) {
        Some(Native::ClassObj(dexvm::vm::object::ClassOrPrim::Class(id))) => vm
            .classes
            .get(id as usize)
            .map(|class| vm.str_of(class.descriptor).to_owned()),
        _ => None,
    });
    gson_convert(vm, class_desc.as_deref(), &value)
}

fn gson_from_json_element_type(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(value) = args.get(1).and_then(|value| json_of(vm, *value)) else {
        return Ok(JValue::Null);
    };
    match args.get(2).and_then(|value| type_spec_of(vm, *value)) {
        Some(spec) => json_to_type(vm, &spec, &value),
        None => json_element(vm, &value),
    }
}

// ---- Gson `TypeToken` / `java.lang.reflect.Type` ----
//
// TypeToken 实例以 `Native::Str` 承载 JSON 化的类型描述：`{"raw":"Ljava/util/List;","args":[...]}`；
// `getType()` 返回实例本身（`TypeToken` 在 `dex.rs::link_host_classes` 里标记为 implements
// `java.lang.reflect.Type`）。匿名子类 `new TypeToken<List<X>>() {}` 的泛型参数从类的
// `dalvik/annotation/Signature` 读（dexvm 的 `generic_signature`）。

const TYPE_TOKEN_CLASS: &str = "Lcom/google/gson/reflect/TypeToken;";

#[derive(Clone)]
struct TypeSpec {
    raw: String,
    args: Vec<TypeSpec>,
}

fn object_type_spec() -> TypeSpec {
    TypeSpec {
        raw: "Ljava/lang/Object;".to_owned(),
        args: Vec::new(),
    }
}

fn string_type_spec() -> TypeSpec {
    TypeSpec {
        raw: "Ljava/lang/String;".to_owned(),
        args: Vec::new(),
    }
}

/// 解析 JVM 泛型签名里的一个类型（`L...;`、`[...`、原始类型、`T...;`、`*`），返回剩余输入。
fn parse_type_spec(input: &str) -> Option<(TypeSpec, &str)> {
    let bytes = input.as_bytes();
    match *bytes.first()? {
        b'L' => {
            let mut depth = 0_usize;
            let mut arguments_start = None;
            let mut arguments_end = None;
            let mut index = 1;
            while index < bytes.len() {
                match bytes[index] {
                    b'<' => {
                        if depth == 0 && arguments_start.is_none() {
                            arguments_start = Some(index);
                        }
                        depth += 1;
                    }
                    b'>' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 && arguments_start.is_some() && arguments_end.is_none() {
                            arguments_end = Some(index);
                        }
                    }
                    b';' if depth == 0 => {
                        let name = &input[1..arguments_start.unwrap_or(index)];
                        let mut args = Vec::new();
                        if let Some(start) = arguments_start {
                            let end = arguments_end?;
                            let mut cursor = &input[start + 1..end];
                            while !cursor.is_empty() {
                                let (argument, rest) = parse_type_spec(cursor)?;
                                args.push(argument);
                                cursor = rest;
                            }
                        }
                        return Some((
                            TypeSpec {
                                raw: format!("L{name};"),
                                args,
                            },
                            &input[index + 1..],
                        ));
                    }
                    _ => {}
                }
                index += 1;
            }
            None
        }
        b'[' => {
            let (inner, rest) = parse_type_spec(&input[1..])?;
            Some((
                TypeSpec {
                    raw: format!("[{}", inner.raw),
                    args: Vec::new(),
                },
                rest,
            ))
        }
        b'T' => {
            let end = input.find(';')?;
            Some((object_type_spec(), &input[end + 1..]))
        }
        b'*' => Some((object_type_spec(), &input[1..])),
        b'+' | b'-' => parse_type_spec(&input[1..]),
        other => {
            let ch = char::from(other);
            if "ZBCSIJFD".contains(ch) {
                Some((
                    TypeSpec {
                        raw: ch.to_string(),
                        args: Vec::new(),
                    },
                    &input[1..],
                ))
            } else {
                None
            }
        }
    }
}

fn parse_full_type_spec(input: &str) -> Option<TypeSpec> {
    parse_type_spec(input.trim()).map(|(spec, _)| spec)
}

fn type_spec_json(spec: &TypeSpec) -> String {
    let args: Vec<serde_json::Value> = spec
        .args
        .iter()
        .map(|argument| serde_json::Value::String(type_spec_json(argument)))
        .collect();
    serde_json::json!({ "raw": spec.raw, "args": args }).to_string()
}

fn type_spec_from_json(text: &str) -> Option<TypeSpec> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let raw = value.get("raw")?.as_str()?.to_owned();
    let args = value
        .get("args")
        .and_then(serde_json::Value::as_array)
        .map(|args| {
            args.iter()
                .filter_map(|argument| type_spec_from_json(argument.as_str()?))
                .collect()
        })
        .unwrap_or_default();
    Some(TypeSpec { raw, args })
}

fn type_spec_of(vm: &Vm, value: JValue) -> Option<TypeSpec> {
    match vm.payload_of(value)? {
        Native::ClassObj(dexvm::vm::object::ClassOrPrim::Class(id)) => {
            vm.classes.get(id as usize).map(|class| TypeSpec {
                raw: vm.str_of(class.descriptor).to_owned(),
                args: Vec::new(),
            })
        }
        Native::ClassObj(dexvm::vm::object::ClassOrPrim::Primitive(code)) => Some(TypeSpec {
            raw: char::from(code).to_string(),
            args: Vec::new(),
        }),
        Native::Str(text) => type_spec_from_json(&text),
        _ => None,
    }
}

fn type_token_alloc(vm: &mut Vm, spec: &TypeSpec) -> Result<JValue, NatErr> {
    vm.alloc_native(TYPE_TOKEN_CLASS, Native::Str(type_spec_json(spec)))
        .map_err(NatErr::Fatal)
}

fn type_token_init(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let spec = vm
        .object_class(receiver)
        .and_then(|class| vm.generic_signature(class))
        .and_then(|signature| {
            let start = signature.find('<')? + 1;
            let end = signature.rfind('>')?;
            (end > start).then(|| parse_full_type_spec(&signature[start..end]))?
        })
        .unwrap_or_else(object_type_spec);
    set_payload(vm, receiver, Native::Str(type_spec_json(&spec)));
    Ok(JValue::Null)
}

fn type_token_parameterized(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let raw = args
        .first()
        .and_then(|value| type_spec_of(vm, *value))
        .unwrap_or_else(object_type_spec);
    let mut type_args = Vec::new();
    if let Some(&arguments) = args.get(1)
        && let Some(Native::Array(ArrayData::Obj(items))) = vm.payload_of(arguments)
    {
        for item in items {
            if let Some(spec) = type_spec_of(vm, item) {
                type_args.push(spec);
            }
        }
    }
    type_token_alloc(
        vm,
        &TypeSpec {
            raw: raw.raw,
            args: type_args,
        },
    )
}

fn type_token_get(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let spec = args
        .first()
        .and_then(|value| type_spec_of(vm, *value))
        .unwrap_or_else(object_type_spec);
    type_token_alloc(vm, &spec)
}

fn json_to_type(vm: &mut Vm, spec: &TypeSpec, value: &serde_json::Value) -> Result<JValue, NatErr> {
    match spec.raw.as_str() {
        "Ljava/util/List;" | "Ljava/util/ArrayList;" | "Ljava/util/Collection;" => {
            let Some(items) = value.as_array() else {
                return Ok(JValue::Null);
            };
            let element = spec.args.first().cloned().unwrap_or_else(object_type_spec);
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(json_to_type(vm, &element, item)?);
            }
            vm.alloc_native("Ljava/util/ArrayList;", Native::List(out))
                .map_err(NatErr::Fatal)
        }
        "Ljava/util/Map;" | "Ljava/util/HashMap;" | "Ljava/util/LinkedHashMap;" => {
            let Some(object) = value.as_object() else {
                return Ok(JValue::Null);
            };
            let key = spec.args.first().cloned().unwrap_or_else(string_type_spec);
            let item = spec.args.get(1).cloned().unwrap_or_else(object_type_spec);
            let mut out = Vec::with_capacity(object.len());
            for (name, entry) in object {
                let key_value = json_to_type(vm, &key, &serde_json::Value::String(name.clone()))?;
                let item_value = json_to_type(vm, &item, entry)?;
                out.push((key_value, item_value));
            }
            vm.alloc_native("Ljava/util/HashMap;", Native::Map(out))
                .map_err(NatErr::Fatal)
        }
        "Ljava/util/Set;" | "Ljava/util/HashSet;" | "Ljava/util/LinkedHashSet;" => {
            let Some(items) = value.as_array() else {
                return Ok(JValue::Null);
            };
            let element = spec.args.first().cloned().unwrap_or_else(object_type_spec);
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(json_to_type(vm, &element, item)?);
            }
            vm.alloc_native("Ljava/util/HashSet;", Native::Set(out))
                .map_err(NatErr::Fatal)
        }
        "Ljava/lang/Object;" => json_element(vm, value),
        other => json_to_jvalue(vm, other, value).map_err(NatErr::Fatal),
    }
}

// ---- CatVod 宿主工具：Crypto / Net / Local / UriUtil ----
//
// 真实插件（`csp_Demo`/`csp_AList`/`csp_MQi` 等）除 `Json` 外还依赖
// `com.github.catvod.utils.Crypto`、`com.github.catvod.net.Net`、`utils.Local` 与 `utils.UriUtil`。
// Crypto 走共享的 `pholix_spider::crypto`（与 JS 宿主桥同一套实现）；Net 的文本/JSON 请求走
// `pholix-net`（与 okhttp shim 共用客户端和 cookie jar），`NetOptions` 的 JSON 请求选项按
// `NetRequest` 规则解析（method/headers/body/data/postType/params/timeout/redirect/buffer）；
// `NetOptions` 与 `Net$Result` 以宿主类暴露给插件，`request`/`batch`/`map`/`reqParts` 提供同步高级面；
// Local 是工作线程内的内存键值表（插件生命周期内有效，不落盘）；UriUtil 只做 RFC 3986 解析。

const CRYPTO_CLASS: &str = "Lcom/github/catvod/utils/Crypto;";
const NET_CLASS: &str = "Lcom/github/catvod/net/Net;";
const NET_OPTIONS_CLASS: &str = "Lcom/github/catvod/net/NetOptions;";
/// `Net$Result` 宿主类：插件直接读公开字段（`code`/`headers`/`body`/`error`）。
pub const NET_RESULT_CLASS: &str = "Lcom/github/catvod/net/Net$Result;";
/// `Net$Result` 的公开实例字段（名称, 类型描述符），由 `dex.rs::link_net_result_fields` 注入。
pub const NET_RESULT_FIELDS: &[(&str, &str)] = &[
    ("code", "Ljava/lang/Object;"),
    ("headers", "Ljava/util/Map;"),
    ("body", "[B"),
    ("error", "Ljava/lang/String;"),
];
const NET_RESULT_ARRAY_CLASS: &str = "[Lcom/github/catvod/net/Net$Result;";
const NET_MAPPER_CLASS: &str = "Lcom/github/catvod/net/Net$Mapper;";
const NET_COOKIES_CLASS: &str = "Lcom/github/catvod/net/Net$Cookies;";
const LOCAL_CLASS: &str = "Lcom/github/catvod/utils/Local;";
const URI_UTIL_CLASS: &str = "Lcom/github/catvod/utils/UriUtil;";
/// `com.github.catvod.utils.Util` 宿主类（静态字段由 `dex.rs::link_util_fields` 注入）。
pub const UTIL_CLASS: &str = "Lcom/github/catvod/utils/Util;";
pub const UTIL_OKHTTP: &str = "okhttp/5.5.1";
pub const UTIL_CHROME: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/151.0.0.0 Safari/537.36";
/// `Base64.DEFAULT | Base64.URL_SAFE | Base64.NO_WRAP`。
pub const UTIL_URL_SAFE: i32 = 10;
const ILLEGAL_STATE: &str = "Ljava/lang/IllegalStateException;";
const MESSAGE_DIGEST_CLASS: &str = "Ljava/security/MessageDigest;";
const NET_METHODS: &[&str] = &[
    "GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "PROPFIND", "SEARCH",
];
const NET_POST_TYPES: &[&str] = &["json", "form", "form-data"];
const NET_CLOSED_KEY: &str = "closed";
const NET_CACHE_PREFIX: &str = "k:";
const NET_MULTIPART_BOUNDARY: &str = "----pholixFormBoundary";

thread_local! {
    /// `Local` 宿主的内存键值表（`<site>\0<key>` → JSON 文本）。
    static LOCAL_STORE: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

pub static CATVOD_NET_NATIVES: &[NativeEntry] = &[
    // com.github.catvod.utils.Crypto
    entry(CRYPTO_CLASS, "<init>", "()V", true, null),
    entry(
        CRYPTO_CLASS,
        "md5",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        crypto_md5,
    ),
    entry(
        CRYPTO_CLASS,
        "sha256",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        crypto_sha256,
    ),
    entry(
        CRYPTO_CLASS,
        "randomUrlSafe",
        "(I)Ljava/lang/String;",
        false,
        crypto_random_url_safe,
    ),
    entry(
        CRYPTO_CLASS,
        "aes",
        "(Ljava/lang/String;ZLjava/lang/String;ZLjava/lang/String;Ljava/lang/String;Z)Ljava/lang/String;",
        false,
        crypto_aes,
    ),
    entry(
        CRYPTO_CLASS,
        "des",
        "(Ljava/lang/String;ZLjava/lang/String;ZLjava/lang/String;Ljava/lang/String;Z)Ljava/lang/String;",
        false,
        crypto_des,
    ),
    entry(
        CRYPTO_CLASS,
        "rsa",
        "(Ljava/lang/String;ZZLjava/lang/String;ZLjava/lang/String;Z)Ljava/lang/String;",
        false,
        crypto_rsa,
    ),
    entry(
        CRYPTO_CLASS,
        "decryptAesCbc",
        "([B[B[B)[B",
        false,
        crypto_decrypt_aes_cbc,
    ),
    entry(
        CRYPTO_CLASS,
        "newDigest",
        "(Ljava/lang/String;)Ljava/security/MessageDigest;",
        false,
        crypto_new_digest,
    ),
    // com.github.catvod.net.Net：最小可用面（文本/JSON 请求、cookie、缓存、sleep、session）。
    entry(NET_CLASS, "<init>", "()V", true, net_init),
    entry(
        NET_CLASS,
        "<init>",
        "(Lcom/github/catvod/net/Net$Cookies;)V",
        true,
        net_init,
    ),
    entry(
        NET_CLASS,
        "<init>",
        "(Lcom/github/catvod/net/Net$Cookies;Ljava/lang/String;)V",
        true,
        net_init,
    ),
    entry(
        NET_CLASS,
        "get",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        net_get,
    ),
    entry(
        NET_CLASS,
        "get",
        "(Ljava/lang/String;Ljava/util/Map;)Ljava/lang/String;",
        true,
        net_get_headers,
    ),
    entry(
        NET_CLASS,
        "get",
        "(Ljava/lang/String;I)Ljava/lang/String;",
        true,
        net_get_timeout,
    ),
    entry(
        NET_CLASS,
        "post",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        true,
        net_post,
    ),
    entry(
        NET_CLASS,
        "post",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/util/Map;)Ljava/lang/String;",
        true,
        net_post,
    ),
    entry(
        NET_CLASS,
        "req",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        true,
        net_req,
    ),
    entry(
        NET_CLASS,
        "json",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        true,
        net_json,
    ),
    entry(
        NET_CLASS,
        "jsonText",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        true,
        net_json_text,
    ),
    entry(NET_CLASS, "sleep", "(J)V", true, net_sleep),
    entry(
        NET_CLASS,
        "getCookie",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        net_get_cookie,
    ),
    entry(
        NET_CLASS,
        "setCookie",
        "(Ljava/lang/String;Ljava/lang/String;)Z",
        true,
        net_set_cookie,
    ),
    entry(
        NET_CLASS,
        "session",
        "()Lcom/github/catvod/net/Net;",
        true,
        net_session,
    ),
    entry(NET_CLASS, "close", "()V", true, net_close),
    entry(
        NET_CLASS,
        "peek",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        net_peek,
    ),
    entry(
        NET_CLASS,
        "cached",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/util/concurrent/Callable;)Ljava/lang/String;",
        true,
        net_cached,
    ),
    entry(
        NET_CLASS,
        "refresh",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/util/concurrent/Callable;)V",
        true,
        net_refresh,
    ),
    entry(NET_CLASS, "clearCache", "()V", true, net_clear_cache_all),
    entry(
        NET_CLASS,
        "clearCache",
        "(Ljava/lang/String;)V",
        true,
        net_clear_cache_key,
    ),
    entry(
        NET_CLASS,
        "invalidateCache",
        "(Ljava/lang/String;Ljava/lang/String;)Z",
        true,
        net_invalidate_cache,
    ),
    entry(
        NET_CLASS,
        "request",
        "(Ljava/lang/String;Lcom/github/catvod/net/NetOptions;)Lcom/github/catvod/net/Net$Result;",
        true,
        net_request,
    ),
    entry(
        NET_CLASS,
        "batch",
        "(Ljava/lang/String;)[Lcom/github/catvod/net/Net$Result;",
        true,
        net_batch,
    ),
    entry(
        NET_CLASS,
        "batch",
        "(Ljava/lang/String;I)[Lcom/github/catvod/net/Net$Result;",
        true,
        net_batch_limit,
    ),
    entry(
        NET_CLASS,
        "map",
        "(Ljava/util/List;Lcom/github/catvod/net/Net$Mapper;)Ljava/util/List;",
        true,
        net_map,
    ),
    entry(
        NET_CLASS,
        "map",
        "(Ljava/util/List;Lcom/github/catvod/net/Net$Mapper;I)Ljava/util/List;",
        true,
        net_map_limit,
    ),
    entry(
        NET_CLASS,
        "reqParts",
        "(Ljava/lang/String;Ljava/lang/String;)[Ljava/lang/Object;",
        true,
        net_req_parts,
    ),
    // com.github.catvod.net.NetOptions
    entry(NET_OPTIONS_CLASS, "<init>", "()V", true, net_options_init),
    entry(
        NET_OPTIONS_CLASS,
        "from",
        "(Ljava/lang/String;)Lcom/github/catvod/net/NetOptions;",
        false,
        net_options_from_text,
    ),
    entry(
        NET_OPTIONS_CLASS,
        "getBuffer",
        "()I",
        true,
        net_options_buffer,
    ),
    entry(
        NET_OPTIONS_CLASS,
        "getRedirect",
        "()I",
        true,
        net_options_redirect,
    ),
    entry(
        NET_OPTIONS_CLASS,
        "getTimeout",
        "()I",
        true,
        net_options_timeout,
    ),
    entry(
        NET_OPTIONS_CLASS,
        "getCallTimeout",
        "()I",
        true,
        net_options_call_timeout,
    ),
    entry(NET_OPTIONS_CLASS, "getPing", "()I", true, net_options_ping),
    entry(NET_OPTIONS_CLASS, "getIdle", "()I", true, net_options_idle),
    entry(
        NET_OPTIONS_CLASS,
        "isReconnect",
        "()Z",
        true,
        net_options_reconnect,
    ),
    entry(
        NET_OPTIONS_CLASS,
        "getPostType",
        "()Ljava/lang/String;",
        true,
        net_options_post_type,
    ),
    entry(
        NET_OPTIONS_CLASS,
        "getMethod",
        "()Ljava/lang/String;",
        true,
        net_options_method,
    ),
    entry(
        NET_OPTIONS_CLASS,
        "getBody",
        "()Ljava/lang/String;",
        true,
        net_options_body,
    ),
    entry(
        NET_OPTIONS_CLASS,
        "getData",
        "()Lcom/google/gson/JsonElement;",
        true,
        net_options_data,
    ),
    entry(
        NET_OPTIONS_CLASS,
        "getParams",
        "()Lcom/google/gson/JsonElement;",
        true,
        net_options_params,
    ),
    entry(
        NET_OPTIONS_CLASS,
        "isRedirect",
        "()Z",
        true,
        net_options_is_redirect,
    ),
    entry(
        NET_OPTIONS_CLASS,
        "isCookie",
        "()Z",
        true,
        net_options_cookie,
    ),
    entry(
        NET_OPTIONS_CLASS,
        "getHeader",
        "()Ljava/util/Map;",
        true,
        net_options_header,
    ),
    entry(
        NET_OPTIONS_CLASS,
        "getCharset",
        "()Ljava/lang/String;",
        true,
        net_options_charset,
    ),
    entry(
        NET_OPTIONS_CLASS,
        "getMaxBytes",
        "()J",
        true,
        net_options_max_bytes,
    ),
    entry(NET_OPTIONS_CLASS, "getSize", "()J", true, net_options_size),
    entry(
        NET_OPTIONS_CLASS,
        "getThreads",
        "()I",
        true,
        net_options_threads,
    ),
    // com.github.catvod.net.Net$Result
    entry(
        NET_RESULT_CLASS,
        "text",
        "()Ljava/lang/String;",
        true,
        net_result_text,
    ),
    entry(
        NET_RESULT_CLASS,
        "json",
        "(Lcom/github/catvod/net/NetOptions;)Ljava/lang/String;",
        true,
        net_result_json_call,
    ),
    entry(
        NET_RESULT_CLASS,
        "parts",
        "(Lcom/github/catvod/net/NetOptions;)[Ljava/lang/Object;",
        true,
        net_result_parts,
    ),
    // com.github.catvod.utils.Local
    entry(
        LOCAL_CLASS,
        "<init>",
        "(Ljava/lang/String;)V",
        true,
        local_init,
    ),
    entry(
        LOCAL_CLASS,
        "get",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        local_get,
    ),
    entry(
        LOCAL_CLASS,
        "set",
        "(Ljava/lang/String;Ljava/lang/String;)V",
        true,
        local_set,
    ),
    entry(
        LOCAL_CLASS,
        "delete",
        "(Ljava/lang/String;)V",
        true,
        local_delete,
    ),
    entry(LOCAL_CLASS, "clear", "()V", true, local_clear),
    // com.github.catvod.utils.UriUtil
    entry(
        URI_UTIL_CLASS,
        "resolve",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        false,
        uri_util_resolve,
    ),
    entry(
        URI_UTIL_CLASS,
        "scheme",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        uri_util_scheme,
    ),
    entry(
        URI_UTIL_CLASS,
        "host",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        uri_util_host,
    ),
    entry(
        URI_UTIL_CLASS,
        "path",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        uri_util_path,
    ),
    entry(
        URI_UTIL_CLASS,
        "stripQueryAndFragment",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        uri_util_strip_query,
    ),
    entry(
        URI_UTIL_CLASS,
        "getName",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        uri_util_get_name,
    ),
    // com.github.catvod.utils.Util
    entry(
        UTIL_CLASS,
        "base64",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        util_base64_text,
    ),
    entry(
        UTIL_CLASS,
        "base64",
        "([B)Ljava/lang/String;",
        false,
        util_base64_bytes,
    ),
    entry(
        UTIL_CLASS,
        "base64",
        "(Ljava/lang/String;I)Ljava/lang/String;",
        false,
        util_base64_text_flags,
    ),
    entry(
        UTIL_CLASS,
        "base64",
        "([BI)Ljava/lang/String;",
        false,
        util_base64_bytes_flags,
    ),
    entry(
        UTIL_CLASS,
        "decode",
        "(Ljava/lang/String;)[B",
        false,
        util_decode,
    ),
    entry(
        UTIL_CLASS,
        "decode",
        "(Ljava/lang/String;I)[B",
        false,
        util_decode_flags,
    ),
    entry(
        UTIL_CLASS,
        "hex2byte",
        "(Ljava/lang/String;)[B",
        false,
        util_hex2byte,
    ),
    entry(
        UTIL_CLASS,
        "containOrMatch",
        "(Ljava/lang/String;Ljava/lang/String;)Z",
        false,
        util_contain_or_match,
    ),
    entry(
        UTIL_CLASS,
        "substring",
        "(Ljava/lang/String;)Ljava/lang/String;",
        false,
        util_substring_default,
    ),
    entry(
        UTIL_CLASS,
        "substring",
        "(Ljava/lang/String;I)Ljava/lang/String;",
        false,
        util_substring,
    ),
    entry(
        UTIL_CLASS,
        "getIp",
        "()Ljava/lang/String;",
        false,
        util_get_ip,
    ),
];

fn bool_arg(args: &[JValue], index: usize) -> bool {
    matches!(args.get(index), Some(JValue::Int(value)) if *value != 0)
}

fn int_arg(args: &[JValue], index: usize) -> i32 {
    match args.get(index) {
        Some(JValue::Int(value)) => *value,
        _ => 0,
    }
}

fn long_arg(args: &[JValue], index: usize) -> i64 {
    match args.get(index) {
        Some(JValue::Long(value)) => *value,
        Some(JValue::Int(value)) => i64::from(*value),
        _ => 0,
    }
}

fn crypto_md5(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let hash = args
        .first()
        .and_then(|value| vm.str_of_jvalue(*value))
        .map_or_else(String::new, |value| pholix_spider::crypto::md5(&value));
    Ok(vm.alloc_string(&hash))
}

fn crypto_sha256(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let hash = args
        .first()
        .and_then(|value| vm.str_of_jvalue(*value))
        .map_or_else(String::new, |value| pholix_spider::crypto::sha256(&value));
    Ok(vm.alloc_string(&hash))
}

fn crypto_random_url_safe(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let size = int_arg(args, 0);
    let value = usize::try_from(size)
        .map(pholix_spider::crypto::random_url_safe)
        .unwrap_or_default();
    Ok(vm.alloc_string(&value))
}

fn crypto_aes(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let mode = text_arg(vm, args, 0);
    let input = text_arg(vm, args, 2);
    let key = text_arg(vm, args, 4);
    let iv = text_arg(vm, args, 5);
    let output = pholix_spider::crypto::aes(
        &mode,
        bool_arg(args, 1),
        &input,
        bool_arg(args, 3),
        &key,
        &iv,
        bool_arg(args, 6),
    );
    Ok(vm.alloc_string(&output))
}

fn crypto_des(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let mode = text_arg(vm, args, 0);
    let input = text_arg(vm, args, 2);
    let key = text_arg(vm, args, 4);
    let iv = text_arg(vm, args, 5);
    let output = pholix_spider::crypto::des(
        &mode,
        bool_arg(args, 1),
        &input,
        bool_arg(args, 3),
        &key,
        &iv,
        bool_arg(args, 6),
    );
    Ok(vm.alloc_string(&output))
}

fn crypto_rsa(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let mode = text_arg(vm, args, 0);
    let input = text_arg(vm, args, 3);
    let key = text_arg(vm, args, 5);
    let output = pholix_spider::crypto::rsa(
        &mode,
        bool_arg(args, 1),
        bool_arg(args, 2),
        &input,
        bool_arg(args, 4),
        &key,
        bool_arg(args, 6),
    );
    Ok(vm.alloc_string(&output))
}

fn crypto_decrypt_aes_cbc(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let data = args.first().and_then(|value| vm.object_bytes(*value));
    let key = args.get(1).and_then(|value| vm.object_bytes(*value));
    let iv = args.get(2).and_then(|value| vm.object_bytes(*value));
    let plain = match (data, key, iv) {
        (Some(data), Some(key), Some(iv)) => {
            pholix_spider::crypto::decrypt_aes_cbc(&data, &key, &iv).unwrap_or_default()
        }
        _ => Vec::new(),
    };
    byte_array(vm, &plain)
}

fn crypto_new_digest(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let algorithm = text_arg(vm, args, 0);
    let argument = vm.alloc_string(&algorithm);
    vm.invoke_static(
        MESSAGE_DIGEST_CLASS,
        "getInstance",
        "(Ljava/lang/String;)Ljava/security/MessageDigest;",
        vec![argument],
    )
    .map_err(|_| {
        NatErr::Throw(vm.throwable_of(ILLEGAL_STATE, format!("No such algorithm: {algorithm}")))
    })
}

#[derive(Default)]
struct NetOptions {
    method: String,
    headers: BTreeMap<String, String>,
    body: Option<String>,
    data: Option<serde_json::Value>,
    post_type: String,
    params: Vec<(String, String)>,
    timeout_ms: u64,
    redirect: bool,
    buffer: u8,
}

fn net_defaults() -> NetOptions {
    NetOptions {
        method: "GET".to_owned(),
        post_type: "json".to_owned(),
        timeout_ms: 10_000,
        redirect: true,
        ..NetOptions::default()
    }
}

fn scalar_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        serde_json::Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn net_headers_value(value: &serde_json::Value) -> BTreeMap<String, String> {
    let parsed;
    let value = match value {
        serde_json::Value::String(text) => {
            parsed = serde_json::from_str::<serde_json::Value>(text).ok();
            match parsed.as_ref() {
                Some(inner) => inner,
                None => return BTreeMap::new(),
            }
        }
        other => other,
    };
    let Some(object) = value.as_object() else {
        return BTreeMap::new();
    };
    object
        .iter()
        .map(|(name, item)| {
            (
                name.clone(),
                scalar_text(item).unwrap_or_default().trim().to_owned(),
            )
        })
        .collect()
}

/// JSON 数字转整数：整数原样返回，`1.0` 这类整值浮点也接受（对应 Gson `intValueExact`）。
fn net_json_integer(value: &serde_json::Value) -> Option<i64> {
    let serde_json::Value::Number(number) = value else {
        return None;
    };
    number.as_i64().or_else(|| {
        let float = number.as_f64()?;
        (float.fract() == 0.0 && float.abs() <= 9_007_199_254_740_992.0).then_some(float as i64)
    })
}

fn net_options_i64(object: &serde_json::Map<String, serde_json::Value>, key: &str) -> Option<i64> {
    object.get(key).and_then(net_json_integer)
}

/// Gson 字段类型校验请求选项 JSON，返回对象字段表；
/// 空文本视作 `{}`，非对象或字段类型不对都报 `Invalid request options`。
fn net_options_object(text: &str) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(serde_json::Map::new());
    }
    let value: serde_json::Value =
        serde_json::from_str(trimmed).map_err(|_| "Invalid request options".to_owned())?;
    let Some(object) = value.as_object() else {
        return Err("Invalid request options".to_owned());
    };
    for key in [
        "redirect",
        "timeout",
        "callTimeout",
        "ping",
        "idle",
        "threads",
    ] {
        if let Some(value) = object.get(key).filter(|value| !value.is_null()) {
            let Some(number) = net_json_integer(value) else {
                return Err("Invalid request options".to_owned());
            };
            if i32::try_from(number).is_err() {
                return Err("Invalid request options".to_owned());
            }
        }
    }
    for key in ["maxBytes", "size"] {
        if let Some(value) = object.get(key).filter(|value| !value.is_null())
            && net_json_integer(value).is_none()
        {
            return Err("Invalid request options".to_owned());
        }
    }
    for key in ["cookie", "reconnect"] {
        if let Some(value) = object.get(key).filter(|value| !value.is_null())
            && !value.is_boolean()
        {
            return Err("Invalid request options".to_owned());
        }
    }
    for key in ["postType", "method"] {
        if let Some(value) = object.get(key).filter(|value| !value.is_null())
            && !value.is_string()
        {
            return Err("Invalid request options".to_owned());
        }
    }
    Ok(object.clone())
}

fn net_options_from(text: &str) -> Result<NetOptions, String> {
    let mut options = net_defaults();
    let object = net_options_object(text)?;
    if let Some(method) = object.get("method").and_then(serde_json::Value::as_str) {
        let upper = method.to_ascii_uppercase();
        let method = if upper == "HEADER" {
            "HEAD".to_owned()
        } else {
            upper
        };
        if !NET_METHODS.contains(&method.as_str()) {
            return Err("Unsupported method".to_owned());
        }
        options.method = method;
    }
    if let Some(headers) = object.get("headers") {
        options.headers = net_headers_value(headers);
    }
    if let Some(body) = object.get("body").filter(|value| !value.is_null()) {
        let Some(body) = body.as_str() else {
            return Err("Body must be text".to_owned());
        };
        options.body = Some(body.to_owned());
    }
    if let Some(data) = object.get("data").filter(|value| !value.is_null()) {
        options.data = Some(data.clone());
    }
    if let Some(post_type) = object.get("postType").and_then(serde_json::Value::as_str) {
        options.post_type = if post_type.is_empty() {
            "json".to_owned()
        } else {
            post_type.to_owned()
        };
    }
    if !NET_POST_TYPES.contains(&options.post_type.as_str()) {
        return Err("Unsupported postType".to_owned());
    }
    if net_options_i64(&object, "callTimeout").is_some_and(|value| value < 0) {
        return Err("callTimeout must not be negative".to_owned());
    }
    if let Some(timeout) = net_options_i64(&object, "timeout") {
        if timeout < 0 {
            return Err("timeout must not be negative".to_owned());
        }
        options.timeout_ms = u64::try_from(timeout).unwrap_or(10_000);
    }
    if let Some(redirect) = net_options_i64(&object, "redirect") {
        options.redirect = redirect == 1;
    }
    if let Some(buffer) = object.get("buffer").filter(|value| !value.is_null()) {
        let Some(buffer) = net_json_integer(buffer) else {
            return Err("Buffer must be an integer from 0 to 3".to_owned());
        };
        if !(0..=3).contains(&buffer) {
            return Err("Buffer must be an integer from 0 to 3".to_owned());
        }
        options.buffer = u8::try_from(buffer).unwrap_or(0);
    }
    if let Some(params) = object.get("params").filter(|value| !value.is_null()) {
        let Some(params) = params.as_object() else {
            return Err("params must be an object".to_owned());
        };
        for (name, value) in params {
            if value.is_null() {
                continue;
            }
            if let Some(items) = value.as_array() {
                for item in items {
                    let Some(text) = scalar_text(item) else {
                        return Err("Query values must be scalar".to_owned());
                    };
                    options.params.push((name.clone(), text));
                }
            } else {
                let Some(text) = scalar_text(value) else {
                    return Err("Query values must be scalar".to_owned());
                };
                options.params.push((name.clone(), text));
            }
        }
    }
    Ok(options)
}

fn net_form_pairs(data: &serde_json::Value) -> Result<Vec<(String, String)>, String> {
    let Some(object) = data.as_object() else {
        return Err("Form data must be an object".to_owned());
    };
    Ok(object
        .iter()
        .map(|(name, value)| (name.clone(), scalar_text(value).unwrap_or_default()))
        .collect())
}

fn net_multipart(pairs: &[(String, String)]) -> String {
    let mut out = String::new();
    for (name, value) in pairs {
        out.push_str("--");
        out.push_str(NET_MULTIPART_BOUNDARY);
        out.push_str("\r\nContent-Disposition: form-data; name=\"");
        out.push_str(name);
        out.push_str("\"\r\n\r\n");
        out.push_str(value);
        out.push_str("\r\n");
    }
    out.push_str("--");
    out.push_str(NET_MULTIPART_BOUNDARY);
    out.push_str("--\r\n");
    out
}

fn net_default_content_type(headers: &mut BTreeMap<String, String>, value: &str) {
    if !headers
        .keys()
        .any(|name| name.eq_ignore_ascii_case("content-type"))
    {
        headers.insert("Content-Type".to_owned(), value.to_owned());
    }
}

struct NetRequest {
    method: String,
    url: String,
    headers: BTreeMap<String, String>,
    body: Option<String>,
}

fn net_build_request(options: &NetOptions, url: &str) -> Result<NetRequest, String> {
    if options.data.is_some() && options.body.is_some() {
        return Err("data and body are mutually exclusive".to_owned());
    }
    let method = options.method.clone();
    let mut headers = options.headers.clone();
    let accepts = method != "GET" && method != "HEAD";
    let mut body = None;
    if let Some(data) = &options.data {
        if !accepts {
            return Err("Method does not accept a body".to_owned());
        }
        if options.post_type != "json" && !data.is_object() {
            return Err("Form data must be an object".to_owned());
        }
        body = Some(match options.post_type.as_str() {
            "json" => {
                net_default_content_type(&mut headers, "application/json; charset=utf-8");
                data.to_string()
            }
            "form" => {
                net_default_content_type(&mut headers, "application/x-www-form-urlencoded");
                form_encode(&net_form_pairs(data)?)
            }
            "form-data" => {
                net_default_content_type(
                    &mut headers,
                    &format!("multipart/form-data; boundary={NET_MULTIPART_BOUNDARY}"),
                );
                net_multipart(&net_form_pairs(data)?)
            }
            _ => return Err("Unsupported postType".to_owned()),
        });
    } else if let Some(raw) = &options.body {
        if !accepts {
            return Err("Method does not accept a body".to_owned());
        }
        if !headers
            .keys()
            .any(|name| name.eq_ignore_ascii_case("content-type"))
        {
            return Err("Raw body requires Content-Type".to_owned());
        }
        body = Some(raw.clone());
    }
    let mut url = url.to_owned();
    if !options.params.is_empty() {
        url.push(if url.contains('?') { '&' } else { '?' });
        url.push_str(&form_encode(&options.params));
    }
    Ok(NetRequest {
        method,
        url,
        headers,
        body,
    })
}

enum NetError {
    /// 请求选项非法（对应 Java `IllegalArgumentException`）。
    Invalid(String),
    /// 网络/传输失败（对应 okhttp `IOException`）。
    Request(String),
}

impl NetError {
    fn label(&self) -> &'static str {
        match self {
            Self::Invalid(_) => "Invalid request options",
            Self::Request(message) => net_failure_label(message),
        }
    }

    fn describe(&self) -> String {
        format!("Exception: {}", self.label())
    }

    fn failure_json(&self) -> String {
        serde_json::json!({
            "code": "",
            "headers": {},
            "error": self.describe(),
            "content": "",
        })
        .to_string()
    }
}

fn net_execute(
    options: &NetOptions,
    url: &str,
) -> Result<pholix_net::http::HttpResponse, NetError> {
    let request = net_build_request(options, url).map_err(NetError::Invalid)?;
    send_response_with(
        &request.method,
        &request.url,
        request.headers,
        request.body,
        options.timeout_ms,
        options.redirect,
    )
    .map_err(NetError::Request)
}

fn net_headers_json(headers: &BTreeMap<String, Vec<String>>) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    for (name, values) in headers {
        let value = if values.len() == 1 {
            serde_json::Value::String(values[0].clone())
        } else {
            serde_json::Value::Array(
                values
                    .iter()
                    .cloned()
                    .map(serde_json::Value::String)
                    .collect(),
            )
        };
        map.insert(name.clone(), value);
    }
    serde_json::Value::Object(map)
}

fn net_result_json(response: &pholix_net::http::HttpResponse, buffer: u8) -> String {
    let content = if buffer == 0 {
        String::from_utf8_lossy(&response.body).into_owned()
    } else {
        STANDARD.encode(&response.body)
    };
    serde_json::json!({
        "code": response.status,
        "headers": net_headers_json(&response.headers),
        "content": content,
    })
    .to_string()
}

fn net_failure_label(message: &str) -> &'static str {
    let lower = message.to_ascii_lowercase();
    if lower.contains("timed out") || lower.contains("timeout") {
        "Timed out"
    } else if lower.contains("tls") || lower.contains("certificate") {
        "TLS verification failed"
    } else if lower.contains("dns") || lower.contains("resolve") || lower.contains("lookup") {
        "Host resolution failed"
    } else {
        "Network request failed"
    }
}

fn net_check_open(vm: &mut Vm, receiver: JValue) -> Result<(), NatErr> {
    if matches!(map_get(vm, receiver, NET_CLOSED_KEY), Some(JValue::Int(1))) {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_STATE, "Network owner closed"),
        ));
    }
    Ok(())
}

fn net_init(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    if let Some(&receiver) = args.first() {
        set_payload(vm, receiver, Native::Map(Vec::new()));
    }
    Ok(JValue::Null)
}

fn net_text_request(vm: &mut Vm, options: &NetOptions, url: &str) -> Result<JValue, NatErr> {
    let response = net_execute(options, url)
        .map_err(|error| NatErr::Throw(vm.throwable_of(ILLEGAL_STATE, error.describe())))?;
    let text = String::from_utf8_lossy(&response.body).into_owned();
    Ok(vm.alloc_string(&text))
}

fn net_get(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    net_check_open(vm, receiver)?;
    let url = text_arg(vm, args, 1);
    net_text_request(vm, &net_defaults(), &url)
}

fn net_get_headers(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    net_check_open(vm, receiver)?;
    let url = text_arg(vm, args, 1);
    let mut options = net_defaults();
    if let Some(headers) = args.get(2) {
        options.headers = string_map(vm, *headers);
    }
    net_text_request(vm, &options, &url)
}

fn net_get_timeout(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    net_check_open(vm, receiver)?;
    let url = text_arg(vm, args, 1);
    let timeout = int_arg(args, 2);
    if timeout < 0 {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "timeout must not be negative"),
        ));
    }
    let mut options = net_defaults();
    if timeout > 0 {
        options.timeout_ms = u64::try_from(timeout).unwrap_or(10_000);
    }
    net_text_request(vm, &options, &url)
}

fn net_post(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    net_check_open(vm, receiver)?;
    let url = text_arg(vm, args, 1);
    let body = text_arg(vm, args, 2);
    let mut headers = args
        .get(3)
        .map_or_else(BTreeMap::new, |value| string_map(vm, *value));
    net_default_content_type(&mut headers, "application/json; charset=utf-8");
    let options = NetOptions {
        method: "POST".to_owned(),
        headers,
        body: Some(body),
        ..net_defaults()
    };
    net_text_request(vm, &options, &url)
}

fn net_req(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    net_check_open(vm, receiver)?;
    let url = text_arg(vm, args, 1);
    let options_text = text_arg(vm, args, 2);
    let text = match net_options_from(&options_text) {
        Ok(options) => match net_execute(&options, &url) {
            Ok(response) => net_result_json(&response, options.buffer),
            Err(error) => error.failure_json(),
        },
        Err(message) => NetError::Invalid(message).failure_json(),
    };
    Ok(vm.alloc_string(&text))
}

fn net_json_text_request(vm: &mut Vm, args: &[JValue], strict: bool) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    net_check_open(vm, receiver)?;
    let url = text_arg(vm, args, 1);
    let options_text = text_arg(vm, args, 2);
    let options = net_options_from(&options_text)
        .map_err(|message| NatErr::Throw(vm.throwable_of(ILLEGAL_ARGUMENT, message)))?;
    if options.buffer != 0 {
        return Err(NatErr::Throw(vm.throwable_of(
            ILLEGAL_ARGUMENT,
            "JSON requests require text content",
        )));
    }
    let response = net_execute(&options, &url).map_err(|error| {
        let (class, message) = match &error {
            NetError::Invalid(message) => (ILLEGAL_ARGUMENT, message.clone()),
            NetError::Request(_) => (ILLEGAL_STATE, error.describe()),
        };
        NatErr::Throw(vm.throwable_of(class, message))
    })?;
    if !(200..300).contains(&response.status) {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_STATE, format!("HTTP {}", response.status)),
        ));
    }
    let text = String::from_utf8_lossy(&response.body).into_owned();
    if strict && serde_json::from_str::<serde_json::Value>(&text).is_err() {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "Value must be JSON"),
        ));
    }
    Ok(vm.alloc_string(&text))
}

fn net_json(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    net_json_text_request(vm, args, true)
}

fn net_json_text(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    net_json_text_request(vm, args, false)
}

fn net_sleep(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    net_check_open(vm, receiver)?;
    let milliseconds = long_arg(args, 1);
    if milliseconds < 0 {
        return Err(NatErr::Throw(vm.throwable_of(
            ILLEGAL_ARGUMENT,
            "Sleep duration must not be negative",
        )));
    }
    std::thread::sleep(Duration::from_millis(
        u64::try_from(milliseconds).unwrap_or(0),
    ));
    Ok(JValue::Null)
}

fn net_get_cookie(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    net_check_open(vm, receiver)?;
    let url = text_arg(vm, args, 1);
    let value = http_client().map_or_else(|_| String::new(), |client| client.cookies(&url));
    Ok(vm.alloc_string(&value))
}

fn net_set_cookie(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    net_check_open(vm, receiver)?;
    let url = text_arg(vm, args, 1);
    let value = text_arg(vm, args, 2);
    let stored = http_client().is_ok_and(|client| client.add_cookie(&url, &value));
    Ok(JValue::Int(i32::from(stored)))
}

fn net_session(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    net_check_open(vm, receiver)?;
    vm.alloc_native(NET_CLASS, Native::Map(Vec::new()))
        .map_err(NatErr::Fatal)
}

fn net_close(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    if let Some(&receiver) = args.first() {
        map_put(vm, receiver, NET_CLOSED_KEY, JValue::Int(1));
    }
    Ok(JValue::Null)
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}

fn net_cache_get(vm: &Vm, receiver: JValue, key: &str) -> Option<String> {
    let stored = map_get(vm, receiver, &format!("{NET_CACHE_PREFIX}{key}"))?;
    let text = vm.str_of_jvalue(stored)?;
    let (expire, value) = text.split_once(':')?;
    let expire: u64 = expire.parse().ok()?;
    if expire != 0 && expire <= now_millis() {
        return None;
    }
    Some(value.to_owned())
}

fn net_cache_put(vm: &mut Vm, receiver: JValue, key: &str, value: &str, ttl_ms: u64) {
    let expire = if ttl_ms == 0 {
        0
    } else {
        now_millis().saturating_add(ttl_ms)
    };
    let stored = vm.alloc_string(&format!("{expire}:{value}"));
    map_put(vm, receiver, &format!("{NET_CACHE_PREFIX}{key}"), stored);
}

fn net_cache_ttl(options: &str) -> Result<u64, String> {
    let value: serde_json::Value =
        serde_json::from_str(options).map_err(|_| "Invalid cache options".to_owned())?;
    let Some(object) = value.as_object() else {
        return Err("Invalid cache options".to_owned());
    };
    for key in object.keys() {
        if !matches!(key.as_str(), "ttl" | "stale" | "persist") {
            return Err(format!("Invalid cache option: {key}"));
        }
    }
    let Some(ttl) = object.get("ttl").and_then(serde_json::Value::as_i64) else {
        return Err("Cache ttl requires integer milliseconds".to_owned());
    };
    if ttl < 0 {
        return Err("Cache ttl must not be negative".to_owned());
    }
    Ok(u64::try_from(ttl).unwrap_or(0))
}

fn map_remove(vm: &mut Vm, value: JValue, key: &str) {
    let entries = payload_entries(vm, value);
    let kept: Vec<(JValue, JValue)> = entries
        .into_iter()
        .filter(|(name, _)| vm.str_of_jvalue(*name).as_deref() != Some(key))
        .collect();
    set_payload(vm, value, Native::Map(kept));
}

fn map_remove_prefix(vm: &mut Vm, value: JValue, prefix: &str) {
    let entries = payload_entries(vm, value);
    let kept: Vec<(JValue, JValue)> = entries
        .into_iter()
        .filter(|(name, _)| {
            vm.str_of_jvalue(*name)
                .is_none_or(|name| !name.starts_with(prefix))
        })
        .collect();
    set_payload(vm, value, Native::Map(kept));
}

fn net_peek(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    net_check_open(vm, receiver)?;
    let key = text_arg(vm, args, 1);
    match net_cache_get(vm, receiver, &key) {
        Some(value) => Ok(vm.alloc_string(&value)),
        None => Ok(JValue::Null),
    }
}

fn net_cached(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    net_check_open(vm, receiver)?;
    let key = text_arg(vm, args, 1);
    let options = text_arg(vm, args, 2);
    let loader = args.get(3).copied().unwrap_or(JValue::Null);
    if loader.is_null() {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "Cache loader is required"),
        ));
    }
    let ttl = net_cache_ttl(&options)
        .map_err(|message| NatErr::Throw(vm.throwable_of(ILLEGAL_ARGUMENT, message)))?;
    if ttl > 0
        && let Some(value) = net_cache_get(vm, receiver, &key)
    {
        return Ok(vm.alloc_string(&value));
    }
    let loaded = vm
        .invoke_virtual_args(loader, "call", "()Ljava/lang/Object;", Vec::new())
        .map_err(NatErr::Fatal)?;
    let text = vm.str_of_jvalue(loaded).unwrap_or_default();
    if ttl > 0 {
        net_cache_put(vm, receiver, &key, &text, ttl);
    }
    Ok(vm.alloc_string(&text))
}

fn net_refresh(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let key = text_arg(vm, args, 1);
    let options = text_arg(vm, args, 2);
    let loader = args.get(3).copied().unwrap_or(JValue::Null);
    if loader.is_null() {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "Cache loader is required"),
        ));
    }
    if matches!(map_get(vm, receiver, NET_CLOSED_KEY), Some(JValue::Int(1))) {
        return Ok(JValue::Null);
    }
    let ttl = net_cache_ttl(&options)
        .map_err(|message| NatErr::Throw(vm.throwable_of(ILLEGAL_ARGUMENT, message)))?;
    if let Ok(loaded) = vm.invoke_virtual_args(loader, "call", "()Ljava/lang/Object;", Vec::new())
        && ttl > 0
    {
        let text = vm.str_of_jvalue(loaded).unwrap_or_default();
        net_cache_put(vm, receiver, &key, &text, ttl);
    }
    Ok(JValue::Null)
}

fn net_clear_cache_all(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    map_remove_prefix(vm, receiver, NET_CACHE_PREFIX);
    Ok(JValue::Null)
}

fn net_clear_cache_key(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let key = text_arg(vm, args, 1);
    map_remove(vm, receiver, &format!("{NET_CACHE_PREFIX}{key}"));
    Ok(JValue::Null)
}

fn net_invalidate_cache(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let key = text_arg(vm, args, 1);
    let expected = text_arg(vm, args, 2);
    let matched = net_cache_get(vm, receiver, &key).is_some_and(|value| value == expected);
    if matched {
        map_remove(vm, receiver, &format!("{NET_CACHE_PREFIX}{key}"));
    }
    Ok(JValue::Int(i32::from(matched)))
}

fn illegal_argument(vm: &mut Vm, message: &str) -> NatErr {
    NatErr::Throw(vm.throwable_of(ILLEGAL_ARGUMENT, message))
}

// ---- com.github.catvod.net.NetOptions ----
//
// 宿主对象以 `Native::Str(请求选项 JSON 原文)` 存储，getter 按 `NetOptions` 的默认值与校验
// 规则现解析（`from` 阶段按 Gson 字段类型校验一次，非法 JSON/字段类型抛 `IllegalArgumentException`）。

fn net_options_alloc(vm: &mut Vm, text: &str) -> Result<JValue, NatErr> {
    vm.alloc_native(NET_OPTIONS_CLASS, Native::Str(text.to_owned()))
        .map_err(NatErr::Fatal)
}

/// dexvm 用 `Int(0)` 表示对象寄存器里的 `null`（`const/4 v0, 0`），参考位置先按 `Obj` 过滤，
/// 避免 `str_of_jvalue`/`payload_of` 对非对象值 panic。
fn ref_text(vm: &Vm, value: JValue) -> Option<String> {
    let JValue::Obj(_) = value else {
        return None;
    };
    vm.str_of_jvalue(value)
}

fn net_options_map(vm: &Vm, value: JValue) -> serde_json::Map<String, serde_json::Value> {
    let JValue::Obj(_) = value else {
        return serde_json::Map::new();
    };
    let Some(Native::Str(text)) = vm.payload_of(value) else {
        return serde_json::Map::new();
    };
    match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(serde_json::Value::Object(object)) => object,
        _ => serde_json::Map::new(),
    }
}

fn net_options_of(vm: &Vm, args: &[JValue]) -> serde_json::Map<String, serde_json::Value> {
    net_options_map(vm, args.first().copied().unwrap_or(JValue::Null))
}

fn net_options_buffer_value(vm: &mut Vm, options: JValue) -> Result<i32, NatErr> {
    let object = net_options_map(vm, options);
    let buffer = match object.get("buffer") {
        None | Some(serde_json::Value::Null) => Some(0),
        Some(value) => net_json_integer(value).filter(|value| (0..=3).contains(value)),
    };
    match buffer {
        Some(buffer) => Ok(i32::try_from(buffer).unwrap_or_default()),
        None => Err(illegal_argument(
            vm,
            "Buffer must be an integer from 0 to 3",
        )),
    }
}

fn net_options_init(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    if let Some(&receiver) = args.first() {
        set_payload(vm, receiver, Native::Str("{}".to_owned()));
    }
    Ok(JValue::Null)
}

fn net_options_from_text(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = args
        .first()
        .and_then(|value| ref_text(vm, *value))
        .unwrap_or_default();
    net_options_object(&text).map_err(|message| illegal_argument(vm, &message))?;
    let stored = if text.trim().is_empty() {
        "{}"
    } else {
        text.trim()
    };
    net_options_alloc(vm, stored)
}

fn net_options_buffer(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    Ok(JValue::Int(net_options_buffer_value(vm, receiver)?))
}

fn net_options_redirect_value(object: &serde_json::Map<String, serde_json::Value>) -> i32 {
    i32::try_from(net_options_i64(object, "redirect").unwrap_or(1)).unwrap_or(1)
}

fn net_options_redirect(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    Ok(JValue::Int(net_options_redirect_value(&object)))
}

fn net_options_timeout(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    let value =
        i32::try_from(net_options_i64(&object, "timeout").unwrap_or(10_000)).unwrap_or(10_000);
    Ok(JValue::Int(value))
}

fn net_options_call_timeout(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    let value = net_options_i64(&object, "callTimeout").unwrap_or(0);
    if value < 0 {
        return Err(illegal_argument(vm, "callTimeout must not be negative"));
    }
    Ok(JValue::Int(i32::try_from(value).unwrap_or(0)))
}

fn net_options_ping(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    let value = net_options_i64(&object, "ping").unwrap_or(0);
    if value < 0 {
        return Err(illegal_argument(vm, "ping must not be negative"));
    }
    Ok(JValue::Int(i32::try_from(value).unwrap_or(0)))
}

fn net_options_idle(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    let value = net_options_i64(&object, "idle").unwrap_or(0);
    if value < 0 {
        return Err(illegal_argument(vm, "idle must not be negative"));
    }
    Ok(JValue::Int(i32::try_from(value).unwrap_or(0)))
}

fn net_options_reconnect(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    let flag = object
        .get("reconnect")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    Ok(JValue::Int(i32::from(flag)))
}

fn net_options_post_type(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    let value = object
        .get("postType")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or("json")
        .to_owned();
    Ok(vm.alloc_string(&value))
}

fn net_options_method(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    let value = object
        .get("method")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or("get")
        .to_owned();
    Ok(vm.alloc_string(&value))
}

fn net_options_body(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    let Some(body) = object.get("body").filter(|value| !value.is_null()) else {
        return Ok(JValue::Null);
    };
    let Some(text) = body.as_str() else {
        return Err(illegal_argument(vm, "Body must be text"));
    };
    let text = text.to_owned();
    Ok(vm.alloc_string(&text))
}

fn net_options_element(vm: &mut Vm, args: &[JValue], key: &str) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    match object.get(key).filter(|value| !value.is_null()) {
        Some(value) => json_element(vm, value),
        None => Ok(JValue::Null),
    }
}

fn net_options_data(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    net_options_element(vm, args, "data")
}

fn net_options_params(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    net_options_element(vm, args, "params")
}

fn net_options_is_redirect(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    let flag = net_options_redirect_value(&object) == 1;
    Ok(JValue::Int(i32::from(flag)))
}

fn net_options_cookie(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    let flag = object
        .get("cookie")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    Ok(JValue::Int(i32::from(flag)))
}

fn net_options_header(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    let headers = object
        .get("headers")
        .map_or_else(BTreeMap::new, net_headers_value);
    let mut entries = Vec::with_capacity(headers.len());
    for (name, value) in headers {
        let name = vm.alloc_string(&name);
        let value = vm.alloc_string(&value);
        entries.push((name, value));
    }
    map_object(vm, "Ljava/util/HashMap;", entries)
}

fn net_charset(headers: &BTreeMap<String, String>) -> String {
    for (name, value) in headers {
        if !name.eq_ignore_ascii_case("content-type") {
            continue;
        }
        for part in value.split(';') {
            if let Some(charset) = part.trim().strip_prefix("charset=") {
                return charset.replace('"', "");
            }
        }
    }
    "UTF-8".to_owned()
}

fn net_options_charset(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    let headers = object
        .get("headers")
        .map_or_else(BTreeMap::new, net_headers_value);
    let charset = net_charset(&headers);
    Ok(vm.alloc_string(&charset))
}

fn net_options_max_bytes(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    let Some(value) = net_options_i64(&object, "maxBytes") else {
        return Ok(JValue::Long(i64::MAX));
    };
    if value <= 0 {
        return Err(illegal_argument(vm, "Invalid download size limit"));
    }
    Ok(JValue::Long(value))
}

fn net_options_size(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    let Some(value) = net_options_i64(&object, "size") else {
        return Ok(JValue::Long(-1));
    };
    if value <= 0 {
        return Err(illegal_argument(vm, "Invalid download size"));
    }
    Ok(JValue::Long(value))
}

fn net_options_threads(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let object = net_options_of(vm, args);
    let value = net_options_i64(&object, "threads").unwrap_or(0);
    if !(0..=4).contains(&value) {
        return Err(illegal_argument(vm, "Invalid download threads"));
    }
    Ok(JValue::Int(i32::try_from(value).unwrap_or(0)))
}

// ---- com.github.catvod.net.Net$Result ----
//
// 宿主用 `alloc_instance` 分配并写入公开字段（`dex.rs::link_net_result_fields` 已注入字段表），
// 插件直接 `iget` 读 `code`/`headers`/`body`/`error`，再调 `text()`/`json(NetOptions)`/`parts(NetOptions)`。

fn net_result_alloc(
    vm: &mut Vm,
    code: JValue,
    headers: JValue,
    body: JValue,
    error: JValue,
) -> Result<JValue, NatErr> {
    let class = vm
        .ensure_class_by_desc(NET_RESULT_CLASS)
        .map_err(NatErr::Fatal)?;
    let id = vm.alloc_instance(class).map_err(NatErr::Fatal)?;
    vm.instance_field_set(id, "code", code);
    vm.instance_field_set(id, "headers", headers);
    vm.instance_field_set(id, "body", body);
    vm.instance_field_set(id, "error", error);
    Ok(JValue::Obj(id))
}

fn net_headers_map(vm: &mut Vm, headers: &BTreeMap<String, Vec<String>>) -> Result<JValue, NatErr> {
    let mut entries = Vec::with_capacity(headers.len());
    for (name, values) in headers {
        let key = vm.alloc_string(name);
        let value = if let [only] = values.as_slice() {
            vm.alloc_string(only)
        } else {
            let items = values
                .iter()
                .map(|value| vm.alloc_string(value))
                .collect::<Vec<_>>();
            vm.alloc_native("Ljava/util/ArrayList;", Native::List(items))
                .map_err(NatErr::Fatal)?
        };
        entries.push((key, value));
    }
    map_object(vm, "Ljava/util/HashMap;", entries)
}

fn net_success_result(
    vm: &mut Vm,
    response: &pholix_net::http::HttpResponse,
) -> Result<JValue, NatErr> {
    let code = vm
        .alloc_native(
            "Ljava/lang/Integer;",
            Native::IntBox(i32::from(response.status)),
        )
        .map_err(NatErr::Fatal)?;
    let headers = net_headers_map(vm, &response.headers)?;
    let body = byte_array(vm, &response.body)?;
    net_result_alloc(vm, code, headers, body, JValue::Null)
}

fn net_failure_result(vm: &mut Vm, error: &str) -> Result<JValue, NatErr> {
    let code = vm.alloc_string("");
    let headers = map_object(vm, "Ljava/util/HashMap;", Vec::new())?;
    let body = byte_array(vm, &[])?;
    let error = vm.alloc_string(error);
    net_result_alloc(vm, code, headers, body, error)
}

fn net_result_array(vm: &mut Vm, results: Vec<JValue>) -> Result<JValue, NatErr> {
    vm.alloc_native(
        NET_RESULT_ARRAY_CLASS,
        Native::Array(ArrayData::Obj(results)),
    )
    .map_err(NatErr::Fatal)
}

fn net_result_field(vm: &Vm, receiver: JValue, name: &str) -> JValue {
    match receiver {
        JValue::Obj(id) => vm.instance_field(id, name).unwrap_or(JValue::Null),
        _ => JValue::Null,
    }
}

fn net_result_body(vm: &Vm, receiver: JValue) -> Vec<u8> {
    match vm.payload_of(net_result_field(vm, receiver, "body")) {
        Some(Native::Array(ArrayData::Byte(bytes))) => {
            bytes.iter().map(|&byte| byte as u8).collect()
        }
        _ => Vec::new(),
    }
}

fn net_result_error(vm: &Vm, receiver: JValue) -> Option<String> {
    let error = net_result_field(vm, receiver, "error");
    if error.is_null() {
        None
    } else {
        Some(vm.str_of_jvalue(error).unwrap_or_default())
    }
}

fn net_result_metadata(vm: &Vm, receiver: JValue) -> serde_json::Map<String, serde_json::Value> {
    let mut map = serde_json::Map::new();
    map.insert(
        "code".to_owned(),
        jvalue_to_json(vm, net_result_field(vm, receiver, "code")),
    );
    map.insert(
        "headers".to_owned(),
        jvalue_to_json(vm, net_result_field(vm, receiver, "headers")),
    );
    let error = net_result_field(vm, receiver, "error");
    if !error.is_null() {
        map.insert("error".to_owned(), jvalue_to_json(vm, error));
    }
    map
}

fn net_result_json_text(vm: &mut Vm, receiver: JValue, options: JValue) -> Result<String, NatErr> {
    let mut map = net_result_metadata(vm, receiver);
    let content = if net_result_error(vm, receiver).is_some() {
        serde_json::Value::String(String::new())
    } else {
        let buffer = net_options_buffer_value(vm, options)?;
        let body = net_result_body(vm, receiver);
        if buffer == 0 {
            serde_json::Value::String(String::from_utf8_lossy(&body).into_owned())
        } else {
            serde_json::Value::String(STANDARD.encode(&body))
        }
    };
    map.insert("content".to_owned(), content);
    Ok(serde_json::Value::Object(map).to_string())
}

fn net_result_content(vm: &mut Vm, receiver: JValue, options: JValue) -> Result<JValue, NatErr> {
    if net_result_error(vm, receiver).is_some() {
        return Ok(vm.alloc_string(""));
    }
    match net_options_buffer_value(vm, options)? {
        0 => {
            let body = net_result_body(vm, receiver);
            let text = String::from_utf8_lossy(&body).into_owned();
            Ok(vm.alloc_string(&text))
        }
        1 | 3 => Ok(net_result_field(vm, receiver, "body")),
        2 => {
            let body = net_result_body(vm, receiver);
            Ok(vm.alloc_string(&STANDARD.encode(&body)))
        }
        _ => Ok(vm.alloc_string("")),
    }
}

fn net_result_parts_value(
    vm: &mut Vm,
    receiver: JValue,
    options: JValue,
) -> Result<JValue, NatErr> {
    let metadata = serde_json::Value::Object(net_result_metadata(vm, receiver)).to_string();
    let content = net_result_content(vm, receiver, options)?;
    let metadata = vm.alloc_string(&metadata);
    vm.alloc_native(
        "[Ljava/lang/Object;",
        Native::Array(ArrayData::Obj(vec![metadata, content])),
    )
    .map_err(NatErr::Fatal)
}

fn net_result_text(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let body = net_result_body(vm, receiver);
    let text = String::from_utf8_lossy(&body).into_owned();
    Ok(vm.alloc_string(&text))
}

fn net_result_json_call(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let options = args.get(1).copied().unwrap_or(JValue::Null);
    let text = net_result_json_text(vm, receiver, options)?;
    Ok(vm.alloc_string(&text))
}

fn net_result_parts(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let options = args.get(1).copied().unwrap_or(JValue::Null);
    net_result_parts_value(vm, receiver, options)
}

fn net_request_result(
    vm: &mut Vm,
    receiver: JValue,
    url: &str,
    options_text: &str,
) -> Result<JValue, NatErr> {
    if matches!(map_get(vm, receiver, NET_CLOSED_KEY), Some(JValue::Int(1))) {
        return net_failure_result(vm, "InterruptedIOException: Canceled");
    }
    match net_options_from(options_text) {
        Ok(options) => match net_execute(&options, url) {
            Ok(response) => net_success_result(vm, &response),
            Err(error) => net_failure_result(vm, &error.describe()),
        },
        Err(message) => net_failure_result(vm, &NetError::Invalid(message).describe()),
    }
}

fn net_request(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let url = text_arg(vm, args, 1);
    let options_text = args
        .get(2)
        .and_then(|value| ref_text(vm, *value))
        .unwrap_or_default();
    net_request_result(vm, receiver, &url, &options_text)
}

fn net_req_parts(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let url = text_arg(vm, args, 1);
    let options_text = args
        .get(2)
        .and_then(|value| ref_text(vm, *value))
        .unwrap_or_default();
    let result = net_request_result(vm, receiver, &url, &options_text)?;
    let options = match net_options_from(&options_text) {
        Ok(_) => net_options_alloc(vm, &options_text)?,
        Err(_) => net_options_alloc(vm, "{}")?,
    };
    net_result_parts_value(vm, result, options)
}

fn net_batch(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    net_batch_with(vm, args, 4)
}

fn net_batch_limit(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    net_batch_with(vm, args, int_arg(args, 2))
}

fn net_batch_with(vm: &mut Vm, args: &[JValue], limit: i32) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let requests = text_arg(vm, args, 1);
    let value: serde_json::Value = serde_json::from_str(requests.trim())
        .map_err(|_| illegal_argument(vm, "Invalid batch request"))?;
    let Some(items) = value.as_array() else {
        return Err(illegal_argument(vm, "Invalid batch request"));
    };
    if limit < 1 {
        return Err(illegal_argument(vm, "Batch limit must be positive"));
    }
    let mut parsed = Vec::with_capacity(items.len());
    for item in items {
        let Some(object) = item.as_object() else {
            return Err(illegal_argument(vm, "Invalid batch request"));
        };
        let Some(url) = object.get("url").and_then(serde_json::Value::as_str) else {
            return Err(illegal_argument(vm, "Invalid batch request"));
        };
        let options = match object.get("options") {
            None | Some(serde_json::Value::Null) => String::new(),
            Some(serde_json::Value::Object(options)) => {
                serde_json::Value::Object(options.clone()).to_string()
            }
            _ => return Err(illegal_argument(vm, "Invalid batch request")),
        };
        parsed.push((url.to_owned(), options));
    }
    net_check_open(vm, receiver)?;
    let mut results = Vec::with_capacity(parsed.len());
    for (url, options) in parsed {
        results.push(net_request_result(vm, receiver, &url, &options)?);
    }
    net_result_array(vm, results)
}

fn net_map(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    net_map_with(vm, args, 4)
}

fn net_map_limit(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    net_map_with(vm, args, int_arg(args, 3))
}

fn net_map_with(vm: &mut Vm, args: &[JValue], limit: i32) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let items = args.get(1).copied().unwrap_or(JValue::Null);
    let mapper = args.get(2).copied().unwrap_or(JValue::Null);
    if limit < 1 || items.is_null_ref() || mapper.is_null_ref() {
        return Err(illegal_argument(vm, "Invalid map options"));
    }
    let (JValue::Obj(_), JValue::Obj(_)) = (items, mapper) else {
        return Err(illegal_argument(vm, "Invalid map options"));
    };
    let Some(Native::List(items)) = vm.payload_of(items) else {
        return Err(illegal_argument(vm, "Invalid map options"));
    };
    net_check_open(vm, receiver)?;
    let mut results = Vec::with_capacity(items.len());
    for (index, item) in items.into_iter().enumerate() {
        let index = i32::try_from(index).unwrap_or(i32::MAX);
        let value = vm
            .invoke_virtual_args(
                mapper,
                "apply",
                "(Ljava/lang/Object;I)Ljava/lang/Object;",
                vec![item, JValue::Int(index)],
            )
            .map_err(NatErr::Fatal)?;
        results.push(value);
    }
    vm.alloc_native("Ljava/util/ArrayList;", Native::List(results))
        .map_err(NatErr::Fatal)
}

fn local_site(vm: &Vm, receiver: JValue) -> String {
    map_get(vm, receiver, "site")
        .and_then(|value| vm.str_of_jvalue(value))
        .unwrap_or_default()
}

fn local_init(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let site = text_arg(vm, args, 1);
    if site.is_empty() {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "Local requires a site key"),
        ));
    }
    set_payload(vm, receiver, Native::Map(Vec::new()));
    let site_value = vm.alloc_string(&site);
    map_put(vm, receiver, "site", site_value);
    Ok(JValue::Null)
}

fn local_key(vm: &mut Vm, args: &[JValue]) -> Result<String, NatErr> {
    let key = text_arg(vm, args, 1);
    if key.is_empty() {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "Local requires a nonempty key"),
        ));
    }
    Ok(key)
}

fn local_get(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let key = local_key(vm, args)?;
    let site = local_site(vm, receiver);
    let value = LOCAL_STORE.with(|store| store.borrow().get(&format!("{site}\0{key}")).cloned());
    match value {
        Some(text) => Ok(vm.alloc_string(&text)),
        None => Ok(JValue::Null),
    }
}

fn local_set(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let key = local_key(vm, args)?;
    let value = text_arg(vm, args, 2);
    if value.trim().is_empty() || serde_json::from_str::<serde_json::Value>(&value).is_err() {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "Value must be JSON"),
        ));
    }
    let site = local_site(vm, receiver);
    LOCAL_STORE.with(|store| {
        store.borrow_mut().insert(format!("{site}\0{key}"), value);
    });
    Ok(JValue::Null)
}

fn local_delete(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let key = local_key(vm, args)?;
    let site = local_site(vm, receiver);
    LOCAL_STORE.with(|store| {
        store.borrow_mut().remove(&format!("{site}\0{key}"));
    });
    Ok(JValue::Null)
}

fn local_clear(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let receiver = args.first().copied().unwrap_or(JValue::Null);
    let site = local_site(vm, receiver);
    let prefix = format!("{site}\0");
    LOCAL_STORE.with(|store| {
        store
            .borrow_mut()
            .retain(|key, _| !key.starts_with(&prefix));
    });
    Ok(JValue::Null)
}

fn uri_util_resolve(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let base = text_arg(vm, args, 0);
    let reference = text_arg(vm, args, 1);
    let resolved = resolve_uri_reference(&base, &reference);
    Ok(vm.alloc_string(&resolved))
}

fn resolve_uri_reference(base: &str, reference: &str) -> String {
    if reference.contains("://") {
        return reference.to_owned();
    }
    url::Url::parse(base).map_or_else(
        |_| reference.to_owned(),
        |base| {
            base.join(reference)
                .map_or_else(|_| reference.to_owned(), |joined| joined.to_string())
        },
    )
}

fn uri_util_scheme(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let url = text_arg(vm, args, 0);
    let scheme = parse_uri(url.trim())
        .scheme
        .unwrap_or_default()
        .to_ascii_lowercase();
    Ok(vm.alloc_string(scheme.trim()))
}

fn uri_util_host(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let url = text_arg(vm, args, 0);
    let host = parse_uri(url.trim())
        .host
        .unwrap_or_default()
        .to_ascii_lowercase();
    Ok(vm.alloc_string(host.trim()))
}

fn uri_util_last_segment(url: &str) -> String {
    parse_uri(url.trim())
        .path
        .and_then(|path| {
            let trimmed = path.trim_end_matches('/');
            let segment = trimmed.rsplit('/').next()?;
            if segment.is_empty() {
                None
            } else {
                Some(segment.to_owned())
            }
        })
        .unwrap_or_default()
}

fn uri_util_path(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let url = text_arg(vm, args, 0);
    let segment = uri_util_last_segment(&url);
    Ok(vm.alloc_string(segment.trim()))
}

fn uri_util_strip_query(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let url = text_arg(vm, args, 0);
    let end = url.find(['?', '#']).unwrap_or(url.len());
    Ok(vm.alloc_string(&url[..end]))
}

fn uri_util_get_name(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let url = text_arg(vm, args, 0);
    let path = uri_util_last_segment(&url);
    if !path.is_empty() {
        return Ok(vm.alloc_string(&path));
    }
    let host = parse_uri(url.trim()).host.unwrap_or_default();
    if !host.is_empty() {
        return Ok(vm.alloc_string(&host));
    }
    Ok(vm.alloc_string(&url))
}

// ---- com.github.catvod.utils.Util ----
//
// 静态字段 `OKHTTP`/`CHROME`/`URL_SAFE` 由 `dex.rs::link_util_fields` 注入；
// 静态方法对齐 `Util`（base64/decode 走与 android.util.Base64 相同的标志位语义）。

const UTIL_BASE64_FLAGS: i32 = 2;

fn util_base64_text(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 0);
    let encoded = encode_base64(text.as_bytes(), UTIL_BASE64_FLAGS);
    Ok(vm.alloc_string(&encoded))
}

fn util_base64_bytes(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let bytes = args
        .first()
        .and_then(|value| vm.object_bytes(*value))
        .unwrap_or_default();
    let encoded = encode_base64(&bytes, UTIL_BASE64_FLAGS);
    Ok(vm.alloc_string(&encoded))
}

fn util_base64_text_flags(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 0);
    let encoded = encode_base64(text.as_bytes(), flags_arg(args, 1));
    Ok(vm.alloc_string(&encoded))
}

fn util_base64_bytes_flags(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let bytes = args
        .first()
        .and_then(|value| vm.object_bytes(*value))
        .unwrap_or_default();
    let encoded = encode_base64(&bytes, flags_arg(args, 1));
    Ok(vm.alloc_string(&encoded))
}

fn util_decode(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    util_decode_with(vm, args, UTIL_BASE64_FLAGS)
}

fn util_decode_flags(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    util_decode_with(vm, args, flags_arg(args, 1))
}

fn util_decode_with(vm: &mut Vm, args: &[JValue], flags: i32) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 0);
    let decoded = decode_base64(&text, flags)
        .map_err(|message| NatErr::Throw(vm.throwable_of(ILLEGAL_ARGUMENT, message)))?;
    byte_array(vm, &decoded)
}

fn util_hex2byte(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = text_arg(vm, args, 0);
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut index = 0;
    while index + 1 < bytes.len() {
        let pair = std::str::from_utf8(&bytes[index..index + 2]).unwrap_or_default();
        let Some(value) = i32::from_str_radix(pair, 16).ok() else {
            return Err(NatErr::Throw(vm.throwable_of(
                ILLEGAL_ARGUMENT,
                format!("For input string: \"{pair}\""),
            )));
        };
        out.push(u8::try_from(value & 0xff).unwrap_or_default());
        index += 2;
    }
    byte_array(vm, &out)
}

fn util_contain_or_match(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let text = args.first().and_then(|value| ref_text(vm, *value));
    let pattern = args.get(1).and_then(|value| ref_text(vm, *value));
    let matched = match (text, pattern) {
        (Some(text), Some(pattern)) => {
            text.contains(&pattern)
                || crate::regex_cache::compiled(&format!("^(?:{pattern})$"))
                    .is_some_and(|regex| regex.is_match(&text))
        }
        _ => false,
    };
    Ok(JValue::Int(i32::from(matched)))
}

fn util_substring_default(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    util_substring_with(vm, args.first().copied().unwrap_or(JValue::Null), 1)
}

fn util_substring(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    util_substring_with(
        vm,
        args.first().copied().unwrap_or(JValue::Null),
        int_arg(args, 1),
    )
}

fn util_substring_with(vm: &mut Vm, value: JValue, num: i32) -> Result<JValue, NatErr> {
    let Some(text) = ref_text(vm, value) else {
        return Ok(JValue::Null);
    };
    let Some(num) = usize::try_from(num).ok() else {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "String index out of range"),
        ));
    };
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() <= num {
        return Ok(vm.alloc_string(&text));
    }
    let kept = String::from_utf16_lossy(&units[..units.len() - num]);
    Ok(vm.alloc_string(&kept))
}

fn util_get_ip(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    let ip = local_ipv4().unwrap_or_default();
    Ok(vm.alloc_string(&ip))
}

/// 不实际发包，只借 UDP connect 选路拿到本机默认出口 IPv4；无路由/失败时回 `None`。
fn local_ipv4() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let address = socket.local_addr().ok()?;
    address.is_ipv4().then(|| address.ip().to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    /// 站点 `proxyUrl(Map)` 的地址格式：宿主代理基址 + `do=jar` + `siteKey` + 调用方参数。
    /// 与 TV 的 `Spider.proxyUrl` 一致：`do` / `siteKey` 是保留参数，调用方传了也跳过。
    #[test]
    fn proxy_url_is_built_from_host_base_and_reserved_params_cannot_be_overridden() {
        let base = "http://127.0.0.1:9978/proxy";
        let params = vec![
            ("do".to_owned(), "evil".to_owned()),
            ("siteKey".to_owned(), "evil".to_owned()),
            ("url".to_owned(), "https://a.b/x.m3u8?t=1&s=2".to_owned()),
            ("flag".to_owned(), "不 卡".to_owned()),
        ];
        let url = proxy_url(base, "huashu", &params);
        assert!(
            url.starts_with("http://127.0.0.1:9978/proxy?"),
            "以宿主基址开头：{url}"
        );
        assert!(url.contains("do=jar"), "`do` 固定为 jar：{url}");
        assert!(url.contains("siteKey=huashu"), "`siteKey` 来自实例：{url}");
        assert!(!url.contains("evil"), "保留参数不能被调用方覆盖：{url}");
        assert!(
            url.contains("url=https%3A%2F%2Fa.b%2Fx.m3u8%3Ft%3D1%26s%3D2"),
            "值要整体编码：{url}"
        );
        assert!(
            url.contains("flag=%E4%B8%8D+%E5%8D%A1"),
            "中文与空格按表单编码：{url}"
        );
    }

    #[test]
    fn proxy_url_without_params_still_carries_do_and_site_key() {
        let url = proxy_url("http://127.0.0.1:9978/proxy", "k", &[]);
        assert_eq!(url, "http://127.0.0.1:9978/proxy?do=jar&siteKey=k");
    }

    /// 弹幕地址是固定格式 `spider://<siteKey>/<id>`；缺任一半边都是调用方错误。
    #[test]
    fn danmaku_url_requires_site_key_and_id() {
        assert_eq!(danmaku_url("huashu", "ep1").unwrap(), "spider://huashu/ep1");
        assert!(danmaku_url("", "ep1").is_err());
        assert!(danmaku_url("huashu", "").is_err());
    }

    #[test]
    fn type_spec_parses_generics_wildcards_and_arrays() {
        let list = parse_full_type_spec("Ljava/util/List<Lcom/foo/Bean;>;").unwrap();
        assert_eq!(list.raw, "Ljava/util/List;");
        assert_eq!(list.args.len(), 1);
        assert_eq!(list.args[0].raw, "Lcom/foo/Bean;");
        let nested = parse_full_type_spec(
            "Ljava/util/Map<Ljava/lang/String;Ljava/util/List<Lcom/foo/Bean;>;>;",
        )
        .unwrap();
        assert_eq!(nested.raw, "Ljava/util/Map;");
        assert_eq!(nested.args[0].raw, "Ljava/lang/String;");
        assert_eq!(nested.args[1].raw, "Ljava/util/List;");
        assert_eq!(nested.args[1].args[0].raw, "Lcom/foo/Bean;");
        let wildcard = parse_full_type_spec("Ljava/util/List<+Lcom/foo/Bean;>;").unwrap();
        assert_eq!(wildcard.args[0].raw, "Lcom/foo/Bean;");
        let array = parse_full_type_spec("[Ljava/lang/String;").unwrap();
        assert_eq!(array.raw, "[Ljava/lang/String;");
    }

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
