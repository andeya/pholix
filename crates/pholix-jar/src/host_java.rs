//! JDK 类的宿主原生表：补 dexvm 内置 `java.*` 没有覆盖、真实 CatVod 插件会用到的方法。
//!
//! 线程池在调用线程同步执行（插件里的 `Executors` 几乎都是 `submit` 后立刻 `get`），
//! 文件系统只做路径运算；两者都只在宿主对象（`Native::Map`）上承载状态。

use dexvm::Context;
use dexvm::vm::object::{ArrayData, ClassOrPrim, Native};
use dexvm::vm::value::JValue;
use dexvm::vm::{NatErr, NativeEntry, Vm};

use crate::host::{entry, map_get, map_object, null, set_payload, text_arg};

/// `java.*` 宿主原生方法。
pub static JAVA_NATIVES: &[NativeEntry] = &[
    entry(
        "Ljava/util/concurrent/Executors;",
        "newSingleThreadExecutor",
        "()Ljava/util/concurrent/ExecutorService;",
        false,
        executor_new,
    ),
    entry(
        "Ljava/util/concurrent/Executors;",
        "newFixedThreadPool",
        "(I)Ljava/util/concurrent/ExecutorService;",
        false,
        executor_new,
    ),
    entry(
        "Ljava/util/concurrent/Executors;",
        "newCachedThreadPool",
        "()Ljava/util/concurrent/ExecutorService;",
        false,
        executor_new,
    ),
    entry(
        "Ljava/util/concurrent/Executors;",
        "newSingleThreadScheduledExecutor",
        "()Ljava/util/concurrent/ScheduledExecutorService;",
        false,
        scheduled_executor_new,
    ),
    entry(
        "Ljava/util/concurrent/Executors;",
        "newScheduledThreadPool",
        "(I)Ljava/util/concurrent/ScheduledExecutorService;",
        false,
        scheduled_executor_new,
    ),
    entry(
        "Ljava/util/concurrent/ExecutorService;",
        "execute",
        "(Ljava/lang/Runnable;)V",
        true,
        executor_execute,
    ),
    entry(
        "Ljava/util/concurrent/ExecutorService;",
        "submit",
        "(Ljava/lang/Runnable;)Ljava/util/concurrent/Future;",
        true,
        executor_submit_runnable,
    ),
    entry(
        "Ljava/util/concurrent/ExecutorService;",
        "submit",
        "(Ljava/util/concurrent/Callable;)Ljava/util/concurrent/Future;",
        true,
        executor_submit_callable,
    ),
    entry(
        "Ljava/util/concurrent/ExecutorService;",
        "shutdown",
        "()V",
        true,
        null,
    ),
    entry(
        "Ljava/util/concurrent/ExecutorService;",
        "shutdownNow",
        "()Ljava/util/List;",
        true,
        empty_list,
    ),
    entry(
        "Ljava/util/concurrent/ExecutorService;",
        "isShutdown",
        "()Z",
        true,
        one,
    ),
    entry(
        "Ljava/util/concurrent/ExecutorService;",
        "isTerminated",
        "()Z",
        true,
        one,
    ),
    entry(
        "Ljava/util/concurrent/ExecutorService;",
        "awaitTermination",
        "(JLjava/util/concurrent/TimeUnit;)Z",
        true,
        one,
    ),
    entry(
        "Ljava/util/concurrent/ScheduledExecutorService;",
        "schedule",
        "(Ljava/lang/Runnable;JLjava/util/concurrent/TimeUnit;)Ljava/util/concurrent/ScheduledFuture;",
        true,
        executor_submit_runnable,
    ),
    entry(
        "Ljava/util/concurrent/ScheduledExecutorService;",
        "schedule",
        "(Ljava/util/concurrent/Callable;JLjava/util/concurrent/TimeUnit;)Ljava/util/concurrent/ScheduledFuture;",
        true,
        executor_submit_callable,
    ),
    entry(
        "Ljava/util/concurrent/ScheduledExecutorService;",
        "scheduleAtFixedRate",
        "(Ljava/lang/Runnable;JJLjava/util/concurrent/TimeUnit;)Ljava/util/concurrent/ScheduledFuture;",
        true,
        future_new,
    ),
    entry(
        "Ljava/util/concurrent/ScheduledExecutorService;",
        "scheduleWithFixedDelay",
        "(Ljava/lang/Runnable;JJLjava/util/concurrent/TimeUnit;)Ljava/util/concurrent/ScheduledFuture;",
        true,
        future_new,
    ),
    entry(
        "Ljava/util/concurrent/Future;",
        "get",
        "()Ljava/lang/Object;",
        true,
        future_get,
    ),
    entry(
        "Ljava/util/concurrent/Future;",
        "get",
        "(JLjava/util/concurrent/TimeUnit;)Ljava/lang/Object;",
        true,
        future_get,
    ),
    entry("Ljava/util/concurrent/Future;", "cancel", "(Z)Z", true, one),
    entry("Ljava/util/concurrent/Future;", "isDone", "()Z", true, one),
    entry(
        "Ljava/util/concurrent/Future;",
        "isCancelled",
        "()Z",
        true,
        zero,
    ),
    entry(
        "Ljava/util/concurrent/Executor;",
        "execute",
        "(Ljava/lang/Runnable;)V",
        true,
        executor_execute,
    ),
    entry(
        "Ljava/util/concurrent/Callable;",
        "call",
        "()Ljava/lang/Object;",
        true,
        null,
    ),
    // java.util.concurrent.TimeUnit：枚举常量由 `link` 挂成静态字段。
    entry(
        "Ljava/util/concurrent/TimeUnit;",
        "sleep",
        "(J)V",
        true,
        null,
    ),
    entry(
        "Ljava/util/concurrent/TimeUnit;",
        "sleep",
        "(JI)V",
        true,
        null,
    ),
    entry(
        "Ljava/util/concurrent/TimeUnit;",
        "toMillis",
        "(J)J",
        true,
        time_unit_to_millis,
    ),
    entry(
        "Ljava/util/concurrent/TimeUnit;",
        "toSeconds",
        "(J)J",
        true,
        time_unit_to_seconds,
    ),
    entry(
        "Ljava/util/concurrent/TimeUnit;",
        "toNanos",
        "(J)J",
        true,
        time_unit_to_nanos,
    ),
    entry(
        "Ljava/util/concurrent/TimeUnit;",
        "convert",
        "(JLjava/util/concurrent/TimeUnit;)J",
        false,
        time_unit_convert,
    ),
    entry(
        "Ljava/util/concurrent/TimeUnit;",
        "valueOf",
        "(Ljava/lang/String;)Ljava/util/concurrent/TimeUnit;",
        false,
        time_unit_value_of,
    ),
    entry(
        "Ljava/lang/concurrent/TimeUnit;",
        "name",
        "()Ljava/lang/String;",
        true,
        unit_name,
    ),
    entry(
        "Ljava/util/concurrent/TimeUnit;",
        "toString",
        "()Ljava/lang/String;",
        true,
        unit_name,
    ),
    // java.lang.reflect：字段列表（dexvm 只有 getDeclaredField(String)）。
    entry(
        "Ljava/lang/Class;",
        "getDeclaredFields",
        "()[Ljava/lang/reflect/Field;",
        true,
        class_declared_fields,
    ),
    entry(
        "Ljava/lang/Class;",
        "getFields",
        "()[Ljava/lang/reflect/Field;",
        true,
        class_declared_fields,
    ),
    entry(
        "Ljava/lang/Class;",
        "getDeclaredMethods",
        "()[Ljava/lang/reflect/Method;",
        true,
        empty_list,
    ),
    entry(
        "Ljava/lang/Class;",
        "getMethods",
        "()[Ljava/lang/reflect/Method;",
        true,
        empty_list,
    ),
    entry(
        "Ljava/lang/Class;",
        "getField",
        "(Ljava/lang/String;)Ljava/lang/reflect/Field;",
        true,
        class_declared_field,
    ),
    entry(
        "Ljava/lang/Class;",
        "getConstructor",
        "([Ljava/lang/Class;)Ljava/lang/reflect/Constructor;",
        true,
        null,
    ),
    entry(
        "Ljava/lang/Class;",
        "getDeclaredConstructor",
        "([Ljava/lang/Class;)Ljava/lang/reflect/Constructor;",
        true,
        null,
    ),
    entry(
        "Ljava/lang/reflect/Field;",
        "getName",
        "()Ljava/lang/String;",
        true,
        reflect_field_name,
    ),
    entry(
        "Ljava/lang/reflect/Field;",
        "toString",
        "()Ljava/lang/String;",
        true,
        reflect_field_name,
    ),
    entry(
        "Ljava/lang/reflect/Method;",
        "getName",
        "()Ljava/lang/String;",
        true,
        empty_text,
    ),
    entry(
        "Ljava/lang/reflect/Method;",
        "invoke",
        "(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        null,
    ),
    entry(
        "Ljava/lang/reflect/Method;",
        "getParameterTypes",
        "()[Ljava/lang/Class;",
        true,
        empty_list,
    ),
    entry(
        "Ljava/lang/reflect/Method;",
        "setAccessible",
        "(Z)V",
        true,
        null,
    ),
    entry(
        "Ljava/lang/reflect/Method;",
        "getReturnType",
        "()Ljava/lang/Class;",
        true,
        null,
    ),
    // 零散 JDK 方法。
    entry(
        "Ljava/io/ByteArrayOutputStream;",
        "<init>",
        "(I)V",
        true,
        byte_array_output_stream_init,
    ),
    entry(
        "Ljava/nio/charset/Charset;",
        "forName",
        "(Ljava/lang/String;)Ljava/nio/charset/Charset;",
        false,
        charset_for_name,
    ),
    entry(
        "Ljava/nio/charset/Charset;",
        "name",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/nio/charset/Charset;",
        "displayName",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/nio/charset/Charset;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/io/StringReader;",
        "<init>",
        "(Ljava/lang/String;)V",
        true,
        string_reader_init,
    ),
    entry(
        "Ljava/io/StringReader;",
        "read",
        "([CII)I",
        true,
        string_reader_read,
    ),
    entry(
        "Ljava/io/StringReader;",
        "read",
        "()I",
        true,
        string_reader_read_one,
    ),
    entry(
        "Ljava/io/StringReader;",
        "skip",
        "(J)J",
        true,
        string_reader_skip,
    ),
    entry("Ljava/io/StringReader;", "ready", "()Z", true, one),
    entry("Ljava/io/StringReader;", "close", "()V", true, null),
    entry(
        "Ljava/io/Reader;",
        "read",
        "([CII)I",
        true,
        string_reader_read,
    ),
    entry("Ljava/io/Reader;", "skip", "(J)J", true, string_reader_skip),
    entry("Ljava/io/Reader;", "close", "()V", true, null),
    entry("Ljava/io/Reader;", "ready", "()Z", true, one),
    entry("Ljava/io/Reader;", "markSupported", "()Z", true, zero),
    entry("Ljava/io/Reader;", "mark", "(I)V", true, null),
    entry("Ljava/io/Reader;", "reset", "()V", true, null),
    entry(
        "Ljava/lang/Character;",
        "forDigit",
        "(II)C",
        true,
        character_for_digit,
    ),
    entry(
        "Ljava/security/KeyFactory;",
        "getInstance",
        "(Ljava/lang/String;)Ljava/security/KeyFactory;",
        false,
        key_factory_new,
    ),
    entry(
        "Ljava/security/KeyPairGenerator;",
        "getInstance",
        "(Ljava/lang/String;)Ljava/security/KeyPairGenerator;",
        false,
        key_pair_generator_new,
    ),
    entry(
        "Ljava/security/KeyPairGenerator;",
        "initialize",
        "(I)V",
        true,
        null,
    ),
    entry(
        "Ljava/security/KeyPairGenerator;",
        "initialize",
        "(ILjava/security/SecureRandom;)V",
        true,
        null,
    ),
    entry(
        "Ljava/security/KeyFactory;",
        "generatePublic",
        "(Ljava/security/spec/KeySpec;)Ljava/security/PublicKey;",
        true,
        null,
    ),
    entry(
        "Ljava/security/KeyFactory;",
        "generatePrivate",
        "(Ljava/security/spec/KeySpec;)Ljava/security/PrivateKey;",
        true,
        null,
    ),
    entry("Ljava/security/SecureRandom;", "<init>", "()V", true, null),
    entry(
        "Ljava/security/cert/CertificateFactory;",
        "getInstance",
        "(Ljava/lang/String;)Ljava/security/cert/CertificateFactory;",
        false,
        generic_instance,
    ),
    entry(
        "Ljava/security/cert/CertificateFactory;",
        "generateCertificate",
        "(Ljava/io/InputStream;)Ljava/security/cert/Certificate;",
        true,
        null,
    ),
    // java.net：URL.openConnection 与宽松的 URL 编解码（dexvm 对未知 charset 名直接抛错）。
    entry(
        "Ljava/net/URL;",
        "openConnection",
        "()Ljava/net/URLConnection;",
        true,
        url_open_connection,
    ),
    entry(
        "Ljava/net/URL;",
        "openStream",
        "()Ljava/io/InputStream;",
        true,
        url_open_stream,
    ),
    entry("Ljava/net/URLConnection;", "connect", "()V", true, null),
    entry(
        "Ljava/net/URLConnection;",
        "setConnectTimeout",
        "(I)V",
        true,
        null,
    ),
    entry(
        "Ljava/net/URLConnection;",
        "setReadTimeout",
        "(I)V",
        true,
        null,
    ),
    entry(
        "Ljava/net/URLConnection;",
        "setRequestProperty",
        "(Ljava/lang/String;Ljava/lang/String;)V",
        true,
        connection_set_header,
    ),
    entry(
        "Ljava/net/URLConnection;",
        "addRequestProperty",
        "(Ljava/lang/String;Ljava/lang/String;)V",
        true,
        connection_set_header,
    ),
    entry(
        "Ljava/net/HttpURLConnection;",
        "setRequestMethod",
        "(Ljava/lang/String;)V",
        true,
        connection_set_method,
    ),
    entry(
        "Ljava/net/HttpURLConnection;",
        "getResponseCode",
        "()I",
        true,
        connection_response_code,
    ),
    entry(
        "Ljava/net/HttpURLConnection;",
        "getResponseMessage",
        "()Ljava/lang/String;",
        true,
        empty_text,
    ),
    entry(
        "Ljava/net/HttpURLConnection;",
        "getInputStream",
        "()Ljava/io/InputStream;",
        true,
        connection_input_stream,
    ),
    entry(
        "Ljava/net/HttpURLConnection;",
        "setInstanceFollowRedirects",
        "(Z)V",
        true,
        null,
    ),
    entry(
        "Ljava/net/HttpURLConnection;",
        "setDoInput",
        "(Z)V",
        true,
        null,
    ),
    entry(
        "Ljava/net/HttpURLConnection;",
        "setDoOutput",
        "(Z)V",
        true,
        null,
    ),
    entry(
        "Ljava/net/HttpURLConnection;",
        "getHeaderField",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        connection_header_field,
    ),
    entry(
        "Ljava/net/HttpURLConnection;",
        "getHeaderFields",
        "()Ljava/util/Map;",
        true,
        connection_header_fields,
    ),
    entry(
        "Ljava/net/URLEncoder;",
        "encode",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        true,
        url_encoder_encode,
    ),
    entry(
        "Ljava/net/URLEncoder;",
        "encode",
        "(Ljava/lang/String;Ljava/nio/charset/Charset;)Ljava/lang/String;",
        true,
        url_encoder_encode,
    ),
    entry(
        "Ljava/net/URLEncoder;",
        "encode",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        url_encoder_encode,
    ),
    entry(
        "Ljava/net/URLDecoder;",
        "decode",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        true,
        url_decoder_decode,
    ),
    entry(
        "Ljava/net/URLDecoder;",
        "decode",
        "(Ljava/lang/String;Ljava/nio/charset/Charset;)Ljava/lang/String;",
        true,
        url_decoder_decode,
    ),
    entry(
        "Ljava/net/URLDecoder;",
        "decode",
        "(Ljava/lang/String;)Ljava/lang/String;",
        true,
        url_decoder_decode,
    ),
    // java.sql / java.util 零散类型。
    entry("Ljava/sql/Date;", "<init>", "(J)V", true, sql_date_init),
    entry(
        "Ljava/sql/Date;",
        "valueOf",
        "(Ljava/lang/String;)Ljava/sql/Date;",
        false,
        sql_date_value_of,
    ),
    entry("Ljava/sql/Date;", "getTime", "()J", true, sql_date_get_time),
    entry(
        "Ljava/sql/Date;",
        "toString",
        "()Ljava/lang/String;",
        true,
        sql_date_to_string,
    ),
    entry("Ljava/util/BitSet;", "<init>", "()V", true, map_init),
    entry("Ljava/util/BitSet;", "<init>", "(I)V", true, map_init),
    entry("Ljava/util/BitSet;", "set", "(I)V", true, bit_set),
    entry("Ljava/util/BitSet;", "set", "(IZ)V", true, bit_set_value),
    entry("Ljava/util/BitSet;", "get", "(I)Z", true, bit_get),
    entry("Ljava/util/BitSet;", "clear", "(I)V", true, bit_clear),
    entry(
        "Ljava/util/BitSet;",
        "cardinality",
        "()I",
        true,
        bit_cardinality,
    ),
    entry("Ljava/util/BitSet;", "isEmpty", "()Z", true, bit_is_empty),
    entry(
        "Ljava/util/BitSet;",
        "nextSetBit",
        "(I)I",
        true,
        bit_next_set_bit,
    ),
    entry(
        "Ljava/util/AbstractMap$SimpleEntry;",
        "<init>",
        "(Ljava/lang/Object;Ljava/lang/Object;)V",
        true,
        simple_entry_init,
    ),
    entry(
        "Ljava/util/AbstractMap$SimpleEntry;",
        "getKey",
        "()Ljava/lang/Object;",
        true,
        simple_entry_key,
    ),
    entry(
        "Ljava/util/AbstractMap$SimpleEntry;",
        "getValue",
        "()Ljava/lang/Object;",
        true,
        simple_entry_value,
    ),
    entry(
        "Ljava/util/AbstractMap$SimpleEntry;",
        "setValue",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        true,
        simple_entry_set_value,
    ),
    entry(
        "Ljava/io/FilenameFilter;",
        "accept",
        "(Ljava/io/File;Ljava/lang/String;)Z",
        true,
        one,
    ),
    entry(
        "Ljava/io/File;",
        "separator",
        "()Ljava/lang/String;",
        false,
        file_separator,
    ),
    entry(
        "Ljava/io/File;",
        "listFiles",
        "()[Ljava/io/File;",
        true,
        empty_list,
    ),
    entry(
        "Ljava/io/File;",
        "listFiles",
        "(Ljava/io/FilenameFilter;)[Ljava/io/File;",
        true,
        empty_list,
    ),
    entry(
        "Ljava/io/File;",
        "getName",
        "()Ljava/lang/String;",
        true,
        file_name,
    ),
    entry(
        "Ljava/io/File;",
        "getAbsolutePath",
        "()Ljava/lang/String;",
        true,
        file_path,
    ),
    entry(
        "Ljava/io/File;",
        "getPath",
        "()Ljava/lang/String;",
        true,
        file_path,
    ),
    entry(
        "Ljava/io/File;",
        "getCanonicalPath",
        "()Ljava/lang/String;",
        true,
        file_path,
    ),
    entry(
        "Ljava/io/File;",
        "getParent",
        "()Ljava/lang/String;",
        true,
        file_parent,
    ),
    entry("Ljava/io/File;", "createNewFile", "()Z", true, zero),
    entry("Ljava/io/File;", "delete", "()Z", true, zero),
    entry("Ljava/io/File;", "mkdir", "()Z", true, zero),
    entry("Ljava/io/File;", "isFile", "()Z", true, zero),
    entry("Ljava/io/File;", "isHidden", "()Z", true, zero),
    entry("Ljava/io/File;", "canRead", "()Z", true, zero),
    entry("Ljava/io/File;", "canWrite", "()Z", true, zero),
    entry("Ljava/io/File;", "lastModified", "()J", true, zero_long),
    entry(
        "Ljava/io/File;",
        "listRoots",
        "()[Ljava/io/File;",
        false,
        empty_list,
    ),
    entry(
        "Ljavax/net/ssl/X509TrustManager;",
        "checkClientTrusted",
        "([Ljava/lang/String;Ljava/lang/String;)V",
        true,
        null,
    ),
    entry(
        "Ljavax/net/ssl/X509TrustManager;",
        "checkServerTrusted",
        "([Ljava/lang/String;Ljava/lang/String;)V",
        true,
        null,
    ),
    entry(
        "Ljavax/net/ssl/X509TrustManager;",
        "getAcceptedIssuers",
        "()[Ljava/security/cert/X509Certificate;",
        true,
        empty_list,
    ),
    entry(
        "Ljavax/net/ssl/HostnameVerifier;",
        "verify",
        "(Ljava/lang/String;Ljavax/net/ssl/SSLSession;)Z",
        true,
        one,
    ),
    entry(
        "Ljavax/net/ssl/SSLContext;",
        "getInstance",
        "(Ljava/lang/String;)Ljavax/net/ssl/SSLContext;",
        false,
        generic_instance,
    ),
    entry(
        "Ljavax/net/ssl/SSLContext;",
        "init",
        "([Ljavax/net/ssl/KeyManager;[Ljavax/net/ssl/TrustManager;Ljava/security/SecureRandom;)V",
        true,
        null,
    ),
    entry(
        "Ljavax/net/ssl/SSLContext;",
        "getSocketFactory",
        "()Ljavax/net/ssl/SSLSocketFactory;",
        true,
        null,
    ),
    entry(
        "Ljavax/net/ssl/TrustManagerFactory;",
        "getInstance",
        "(Ljava/lang/String;)Ljavax/net/ssl/TrustManagerFactory;",
        false,
        generic_instance,
    ),
    entry(
        "Ljavax/net/ssl/TrustManagerFactory;",
        "init",
        "(Ljava/security/KeyStore;)V",
        true,
        null,
    ),
    entry(
        "Ljavax/net/ssl/TrustManagerFactory;",
        "getTrustManagers",
        "()[Ljavax/net/ssl/TrustManager;",
        true,
        empty_list,
    ),
    entry(
        "Ljava/security/KeyStore;",
        "getInstance",
        "(Ljava/lang/String;)Ljava/security/KeyStore;",
        false,
        generic_instance,
    ),
    entry(
        "Ljava/security/KeyStore;",
        "getDefaultType",
        "()Ljava/lang/String;",
        false,
        default_key_store_type,
    ),
    entry(
        "Ljava/security/KeyStore;",
        "load",
        "(Ljava/io/InputStream;[C)V",
        true,
        null,
    ),
];

/// 需要标记为 interface 的 `java.*` 宿主类。
pub static JAVA_INTERFACES: &[&str] = &[
    "Ljava/util/concurrent/Executor;",
    "Ljava/util/concurrent/Callable;",
    "Ljava/io/FilenameFilter;",
    "Ljavax/net/ssl/X509TrustManager;",
    "Ljavax/net/ssl/HostnameVerifier;",
];

/// 宿主类之间的继承关系（子类 → 父类描述符）。
static SUPERCLASSES: &[(&str, &str)] = &[
    (
        "Ljava/util/concurrent/ExecutorService;",
        "Ljava/util/concurrent/Executor;",
    ),
    (
        "Ljava/util/concurrent/ScheduledExecutorService;",
        "Ljava/util/concurrent/ExecutorService;",
    ),
    ("Ljava/net/HttpURLConnection;", "Ljava/net/URLConnection;"),
    ("Ljava/io/StringReader;", "Ljava/io/Reader;"),
];

/// `TimeUnit` 枚举常量 → 1 单位等于多少纳秒。
const TIME_UNITS: &[(&str, i64)] = &[
    ("NANOSECONDS", 1),
    ("MICROSECONDS", 1_000),
    ("MILLISECONDS", 1_000_000),
    ("SECONDS", 1_000_000_000),
    ("MINUTES", 60_000_000_000),
    ("HOURS", 3_600_000_000_000),
    ("DAYS", 86_400_000_000_000),
];

/// 把宿主静态字段、继承关系挂到已加载的类上；`dex.rs` 在注册原生表后调用。
///
/// # Errors
/// 宿主类未注册或类索引无效。
pub fn link(ctx: &mut Context) -> Result<(), String> {
    let vm = ctx.vm();
    for desc in JAVA_INTERFACES {
        let class = vm
            .ensure_class_by_desc(desc)
            .map_err(|error| format!("宿主接口加载失败（{desc}）：{error}"))?;
        if let Some(slot) = vm.classes.get_mut(class as usize) {
            slot.is_interface = true;
            slot.is_abstract = true;
            slot.access_flags |= dexvm::vm::class::ACC_INTERFACE | dexvm::vm::class::ACC_ABSTRACT;
        }
    }
    for (class, superclass) in SUPERCLASSES {
        let class = vm
            .ensure_class_by_desc(class)
            .map_err(|error| format!("宿主类加载失败（{class}）：{error}"))?;
        let superclass = vm
            .ensure_class_by_desc(superclass)
            .map_err(|error| format!("宿主类加载失败（{superclass}）：{error}"))?;
        let Some(slot) = vm.classes.get_mut(class as usize) else {
            return Err(format!("宿主类索引无效：{class}"));
        };
        slot.superclass = Some(superclass);
    }
    let time_unit = vm
        .ensure_class_by_desc("Ljava/util/concurrent/TimeUnit;")
        .map_err(|error| format!("TimeUnit 宿主类加载失败：{error}"))?;
    for (name, nanos) in TIME_UNITS {
        let value = time_unit_object(vm, name, *nanos).map_err(|error| format!("{error:?}"))?;
        set_static(vm, time_unit, name, value)?;
    }
    Ok(())
}

fn set_static(vm: &mut Vm, class: u32, name: &str, value: JValue) -> Result<(), String> {
    let name_id = vm.intern(name);
    let ty_id = vm.intern("Ljava/util/concurrent/TimeUnit;");
    let Some(entry) = vm.classes.get_mut(class as usize) else {
        return Err(format!("宿主类索引无效：{class}"));
    };
    let offset = entry.statics.len() as u32;
    entry.statics.push(value);
    entry.statics_lazy.push(None);
    entry
        .static_fields
        .insert((name_id, ty_id), (class, offset));
    Ok(())
}

// ---- 通用值 ----

type Res = Result<JValue, NatErr>;

fn zero(_vm: &mut Vm, _args: &[JValue]) -> Res {
    Ok(JValue::Int(0))
}

fn zero_long(_vm: &mut Vm, _args: &[JValue]) -> Res {
    Ok(JValue::Long(0))
}

fn one(_vm: &mut Vm, _args: &[JValue]) -> Res {
    Ok(JValue::Int(1))
}

fn empty_text(vm: &mut Vm, _args: &[JValue]) -> Res {
    Ok(vm.alloc_string(""))
}

fn empty_list(vm: &mut Vm, _args: &[JValue]) -> Res {
    object_array(vm, Vec::new())
}

fn object_array(vm: &mut Vm, items: Vec<JValue>) -> Res {
    let class = vm
        .ensure_class_by_desc("[Ljava/lang/Object;")
        .map_err(NatErr::Fatal)?;
    Ok(JValue::Obj(vm.arena.alloc(
        class,
        Vec::new(),
        Some(Native::Array(ArrayData::Obj(items))),
    )))
}

fn map_init(vm: &mut Vm, args: &[JValue]) -> Res {
    if let Some(&receiver) = args.first() {
        set_payload(vm, receiver, Native::Map(Vec::new()));
    }
    Ok(JValue::Null)
}

fn long_arg(args: &[JValue], index: usize) -> i64 {
    match args.get(index) {
        Some(JValue::Long(value)) => *value,
        Some(JValue::Int(value)) => i64::from(*value),
        _ => 0,
    }
}

/// 没有真实实现、但只要能构造就能让插件走通的对象（算法名只做记录）。
fn generic_instance(vm: &mut Vm, _args: &[JValue]) -> Res {
    map_object(vm, "Ljava/lang/Object;", Vec::new())
}

fn default_key_store_type(vm: &mut Vm, _args: &[JValue]) -> Res {
    Ok(vm.alloc_string("BKS"))
}

// ---- Executors ----

fn executor_new(vm: &mut Vm, _args: &[JValue]) -> Res {
    map_object(vm, "Ljava/util/concurrent/ExecutorService;", Vec::new())
}

fn scheduled_executor_new(vm: &mut Vm, _args: &[JValue]) -> Res {
    map_object(
        vm,
        "Ljava/util/concurrent/ScheduledExecutorService;",
        Vec::new(),
    )
}

fn executor_execute(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&runnable) = args.get(1) else {
        return Ok(JValue::Null);
    };
    vm.invoke_virtual_args(runnable, "run", "()V", vec![])
        .map_err(NatErr::Fatal)?;
    Ok(JValue::Null)
}

fn executor_submit_runnable(vm: &mut Vm, args: &[JValue]) -> Res {
    executor_execute(vm, args)?;
    future_with(vm, JValue::Null)
}

fn executor_submit_callable(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&callable) = args.get(1) else {
        return future_with(vm, JValue::Null);
    };
    let value = vm
        .invoke_virtual_args(callable, "call", "()Ljava/lang/Object;", vec![])
        .map_err(NatErr::Fatal)?;
    future_with(vm, value)
}

fn future_new(vm: &mut Vm, _args: &[JValue]) -> Res {
    map_object(vm, "Ljava/util/concurrent/ScheduledFuture;", Vec::new())
}

fn future_with(vm: &mut Vm, value: JValue) -> Res {
    let key = vm.alloc_string("value");
    map_object(vm, "Ljava/util/concurrent/Future;", vec![(key, value)])
}

fn future_get(vm: &mut Vm, args: &[JValue]) -> Res {
    Ok(args
        .first()
        .and_then(|future| map_get(vm, *future, "value"))
        .unwrap_or(JValue::Null))
}

// ---- TimeUnit ----

fn time_unit_object(vm: &mut Vm, name: &str, nanos: i64) -> Res {
    let name_key = vm.alloc_string("name");
    let name_value = vm.alloc_string(name);
    let nanos_key = vm.alloc_string("nanos");
    map_object(
        vm,
        "Ljava/util/concurrent/TimeUnit;",
        vec![(name_key, name_value), (nanos_key, JValue::Long(nanos))],
    )
}

fn unit_nanos(vm: &Vm, unit: JValue) -> i64 {
    map_get(vm, unit, "nanos")
        .and_then(|value| match value {
            JValue::Long(nanos) => Some(nanos),
            JValue::Int(nanos) => Some(i64::from(nanos)),
            _ => None,
        })
        .unwrap_or(1_000_000_000)
}

fn unit_name(vm: &mut Vm, args: &[JValue]) -> Res {
    Ok(map_get(vm, args.first().copied().unwrap_or(JValue::Null), "name").unwrap_or(JValue::Null))
}

fn time_unit_value_of(vm: &mut Vm, args: &[JValue]) -> Res {
    let wanted = text_arg(vm, args, 0);
    let (_, nanos) = TIME_UNITS
        .iter()
        .find(|(name, _)| *name == wanted)
        .copied()
        .unwrap_or(("SECONDS", 1_000_000_000));
    time_unit_object(vm, &wanted, nanos)
}

fn scale(value: i64, from: i64, to: i64) -> i64 {
    if to == 0 {
        return 0;
    }
    value.saturating_mul(from) / to
}

fn time_unit_to_millis(vm: &mut Vm, args: &[JValue]) -> Res {
    let unit = args.first().copied().unwrap_or(JValue::Null);
    Ok(JValue::Long(scale(
        long_arg(args, 1),
        unit_nanos(vm, unit),
        1_000_000,
    )))
}

fn time_unit_to_seconds(vm: &mut Vm, args: &[JValue]) -> Res {
    let unit = args.first().copied().unwrap_or(JValue::Null);
    Ok(JValue::Long(scale(
        long_arg(args, 1),
        unit_nanos(vm, unit),
        1_000_000_000,
    )))
}

fn time_unit_to_nanos(vm: &mut Vm, args: &[JValue]) -> Res {
    let unit = args.first().copied().unwrap_or(JValue::Null);
    Ok(JValue::Long(scale(
        long_arg(args, 1),
        unit_nanos(vm, unit),
        1,
    )))
}

fn time_unit_convert(vm: &mut Vm, args: &[JValue]) -> Res {
    let unit = args.get(2).copied().unwrap_or(JValue::Null);
    Ok(JValue::Long(scale(
        long_arg(args, 1),
        unit_nanos(vm, unit),
        unit_nanos(vm, args.first().copied().unwrap_or(JValue::Null)),
    )))
}

// ---- java.lang.reflect ----

fn class_id_of(vm: &Vm, value: JValue) -> Option<u32> {
    match vm.payload_of(value) {
        Some(Native::ClassObj(ClassOrPrim::Class(class))) => Some(class),
        _ => None,
    }
}

fn class_declared_fields(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(class) = args.first().and_then(|value| class_id_of(vm, *value)) else {
        return empty_list(vm, &[]);
    };
    let Some(info) = vm.classes.get(class as usize) else {
        return empty_list(vm, &[]);
    };
    let mut names: Vec<(u32, u32)> = info
        .instance_fields
        .iter()
        .map(|(name, _, _)| (class, *name))
        .collect();
    for (name, _) in info.static_fields.keys() {
        names.push((class, *name));
    }
    let mut fields = Vec::with_capacity(names.len());
    for (owner, name) in names {
        fields.push(
            vm.alloc_native(
                "Ljava/lang/reflect/Field;",
                Native::Field { class: owner, name },
            )
            .map_err(NatErr::Fatal)?,
        );
    }
    object_array(vm, fields)
}

fn class_declared_field(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(class) = args.first().and_then(|value| class_id_of(vm, *value)) else {
        return Ok(JValue::Null);
    };
    let name = text_arg(vm, args, 1);
    let name_id = vm.intern(&name);
    vm.alloc_native(
        "Ljava/lang/reflect/Field;",
        Native::Field {
            class,
            name: name_id,
        },
    )
    .map_err(NatErr::Fatal)
}

fn reflect_field_name(vm: &mut Vm, args: &[JValue]) -> Res {
    let name = match args.first().and_then(|value| vm.payload_of(*value)) {
        Some(Native::Field { name, .. }) => vm.str_of(name).to_owned(),
        _ => String::new(),
    };
    Ok(vm.alloc_string(&name))
}

// ---- 零散 JDK ----

fn byte_array_output_stream_init(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    vm.invoke_virtual_args(receiver, "<init>", "()V", vec![])
        .map_err(NatErr::Fatal)
}

fn character_for_digit(_vm_vm: &mut Vm, args: &[JValue]) -> Res {
    let digit = match args.first() {
        Some(JValue::Int(value)) => *value,
        _ => -1,
    };
    let radix = match args.get(1) {
        Some(JValue::Int(value)) => *value,
        _ => 10,
    };
    if !(0..radix).contains(&digit) || !(2..=36).contains(&radix) {
        return Ok(JValue::Int(-1));
    }
    let ch = std::char::from_digit(digit as u32, radix as u32).unwrap_or('\0');
    Ok(JValue::Int(i32::from(ch as u16)))
}

fn key_factory_new(vm: &mut Vm, _args: &[JValue]) -> Res {
    map_object(vm, "Ljava/security/KeyFactory;", Vec::new())
}

fn key_pair_generator_new(vm: &mut Vm, _args: &[JValue]) -> Res {
    map_object(vm, "Ljava/security/KeyPairGenerator;", Vec::new())
}

fn sql_date_object(vm: &mut Vm, millis: i64) -> Res {
    let key = vm.alloc_string("millis");
    map_object(vm, "Ljava/sql/Date;", vec![(key, JValue::Long(millis))])
}

fn sql_date_init(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let key = vm.alloc_string("millis");
    set_payload(
        vm,
        receiver,
        Native::Map(vec![(key, JValue::Long(long_arg(args, 1)))]),
    );
    Ok(JValue::Null)
}

fn sql_date_millis(vm: &Vm, args: &[JValue]) -> i64 {
    args.first()
        .and_then(|date| map_get(vm, *date, "millis"))
        .and_then(|value| match value {
            JValue::Long(millis) => Some(millis),
            JValue::Int(millis) => Some(i64::from(millis)),
            _ => None,
        })
        .unwrap_or(0)
}

/// `yyyy-mm-dd`（Java 的 `Date.valueOf` 只接受这个形状）。
fn sql_date_value_of(vm: &mut Vm, args: &[JValue]) -> Res {
    let text = text_arg(vm, args, 0);
    let millis = text
        .split('-')
        .map(str::parse::<i64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()
        .filter(|parts| parts.len() == 3)
        .and_then(|parts| {
            days_from_civil(parts[0], parts[1], parts[2]).map(|days| days * 86_400_000)
        })
        .unwrap_or(0);
    sql_date_object(vm, millis)
}

fn sql_date_get_time(vm: &mut Vm, args: &[JValue]) -> Res {
    Ok(JValue::Long(sql_date_millis(vm, args)))
}

fn sql_date_to_string(vm: &mut Vm, args: &[JValue]) -> Res {
    let days = sql_date_millis(vm, args).div_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    Ok(vm.alloc_string(&format!("{year:04}-{month:02}-{day:02}")))
}

/// 公历日期到 1970-01-01 的天数（Howard Hinnant 的算法）。
fn days_from_civil(year: i64, month: i64, day: i64) -> Option<i64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn bitset_slots(vm: &Vm, value: JValue) -> Vec<JValue> {
    map_get(vm, value, "bits")
        .map(|bits| match vm.payload_of(bits) {
            Some(Native::Array(ArrayData::Int(items))) => {
                items.iter().map(|bit| JValue::Int(*bit)).collect()
            }
            _ => Vec::new(),
        })
        .unwrap_or_default()
}

/// `BitSet` 用一张 `Int[]`（0/1）当位图，索引即位号。
fn bitset_with(vm: &mut Vm, receiver: JValue, bits: Vec<JValue>) -> Res {
    let class = vm.ensure_class_by_desc("[I").map_err(NatErr::Fatal)?;
    let array = JValue::Obj(
        vm.arena.alloc(
            class,
            Vec::new(),
            Some(Native::Array(ArrayData::Int(
                bits.iter()
                    .map(|bit| match bit {
                        JValue::Int(value) => *value,
                        _ => 0,
                    })
                    .collect(),
            ))),
        ),
    );
    let key = vm.alloc_string("bits");
    set_payload(vm, receiver, Native::Map(vec![(key, array)]));
    Ok(JValue::Null)
}

fn bit_at(vm: &Vm, receiver: JValue, index: i32) -> (Vec<JValue>, i32) {
    let bits = bitset_slots(vm, receiver);
    let index = index.max(0) as usize;
    let current = bits
        .get(index)
        .and_then(|bit| match bit {
            JValue::Int(value) => Some(*value),
            _ => None,
        })
        .unwrap_or(0);
    (bits, current)
}

fn bit_set(vm: &mut Vm, args: &[JValue]) -> Res {
    bit_set_value(vm, &[args[0], args[1], JValue::Int(1)])
}

fn bit_set_value(vm: &mut Vm, args: &[JValue]) -> Res {
    let (Some(&receiver), Some(&JValue::Int(index)), Some(&JValue::Int(flag))) =
        (args.first(), args.get(1), args.get(2))
    else {
        return Ok(JValue::Null);
    };
    let (mut bits, _) = bit_at(vm, receiver, index);
    let value = i32::from(flag != 0);
    if bits.len() <= index.max(0) as usize {
        bits.resize(index.max(0) as usize + 1, JValue::Int(0));
    }
    bits[index.max(0) as usize] = JValue::Int(value);
    bitset_with(vm, receiver, bits)
}

fn bit_get(vm: &mut Vm, args: &[JValue]) -> Res {
    let (Some(&receiver), Some(&JValue::Int(index))) = (args.first(), args.get(1)) else {
        return Ok(JValue::Int(0));
    };
    let (_, current) = bit_at(vm, receiver, index);
    Ok(JValue::Int(current))
}

fn bit_clear(vm: &mut Vm, args: &[JValue]) -> Res {
    bit_set_value(vm, &[args[0], args[1], JValue::Int(0)])
}

fn bit_cardinality(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Int(0));
    };
    let count = bitset_slots(vm, receiver)
        .iter()
        .filter(|bit| matches!(bit, JValue::Int(1)))
        .count();
    Ok(JValue::Int(i32::try_from(count).unwrap_or(i32::MAX)))
}

fn bit_is_empty(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Int(1));
    };
    let empty = bitset_slots(vm, receiver)
        .iter()
        .all(|bit| matches!(bit, JValue::Int(0)))
        || bitset_slots(vm, receiver).is_empty();
    Ok(JValue::Int(i32::from(empty)))
}

fn bit_next_set_bit(vm: &mut Vm, args: &[JValue]) -> Res {
    let (Some(&receiver), Some(&JValue::Int(from))) = (args.first(), args.get(1)) else {
        return Ok(JValue::Int(-1));
    };
    let bits = bitset_slots(vm, receiver);
    let next = bits
        .iter()
        .enumerate()
        .skip(from.max(0) as usize)
        .find(|(_, bit)| matches!(bit, JValue::Int(1)))
        .map(|(index, _)| index)
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1);
    Ok(JValue::Int(next))
}

fn simple_entry_init(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let key = vm.alloc_string("key");
    let value = vm.alloc_string("value");
    let entries = vec![
        (key, args.get(1).copied().unwrap_or(JValue::Null)),
        (value, args.get(2).copied().unwrap_or(JValue::Null)),
    ];
    set_payload(vm, receiver, Native::Map(entries));
    Ok(JValue::Null)
}

fn simple_entry_key(vm: &mut Vm, args: &[JValue]) -> Res {
    Ok(args
        .first()
        .and_then(|entry| map_get(vm, *entry, "key"))
        .unwrap_or(JValue::Null))
}

fn simple_entry_value(vm: &mut Vm, args: &[JValue]) -> Res {
    Ok(args
        .first()
        .and_then(|entry| map_get(vm, *entry, "value"))
        .unwrap_or(JValue::Null))
}

fn simple_entry_set_value(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let previous = map_get(vm, receiver, "value").unwrap_or(JValue::Null);
    crate::host::map_put(
        vm,
        receiver,
        "value",
        args.get(1).copied().unwrap_or(JValue::Null),
    );
    Ok(previous)
}

fn file_separator(vm: &mut Vm, _args: &[JValue]) -> Res {
    Ok(vm.alloc_string("/"))
}

fn file_path_value(vm: &Vm, value: JValue) -> String {
    match vm.payload_of(value) {
        Some(Native::File { path }) => path.clone(),
        _ => String::new(),
    }
}

fn file_name(vm: &mut Vm, args: &[JValue]) -> Res {
    let path = args
        .first()
        .map(|file| file_path_value(vm, *file))
        .unwrap_or_default();
    let name = path.rsplit('/').next().unwrap_or(&path);
    Ok(vm.alloc_string(name))
}

fn file_path(vm: &mut Vm, args: &[JValue]) -> Res {
    let path = args
        .first()
        .map(|file| file_path_value(vm, *file))
        .unwrap_or_default();
    Ok(vm.alloc_string(&path))
}

fn file_parent(vm: &mut Vm, args: &[JValue]) -> Res {
    let path = args
        .first()
        .map(|file| file_path_value(vm, *file))
        .unwrap_or_default();
    match path.rsplit_once('/') {
        Some(("", _)) => Ok(vm.alloc_string("/")),
        Some((parent, _)) => Ok(vm.alloc_string(parent)),
        None => Ok(JValue::Null),
    }
}

// ---- java.net ----

fn url_text(vm: &Vm, args: &[JValue], index: usize) -> String {
    vm.str_of_jvalue(args.get(index).copied().unwrap_or(JValue::Null))
        .or_else(|| {
            args.get(index)
                .and_then(|url| map_get(vm, *url, "url"))
                .and_then(|value| vm.str_of_jvalue(value))
        })
        .unwrap_or_default()
}

fn url_open_connection(vm: &mut Vm, args: &[JValue]) -> Res {
    let url = url_text(vm, args, 0);
    let url_key = vm.alloc_string("url");
    let headers_key = vm.alloc_string("headers");
    let headers = map_object(vm, "Ljava/lang/Object;", Vec::new())?;
    let url_value = vm.alloc_string(&url);
    map_object(
        vm,
        "Ljava/net/HttpURLConnection;",
        vec![(url_key, url_value), (headers_key, headers)],
    )
}
fn url_open_stream(vm: &mut Vm, args: &[JValue]) -> Res {
    let connection = url_open_connection(vm, args)?;
    connection_input_stream(vm, &[connection])
}

fn connection_set_header(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let name = text_arg(vm, args, 1);
    let value = vm.alloc_string(&text_arg(vm, args, 2));
    let Some(headers) = map_get(vm, receiver, "headers") else {
        return Ok(JValue::Null);
    };
    crate::host::map_put(vm, headers, &name, value);
    Ok(JValue::Null)
}

fn connection_set_method(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let method = vm.alloc_string(&text_arg(vm, args, 1));
    crate::host::map_put(vm, receiver, "method", method);
    Ok(JValue::Null)
}

/// 真正发请求；结果缓存在连接对象上，`getResponseCode`/`getInputStream` 共用。
fn connection_perform(vm: &mut Vm, receiver: JValue) -> Res {
    if map_get(vm, receiver, "status").is_some() {
        return Ok(JValue::Null);
    }
    let url = map_get(vm, receiver, "url")
        .and_then(|value| vm.str_of_jvalue(value))
        .unwrap_or_default();
    let method = map_get(vm, receiver, "method")
        .and_then(|value| vm.str_of_jvalue(value))
        .unwrap_or_else(|| "GET".to_owned());
    let mut headers = std::collections::BTreeMap::new();
    if let Some(header_map) = map_get(vm, receiver, "headers") {
        for (name, value) in crate::host::payload_entries(vm, header_map) {
            if let (Some(name), Some(value)) = (vm.str_of_jvalue(name), vm.str_of_jvalue(value)) {
                headers.insert(name, value);
            }
        }
    }
    let key = vm.alloc_string("status");
    match crate::host::send_response(&method, &url, headers, None) {
        Ok(response) => {
            let body_key = vm.alloc_string("body");
            let header_key = vm.alloc_string("response_headers");
            let mut header_entries = Vec::new();
            for (name, values) in &response.headers {
                for value in values {
                    let n = vm.alloc_string(&name.to_ascii_lowercase());
                    let v = vm.alloc_string(value);
                    header_entries.push((n, v));
                }
            }
            let header_map = map_object(vm, "Ljava/lang/Object;", header_entries)?;
            let mut entries = crate::host::payload_entries(vm, receiver);
            entries.push((key, JValue::Int(i32::from(response.status))));
            entries.push((body_key, vm.alloc_string(&response.text())));
            entries.push((header_key, header_map));
            set_payload(vm, receiver, Native::Map(entries));
            Ok(JValue::Null)
        }
        Err(message) => Err(NatErr::Throw(
            vm.throwable_of(crate::host::IO_EXCEPTION, message),
        )),
    }
}

fn connection_response_code(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Int(-1));
    };
    connection_perform(vm, receiver)?;
    Ok(map_get(vm, receiver, "status").unwrap_or(JValue::Int(-1)))
}

fn connection_input_stream(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    connection_perform(vm, receiver)?;
    let body = map_get(vm, receiver, "body")
        .and_then(|value| vm.str_of_jvalue(value))
        .unwrap_or_default();
    vm.alloc_native(
        "Ljava/io/ByteArrayInputStream;",
        Native::ByteArrayInputStream {
            bytes: body.into_bytes(),
            pos: 0,
        },
    )
    .map_err(NatErr::Fatal)
}

fn connection_header_field(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let name = text_arg(vm, args, 1).to_ascii_lowercase();
    let headers = map_get(vm, receiver, "response_headers").unwrap_or(JValue::Null);
    Ok(map_get(vm, headers, &name).unwrap_or(JValue::Null))
}

fn connection_header_fields(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    Ok(map_get(vm, receiver, "response_headers").unwrap_or(JValue::Null))
}

/// 表单编码：字母数字与 `._-*` 原样，其余按 UTF-8 百分号编码，空格为 `+`。
fn url_encoder_encode(vm: &mut Vm, args: &[JValue]) -> Res {
    let text = text_arg(vm, args, 0);
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'*' | b'_' => {
                out.push(char::from(byte))
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    Ok(vm.alloc_string(&out))
}

fn url_decoder_decode(vm: &mut Vm, args: &[JValue]) -> Res {
    let text = text_arg(vm, args, 0);
    let mut bytes = Vec::with_capacity(text.len());
    let raw = text.as_bytes();
    let mut index = 0;
    while index < raw.len() {
        match raw[index] {
            b'+' => {
                bytes.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < raw.len() => {
                let hex = std::str::from_utf8(&raw[index + 1..index + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        bytes.push(byte);
                        index += 3;
                    }
                    Err(_) => {
                        bytes.push(b'%');
                        index += 1;
                    }
                }
            }
            byte => {
                bytes.push(byte);
                index += 1;
            }
        }
    }
    Ok(vm.alloc_string(&String::from_utf8_lossy(&bytes)))
}

// ---- 异常类 / charset / Reader ----
/// VM 会构造或 `throw` 的异常类；只需要能加载并承载 `Throwable` 载荷。
pub static EXCEPTION_NATIVES: &[NativeEntry] = &[
    entry(
        "Ljava/lang/IllegalAccessException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/lang/NoSuchMethodException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/lang/NoSuchFieldException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/lang/ClassNotFoundException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/lang/InstantiationException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/io/UnsupportedEncodingException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/net/MalformedURLException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/net/ProtocolException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/net/UnknownHostException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/net/SocketTimeoutException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/net/ConnectException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/lang/IndexOutOfBoundsException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/lang/ArrayIndexOutOfBoundsException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/lang/StringIndexOutOfBoundsException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/lang/ClassCastException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/lang/NumberFormatException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/lang/ArithmeticException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/lang/CloneNotSupportedException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/lang/reflect/InvocationTargetException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/util/concurrent/ExecutionException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/util/concurrent/TimeoutException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljavax/crypto/BadPaddingException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljavax/crypto/IllegalBlockSizeException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/security/NoSuchAlgorithmException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/security/GeneralSecurityException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/io/FileNotFoundException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/io/UTFDataFormatException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/io/NotSerializableException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
    entry(
        "Ljava/io/InvalidClassException;",
        "toString",
        "()Ljava/lang/String;",
        true,
        payload_text,
    ),
];

/// `Charset.forName`：dexvm 只认少数拼写且漏了 `UTF-8`；这里按名字原样返回。
fn charset_for_name(vm: &mut Vm, args: &[JValue]) -> Res {
    let name = text_arg(vm, args, 0);
    vm.alloc_native(
        "Ljava/nio/charset/Charset;",
        Native::Str(name.to_ascii_uppercase().replace('_', "-")),
    )
    .map_err(NatErr::Fatal)
}

/// 以 `Native::Str`/`Throwable.message` 承载文本的对象的 `toString`。
fn payload_text(vm: &mut Vm, args: &[JValue]) -> Res {
    let value = args.first().copied().unwrap_or(JValue::Null);
    if let Some(text) = vm.str_of_jvalue(value) {
        return Ok(vm.alloc_string(&text));
    }
    let text = match vm.payload_of(value) {
        Some(Native::Str(text)) => text.clone(),
        Some(Native::Throwable { message, .. }) => message.unwrap_or_default(),
        _ => String::new(),
    };
    Ok(vm.alloc_string(&text))
}

fn string_reader_init(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Null);
    };
    let text_key = vm.alloc_string("text");
    let text = vm.alloc_string(&text_arg(vm, args, 1));
    let pos_key = vm.alloc_string("pos");
    set_payload(
        vm,
        receiver,
        Native::Map(vec![(text_key, text), (pos_key, JValue::Int(0))]),
    );
    Ok(JValue::Null)
}

fn reader_state(vm: &Vm, reader: JValue) -> (String, usize) {
    let text = map_get(vm, reader, "text")
        .and_then(|value| vm.str_of_jvalue(value))
        .unwrap_or_default();
    let pos = match map_get(vm, reader, "pos") {
        Some(JValue::Int(pos)) => pos.max(0) as usize,
        _ => 0,
    };
    (text, pos)
}

fn reader_advance(vm: &mut Vm, reader: JValue, pos: usize) {
    crate::host::map_put(
        vm,
        reader,
        "pos",
        JValue::Int(i32::try_from(pos).unwrap_or(i32::MAX)),
    );
}

/// `read(cbuf, off, len)`：按字符复制，返回读取数，流尾返回 -1。
fn string_reader_read(vm: &mut Vm, args: &[JValue]) -> Res {
    let (
        Some(&receiver),
        Some(&JValue::Obj(buffer)),
        Some(&JValue::Int(offset)),
        Some(&JValue::Int(length)),
    ) = (args.first(), args.get(1), args.get(2), args.get(3))
    else {
        return Ok(JValue::Int(-1));
    };
    let (text, pos) = reader_state(vm, receiver);
    let chars: Vec<char> = text
        .chars()
        .skip(pos)
        .take(length.max(0) as usize)
        .collect();
    let count = chars.len();
    if count == 0 {
        return Ok(JValue::Int(-1));
    }
    if let Some(object) = vm.arena.objects.get_mut(buffer as usize)
        && let Some(Native::Array(ArrayData::Char(slots))) = object.native.as_mut()
    {
        let start = offset.max(0) as usize;
        if start + count <= slots.len() {
            for (slot, ch) in slots.iter_mut().skip(start).zip(&chars) {
                *slot = *ch as u16;
            }
        }
    }
    reader_advance(vm, receiver, pos + count);
    Ok(JValue::Int(i32::try_from(count).unwrap_or(i32::MAX)))
}

fn string_reader_read_one(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Int(-1));
    };
    let (text, pos) = reader_state(vm, receiver);
    match text.chars().nth(pos) {
        Some(ch) => {
            reader_advance(vm, receiver, pos + 1);
            Ok(JValue::Int(i32::try_from(ch as u32).unwrap_or(0xFFFD)))
        }
        None => Ok(JValue::Int(-1)),
    }
}

fn string_reader_skip(vm: &mut Vm, args: &[JValue]) -> Res {
    let Some(&receiver) = args.first() else {
        return Ok(JValue::Long(0));
    };
    let (text, pos) = reader_state(vm, receiver);
    let total = text.chars().count();
    let target = (pos as i64)
        .saturating_add(long_arg(args, 1))
        .clamp(0, total as i64) as usize;
    reader_advance(vm, receiver, target);
    Ok(JValue::Long(
        i64::try_from(target - pos).unwrap_or(i64::MAX),
    ))
}
