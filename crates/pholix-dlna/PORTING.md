# pholix-dlna 移植说明

对照 TV `app/src/main/java/com/fongmi/android/tv/dlna/`（`DLNAServiceConfiguration`、`OkHttpStreamClient`、
`SocketHttpStreamServer`，基于 `org.jupnp`）。

## 已移植

- SSDP `M-SEARCH`（`ST=urn:schemas-upnp-org:device:MediaRenderer:1`）与响应解析（`LOCATION`/`USN` 去重）。
- 设备描述解析：`friendlyName`、`AVTransport` 服务的 `controlURL`（绝对/相对路径按描述地址补全）。
- SOAP `SetAVTransportURI` / `Play` 信封、参数转义、`SOAPAction` 头值、`Fault` 错误描述提取。
- 宿主 `AppState`：设置页「投屏到设备」→ 后台 SSDP + 抓描述（2s 超时）→ 投屏页列表；点击设备后台发送
  `SetAVTransportURI` + `Play`，状态显示成功或 SOAP/HTTP 错误。

## 缺口

- **接收端**（被投屏）：TV 的 `SocketHttpStreamServer` 与 `OkHttpStreamClient` 未移植；需要入站 HTTP、
  `GetProtocolInfo`/`GetTransportInfo` 等动作和媒体流代理。
- **RenderingControl**（音量/静音）、`Seek`、`Pause`、`Stop` 未接；当前只发送「打开并播放」。
- 设备筛选只看 SSDP 响应，不校验 `ST`/`deviceType`；非渲染器设备若响应也会列出。
- Web（wasm32）无 UDP，投屏页显示「Web 宿主暂不支持投屏」。

## 测试

`cargo test -p pholix-dlna`：描述解析、相对 URL、SSDP 头、SOAP 转义、Fault。
