# pholix-remote 移植说明

## 来源

| TV 文件 | Rust | 状态 |
| --- | --- | --- |
| `server/process/Remote.java`（`/remote`、`/remote/key`、`/remote/info`） | `start` + `handle` 的 `/`、`/remote`（GET 播放快照 + POST 控制）、`/remote/key`（GET 页面按键 + POST TV 按住状态机）、`/remote/seek`、`/remote/volume`、`/remote/speed`、`/remote/subtitle`、`/remote/danmaku`、`/remote/repeat`、`/remote/scale`、`/remote/subtitle-track`、`/remote/danmaku-track`、`/remote/status` | 完成（TV 控制/按键/字幕弹幕媒体协议、进度、音量、倍速、字幕/弹幕/单集循环开关、画面比例、字幕轨/弹幕源切换、播放状态与海报） |
| `assets/remote.html` + `js/remote.js` | 内嵌 `PAGE`（移动端按钮、2s 轮询、发送弹幕、「更多操作」面板：搜索/推送/刷新/字幕站密钥/本机字幕） | 简化重写 |
| `server/process/Remote.java` 的 `/remote/artwork`、`/log/info` | `/remote/artwork`、`/log/info` + 页面 `<img>`/日志区 | 完成（海报按 md5 key 校验；data URI 直接解码，远程地址由局域网服务代理字节） |
| `server/process/Media.java` | `/media` | 完成（token 保护；无播放器回 `{}`） |
| `server/process/Action.java` 的 `do=control`、`push`、`search`、`danmaku`、`refresh`、`setting`、`file`、`cast`、`sync` | `/action?do=control&type=…`、`?do=push&url=`、`?do=search&word=`、`?do=danmaku&text=`、`?do=refresh&type=…`、`?do=setting&name=&text=`、`?do=file&path=`、`?do=cast&history=&device=`、`?do=sync&type=&mode=&force=&device=&targets=` | 部分（控制类 7 个动作；push/search/danmaku/refresh/setting/file/cast/sync 经独立 `Action` 通道；其余 do 回 501；sync 支持接收与 mode 2 发送） |

## 行为清单

1. `Remote::start` 在 `0.0.0.0` 优先绑定 `9978..=9998`（与 TV `Server` 一致，便于 TV 客户端 `/device` 扫描），全部占用时回退系统分配端口，返回不含 token 的地址与电视上显示的 6 位配对码（`pairing_code`）；启动时生成的随机 token 仍可用于 TV 遥控协议与直接调用（`?k=<token>` 或表单 `k=<token>`）。`GET /device` 无需 token，返回 `{uuid,name,ip,type,time}`（`DeviceInfo` 由宿主传入，`ip` 为 `http://<LAN IP>:<port>`），供 TV 客户端发现与同步。
2. 所有命令与状态端点要求 token 或有效配对会话 Cookie（`pholix_remote`）；两者都不符返回 403，开关关闭也返回 403。
3. 页面按键映射：`up/down/left/right/enter/back/play/next/prev/fwd/rew`；宿主转成 `KeyEvent` 走与物理按键相同的 `on_key` 路径。
4. 状态 JSON 字段 `title`、`artist`、`screen`、`artwork`、`url`、`hasMedia`、`playing`、`position`、`duration`、`volume`、`speed`、`subtitle`、`danmaku`、`scale`、`subtitleTrack`、`danmakuTrack`、`repeatOne`；宿主每次 `poll` 写一次快照；`artwork` 与 TV 一样下发 `/remote/artwork?key=<md5(海报地址)>`（空地址为空串），避免内嵌 data URI 随轮询反复传输；海报地址为空时页面隐藏图；轨道标签为空表示只有一条或没有。
5. `/remote/seek?t=<毫秒>` 发送 `Command::Seek`，宿主按媒体时长夹取后 `seek`；页面进度条拖动期间不被轮询覆盖，松手才提交。`t` 缺失、负数或非数字返回 400。
6. `/remote/volume?v=<0-100>` 发送 `Command::Volume`，宿主直接 `set_volume(v/100)`；页面音量条同样在拖动期间不被轮询覆盖；越界或非数字返回 400。
7. `/remote/speed?r=<0.25-4>` 发送 `Command::Speed(0.01x)`，宿主 `set_rate` 并写回默认倍速；越界或非数字返回 400。
8. `/remote/subtitle?on=<0|1>`、`/remote/danmaku?on=<0|1>` 发送 `Command::Subtitle/Danmaku`，宿主只在目标值变化时翻转并写回偏好；其它值返回 400。
8a. `/remote/repeat?on=<0|1>` 发送 `Command::Repeat`，宿主切换单集循环并同步播放器 `set_looping`；后续起播沿用该状态，播完不再自动下一集。`/action?do=control&type=repeat` 发送 `Command::ToggleRepeat`。
9. `/remote/scale?mode=<0-2>` 发送 `Command::Scale`，宿主写回画面比例并保存；越界返回 400。
9a. `/remote/subtitle-track`、`/remote/danmaku-track` 发送 `Command::NextSubtitle`/`NextDanmaku`；宿主在受支持的字幕轨之间循环、在识别到的插件弹幕源之间循环，单轨/单源时不动。
10. 进度条在直播（`duration == 0`）时禁用；音量条与倍速条始终可用。
11. 关闭开关只停用命令端点，服务与地址保留，重新开启无需换网址。
12. `/media?k=<token>` 复刻 TV 播放快照：`state`（playing/paused）、`speed`、`duration`、`position`、`url`、`title`、`artist`、`artwork`（同样下发 `/remote/artwork?key=<md5>`）；没有播放器时返回 `{}`。与 TV 的差异是同样要求 token。
13. `/action?do=control&type=<play|pause|stop|prev|next|replay>` 发送对应 `Command`；`do=push&url=` 只接受无空白/控制字符的 HTTP(S) 地址（≤4096 字节），宿主清空上一部影片状态后以标题「推送播放」起播；`do=search&word=` 去空白后非空且 ≤100 字符，宿主带关键词打开搜索页并立即搜索；`do=danmaku&text=` 去空白后非空、无控制字符且 ≤500 字符，宿主用 `pholix-danmaku::parse_inline` 解析 `[时间,模式,字号,颜色]文本`（缺省按 1/25/白字），把出现时间改成当前播放时间插入弹幕列表并重算轨道；遥控页底部提供模式/大小/内容表单。三者校验失败 400，通道断开 503。`do=control&type=repeat` 发送 `Command::ToggleRepeat` 翻转单集循环；`sync` 支持接收与发送（见 13f）。 POST 兼容：`/action` 也接受 `application/x-www-form-urlencoded` 正文（TV 网页端 `doAction()` 用 POST 表单），正文参数覆盖同名查询参数，token 可放表单；正文非空但 Content-Type 不是表单返回 400，缺 token 仍 403。
13a. `/action?do=refresh&type=<home|live|detail|player|category|danmaku|subtitle>` 发送 `Action::Refresh`：`home` 可带 `siteKey`（去空白 ≤100 字符），`danmaku`/`subtitle` 必须带 `path`（去空白非空、无空白/控制字符、≤4096 字节）；类型未知/缺失或校验失败 400，通道断开 503。宿主按目标刷新：`home` 重拉站点首页并进入分类页（空 `siteKey` 取当前/选中站点）；`live` 重读直播源，当前在直播页时重建 EPG 与封面；`detail` 仅在详情页重拉当前影片；`player` 仅在播放页重起当前剧集（无详情时用当前地址与请求头）；`category` 重拉当前分类第一页；`danmaku` 仅在播放页且必须是可识别弹幕源（`spider://` 或支持站点），替换为唯一弹幕源并重载；`subtitle` 仅在播放页且只接受扩展名受支持或 zip 的 HTTP(S) 地址，追加字幕轨并启用（本机文件仍走设备文件选择器）。
13b. `/action?do=setting&name=&text=` 发送 `Action::Setting`：`name` 必填（去空白非空、≤100 字符、无控制字符），`text` 去空白非空、≤4096 字符、无控制字符，失败 400、通道断开 503。宿主仅在「字幕站点密钥」页打开时生效：`name` 匹配 `subdl`/`opensubtitles`/`subsource`/`assrt`（忽略大小写）时替换对应密钥并标记保存，`poll_keys` 随即写回 `settings.json` 并回到设置页；未打开或服务名未知时忽略（对应 TV 的 `SubtitleServiceDialog` 接收 `ServerEvent.SETTING` 后保存关闭）。
13c. `/action?do=file&path=` 发送 `Action::File`：`path` 去空白非空、无控制字符且 ≤4096 字符，失败 400、通道断开 503。宿主只在播放页且扩展名属于字幕（srt/vtt/ass/ssa/ttml/dfxp/xml）时读取本机文件（≤8 MiB，按 UTF-8/GBK 解码）并挂为本地字幕轨；`.apk` 返回「当前平台不支持安装 APK」，其它扩展名返回「遥控文件仅支持字幕」；Web 宿主不支持读取本机字幕（平台无文件系统）。
13e. `/action?do=cast&history=&device=&config=` 发送 `Action::Cast`：`history` 必填（≤256 KiB），`device` ≤16 KiB，`config` 只校验 ≤2 MiB，失败 400、通道断开 503。宿主从 `history` JSON 取 `vodName`/`vodRemarks`/`vodPic`/`episodeUrl`/`position`/`key`，要求 `episodeUrl` 是 HTTP(S) 地址；按 `key` 的站点键匹配当前配置站点以复用请求头，清掉旧详情/历史键后以该地址与进度直接起播；`config` 不切换当前配置（与 TV 不同，见有意差异）；`device.name` 只进日志。
13f. `/action?do=sync&type=<history|keep>&mode=<0|1|2>&force=true&device=&targets=…`：`mode` 缺省 0；mode 2 或 mode 0 带 `device` 时发送本机数据到 `device.ip`（Device JSON，http(s) 基址，≤16 KiB，校验失败 400），`mode=2` 只发送；mode 0/1 接收 `targets`（非空、≤4 MiB JSON 数组，缺失 400）；`type` 非法 400，通道断开 503，成功回纯文本 `OK` 以兼容 TV 发送端校验。接收：宿主用 `HistoryRecord`/`KeepRecord` 解析 TV JSON 数组，历史按主键 upsert 且只保留 `createTime` 不早于本地的记录，收藏按主键 upsert，`cid` 统一写 0，`force=true` 先清空对应表；`config`/`configs` 被忽略（不切换配置）。发送：宿主读取本机库，历史 POST `config`（当前配置记录）+ `targets`，收藏 POST `targets`（cid 对齐配置 id=1）+ `configs`，目标 URL 为 `device/action?do=sync&mode=0&type=<type>[&force=true]`，要求 200 且正文 `OK`；结果写日志/错误行。
14. `/remote/artwork?k=<token>&key=<32 位小写十六进制 md5>` 取当前 `Status.artwork`：`key` 格式非法 400，地址为空或与当前海报 md5 不符 404（TV 同形）。`data:image/<type>;base64,…` 由 `pholix-core::data_uri::decode_image` 直接解码（≤8 MiB，MIME 取 data URI 的 `image/*`），无效 data URI 502；远程地址由宿主侧网络层下载（上限 8 MiB），透传上游 `Content-Type`（非 `image/*` 回退 `image/jpeg`），下载失败 502。成功响应 `Cache-Control: no-store`；页面直接使用状态里的 `/remote/artwork?key=…` 再拼 token。
15. `GET /remote/ws?k=<token>` 升级为 WebSocket（`pholix-server::ws`）：token/开关校验失败仍 403；升级成功后立即推送一帧状态 JSON（与 `/remote/status` 同字段），随后每秒推送一次，期间读取客户端 ping（回 pong）与 close 帧，开关关闭或连接断开即结束；页面优先用 WebSocket 渲染状态，断开后 2 秒重连，连接期间停止 2 秒轮询并保留轮询兜底。
16. TV 遥控协议 `GET /remote`：返回 `{"active":false}`（无播放或未生成 `mediaKey`）或完整播放快照（`active/title/subtitle/mediaKey/artwork/position/duration/state/playWhenReady/repeatOne/live/canNavigate/canSeek/canSetSpeed/speed/engine/video`）；`mediaKey` 为每次起播生成的 32 位小写十六进制，`Status.title` 的「片名 · 剧集」拆回 `title`/`subtitle`，`state` 按播放中 3 / 暂停 2 映射，直播时 `canSeek`/`canSetSpeed` 为 false；响应 `Cache-Control: no-store`。
17. TV 遥控协议 `POST /remote`（表单 `type` + `key`）与 `POST /remote/key`（表单 `key`/`action`/`id`）：token 可放查询或表单，POST 正文必须是 `application/x-www-form-urlencoded`（否则 400），两者都校验同源 `Origin`/`Host`。控制 `type` 仅 `play/pause/stop/prev/next/repeat_on/repeat_off/seek/speed`（未知 400）；`key` 必须是 32 位小写十六进制（格式非法 400），与当前播放 `mediaKey` 不匹配或无播放回 409 + 当前播放快照；`seek` 的 `position` 为非负毫秒（非法 400，直播/无时长 409），`speed` 为 0.1–5.0（非法 400，直播 409），直播拒绝 `repeat_on`/`repeat_off`（409）；成功下发 `Command` 后回 200 + 当前快照。按键 `key` 支持 `up/down/left/right/ok/back/menu/0-9`（映射 `Command::{Up,Down,Left,Right,Enter,Back,Menu,Digit}`，`menu` 在宿主映射 `Key::ContextMenu`，数字键映射 `Key::Text`）；`action` 缺省 `press`，仅 `press/down/repeat/up/cancel`，非 `press` 时 `id` 必须是 1–64 位字母数字/连字符（否则 400）；同一时刻只允许一个按住键（重复 down 409），`repeat` 需匹配当前键与 `id`（否则 409）并重新下发按键，`up`/`cancel` 释放，5 秒未续期自动释放；响应 `{"accepted":true,"holding":bool}`，冲突回 409 `Remote key unavailable`，所有响应 `no-store`。
18. TV 媒体切换 `POST /remote/subtitle` 与 `POST /remote/danmaku`（表单 `path` + `key`）：同源校验、`path` 非空/≤4096 字符/无控制字符（否则 400 `Invalid media path`）、`key` 为 32 位十六进制（否则 400 `Invalid playback key`）、`key` 与当前播放 `mediaKey` 匹配且存在播放（否则 409 + 当前快照）；直播回 409 `Playback unavailable`；字幕 `path` 为 HTTP(S) 地址时发 `Action::Refresh(Refresh::Subtitle)`，其余按本机路径发 `Action::File`；弹幕只接受 HTTP(S) 或 `spider://` 地址并发 `Action::Refresh(Refresh::Danmaku)`，本机弹幕文件不支持（400）；成功回 200 + 播放快照，通道断开 503。
19. 网页遥控配对（`POST /pair`）：无 token 且无会话 Cookie 打开 `GET /` 时返回 6 位配对码表单；`POST /pair`（表单 `code`）在开关关闭时 403 `disabled`、非表单 400；配对码按字节比较，连续输错 5 次锁定 60 秒（锁定期间 429，错误 403）；成功后 303 跳转 `/` 并下发 `pholix_remote=<32 位十六进制>; Path=/; HttpOnly; SameSite=Strict; Max-Age=86400` 会话 Cookie。多台设备各自配对、各自持有会话（上限 16，超出淘汰最久未使用，空闲 24 小时过期）；带会话 Cookie 可访问全部命令/状态端点与 WebSocket（`/remote/ws`），页面脚本不再依赖 URL 里的 token（Cookie 方式下 `const K=""`，请求自动带 Cookie），带有效 `?k=<token>` 时页面仍内嵌 token。

## 未移植

- 同源 TV 遥控页静态资源（`/remote.html` 等）；本机弹幕文件切换不支持（仅支持 URL / `spider://`）。
- 配对会话的主动解除/逐设备管理界面（当前仅空闲过期与上限淘汰）。
