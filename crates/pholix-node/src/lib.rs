//! Node 内置模块子集（`node:` 协议），以纯 JS 实现在 QuickJS 里运行。
//!
//! `pholix-js` 的模块解析器把 `node:path` 之类的请求转给 [`module`]，得到 `export` 包装后的源码；
//! `node:` 站点 bundle（CommonJS）先求值 [`runtime`] 再通过 `require` 取模块。
//! 需要宿主能力的 `fs` 与 `zlib` 由 `pholix-js` 的原生函数支撑；`http.createServer`
//! 是内存内服务端（不监听端口），请求由宿主直接分派给已注册的 handler；
//! `stream` 提供最小实现（`Stream`/`Readable`/`Writable`/`Duplex`/`Transform`/`PassThrough`/`pipeline`）；
//! `child_process` 真实执行、`worker_threads` 线程与原始 `net`/`tls` 套接字明确不提供：
//! 调用即抛错（安全与体积代价大于收益）。

/// 共享运行时（`Buffer`、长度编码表等）；每个 `node:` 模块源码都内联它，靠全局标记只求值一次。
const CORE: &str = include_str!("../assets/node.js");

/// 已实现的内置模块与其命名导出。
const BUILTINS: &[(&str, &[&str])] = &[
    (
        "path",
        &[
            "join",
            "resolve",
            "normalize",
            "basename",
            "dirname",
            "extname",
            "isAbsolute",
            "parse",
            "format",
            "sep",
            "delimiter",
            "posix",
            "win32",
        ],
    ),
    (
        "querystring",
        &[
            "parse",
            "stringify",
            "encode",
            "decode",
            "escape",
            "unescape",
        ],
    ),
    ("events", &["EventEmitter"]),
    (
        "fs",
        &[
            "readFileSync",
            "writeFileSync",
            "appendFileSync",
            "mkdirSync",
            "unlinkSync",
            "existsSync",
            "readdirSync",
            "statSync",
            "writeSync",
            "write",
            "promises",
            "constants",
        ],
    ),
    (
        "zlib",
        &[
            "gzipSync",
            "gunzipSync",
            "deflateSync",
            "inflateSync",
            "gzip",
            "gunzip",
            "deflate",
            "inflate",
            "constants",
        ],
    ),
    (
        "buffer",
        &[
            "Buffer",
            "base64Encode",
            "base64Decode",
            "hexEncode",
            "hexDecode",
            "constants",
        ],
    ),
    ("crypto", &["createHash", "randomBytes"]),
    (
        "http",
        &["request", "get", "createServer", "Agent", "STATUS_CODES"],
    ),
    (
        "https",
        &["request", "get", "createServer", "Agent", "STATUS_CODES"],
    ),
    (
        "timers",
        &[
            "setTimeout",
            "clearTimeout",
            "setInterval",
            "clearInterval",
            "setImmediate",
            "clearImmediate",
        ],
    ),
    (
        "url",
        &[
            "parse",
            "format",
            "resolve",
            "pathToFileURL",
            "fileURLToPath",
            "URL",
            "URLSearchParams",
        ],
    ),
    (
        "os",
        &[
            "EOL", "platform", "arch", "type", "tmpdir", "homedir", "cpus", "hostname", "release",
        ],
    ),
    (
        "process",
        &[
            "env", "argv", "platform", "version", "versions", "nextTick", "cwd", "on",
        ],
    ),
    (
        "stream",
        &[
            "Stream",
            "Readable",
            "Writable",
            "Duplex",
            "Transform",
            "PassThrough",
            "pipeline",
        ],
    ),
    (
        "assert",
        &[
            "ok",
            "equal",
            "notEqual",
            "strictEqual",
            "notStrictEqual",
            "deepStrictEqual",
            "throws",
        ],
    ),
    (
        "util",
        &[
            "format",
            "inspect",
            "inherits",
            "deprecate",
            "isArray",
            "isDeepStrictEqual",
            "types",
            "promisify",
            "TextEncoder",
            "TextDecoder",
        ],
    ),
    ("axios", &[]),
    (
        "child_process",
        &[
            "spawn",
            "spawnSync",
            "exec",
            "execSync",
            "execFile",
            "execFileSync",
            "fork",
        ],
    ),
    ("tty", &["isatty", "ReadStream", "WriteStream"]),
    ("dns", &["lookup", "promises", "Resolver"]),
    (
        "worker_threads",
        &[
            "isMainThread",
            "workerData",
            "parentPort",
            "threadId",
            "Worker",
        ],
    ),
    ("module", &["createRequire", "Module", "builtinModules"]),
    (
        "async_hooks",
        &["AsyncResource", "AsyncLocalStorage", "createHook"],
    ),
    (
        "net",
        &["isIP", "isIPv4", "isIPv6", "connect", "Socket", "Server"],
    ),
    (
        "fs/promises",
        &[
            "readFile",
            "writeFile",
            "appendFile",
            "mkdir",
            "unlink",
            "rm",
            "readdir",
            "stat",
            "access",
        ],
    ),
    (
        "tls",
        &[
            "connect",
            "createServer",
            "TLSSocket",
            "DEFAULT_MIN_VERSION",
        ],
    ),
];

/// 共享运行时源码（经典脚本，挂载 `globalThis.__pholix_node`）；`node:` 站点 bundle 先求值它。
#[must_use]
pub fn runtime() -> &'static str {
    CORE
}

/// 已垫的 `node:` 内置模块名（错误提示与诊断共用一份清单）。
pub fn builtin_names() -> impl Iterator<Item = &'static str> {
    BUILTINS.iter().map(|(name, _)| *name)
}

/// `node:` 模块源码；未知模块返回 `None`（解析器据此报错）。
#[must_use]
pub fn module(specifier: &str) -> Option<String> {
    let name = specifier.strip_prefix("node:").unwrap_or(specifier);
    let (module, names) = BUILTINS.iter().find(|(module, _)| *module == name)?;
    let mut source = String::with_capacity(CORE.len() + names.len() * 48 + 96);
    source.push_str(CORE);
    source.push_str("\nconst __pholix_module = globalThis.__pholix_node.");
    source.push_str(module);
    source.push_str(";\nexport default __pholix_module;\n");
    for name in *names {
        source.push_str("export const ");
        source.push_str(name);
        source.push_str(" = __pholix_module.");
        source.push_str(name);
        source.push_str(";\n");
    }
    Some(source)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn modules_export_named_and_default_bindings() {
        let source = module("node:path").unwrap();
        assert!(source.contains("export default __pholix_module;"));
        assert!(source.contains("export const join = __pholix_module.join;"));
        assert!(source.contains("globalThis.__pholix_node"));
        let https = module("https").unwrap();
        assert!(https.contains("globalThis.__pholix_node.https"));
        assert!(https.contains("export const request = __pholix_module.request;"));
        assert!(https.contains("export const createServer = __pholix_module.createServer;"));
        assert!(runtime().contains("__pholix_http_dispatch"));
        assert!(runtime().contains("createServer"));
        let timers = module("node:timers").unwrap();
        assert!(timers.contains("export const setTimeout = __pholix_module.setTimeout;"));
        assert!(module("node:stream").unwrap().contains("PassThrough"));
        assert!(module("node:util").unwrap().contains("TextDecoder"));
        let axios = module("node:axios").unwrap();
        assert!(axios.contains("globalThis.__pholix_node.axios"));
        assert!(axios.contains("export default __pholix_module;"));
        assert!(runtime().contains("createAxios"));
        let child_process = module("node:child_process").unwrap();
        assert!(child_process.contains("globalThis.__pholix_node.child_process"));
        assert!(builtin_names().any(|name| name == "fs/promises"));
    }

    #[test]
    fn unknown_modules_are_rejected() {
        assert!(module("node:fs").is_some());
        assert!(module("node:zlib").is_some());
        assert!(module("node:stream").is_some());
        assert!(module("node:assert").is_some());
        assert!(module("node:util").is_some());
        assert!(module("path").is_some());
        assert!(module("node:events").is_some());
        assert!(module("node:got").is_none());
    }
}
