# pholix-py 移植说明

## 来源

TV 的 Python 爬虫支持（`RuntimeModule.PYTHON` / `pyramid`）只提供“执行 Python 脚本并调用
`Spider` 方法”的能力，没有可移植的 Java 逻辑。本 crate 用手写 Rust + 内嵌 `rustpython-vm`
实现同等能力，不引入 CPython、Pyodide 或任何需要平台语言胶水的依赖。

## 约定（与 `pholix-js` 的 JS 插件对齐）

- 插件是模块级函数，名字与 TV `Spider` 方法一致：`init`、`homeContent`、`homeVideoContent`、
  `categoryContent`、`detailContent`、`searchContent`、`playerContent`、`liveContent`、
  `action`、`proxy`、`manualVideoCheck`、`isVideoFormat`。
- 参数是 **JSON 数组文本**，解释器把数组展开成位置参数；返回值经 `json.dumps(..., ensure_ascii=False)`
  变成字符串回传（与 `pholix-js` 的 `call_json` 契约相同）。
- `init(extend)` 在加载时调用一次，`extend` 是站点 `ext` 的 JSON 值。
- 可用标准库：`rustpython-stdlib`（`json`、`re`、`base64`/`binascii`、`hashlib`、`urllib` 等），
  关闭 `host_env`，不读宿主环境变量。
- 网络与工具函数走 `pholix_host` 原生模块：
  - `http_get(url, headers_json=None) -> str`
  - `b64_encode(text) -> str` / `b64_decode(text) -> str`
  - `log(message)`：写入工作线程的日志环形缓冲（200 条），由 `PySpider::logs()` 取回。
  `requests` 不可用；插件需要显式使用上述函数。

## 线程模型

`rustpython-vm` 的解释器不跨线程，`PySpider` 因此是 actor：创建时起一个命名线程（`pholix-py`），
解释器、`Scope` 与日志都留在该线程；外部只通过 channel 投递 `Call`/`Logs`/`Stop`。
`Drop` 发送 `Stop` 并 join。

## 有意差异

- **无超时中断**：rustpython 没有安全的执行中断入口，`/spider-api` 的 `timeout` 只对 JS 插件生效；
  Python 调用会一直等到函数返回。卡死脚本需要重启进程。
- **无 `fs`/`zlib`/`subprocess`**：不做宿主文件系统暴露。
- **`/format`（Python 源码格式化）仍返回 501**：那是编辑器能力，与运行时无关。

## 依赖钉版本

`rustpython 0.6.0` 对 `rustpython-ruff_* 0.16.5` 是 caret 依赖，但上游 0.16.10 改了 AST
（`ExprCompare` 字段、`FStringValue::as_slice`），导致 `rustpython-codegen` 编译失败。
`Cargo.lock` 钉住以下 crate 到 `0.16.5`；升级 rustpython 时要重新验证：

```
rustpython-ruff_python_ast / rustpython-ruff_python_parser /
rustpython-ruff_python_trivia / rustpython-ruff_source_file / rustpython-ruff_text_size
```

同类问题：`pymath 0.2.0` 声明 `malachite-bigint = "0"`，默认解析到 0.15，而
`rustpython-codegen`/`rustpython-vm` 用 0.12，`rustpython-stdlib` 混用两套 `BigInt` 直接编译失败。
`Cargo.lock` 把 `malachite-bigint` 钉在 `0.12.0`（`cargo update -p malachite-bigint@0.15.0 --precise 0.12.0`）。

## 测试

`cargo test -p pholix-py`：

- `calls_module_functions_with_json_arguments`：JSON 参数展开与返回值序列化。
- `reports_missing_function_and_syntax_errors`：方法与语法错误。
- `init_receives_extend_json_and_host_logs_are_collected`：`init` 与 `host.log`。
- `host_base64_round_trips_and_http_requires_json_headers`：`pholix_host` 白名单函数。
