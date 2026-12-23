# PORTING — bean → `pholix-core::model`

## 范围

TV `app/src/main/java/com/fongmi/android/tv/bean/` 中纯数据与 JSON 契约部分：
`Site`、`Style`、`Parse`、`Flag`、`Episode`、`Class`、`Filter`、`Value`、`Vod`、
`Cate`、`Config`、`Result`、`Url`、`Web`、`Danmaku`、`Sub`、`SkipSegment`、`Drm`、`Timeshift`。

Android 专属成员不移植：`Parcelable`、Room 注解与 DAO、`App.gson()`、
`UrlUtil.convert`、`Trans`、`BaseLoader`、播放器/网络副作用方法。

## API 映射

| TV | Rust | 说明 |
| --- | --- | --- |
| `Site` | `model::Site` | `type`→`kind`，`playUrl`→`play_url`，`quickSearch`→`quick_search` |
| `Site.Style` | `model::Style` | 字段 `type`→`kind` |
| `Parse` / `Parse.Ext` | `model::Parse` / `model::ParseExt` | `ext` 可为 `null` |
| `Flag` / `Episode` | `model::Flag` / `model::Episode` | `position`、`index`、`number`、`selected` 保留 |
| `Class` | `model::Category` | 反序列化接受 `type_id`/`id`、`type_name`/`name` |
| `Filter` / `Value` | `model::Filter` / `model::FilterValue` | `n`/`v` 原样 |
| `Vod` / `Cate` | `model::Vod` / `model::Cate` | 全部 `vod_*` 键保持 |
| `Config` | `model::Config` | `json` 保存原文；`service` 是 transient，不移植 |
| `Result` | `model::Result` | `class`→`categories`、`skips`→`skip_segments`、`playUrl`→`play_url`、`jxFrom`→`jx_from` |
| `Url` / `Web` / `Web.Cookie` | `model::Url` / `model::Web` / `model::WebCookie` | Cookie 的 transient 快照不移植；`Result.url` 用自定义反序列化对齐 `UrlAdapter`：字符串、`[名字, 地址, ...]` 与对象都接受 |
| `Danmaku` / `Sub` / `SkipSegment` / `Drm` / `Timeshift` | 同名 5 个结构体 | 字段与 `@SerializedName` 一致 |

## 行为清单与验证

| 行为 | 测试 |
| --- | --- |
| `Site` 的 `type`/`playUrl`/`quickSearch` 键不被改名 | `site_keeps_tv_keys` |
| `Class` 接受 `id`/`name` 别名，输出 `type_id`/`type_name` | `category_accepts_alias_names` |
| 首页载荷含 `class`、`filters`、`list` 时逐字节往返 | `result_round_trips_home_payload` |
| 播放载荷含 `playUrl`、`skips`、`subs`、`jxFrom`、`pagecount` | `playback_payload_uses_tv_aliases` |
| `playerContent` 的字符串/数组 `url` | `player_url_accepts_string_and_pair_array` |
| 空对象解析为 `Default`，再序列化为 `{}` | `empty_object_defaults_every_field` |
| `data:image/<type>;base64,…` 图片解码（TV `ImgUtil.decode`，≤8 MiB，空/非图片/非 base64 拒绝） | `decodes_base64_image_data_uris`、`rejects_non_image_or_non_base64_data_uris` |
| 更新检查（TV `Github.getUpdate/getNotes/getAsset`、`UpdatePackage`）：发布列表选最新正式版（跳过 draft/prerelease/未上传资产）、按电视/手机版分段提取说明、包大小与 SHA-256 校验 | `selects_the_newest_uploaded_release`、`extracts_notes_for_the_requested_flavor`、`verifies_size_and_sha256` |

## 有意差异

1. 不保留未知 JSON 字段：模型只覆盖 TV 声明的字段；未知键在反序列化时忽略。
2. `filters` 用 `BTreeMap`，键顺序按字典序；Gson 的 `LinkedHashMap` 保留输入顺序。
   UI 只按键查找，不依赖遍历顺序。
3. 默认值归一：缺失字符串解析为 `""`，缺失数组为 `[]`；序列化时省略空串/空集合，
   与 Gson 默认 `serializeNulls=false` 的可读输出一致。
4. `Site.objectFrom`、`trans()`、`UrlUtil.convert` 等依赖 Android 全局状态的行为
   推迟到 `pholix-core::config`；本模块只保证 JSON 契约。
5. TV 的 transient（`selected` 之外的 UI 缓存、播放器句柄、`File`、认证上下文）不进入模型。
   `Flag.selected`/`Episode.selected` 在 TV 中参与 JSON，因此保留。
6. 配置里的 `ads`（`VodConfig.ads` + `LiveConfig.ads`）照常解析并保留在模型中，但 Pholix 不做
   广告拦截：TV 仅在 `ui/custom/WebViewRules.isAd(host)` 判断是否允许加载网页解析用 WebView，
   而 Rune 没有 WebView 能力（见重写计划 §3.2），该规则没有生效面；记录为平台不适用，而不是缺失实现。

## 验证命令

```sh
cargo fmt --all --check
cargo clippy -p pholix-core --all-targets -- -D warnings
cargo test -p pholix-core
```

## config（VodConfig）

| TV | Rust | 行为 |
| --- | --- | --- |
| `VodConfig.checkJson` | `config::parse` | `msg` 报错；含 `urls` 判为 depot；空 depot 报错 |
| `initList` | `VodConfig::{flags,ads,hosts,headers,proxy,rules,doh}` | 字符串数组与单对象都接受；`Header`/`Proxy`/`Rule`/`Doh` 强类型；HTTP 子配置展开留到平台层 |
| `Rule.getHosts/getRegexPatterns` | `Rule::compile` + `CompiledRule` | 先子串包含、再整串正则；无效正则忽略；`exclude`/`regex` 用搜索匹配 |
| `Doh.equals` / `Rule.equals` | 同字段名比较 | `Doh` 只看 `url`，`Rule` 只看 `name`，与 TV 一致 |
| `initSite` | `VodConfig::from_object` + `sync_site_flags` | 空 `jar` 回填 `spider`；按 `key` 去重；`searchable`/`changeable` 只允许从 0 变 1 |
| `initParse` | `from_object` + `select_parse` | 按 `name` 去重；非空时首位插入 `超级解析`（type 4）；默认选中首个 |
| `setHome` | `select_site` | key 命中优先，否则首个；选中项唯一 |
| `ConfigDocument` | `config::ConfigDocument` | `urls` → `Depot`，其余 → `Vod` |
| `Service.objectFrom` | `ServiceConfig::from_value` | 解析配置 `service`：`subtitle` 密钥按大写站名去空白（空值忽略），`translation.subtitle/audio` 的 `targetLanguage`、大写 `priority` 与各服务 `key/endpoint/accountId/model/customVocabulary`（去重、≤1000）；非对象回退空配置 |

未移植：`Decoder` 远程加载（由 app/catalog 下载配置）、NodeRuntime（`pholix-node` 保持空壳）。
`UrlUtil.convert`（`assets:`/`proxy:`/`file:` 改写）在 `pholix-server::url`；`Config.save`/DAO 在
`pholix-store` 与 app；语言转换在 `pholix-core::trans`。`selected` 是 UI 状态，序列化时跳过。

## search（leanback 工具）

| TV | Rust | 行为 |
| --- | --- | --- |
| `app/src/leanback/.../utils/PartUtil.java` | `search::split_parts` | 按 `：`、`第…季`、`(`、空格、结尾 `19xx/20xx` 年份拆分；原片名在首位，trim 后取空格前首段，去重保序 |
| `app/src/leanback/.../utils/ZhuToPin.java` | `search::zhuyin_to_pinyin` | 422 条注音→拼音映射，按最长 3 个符号匹配；未知字符原样保留 |
| `SearchActivity.getHot` / `SearchFragment.getHot` | `search::HOT_WORDS_URL` / `search::HOT_WORDS_REFERER` | 热词 `GET https://api.web.360kan.com/v1/rank?cat=1`，`Referer: https://www.360kan.com/rank/general` |
| `SearchActivity.getSuggest` / `SearchFragment.getSuggest` | `search::suggest_url` / `search::leanback_suggest_url` | `https://suggest.video.iqiyi.com/?if=mobile&key=` + Android `Uri.encode`（保留字母数字与 `_-!.~'()*`，UTF-8 大写百分号编码）；leanback 先注音转拼音，mobile 用原文 |
| `bean/Word.java` | `search::parse_words` | 解析 `{"data":[{"title"…}]}`（`title` 或 `name`），`title` 非空优先否则回退 `name`，缺失保留 `""`；非法 JSON/`data` 非数组/元素非对象返回空列表（Gson 抛异常语义）；TW 设备的 `Trans.s2t` 由调用方按需调用 `trans::s2t` |

以上均为纯文本逻辑，当前 UI 未直接调用（TV 仅 leanback/mobile 搜索页使用）；rust-anything 记录受阻原因同 §6.2（整树编译含 Android 依赖），以 4 个 Rust 测试替代录制。

## browse（M2）

| TV | Rust | 说明 |
| --- | --- | --- |
| `VodBrowse.VOD_DETAIL/EP/PLAY/SEARCH` | `browse::DETAIL/EPISODE/PLAY/SEARCH` | 前缀原样 |
| `LiveBrowse.LIVE_GROUP/CH` | `browse::LIVE_GROUP/LIVE_CHANNEL` | 前缀原样 |
| `historyKey()` / `History.getSiteKey/getVodId` | `history_key` / `parse_history_key` | `@@@` 三段；cid 解析失败返回 `None` |
| `epNavKey()` / `findEntry` 的 `lastIndexOf` | `episode_key` / `parse_episode_id` | 从右取 index、flag；flag 含 `|` 会被截断（TV 同样如此） |
| `searchId()` / `SearchEntry.parse` | `search_id` / `parse_search_id` | 只在第一个 `|` 分割 |
| `BrowseTree.wrapIndex` | `wrap_index` | 负数与超界 delta 相同取模；count=0 返回 `None` |
| `BrowseTree.page` | `page_bounds` | 返回区间，不分配列表 |

媒体条目构造（`MediaItem`/`MediaMetadata`）留给 `features/browse`。

## thunder（XLUtil）

| TV | Rust | 行为 |
| --- | --- | --- |
| `thunder/src/main/java/com/xunlei/downloadlib/android/XLUtil.java` | `thunder::{mac, imei, guid, peer_id_from_uuid, generate_app_key}` | 随机取样通过调用方闭包注入；`mac` 从 `ABCDEF0123456` 取 12 位并大写，`imei` 从 `0123456` 取 15 位，`guid` 为 `imei_mac`；`peer_id_from_uuid` 去 `-` 取前 12 位大写加 `004V`（不足 12 位返回 `None`）；`generate_app_key` 拼 `text + NUL + s 小端 + b` 后按 Android `Base64.encode(bytes, 0)`（标准字母表、每 76 字符 LF、末尾 LF 后 `trim`）编码 |

TV 仅在迅雷下载库初始化时调用这些工具；pholix 宿主尚未支持迅雷（`XLDownloadManager`/`InitParam` 未移植），本模块先作为纯逻辑 parity 工具并保留 3 个 Rust 测试。rust-anything 记录受阻原因同 §6.2（整树含 Android `Base64`/`SecureRandom` 依赖），未录制。
