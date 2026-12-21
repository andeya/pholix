# pholix-js 移植说明

## 来源

| TV / catvod | Rust | 状态 |
| --- | --- | --- |
| `quickjs/*` + `assets/js`（CatVod JS 插件 Host） | `JsEngine` | 内核完成，宿主 API 未移植 |
| `Spider` ABI 的 JS 实现 | — | 未开始 |

## 已完成

1. 每个 `JsEngine` 一个 quickjs `Runtime` + `Context`；不跨线程，调用方放在工作线程。
2. `eval_json(source)`：求值并返回 `JSON.stringify` 结果，`undefined` 映射 `"null"`。
3. `call_json(name, args_json)`：`args_json` 必须是数组，元素逐个展开为参数；函数名限定 JS 标识符，参数以全局字符串注入后 `JSON.parse`，不拼接进源码。
4. `console.log` 捕获到环形缓冲（最多 200 行），`take_logs` 取走。
5. `req(url, options)`：同步 HTTP，`options` 复用 `pholix_net::options::RequestOptions`（method/headers/body/timeout/redirect）；失败返回空串并写日志。
6. wasm32 不编译 quickjs 依赖；浏览器侧按计划改用 Web Worker。

## 未移植（按优先级）

1. CatVod Host API：`base64`/`md5`/`sha256`/`rsa`、`local`/`assets`、`cheerio`/`HTML` 选择器、`dialog`/`toast`、`cache`、`proxy`、`socket`。
2. 插件生命周期：安装/更新/哈希校验、manifest、超时 terminate、内存上限、`spider-crash.log`。
3. Spider ABI 调用：`homeContent`/`categoryContent`/`detailContent`/`searchContent`/`playerContent`/`liveContent` 的 JSON 入参与 `Result` 出参。
4. 引擎选择与类型 3 站点接入（当前 type 3 在 UI 显示未接入提示）。
