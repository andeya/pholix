# 实施进度

> 状态变更即更新本文件；证据写命令与产物路径，不写“应该可以”。
> 当前阶段：M3 阻塞项 + M4 插件生态并行。M0–M2 已完成，0.11 桌面 GPU 受本机 macOS 12 阻塞。

## 执行规则（2026-12-21 用户确认）

- 仅当次变更涉及**多平台兼容或打包**时，提交前跑全平台编译验证（`cargo rune-pkg all --dry-run` + 目标平台构建）。
- 其余改动只跑最小验证：`cargo fmt --check`、`cargo clippy -p <crate> --all-targets -- -D warnings`、相关测试；不跑全 workspace/全平台。
- 提交粒度可放大：一个内聚行为一个提交，不再拆成多行小提交。

## rust-anything 审查（2026-12-22）

| 检查 | 结果 |
| --- | --- |
| `rust-anything analyze /path/to/TV --whole-app --json` | 15 包、756 文件、96,767 行、48 unit（22 ready / 26 caution / 2 parse error） |
| `rust-anything map /path/to/TV` | **0 of 48 units have a Rust port**：仓库没有 `bridge` 生成的 `.rust-anything/` 录制 |
| `rust-anything gate crates/units/json --json` | `not_bridged`（没有 `rust-anything.json`） |
| 已完成模块 | 均为手写移植 + Rust 测试；`PORTING.md` 记录来源与差异，但没有逐例回放证据 |

结论：rust-anything 的 `diff`/`fuzz`/`gate` 目前**不能**为已完成项背书；本文件的“完成”指功能与 Rust 测试完成，不等于 rust-anything gate 通过。后续只有满足 `AGENTS.md` §6.2 的 unit 才建 bridge 并提交录制，其余继续以行为清单 + characterization 测试交付。

已知未闭合：`crates/units/json` 的 `record` 因 Android/Gson 依赖阻塞；wasm 产物 21 MB 超 12 MB 预算；`pholix-subtitle` 9 站解析已就绪，播放页实际接 Shooter/迅雷/SubtitleDB/Gestdown/Subtis/ASSRT 镜像与四个密钥站（SubDL/OpenSubtitles/SubSource/ASSRT）。

## M0 任务表

| # | 任务 | 状态 | 证据 / 备注 |
| --- | --- | --- | --- |
| 0.1 | 根包 + workspace 29 成员 | 完成 | `cargo metadata`；`scripts/arch-check.sh` → `ok (29 crates)` |
| 0.2 | 四入口（桌面 / wasm / Android / iOS） | 完成 | `src/lib.rs`；`cargo build` 通过 |
| 0.3 | `rune.toml` 六平台 + `all` | 完成 | `cargo-rune-pkg all --dry-run` |
| 0.4 | golden 像素回归 | 完成 | `cargo-rune-pkg verify` → `home: 2250 KiB` |
| 0.5 | 媒体自检页（`--scene media`） | 完成 | `cargo test -p pholix-app` 2 passed；`/tmp/pholix-media.png` 960×600；CPU 首帧提示 `degraded GPU-only feature NativeSurface` |
| 0.6 | Android manifest（leanback / 纯 Rust） | 完成 | `dist/android/pholix-app-arm64-v8a.apk` 24 MB；`aapt2 dump xmltree`：`dev.rune.RuneActivity` + `LEANBACK_LAUNCHER` |
| 0.7 | Android arm64 release APK | 完成 | `dist/android/pholix-app-arm64-v8a.apk` |
| 0.8 | Android x86_64 APK + 模拟器出画 | 完成 | `dist/android/pholix-app-x86_64.apk`；`Pixel` 模拟器安装启动，OCR 识别到 “Pholix / 基础骨架已就绪”，截图 `docs/evidence/android-home.png` |
| 0.9 | wasm 构建 + 浏览器首帧 | 完成 | `dist/web/`（`pholix_bg.wasm` 19 MB）；Chrome 150 加载后 OCR 识别 “Pholix / 基础骨架已就绪”，无 console/error；截图 `docs/evidence/web-home.png` |
| 0.10 | iOS 构建 + 模拟器出画 | 完成 | 纯 Rust `--bin` + Rune `scripts/ios-app` 打包（无 Swift）；iOS 16.2 x86_64 模拟器 OCR 识别 “Pholix / 基础骨架已就绪”；截图 `docs/evidence/ios-home.png` |
| 0.11 | 桌面 GPU 媒体出画 | 阻塞 | Apple 目标已加 `metal-backend`；iOS 16 模拟器出画。本机 macOS 12 < Rune Metal 要求的 13，`RUNE_CPU_FIRST=off` 报 `needs macOS 13`，CPU 模式无 `NativeSurface` 像素；待 macOS 13+ 机器复测，golden 仍只收 `home` |

## M0 退出标准对照

- [x] 七平台空壳可打包：配置与入口齐备（Android arm64 实测；其余按目标构建逐项补证据）。
- [x] RuneEngine 在 Android/iOS/桌面/Web 各出画一次：Android 模拟器、桌面 golden、Web 浏览器、iOS 模拟器均出画。

## 下一项

1. ~~Android 模拟器安装、启动、截图~~（已完成，见 0.8）。
2. ~~wasm 构建与浏览器首帧~~（已完成，见 0.9；19 MB 超过 12 MB 预算，记入风险）。
3. ~~iOS 纯 Rust 出画~~（已完成，见 0.10；`packaging/ios/AnderView.swift` 已删除，`Info.plist` 补 `UIApplicationSceneManifest`/`RuneIosSceneDelegate`）。
4. ~~桌面 GPU 媒体出画~~：`metal-backend` 已加；本机 macOS 12 不支持 Rune Metal，0.11 记阻塞，换 macOS 13+ 机器再验证 `--scene media`。
5. M0 收口后进入 M1：`pholix-core::model`（bean 7,440 行，A 档）+ `pholix-net` + `pholix-store` + 第一个 `crates/units/<unit>/`。

## M1 任务表

| # | 任务 | 状态 | 证据 / 备注 |
| --- | --- | --- | --- |
| 1.1 | `pholix-core::model`（bean JSON 契约） | 完成 | 19 个类型；`cargo test -p pholix-core` 5 passed；映射与差异见 `crates/pholix-core/PORTING.md` |
| 1.2 | `pholix-core::config`（点播配置解析） | 完成 | `parse_json`/`parse`：msg、depot、sites 去重与 jar 回填、超级解析、选中规则、保存开关同步；`headers`/`proxy`/`rules`/`doh` 改为强类型；`Rule::compile` 预编译 host/正则/排除；7 个原有测试 + 3 个新测试 |
| 1.3 | `pholix-net`（请求/缓存/下载） | 完成 | reqwest blocking + rustls + cookie_store；DiskCache 512MB LRU；`.part` 续传 + SHA-256；`hosts` 匹配 + DoH（A/AAAA、bootstrap IP）；见 `crates/pholix-net/PORTING.md` |
| 1.3a | 配置级代理 | 完成 | `ClientConfig.proxies: Vec<ProxyRule>`；按 `containOrMatch` 选 host、通配规则最后、本地地址直连、多 `urls` 轮询、`socks://`→`socks5h://`、非法项跳过；`catalog::configure` 接入 `VodConfig.proxy`；本地 HTTP 代理端到端测试与 1.3 节原有测试共 28 passed |
| 1.3b | 配置级请求头 | 完成 | `ClientConfig.headers: Vec<HeaderRule>`；`containOrMatch` 匹配 host（空 host 全局）、配置头后写覆盖同名站点头；`catalog::configure` 接入 `VodConfig.headers`；`pholix-net` 29 passed |
| 1.4 | `pholix-store`（SQLite，对齐 Room v36） | 完成 | 七表逐列复刻、user_version=36、Config/History/Site/Keep/Live/Device/Track 读写；5 个测试；见 `crates/pholix-store/PORTING.md` |
| 1.5 | 第一个 `crates/units/json` | 完成（diff/gate 受阻） | `isObj`/`isArray` 纯 Rust 移植 + 2 测试；rust-anything `record` 因 Android/Gson 依赖无法在主机 JVM 编译，已记入 `crates/units/json/PORTING.md`；根 workspace 接入 `crates/units/*` |

## M2 任务表

| # | 任务 | 状态 | 证据 / 备注 |
| --- | --- | --- | --- |
| 2.1 | `pholix-spider` ABI trait、运行时判定与无插件站点 HTTP 协议 | 完成 | `plain` 构造 home/category/detail/search 请求并解析 `Result`；type 0 XML 结果由 `xml_result` 解析为分类/影片/线路；首页/搜索列表无封面时 `fetch_pic` 批量补抓；10 个测试；wasm check 通过；封面补抓差异见 PORTING |
| 2.2 | `pholix-core::browse`（树/详情/搜索的分页与 id 规则） | 完成 | `browse.rs`：历史/剧集/搜索/直播 id 与 `wrap_index`/`page_bounds`；6 个测试；Media3 构造留在 feature |
| 2.3a | 应用内配置地址 | 完成（桌面/移动，Web 仅远程地址） | 设置页第 14 行「配置地址」打开单行输入页（设置行压缩到 32pt，14 行在 960×600 首屏完整可见；新增 headless `config` 场景），Enter 保存到 `settings.json` 的 `config_url` 并立即重载；`load_config_preferring` 优先级 `PHOLIX_CONFIG` > 设置地址 > `config.json`/沙盒路径；http(s) 当作单候选 Depot 进选择页，本地路径直接读文件解析；留空恢复默认查找；地址栏摘要只显示 host；1 个根测试 + 1 个 settings 测试 |
| 2.3b | 长页面滚动与遥控焦点可见 | 完成 | `pholix_ui::page` 根容器统一 `.scroll(ScrollSpec::default())`，触摸/滚轮可滚；`on_key` 处理后按当前 `Screen` 取选中行键调 `tx.scroll_into_view`，列表/剧集/直播/搜索/设置等页面选中的行始终滚进视口；`crates/pholix-ui` 新增 `page_scrolls_when_content_exceeds_the_viewport`，根包新增 `moving_down_a_long_episode_list_scrolls_the_selection_into_view` |
| 2.3 | `features/home` + `features/browse` 首屏 | 完成 | 启动读 `PHOLIX_CONFIG`/`config.json`；站点→分类、上下/Enter/Esc；3 个根测试；headless CPU 快照与 `packaging/golden/home.png` 已纳入 `verify` |
| 2.4a | `pholix-live` M3U/TXT + 时移；`pholix-core::detail` 线路/剧集 | 完成 | 9 + 2 个测试；映射见 `crates/pholix-live/PORTING.md` |
| 2.4b | `features/{detail,live,list}` 与首页→分类→列表→详情、直播入口 | 完成（无 E2E） | 首页 Enter 拉首页，分类 Enter 拉第一页，列表 Enter 拉详情（导演/主演一行，简介压成单行限 160 字，避免把剧集挤出首屏）；详情页按 `vod_pic` 后台下载封面，支持站点 header 与 `@Headers=`/`@Cookie=`/`@Referer=`/`@User-Agent=` 后缀，限制 8 MiB，PNG/JPEG/WebP 由 Rune 解码，解码完成经 waker 重绘；列表/历史/收藏共用一套串行封面队列（一次一个请求，换页递增 epoch 丢弃过期结果），行内 32×48 缩略图；headless `detail`/`list` 场景截图 `docs/evidence/detail-cover.png`、`docs/evidence/list-covers.png`；`PHOLIX_LIVE` 本地源；`cargo test -p pholix-app` 69 passed |
| 2.4c | 遥控器/触屏 E2E 与 golden | 完成（GPU 窗口受 macOS 12 限制，headless 不受影响） | Pixel x86_64 模拟器：首页→分类→列表→详情→直播；截图 `docs/evidence/android-{home,browse,list,detail,live}.png`；`Runtime::click("site-0")` 走真实 `on_press`+`poll`，断言进入 Browse；设备点击链路截图 `docs/evidence/android-tap-{home,browse,detail,player}.png`（播放器状态 `Playing 1s / 1s`）；旧页面入队的点击由 `apply_tap` 按当前 `Screen` 丢弃；`rune-pkg headless` 产物见 `docs/rune-pkg.md` |
| 2.4e | 封面/台标磁盘缓存 | 完成 | 下载成功后按 `FNV(url + 排序请求头)` 落 `PHOLIX_DATA_DIR/covers/<hash>.img`，只收 PNG/JPEG/GIF/WebP/BMP 且 ≤8 MiB；先写 `.part` 再原子重命名；上限 64 MiB/512 张，每 64 次写入按修改时间淘汰最旧 1/4；命中缓存不再发请求。E2E：本地图床 18767 首轮生成 `4517fda71efd6a26.img`，停服务后同一 `PHOLIX_DATA_DIR` 再跑 headless，`channel-0-cover` 仍为 `[32,116.25,28,28]` 且中心像素 `(197,170,0)`；2 个纯函数测试 |
| 2.4d | 直播频道台标 | 完成（本地图床 E2E） | 直播页每行按 `tvg-logo` 下载 28×28 台标，`SurfaceFit::Fit` 保持比例；复用封面串行队列与 `@Headers=`/`@Referer=`/`@User-Agent=` 后缀，换组递增 epoch 丢弃旧结果；空地址与无图频道不占位；`data:image/*;base64,` 内嵌台标/封面直接解码（上限 8 MiB），无需图床；7 个 live 测试 + 1 个 data URI 测试；headless `docs/evidence/live-logo.png`（HTTP 图床）与 `docs/evidence/live-logo-inline.png`（内嵌图，图标矩形均为 `[32,116.25,28,28]`，像素采样为黄心红边） |

| 2.10 | 设置页与播放偏好持久化 | 完成 | 首页 `G` 打开设置；`pholix-feature-settings`：弹幕/字幕开关、默认倍速（0.25–4x 十档）、重新加载配置、清空历史、清空收藏、无痕播放、预取下一集（默认关）；↑↓ 选择、←→/Enter 切换、行可点击（Android 实测 `docs/evidence/android-settings.png`；旧 15 行截图 `docs/evidence/settings-preload.png` 中预取行在 532pt）；现 25 行：画面比例（适应/拉伸/裁切）、字幕大小（80/100/125/150/175%）、字幕底距（20/32/44/60/76px）、弹幕大小（80/100/125/150%）、弹幕不透明度（40/60/80/100%）、弹幕速度（4/6/8/10/12 秒）、滚动/顶部/底部弹幕开关（默认开，播放页按 `mode` 过滤；固定弹幕按行堆叠，不再全部压在同一 y）、主题；`docs/evidence/settings-scale.png` 中 `setting-15` 位于 `[24,566.25,912,32]`，`setting-16..19` 在 `[600.25]`/`[634.25]`/`[668.25]`/`[702.25]` 需滚动；播放页字幕按百分比缩放（`TextStyle.size`）并抬到底距之上，弹幕字号乘百分比、颜色按不透明度加 alpha；`settings.json` 与数据库同目录（`PHOLIX_SETTINGS` 可覆盖），旧 JSON 缺字段回默认；播放页 `[`/`]`/`V`/`D`/`A` 变更即落盘；16 个 feature 测试 + 80 个根测试 |
| 2.10a | 主题设置 | 完成 | 设置页第 21 行「主题」循环 跟随系统/深色/浅色（`Settings.theme` 0/1/2），全局 `view` 用 `theme_dark` 覆盖系统外观；旧 JSON 缺字段回跟随系统；1 个 settings 断言 + 1 个根测试；headless 双重验证：`theme=2` 配 `--theme dark` 取左上角 `(240,241,244)`，`theme=1` 配 `--theme light` 取 `(18,19,20)`；`setting-20` 位于 `[24,736.25,912,32]`（需滚动） |
| 2.10b | 音量记忆 | 完成 | `Settings.volume`（0–100，默认 100）随偏好落盘；新起播的播放器按上次音量设置，`↑/↓`、竖滑松手与网页遥控 `/remote/volume` 都会写回；取消滑动只恢复本次起始值；1 个根测试 + settings 默认值断言 |
| 2.10c | 遥控页字幕/弹幕/画面开关 | 完成 | `Command::{Subtitle,Danmaku,Scale}` 与 `/remote/subtitle?on=0|1`、`/remote/danmaku?on=0|1`、`/remote/scale?mode=0-2`（非法值 400）；页面底部三个按钮显示当前状态，点击提交后轮询刷新；状态 JSON 增加 `subtitle`/`danmaku`/`scale`；宿主只在值变化时写回偏好；1 个端点测试 + 页面 JS `bun build` 通过 |
| 2.10d | 播放页静音按钮 | 完成 | 开关行新增 `player-mute`，文案随 `clip.muted()` 在「静音/取消静音」间切换，点击直接翻转播放器静音；与 `M` 键同一状态；1 个根测试扩展 + 首屏控件键表 |
| 2.10f | 弹幕速度与同屏上限 | 完成 | 设置页第 20 行「弹幕速度」循环 4/6/8/10/12 秒（默认 8），`Settings.danmaku_seconds` 落 `settings.json`；`danmaku_x`/`danmaku_lane_plan`/`danmaku_layer` 全部改用该时长，设置变更立即重算轨道并重绘；同屏最多 150 条（TV `getMaxOnScreen` 默认），更早的弹幕不再绘制；1 个 settings 测试 + 2 个根测试 |
| 2.10e | 播放页字幕轨切换 | 完成 | 开关行新增 `player-subtitle-track`，仅在至少两条受支持轨时显示「字幕轨 N/M」；`cycle_subtitle` 在 srt/ass/vtt 等受支持轨间循环并重新拉取；`subtitle_track_label_counts_only_supported_tracks` |

| 1.2a | 网络/规则配置类型与匹配 | 完成 | `pholix-core::config`：`Header`/`Proxy`/`Rule`/`Doh` 强类型，单对象与数组都接受；`CompiledRule` 复刻 `Util.containOrMatch`（先 contains 再整串正则），无效正则忽略；`Doh` 按 url、`Rule` 按 name 比较；`typed_network_lists_round_trip_and_tolerate_single_objects`、`compiled_rule_matches_hosts_with_contains_or_full_regex`、`rule_and_doh_equality_follow_tv_fields` |
| 1.2b | 配置 `flags` 强制解析 | 完成 | `AppState.config_flags` 随配置载入；`needs_parse` 复刻 TV `Result.needParse`：`parse==1`、`jx==1`，或返回地址为空且 `flag` 命中配置；`Loaded::Play` 按此决定是否走 JSON 解析服务；`configured_flags_force_parsing` |
| 2.5b | 多直播源配置解析 | 完成（解析层） | `pholix-live::config::LiveConfig`：`lives` 单对象/数组、空 `jar` 回填 `spider`、按 name 去重、`select_home`/`selected`/`require_home`、`from_text` 复用 M3U/TXT 解析；`Live` 补齐 TV 字段与 `headers()`/`sync_from()`；4 个测试；Config 下载、Depot 与 RuleConfig 合并未接 |
| 2.5c | 直播配置启动接线 | 完成（单源） | `PHOLIX_LIVE`/`live.m3u`/`live.json`（含 Android 共享目录）启动时读取；JSON 用 `LiveConfig::from_object` 取 `home` 选中的源并补顶层 `spider`/`epg`，选中源没有内联频道时下载其 `url` 再按 M3U/TXT 解析；1 个根测试（home 选源 + M3U 频道组）；多源切换、Config Depot、RuleConfig 合并仍未接 |
| 2.5d | 多直播源切换 | 完成 | `load_live` 保留 `lives` 全部源与 `home` 下标；直播页多源时标题下显示「源 N/M · 名称」，`Tab`/点击切到下一源并重建分组、收藏、EPG 与台标队列；未内联频道的源首次切换时下载其 `url` 再解析，空源不切换；1 个根测试 + 1 个 live 测试 + headless `live-source`/`live-group`/`channel-0` 三段布局 |
| 2.5e | 单配置同时提供点播与直播 | 完成 | `load_live` 候选加入设置里的配置地址、`PHOLIX_CONFIG` 与 `config.json`，并逐个候选尝试解析（空文件/无 `lives` 的 JSON 继续下一个）；直播配置与 `sites` 同文件时不再要求另设 `PHOLIX_LIVE`；1 个解析测试扩展 + headless `PHOLIX_CONFIG` 合并配置直接渲染 `live-group`/`channel-0` |
| 2.5f | 播放中换台 | 完成 | 直播播放时「上一集/下一集」改写为「上一台/下一台」，点击与遥控 `Next`/`Previous` 移动频道光标并直接起播；到列表边界不动作；触屏 `Tap::PlayerPrev/Next` 走同一路径；`live_playback_switches_channels` |
| 2.12a | 备份 JSON 字段对齐 TV | 完成 | `KeepRecord`/`TrackRecord`/`ConfigRecord`/`DeviceRecord` 的 `kind` 改为序列化 `type`（兼容旧 `kind` 读取），`LiveRecord.boot`/`pass` 改为布尔；`record_json_uses_tv_field_names` 断言；修复 TV 备份恢复时收藏类型/直播收藏字段不兼容 |
| 2.12b | 历史/收藏同步合并 | 完成 | `Database::sync_history`（按主键 upsert、`createTime` 较新才覆盖、`cid` 写 0、`force` 先清空）与 `sync_keeps`（按主键 upsert、`force` 清空）；2 个存储测试 |
| 2.12 | 整库备份 JSON/gzip | 完成 | `pholix-store::backup`：`Backup` 六字段对齐 TV `bean/Backup.java`，`Database::snapshot` 导出 site/live/keep/config/history，`restore` 逐表写回；`backup_file`：`yyyy-MM-dd.tv` 命名、原子写入、保留 7 份、旧 `tv-*.bk.gz` 迁移、`date_from_unix`；设置页「导出备份 / 从最新备份恢复」并显示结果，配置载入时写 `Config` 表保证备份非空；15 个 crate 测试 + 58 个根测试；Web 不提供备份 |
| 2.11 | 首页功能条 | 完成 | 首页顶部「直播/历史/搜索/收藏/设置」垂直入口：站点列表首项向上进入功能条、上下切换、Enter 进入、末项向下回站点列表，触屏可直接点；底部常驻快捷键提示；键盘 `L/H/S/F/G` 保留；首页按 TV `SiteAdapter` 过滤 `hide == 1` 的站点；32 个根测试 + 3 个首页测试；golden `packaging/golden/home.png` 重铸；Android 模拟器实测见 `docs/evidence/android-home-menu.png` |
| 2.11a | 首页配置公告 | 完成 | `VodConfig.notice` 非空时在功能条下显示 `home-notice`（单行、次要色），不再只是解析后丢弃；`HomeState::set_notice` 忽略空白；headless `PHOLIX_CONFIG` 快照 `home-notice` 位于 `[24,276.25,912,15]`、站点列表顺延到 `295.25`；1 个首页测试 |
| 2.11b | 配置壁纸 | 完成 | `VodConfig.wallpaper` 经既有串行图片队列（http(s)/data URI）解码为 28% 透明全屏背景，`page-wall` 铺在首页标题与列表之下，切页不清除；`pholix_ui::page_with_background` 供其它页面复用；headless `page-wall [0,0,960,600]`、左上角采样 `(69,25,25)`（深色底叠红图），通知/站点坐标不变 |
| 2.11c | 配置标志 | 完成 | `VodConfig.logo`（http(s)/data URI）解码为 56×56 圆形标志放在功能条下、公告上；与壁纸共用串行图片队列，换配置重置；headless `home-logo [24,276.25,56,56]`、公告与站点顺延到 `336.25`/`355.25`，中心像素 `(250,250,250)`（2x 截图 `(104,608)`） |

| 3.0a | 播放回退/验证重试状态机 | 完成（纯策略） | `pholix-playback::fallback`：`FallbackState` 的线路顺序/互斥选中、搜索源过滤（当前片、失败片、自动全等 vs 手动包含）、`take_next_source`、`reset`；`VerificationRetry` 同站点+剧集只放行一次；6 个新测试；网络搜索与宿主回调仍在 app |
## M3 任务表

| # | 任务 | 状态 | 证据 / 备注 |
| --- | --- | --- | --- |
| 3.1 | 详情页起播直链（RuneEngine） | 完成 | 详情 Enter → `Player::url`；播放页显示状态/时间/音量，Enter 暂停，←→ ±60s，↑↓ 音量；Android 模拟器 `Playing 0s / 1s`，截图 `docs/evidence/android-player.png`；6 个根测试 |
| 3.1a | iOS 媒体播放 | 阻塞 | iOS 16.2 模拟器详情页起播报 `video playback isn't supported on this platform yet`（Rune 媒体后端暂无 iOS 实现）；页面/JS/详情链路不受影响 |
| 3.2 | 直播频道起播 | 完成 | 直播页 Enter → `Player::request`（带频道 header/UA）；播放页标题带当前节目（`player_title · player_artist`，有 EPG 时取 `now_label`），网页遥控 `title` 同步带节目；播放页 Esc 回直播页；Android 模拟器 `Ready 1s / 1s`，截图 `docs/evidence/android-live-player.png`；9 个根测试 |
| 3.3 | `playerContent`（type 4 JSON 站点） | 完成 | 详情 Enter 后台请求 `api?play=&flag=`，解析字符串/数组/对象三种 `url` 形态并带 `header` 起播；Android 模拟器请求命中 mock，`Playing 0s / 1s`，截图 `docs/evidence/android-play-content.png` |
| 3.4 | JX/网页解析与引擎选择 | 完成（type 1 与 type 3；网页解析阻塞） | `parse=1` 走 JX 服务；type 3 插件站点由 `catalog::player` 调 `playerContent`；type 0/2/4 网页解析仍见 3.4b |
| 3.5a | 点播请求/状态/预取纯逻辑 | 完成 | `pholix-playback::{request,state,preload}`：`Request` 匹配/换集/回放/线路兼容与 YouTube 画质选择；`State` 失败集合、线路/剧集选择与夹取、请求转移、详情请求、预取条目与内置/解析/自动回退开关；`Preloader` 累计播放 15 秒（暂停不计）与按指定线路取下一集（越界夹取、选中/已解析地址跳过）；38 个 crate 测试；媒体句柄与 SABR 播放未移植 |
| 3.5b | 下一集预取接线 | 完成（无设备 E2E） | 设置页「预取下一集」开启后，点播累计播放 15 秒触发：type 4 先 `catalog::player` 解析，直链直接 `Player::preload()` 解码首帧；换集时线路/地址命中且播放器未失败则接管已解析载荷与播放器，失败则丢弃回退正常请求；离开播放页、切集、切直播递增 epoch 丢弃在途结果；1 个根测试 + 1 个 settings 测试 + 1 个 detail 测试 + playback 计时测试；headless 无媒体后端，未验真机首帧耗时 |
| 3.5c | 播放元数据与标题接线 | 完成（系统会话未接） | `pholix-playback::metadata::MediaMetadata` 复刻 `VodPlaybackMedia`：站点 `list[0].vod_name`（URL 名回退历史名）、剧集 artist（同名清空）、subtitle、`artwork`（站点优先/历史海报兜底）、多集 `episode_label`；app 用影片名作 `player_title`、剧集名作 `player_artist`，播放页标题 `影片 · 剧集`，投屏标题带剧集，字幕搜索使用影片名；历史直链从记录恢复片名/剧集；3 个 metadata 测试 + 1 个根断言；Rune 无 MediaSession/通知栏/锁屏 API，见平台缺口矩阵 |
| 3.5 | 播放历史与续播 | 完成 | 播放中每 2 秒写 `pholix-store` History（`position/duration/vodFlag/episodeUrl`），同集续播、片尾归零并自动下一集；`pholix-playback::history` 复刻 `VodHistoryPolicy`（按剧集名/线路 + `SourceUrl.same` 判定同集、切集清进度、5 秒保存节流）与 `SourceUrl`/`TorrentUrl` 解析，保存时保留旧记录的片头/片尾/倍速/缩放；起播位置按 `VodSkipPolicy` 取「片头/历史 opening」与续播的较大值（`skip::start_position`）；22 个根测试 + 20 个 playback 测试 |
| 3.6 | 播放控制增强 | 完成 | 倍速 `[`/`]`（0.25–4x，跨集保持）、`M` 静音、PgUp/PgDn 上下集，播放状态显示倍速与静音；15 个根测试 |
| 3.6a | 历史页 | 完成 | 首页 `H` 打开最近 60 条，Enter 起播（type 4 重新取 `playerContent`），Esc 回首页；11 个根测试 |
| 2.3 | 跨站搜索 | 完成 | 首页 `S` 打开搜索页（`pholix-feature-search`）；Enter 并发搜索所有 `searchable != 0` 的普通站点，结果按站点顺序聚合；选中后拉详情进详情页；13 个根测试 + 3 个搜索测试 |
| 2.4 | 收藏 | 完成 | 详情页 `F` 收藏/取消，写入 `Keep`（type 0）；首页 `F` 打开收藏列表，Enter 重新拉详情；15 个根测试 + 6 个 store 测试 |
| 2.5 | XMLTV / HTTP 直播源 | 完成（每分钟刷新） | `pholix-live::epg` 解析 channel/display-name/icon/programme，按 `tvgId` 或显示名找当前节目；直播页后台拉 EPG 并在频道行显示节目名；`PHOLIX_LIVE` 支持 http(s) URL；13 个 live 测试；直播页停留时每 60s 重算“正在播”，跨零点自动换节目名 |
| 2.5a | 直播节目单与时移回看 | 完成 | 直播页 `E` 打开当前频道节目单（`EpgState`，按 `tvgId`/`tvgName`/名称匹配）；已结束节目用频道或播放列表级 `Catchup`（`Catchup::decide`）展开回看地址，未配置时移的已结束项明确不播；当前/未开始项直接起播；`pholix-live::epg::find_channel`/`format_clock`；headless `epg` 场景验证布局 |
| 2.6a | 列表分页 | 完成 | 列表页 `PageDown` 追加下一页并保留光标；标题显示 `当前页/总页数`（`pagecount` 未知时不显示，追加空页即视为结束）；列表底部「加载下一页」可点（`Tap::ListMore`），最后一页自动隐藏；19 个根测试 + 4 个 list 测试 |
| 2.6 | 分类筛选 | 完成 | 首页载荷的 `filters` 合并进分类；分类页向下进入筛选行，左右切换取值，Enter 打开分类时把非空值作为 `extend`（type 1 `f`、type 4 `ext`）；18 个根测试 + 3 个 browse 测试 |
| 2.5g | 直播切台跨组、线路切换与失败换线 | 完成（无真机 E2E） | 复刻 TV `LiveSetting` 与 `LivePlaybackController`：新增设置「直播跨分组（默认开）/直播失败换线（默认开）/直播上下台反转（默认关）」；`LiveState::step_channel` 组内移动、边界按跨组开关跨到相邻非空分组（跳过隐藏组）或组内环绕；播放页 `←`/`→` 在直播时切当前频道线路（循环并显示「线路 N/M」），`step_episode` 按反转设置取反；直播播放失败按换线设置切下一条线路（到最后一条停止）；换台/收藏起播重置到第一条线路；2 个根测试 + 1 个 live 测试 + 1 个 settings 测试；wasm check、clippy、arch-check 通过 |
| 2.5h | 启动进入直播 | 完成（无真机 E2E） | 复刻 TV `LiveSetting.isBoot` 与 `Live.boot`：设置页第 30 行「启动进入直播」（默认关，落 `settings.json`）；启动构造状态后若该开关为真或当前直播源 `boot=true` 且直播源可用，直接调用 `open_live` 进入直播页；1 个根测试 + settings 行测试；wasm check、clippy、arch-check 通过 |
| 2.7 | 直播收藏 | 完成 | 直播页 `F` 收藏/取消频道（`Keep` type 1，key 为频道名），列表 ★ 标记；收藏页按「点播/直播」分组，直播项 Enter 直接起播；17 个根测试 + 4 个 live 测试 |
| 3.4a | JSON 解析服务（JX type 1） | 完成 | 配置 `parses` 载入 `AppState`；`parse=1` 时按 `jxFrom` 选服务，GET `<parse.url><webUrl>`，取 `url`/`data.url` 与 `header`；12 个根测试 |
| 3.6e | 画中画 | 完成（平台受限） | 播放页「画中画」按钮与 `P` 键调用 Rune `Player::request/exit_picture_in_picture`，状态经 `is_picture_in_picture` 切换文案；`can_enter_picture_in_picture` 为假的平台（Windows/Linux/Android/headless）不渲染按钮，键按下只提示「当前平台不支持画中画」；矩阵同步 | 
| 3.6d | 播放页首屏控件 | 完成 | 视频区改为 300pt 黑底（不再用白底原生表面占满 420pt），「⏮ 上一集 / ⏸ 暂停 / 下一集 ⏭」合并为一排 36pt 紧凑按钮，默认 960×600 首屏可见；新增 `player` 场景与 `player_controls_sit_inside_the_first_viewport` Runtime 断言（控件可定位且 y<600）。Rune `Player` 是真实媒体组件，但 Rune 不提供播放器 UI 组件，控制层需自建 |
| 3.6e | 播放进度条与媒体键 | 完成 | 播放页新增 `player-scrub`：`mm:ss ━━━●━━━ mm:ss` 文本进度（直播显示 `LIVE`），拖动按横向位置 `seek_fast` 预览、松手精确 seek，取消回到原时间；手势监听从页面根节点移到 `player-stage`，进度条拖动不再触发画面手势；键盘/蓝牙媒体键 `PlayPause`/`Play`/`Pause`/`Stop`/`Next`/`Previous`/`FastForward`/`Rewind` 映射到暂停、归零与 ±10s；2 个纯函数测试 + 首屏可定位断言；headless 媒体后端在本机 macOS 12 不可用，布局由 Runtime 断言覆盖 |
| 3.6f | 逐帧步进与进度条键盘/无障碍 | 完成 | 熄灭暂停时左/右方向键步进一帧（播放中仍 ±60s），`,`/`.` 全局逐帧，`0` 回到片头；暂停/播放页新增「⏴ 上一帧 / 下一帧 ⏵」按钮；进度条补 `range_step`、`on_step`、`on_set_value`、`a11y_value`，读屏可调；无媒体后端时仅编译与布局断言 |
| 3.6h | 画面比例 | 完成 | 设置页新增「画面比例」：适应 / 拉伸 / 裁切，映射 Rune `SurfaceFit::{Fit,Stretch,Fill}`，落 `settings.json`；播放页 `A` 快速循环并立即重绘；1 个 settings 测试 + 1 个根映射测试；`setting-15` 在 960×600 首屏内 |
| 3.6g | 播放页选集/线路浮层 | 完成 | `features/detail::PickerKind` + `picker_view`：复用详情页线路/剧集行与 `Tap::Flag`/`Tap::Episode`；播放页 `E` 选集、`L` 线路，或点「选集 / 线路」按钮，浮层打开时媒体继续播放；↑↓/←→ 移动，Enter 起播选中项，Esc 回播放页；只在从详情页起播时出现（直播/历史/收藏直链不显示，避免套用旧详情）；1 个 detail 测试 + 1 个根测试（打开/返回/线路列表） |
| 3.6c | 播放页触屏手势 | 完成 | 播放页根节点 `on_drag`：水平拖动换算目标时间（满宽最多 180s，松手才 seek，状态行显示 `→ Ns`），垂直拖动按高度调音量（0–100%，取消时还原）；直播无总时长只支持音量；画面下方「暂停/继续」「上一集」「下一集」触屏按钮（视频原生表面吞掉画面内点按，按钮放在画面外）；2 个纯函数测试 + 2 个 Runtime 测试；Android 实测「暂停」→`Ready`、「继续」→`Playing`，垂直拖动音量 100%→94%，截图 `docs/evidence/android-player-buttons.png`、`docs/evidence/android-player-drag.png` |
| 3.6h | 播放页开关按钮 | 完成 | 画面下方新增「字幕开/关」「弹幕开/关」「画面适应/拉伸/裁切」「倍速 −/+」五个触屏按钮（`player-switch-controls`），点按分别切换字幕、弹幕、画面比例与 ±0.25x 倍速并落盘；`Tap::PlayerSubtitle/Danmaku/Scale/Slower/Faster`，Runtime 断言控件可定位，1 个按钮行为测试 |
| 3.6b | 线路与跨源回退 | 完成 | 播放状态为 `Failed` 时自动切下一条线路重试当前集；全部线路失败后搜索同名影片（只取 `searchable` 且 `changeable` 站点），按站点顺序拉详情，优先按剧集名接同集、否则第一集，成功后更新站点/详情/历史键并继续播放；已尝试站点+影片 id 去重，用户手动选集或换线路时丢弃在途结果，搜索/详情失败继续下一个候选；2 个纯函数测试（候选过滤、剧集匹配）+ 112 个根测试 |
| 2.7a | 历史/收藏删除 | 完成 | 历史页与收藏页 `Del` 删除当前项，底部「删除当前项」也可点；写库 `delete_history(cid=0)` / `delete_keep`，光标夹到新长度；23 个根测试 |
| 2.2c | 相对封面补全 | 完成 | `plain::resolve_pic` 复刻 `SiteApi.resolvePic`：type 0/1 按响应最终 URL 解析相对封面并保留 `@Referer=` 等后缀；`fetch_response` 暴露重定向后 URL；11 个 spider 测试 |
| 2.9 | Depot 多配置选择 | 完成 | 配置为 `{"urls":[...]}` 时首页显示配置列表（名称/地址、方向键+Enter、可点击）；选中后后台下载并解析 http(s) 或本地子配置，`Vod` 直接换成站点列表，嵌套 `Depot` 替换候选；失败在列表底部显示原因；2 个根测试 |
| 2.9a | 远程配置启动缓存 | 完成 | 选中 Depot 子配置后把地址写回 `settings.json` 的 `config_url`，配置 JSON 与地址一起写入 `Config` 表；启动时若地址是 http(s)，先从表里匹配同一地址的最新 JSON 恢复站点，不再每次进选择页，无匹配/本地地址仍走原路径；设置页「重新加载配置」仍打开 Depot 重新下载；1 个根测试（URL 匹配、空/本地地址拒绝） |
| 2.7b | 直播分组触屏切换 | 完成 | 分组标题显示 `分组 i/n · 名称`，点击标题循环切组（最后一组回到第一组），频道焦点重置；键盘 ←→ 不变；1 个 app 测试 + 1 个 feature Runtime 点击测试；无真机截图（模拟器当前无直播源） |
| 2.12 | Web 宿主网络 | 完成（CORS 受限） | `pholix-net::http` 在 wasm 提供与原生同签名的同步 `XMLHttpRequest` 客户端（状态/最终 URL/响应头/字节正文、charset 解码、配置头按 host 覆盖）；`pholix-spider`、`pholix-danmaku` 的 `HttpClient` 路径全部解除 `cfg(not(wasm32))`；`catalog::{home,category,detail,player,search_all,parse_json,danmaku,fetch_text}` 在浏览器按单线程就地执行（`spawn` 预填 channel），不再返回 `None`；`configure` 只注入请求头；封面与配置文本可下载；JS 插件站点在 Web 返回「暂不支持」；`cargo check -p pholix-app --target wasm32-unknown-unknown` 通过，`scripts/rune-pkg.sh wasm` 产出 `dist/web/pholix_bg.wasm`（21 MB；把 `devtools`/`desktop-shell`/`headless`/`cpu-boot` 移到原生依赖后从 23 MB 降下来，仍超 12 MB 预算，见 §8.5）；浏览器本机不可用，未做真机 E2E |
| 2.13 | Web 启动配置与偏好 | 完成（仅 localStorage） | 浏览器用 `?config=<URL>` 启动时同步下载并解析配置（失败退回同名 Depot 条目可重试）；`pholix.settings` 存 `localStorage`，速度/弹幕/主题等偏好刷新后保留；`?live=<URL>` 指直播源，配置 JSON 里的 `lives` 也参与；EPG 在浏览器就地解析；本地文件配置在 Web 明确报错「请使用 http(s) 地址」；历史（最近 60 条、`cid=0`）与收藏（按 `kind` 分组）写入 `pholix.history`/`pholix.keeps` 的 JSON 数组，增删改与 SQLite 版同语义，刷新后保留；`cargo check -p pholix-app --target wasm32-unknown-unknown` 通过，浏览器本机不可用，未做真机 E2E |
| 2.8 | 触屏/鼠标点击 | 完成（无 E2E） | `pholix_ui::{Taps,Tap,tap_row}`：列表行安装 `TxHandler::any` 点击处理器，只把 `Tap` 入队；`AppState::poll` 统一消费并复用 `activate()`（与 Enter 同一路径），筛选行点击循环取值；首页/分类/列表/详情/直播/历史/收藏/搜索全部可点；23 个根测试 + 15 个 feature 测试 |
| 3.7e | 播放状态回报 | 完成（type 3 插件） | 复刻 TV `PlaybackReporter`：`report.rs` 维护会话，起播发 `start`，状态变化发 `pause`/`resume`/`state`，位置跳变发 `seek`，每 10 秒发 `progress`，结束发 `stop`；载荷 `{type:"playbackReport",item,sessionId,event,state,positionMs,durationMs,canSeek}`；插件 `action` 返回 401/403 后永久停止；4 个纯状态机测试 |
| 3.7f | 字幕搜索季集输入 | 完成 | `player_episode_label` 取自 `MediaMetadata.episode_label`（多集且剧集名非空），`S` 搜索先按片名解析 `S01E02`，再用标签补季/集（「第2集」→ S01E02，片名自带季时保留）；标签无法识别退回电影查询；直播/EPG/DLNA/历史直链清空标签；1 个纯函数测试 + 播放页断言 |
| 3.7d | 在线字幕搜索（免密六站） | 完成（免密六站） | `pholix-subtitle::service`：`SubtitleQuery` 季集解析、8 个站点的请求构造/响应解析（Shooter/迅雷/SubDL/SubtitleDB/Gestdown/Subtis/OpenSubtitles/SubSource），统一 `Request`/`Page`，同 host+https 链接校验与 zip 判定；播放页 `S` 用 scoped 线程并行搜索 Shooter/迅雷/SubtitleDB/Gestdown/Subtis/ASSRT 镜像，单站失败不影响其他站，按 URL 去重追加字幕轨并自动选中，状态行显示结果，SubtitleDB 结果带 `next_offset` 时按 `N` 追加下一页；11 个新 crate 测试 + 65 个根测试；curl 实测 Shooter/迅雷返回可解析；Subtis 仅电影、Gestdown 仅剧集，设置页「字幕站点密钥」可配置 SubDL/OpenSubtitles/SubSource API key 与 ASSRT token（存本机 `settings.json`），搜索时自动加入；SubSource 先按片名取 `movieId` 再列字幕，下载端点补 `X-API-Key`；ASSRT 免密走三台镜像站（`/download/...` 同 host 校验）；配置 token 后改走 `api.assrt.net`/`api.makedie.me` 的 `/v1/sub/search?filelist=1`（`pos` 15 条分页，`next_offset = pos+count`），搜索条目缺文件地址时再查 `/v1/sub/detail?id=` 补齐，下载地址按站点 `/download/<id>/<file>` 与 `file0/file1` 的 `/download|/onthefly` 白名单校验并强制 https:443；4 个 ASSRT crate 测试 |
| 3.7i | Web 在线字幕搜索与下载 | 完成（无真机 E2E） | `subtitle_client`/`send_subtitle_request`/`fetch_subtitle_bytes` 与 8 个站点搜索、ASSRT 详情全部解除 `cfg(not(wasm32))`，浏览器复用同步 XHR 客户端；`fetch_online_subtitles` 抽成 `subtitle_searches` + 双实现：原生 `thread::scope` 并行、wasm 顺序执行，`search_subtitles_async`/`search_more_subtitles_async`（含 SubtitleDB/ASSRT 分页）就地搜索填 channel；`fetch_subtitle_text`/`fetch_subtitle_zip` 就地下载并解析文字/zip 字幕；`cargo check -p pholix-app --target wasm32-unknown-unknown` 通过，浏览器本机不可用，未做真机 E2E（站点 CORS 可能拒绝） |
| 3.7c | 片头/广告/片尾跳过 | 完成（含手写片头/片尾，见 3.7k） | `pholix-playback::skip` 复刻 `SkipSegment` 校验与 `VodSkipPolicy`：`is_auto_skip`/`is_enabled`/`active_for` 按历史 `opening/ending` 决定是否跳片头/片尾（片中恒跳），`start_position` 区分自动与手写值；播放载荷 `skips` 载入后每 0.5s 检查并 seek 到区间终点，`ending` 无终点时 seek 到片尾触发下一集；起播位置与播放载荷 `position` 取大（`start_position_with_result`），插件给的进度优先于片头与历史；5 个 skip 测试 + 21 个根测试 |
| 3.7k | 手写片头/片尾 | 完成（无真机 E2E） | 复刻 TV `Constant.getOpEdLimit` 与 `PlayerManager.canSetOpening/canSetEnding`：<15 分钟视频 3 分钟、<30 分钟 6 分钟、其余 10 分钟；播放页新增「片头 {时长|自动} / 片头复位 / 片尾 {时长|自动} / 片尾复位」一行与 `O`/`I` 快捷键，设定后写入历史 `opening/ending`（无痕只改内存），复位写 `AUTO_SKIP`；手写片尾按「总时长 − 片尾」合成区间跳到片尾触发下一集，单集循环从手写片头重播；2 个 skip 测试 + 3 个根测试（持久化/无痕/文案）+ 首屏按钮定位断言；wasm check、clippy、arch-check 通过 |
| 3.7l | 历史级倍速与画面比例 | 完成（无真机 E2E） | 复刻 TV `VideoActivity.getScale/initialPlaybackSpeed` 与 `VodPlaybackController.setSpeed/setScale`：`HistoryRecord` 默认值对齐 TV（`speed=1.0`、`scale=-1`），起播读历史 `speed`（0.25–4x）与 `scale`（0–2）覆盖全局默认，播放页改倍速（`[`/`]`、±0.25 按钮、遥控 speed）与画面比例（`A`、按钮、遥控 scale）写回当前历史，历史未设置时回落设置页全局默认；无痕只改内存；3 个根测试；wasm check、clippy、arch-check 通过 |
| 3.7m | 选集倒序与倒序播放 | 完成（无真机 E2E） | 复刻 TV `History.revSort`/`revPlay`：打开详情时读历史恢复倒序/倒序播放并反转剧集（选中项下标镜像）；播放页「选集倒序/选集正序」「倒序播放/正序播放」按钮与 `R`/`T` 键切换并写回历史，无痕只改内存；倒序播放时上/下一集、播完自动下一集与下一集预取方向反转；顺带修复 `DetailState::adjacent_episode(false)` 把布尔当 0/1 导致后退返回当前集的旧 bug；3 个根测试 + 2 个 detail 测试；wasm check、clippy、arch-check 通过 |
| 3.7s | 移除早期兼容代码 | 完成 | 按「开发早期不做版本兼容、只保留最终态」约定：删除 `Database::open` 对旧历史行的 `speed<=0 && scale=0 → scale=-1` 迁移、`KeepRecord`/`TrackRecord`/`ConfigRecord`/`DeviceRecord` 的 `kind` 旧字段别名（JSON 只读写 TV 的 `type`）及对应测试；TV 格式（如 `id`/`name` 别名、`tv-*.bk.gz` 迁移、平台 XML 回退）保留；`pholix-store` 19 passed、`pholix-app` 145 passed，clippy、arch-check、wasm check 通过 |
| 3.7r | 直播流结束续播下一节目 | 完成（无真机 E2E） | 复刻 TV `LivePlaybackController.playbackEnded` → `playNextProgram`：直播播放进入 `Ended` 时按当前 `now` 找 EPG 正在播的节目与下一档；频道有回看模板（频道级或播放列表级 `Catchup::decide`）时用下一档起止时间展开时移 URL 起播并把标题改为「频道 · 节目」，否则重连当前频道；`repeat_one` 仍优先单集循环；1 个根测试（时移下一档 + 无模板重连）；wasm check、clippy、arch-check 通过 |
| 3.7q | 弹幕库搜索与加载开关 | 完成（无真机 E2E） | 复刻 TV `DanmakuApi`/`DanmakuSetting`：`pholix-danmaku::search` 实现有效地址（设置优先、配置 `danmaku` 兜底）、GET 模板 `{name}`/`{episode}` 与 POST 表单两种请求、`[{name,url}]` 响应解析；设置页新增「加载弹幕 / 自动搜索弹幕 / 插件弹幕优先 / 弹幕库地址」4 行（默认同 TV 全关、地址空），`danmaku_load` 关闭时忽略插件下发的弹幕源；起播时按 `danmaku_load && danmaku_auto` 且站点 `danmaku != 0` 自动搜索，取首条可识别结果，`danmaku_spider_first` 且已有插件源时追加，否则置顶并立即加载，切集后丢弃旧结果；3 个 crate 测试 + 1 个设置测试 + 2 个根测试；关键词起搜前经 `pholix-core::trans::t2s` 繁转简（繁简表从 `pholix-js` 移到 `pholix-core::trans`，`pholix-js` 复用）；wasm check、clippy、arch-check 通过 |
| 3.7p | 历史进度统一为毫秒 | 完成 | 对齐 TV `History.position/duration` 的毫秒单位：`save_history` 存 `(秒*1000)`，`pholix_playback::history::resume_ms` 直接返回毫秒（去掉 app 侧 ×1000），历史列表进度按 `position/1000` 显示，同名合并窗口改为 `10*60*1000`；TV 备份/同步 JSON 与 pholix 互导不再出现续播位置错位（42 秒不再被 TV 当 42ms，TV 的 42_000ms 不再被当 42_000 秒）；旧 pholix 库中的秒值不做自动迁移（无法可靠区分）；更新 2 个根测试与 1 个 playback 测试；wasm check、clippy、arch-check 通过 |
| 3.7o | 同名历史合并 | 完成 | 复刻 TV `History.merge`/`History.findByName`：保存历史前按片名查同配置旧记录，排除同键、要求双方时长有效且差值 ≤10 分钟；首个命中记录的片头/片尾在目标未设置时被继承，命中的旧记录全部删除；`Database::histories_named` + `pholix_playback::history::merge_same_name`，native 走 SQLite、wasm 过滤 localStorage；1 个存储测试 + 1 个 playback 测试 + 1 个根测试；wasm check、clippy、arch-check 通过 |
| 3.7n | 历史页 60 天过滤 | 完成 | 复刻 TV `Constant.HISTORY_TIME`：`LocalDb::recent`（SQLite 与 Web localStorage）只返回最近 60 天内的历史，备份仍导出全部；更新 2 个历史测试的时间戳并新增 `history_hides_records_older_than_sixty_days`；wasm check、clippy、arch-check 通过 |
| 3.7g | 本地字幕文件 | 完成（文件选择器） | 播放页新增「本地字幕 / 字幕 −0.5s / 字幕 +0.5s」一行；`Tx::pick_file` 弹系统选择器（srt/vtt/ass/ssa，Rune 在桌面/Android/iOS/Web 都实现），`pholix-subtitle::decode` 按 BOM/UTF-8/GBK 解码，上限 8 MiB；解析结果挂为 `local:<文件名>` 轨道并立即启用，`C` 可在本地/在线轨间切换，轨道标签计入本地字幕；测试覆盖 GBK 解码、扩展名/大小拒绝与切轨复用缓存 |
| 3.7b | 字幕（SRT/VTT/ASS） | 完成（无翻译/OCR） | `pholix-subtitle`：三种文本轨解析、`active(time)`；播放页拉取播放载荷 `subs` 的第一条可识别字幕，当前句叠在视频画面底部（`player-subtitle-layer`），`V` 切换；`C` 在多条受支持字幕轨间切换，状态行显示轨名；`archive::extract` 解压 zip 字幕，优先最大 `.srt`、忽略 `__MACOSX/`，解压上限 256 项/128 MiB，文本按 BOM/UTF-8/GBK 解码；播放页选中 zip 轨时下载整包取一条；播放页 `Z`/`X` 按 0.5s 调整字幕延迟（±30s，状态行显示，起播归零）；3 个 archive 测试 + 3 个 crate 测试 + 61 个根测试 |
| 3.7t | zip 字幕包多条选择 | 完成 | `pholix_subtitle::archive::extract_all` 解压包内全部文本轨并按格式（SRT→ASS→VTT→TTML）、同格式大小降序、文件名排序（`extract` 仍取第一条），`__MACOSX/` 与空文本跳过；播放页选中 zip 轨下载后由 `apply_archive_subtitles` 就地展开为多条本地字幕轨（`local:<url>#<序号>` + `format`），自动选中第一条并提示「压缩包字幕 N 条 · C 切换」，单条直接载入，包内无可解析条目时保留压缩包轨并提示；`C` 在展开后的轨道间切换复用缓存；1 个 crate 测试 + 2 个根测试；wasm check、clippy、arch-check 通过 |
| 3.7u | 字幕站启用偏好 | 完成 | 复刻 TV `SubtitleServiceSetting`：`Service::{ALL,label,from_key,token_valid}`（免密站恒真；付费站要求非空，ASSRT/OpenSubtitles/SubSource 要求可打印 ASCII），`Settings.subtitle_services` 保存每站开关，未设置时按 TV 默认（免密站启用、付费站有有效 token 才启用）；设置页新增第 36 行「字幕站点」（摘要「N/9 可用」）进入 `SubtitleServicesState` 列表，逐行 Enter/点击切换并立即落盘，状态显示已启用/已关闭/需配置 Token；`subtitle_searches` 按启用状态与 token 过滤，全部关闭返回「请先设置并启用字幕服务。」；1 个 crate 测试 + 3 个 settings 测试 + 1 个根测试；wasm check、clippy、arch-check 通过 |
| 3.7j | TTML/DFXP 字幕 | 完成 | `pholix-subtitle::Format::Ttml`：`quick-xml` 解析 `<p begin/end/dur>`、`<br/>` 换行、嵌套 span 取文本；时间支持时钟式与 `s`/`ms`/`m`/`h` 偏移；`ttml`/`dfxp`/`xml` 扩展名识别，ZIP 包排序在 VTT 后；播放页字幕轨格式名 `ttml`；1 个解析/边界测试 |
| 3.7a | 弹幕（B 站/腾讯/优酷/芒果/爱奇艺） | 完成（渲染层另列） | `pholix-danmaku`：B 站 `<d p>`、腾讯 `barrage_list`、芒果 `cdn_list`/`opbarrage`、优酷 mtop 签名、爱奇艺 Brotli+protobuf；按播放地址 host 识别平台；播放页叠加滚动/顶部/底部弹幕、7 轨道、原色与字号、30fps 重绘、`D` 开关；16 个 crate 测试；腾讯/芒果/爱奇艺真实网络实测，优酷服务端 2026-12-22 起间歇返回 `FAIL_SYS_API_NOT_FOUNDED`（签名与成功样例一致） |
| 3.7b | 插件弹幕源选择 | 完成 | `danmaku_target` 在插件下发的多条弹幕源中取第一条可识别平台（未知地址不再遮住后续可识别项），全部未知时回落到播放地址；`danmaku_target_skips_unrecognized_plugin_sources` |
| 3.4b | 网页解析（JX type 0/2/3/4） | 阻塞 | Rune 全仓无 WebView 能力（`pholix-webview` 需宿主 Kotlin/Swift/WebView2/WebKitGTK）；矩阵已标注，替代路径：Android 宿主 WebView 桥 / 外部浏览器手动回填；不影响 type 1 与直链 |

## M4 任务表

| # | 任务 | 状态 | 证据 / 备注 |
| --- | --- | --- | --- |
| 4.1a | JS 引擎内核（`pholix-js`） | 完成（宿主 API 部分） | `JsEngine`：quickjs 运行时、`eval_json`、`call_json`（JSON 数组参数、标识符校验）、`console.log` 环形捕获、`async` 方法等待（抽干微任务队列）；宿主 `req`（复用 `RequestOptions`，失败写日志，`buffer` 0..3、`data` + `postType` 的 json/form/form-data、`params` 查询串）、`stream`/`openStream`/`streamRead`/`streamClose`/`streamBody`（`pholix-net::HttpStream` 分块读、EOF 为 `null`）、`download`（请求头、`maxBytes`、`.part` 续传）、`session`/`closeSession` 独立 Cookie jar 与 `getCookie`/`setCookie`、`ws`（单消息 WebSocket，可选发送 `data`/`body`，二进制转 `ArrayBuffer`）、`connect`/`socketSend`/`socketClose`（长连接：`pholix-net::socket` 后台线程 + 事件队列，`open`/`message`/`close`/`error`，二进制转 `ArrayBuffer`，事件由 `settle`/`sleep` 泵入回调）、`sleep`（60s 上限）、`toast`（写日志）、`base64`/`base64Decode`/`md5`/`sha256`、`local`（按站点 sha256 命名、原子写盘、重启可读，无目录时仅内存）；wasm32 不编译；`aes`/`des`/`rsa`/`random` 按 `Crypto.java` 语义（密钥补零、Base64 开关、PKCS1/OAEP、URL-safe 随机串）；`htmlQuery`（严格 plan 校验、CSS 选择器、Jsoup 后缀伪类 `:contains`/`:containsOwn`/`:matches`/`:eq`/`:lt`/`:gt`、`all` 数组、文本保真、2 MiB/1 MiB 上限）、`joinUrl`（RFC 3986）、`s2t`/`t2s`（2528 字表）、`md5X`/`sha256X` 别名、`RSA/None/NoPadding`（模幂 + 块长补零）、`AES/GCM`（12 字节十六进制 IV、密文含 tag）；`cached`/`peek`/`clearCache`（TTL 毫秒、`stale`/`persist`、站点作用域、local 落盘、128 条上限）、`danmakuUrl`（`spider://<siteKey>/<id>`）、`proxyUrl`（本地 `/proxy` 基址 + `do=js&siteKey=…&参数`）；`openWeb` 按 TV `Web.isValid` 校验 `url`/`mode`（http/https、`browser`/`view`）后投递 `Screen::Web`，无内嵌 WebView 的平台提供「在外部浏览器打开」并立即返回 `true`，无效选项返回 `false`；51 个 crate 测试；ES 模块插件（`import {Spider} from "catvod"` + `export default class extends Spider`，内嵌 TV `js/lib` 资产、`catvod:host` 提供 req/local/文本/加密）；Android x86_64 实测 `htmlQuery`/`joinUrl`/`s2t`（截图 `docs/evidence/android-js-host-api.png`）与 ESM 插件（`siteKey`、分类/列表，截图 `docs/evidence/android-esm-plugin.png`）；其余 Host API 待移植，见 `crates/pholix-js/PORTING.md` |
| 4.1b | Spider ABI（经典 JS 插件） | 完成（桌面 + Android + iOS 构建） | `JsSpider`：插件源码求值、可选 `init(extend)`、工作线程串行调用（`JsEngine` 非 `Send`）、30s 中断超时；`Spider` 的 home/category/detail/search/player/live/action/proxy/manualVideoCheck/isVideoFormat 全量映射；`catalog` 对 type 3 站点下载 `.js`、按 `site.key` 复用实例、`local` 写入应用数据目录（`PHOLIX_DATA_DIR` → `$HOME/.local/share/pholix` → Android 私有目录）；根测试 `type3_site_runs_the_js_plugin` 覆盖首页/分类/搜索/详情/播放；Android 由 `rquickjs-sys` 的 bindgen 现场生成绑定（`scripts/rune-pkg.sh` 注入 libclang/NDK sysroot），模拟器实测首页/分类/列表/详情全通；iOS 同样走 bindgen（脚本注入 iPhoneOS SDK），`rune-pkg ios --debug` 产出含 rquickjs 的 xcframework；iPhone 14 / iOS 16.2 模拟器实测配置加载 → 站点 → `homeContent` → `categoryContent` → `detailContent`，截图 `docs/evidence/ios-js-{home,browse,list,detail}.png`；ES 模块插件（`import {Spider} from "catvod"`、`class extends Spider`、`catvod:host` 的 req/local/加密工具/attach）已支持，Android 模拟器实测 ESM 站点首页/分类/详情，截图 `docs/evidence/android-esm-plugin.png` |
| 4.1d | htmlQuery 内嵌伪类 | 完成 | `pholix-js::html` 的 `:not(...)`/`:has(...)` 支持内嵌 Jsoup 伪类：后缀识别加入 `not`/`has`，新增 `Filter::Not`/`Filter::Has` 递归解析内层选择器（`Matcher::matches` 用 `Selector::matches` 判自身，`:has` 查后代），空参数报错；1 个 crate 测试覆盖 `:not(:contains)`、`:has(span:contains)`、`:not(:has(a))` 与链式组合；clippy、arch-check、wasm check 通过 |
| 4.1c | 插件对话框（`host.dialog`） | 完成（Android 实测） | `DialogState` 解析 CatVod `dialog` 选项：文本/多行/密码/数字/下拉（`multiselect` 为勾选列表，提交字符串数组）、消息、按钮（缺省 ok/cancel，自定义按钮不再重复）；插件线程阻塞等待、UI 渲染与输入，提交回 `{"button","values"}`，取消/解析失败回 `null`；`__pholix_dialog` 桥接并暂停 30s 超时；测试覆盖取值、取消、按钮关闭恢复页面；Android 模拟器实测默认值提交与下拉切换（截图 `docs/evidence/android-dialog.png`、`android-dialog-result.png`）；顶层 `image` 支持 base64 图片 data URI（`dialog-image` 节点，220pt），非 data URI 或无法解码直接报错；顶层 `qrcode` 生成白底黑码（`qrcodegen`，4 格静区，2x 像素，`dialog-qrcode` 节点 220pt），`qrcodeSize` 按 TV 只接受 1..=220 整数、缺省 220，内容过长直接报错；`copyable` 按 TV 在消息下显示「复制」按钮（无消息不显示），点击用 `Tx::copy` 写系统剪贴板；回调式 `onDialogAction` 未实现；`cancelable`、按钮 1..=3 与 `enabled`、输入类型白名单、`required`、`minLength/maxLength`、`minItems/maxItems` 已按 TV `SpiderDialog` 校验并在提交失败时显示「字段：必填/至少 N 字/最多 N 项」 |
| 4.1d | 插件弹幕源（`spider://`） | 完成（桌面，未做真机 E2E） | `host.emitDanmaku(token,item)` 经 `__pholix_emit_danmaku` 投递到引擎 token 表；`JsSpider::danmaku(id)` 调插件 `startDanmaku(id,token)` 返回 `DanmakuSubscription`（`close`/`Drop` 调 `stopDanmaku`），超时与中毒沿用调用路径；`catalog::live_danmaku` 解析 `spider://<siteKey>/<id>`（拒绝 query/fragment/多段 path、百分号解码），按站点 key 找插件并逐条回传；条目校验对齐 TV `LiveDanmaku`（text 1..4096、type 1/4/5/6、size 0..96、color 24 位）；根包按 `clip.time()` 填时间、保留最近 120 秒且上限 2000 条，`danmaku_target`/轨道过滤接受 `spider://`；`danmaku_subscription_forwards_emitted_items`、`parses_spider_live_sources`、`validates_live_danmaku_items`、`danmaku_target_accepts_spider_sources`；直播频道模型无 `danmaku` 字段，实际入口仍是播放载荷的弹幕源 |
| 4.1e | 插件安装与缓存 | 完成（桌面/Android/iOS 构建） | 插件源码落盘 `<data>/spider/<sha256(api)>/source.js` + `manifest.json`（url/siteKey/sha256/size/fetchedAt），读取重算哈希，24 小时 TTL，网络失败回退旧副本；加载失败/实例中毒追加 `spider/spider-crash.log`；quickjs 运行时堆上限 128 MiB；`plugin_cache_round_trips_and_checks_the_hash` |
| 4.1f | 插件管理页 | 完成（无真机 E2E） | 设置页新增「插件管理」：`pholix-feature-plugins` 列出配置里的 type 3 站点、缓存状态（已缓存/待更新/未缓存）、`source.js` 大小与源码地址；Enter/Delete 或「清除选中缓存」删除磁盘目录与进程内实例，下次进入站点自动重下；底部展示 `spider-crash.log` 最近 4 条；`catalog::{plugin_cache,clear_plugin,plugin_crashes}` 在 Web 返回空状态；2 个 feature 测试 + 1 个根测试 + 设置行动作测试；headless `plugins` 场景截图 `docs/evidence/plugins-dark.png`，行/按钮均在 600pt 首屏（行 y=56，按钮 y=107） |
| 4.2 | 插件代理通道（`/proxy`） | 完成（回环地址） | `pholix-server` 回环 HTTP 服务：请求解析（查询串/头/正文）、响应写回（透传插件头，过滤 Content-Length/Transfer-Encoding/Connection 与 CRLF 注入）、3 个测试；宿主 `setup` 启动后把基址交给 `pholix-js`，`proxyUrl` 生成 `http://127.0.0.1:<port>/proxy?do=js&siteKey=…`；`catalog::proxy` 按 `siteKey` 查找 type 3 站点，调用插件 `proxy(params)` 并解析 `[status, mime, body, headers]`（字符串或字节数组）；根测试覆盖插件代理数组解析与 `/proxy` 路由（含 `X-TV-Proxy-Error` 标记）；代理服务监听 `0.0.0.0`，`proxyUrl(params, local=false)` 返回局域网地址、`true` 返回 `127.0.0.1` |
| 4.2a | 本地文件服务（`/file`）与 `UrlUtil.convert` | 完成（桌面单测） | 复刻 TV `Local.java`、Nano 静态资源与 `UrlUtil.convert`：`pholix-server::local::LocalService` 以数据目录为根，`/file`、`/file/<path>` 流式返回文件（ETag CRC32、`If-None-Match`→304、`Range`/`If-Range`→206/416、`Accept-Ranges`、按扩展名 MIME），目录返回 `{parent, files:[{name,path,time,dir}]}`（目录优先、名字不区分大小写排序、跳过 `.tv-downloads`、本地时间 `yyyy/MM/dd HH:mm:ss`）；`/newFolder`、`/delFolder`、`/delFile`、`/rename`（POST）、`/move`（POST）、`/upload`（multipart；`.zip` 解压，4096 项/512 MiB 上限并拒绝越界条目）；全部路径限制在根目录（含符号链接解析，删除/移动根目录 403、目标已存在 409、移入自身 400）；`StaticAssets` 兜底 `/`→`index.html` 与缺失 404 HTML，宿主注入 `pholix_js::embedded_assets()` 的 `js/lib/*.js`；`pholix-server::url::convert` 改写 `assets://`→静态资源、`proxy://`→`/proxy?`、`file://`→`/file/`，接入普通站点 `api`/`ext`、JS 插件下载与 `init`/`url`（缓存键仍用原地址）、`parse.url`、直播源/直播地址/EPG 与封面台标；`Response` 增 `FileBody` 流式正文与 `HEAD` 不发正文；6 个 local 测试 + 2 个 url 测试 + 1 个 TCP 流式/HEAD 测试；wasm check、clippy、arch-check 通过 |
| 4.3 | 投屏（DLNA 发送） | 完成（发送端） | `pholix-dlna`：SSDP 搜索（渲染器 ST，2s）、`LOCATION`/`USN` 解析去重、设备描述 `friendlyName`、按服务类型解析 `AVTransport`/`RenderingControl` 控制地址（相对路径补全）、`SetAVTransportURI`/`Play`/`Pause`/`Stop`/`Seek` 与 `GetVolume`/`SetVolume` 信封、参数转义、Fault 描述提取；27 个 crate 测试；设置页「投屏到设备」→ 后台发现 → 投屏页设备列表（可点击）→ 点击发送当前剧集并读取初始音量，投屏页每 2s 轮询远端 `GetPositionInfo` 显示进度，±10 秒跳转以远端进度为基准并夹在总时长内；投屏地址经本地 `MediaProxy` 注入 `Referer`/`Cookie` 等起播请求头，支持 `Range`/`HEAD` 按块转发；Android 模拟器实测设置页→投屏页（无渲染器时显示「没有找到可投屏的设备」，截图 `docs/evidence/android-cast.png`）；接收端见 4.3c；插件自定义输入流见 `crates/pholix-dlna/PORTING.md` |
| 4.3a | DLNA 接收端协议层 | 完成（协议层） | `pholix-dlna::renderer`：MediaRenderer 描述、三份 SCPD、SSDP 响应/通告、`SOAPACTION` 解析、传输/音量状态机、`GetTransportInfo`/`GetPositionInfo`/`GetMediaInfo`/`GetProtocolInfo`/`GetVolume`/`GetMute` 与 UPnP Fault；14 个 crate 测试；入站 HTTP/UDP 与播放器事件待接 |
| 4.3b | DLNA 接收端宿主 | 完成（HTTP/SSDP 层） | `pholix-dlna::host`：`HostConfig`/`handle` 分派描述、SCPD、SOAP 控制与事件订阅（Fault 500、缺头 400、未知 404）；`start` 绑定 HTTP、`local_ipv4`、SSDP 线程响应 M-SEARCH 并发 `alive`/`byebye`；`pholix-server` 新增 `serve_on`/`serve_listener`；6 个宿主测试（含真实 TCP 描述请求）；设置页开关与播放器命令消费待接 |
| 4.4 | 网页遥控 | 完成（局域网按键 + 进度 + 音量 + 倍速 + 字幕轨/弹幕源切换） | `pholix-remote`：`0.0.0.0` 随机端口 HTTP 服务，启动返回带 token 的地址；`/` 内嵌移动端页面，`/remote/key` 把 up/down/left/right/enter/back/play/next/prev/fwd/rew 转成宿主 `KeyEvent` 走物理按键同一路径，`/remote/seek?t=<毫秒>` 夹取到媒体时长后跳转，`/remote/volume?v=<0-100>` 直接设音量，`/remote/speed?r=<0.25-4>` 设倍速并写回偏好，进度条/音量条/倍速条拖动期间不被轮询覆盖、松手提交、直播禁用进度但音量与倍速常开；`/remote/status` 返回标题/页面/海报地址/播放状态/进度/音量/倍速；`/remote/subtitle-track`、`/remote/danmaku-track` 切到下一字幕轨/插件弹幕源，状态 JSON 的 `subtitleTrack`/`danmakuTrack` 回显「字幕轨 2/3」「弹幕源 1/2」，遥控页底部两个按钮同步；播放页也新增「弹幕源 N/M」按钮，与遥控命令走同一 `cycle_danmaku`；遥控页头部展示当前海报；token 不符或设置页「网页遥控」关闭均 403，关闭后服务与地址保留；设置页第 13 行开关落 `settings.json`，开启后状态行显示 `http://<LAN IP>:<port>/?k=…`；7 个 crate 测试（含真实 TCP seek/volume/speed/track）+ 11 个 settings 测试 + 2 个根测试（切换与状态回显）；`/remote/info` 返回产品名/版本/`device`（OS + 架构）/宿主 OS/CPU/`buildType`，TV `device.js` 所需的 `device`+`version` 齐备；`/log/info` 返回宿主最近 200 条日志（旧→新，JSON 转义），遥控页底部日志区每 5 秒刷新并滚到最新；日志来源为错误、起播、遥控命令与插件 console（每帧经 `pholix_js::take_plugin_logs` 汇入，桌面）；无鉴权对（局域网拿到完整 URL 即可操作）；海报直接引用站点地址，不走本机代理 |
| 4.4b | 遥控海报字节代理 | 完成 | `/remote/artwork?k=` 由服务端取 `Status.artwork` 并回传字节（8 MiB 上限、透传 `image/*`、失败 502、空地址 404、`no-store`）；页面 `<img>` 改走本机代理并用海报地址 cache-bust；`artwork_is_proxied_with_the_upstream_content_type` + 页面 JS `bun build` 通过 |
| 4.4e | `getUserAgent`、默认 UA 与自定义 UA | 完成（无真机 E2E） | `pholix_net::DEFAULT_USER_AGENT` 为默认值，`set_user_agent`/`user_agent` 全局覆盖；原生 HTTP 客户端在配置未显式给 UA 时使用当前 UA，封面请求也改用它；`pholix-js` 的 `host.getUserAgent()` 走宿主处理器并动态读取当前 UA；设置页第 27 行「自定义 UA」打开单行编辑器（空串恢复默认），保存后立即生效并落 `settings.json`；`user_agent_override_round_trips_and_resets`、`user_agent_row_opens_editor_and_summarizes_override`、`user_agent_override_is_applied_and_reset`；headless `ua` 场景（`ua-field [24,79.25,912,24]`，截图 `docs/evidence/ua-dark.png`）；Web 只能记录，浏览器禁止改 `User-Agent` 头 |
| 4.4d | 遥控播放快照与控制 | 完成（token 保护） | `/media?k=` 返回 TV 播放快照 `state/speed/duration/position/url/title/artist/artwork`，无播放器回 `{}`；`/action?do=control&type=` 映射 play/pause/stop/prev/next/replay 到新的 `Command::{Play,Pause,Stop,Replay}`，宿主直接 `play/pause/seek(0)`；`repeat` 与 refresh/setting/file/cast/danmaku/sync 回 501，不静默成功；`do=push&url=` 与 `do=search&word=` 经独立 `Action` 通道交给宿主，前者校验 HTTP(S) 地址后直接起播（标题「推送播放」），后者带关键词打开搜索页并立即搜索；`Status` 增 `artist/url/hasMedia`；3 个 crate 测试（快照、控制映射与拒绝、push/search 校验） |
| 4.4f | 遥控发送弹幕 | 完成（无真机 E2E） | `/action?do=danmaku&text=` 经 `Action::Danmaku` 交给宿主：去空白非空、无控制字符且 ≤500 字符，失败 400、通道断开 503；`pholix-danmaku::parse_inline` 解析 `[时间,模式,字号,颜色]文本`（模式 1/4/5/6、字号 1..=96、24 位颜色，非法前缀按整串普通弹幕，空正文拒绝）；宿主只在播放页且有播放器时把时间改为 `clip.time()` 后有序插入（裁掉 120 秒前与超 2000 条旧项）并重算轨道、写日志；新增模式 6 反向滚动（与正向镜像）；遥控页底部表单可选模式/大小并发送；测试 `inline_danmaku_parses_style_prefix_and_falls_back_to_plain_text`、`action_push_and_search_validate_and_reach_the_host`（含 503）、`inline_danmaku_inserts_at_playback_time_and_prunes_old_entries`、`reverse_danmaku_mirrors_the_forward_travel`；页面脚本 `node --check` 通过，wasm check 通过 |
| 4.4g | 单集循环 | 完成（无真机 E2E） | `Command::{Repeat,ToggleRepeat}`：`/remote/repeat?on=0|1` 与 `/action?do=control&type=repeat`；宿主 `repeat_one` 同步播放器 `set_looping`，新起播沿用，播完从头重播且不触发自动下一集；`Status.repeatOne` 随状态 JSON 下发，遥控页新增「循环：开/关」按钮；1 个根测试 `repeat_one_toggles_once_per_state_change` + remote 控制/开关/状态断言 |
| 4.4h | 遥控刷新当前内容 | 完成（无真机 E2E） | `/action?do=refresh&type=<home|live|detail|player|category|danmaku|subtitle>` 经 `Action::Refresh(Refresh)` 交给宿主；`home` 可选 `siteKey`，`danmaku`/`subtitle` 必须带 `path`，未知类型或校验失败 400、通道断开 503；宿主按当前页刷新：首页重拉站点、直播重读源并重建 EPG、详情重拉详情、播放重起当前剧集/地址、分类重拉第一页、弹幕替换并重载识别到的源、字幕追加并启用受支持的 HTTP(S) 字幕（本机文件仍走选择器）；3 个根测试（无上下文忽略、按 siteKey 切站、拒绝未知弹幕/字幕源）+ remote 断言；wasm check、clippy、arch-check 通过 |
| 4.4i | 遥控填写字幕站密钥 | 完成（无真机 E2E） | `/action?do=setting&name=&text=` 经 `Action::Setting` 交给宿主：`name` 必填（≤100、无控制字符），`text` 非空（≤4096、无控制字符），失败 400、通道断开 503；`SubtitleKeysState::apply_setting` 按 `subdl`/`opensubtitles`/`subsource`/`assrt`（忽略大小写）替换密钥并标记保存，宿主仅在密钥页打开时接受，`poll_keys` 随即落盘并返回设置页；2 个 settings 测试 + 1 个根测试 + remote 断言；wasm check、clippy、arch-check 通过 |
| 4.4j | 遥控打开本机字幕 | 完成（桌面单测） | `/action?do=file&path=` 经 `Action::File` 交给宿主：`path` 非空、无控制字符、≤4096，失败 400/503；宿主仅播放页读取字幕扩展名文件（≤8 MiB、UTF-8/GBK）并挂为本地字幕轨；`.apk` 提示当前平台不支持安装，其它扩展名提示仅支持字幕；Web 不读本机文件；1 个根测试 + remote 断言；wasm check、clippy、arch-check 通过 |
| 4.4k | `/action` POST 表单兼容 | 完成 | `pholix-server::parse_form` 复用查询串解码；遥控分发在 POST `/action` 时把 `application/x-www-form-urlencoded` 正文合并进查询参数（正文覆盖同名查询），token 可放表单，非表单正文 400、缺 token 403；GET 路径不变；1 个 server 测试 + 1 个 remote 测试；wasm check、clippy、arch-check 通过 |
| 4.4l | 遥控页更多操作面板 | 完成（页面脚本检查） | 内嵌页在弹幕表单下新增可折叠「更多操作」：搜索（`do=search`）、推送播放（`do=push`）、刷新目标选择（`do=refresh`，首页/分类/详情/播放/直播）、字幕站密钥（`do=setting` + 站点下拉）、本机字幕路径（`do=file`），统一经 `act()` 调 `/action` 并刷新日志；`page_exposes_the_action_forms` 断言表单节点；页面脚本 `node --check` 通过 |
| 4.4m | 遥控接收投屏 | 完成（桌面单测） | `/action?do=cast&history=&device=&config=` 经 `Action::Cast` 交给宿主：`history` 必填 ≤256 KiB、`device` ≤16 KiB、`config` 只校验 ≤2 MiB，失败 400/503；`parse_cast_history` 从 TV History JSON 取片名/剧集/海报/地址/进度/站点键，要求 HTTP(S) 地址；宿主按站点键复用请求头，清掉旧详情与历史键后带进度直接起播，`config` 不切换当前配置；1 个根测试 + remote 断言；wasm check、clippy、arch-check 通过 |
| 4.4o | 遥控同步发送方向 | 完成（桌面单测） | 复刻 TV `Action.sendSync`/`post`：`/action?do=sync&mode=2`（或 mode 0 带 `device`）解析 Device JSON 的 http(s) `ip` 并发送 `Action::SyncSend`；宿主读取本机库组装表单（历史：`config` + `targets`；收藏：`targets` cid 对齐配置 id=1 + `configs`），后台 POST 到 `device/action?do=sync&mode=0&type=<history|keep>[&force=true]`，要求 200 且正文 `OK`，结果写日志/错误；`pholix-net::options::form_encode` 复用 form-urlencoded；1 个 net 测试 + 1 个 remote 测试 + 2 个根测试；wasm check、clippy、arch-check 通过 |
| 4.4n | 遥控接收历史/收藏同步 | 完成（桌面单测；发送见 4.4o） | `/action?do=sync&type=<history|keep>&mode=<0|1>&force=true&targets=…` 经 `Action::Sync` 交给宿主：缺 type/targets 或 mode 非法 400，通道断开 503，成功回 `OK`；宿主解析 TV History/Keep JSON 数组，`force` 清空后合并，历史只保留较新 `createTime`，写日志并清空页面缓存；1 个根测试 + remote 断言 + 2 个存储测试；wasm check、clippy、arch-check 通过 |
| 4.4c | 遥控日志接口 | 完成（应用级） | 根包 `logs: VecDeque` 上限 200，`set_error`/起播/遥控命令写入；`Status.logs` 随快照下发，`/log/info?k=` 校验 token 与开关后返回 `{"lines":[...]}`；页面 `#logs` 展示最近 80 条；`log_info_returns_escaped_lines_and_requires_the_token`、`remote_logs_keep_the_newest_entries`；插件 console 进同一队列（`plugin_logs_are_drained_by_the_host`） |
| 4.3c | DLNA 接收端接入 | 完成（桌面） | 设置页「接收投屏」开关（`Settings.cast_receive`，落 `settings.json`）；开启启动 `pholix-dlna::host`，每帧消费 `Renderer`：URI 起播、Play/Pause/Stop 控制播放器、Seek、音量/静音双向同步，回填进度/时长/音量；关闭停止 SSDP 并 byebye；headless `settings-dark` 布局含新行（`接收投屏 关`）；62 个根测试；Web 无 UDP 不启动；GENA 事件已支持（`SUBSCRIBE`/`UNSUBSCRIBE` + `NOTIFY`，传输状态/URI/时长/音量/静音去重推送）；渲染器 UDN 首次启动生成并落 `settings.json`，同网多实例不再共用固定 UUID |

## M5 任务表

| # | 任务 | 状态 | 证据 / 备注 |
| --- | --- | --- | --- |
| 5.1 | `/cache` 持久键值 | 完成（桌面/Android/iOS 构建） | `pholix_server::cache::CacheStore`：`<data>/cache.json`，`do=get\|set\|del`、`rule`/`key`/`value`，规则 ≤64、键 ≤256、值 ≤1 MiB，临时文件替换；宿主 `/proxy` 服务路由 `/cache`；2 个 crate 测试（落盘重开、路由参数校验）；缺鉴权与 `/action` 等其余路由 |
| 5.2 | `/download` 后台下载任务 | 完成（桌面单测） | 复刻 TV `Fetch.java`：`pholix-server::download::DownloadManager` 提供 `/download/start|status|pause|resume|cancel`（仅 POST）；单任务下载，`start` 冲突 409，状态 JSON `{id,name,path,state,total,downloaded,speed,error}` + `no-store`，临时文件 `.tv-downloads/<id>.part` 完成后改名，暂停保留、恢复用 `Range`（206 追加/200 重下）、取消删除，`status` 可不带 id 其余必须匹配；参数/URL/文件名校验 400、目录不存在 404、无任务 404、HTTP 非 200/206 或网络错误进入 `failed` 带 `error`；宿主 `ensure_proxy_server` 路由 `/download/*`；3 个 crate 测试（完整下载与状态字段、暂停续传与取消、校验与失败）；wasm check、clippy、arch-check 通过 |

## M6 任务表

| # | 任务 | 状态 | 证据 / 备注 |
| --- | --- | --- | --- |
| 6.1 | Web PWA 与离线缓存 | 完成（构建 + 静态资源校验） | `packaging/web/manifest.webmanifest`（standalone、192/512 图标、主题色）、`sw.js`（版本淘汰、skipWaiting/claim）、`index.html` 注册 SW 并带 manifest/主题/apple 图标；`rune.toml [rune-pkg.web] assets` 让 rune-pkg 把清单/SW/图标复制到 `dist/web`（本仓 `ander` 工具升级 `d8d554a`）；SW 只缓存导航与静态扩展名，`/proxy`、`/cache`、`/remote` 与媒体流直连，避免把大文件/Range 请求写进缓存；`init()` 完成与 `load` 时按 `performance` 资源清单预缓存本次加载的 wasm/JS/字体，首个会话后即可离线；`rune-pkg wasm` 产物含四个文件，index 引用正确；`node --check sw.js`、内嵌 boot JS 检查通过；浏览器不可用，未做真机 E2E |

## 剩余任务盘点（2026-12-23）

### 阻塞（平台/上游缺口，不计入可推进）

- `0.11` 桌面 GPU 媒体出画：本机 macOS 12 < Rune Metal 要求的 macOS 13，待 macOS 13+ 机器复测 `--scene media`。
- `3.1a` iOS 媒体播放：Rune 媒体后端无 iOS 实现。
- `3.4b` 网页解析（JX type 0/2/3/4）：Rune 全仓无 WebView，替代路径为宿主 WebView 桥或外部浏览器回填。
- `crates/units/json` 的 `record`：Android/Gson 依赖无法在主机 JVM 编译，`diff`/`gate` 未运行。

### 可推进（按建议优先级）

1. 字幕：字幕导出/外部字体；OpenSubtitles 限流与 token 刷新；字幕站排序偏好（当前固定顺序）；字幕翻译/OCR。
2. 播放：多音轨（需 Rune 媒体轨道 API）；YouTube/迅雷/TVBUS 宿主；外部播放器。
3. 遥控：`/remote` 与 `/remote/key` 的 POST 兼容形态；配对码/多用户鉴权；WebSocket 推送（当前 2s 轮询）。
4. JS 插件：回调式 `onDialogAction`、按插件配额；`pholix-danmaku` 播放页内弹幕搜索对话框。
5. wasm 体积：`dist/web/pholix_bg.wasm` 约 22 MB，超 12 MB 预算（`docs/tv-rust-rewrite-plan.md` §8.5）。
6. 其他：i18n、深链/分享/更新器、Python/Node/JAR 插件运行时（当前空壳）；`pholix-server` 其余路由（`/media`、`/image`、`/action`、`/parse`、`/screenshot`、`/ocr`、`/spider`、分块上传 `/upload/start|chunk|finish`）。
