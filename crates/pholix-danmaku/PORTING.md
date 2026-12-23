# pholix-danmaku 移植说明

## 来源

| TV 文件 | Rust | 状态 |
| --- | --- | --- |
| `player/danmaku/BiliFetcher.java` | `cid_from_html` / `comment_url` / `parse_bili` | 完成 |
| `player/danmaku/QQFetcher.java` | `Source::Qq` / `qq_vid` / `parse_qq` / `fetch_qq` | 完成 |
| `player/danmaku/YoukuFetcher.java` | `Source::Youku` / `youku_segment_request` / `parse_youku` / `fetch_youku` | 完成（接口当前拒绝请求，见下） |
| `player/danmaku/MGTVFetcher.java` | `Source::Mgtv` / `mgtv_segment_url` / `parse_mgtv` / `fetch_mgtv` | 完成 |
| `player/danmaku/IQIYIFetcher.java` | `Source::Iqiyi` / `iqiyi_segment_url` / `parse_iqiyi` / `fetch_iqiyi` | 完成（protobuf，另留 XML 回退） |
| `player/danmaku/FetcherUtil.java` | `headers` / `MAX_RESPONSE_BYTES` / `segment_count` | 完成 |
| media3 `BiliParser` | `parse_bili` / `Entry` | 完成（时间、模式、字号、颜色、文本） |
| `api/DanmakuApi.java` + `bean/Danmaku.java` | `search::{search_request, parse_search, fetch, effective_api_url, ApiItem}` | 完成（未做繁简转换） |
| `setting/DanmakuSetting.getEffectiveApiUrl` | `search::effective_api_url` | 完成 |
| `ui/dialog/DanmakuSearchDialog.java` | `features/player::DanmakuSearchState` + `app.rs` 手动搜索流程 | 完成 |

## 行为清单

1. `Source::for_url` 按播放地址的 host 识别平台，与 TV 各 fetcher 的 `accepts` 规则一致：`bilibili.com`、`v.qq.com`、`v.youku.com`、`mgtv.com`、`iqiyi.com`。
2. B 站：`cid_from_html` 复刻 `RE_CID = "\"cid\"\\s*:\\s*(\\d+)"`，弹幕地址 `comment.bilibili.com/<cid>.xml`，解析 `<d p="...">`。
3. 腾讯：`vid` 取页面路径最后一段的 `x` 前缀段；分段接口 `mfm.video.qq.com/danmu/barrage`；`barrage_list[].time_offset` 毫秒，`content_style` 兼容字符串/对象，`position` 2→顶部、3→底部，颜色取 `gradient_colors[0]` 或 `color`。
4. 芒果：`mgtv_ids` 从 `/b/<cid>/<vid>.html` 取两段；先请求 `pcweb.da.mgtv.com/.../cdn_list`，无 `cdn_list` 时回退 `bullet-<cid>.web.cloud.mgtv.com` 的 `opbarrage`；`data.items[].time` 毫秒，`items:null` 视为错误。
5. 优酷：`mopen.youku.danmu.list` 需 mtop 签名；GUID 取 `log.mmstat.com/eg.js` 的 ETag（失败回退固定值），token 取 `mtop.com.youku.aplatform.weakget` 下发的 `_m_h5_tk`/`_m_h5_tk_enc`；`msg`/`data` 必须是紧凑 JSON（带空格会被判 `FAIL_SYS_API_NOT_FOUNDED`），`data` 经 form 编码提交，Cookie 带两个 token。响应 `data.result` 是字符串，`playat` 毫秒，`propertis` 里的 `color` 是整数、`pos` 3→顶部、2→底部。
6. 爱奇艺：`tvid` 取页面 `v_*.html` 的 id，分段地址 `cmts.iqiyi.com/bullet/.._60_<n>_<md5 后 8 位>.br`；响应是 Brotli 压缩的 protobuf，手写读取器覆盖顶层 field 6 分块、块内 field 2 条目、条目 field 2 文本 / 3,6,7 时 / 8 十六进制颜色；若以 `<` 开头回退旧 XML 的 `<bulletInfo>`。
7. 结果按时间稳定排序，时间相同保持文档顺序；时间不可解析或文本为空的条目丢弃。
8. 所有请求带 Chrome UA 与平台 Referer/Origin，响应体有 `MAX_RESPONSE_BYTES` 上限。
9. 弹幕库搜索：关键词先经 `pholix-core::trans::t2s` 繁转简（TV `Trans.t2s`）；有效地址取设置页 `danmaku_api_url`，为空时用配置 `danmaku`；模板含 `{name}`/`{episode}` 发 GET（占位符百分号编码），否则 POST 表单 `name`/`episode`；响应是 `[{name,url}]` JSON 数组，`null` 视为空列表，空地址条目不可用。app 侧：`danmaku_load` 关闭时忽略插件弹幕源；`danmaku_load && danmaku_auto` 且站点 `danmaku != 0` 时起播自动搜索，取首条可识别平台的结果；`danmaku_spider_first` 且已有插件源时追加，否则插到最前并立即加载。
10. 播放页手动搜索（TV `DanmakuSearchDialog`）：`B` 键或「弹幕搜索」按钮进入独立页面，片名/集数默认取 `player_title`/`player_artist`；Enter 在结果与当前输入一致时选中当前结果，否则发起搜索（关键词同样 `t2s`），空关键词提示「请输入关键词」；弹幕库地址为空时先打开地址编辑页，保存后自动重搜；选中一条可识别源后取消在途自动搜索、置顶并立即加载后返回播放页；直播与无媒体不打开。

## 未移植

- 渲染（`androidx.media3.ui.danmaku`）与播放器叠加逻辑未移植；播放器 UI 尚无弹幕层。
- 优酷依赖服务端下发的 `_m_h5_tk`，有效期与风控策略由优酷控制；2026-12-22 实测该接口对同一份已对齐的请求间歇返回 `FAIL_SYS_API_NOT_FOUNDED`，Rust/Python/curl 均复现，非签名实现差异。
- 芒果页面 `duration:"2451 min"` 被 TV 当作秒使用；Rust 保持同一语义，否则分段数会放大 41 倍。
- 腾讯 `content_style` 的更多排版字段、优酷 `ct` 风格字段未建模；只保留时间/模式/颜色/文本。
- 手动搜索页把结果直接列表展示，未复刻 TV 侧边弹出对话框与「搜索中」遮罩动画；选中结果后不强制打开弹幕显示（`danmaku_on` 仍由 `D` 控制）。

## 验证

`cargo test -p pholix-danmaku` → 20 passed。

真实网络（2026-12-22）：

| 平台 | 样例 | 结果 |
| --- | --- | --- |
| 腾讯 | `v.qq.com/x/cover/53q0eh78q97e4d1/x00174aq5no.html` | 1200 条，首条 `2000多集真难滑，就不能找个方便点的方式？` @0.0s |
| 芒果 | `mgtv.com/b/336727/8087768.html` | 45 条，首条 `来了` @1.792s |
| 爱奇艺 | `iqiyi.com/v_bb6gsxzz78.html` | 266 条，首条 `点卯成功[绝了]` @60.0s |
| 优酷 | `v.youku.com/v_show/id_XNTE5NjUxNjUyOA==.html` | 签名请求与 Python 成功样例逐字节一致；接口当前返回 `FAIL_SYS_API_NOT_FOUNDED` |
