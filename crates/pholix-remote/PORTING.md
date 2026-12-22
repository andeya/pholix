# pholix-remote 移植说明

## 来源

| TV 文件 | Rust | 状态 |
| --- | --- | --- |
| `server/process/Remote.java`（`/remote`、`/remote/key`、`/remote/info`） | `start` + `handle` 的 `/`、`/remote/key`、`/remote/seek`、`/remote/volume`、`/remote/speed`、`/remote/subtitle`、`/remote/danmaku`、`/remote/scale`、`/remote/subtitle-track`、`/remote/danmaku-track`、`/remote/status` | 部分（按键、进度、音量、倍速、字幕/弹幕开关、画面比例、字幕轨/弹幕源切换、播放状态与海报） |
| `assets/remote.html` + `js/remote.js` | 内嵌 `PAGE`（移动端按钮、2s 轮询） | 简化重写 |
| `server/process/Remote.java` 的 `/remote/artwork`、`/log/info` | `/remote/artwork` + 页面 `<img>` | 部分（海报由局域网服务代理字节，日志未做） |

## 行为清单

1. `Remote::start` 在 `0.0.0.0:0` 起 HTTP 服务，返回带随机 token 的地址；token 只防误触，不代替局域网访问控制。
2. 所有命令与状态端点都要求 `?k=<token>`；token 不符返回 403，开关关闭也返回 403。
3. 页面按键映射：`up/down/left/right/enter/back/play/next/prev/fwd/rew`；宿主转成 `KeyEvent` 走与物理按键相同的 `on_key` 路径。
4. 状态 JSON 字段 `title`、`screen`、`artwork`、`playing`、`position`、`duration`、`volume`、`speed`、`subtitle`、`danmaku`、`scale`、`subtitleTrack`、`danmakuTrack`；宿主每次 `poll` 写一次快照；海报地址为空时页面隐藏图；轨道标签为空表示只有一条或没有。
5. `/remote/seek?t=<毫秒>` 发送 `Command::Seek`，宿主按媒体时长夹取后 `seek`；页面进度条拖动期间不被轮询覆盖，松手才提交。`t` 缺失、负数或非数字返回 400。
6. `/remote/volume?v=<0-100>` 发送 `Command::Volume`，宿主直接 `set_volume(v/100)`；页面音量条同样在拖动期间不被轮询覆盖；越界或非数字返回 400。
7. `/remote/speed?r=<0.25-4>` 发送 `Command::Speed(0.01x)`，宿主 `set_rate` 并写回默认倍速；越界或非数字返回 400。
8. `/remote/subtitle?on=<0|1>`、`/remote/danmaku?on=<0|1>` 发送 `Command::Subtitle/Danmaku`，宿主只在目标值变化时翻转并写回偏好；其它值返回 400。
9. `/remote/scale?mode=<0-2>` 发送 `Command::Scale`，宿主写回画面比例并保存；越界返回 400。
9a. `/remote/subtitle-track`、`/remote/danmaku-track` 发送 `Command::NextSubtitle`/`NextDanmaku`；宿主在受支持的字幕轨之间循环、在识别到的插件弹幕源之间循环，单轨/单源时不动。
10. 进度条在直播（`duration == 0`）时禁用；音量条与倍速条始终可用。
11. 关闭开关只停用命令端点，服务与地址保留，重新开启无需换网址。
12. `/remote/artwork?k=<token>` 取当前 `Status.artwork`，由宿主侧网络层下载（上限 8 MiB），透传上游 `Content-Type`（非 `image/*` 回退 `image/jpeg`）；地址为空 404，下载/状态失败 502；响应 `Cache-Control: no-store`，页面用海报地址做 cache-bust 查询。

## 未移植

- `/log/info` 等日志接口；遥控页没有日志区。
- `/remote/info`（设备信息）与 `/remote/media`（本地播放）。
- 配对码/多用户鉴权；当前局域网内拿到完整 URL 即可操作。
- WebSocket 推送；页面用 2s 轮询。
