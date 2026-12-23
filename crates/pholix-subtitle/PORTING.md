# pholix-subtitle 移植说明

## 来源

| TV 文件 | Rust | 状态 |
| --- | --- | --- |
| `player/subtitle/SubtitleFileContent.java` | `Format::detect` + `parse`（由 app 的 `fetch_subtitle_bytes` 取内容） | 部分 |
| `utils/SubtitleArchive.java` | `archive::{extract, extract_all}`（zip 条目上限、全量解压并按格式/大小排序、BOM/UTF-8/GBK 解码） | 完成 |
| `utils/SubtitleOffsetUtil.java` | `offset::{shift, shift_tracks, MAX_OFFSET_MS, MAX_AUDIO_TRANSLATION_OFFSET_MS}` | 完成（纯边界判断；播放器偏移 API 留在平台层） |
| media3 `SubtitleParser`（SRT/VTT/ASS/TTML 文本） | `parse_srt` / `parse_vtt` / `parse_ass` / `parse_ttml` / `active` | 完成 |
| `api/SubtitleQuery.java` | `service::Query` | 完成 |
| `api/SubtitleServiceSource.java`（Shooter/迅雷/SubDL/SubtitleDB/Gestdown/Subtis/OpenSubtitles/SubSource/ASSRT） | `service` 的请求构造与响应解析 | 完成（子源鉴权在 app） |
| `api/AssrtMirrorSource.java` | `service::{assrt_mirror_search_requests,parse_assrt_mirror}` | 免密镜像搜索（HTML 正则；无详情/文件列表） |
| `api/SubtitleApi.java` 调度/并发/取消 | App 播放页 `S` 搜索 | 部分（并发搜索 + SubtitleDB 分页；按启用开关过滤站点） |
| `setting/SubtitleServiceSetting.java` | `service::Service::{ALL,ORDERED,label,from_key,token_valid,has_chinese_label}` + `Settings::subtitle_service_*` + 设置页「字幕站点」 | 完成 |
| `utils/TranslationRetryAfter.java` | `translate::retry::{delay_millis, RetryAfter}` | 完成（按 endpoint 记录重试截止；`Retry-After` 支持秒数与 HTTP-date） |
| `player/subtitle/SubtitleTranslationApi.java`（`retryDelayMillis`/`geminiKeyRejected`） | `translate::retry::{retry_delay_millis, gemini_key_rejected}` | 完成（Gemini `RetryInfo.retryDelay`、`API_KEY_INVALID`） |
| `player/subtitle/PublicSubtitleTranslationApi.java`（`isGoogleChallenge`） | `translate::retry::is_google_challenge` | 完成（3xx 且 Location 指向 `www.google.com/sorry/`） |
| `player/subtitle/SubtitleTranslationServices.java`（`isRateLimited`） | `translate::retry::is_rate_limited` | 完成（429、DeepL 456、Google 挑战页） |
| `player/subtitle/AudioTranslationRateLimit.java` | `translate::retry::AudioRateLimit` | 完成（默认 2s/短 3s 重试、30s→300s 指数退避、5 分钟重置） |
| `player/TranslationFailureStreak.java` | `translate::retry::FailureStreak` | 完成（连续 3 次失败触发切换） |

## 行为清单

1. SRT：`hh:mm:ss,mmm --> hh:mm:ss,mmm`，允许逗号/点作为毫秒分隔；多行文本用 `\n` 拼接。
2. VTT：跳过 `WEBVTT` 头；时间戳可省略小时（`mm:ss.mmm`），`-->` 后的设置字段忽略。
3. ASS/SSA：只取 `Dialogue:`，字段前 9 个按逗号切分，第 10 个字段起为文本；去掉 `{...}` 样式块，`\N`/`\n` 转换行、`\h` 转空格。
4. TTML/DFXP：`quick-xml` 读 `<p begin end|dur>`，忽略标签命名空间前缀；`<br/>` 转 `\n`，嵌套 `<span>` 只取文本；时间支持 `hh:mm:ss.mmm`、`mm:ss.mmm`、`1.5s`、`500ms`、`2m`、`1h`（帧表达式暂不支持）。扩展名 `ttml`/`dfxp`/`xml` 归入此格式，ZIP 字幕包排序在 VTT 之后。
4. 丢弃 `end <= start` 或文本为空的条目，结果按开始时间稳定排序。
5. `active(cues, t)` 命中 `[start, end)` 的第一条。
6. 播放器取播放载荷 `subs` 中第一条 http(s) 且扩展名/`format` 可识别的字幕；`V` 切换显示。本地字幕由播放页「本地字幕」调用 Rune `Tx::pick_file` 选择，`decode` 按 BOM/UTF-8/GBK 解码后以 `local:<文件名>` 轨道挂到列表末尾。
6.1 播放页「导出字幕」调用 Rune `Tx::pick_save_file`，把当前 `subtitles` 经 `format_srt` 写成 SRT（序号从 1 起、`hh:mm:ss,mmm`、空文本跳过、负/非有限时间归 0、毫秒四舍五入、条目间空行），成功/失败写状态行与日志。
6.2 外部字体（`ExternalFont`）：设置页「字幕字体」「弹幕字体」分别调用 Rune `Tx::pick_file`（ttf/otf/ttc/otc，上限 32 MiB），经 `Tx::add_font` 注册到 Rune 字体集合并取首个字体族名，字幕/弹幕 `TextStyle` 用 `Family::intern` 指向各自字体族；字体字节复制到 `<data>/fonts/<清洗后的文件名>`（保留扩展名、主名上限 48 字符），文件名写入 `settings.json` 的 `subtitle_font_file`/`danmaku_font_file`，下次启动由 `poll` 读回并重新注册；「恢复默认字体」「恢复默认弹幕字体」清空设置并解除对应字体族。
7. `service::Query`：从片名尾部 `S01E02` 提取季集（大小写与 `S1 E2`/`S01_E02` 均可），`matches_episode` 对发布名做同样匹配；`with_episode_input` 接受 `S1E2`、`第1季第2集`、单独集号。
8. 字幕站请求与解析全部是纯函数，返回 `Request { method,url,headers,body }` 和 `Page { items,next_offset }`；HTTP 由调用方执行，便于语料测试。
9. 安全边界：只接受 https；下载链接必须与站点同 host、同端口且路径前缀匹配；Shooter 只取 https，SubDL 只收 zip；OpenSubtitles 先取 `file_id` 再解析 `link`。
10. `SubtitleDB` 的 `next_offset = offset + rows`，仅当 `total > offset + rows` 时非 0；404 视为空页。
11. `Gestdown` 要求剧集且片名 ≥3 字符；同名剧集有歧义时返回 `None`，带 `(年份)` 的名字作为二次匹配。
12. 播放页 `S`：按 `player_title` 并发请求 Shooter/迅雷/SubtitleDB/Gestdown/Subtis/ASSRT 镜像；任一成功即按 URL 去重追加字幕轨并切到第一条；状态行显示「在线字幕 +N · C 切换」，SubtitleDB 有下一页时提示 `N`。
13. 选中 zip 字幕（SubDL/SubSource）时下载整包，`archive::extract_all` 解压全部文本轨并按格式（SRT→ASS→VTT→TTML）、同格式大小降序、文件名排序，`__MACOSX/` 与空文本忽略；解压上限 256 项 / 128 MiB。宿主把压缩包轨就地展开成多条本地字幕轨（`local:<url>#<序号>`，`format` 记格式），选中第一条并提示「压缩包字幕 N 条 · C 切换」，单条时提示「已载入字幕 <名字>」；没有可解析条目时保留压缩包轨并提示「压缩包内没有可用字幕」。
14. 文本解码：UTF-8 BOM、UTF-16 LE/BE BOM、合法 UTF-8，其次按 GBK 解码；换行统一为 `\n`。
15. 字幕站启用偏好：设置页「字幕站点」按 `Service::ORDERED` 列出 9 个站点（射手网/伪射手网/迅雷/Gestdown/Subtis/SubtitleDB/OpenSubtitles/SubDL/SubSource，对齐 TV `getOptions` 排序：中文名在前、免密站在前、同类按显示名），逐行切换并落 `settings.json` 的 `subtitle_services`；未单独设置时按 TV 默认（免密站启用，付费站配置有效 token 才启用）；ASSRT/OpenSubtitles/SubSource 的 token 必须是可打印 ASCII（TV `isTokenValid`），SubDL 只需非空。搜索前按启用状态过滤，付费站还需有效 token；全部关闭时返回「请先设置并启用字幕服务。」；ASSRT 无 token 时保留 pholix 的免密镜像搜索。
16. OpenSubtitles 懒解析（TV `resolveOpenSubtitles` 按需换链接）：搜索只拿 `file_id`（`Item.url` 为空），宿主 `sub_from_item` 映射为 `opensubtitles:<file_id>` 占位地址（`open_subtitles_placeholder`/`open_subtitles_file_id`），`track_format` 把占位轨视为 srt；选中该轨时才调 `/download` 换真实链接并取正文，解析出的链接缓存到 `AppState.resolved_subtitles`（同一部影片内切回来不再消耗下载配额，换片/直播时清空）；429 统一报「HTTP 429 请求过于频繁或超出配额」；拉取失败把错误写进状态行（`SubtitlePayload::Failed`）。
17. 字幕翻译服务（TV `SubtitleTranslationSetting`/`SubtitleTranslationApi`/`PublicSubtitleTranslationApi`/`NumberedSubtitleTranslations`）：`translate` 提供 `Service`（DeepL/Gemini/OpenAI/ChatGPT/Claude/DeepSeek/Doubao/Cloudflare/IndexTranslate/MyMemory/Google gtx/Custom）与 `Config`（按 `:fx` 选 DeepL 免费/专业端点、Cloudflare 32 位账号替换占位符、去路径尾斜杠、Gemini `models/` 前缀、默认模型、`validate` 返回 Endpoint/Key/Model）；`request_for`/`request_for_with_previous`/`parse_for` 覆盖公共 MyMemory/Google gtx、DeepL（`DeepL-Auth-Key`、`target_lang` 映射）、Gemini（官方 `/v1/interactions`、`gemini-3.8-flash` 低思考、自定义端点）、Claude（`x-api-key` + `anthropic-version: 2026-10-21`）、OpenAI（官方 Responses、自定义 Chat Completions）、DeepSeek/Doubao/IndexTranslate Responses、Cloudflare chat completions（gemma/qwen 关闭思考）、Custom `/v1/translate` 分段协议；`subtitle_batch_request`/`parse_numbered` 编号批量与 `deep_l_request`/`parse_deep_l` 批量；设置页第 42 行「翻译服务」进入 12 个服务列表页（`Settings.translation_services`，按 TV `isEnabled` 默认：免密钥站开、ChatGPT 关、OpenAI 自定义端点或填写密钥才开、Custom 配置地址才开；状态显示已关闭/未支持账号登录/可用/需配置地址/需配置密钥/需配置模型），左右键或 Enter 在免配置服务上切换开关，Enter 在可配置服务上进入编辑页（服务地址、密钥、模型，按 `has_key`/`has_model` 裁剪并 trim）；播放页「翻译字幕」按 `Settings::translation_configs()` 顺序尝试（已配置的 AI 服务优先，其次 Google gtx、Index Translate、MyMemory），每个服务按能力批量：`uses_numbered_batches`/`batch_size` 决定 DeepL/Custom 16 条一批（DeepL `deep_l_batch_request` 在正文超 128 KiB 时折半缩批，单条超限报错）、Gemini 与官方 OpenAI 编号批量 8 条（`subtitle_batch_request` + `parse_for` + `parse_numbered`）、Custom 16 条一批（`parse_custom`）、其余逐条；空文本不发送且保留时间轴，重复文本只翻译一次（去空白后按首次出现顺序去重，译文填回所有相同条目）；翻译任务带取消标志与进度（已完成/总数）：状态行实时显示「正在翻译字幕…（n/总数）」，重复点击不重复发起，切换字幕/离开播放页/应用译文时取消任务并丢弃未完成结果；整批失败换下一个服务，没有可用服务时提示先配置；编辑页「测试连接」按钮用例句（目标语言 `en` 用中文句，否则英文句）调用 `request_for`/`parse_for`，配置不完整先报缺失字段，429 报限流，结果写回编辑页；列表页按 `Settings.translation_priority`（TV 服务名列表）排序并显示，可手动调整（「上移」/「下移」按钮或 Shift+↑/↓，`move_translation_service` 记录完整顺序，光标跟随服务），新增「自动排序」按钮：对全部可用服务并发测速（原生线程；Web 端同步逐个探测并以 `performance.now()` 计时，失败不计时），完成后按耗时升序置前（`apply_translation_probe_order`）并保存；翻译结果按「服务配置（服务名/地址/模型/密钥）+ 目标语言 + 原文时间轴与文本」的 SHA-256 键缓存（内存最近 8 条；原生另落 `<data>/translation-cache/<key>.json`，单文件 ≤4 MiB、最多 32 个按修改时间淘汰；Web 仅内存），命中直接复用译文并提示「已翻译字幕（语言，缓存）」；模型列表见第 18 条；ChatGPT 账号登录协议见第 19 条，设置页账号页、本地回调登录与凭据落盘（`<data>/chatgpt-account.json`，Web 用 localStorage）已接入；播放页「翻译字幕」在 ChatGPT 已启用且已登录时按优先级插入 ChatGPT 后端（访问令牌剩余不足 1 分钟先刷新，刷新失效/缺套餐权限更新账号状态并回写，401 作废令牌），逐条流式翻译并复用翻译缓存（键按客户端 ID 区分）。
18. 翻译模型列表（TV `TranslationModelSource`）：`translate::models` 提供 `models_url`（https 443、密钥与官方 host 校验；OpenAI/DeepSeek/Doubao/IndexTranslate `…/models`、Gemini `…/models?pageSize=100`、Claude `…/models?limit=100`、Cloudflare `…/ai/models/search?format=openrouter&task=Text+Generation&hide_experimental=true&per_page=100`）、`models_request`（`Authorization: Bearer` / `x-goog-api-key` / `x-api-key` + `anthropic-version`、IndexTranslate 无鉴权）、`parse_models_page`（Gemini `models[]` 去 `models/` 前缀、其余 `data[]`、Cloudflare `result`/`result_info`；按服务过滤文本模型与专用模型词、去重、下一页游标 `nextPageToken` / `has_more`+`last_id` / Cloudflare `page`）；宿主 `fetch_translation_models` 负责分页循环（最多 6 页、正文 ≤512 KiB，任一页失败即视为失败），`models::fingerprint`（服务名/地址/密钥的 SHA-256）与 `models::is_fresh` 提供缓存键与有效期（成功 24h、失败 15min 重试，对齐 TV `TranslationModelCatalog`）；打开带模型字段的翻译服务编辑页时先展示缓存的模型列表，过期时后台拉取并在页内显示「可选模型」可点选行（点击填入模型输入框），同一指纹已在拉取时复用；结果按指纹记入内存缓存（最近 16 条），原生端另落 `<data>/translation-models.json`（每服务只保留最近一次成功的来源，指纹不一致时不采用），失败保留旧列表并记失败；Web 仅内存。

19. ChatGPT 账号登录协议（TV `ChatGptSignIn`/`ChatGptIdentity`/`ChatGptAccount`）：`translate::chatgpt` 提供 `challenge`（PKCE S256）、`authorize_url`（`/api/accounts/authorize`，动态客户端 `dynamic_agent_client` 带 `agent_name_hint`、重连带 `prompt=consent`，scope 含 `resource.invoke` 与 `chatgpt.tokens.use.direct`）、`parse_callback`（解析本地回调请求行：非回调/`state` 不符忽略，`error` 为拒绝，缺码/客户端冲突/空 `client_id` 参数/`dynamic_agent_client` 为非法）、`code_form`/`refresh_form`/`revoke_form`/`token_form`/`oauth_url`/`jwks_url`、`parse_token_response`（`scope` 无套餐权限返回 `PermissionMissing`，`token_type` 非 Bearer、`expires_in` 不在 1..=86400 或字段缺失报非法凭据）、`oauth_error_code` 与 `is_invalid_refresh`（6 个刷新失效码）、`verify_id_token`（RS256 + JWKS `kid`/`kty=RSA`/`use=sig` 验签，校验 `iss`/`aud`/`azp`/`nonce`/`exp`/`iat`/`nbf`/`sub`，邮箱为空回退 `name`）；账号翻译（TV `ChatGptSubtitleTranslation`）提供 `models_request`（`GET /models` + Bearer）、`translate_request`（`POST /responses`，`store=false`、`stream=true`、`Accept: text/event-stream`、指令取当前目标语言）、`parse_models`（首个 `visibility == "list"` 的非空 `slug`）、`parse_stream`（SSE `data:` 多行事件累加 `response.output_text.delta`，`response.completed` 返回全文，失败/不完整/非法/超长与额度、限流、套餐错误映射）、`error_for`（先看 `error.code` 再看 HTTP 401/403/429）；账号状态（TV `ChatGptAccount.State`/`Registration`/`Profile`）由 `AccountState` 承载：`from_json`/`to_json` 读写 `hostId`/`activeId`/`registrations`（空值省略、保持插入顺序），`profiles` 按 TV 规则生成显示名（空邮箱显示 ChatGPT，同邮箱重复追加客户端 ID 末 8 位），`begin`/`complete_sign_in`/`active_token`/`refreshed`/`sign_in_required`/`expire_access_token`/`sign_out` 复刻激活账号、同意页、换号拒绝、刷新失效与退出登录的状态迁移；9 个 crate 测试（含 RFC 7636 向量与自签 JWT）。

20. 翻译限流与重试延迟（TV `TranslationRetryAfter`/`SubtitleTranslationServices`/`SubtitleTranslationApi`/`PublicSubtitleTranslationApi`）：`translate::retry::delay_millis` 解析 `Retry-After`（数字秒按毫秒饱和换算并钳到 -1；HTTP-date 支持 RFC 1123/RFC 850/asctime，按当前墙钟算剩余毫秒不小于 0）；`retry_delay_millis` 仅对 Gemini 解析 `error.details[].retryDelay`（`PT` 时长，支持 H/M/S 与小数秒、向上取整毫秒、多值取最大，负值/非法返回 -1，只读正文前 16 KiB）；`gemini_key_rejected` 识别 400 `API_KEY_INVALID`；`is_google_challenge` 识别 3xx 且 Location 解析到 `www.google.com/sorry/`；`is_rate_limited` 覆盖 429、DeepL 456 与 Google 挑战页；`RetryAfter` 内存表按 endpoint 记录/合并/过期清理截止时间；app 翻译请求改读响应头与状态，命中限流分类统一报限流错误。

21. 音轨翻译限流与失败计数（TV `AudioTranslationRateLimit`/`TranslationFailureStreak`）：`translate::retry::AudioRateLimit` 按 scope 记录限流截止（负延迟按默认 2 秒，`SHORT_AUDIO_RETRY_MS=3s`，同 scope 取较晚截止、过期清理），`defer_recovery` 以 30 秒起步、每次翻倍至 300 秒并在上次恢复满 5 分钟后重置，返回 `max(恢复等待, 剩余限流)`；`can_recover` 要求恢复窗口已到且无剩余限流；`FailureStreak` 复刻 3 次连续失败上限与 `will_reach_limit`。

## 字幕偏移

- `offset::shift` 在上一偏移上累加增量，溢出或超出 `[-300000, 300000]` ms 返回 `None`；`shift_tracks` 按主/副开关同时更新，任一轨道越界整体失败（TV `SubtitleOffsetUtil.shift`）。
- 播放页 `Z`/`X` 的字幕延迟沿用秒单位，上限改为 `MAX_OFFSET_MS`（±300s）；音轨翻译偏移上限 `MAX_AUDIO_TRANSLATION_OFFSET_MS`（5s）留给音轨翻译接入时使用。

## 未移植

- ASSRT API 已实现 `assrt_search_requests`/`assrt_detail_requests`/`parse_assrt_search` 与 app 的分页、详情与下载；免密镜像搜索仍用 HTML 正则，站点改版会失效。
- 字幕站排序按固定中文显示名拼音序与英文 ASCII 序，不用 Android `Collator`，英文系统语言下不随 TV 变成纯英文名排序；OpenSubtitles 只用 API Key（TV 亦无登录 JWT 刷新流程），不做跨进程配额持久化。
- TV 在字幕搜索对话框里把 zip 条目替换为可选列表；pholix 改为就地展开成多条字幕轨（`C` 切换）。
- ChatGPT 凭据以明文存 `<data>/chatgpt-account.json` 而非 Android Keystore（协议/校验/账号状态/流式解析/播放页接入见第 19 条与第 17 条）、在飞 HTTP 请求级取消与直播翻译时间预算（`TranslationCancellation` 的 call cancel/deadline）、AI 语音转写（`Speech*`/`GeminiAudioTranscription` 等）、OCR（`BitmapSubtitleOcr`）；请求/解析、模型列表与目录缓存、连通测试、优先级与手动排序、翻译缓存、去重与进度、配置 UI 见第 17、18 条。
- 导出字幕（`SubtitleExport`）对齐：TV 把原始字幕文件复制到 Downloads/MediaStore；pholix 把当前已解析的 `Cue` 列表经 `format_srt` 重新序列化为 SRT，通过 Rune 保存对话框（`Tx::pick_save_file`）写出，默认文件名为片名（去路径/保留字符）+ `.srt`；Android 等无路径对话框平台会提示无法打开保存对话框。
- 播放器内嵌字幕轨（非文本文件）依赖 Rune 媒体后端，尚无接口。
