# pholix-server 移植说明

对应 TV `app/src/main/java/com/fongmi/android/tv/server/*`（NanoHTTPD）与 `server/process/Proxy.java`。

## 已完成

- 回环 `TcpListener` + 每连接线程；HTTP/1.1 请求行、查询串（`%XX`/`+`）、小写头名、`Content-Length` 正文，上限 64 KiB 头 / 8 MiB 正文。
- 响应：状态行、`Content-Type`、`Content-Length`、`Connection: close` 与自定义头。
- `pholix-app` 的 `setup` 启动服务（`0.0.0.0` 随机端口）并注入 `pholix-js::set_proxy_bases`；`/proxy` 转 `catalog::proxy`。
- `/cache`：对齐 TV `Cache`（`do=get|set|del`、`rule`/`key`/`value`），`CacheStore` 落 `<data>/cache.json`，规则 ≤64、键 ≤256、值 ≤1 MiB，写入用临时文件替换；无文件时仅内存。

## 差异与后续

1. 监听 `0.0.0.0`，与 TV 的局域网地址一致；没有鉴权，依赖局域网边界。
2. 未实现 Range 请求、分块响应、multipart 参数；当前代理响应整体读入内存。
3. Nano 的静态页面、文件上传、`/media`、`/image`、`/action`、`/parse`、`/screenshot`、`/ocr`、`/spider`、`/fetch` 未移植。
