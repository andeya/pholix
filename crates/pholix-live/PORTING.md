# pholix-live 移植说明

## 来源

| TV | pholix-live | 说明 |
| --- | --- | --- |
| `api/parser/LiveParser.java` | `parser::{parse, is_m3u}` | M3U/TXT 解析、属性、`#genre#` 分组、`Setting` 状态机 |
| `bean/Live.java` | `model::Live` | `groups`/`epg`；`pass` 只影响解析，不序列化 |
| `bean/Group.java` | `model::Group` | `name_pass` 拆隐藏分组、按名字合并 |
| `bean/Channel.java` | `model::Channel` | JSON 字段名保持 `tvgId`/`tvgName` 等；`same_as` 复刻 `equals` |
| `bean/Catchup.java` | `model::Catchup` | token 展开、`default`/`append`、`replace` |

## 已实现

- XMLTV：`epg::parse`（channel/display-name/icon/programme，`+0800`/`Z`/UTC、
  省略分秒），`epg::current_program` 按 `tvgId` 或显示名匹配正在播出的节目；
  桌面/移动端直播页后台拉取并显示节目名。
- HTTP 直播源：`PHOLIX_LIVE` 支持 `http(s)://`。

- M3U：`#EXTM3U` 的 `catchup*`、`tvg-url`/`url-tvg`；`#EXTINF` 的
  `group-title`/`tvg-id`/`tvg-name`/`tvg-chno`/`tvg-logo`/`http-user-agent`；
  `#EXTVLCOPT`/`#EXTHTTP`/`#KODIPROP` 请求头与 DRM/format。
- TXT：`分组,#genre#`、多 URL `#`、`url|Header=Value`、无分组时的默认分组。
- `apply`：空编号按全局顺序补 `%03d`。
- `Group(name, pass)`：`_` 后缀进 `pass`，`pass=true` 时保留全名。
- `Channel.same_as`：名字优先、编号兜底，合并 URL。
- `Catchup::format`：`{(b)FMT}`、`{(e)FMT}`、`{utc:...}`、`{utcend:...}`、
  `timestamp`、`|UTC`；`append` 支持逗号分隔的 `from,to` 替换。

## 有意差异

- **DRM**：只保留 `license_key`/`license_type` 的原始字符串；`ClearKey` 本地
  key 的 UUID 归一在播放层做，解析阶段不引入 Android/Media3。
- **翻译**：`Channel.trans`/`Group.trans` 不在此层；简繁转换由 UI 层统一决定。
- **时间格式**：TV 用 Java `DateTimeFormatter`；这里把常用的
  `yyyy/yy/MM/dd/HH/mm/ss` 映射到 chrono，未覆盖的字母原样输出。
- **replace**：TV 用正则 `replaceAll`；这里按字面量替换。TV 默认/央视模板都是
  字面量，正则替换留给时移播放层。
- **网络**：`LiveParser.getText` 不移植；调用方用 `pholix-net` 取文本后调 `parse`。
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

## 验证

```sh
cargo fmt -p pholix-live --check
cargo clippy -p pholix-live --all-targets -- -D warnings
cargo test -p pholix-live
```
