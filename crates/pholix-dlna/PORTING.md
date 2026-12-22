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

## 缺口

- **接收端**（被投屏）：TV 的 `SocketHttpStreamServer` 与 `OkHttpStreamClient` 未移植；需要入站 HTTP、
  `GetProtocolInfo`/`GetTransportInfo` 等动作和媒体流代理。
- `Pause` 只在协议层提供，未做按钮；`GetPositionInfo` 未解析，跳转以本地播放器时间为基准。
- 设备筛选只看 SSDP 响应，不校验 `ST`/`deviceType`；非渲染器设备若响应也会列出。
- Web（wasm32）无 UDP，投屏页显示「Web 宿主暂不支持投屏」。

## 测试

`cargo test -p pholix-dlna`：描述解析、相对 URL、SSDP 头、SOAP 转义、Fault。
