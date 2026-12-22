# pholix-remote 移植说明

## 来源

| TV 文件 | Rust | 状态 |
| --- | --- | --- |
| `server/process/Remote.java`（`/remote`、`/remote/key`、`/remote/info`） | `start` + `handle` 的 `/`、`/remote/key`、`/remote/status` | 部分（按键与播放状态） |
| `assets/remote.html` + `js/remote.js` | 内嵌 `PAGE`（移动端按钮、2s 轮询） | 简化重写 |
| `server/process/Remote.java` 的 `/remote/artwork`、`/remote/subtitle`、`/remote/danmaku`、`/log/info` | 无 | 未移植 |

## 行为清单

1. `Remote::start` 在 `0.0.0.0:0` 起 HTTP 服务，返回带随机 token 的地址；token 只防误触，不代替局域网访问控制。
2. 所有命令与状态端点都要求 `?k=<token>`；token 不符返回 403，开关关闭也返回 403。
3. 页面按键映射：`up/down/left/right/enter/back/play/next/prev/fwd/rew`；宿主转成 `KeyEvent` 走与物理按键相同的 `on_key` 路径。
4. 状态 JSON 字段 `title`、`screen`、`playing`、`position`、`duration`；宿主每次 `poll` 写一次快照。
5. 关闭开关只停用命令端点，服务与地址保留，重新开启无需换网址。

## 未移植

- 封面、字幕、弹幕选择与日志接口。
- 配对码/多用户鉴权；当前局域网内拿到完整 URL 即可操作。
- WebSocket 推送；页面用 2s 轮询。
