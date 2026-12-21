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
