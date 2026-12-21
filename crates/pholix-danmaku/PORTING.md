# pholix-danmaku 移植说明

## 来源

| TV 文件 | Rust | 状态 |
| --- | --- | --- |
| `player/danmaku/BiliFetcher.java` | `cid_from_html` / `comment_url` | 完成 |
| `player/danmaku/FetcherUtil.java` | `headers` / `MAX_RESPONSE_BYTES` | 常量与请求头完成 |
| media3 `BiliParser` | `parse_bili` / `Entry` | 完成（时间、模式、字号、颜色、文本） |

## 行为清单

1. `cid_from_html` 复刻 `RE_CID = "\"cid\"\\s*:\\s*(\\d+)"`：只接受数字字面量，字符串形式的 cid 不取。
2. 弹幕地址固定 `https://comment.bilibili.com/<cid>.xml`，请求头带 `Origin`/`Referer`/Chrome UA。
3. `parse_bili` 解析 `<d p="...">`，`p` 第 0/1/2/3 位分别是秒、模式、字号、颜色；时间不可解析或文本为空（含仅空白）的条目丢弃。
4. 结果按时间稳定排序，时间相同保持文档顺序。

## 未移植

- 渲染（`androidx.media3.ui.danmaku`）与播放器叠加逻辑未移植；播放器 UI 尚无弹幕层。
- IQIYI/QQ/MGTV/Youku fetcher 未移植（需要各自的页面/接口解析与 MD5 签名）。
- 分段下载：B 站单段；`FetcherUtil.segmentCount` 未移植。

## 验证

`cargo test -p pholix-danmaku` → 3 passed。
