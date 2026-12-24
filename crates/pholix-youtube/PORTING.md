# pholix-youtube

YouTube 宿主侧：SABR HTTP 传输与 fMP4 分段拼接。协议状态机在 `pholix-playback::sabr`。

## API / 测试映射

| TV（Java） | 本仓（Rust） | 测试 |
| --- | --- | --- |
| `runtime/.../newpipe/SabrConnection.parseEndpoint` | `transport::parse_endpoint` | `endpoint_must_be_https_googlevideo_on_443` |
| `SabrConnection.endpoint()`（`rn`/`alr`/`cpn`） | `Transport::request_url` | `request_url_carries_counter_alr_and_cpn` |
| `SabrConnection.request()`（POST、头、状态码、`vnd.yt-ump`） | `Transport::next` | `posts_protobuf_ump_and_returns_decoded_segments`、`http_failure_and_wrong_content_type_are_reported` |
| `SabrConnection.decode`（gzip/brotli + 总量预算） | `decode_segments`/`decode_payload`/`read_all` | `decodes_plain_gzip_and_brotli_segments`、`unknown_compression_and_corrupt_payload_fail` |
| `SabrConnection` 之后的按 itag 归组写盘 | `demux::tracks` | 3 个 demux 测试 |
| TV 的音频轨道解码（平台 MediaCodec） | `audio::decode_audio`（symphonia `aac`+`isomp4`） | 3 个 audio 测试（`assets/media/silence.m4a` 22.05 kHz 单声道、纯视频流报 `NoAudioTrack`、非媒体字节报 `Unsupported`） |

## 有意差异

- 不内建 `SabrSession`：会话由调用方持有并作为参数传入，便于单独测试协议状态机。
- 不写盘、不拼 fMP4 盒：`demux::tracks` 只返回每轨字节流，交给 Rune 媒体后端；
  `initRange` 拼接属于 URL 式 DASH，SABR 的 init 段本身就是 `sequence == 0` 的分段。
- 传输层用 `pholix-net::http::HttpClient`（reqwest blocking）而非 OkHttp；为此新增
  `HttpClient::execute_bytes` 以支持 protobuf 二进制正文。
- `decode_audio` 不收 `itag`：SABR 单轨输出只有一个音轨，itag 不参与解码；声道数取首帧
  `SignalSpec`，因为 YouTube 的 `esds` 常不声明 `channel configuration`。
- 音频解码用纯 Rust `symphonia`（MPL-2.0，与 GPLv3 兼容），因此 wasm32 也可编译；TV 走
  Android `MediaCodec`。
- 错误收敛为 `TransportError`（端点/协议/网络/状态码/内容类型/压缩/超限），
  TV 用 `IOException` 与其子类。

## 未录制（真实端点）

`curl -X POST https://www.youtube.com/youtubei/v1/player` 在本机返回 exit 35
（TLS 连接失败），拿不到真实 `player` 响应与 SABR 端点，因此：
- 传输层只用本地 mock 服务器验证（请求行、头、两次 `rn`、UMP 解码）；
- `clientVersion`、`sabrContextSessions`、`decipher_n` 等常量与 fixture 未录制；
- `rust-anything record/`gate` 未运行（§6.2 条件不满足）。
