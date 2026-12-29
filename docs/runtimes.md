# 插件运行时与跨平台宿主方案

> 目标：在一个进程内支持全部常见插件形态，不启动外部进程、不要求用户安装运行时，七平台一等。
> 约束见 `AGENTS.md`（100% Rust、Rune 优先、七平台）与 `docs/platform-matrix.md`。

## 1. 站点类型与分派

`catalog` 按站点 `api` 把点播源分为五类，`catalog::site_supported` 只放行当前构建可运行的类别：

| `api` 形态 | 类型 | 运行时 | 说明 |
| --- | --- | --- | --- |
| 空 / http(s) / `type = 0,1,4` | 直连站点 | `pholix-spider::plain` + `pholix-net` | 按 JSON/XML 协议直接请求与解析 |
| `*.js` / `assets://js/...` | JS 插件 | `pholix-js`（RQuickJS） | 经典脚本与 ES 模块；内嵌 `js/lib` 基础库与 `catvod:host` 虚拟模块 |
| `*.py` | Python 插件 | `pholix-py`（RustPython） | `base.spider` 基类 + `runtime.net`/`runtime.dialog`/`runtime.format` 垫片 |
| `node:*` / 以 `index.js.md5` 结尾的配置 | Node 站点 | `pholix-js::NodeSpider` + `pholix-node` | 进程内执行 bundle，`node:http` 内存服务端分派路由 |
| `csp_*` | Jar 插件 | `pholix-jar`（`dexvm`） | 进程内 DEX 宿主，注册 CatVod 宿主原生表；wasm32 不支持 |

## 2. 各运行时现状

### 2.1 直连站点

`pholix-spider::plain` 覆盖首页、分类、详情、搜索、播放与图片补全；兼容真实采集站把
`vod_id`/`year`/`type_id` 写成 JSON 数字或 `null` 的情况。

### 2.2 JS 插件

- `pholix-js` = RQuickJS + 内嵌 `js/lib` 资产 + ES 模块加载器（模块图并发预取、源码缓存、30s 拉取超时）。
- 宿主全局：`pdfh` / `pdfa` / `pd` / `jsp` / `request` / `post`，复用 `scraper` 实现 Jsoup 风格选择器链。
- 支持 `:first` / `:last` / `:contains` / `:eq` 等后缀伪类，文本保真与 1 MiB 输出上限。
- 解析规则：`catvod` 固定映射到 `assets://js/lib/catvod.js`，其它模块名按插件 URI 相对解析。

### 2.3 Python 插件

- `pholix-py` 用 RustPython（纯 Rust 解释器）+ `base.spider.Spider` 基类垫片（`link`/`page`/`log`/
  `loadModule`/`loadSpider`/`getDependence`）+ `runtime.net`/`runtime.dialog`/`runtime.format` 适配器。
- `pholix_host` 提供 `http_get`/`http_post`/`net_request`（按 `NetOptions` 规则）、Cookie 罐、UA、
  base64 与日志；`getDependence` 按 `api` 相对路径预取，`import` 经 `sys.meta_path` 按需加载。
- 生态垫片：`requests`、`bs4`、`pyquery`、`Crypto`、`cryptography` 等常用导入面。
- 明确不提供：依赖 Android/Java 桥的 `getActivity`/`proxyUrl`/`danmakuUrl`。

### 2.4 Node 站点

- 不引入 Node.js/Bun，不启动外部进程：用现有 `rquickjs` 直接执行 `node:` 站点 bundle（`index.js`）。
- `pholix-node` 提供 `node:` 垫片：`path`/`querystring`/`events`/`fs`（含写入）/`zlib`/`buffer`/`crypto`/
  `http`/`https`/`timers`/`url`/`os`/`process`/`stream`/`assert`/`util`/`tty`/`dns`/`net`/`tls`/
  `worker_threads`/`module`/`async_hooks`/`axios`。
- `http.createServer` 是内存服务端（不监听端口）：`listen/close/address` 与事件由宿主
  `__pholix_http_dispatch` 直接分派请求并收集 `res.end`。
- 启动契约：读取 bundle 同目录的 `index.config.js`（bundle 地址去掉 `.md5`），预置
  `catDartServerPort()`、`catServerFactory(handler)` 与 `process.env`（`HOST=127.0.0.1`、`PORT=0`、
  `CATVOD_DISABLE_AUTOSTART=1`、`HOME=<data>`），调用导出的 `start(config)` 并等待 HTTP handler 就绪。
- 路由：`NodeSpider` 按站点 `api = node:/spider/<key>/<type>` 取前缀，全部以 POST JSON 分派：
  `/init`、`/home`、`/homeVod`、`/category`、`/detail`、`/search`、`/play`、`/live`、`/support`、`/action`。
- 多站点配置展开：配置地址以 `index.js.md5` 结尾时下载 `index.js` 与 `index.config.js`，启动 bundle 后
  `GET /config`，映射为普通站点（跳过 `enable` 为假值的项，路由取 `api` 去掉 scheme/host 的路径）。
- 明确不提供：`child_process` 的真实执行（调用抛出可捕获错误）、原生 npm 二进制包。

### 2.5 Jar 插件

- `pholix-jar` 用 `dexvm 0.2.1`（Apache-2.0，纯 Rust DEX VM，可嵌入，无 JVM、无子进程）执行 DEX；
  `default-features = false`，通过 `Context::register_natives` 注册宿主原生表。
- 宿主表（`pholix-jar::host`）覆盖：`Spider` 基类默认实现、`SpiderDebug`、`OkHttp`/`okhttp3.*`（走
  `pholix-net`）、`com.google.gson.*`、`com.github.catvod.utils.{Json,Crypto,Local,UriUtil}`、
  `com.github.catvod.net.Net`（`NetOptions`/`Net$Result`）、`android.util.Base64`、`android.text.TextUtils`、
  `android.util.Log`、`android.content.Context`、`android.net.Uri`、`android.os.Handler`/`Looper`。
- `classes` 只读 JAR 常量池枚举实现 CatVod `Spider` 的类名（类扫描，不需要 JVM）。
- wasm32 没有 DEX 运行时，Web 端 Jar 站点保持「当前平台不支持」。

## 3. 选型对比（2026-12-27，按「七平台进程内」约束）

**Node / TS 运行时**

| 候选 | 结论 |
| --- | --- |
| `rquickjs 0.15` + `pholix-node` 垫片 + `node:http` 内存桥 | 采用：全七平台（含 wasm），体积小，已在用 |
| `deno_core 0.415` + `deno_node 0.200`（V8） | 桌面/Android 兜底候选：体积 50 MB+，iOS/wasm 不可用，不进入依赖 |
| `boa_engine 0.22` | 不用：无 Node 标准库，性能弱于 QuickJS |
| Bun 1.4/1.5 | 不用：单二进制、无嵌入 API、无 iOS/wasm、JSC 静态链接 |

**Java / Jar（`csp_*` 是 DEX，不是 class/jar 字节码）**

| 候选 | 结论 |
| --- | --- |
| `dexvm 0.2.1`（Apache-2.0） | 采用：纯 Rust DEX VM，无 JVM/子进程，可注册宿主原生表 |
| `ristretto_vm 0.37` | 不用：标准库来自 JDK jimage，体积大且不适合移动端 |
| `rusty-jvm 0.6` / `jvm 0.8` / 教学实现 | 不用：不完整或依赖本机 JDK |

## 4. 产品行为

1. **能力模型**：站点加载时分类为 `plain / js / python / node / java`，不可运行的类别不进入首页与搜索。
2. **诚实反馈**：首页提示「已跳过 N 个需要 Java/Node 插件的点播源」；绕过过滤时给出明确原因，不暴露内部网络错误。
3. **相对地址与网络配置**：插件/直播相对路径按配置 URL 解析；配置里的 `doh` 列表不自动启用，
   由用户在设置页显式选择 DoH。
4. **直播异步**：`start_live_load` 后台加载配置与首个可用直播源，失败显示重试页；切换直播源同样后台拉取。

## 5. 已知限制

- Node 站点：不执行真实 `child_process`，不含原生 npm 二进制包。
- Python 站点：无 `numpy`/`lxml` 原生扩展；依赖 Android/Java 桥的方法不可用。
- Jar 站点：依赖 ARM Android `.so`（native guard）的加密 DEX 无法在进程内加载；wasm32 不支持。
