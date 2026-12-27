//! CatVod（CatVod）宿主原生表。
//!
//! 插件 JAR 只带自己的类，`com.github.catvod.*`、`android.*` 由宿主提供。这里用
//! dexvm 的宿主原生函数补齐最小可用面：`Spider` 基类默认实现、`SpiderDebug`、
//! `OkHttp`（接 `pholix-net`）、`okhttp3.*` 最小同步客户端、`com.google.gson.*`
//!（含 `GsonBuilder`、`toJsonTree` 与普通对象的字段反射序列化）与 `com.github.catvod.utils.Json`
//!（底层 `serde_json`，保留键序）、`android.util.Base64`、`android.text.TextUtils`、
//! `android.util.Log`、`android.content.Context`、`android.net.Uri`、`android.os.Handler`/`Looper`，
//! 以及真实插件 `implements` 所需的 JDK/Android/CatVod 接口 stub。

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use crate::annotations::SerializedNames;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use dexvm::vm::object::{ArrayData, Native};
use dexvm::vm::value::JValue;
use dexvm::vm::{NatErr, NativeEntry, Vm};
use pholix_net::http::{ClientConfig, HttpClient, Request};
use pholix_net::options::RequestOptions;

const IO_EXCEPTION: &str = "Ljava/io/IOException;";
const ILLEGAL_ARGUMENT: &str = "Ljava/lang/IllegalArgumentException;";

thread_local! {
    /// 当前工作线程加载的 JAR 的 `@SerializedName` 映射（`dex.rs` 在启动插件前写入）。
    static SERIALIZED_NAMES: RefCell<SerializedNames> = RefCell::new(HashMap::new());
}

/// 写入当前工作线程的 `@SerializedName` 映射。
pub(crate) fn set_serialized_names(names: SerializedNames) {
    SERIALIZED_NAMES.with(|cell| *cell.borrow_mut() = names);
}

fn serialized_name(class: &str, field: &str) -> Option<String> {
    SERIALIZED_NAMES.with(|cell| {
        cell.borrow()
            .get(class)
            .and_then(|fields| fields.get(field))
            .cloned()
    })
}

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
        return_self,
    ),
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

fn receiver_text(vm: &Vm, args: &[JValue]) -> String {
    args.first()
        .and_then(|value| vm.str_of_jvalue(*value))
        .unwrap_or_default()
}

fn set_receiver_text(vm: &mut Vm, receiver: JValue, text: String) {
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
    let Ok(regex) = regex::Regex::new(&pattern) else {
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

fn send_response(
    method: &str,
    url: &str,
    headers: BTreeMap<String, String>,
    body: Option<String>,
) -> Result<pholix_net::http::HttpResponse, String> {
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

fn set_payload(vm: &mut Vm, value: JValue, native: Native) {
    if let JValue::Obj(id) = value
        && let Some(object) = vm.arena.objects.get_mut(id as usize)
    {
        object.native = Some(native);
    }
}

fn payload_entries(vm: &Vm, value: JValue) -> Vec<(JValue, JValue)> {
    match vm.payload_of(value) {
        Some(Native::Map(entries)) => entries,
        _ => Vec::new(),
    }
}

fn map_get(vm: &Vm, value: JValue, key: &str) -> Option<JValue> {
    payload_entries(vm, value)
        .into_iter()
        .find(|(name, _)| vm.str_of_jvalue(*name).as_deref() == Some(key))
        .map(|(_, item)| item)
}

fn map_put(vm: &mut Vm, value: JValue, key: &str, item: JValue) {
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

fn map_object(vm: &mut Vm, class: &str, entries: Vec<(JValue, JValue)>) -> Result<JValue, NatErr> {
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

fn okhttp_new_call(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let request = args.get(1).copied().unwrap_or(JValue::Null);
    let key = vm.alloc_string("request");
    map_object(vm, "Lokhttp3/Call;", vec![(key, request)])
}

fn okhttp_new_builder(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let _ = receiver;
    map_object(vm, "Lokhttp3/OkHttpClient$Builder;", Vec::new())
}

fn okhttp_build_client(vm: &mut Vm, _args: &[JValue]) -> Result<JValue, NatErr> {
    map_object(vm, "Lokhttp3/OkHttpClient;", Vec::new())
}

fn okhttp_call_execute(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
    let Some(&call) = args.first() else {
        return Err(NatErr::Throw(
            vm.throwable_of(ILLEGAL_ARGUMENT, "Call 缺少接收者"),
        ));
    };
    let request = map_get(vm, call, "request").unwrap_or(JValue::Null);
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
    map_object(
        vm,
        "Lokhttp3/Response;",
        vec![
            (code_key, JValue::Int(i32::from(response.status))),
            (body_key, body_value),
            (headers_key, headers_object),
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
        let converted = json_to_jvalue(vm, &field_ty, json_value)?;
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
    match (class_desc.as_deref(), &value) {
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
        _ => json_element(vm, &value),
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
