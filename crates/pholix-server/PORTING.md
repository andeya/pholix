# pholix-server 移植说明

对应 TV `app/src/main/java/com/fongmi/android/tv/server/*`（NanoHTTPD）、`server/process/Proxy.java`、`server/process/Local.java`、`utils/UrlUtil.java`。

## 已完成

- 回环 `TcpListener` + 每连接线程；HTTP/1.1 请求行、查询串（`%XX`/`+`，解码统一在 `pholix-core::query`，server 与 app 深链共用）、小写头名、`Content-Length` 正文，上限 64 KiB 头 / 8 MiB 正文。
- 响应：状态行、`Content-Type`、`Content-Length`、`Connection: close` 与自定义头；`HEAD` 只发头不发正文；文件正文从磁盘流式发送（`Response::file`）。
- `pholix-app` 的 `setup` 启动服务（`0.0.0.0` 随机端口）并注入 `pholix-js::set_proxy_bases`；`/proxy` 转 `catalog::proxy`。
- `/cache`：对齐 TV `Cache`（`do=get|set|del`、`rule`/`key`/`value`），`CacheStore` 落 `<data>/cache.json`，规则 ≤64、键 ≤256、值 ≤1 MiB，写入用临时文件替换；无文件时仅内存。
- `/file`、`/file/<path>`（`local::LocalService`，根目录为宿主数据目录）：
  - 文件：`ETag`（路径 + mtime + 长度 CRC32）、`If-None-Match`（`*` 或精确值）→ 304、`Range`/`If-Range` → 206 或 416（`Content-Range: bytes */len`）、`Accept-Ranges: bytes`，按扩展名给 MIME；目录列表 JSON `{parent, files:[{name, path, time, dir}]}`，目录优先、名字不区分大小写排序，跳过 `.tv-downloads`，`time` 为本地时间 `yyyy/MM/dd HH:mm:ss`，`parent` 根目录为 `.`、根的直接子目录为空串。
  - 目录/文件管理：`/newFolder`、`/delFolder`、`/delFile`、`/rename`（POST）、`/move`（POST）、`/upload`（`multipart/form-data`；`.zip` 解压，4096 项 / 512 MiB 上限，拒绝 `..`、绝对路径与盘符条目；普通文件临时文件替换）。
  - 路径限制：所有路径（含符号链接解析后）必须在根目录内；删除/移动根目录返回 403；目标已存在返回 409；移入自身返回 400；TV 对回环地址放开任意路径读取，这里不开放。
- `/download/start|status|pause|resume|cancel`（`download::DownloadManager`，对齐 TV `Fetch.java`）：仅 POST；单任务下载，冲突返回 409，状态 JSON `{id,name,path,state,total,downloaded,speed,error}` 带 `Cache-Control: no-store`；先写目标目录下 `.tv-downloads/<id>.part`（目录列表跳过），完成后改名到目标；暂停保留 `.part`，恢复用 `Range` 续传（206 追加、200 重新开始），取消删除 `.part`；`status` 可不带 `id`，其余接口 `id` 必须匹配否则 409；无任务 404，参数缺失/非法 URL/非法文件名 400；下载总超时 24 小时，走 `pholix-net` 阻塞流式客户端。
- 静态资源兜底（`local::StaticAssets`）：`/` 默认 `index.html`，缺失回 404 HTML，拒绝 `..` 路径；宿主注入 `pholix_js::embedded_assets()`（`js/lib/catvod.js`、`net.js`、`dialog.js`、`spider.js`）。
- `/image/<md5>`（`image::ImageCache`，复刻 TV `ImgUtil.cache`/`Image.java`）：`ImageCache::cache(url)` 对非 data URI 原样返回，对 `data:image/*;base64,…`（原始长度 ≤8 MiB）解码后按 MD5 缓存并返回 `/image/<md5>`，缓存按解码后字节计最多 16 MiB（超出淘汰最旧条目，重复缓存同一地址移到最新）；`GET`/`HEAD /image/<key>` 返回原 MIME 与字节，未知 key 404、其它方法 405；宿主 `ensure_proxy_server` 接入。
- `/ocr`、`/ocr/status`（`ocr::handle`，复刻 TV `Ocr.java` 的校验与错误码）：仅当对端 IP 与 `Host` 都是回环（`127.0.0.1`/`localhost`/`[::1]`，可带端口）时可用，否则 403 `loopback_required`；`/ocr/status` 仅 GET（否则 405 + `Allow: GET`）返回 `{"installed":false}`；`/ocr` 仅 POST（否则 405 + `Allow: POST`），依次校验 `Content-Type`（png/jpeg/bmp，否则 415）、`model`（缺省 latin，auto/chinese/japanese/latin，否则 400）、`Expect`（417）、`Transfer-Encoding`/缺失 `Content-Length`（411）、长度非法或 0（400）、超过 32 MiB（413）；通过后因 Rune 无 OCR 运行时返回 503 `ocr_module_missing`；所有响应 `Cache-Control: no-store`；`Request.remote` 记录对端 IP。
- `ws`（最小 WebSocket 服务端）：`Response` 支持 `upgrade` 回调，`status == 101` 时只写响应头后把连接交给回调；`ws::accept` 校验 `Upgrade: websocket` + `Sec-WebSocket-Key`（SHA-1 + GUID，返回 400 或 101 `Sec-WebSocket-Accept`），`send_text`/`send_pong`/`read_frame` 支持文本、二进制、ping/pong、close 帧（单帧上限 64 KiB，客户端掩码解码）。
- `/spider-api`（`spider::SpiderTestService`，复刻 TV `SpiderTest.java` 的 JS 插件调试接口）：会话最多 8 个、空闲 15 分钟过期，`X-Spider-Session` 指定会话；同源校验（`Sec-Fetch-Site: cross-site` 或 `Origin` 与 `Host` 不符 403）、仅 GET/POST/DELETE（405）、POST 须 `application/json`（`/upload` 除外，415）；`POST /spider-api` 建会话回 `{session, root}`，`GET /spider-api` 返回快照 `{state, result, elapsed, loaded, api, ext, jar, spiders, requests}`，`DELETE` 结束会话；`/load`（`api` 必须 `.js`，`.java`/`csp_`/其它扩展名 400；`ext`；`timeout` 1..300 秒默认 30）在工作线程加载，`/run`（按 TV `SpiderTestSession.call` 校验方法名与参数类型，`method`/`args`）异步调用，`/cancel` 递增代号并调用取消句柄（状态 `cancelled`、释放实例），超时记 `timedout` + `Crawler request timed out` 并丢弃实例，普通错误记 `error` 保留实例；`/play` 要求上一次 `playerContent` 成功且 `result` 与输出一致，取结果 `url` 交宿主推给播放器；`GET /files`（`path` 默认宿主根目录，规范化后须在根目录内否则 403 `Choose a file in shared storage`，不可打开/非目录 500 `Cannot open folder. Check file permission.`，返回 `{path, parent, entries:[{name, path, directory}]}`，目录优先、名称忽略大小写排序，只列目录与 `.js` 文件，根目录 `parent` 为 null）；`/format` 501 `python_format_unavailable`、`/spiders` 400 `Java crawler JAR is required`、`/upload` 501 `source_files_unavailable`；源码文件与版本历史由 `spider_source::SpiderSource` 承载（TV `SpiderSource`：严格 UTF-8、保留 BOM 与 CRLF、2 MiB 上限、SHA-256 base64 版本号、`<history_root>/<md5(规范路径)>/<43 位 id>.bak` 快照最多 8 个、保存前校验文件未变、只读/版本非法/缺失/损坏/改动分类错误），`POST /file`（`path` 规范化后须在根目录内且为 `.js` 文件，返回 `{name, path, text, version, writable}`）、`POST /save`（`version`/`text`，返回 `{version}`）、`POST /checkpoint`（返回 `{versions}`）、`GET /versions`（返回 `{versions}`）、`POST /version`（`id`，返回 `{id, text}`）、`POST /restore`（`path`/`version`/`id`，返回快照）均按 TV 校验空闲状态、错误码 400/403/409/500 与释放实例；插件源码读取与 JS 执行由宿主 `SpiderHost` 注入（app 用 `JsSpider::spawn`/`invoke`/`cancel_token`，`/play` 经 `spider_tx` 通道在 `poll` 起播）；响应 `Cache-Control: no-store`。
- `url::convert`（TV `UrlUtil.convert`）：`assets://` → `{server}/...`、`proxy://` → `{server}proxy?...`、`file://` → `{server}file/...`（路径百分号编码）；其它协议或服务未启动时原样返回。宿主接入点：普通站点 `api`/`ext`、JS 插件下载地址与 `init`/`url`（缓存键仍用原地址）、解析服务 `parse.url`、直播源地址/源内 `url`/EPG 地址、封面与台标。

## 差异与后续

1. 监听 `0.0.0.0`，与 TV 的局域网地址一致；没有鉴权，依赖局域网边界。
2. 请求体仍要求 `Content-Length`，未实现分块请求体；`/upload` 受 8 MiB 正文上限约束（TV 的分块上传 `/upload/start|chunk|finish` 已另列实现）。
3. `/file` 请求的错误码比 TV 统一 500 更精确（400/403/404/405/409/416）；目录列表与 `Local.java` 字段一致。
4. Nano 的 `/media`、`/action`、`/screenshot`、`/device`、`/tvbus` 未移植（`/parse`、`/spider-api` 与分块上传已实现；`/media`、`/action` 在 `pholix-remote` 提供）；静态资源只有内嵌 `js/lib`，不含 TV 的 Web 管理页。`/spider-api` 只支持 JS 插件：Python/Java/JAR 运行时与源码上传（`/format`、`/spiders`、`/upload`）未移植；`/files` 只列目录与 `.js` 文件，`/file` 只接受 `.js` 文件。
5. `/download` 只做单连接 + Range 续传，没有 TV `Download` 的失败自动重试与多连接；暂停/取消在下一个数据块到达时生效（阻塞读不能立即打断）。
