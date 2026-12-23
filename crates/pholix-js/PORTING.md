# pholix-js 移植说明

## 来源

| TV / catvod | Rust | 状态 |
| --- | --- | --- |
| `quickjs/*` + `assets/js`（CatVod JS 插件 Host） | `JsEngine` | 内核 + 编解码/加密 + local/缓存 + stream/socket + ES 模块完成，dialog 已接 UI（含顶层 base64 `image`、`qrcode`、`copyable` 与回调式 `onDialogAction`） |
| `Spider` ABI 的 JS 实现 | `spider::JsSpider` | 经典全局函数插件与 ES 模块插件（`import {Spider} from "catvod"`）均支持 |

## 已完成

1. 每个 `JsEngine` 一个 quickjs `Runtime` + `Context`；不跨线程，调用方放在工作线程。运行时堆上限 128 MiB（`Runtime::set_memory_limit`），超限分配抛 JS 异常。
2. `eval_json(source)`：求值并返回 `JSON.stringify` 结果，`undefined` 映射 `"null"`。
3. `call_json(name, args_json)`：`args_json` 必须是数组，元素逐个展开为参数；函数名限定 JS 标识符，参数以全局字符串注入后 `JSON.parse`，不拼接进源码。调用包在 `async` IIFE 里，返回值是 Promise 时抽干微任务队列（最多 10 000 次 `drain_jobs`）直到落定；拒绝转成 `JsError` 并保留异常文本。
4. `console.log` 捕获到环形缓冲（最多 200 行），`take_logs` 取走。
5. `req(url, options)` 与 `stream`/`openStream`：HTTP；`req` 同步读完整包，流式接口返回 token、按 1..1 MiB 分块读取（EOF 为 `null`），`streamBody` 用 JS 侧异步迭代器 token；`options` 复用 `pholix_net::options::RequestOptions`（method/headers/body/timeout/redirect）；返回 CatVod 契约对象 `{code, headers, content, error}`（非 2xx 保留状态码与正文，网络失败给 `code: ""`、空 `content` 与非空 `error`，同时写一条日志）。`buffer` 支持 0/1/2/3：0 文本、1/3 `ArrayBuffer`（正文经 Base64 透传后由宿主解码）、2 Base64 文本；`data` + `postType` 支持 `json`/`form`/`form-data`，`params` 按数组/标量拼进查询串。`download(url, path, options, callback)` 用 `pholix-net::download`：沿用请求头、`maxBytes` 上限与 `.part` 续传，完成后回调 `null`，失败回调错误文本。`session()` 创建独立 `HttpClient`（独立 Cookie jar），`closeSession` 释放；`getCookie`/`setCookie` 读写当前会话的 jar；`ws` 用 `pholix-net::ws` 连接、可选发送 `data`/`body`、取首条消息后关闭（二进制转 `ArrayBuffer`）；`sleep` 同步等待。
6. wasm32 不编译 quickjs 依赖；浏览器侧按计划改用 Web Worker。
7. `htmlQuery(html, plan)`：严格校验 plan（`queries` 1..16、`selector`/`fields` 1..32/`maxRows` 1..1024、未知键报错），字段支持 `selector`/`attribute`/`all`，文本保留原始空白并包含 `script`/`style` 内容，输入 2 MiB、输出 1 MiB 上限；`joinUrl(base, ref)` 复刻 `UriUtil.resolve` 的 RFC 3986 点段解析；`s2t`/`t2s` 使用 TV 内置 2528 字对照表；`md5X`/`sha256X` 为 `md5`/`sha256` 别名。测试覆盖选择器/属性/数组/空值、`maxRows` 与输入上限、RFC 3986 样例与简繁往返；选择器主体用 `scraper`，额外实现 Jsoup 后缀伪类 `:contains`/`:containsOwn`/`:matches`/`:eq`/`:lt`/`:gt`（含负下标与书写顺序）。
8. `base64`/`base64Encode`（标准字母表编码）、`base64Decode`（容忍首尾空白，非法输入返回空串）、`md5`/`sha256`（UTF-8 输入、小写十六进制）、`aes`/`des`/`rsa`/`random`（`randomX`）与 TV `Crypto` 同名同义：密钥/IV 不足块长补零、输入可 Base64、输出可 Base64，不支持的模式与非法输入返回空串。AES 支持 16/24/32 字节密钥的 CBC/ECB + PKCS7；DESede 16 字节密钥按 K1|K2|K1 扩展；RSA 支持 `RSA/PKCS1`、`RSA/None/OAEPPadding` 与 `RSA/None/NoPadding`（X509 公钥 / PKCS8 私钥，按模长分块；NoPadding 用模幂并左补零到块长，支持公钥加密与私钥签名两个方向）；`random` 返回 URL-safe Base64（无 padding，1..1024 字节）。AES-GCM 支持 16/32 字节密钥、12 字节 IV（密钥与 IV 为十六进制，密文含 16 字节 tag；加密默认输出十六进制、解密默认输出原文）。Java 允许任意 IV 长度，非 12 字节的 IV 返回空串。测试覆盖已知向量、CBC/ECB 往返、RSA 往返与随机串长度。
9. `local`（catvod `Local` + `Cache.local`）：`get(key, fallback)`/`set(key, value)`/`delete(key)`，值按 JSON 存储；`JsEngine::open(site_key, dir)` 写到 `spider-local-<sha256(site_key)>.json`（先写 `.tmp` 再 rename），重启后可读；`JsEngine::new()` 只保留在内存。测试覆盖跨实例持久化、站点隔离、删除与 fallback。

10. `spider::JsSpider`：独立工作线程持有 `JsEngine`（`JsEngine` 非 `Send`，`Spider` 要求 `Send`），所有调用经通道串行；求值插件源码后按需调用 `init(extend)`；实现 `pholix_spider::Spider` 的 home/category/detail/search/player/live/action/proxy/manualVideoCheck/isVideoFormat，JSON 字符串原样透传（`liveContent`/`action` 解包成纯文本）。经典全局函数插件与 ES 模块插件（`import {Spider} from "catvod"`、`export default class extends Spider`、`catvod:host` 桥）均支持。
11. `catalog` 的 type 3 分支：下载 `.js` 源码并按 `api` 进程内缓存；同时落盘 `<data>/spider/<sha256(api)>/{source.js,manifest.json}`（url/siteKey/sha256/size/fetchedAt），读取时重算哈希，24 小时内直接命中，过期后网络失败回退旧副本；加载失败与「需重建实例」追加 `<data>/spider/spider-crash.log`；按 `site.key` 复用 `JsSpider`（`Mutex` + 进程级表）、`local` 目录取 `PHOLIX_DATA_DIR` → `$HOME/.local/share/pholix` → Android 私有目录；rquickjs 在 Android 上用 bindgen 生成绑定（`scripts/rune-pkg.sh` 注入 `LIBCLANG_PATH` 与 NDK sysroot 头文件），iOS 同样由脚本注入 iPhoneOS SDK 后 bindgen（`rune-pkg ios --debug` 已产出 xcframework）。

12. 超时与取消：`JsSpiderOptions::timeout`（默认 30s）在求值插件源码、`init` 和每次插件调用前设置 quickjs 中断截止时间；超时抛「JS 插件 … 超时」并把实例标记为不可复用（中断可能破坏 quickjs 引用计数）。`JsEngine::cancel_token` 返回跨线程 `CancelToken`，`JsSpider::cancel_token` 可在其它线程取消正在执行的调用（中断处理器检查取消标志，调用返回「已取消，需重建实例」并标记不可复用）；`JsSpider::invoke(name, args_json, timeout)` 可调用任意导出方法并覆盖本次超时，供 `/spider-api` 调试接口使用。`catalog` 收到「需重建实例」后从缓存表删除，下次点击重新启动插件。
13. 按插件配额（TV `NetCache`/`NetStore`）：`net.cached` 缓存最多 64 条且总权重 ≤16 MiB（按缓存 JSON 字符串的 UTF-16 字节计，超限按时间淘汰最旧条目，仍返回本次结果）；`local` 存储每插件落盘 ≤16 MiB（`spider-local-<sha256>.json`），超限的 `set`/`delete` 回滚并抛「local 存储超出每插件配额（16 MiB）」。

## 未移植（按优先级）

1. CatVod Host API：`dialog` 已接入 App（同步阻塞插件线程，UI 提交后返回 `{button, values}`；`multiselect` 已支持（←→ 选项、Enter 勾选、提交字符串数组）；`min/max`、`required` 输入校验、`cancelable`、顶层 `image`（base64 data URI）与 `qrcode`（`qrcodeSize` 1..=220）已实现；回调式 `onDialogAction` 已实现：`host.dialog(options, id)` 经 `__pholix_dialog` 的会话通道（`pholix_core::dialog`）阻塞等待 UI 指令，按钮事件调用 JS `dialogActions.action(id, event)` 并抽干 Promise 得到补丁，补丁支持 `qrcode`/`message`/`image`/`values`/`inputs`/`buttons`/`errors`/`close`，回调抛错或补丁非法时插件侧收到异常）、`openWeb`（按 `Web.isValid` 校验 `url`/`mode`，投递 `Screen::Web`，无内嵌 WebView 时降级为外部浏览器按钮并立即返回 `true`）；`toast` 写日志缓冲并经 `set_toast_handler` 交给宿主（app 用 `pholix-platform::notify` 发系统通知，不可用时只写日志），`sleep` 在插件线程阻塞等待（上限 60s，关闭会话不中断）。`assets://` 模块已有内嵌资产目录。`htmlQuery` 支持标准 CSS3 与常用 Jsoup 后缀伪类，`:not(...)`/`:has(...)` 内嵌 `:contains`/`:has` 等伪类时递归解析（如 `.row:not(:contains(广告))`、`.row:has(a:contains(A))`）；`:not()`/`:has()` 空参数报错。
2. 插件生命周期：安装/更新/哈希/manifest、`spider-crash.log`、插件管理 UI 与按插件配额已完成（见第 11、13 条）；运行时堆上限 128 MiB。
3. `catvod:host` 的 `connect`/`socketSend`/`socketClose` 已接入 `pholix-net::socket`（后台读线程 + 事件队列，`open`/`message`/`close`/`error`，二进制按 `ArrayBuffer` 回调）；`proxyUrl` 由宿主启动的 `/proxy` 服务提供基址（未启动时返回空串；`local=true` 用 `127.0.0.1`，`false` 用局域网地址；服务监听 `0.0.0.0`，与 TV 一样暴露给局域网）；`dialog` 见上，`openWeb` 已按 `Web.isValid` 校验并投递登录页；`getUserAgent` 优先调用 `set_user_agent_handler` 安装的处理器，未安装时回退 `pholix-net` 的默认 UA。`net.req`/`ws`/`stream`/`download`、`local`、文本/加密工具已可用。
