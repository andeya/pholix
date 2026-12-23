# pholix-live 移植说明

## 来源

| TV | pholix-live | 说明 |
| --- | --- | --- |
| `api/parser/LiveParser.java` | `parser::{parse, is_m3u}` | M3U/TXT 解析、属性、`#genre#` 分组、`Setting` 状态机 |
| `bean/Live.java` | `model::Live` | `name/url/api/ext/jar/click/logo/epg/ua/origin/referer/timeZone/keep/timeout/header/catchup/core/groups/boot/pass`；`headers()`、`sync_from()`、`is_empty()` |
| `api/config/LiveConfig.java` | `config::LiveConfig` | `lives` 单对象/数组、空 `jar` 回填 `spider`、按名字去重、`setHome` 选中；`ads/hosts/headers/proxy/rules/doh` 复用 `pholix-core` 类型；文本源用 `from_text` |
| `bean/Group.java` | `model::Group` | `name_pass` 拆隐藏分组、按名字合并 |
| `bean/Channel.java` | `model::Channel` | JSON 字段名保持 `tvgId`/`tvgName` 等；`same_as` 复刻 `equals` |
| `bean/Catchup.java` | `model::Catchup` | token 展开、`default`/`append`、`replace` |
| `bean/Drm.java` / `bean/Timeshift.java` | `pholix-core::model::{Drm, Timeshift}` | `Channel.drm`/`Channel.timeshift` 字段与 JSON 形状 |

## 已实现

- XMLTV：`epg::parse`（channel/display-name/icon/programme，`+0800`/`Z`/UTC、
  省略分秒），`epg::current_program` 按 `tvgId` 或显示名匹配正在播出的节目；
  桌面/移动端直播页后台拉取并显示节目名。
- 频道级 EPG：`epg::parse_auto` 按 TV `Epg.objectFrom` 解析 JSON 节目单
  （`{key,date,epg_data:[{title,start,end}]}`，短时间补 `date`，跨天结束时间加一天）
  或回退 XMLTV；`epg::expand_date_urls` 展开 `{date}` 为昨天/今天/明天；app 打开节目单时
  对 `channel.epg` 的 HTTP 地址懒加载并更新节目行。
- HTTP 直播源：`PHOLIX_LIVE` 支持 `http(s)://`。

- M3U：`#EXTM3U` 的 `catchup*`、`tvg-url`/`url-tvg`；`#EXTINF` 的
  `group-title`/`tvg-id`/`tvg-name`/`tvg-chno`/`tvg-logo`/`http-user-agent`；
  `#EXTVLCOPT`/`#EXTHTTP`/`#KODIPROP` 请求头与 DRM/format。
- TXT：`分组,#genre#`、多 URL `#`、`url|Header=Value`、无分组时的默认分组。
- JSON 分组数组：`parser::parse_source` 复刻 TV `LiveParser.start`，直播源地址返回 `[{"name","channel":[{"name","urls"}]}]` 时直接作为分组，再补编号并继承直播源默认值；`parse` 仍只处理 M3U/TXT（对应 `LiveParser.text`）。
- `apply`：空编号按全局顺序补 `%03d`。
- `Group(name, pass)`：名字含 `_` 时始终去掉后缀，`pass=false` 才把后缀记作密码；去后缀后为空用默认分组名「直播」（TV `R.string.setting_live`）。
- `Channel.same_as`：名字优先、编号兜底，合并 URL。
- `Catchup::format`：`{(b)FMT}`、`{(e)FMT}`、`{utc:...}`、`{utcend:...}`、
  `timestamp`、`|UTC`；`append` 支持逗号分隔的 `from,to` 正则替换。
- `Catchup::pltv`/`Catchup::matches`：复刻 `Catchup.PLTV()` 与 `match`（字面量包含或正则搜索，非法正则回退字面量）；app 的 `live_catchup` 复刻 `Channel.hasCatchup`，无时移配置且线路含 `/PLTV/` 时自动用 PLTV 预设，配置 `regex` 时仅匹配当前线路才可用。

## 有意差异

- **DRM**：`KODIPROP` 的 `license_key`/`license_type`、`drm_legacy`、
  `forceKey`、`stream_headers` 与 `license_key` 的 `|` 请求头都写入 `Channel.drm`；
  `ClearKey` 本地 key 保留原始字符串（TV 在 `localKey` 归一成 UUID，留给播放层），
  解析阶段不引入 Android/Media3。
- **翻译**：`Channel.trans`/`Group.trans` 不在此层；简繁转换由 UI 层统一决定。
- **时间格式**：TV 用 Java `DateTimeFormatter`；这里把常用的
  `yyyy/yy/MM/dd/HH/mm/ss` 映射到 chrono，未覆盖的字母原样输出。
- **replace**：TV 用正则 `replaceAll`；这里用 `regex` 的 `replace_all`（同样支持
  `$1` 分组引用），正则非法时回退字面量替换，避免 TV 的运行时异常。
- **网络**：`LiveParser.getText` 不在此 crate；app 的 `fetch_live_source` 复刻其分支（`api` 非空时经 `catalog::live_content` 调 JS 插件 `liveContent(url)`，否则按 `live.url` 带 `live.headers()` 下载），再用 `parser::parse_source` 解析。
- **配置加载**：`LiveConfig.load` 的 `Decoder`/`Depot`/`Config.find`/`RuleConfig` 合并与 `LiveApi.parse` 不入本 crate；`from_object` 只处理已解码 JSON。
- **拦截中断**：没有 `Thread.interrupted()` 轮询。

## 行为 ↔ 测试

| 行为 | 测试 |
| --- | --- |
| M3U 判定排除 `#genre#` | `parser::tests::detects_m3u_but_not_genre_lists` |
| TXT 分组/多 URL/编号 | `parser::tests::txt_groups_channels_urls_and_headers` |
| TXT 请求头行 | `parser::tests::txt_applies_header_lines_to_the_next_channel` |
| M3U 属性/EPG/时移/请求头 | `parser::tests::m3u_reads_attributes_catchup_and_epg` |
| `_密码` 隐藏分组 | `parser::tests::group_underscore_is_a_password_unless_pass_is_set` |
| 已分组不重解析 | `parser::tests::existing_groups_are_not_reparsed` |
| 时移 token | `model::tests::catchup_*` |
| JSON 节目单与 `{date}` 模板 | `epg::channel_epg_tests::*` |

## 验证

```sh
cargo fmt -p pholix-live --check
cargo clippy -p pholix-live --all-targets -- -D warnings
cargo test -p pholix-live
```
