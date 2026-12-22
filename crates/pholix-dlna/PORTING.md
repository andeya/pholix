# pholix-dlna 移植说明

对照 TV `app/src/main/java/com/fongmi/android/tv/dlna/`（`DLNAServiceConfiguration`、`OkHttpStreamClient`、
`SocketHttpStreamServer`，基于 `org.jupnp`）。

## 已移植

- SSDP `M-SEARCH`（`ST=urn:schemas-upnp-org:device:MediaRenderer:1`）与响应解析（`LOCATION`/`USN` 去重）。
- 设备描述解析：`friendlyName`、`service_control_url` 按服务类型取 `AVTransport`/`RenderingControl`
  的 `controlURL`（绝对/相对路径按描述地址补全）。
- SOAP `SetAVTransportURI` / `Play` / `Pause` / `Stop` / `Seek` 与 RenderingControl `GetVolume` / `SetVolume`
  信封、参数转义、`SOAPAction` 头值、`Fault` 错误描述提取。
- 宿主 `AppState`：设置页「投屏到设备」→ 后台 SSDP + 抓描述（2s 超时）→ 投屏页列表；点击设备后台发送
  `SetAVTransportURI` + `Play` 并读取初始音量，状态显示成功或 SOAP/HTTP 错误；投屏页提供音量 ±10、静音/恢复、
  ±10 秒跳转与停止按钮。
- 接收端接入：设置页「接收投屏」开关持久化到 `settings.json`；开启后 `AppState` 启动
  `host::start`，每帧读取 `Renderer`：`SetAVTransportURI` 起播、Play/Pause/Stop 控制本地播放器、
  Seek 跳转、音量/静音双向同步，并把真实进度、时长、音量回填给控制点；关闭时停止 SSDP 并通告 byebye。
- 接收端宿主（`host`）：`handle` 按路径分派 `description.xml`、三份 SCPD、三个控制端点与
  `SUBSCRIBE`/`UNSUBSCRIBE`（`CALLBACK` 必需、未知 SID 返回 412）；`Eventing` 维护订阅并在
  `Host::notify_events` 去重后发 `NOTIFY`；SOAP Fault 返回 500、缺 `SOAPACTION` 返回 400；`start` 绑定 HTTP、
  `local_ipv4` 选局域网地址、SSDP 线程响应 M-SEARCH 并发送 `alive`/退出 `byebye`；`Host::renderer`
  供宿主回填进度与读取命令。
- 接收端协议层（`renderer`）：MediaRenderer 设备描述（AVTransport/RenderingControl/ConnectionManager，
  `/dlna/control/*`、`/dlna/event/*`、`/dlna/scpd/*`）、三份 SCPD、SSDP `M-SEARCH` 过滤与
  `200 OK`/`ssdp:alive`/`ssdp:byebye` 报文、`SOAPACTION` 解析、`SetAVTransportURI`/`Play`/`Pause`/
  `Stop`/`Seek`/`SetVolume`/`SetMute`、`GetTransportInfo`/`GetPositionInfo`/`GetMediaInfo`/
  `GetTransportSettings`/`GetDeviceCapabilities`/`GetVolume`/`GetMute`/`GetProtocolInfo`、
  REL_TIME/ABS_TIME 时间解析、UPnP 401/402/501/701/710/714 错误与 Fault 信封。

## 缺口

- **媒体流代理**：`media::MediaProxy` 已覆盖 TV `SocketHttpStreamServer` 的场景：局域网随机端口、token 地址、注入起播请求头、`Range`/`HEAD` 透传、按块转发。TV `OkHttpStreamClient` 的插件自定义 `input` 流未接入。
- **事件订阅**：已实现 GENA `SUBSCRIBE`/`UNSUBSCRIBE`、SID/SEQ 与 `NOTIFY` 推送；只推送传输状态、URI、时长、音量/静音，不同步推送播放位置（控制点应轮询 `GetPositionInfo`）。
- 设备 UUID 由应用层首次启动生成并写入 `settings.json`（`Settings.dlna_uuid`），同网多实例不再冲突；生成算法是本机随机种子，不保证跨设备去重。
- `Pause` 只在协议层提供，未做按钮；`GetPositionInfo` 已解析，投屏页每 2s 轮询远端进度并以它作为跳转基准。
- 设备筛选只看 SSDP 响应，不校验 `ST`/`deviceType`；非渲染器设备若响应也会列出。
- Web（wasm32）无 UDP，投屏页显示「Web 宿主暂不支持投屏」。

## 测试

`cargo test -p pholix-dlna`（23 个）：发送端描述解析、相对 URL、SSDP 头、SOAP 转义、Fault；
接收端描述/SCPD、SSDP 报文过滤、动作→命令映射、状态机、时间格式、查询响应与错误服务分派；
宿主描述/SCPD 路由、SOAP 状态变更与查询、404/400/500、SUBSCRIBE/UNSUBSCRIBE、真实 TCP 描述请求与
回环 `NOTIFY` 推送。
