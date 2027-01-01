# 计划书：数据源全流程可用（解析 → 分类 → 抓取 → 播放）

判定标准：**在真机上，79 个配置源里每个能加载的源，用户都能完成「选源 → 看分类 → 进列表 → 进详情 → 播放」。** 电视端额外要求遥控可达、布局自动切换。

本计划先对齐 FongMi（`../TV`）的产品结构：**片源名就是首页标题，点它切源**。这是本次交互的主轴。

## 一、已查实的事实（写计划前核对过代码，不是推测）

| 事实 | 锚点 |
| --- | --- |
| 首页页头标题写死「首页」 | `features/home/src/lib.rs:634` 传 `t!("home.title")` 给 `page_with_toolbar` |
| 分类标签条末尾有「按片源」入口 | `features/home/src/lib.rs:662-671`，`Tap::OpenBrowse` |
| 分类页多片源时显示片源胶囊 | `src/app/view.rs:610-635`，`Tap::BrowseSite(index)` |
| 切源只重拉分类页，不重拉首页聚合 | `src/app/actions.rs:381 open_browse_site`（本轮已修：追加 `start_home_feed()`） |
| 启停片源不重拉首页聚合 | `src/app/actions.rs:466 apply_source_filter` 只改 `home.set_sites`（待修） |
| 首页分类的「加载更多」缺入口 | `src/app/actions.rs:1093 load_more()` 已支持 `Screen::Home && active_tab>0`，但首页视图没有按钮/哨兵 |
| 直播解析是独立纯库 | `crates/pholix-live/src/config.rs`（`from_object`/`from_text`） vs FongMi `api/config/LiveConfig.java` + `api/parser/LiveParser.java` |
| 全屏走 Rune 桥 | `src/app/core.rs:41 set_player_fullscreen` → `tx.set_full_screen()`；Android 系统栏是否隐藏需真机验证 |
| 网盘登录弹窗已支持二维码 | `src/app/dialog_state.rs:91-126`（`qrcode` 字段 → `qrcodegen`） |
| 平台 WebView 已存在 | `crates/pholix-platform/src/webview.rs`、`crates/pholix-webview/src/lib.rs` |
| DoH 只在配置层,设置页无入口 | `crates/pholix-core/src/config.rs:284`；`src/catalog.rs:3050` 明确「配置里的 `doh` 不自动启用」 |

## 二、需求 → 批次（按「用户可感知」排序，不按代码位置排序）

### P0 一致性（已定位根因，改动小，当轮可验）

1. **切源 ⇒ 首页聚合作废**（已修 `open_browse_site`，单测绿）
2. **启停片源 ⇒ 同样作废重拉**（`apply_source_filter`）
3. **首页标题 = 当前片源名，点击即切源**（对齐 FongMi；无当前源时回落「首页」）
   - 交互：点标题 → 分类页（现有 `OpenBrowse` 目标复用作切换面板），不再需要末尾「按片源」胶囊
   - 验收：首页标题节点文案等于当前源名；点击发出 `OpenBrowse`

### P1 交互修正（用户点名的三个「点了没用/点了不如预期」）

4. **继续观看卡：卡身 → 详情页，播放角标 → 立即续播**
   - 现状：整卡 `Tap::HomeHistory` 直接续播，角标是装饰
   - 新增独立角标点击目标（`Tap::HomeHistoryResume`），角标 ≥44pt 且可独立聚焦（电视）
5. **分类页点分类必须有结果**：补行为测试锁定「点分类 → 发分类请求/进列表」，若已通则是可见反馈缺失（标题带源名 + 选中态）
6. **首页分类网格加载更多**：底部「加载更多」按钮 + 触底哨兵，接 `load_more()`；聚合平摊与去重沿用 `CategoryFeed`

### P2 播放器（一个功能的三面，一起改）

7. **全屏隐藏系统栏**（Android 真机验证 `set_full_screen` 生效）
8. **退出全屏继续播放**（若现状为暂停则改为续播；单测锁行为）
9. **双击画面 → 自动全屏**（`Tap::PlayerSurface` 双击判定，键盘/遥控不受影响）

### P3 直播与登录

10. **直播源加载失败**：逐层对比 `pholix-live` 与 FongMi `LiveParser`/`Decoder`/`BaseConfig.load`，差在哪一层（解码/字段名/文本解析/重定向），写失败测试再修
11. **网盘登录双入口**：保留扫码，新增「在应用内登录」（`pholix-platform::webview` 载入登录 URL，回传 cookie）
12. **DoH/DNS 文案**：要么在设置页增加 DoH 入口，要么删掉二维码下的提示；二选一，不留第三种状态

### P4 引擎与矩阵（持续，按批次收敛）

13. **JAR/DEX 运行时补全**（Android 100% 目标，其他平台尽量）：ART 桥缺失符号按真机日志逐条补齐
14. **79 源矩阵回归**：`bash scripts/sources-matrix.sh`，每批修复后跑一次，记录 before/after
15. **电视（a7）**：真机验证遥控/布局自动启用，不靠推断

## 三、工作方式（每批都这么走）

1. 先写会失败的测试（行为级：用户可见结果），确认它因预期原因失败
2. 最小改动让测试过
3. 跑本 crate 测试 + `cargo clippy -p <crate> --all-targets -- -D warnings` + `cargo fmt --check`
4. 打包安装到荣耀真机，走一遍用户路径，截图存证
5. 一个小批一个提交（why/what/how proven），推送 `main`

## 四、执行状态（滚动更新）

| 项 | 状态 | 证据 |
| --- | --- | --- |
| P0-1 分类页切源作废首页聚合 | 完成 | `switching_browse_source_invalidates_the_home_feed` |
| P0-2 启停片源作废首页聚合 | 完成 | `toggling_a_source_invalidates_the_home_feed` |
| P0-3 首页标题 = 片源名且可点击切源 | 完成 | `header_title_shows_the_active_source`、`tapping_the_page_title_opens_the_source_picker`；标签条末尾「按片源」胶囊已删除（重复入口） |
| P1-4 继续观看卡点击反转 | 完成 | `home_history_card_opens_detail_while_badge_resumes`（卡进详情 / 角标续播）、`history_strip_renders_and_desktop_hides_the_tv_clock`（角标独立可点）；角标改为常显，不再依赖 hover 揭示 |
| P1-5 分类页点分类的可见反馈 | 完成 | 标题改为 `BrowseState::title()`（多片源也带当前片源名）；`tapping_a_category_chip_opens_the_list` 证明点击确实进列表（此前「没作用」是分类名相同 + 标题无线索）；`browse_title_names_the_current_source` 锁住标题来源 |
| P1-7 历史页卡面/角标规则统一 | 完成 | `history_card_opens_detail_while_badge_resumes`；`open_record_detail` 为首页与历史页共用入口 |
| P1-6 首页分类网格加载更多入口 | 完成 | 列表/首页分类底部新增显式「加载更多」（`list-more-button` → `Tap::ListMore` → `load_more()`），滚动哨兵保留；`scrolling_near_the_end_auto_loads_the_next_page` 覆盖 |
| P2-9 双击画面自动全屏 | 已存在 | `app::tests` 的「双击画面进入全屏」用例（`rt.pointer_down/up` 两次 → `player_fullscreen`） |
| P2-7 全屏隐藏系统栏 | 已实现，待真机确认 | `pholix_platform::android::set_system_bars_hidden`：API 30+ 走 `WindowInsetsController.hide(systemBars|displayCutout)`，26–29 走 `setSystemUiVisibility`；Rune 宿主本身只做边到边布局，不隐藏系统栏（查 `RuneActivity.kt` 的 `configureEdgeToEdge` 确认） |
| P2-8 退出全屏继续播放 | 待真机复现 | 代码里没有任何「退出全屏即暂停」的路径（`set_player_fullscreen` 只改状态与窗口）；需真机日志确认是否由 Android 侧行为引起 |
| P3-10 直播加载失败 | 待做 | — |
| P3-11 网盘 WebView 直登 | 待做 | — |
| P3-12 DoH/DNS 文案 | 待做 | — |
| P4 引擎与矩阵 | 持续 | — |

**已发现的既有失败（与本计划无关）**

1. `compact_home_search_shortcut_follows_the_search_box_visibility`：已在 HEAD 上 `git stash` 复现，确认不是本计划引入（滚动后 `search_hidden()` 不翻转）。
2. `history_toolbar_sorts_groups_and_fuzzy_searches`：跨月边界才失败——用 `now` 与 `now - 一天` 假设「今天和昨天同月」，1 月 1 日必然分成两组以上。测试本身依赖挂钟月份，需要在后续批次里换成固定日期。

## 五、新增发现（滚动更新，待排期）

| 编号 | 问题 | 影响 | 来源 |
| --- | --- | --- | --- |
| N1 | 首页搜索框滚出视口后 `search_hidden()` 不翻转，页头搜索快捷图标不出现 | 用户可见：滚走搜索框后少了入口 | `compact_home_search_shortcut_follows_the_search_box_visibility` 在 HEAD 上稳定失败；滚动坐标已确认变化（98 → -222），观察器未回调 |
| N2 | `history_toolbar_sorts_groups_and_fuzzy_searches` 用挂钟月份假设「今天和昨天同月」 | 每月 1 日必失败，门禁噪音 | 本日（1 月 1 日）实跑失败 |
| N3 | 历史页卡片与角标仍是同一动作（续播） | 已按你的决定统一：卡面进详情、角标续播，与首页同一规则 | `history_card_opens_detail_while_badge_resumes` |
| N4 | 分类页标题的「实际渲染文本」自动化只能断言来源字符串 | 视觉层需真机截图确认 | 本机无文本查询 API，`a11y` 角色查询对纯文本不生效 |
| N5 | 首页标题改成片源名后，无片源时回落「首页」 | 首屏空态用户仍认得出是首页，但需要在真机上确认观感 | 本轮实现 |

## 六、风险

- **切源重拉会短暂清空首页**：接受（这是正确语义）；必须给加载态，否则像「内容没了」
- **首页标题变源名**：旧用户的「首页」心智会被打断；回落文案与图标保证仍认得出是首页
- **双击全屏**：与单击显隐控件冲突；判定窗口 300ms，且只在画面上，不在控件上
- **WebView 登录**：各网盘 cookie 域不同；先做「能登录能拿到 cookie」的最小闭环，不做通用注入
- **直播**：FongMi 支持 `csp_`/`js` 等多种 live api；pholix 若只支持文本源，先补最常见的两类，其余写缺口
