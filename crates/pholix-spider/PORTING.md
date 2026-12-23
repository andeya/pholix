# PORTING — `com.github.catvod.crawler.Spider` → `pholix-spider`

## 映射

| Java | Rust | 说明 |
| --- | --- | --- |
| `homeContent(boolean)` | `Spider::home_content` | 默认 `{"class":[]}` |
| `homeVideoContent()` | `Spider::home_video_content` | 默认 `{"list":[]}` |
| `categoryContent(tid,pg,filter,extend)` | `Spider::category_content` | `extend` 用 `BTreeMap`，键值原样 |
| `detailContent(List<String>)` | `Spider::detail_content` | 顺序保留 |
| `searchContent(key,quick,pg)` | `Spider::search_content` | 两参重载的默认页 `"1"` 由调用方传入 |
| `playerContent(flag,id,vipFlags)` | `Spider::player_content` | 默认 `{}` |
| `liveContent(url)` | `Spider::live_content` | 默认空串 |
| `proxy(Map)` | `Spider::proxy` | 键值原样，供 `/proxy?do=...` |
| `manualVideoCheck()` | `Spider::manual_video_check` | 默认 false |
| `isVideoFormat(url)` | `Spider::is_video_format` | 默认 false |
| `BaseLoader.isNode/isPy/isJs/isCsp` | `SpiderKind::detect` | 顺序：`node:` → `.py` → `.js` → `csp_`；否则 None |

## 有意差异

1. `init(Context)`、`getName`、`setRecent`、`destroy` 等 Android 生命周期不进 ABI trait；由各运行时适配器持有。
2. Java 用 `throws Exception`；Rust 统一 `SpiderError { message }`，保留原始文本。
3. `HashMap` 参数改为 `BTreeMap`，迭代顺序稳定；站点不依赖顺序。
4. 具体运行时不在此 crate：M4 的 JS/Python/Node/Jar 适配器实现本 trait。

## 验证

```sh
cargo test -p pholix-spider
cargo clippy -p pholix-spider --all-targets -- -D warnings
```

## 无插件站点的 HTTP 协议（`plain`）

实现 TV `SiteApi` 中 `type != 3` 的请求构造：

| TV | Rust |
| --- | --- |
| `OkHttp.newCall(api, header, params)` | `plain::Query` + `plain::fetch` |
| `SiteApi.newCall` | 查询构造器注入 `extend=<site.ext>`（已有则原位覆盖）；`ext` 超过 1000 个 UTF-16 单元时 `Query.form` 为真，`fetch_response` 改用 `application/x-www-form-urlencoded` POST 发送参数 |
| `Site.fetchExt` | `fetch_ext`（type 4 首页 `ext` 是 http 地址时抓取正文替换 `ext`，失败或空正文保留原值） |
| `SiteApi.homeContent` | `home_query`（type 4 走 `filter=true` 与 `extend`，非 type 4 只发 `api` 本身） |
| `SiteApi.categoryContent` | `category_query`（type 1 发 `f=<json>`，type 4 发 `ext=<带填充 URL-safe base64 json>`（对齐 `Util.URL_SAFE`），再追加 `extend`） |
| `SiteApi.detailContent` | `detail_query`（`ac=detail&ids=`，再追加 `extend`） |
| `SiteApi.searchContent` | `search_query`（`wd/quick/extend`，`page != 1` 才发 `pg`；`extend` 取 `site.ext`） |
| `SiteApi.setTypes` | `pholix_spider::set_types`（把 `result.filters` 挂到同 `type_id` 分类；站点 `categories` 非空且有命中时按其顺序过滤分类，无命中保留原列表） |
| `parseResult` | `fetch_result`（`serde_json` → `model::Result`） |

有意差异：

1. `type = 0` 的 XML 结果由 `plain::xml_result` 解析（分类、影片字段、`<dl><dd>` 线路）。
2. `plain::fetch_pic` 复刻 `SiteApi.fetchPic`（type ≤ 2、列表无封面时按 id 批量补抓；与 TV 直接 `OkHttp.newCall` 一致，不带 `extend`、也不因长 `ext` 转 POST）。
3. `plain::resolve_pic` 复刻 `SiteApi.resolvePic`：type 0/1 结果中的相对封面按响应最终 URL（重定向后）补全，保留 `@Headers=`/`@Cookie=`/`@Referer=`/`@User-Agent=` 后缀；绝对 URL 原样保留。
3. `Trans.convert` 已接入 `plain::search_query` 与 app 的 `js_spider::search`：两条搜索路径都按站点 `lang` 转换搜索词（空语言按繁体转简体，`zh-tw`/`zh-hk`/`zh-mo`/`zh-hant` 转繁体，`zh-cn`/`zh-sg`/`zh-hans` 转简体，其它原样）。
4. `playerContent` 只实现了 type 4 的 JSON 请求（`player_query`）；嗅探、JX 网页解析与 type 3 插件仍属播放层，M3 后续处理。
