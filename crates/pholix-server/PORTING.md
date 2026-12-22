# pholix-server 移植说明

对应 TV `app/src/main/java/com/fongmi/android/tv/server/*`（NanoHTTPD）与 `server/process/Proxy.java`。

## 已完成

- 回环 `TcpListener` + 每连接线程；HTTP/1.1 请求行、查询串（`%XX`/`+`）、小写头名、`Content-Length` 正文，上限 64 KiB 头 / 8 MiB 正文。
- 响应：状态行、`Content-Type`、`Content-Length`、`Connection: close` 与自定义头。
- `pholix-app` 的 `setup` 启动服务并注入 `pholix-js::set_proxy_base`；`/proxy` 转 `catalog::proxy`。

## 差异与后续

1. 仅监听 `127.0.0.1`；TV 的 `local=false` 会监听局域网地址，待 M5 与遥控/投屏一起补。
2. 未实现 Range 请求、分块响应、multipart 参数；当前代理响应整体读入内存。
3. Nano 的静态页面、文件上传、Web 遥控路由未移植。
