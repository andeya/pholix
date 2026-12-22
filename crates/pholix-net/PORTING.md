# PORTING — `catvod/net` → `pholix-net`

## 范围

| TV | Rust | 状态 |
| --- | --- | --- |
| `NetOptions` | `options::RequestOptions` | 方法/头/正文/超时/重定向/Cookie/charset |
| `CacheOptions` | `cache::CacheOptions` | ttl/stale/persist 校验一致 |
| 缓存键 | `cache::cache_key` | `method + url + sorted(headers) + SHA-256(body)` |
| `NetStore` 落盘 | `cache::DiskCache` | 512MB 上限由调用方传入，按文件 mtime 淘汰 |
| `Download` | `download::download` | `.part` + `Range` 续传、大小上限、SHA-256、重试 3 次 |
| `OkHttp` 客户端 | `http::HttpClient` | reqwest blocking + rustls + cookie_store；重定向开/关两个连接池 |
| `OkDns` | `doh::HostResolver` | 精确 > 包含 > 整串正则，未命中走 `doh::DohConfig`（RFC 8484），无 DoH 退回系统 DNS |
| `OkProxySelector` | `http::ClientConfig::proxies` | 按 host 匹配 `ProxyRule`，命中后轮流使用 `urls` 中的代理客户端 |
| `ResponseInterceptor` 配置头 | `http::ClientConfig::headers` | 按 `containOrMatch` 匹配 host，配置头覆盖同名站点头 |

## 行为清单

- 连接超时 10s、读超时 20s，单请求可覆盖；默认 UA 为空，由调用方按站点设置。
- POST 未给 `Content-Type` 时补 `application/json; charset=utf-8`。
- `charset=` 解码优先；未知标签回退 UTF-8（替换非法字节，而非抛错）。
- 非 2xx 不视为传输错误：`HttpResponse` 原样返回，下载器单独判断。
- 缓存键包含正文 SHA-256；空正文不追加哈希。
- 磁盘缓存先用 SHA-256(key) 作文件名，元数据 `{key,time,etag,last_modified}` 单独存 `.json`。
- 下载先在 `.part` 写入，完整校验后 rename；续传请求 `Range: bytes=N-`，206 追加、200 截断重写。
- 代理规则按 `Util.containOrMatch`（包含或正则）匹配 host；含 `*` 的规则排在最后；`127.0.0.1`/`localhost` 始终直连。
- 一条规则的多个 `urls` 每次请求轮询；`socks://` 归一为 `socks5h://`；非法地址/未知 scheme 跳过而不报错。
- 代理认证沿用 URL 内嵌的 `user:pass@`；`ProxyAuthenticator` 的质询式认证未复刻。
- 配置 `headers` 在请求头之后写入，因此与 TV 拦截器一样覆盖站点/调用方提供的同名头；空 `host` 对所有请求生效。

## 有意差异

1. 不复制 OkHttp 的连接池、拦截器与重试语义；请求日志与代理认证器留到平台层。
2. `NetOptions` 的 `buffer`/`ping`/`idle`/`reconnect`/`maxBytes`/`size`/`threads` 及单请求 `proxy` 尚未进入请求模型；解析到这些键会忽略（不是错误），由下载器参数承接大小/线程。配置级代理见上表。
3. HTTP 缓存按 ETag 条件请求、分片并发下载未在 1.3 落地。
4. DoH 自己实现 DNS 报文（A/AAAA），不复用 OkHttp 的 `DnsOverHttps`；`doh.ips` 只作端点域名的 bootstrap，与 TV 一致。`catalog::configure` 从配置的 `hosts`/`doh` 取首条有效 DoH。
5. wasm 目标用同步 `XMLHttpRequest` 提供同一 `http` 模块签名（`ClientConfig`/`Request`/`HttpResponse`/`HttpClient`）：网页主线程没有并发线程，`catalog` 的同步调用点因此无需改协议。浏览器接管 DNS、DoH、代理、重定向与 Cookie 罐，配置里的 `hosts`/`doh`/`proxies` 保留但不生效；`cookies` 返回空、`add_cookie` 返回 `false`、`open_stream` 报不支持。跨域仍受 CORS 约束，`download`/`socket`/`ws` 仅原生目标提供。

## 验证

```sh
cargo test -p pholix-net
cargo clippy -p pholix-net --all-targets -- -D warnings
cargo check -p pholix-net --target wasm32-unknown-unknown
```
