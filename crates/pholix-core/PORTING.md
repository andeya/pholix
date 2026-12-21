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
| `Url` / `Web` / `Web.Cookie` | `model::Url` / `model::Web` / `model::WebCookie` | Cookie 的 transient 快照不移植 |
| `Danmaku` / `Sub` / `SkipSegment` / `Drm` / `Timeshift` | 同名 5 个结构体 | 字段与 `@SerializedName` 一致 |

## 行为清单与验证

| 行为 | 测试 |
| --- | --- |
| `Site` 的 `type`/`playUrl`/`quickSearch` 键不被改名 | `site_keeps_tv_keys` |
| `Class` 接受 `id`/`name` 别名，输出 `type_id`/`type_name` | `category_accepts_alias_names` |
| 首页载荷含 `class`、`filters`、`list` 时逐字节往返 | `result_round_trips_home_payload` |
| 播放载荷含 `playUrl`、`skips`、`subs`、`jxFrom`、`pagecount` | `playback_payload_uses_tv_aliases` |
| 空对象解析为 `Default`，再序列化为 `{}` | `empty_object_defaults_every_field` |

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

## 验证命令

```sh
cargo fmt --all --check
cargo clippy -p pholix-core --all-targets -- -D warnings
cargo test -p pholix-core
```
