//! CatVod（CatVod）宿主原生表。
//!
//! 插件 JAR 只带自己的类，`com.github.catvod.*`、`android.*` 由宿主提供。这里用
//! dexvm 的宿主原生函数补齐最小可用面：`Spider` 基类默认实现、`SpiderDebug`、
//! `OkHttp`（接 `pholix-net`）、`okhttp3.*` 最小同步客户端、`com.google.gson.*` 与
//! `com.github.catvod.utils.Json`（底层 `serde_json`）、`android.util.Base64`、
//! `android.text.TextUtils`、`android.util.Log` 与 `android.content.Context`。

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
    let text = args
        .get(1)
        .or_else(|| args.first())
        .and_then(|value| vm.str_of_jvalue(*value))
        .unwrap_or_default();
    Ok(vm.alloc_string(&text))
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
