# pholix-playback 移植说明

## 来源

| TV 文件 | Rust | 状态 |
| --- | --- | --- |
| `bean/SkipSegment.java` | `skip::Segment::from_model` | 完成 |
| `playback/vod/VodSkipPolicy.java` | `skip::{active, active_for, is_enabled, is_auto_skip, start_position, start_position_with_result, resume_position, fixed_ending}` | 完成 |
| `player/PlayerManager.java`（`canSetOpening`/`canSetEnding`） | `skip::{can_set_opening, can_set_ending}` | 完成 |
| `Constant.java`（`getOpEdLimit`） | `skip::op_ed_limit` | 完成 |
| `ui/activity/VideoActivity.java`（`onOpening`/`onEnding`/`on*Reset`） | app `mark_opening`/`mark_ending`/`reset_opening`/`reset_ending` | 完成（播放页按钮 + `O`/`I` 键） |
| `playback/vod/VodPlayRequest.java` | `request::Request`、`request::YouTubeQuality` | 完成（画质选择是请求身份的一部分） |
| `playback/vod/VodPlaybackState.java` | `state::State` | 平台无关子集；媒体句柄与系统媒体会话留在平台层 |
| `playback/vod/VodPlaybackMedia.java` | `metadata::MediaMetadata` | 完成（字段推导；系统通知/锁屏未接） |
| `playback/vod/VodPreloader.java` | `preload::{Preloader, next_episode, next_episode_at}` | 完成；app 已接「15 秒后解析/预解码下一集」与命中接管 |
| `playback/vod/VodFallbackPolicy.java` | `fallback::FallbackState` | 决策部分；app 已接线路回退与跨站同名片源自动换源（见下） |
| `playback/vod/VerificationRetryPolicy.java` | `fallback::VerificationRetry` | 完成 |
| `playback/vod/VodHistoryPolicy.java` | `history` | 完成（纯策略；落库/线程在 app） |
| `player/effect/video/VideoEffectPreset.java` | `effect::{PRESET_*, clamp_preset}` | 完成 |
| `player/effect/video/VideoEffectProfile.java` | `effect::{VideoEffectProfile, VideoAdjustment}` | 完成（纯参数；Media3 `VideoAdjustment` 换成同字段结构） |
| `utils/SourceUrl.java` | `SourceUrl` | 完成（不含 `TorrentUrl.fromLegacy`） |
| `utils/TorrentUrl.java` | `TorrentUrl` | 完成（不含旧版路径嗅探） |
| `newpipe/.../sabr/{SabrSession,UmpReader,PoTokenState}.java` + `proto/youtube/video/sabr.proto` | `sabr::{SabrSession, Response, Segment, SabrError, CancelToken, ...}` | 完成（纯协议；未录制） |
| `player/effect/audio/AudioEffectPreset.java` | `audio_effect::{PRESET_*, clamp_preset}` | 完成 |
| `player/effect/audio/AudioEffectBands.java` | `audio_effect::Bands` | 完成（`empty`/`standard`/`clamp`/`snap_to_step`） |
| `player/effect/audio/AudioPresetLevels.java` | `audio_effect::{preset_levels, gain_for}` | 完成（13 个预设与 10 段标准频段逐值对齐） |
| `setting/AudioSetting.java`（`getDialogueLevel`/`getAppliedLevels`/`getEffectivePreamp`） | `audio_effect::{dialogue_level, applied_levels, effective_preamp, center_gain_available}` | 完成（纯计算；通道模式 `AudioChannelMode` 与 `AudioEffectConfig.from` 组装留给平台层） |

## 行为清单

1. 类型只认 `opening` / `middle` / `ending`；`start` 缺失或为负即无效。
2. 有 `end` 时必须 `end > start`；无 `end` 时只有 `ending` 且 `start > 0` 有效（到片尾）。
3. `contains` 为 `[start, end)`；无 `end` 时一直到达片尾。
4. `resume_position` 复刻「片头从 0 开始且覆盖续播点则跳到片头末尾」。
5. 播放页每 0.5s 检查命中区间，seek 到区间终点；`ending` 无终点时 seek 到总时长，交给片尾自动下一集。
6. 手写片头/片尾：当前位置 ≤ 限制（<15 分钟视频 3 分钟、<30 分钟 6 分钟、其余 10 分钟）才能设为片头；距片尾 ≤ 限制才能设为片尾（存剩余时长）。复位写 `AUTO_SKIP`（`-1`）；手写片尾在播放中按「总时长 − 片尾」合成区间跳到片尾；单集循环从手写片头（>0）重播。

## 画面特效

1. 预设编号 0..13（`OFF`..`CUSTOM`），`clamp_preset` 夹到该区间；越界或 `OFF`/`CUSTOM` 返回中性参数（饱和度/对比度/伽马 1，其余 0，阈值 0.03）。
2. 12 个预设的九项参数逐字复刻 TV `VideoEffectProfile.of`；`basic` 固定伽马 1、色相 0、色温 0，`style` 走 `custom`。
3. 色温正负决定红/蓝增益：`temperature >= 0` 时红增益 `1 + t*0.0015`、蓝增益 `1 - t*0.0012`；负值时红增益 `1 + t*0.0012`、蓝增益 `1 - t*0.0015`。
4. `to_adjustment` 输出与 Media3 `VideoAdjustment` 同字段的 `VideoAdjustment`（含红/蓝增益）；Rune `Player` 暂无画面调整接口，是否应用留给平台层。
5. rust-anything：该 unit 为 `ready`，但 `record` 需要主机 JVM（本机 `java`/`javac` 缺失）且 TV 侧引用 Android Media3，未录制；按 `AGENTS.md` §6.2 以 Rust characterization 测试交付。

## 回退策略

1. `next_line` 从当前线路之后取第一条有剧集的线路，并互斥选中；没有选中线路时下标按 0 计算（TV `getFlagPosition`）。
2. 标准 TV 只跳过缺 NewPipe 的空线路；Rust 版本跳过所有空线路，属于有意差异。
3. `set_search`/`set_search_items`：过滤当前片、失败片；自动回退要求片名完全相等，手动回退只要求包含关键字。
4. `take_next_source` 取走首个源、关闭「自动选首源」并把当前片记入失败集合。
5. `VerificationRetry` 对同一站点+剧集只放行一次，切换后重新放行。

## 历史策略

1. 未解析地址按剧集名忽略大小写匹配；两端都解析后要求线路 flag 相同且 `SourceUrl::same`。
2. `update_episode` 不匹配时把 `position/duration` 置 `-1`，再写入新剧集名/地址/线路。
3. `apply_progress` 只接受 `position >= 0 && duration > 0`；保存门禁同样要求该条件。
4. `can_schedule_save` 是距上次保存超过 5 秒；调度在 app 的 2 秒节流里。
5. 续播要求同一集或同源地址，且进度为正、时长有效；`resume_ms` 直接返回毫秒。`position/duration/opening/ending` 与 TV `History` 一致按毫秒存储，应用层保存时先读旧记录，保留 `opening/ending/speed/scale/cid`。
6. 历史级倍速/画面比例（TV `initialPlaybackSpeed`/`getScale`/`setSpeed`/`setScale`）：`speed` 有效（0.25–4）才覆盖全局默认，`scale` 0–2 才覆盖全局默认；播放页改值写回当前历史，无痕模式只改内存。
7. 选集倒序/倒序播放（TV `History.revSort`/`revPlay`）：详情加载时按历史反转剧集；倒序播放时 `step_episode`/`play_next_episode`/预取方向取反。
8. 同名历史合并（TV `History.merge`/`findByName`）：`merge_same_name` 只匹配不同键、双方时长有效且差值 ≤10 分钟的同名记录，目标未设置片头/片尾时继承首个命中的值，并返回需删除的旧键；app 在保存历史前调用。

## 跳过开关

- `skip::is_auto_skip` 认同 `TIME_UNSET`（`i64::MIN`）与 `AUTO_SKIP`（`-1`）；`active_for` 只在自动模式下启用片头/片尾，片中恒启用。
- `start_position` 在自动模式下取站点片头，手写值（含 `0`）优先；app 在 `start_player` 缓存历史值，新记录写 `TIME_UNSET`。
- 手写片头/片尾由播放页按钮（`O`/`I` 设当前值，复位按钮写 `AUTO_SKIP`）写入历史；`fixed_ending` 把正数片尾换算成到片尾的区间，`0`/自动值不生效。

## 预取

1. 点播起播后开始计时；播放中累计满 15 秒触发一次，暂停期间不计，换集/离开播放页/切直播清零。
2. 下一集按详情页的光标计算（不移动光标），越界夹到首/末集；与当前集同地址、已选中地址、来源选择/种子地址不预取。
3. 设置页「预取下一集」默认关；关闭时只清计时，不建播放器。
4. type 4 站点先走 `catalog::player`，`parse=1`、`msg`、空地址或线路不匹配的结果直接丢弃；直链直接建播放器并 `Player::preload()` 解码首帧。
5. 换集时缓存须同时匹配线路名与剧集地址；播放器已进入 `Failed` 时丢弃缓存并走正常请求，避免把失败状态带进新一集。

## 自动换源（app）

- 播放器 `Failed` 且当前详情还有下一条线路时，只切线路；全部线路都失败才开始跨站搜索。
- 搜索范围限定 `searchable != Some(0)` 且 `changeable != Some(0)` 的站点，候选要求片名与当前片名完全一致。
- 候选按站点顺序逐条拉详情；新详情优先按失败前的剧集名精确匹配，其次包含匹配，最后取第一条非空线路的第一集。
- 已尝试的 `站点键 + 影片 id` 记入集合，避免同一候选重复请求；用户手动选集/换线路会取消在途搜索或详情请求。
- 换源会接续播放位置：失败前位置 ≥3 秒才续播，并在新源总时长前 5 秒封顶，避免一开播就触发片尾；位置经 `result_position_ms` 交给统一起播逻辑，与新源历史/片头跳过取较大值。

## SABR（YouTube）

1. UMP 分帧：type/size 使用变长整数（首字节高 1 的个数决定后续 0..4 字节）；控制部分 >256 KiB、总响应 >64 MiB 或负数大小报 `Invalid UMP part size`；MEDIA(21) 先读 1 字节 part id 再读 `size-1` 字节，其它部分读完整 payload 交给控制消息。
2. 控制消息：20 `MediaHeader`（必填 id 在 0..255，video_id 不匹配或重复 id 报错）、22 `MediaEnd`（payload 恰好 1 字节且对应 part 非空；itag 取 `itag` 否则 `format.itag`；只保留 audio/video itag；非初始化时 `sequence >= 1`；`compression == 0` 且带 `length` 时必须等于实际字节数）、35 `NextRequest`、43 `Redirect`、44/46 播放错误、58 `Protection`；未知类型忽略。`Protection == 3` 时立即停止读取。
3. 请求构造：`Playback` 固定带 `position_ms`/`preferred_height`/`state=1`/`speed=1`/`audio_budget=1`/`video_budget=1`，`initialized` 时再加 `width`/`height` 与 `selected`（audio、video）；`Request` 带 `config`、audio/video `Format`（`last_modified`、非空 `xtags`）与 `Context`（`Client` id/version、PoToken、continuation）。protobuf 按字段号升序编码，解码按 proto2 校验必填字段并跳过未知字段。
4. PoToken：有 provider 时初始铸造一次；provider 失败、空 token 或超过 4096 字节都视为无 token；铸造次数达 3 次后耗尽；`Protection >= 2` 且未耗尽时清空缓存并安排重新铸造；返回给调用方的是副本。
5. 验证状态机：`Protection == 2` 且未安排铸造时，无节目的响应累计 pending（3 次后 `request`/`read` 报等待验证）；`Protection == 3` 置为必须验证，无节目响应时立即报需要验证；有节目响应时先返回，`advance` 在非 pending 或有节目时清零 pending 并保存 continuation。
6. 取消：`CancelToken` 替代 TV 的线程中断检查，在请求前、铸造前后检查并返回 `SABR request cancelled`。
7. rust-anything：该 unit 为 `ready`，但 TV 侧 NewPipe 整树依赖 Android/Protobuf 生成代码，按 `AGENTS.md` §6.2 不录制；以 9 个 Rust characterization 测试替代。

## 音频音效

1. 预设编号 0..13（`OFF`..`CUSTOM`），`clamp_preset` 夹到该区间；`Bands` 复刻频段范围与中心频率，`is_empty` 为无频段或 `min >= max`，`snap_to_step` 在 `step_size <= 0` 时只夹取。
2. `preset_levels` 按 `AudioPresetLevels.of` 生成 13 个预设的电平（中心频率 `/1000` 取 Hz，按 TV 各频段阈值查表后夹到 `Bands` 范围）；`gain_for` 暴露同一查表。
3. `dialogue_level` 复刻 `AudioSetting.getDialogueLevel`：增强值夹到 0..100，`<=0` Hz 或 0 返回 0，`<180` Hz 线性 -180..0，`<500` Hz 线性 -80..0，其余按 `max(0, 1 - |log2(hz/2500)|/2) * 650` 计算。
4. `applied_levels` 复刻 `getAppliedLevels`：关闭时以 OFF 为零底，开启时按预设或自定义电平（自定义长度不符时退回 OFF），再叠加对话增强并用 Java `Math.round`（`floor(x + 0.5)`）夹回频段范围。
5. `effective_preamp` 把预放夹到 -1200..0 后减去频段最大正增益；`center_gain_available` 仅 6/8 声道为真。
6. rust-anything 未录制原因同 §6.2（TV 侧依赖 Android Media3 与 `AudioSetting` 静态偏好）；以 2 个 Rust characterization 测试替代。

## 未移植

- SABR/YouTube 播放引擎：`YouTubeQuality` 已随请求保存并在 videoId 不匹配时回退 SABR；`pholix-playback::sabr` 已移植 SABR 协议（UMP 分帧、请求构造、PoToken 与验证状态机），但宿主仍没有 YouTube 提取（Innertube/NewPipe）与 SABR 解复用器。
- 音频音效应用：`pholix-playback::audio_effect` 已移植预设/频段/对话增强/预放参数计算；Rune `Player` 暂无均衡器/响度/声道模式接口，`AudioChannelMode` 与 `AudioEffectConfig.from` 组装留给平台层。
- 系统媒体会话、通知栏、锁屏、耳机按键与封面缓存：Rune `Player` 无 `MediaSession`/`MediaMetadata` API，元数据只用于应用标题、投屏与字幕搜索。
- TV 遥控器长按复位与上下键 ±1 秒微调（pholix 用独立「复位」按钮与直接设定当前值代替）。
