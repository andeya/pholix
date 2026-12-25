# TV → Pholix UI 对齐清单（页面 / 组件拆解）

> 目的：以旧项目 FongMi/TV 的 UI 资源与 Activity 为设计基准，逐页、逐组件对照 Pholix 当前实现，
> 记录已对齐项、有意改进与剩余缺口。设计值只从 TV 源码提取，不凭记忆。
>
> 基准：TV 只读仓库 `src/TV`（`app/src/main/res` 91 个 XML、`app/src/leanback/res` 113 个布局、
> `app/src/mobile/res` 120 个布局）；Pholix 当前实现 `features/*`、`crates/pholix-ui`、`src/app/view.rs`。
>
> 盘点工具：`rust-anything analyze` 对 TV UI 源码的盘点结果（逻辑 unit 视角）：
>
> | 范围 | 源文件 | LOC | unit | ready | caution | blocked |
> | --- | --- | --- | --- | --- | --- | --- |
> | `app/src/leanback/java`（TV 大屏 UI） | 101 | 11,802 | 9 | 3 | 6 | 0 |
> | `app/src/mobile/java`（手机 UI） | 105 | 11,178 | 10 | 4 | 6 | 0 |
>
> `rust-anything` 的 Java 分析以 import/导出/状态为线索，UI（XML 布局与 Activity 视觉）不在其 unit 内；
> 因此本清单以 `rust-anything` 的文件/规模盘点为底，再用 TV 的 `res/layout`、`res/drawable`、
> `res/values/styles.xml` 与 Activity/Presenter 源码做视觉契约的逐项对照。

## 1. 设计 token（TV 资源 → Pholix）

来源：`app/src/main/res/values/colors.xml`、`app/src/leanback/res/values/styles.xml`、
`app/src/leanback/res/drawable/shape_*.xml`、`app/src/leanback/res/layout/*.xml`、
`app/src/leanback/java/com/fongmi/android/tv/Product.java`、`bean/Style.java`。

| TV 设计值 | 来源 | Pholix 落点 |
| --- | --- | --- |
| 黑/白透明度阶梯（`black_20/40/50/80/90`，`white_30/60/80`） | `values/colors.xml` | `pholix-ui/src/tv.rs` 的 `Palette`：`fill_normal=black_20`、`fill_focus=black_40`、`stroke_soft=white_30`、`ink_muted=white_80`、`ink_faint=white_60` |
| 页面底色 `#141218` | `colors.xml`（`splash_background`） | `tv::Palette::screen`；`theme::page_background` 与页面根使用 |
| 圆角 4 / 8 / 28dp | `shape_item_*` 4、`shape_vod_name` 8、`shape_controller`/`shape_chip_round_*` 28 | `tv::RADIUS_ITEM/CARD/SHEET` |
| 焦点描边 1.5dp 白 | `shape_item_focused.xml`、`shape_chip_round_focused.xml`、`shape_vod_focused.xml` | `tv::FOCUS_STROKE` + `Palette::focus_width` |
| 普通/reset 描边 1dp `white_30` | `shape_button_normal.xml` | `tap_button` 的 `.border(1.0, pal.stroke_soft)` |
| 页边距 24dp、纵向间距 16dp | `activity_home.xml`、`activity_setting.xml`、`Product.getSpec` 的 16dp 卡片间距 | `tv::PAGE_PAD`、`tv::PAGE_GAP`、`content_column()`、`poster_grid`；手机竖屏 `PAGE_PAD_COMPACT=16` |
| 标题/分节 24sp | `activity_home.xml`（24sp）、`adapter_header.xml`（24sp） | `tv::title_style`、`tv::section_style` |
| 正文/标签 16sp，说明 14sp，设置标签 18sp | `adapter_type/flag/episode.xml`、`adapter_site.xml`、`activity_setting.xml` | `tv::body_style`、`tv::label_style`、`tv::setting_style` |
| 海报默认比例 0.75（3:4 竖版） | `Style.rect()`（`new Style("rect", 0.75f)`） | `tv::POSTER_ASPECT = 0.75`；`poster_metrics()` 按列数与间距算卡片宽/封面高 |
| 卡片角标：年份/站点左上、备注右下、名称条在下 | `adapter_vod*.xml` + `shape_vod_year/site/remark/name.xml` | `vod_card` + `card_badge`；`PosterCard{title,remark,year,site,cover}` |
| 首页功能方块 100×100、工具栏标志 48dp | `adapter_func.xml`、`activity_home.xml` | `tv::TILE_SIZE`/`LOGO_SIZE`、`function_tile`、`tv_toolbar`/`page_with_toolbar` |
| 频道台标 48×36、行内序号 | `adapter_channel.xml` | `tap_row_with_icon`（48×36）与 `features/live` 的 `01  CCTV1` 行 |

TV 只有深色主题；Pholix 保留深/浅两外观：深色直接用 TV 透明度阶梯，浅色把白色换成墨色
（`#18161c`）、黑色叠层换成 5%–12% 墨色叠层，保证焦点描边与正文对比度。

## 2. 页面拆解与对照

| # | TV 页面（leanback / mobile） | TV 结构 | Pholix 对应 | 第二轮状态 |
| --- | --- | --- | --- | --- |
| 1 | `HomeActivity`（`activity_home.xml`、FuncPresenter/HeaderPresenter/HistoryPresenter/VodPresenter） | 工具栏（logo 48 + 标题 24sp + 时钟）+ 功能方块行 + 历史行 + 推荐行（`Style.rect` 0.75 海报墙） | `Screen::Home` + `features/home`（站点选择改为中心入口）；`Screen::Browse/List` 承接首页推荐流 | **已对齐（站点入口为有意差异）**：TV 工具栏（48pt logo + 24sp 标题 + 24sp 时钟 `home-clock`，每秒刷新；取证场景冻结）；5 个功能入口 100×100 方块；「最近观看」横条（`home-history`，最多 8 条、封面流水线、点击 `Tap::HomeHistory` 直接续播、`player_back=Home`）；站点卡 TV 海报卡 + 「点播源」分节。站点首页推荐流仍走 Browse/List 两屏 |
| 2 | `VodActivity`（`activity_vod.xml`：`TypeAdapter` 横排分类 + `ViewPager` 内容；`TypeFragment/FolderFragment`） | 顶部分类标签 + 每分类一个可切换页面的海报墙 | `Screen::Browse`（分类/筛选，`features/browse`）+ `Screen::List`（`features/list`） | **已对齐视觉**：分类/筛选用 TV 4dp 标签网格；列表改 3:4 TV 海报卡（年份 + 备注角标、名称条、1.5dp 焦点描边、固定列宽左对齐）；分类与列表仍是两屏（见 §4） |
| 3 | `VideoActivity`（`activity_video.xml`、`FlagAdapter/EpisodeAdapter/QualityAdapter/PartAdapter`） | 左上 16:9 视频预览（400×225）+ 右侧片名 24sp/备注/站点·年份·地区·类型/导演/演员 + 详情·收藏·换源动作行 + 线路/选集横向网格 | `Screen::Detail` + `features/detail` | **已对齐**：无标题骨架 `page_bare` + 16:9 `detail-preview`（宽屏 400×225、手机按屏宽，封面填充 + ▶ 播放叠层，点击播放当前剧集）+ 信息区（标题/备注/元数据/演职员/简介）+ TV 动作胶囊（收藏 + 详情/收起）+ 线路/剧集 4dp 标签网格 |
| 4 | `SearchActivity`（`activity_search.xml`：左侧 7 列软键盘 + 搜索框 + 右侧记录/热词列表） | 大字号搜索框、软键盘、搜索记录、热词 | `Screen::Search` + `features/search` | **已对齐**：宽屏左栏 24pt 搜索条 + TV 40×40 软键盘（A–Z/0–9、←/→/退格/清空/搜索、20 字符上限、注音键盘切换并落盘 `Settings.search_zhuyin`）；右栏/手机单栏显示结果三列角标海报卡、搜索记录（9 条去重置顶、点击即搜）与热词/联想词（360kan 热词 + 爱奇艺 suggest 后台拉取、解析 `data[].title/name/word`、热词缓存 `Settings.hot_words`、输入变化后按查询丢弃旧结果）；输入变化后旧结果不再误开，Enter 重搜 |
| 5 | `LiveActivity`（`activity_live.xml`：播放器 + `view_control_live` + 三列叠加列表 group/channel/epg） | 视频底层 + 分组列 + 频道列（序号/台标/名称）+ 节目单列 + 直播控制条 | `Screen::Live`（`features/live`）+ `Screen::Epg`（`src/app/library.rs`）+ `Screen::Player` 直播态 | **已对齐**：宽屏分组列（200pt，点击直选 `Tap::LiveGroupAt`）+ 频道列（56pt 行、48×36 台标、两位序号、节目名、焦点描边）+ 节目单列（280pt，`ProgramPreview` 时间/标题、正在播高亮，随频道/分组/EPG 刷新）；手机竖屏隐藏分组/节目单列；直播控制条在 `Screen::Player` 的叠加控制层（上一频道/下一频道/暂停/续播） |
| 6 | `CollectActivity` / `KeepActivity`（`activity_collect.xml`、`activity_keep.xml`、`adapter_collect/keep`） | 收藏/历史的海报墙或列表行，带站点/年份/进度 | `HistoryState`/`FavoritesState`（`src/app/library.rs`） | **已对齐**：历史卡显示进度备注角标，收藏按 kind 分节并显示站点角标；空态/帮助文案 TV 化 |
| 7 | `SettingActivity` + `SettingPlayer/Danmaku/Preload/OutputActivity`（`activity_setting*.xml`、`SettingPanelViews`） | 18sp 标签 + 右侧值的设置行（`selector_item`），按播放/直播/输出/弹幕等子页拆分；工具栏图标 | `Screen::Settings` + `features/settings`（其余子页：`AudioEffect`/`VoiceSubtitle`/`Keys`/`SubtitleServices`/`TranslationServices`/`TranslationServiceEdit`/`ChatGptAccount`） | **已对齐主列表**：`setting_row` 改 TV 4dp 行（18sp 标签 + 16sp 弱化值，52pt 高）；不改 `Tap::Settings(row)` 下标的前提下插入 8 个 24sp 分节；子页沿用新原语 |
| 8 | `PlaybackActivity` + `view_control_vod/live` + `PlaybackDialog/VideoSetting/SubtitleSetting/SpeedSetting/DanmakuSetting/...` | 视频舞台（顶部标题/时钟、底部控制面板 28dp 圆角 `shape_controller`）+ 线路/选集/倍速/字幕/弹幕/音效/跳过/解码等浮层 | `Screen::Player`（`src/app/view.rs`）+ `Picker`/`AudioEffect`/`VoiceSubtitle`/`DanmakuSearch` + `features/player` | **已对齐**：舞台圆角 8；标题叠在画面顶部（20sp 白字 `player-title`），主播放控制（上一集/暂停续播/下一集 `player-controls`）叠在画面底部 56pt 渐变遮罩上，其余操作收进 28pt 圆角 `player-control-sheet` 深色底板；字幕白字叠在画面；保留全部既有元素键与首屏可见性 |
| 9 | `ModuleActivity`（`activity_module.xml`、`adapter_module`） | 模块列表 + 状态 + 缓存清理 | `Screen::Settings` → 插件页（`features/plugins`） | **已对齐**：插件行 `setting_row` TV 化，说明/崩溃/提示文案换行与弱化色 |
| 10 | `CastActivity` / `WebActivity` / `FileActivity` / `ExternalActivity` / `CrashActivity` | 投屏设备与控制、网页登录、文件选择、外部分享、崩溃日志 | `Screen::Cast`/`Web`/`Dialog`/`Update`（`src/app/cast.rs`、`dialog.rs` 等） | **沿用**：本轮未改交互，依赖共享原语获得 TV 行/标签样式；文件浏览器与崩溃页仍是缺口（见 §4） |
| 11 | 对话框族（`DialogHostLayout`、`BaseAlertDialog`、`BaseBottomSheetDialog`、`BaseSideSheetDialog`、`dialog_*.xml`） | 统一标题/操作区、底部圆角抽屉与全宽按钮 | `DialogState`（CatVod 插件对话框，`src/app/dialog.rs`）；设置类页面改为全屏页 | **沿用**：对话框通过共享原语更新；未逐对话框复刻（见 §4） |

## 3. 组件拆解与实现落点

| 组件 | TV 来源 | Pholix 原语/页面函数 | 状态 |
| --- | --- | --- | --- |
| 页面骨架（背景/壁纸/滚动/限宽/24dp 边距） | `activity_home.xml`、`View.wall` | `pholix_ui::page_with_background`/`page`/`page_bare`/`page_with_toolbar`、`content_column`、`page_root` | 完成 |
| TV 工具栏（48dp logo + 24sp 标题 + 右侧槽） | `activity_home.xml`（logo 48、title 24sp、clock） | `pholix_ui::tv_toolbar`、`function_tile` | 完成（时钟待接） |
| 功能方块 100×100 | `adapter_func.xml`、`FuncPresenter` | `pholix_ui::function_tile`、`features/home::menu_bar` | 完成（无图标资源，纯文字方块） |
| 海报卡（3:4 封面 + 年份/站点/备注角标 + 名称条 + 焦点描边） | `adapter_vod*.xml`、`shape_vod_*`、`Product.getSpec` | `pholix_ui::{vod_card, PosterCard, poster_card, poster_metrics, card_badge}` | 完成；无封面时以标题文字占位 |
| 海报网格 | `HomeActivity.addGrid`、`Style.rect` | `poster_grid`/`grid_of`（固定列宽、左上对齐、末行不拉伸） | 完成 |
| 列表行（封面/台标 + 标题 + 1.5dp 焦点） | `adapter_vod_list.xml`、`adapter_channel.xml`、`adapter_site.xml` | `tap_row`、`tap_row_with_cover`、`tap_row_with_icon`（48×36） | 完成 |
| 标签（分类/线路/剧集） | `adapter_type.xml`、`adapter_flag.xml`、`adapter_episode.xml`、`selector_item*` | `tap_chip`（4dp 圆角、`black_20/40`、选中 1.5dp 描边） | 完成 |
| 按钮/胶囊 | `shape_button_normal.xml`、`selector_button.xml`、`DialogButton` | `tap_button`（28dp 圆角、1dp `white_30`、14sp） | 完成 |
| 设置行 | `activity_setting.xml`、`selector_item.xml` | `setting_row`（18sp 标签 + 16sp 值，52pt） | 完成 |
| 分节标题 | `adapter_header.xml`（24sp） | `section_header` | 完成 |
| 搜索栏 | `activity_search.xml` + `shape_playback_search_bar.xml`（24dp 圆角） | `features/search` 的 `search-bar` + `text_input` | 完成（软键盘/热词待接） |
| 播放控制器面板 | `view_control_vod.xml` + `shape_controller.xml`（顶部 28dp） | `src/app/view.rs` 的 `player-control-sheet` | 完成（均匀 28pt 圆角，Rune 无单角圆角 API 时的等价取舍） |
| 封面角标 | `shape_vod_remark/year/site.xml` | `card_badge` | 完成 |
| 直播分组/源切换 | `adapter_group.xml`、`adapter_live.xml` | `features/live` 的 `live-bar` + `tap_chip` | 完成（三列列表见 §4） |

## 4. 剩余差异（有意取舍 / 非视觉功能）

UI 页面与组件对齐已收敛；以下条目是明确记录的有意差异或功能缺口，不再作为视觉对齐项：

1. **Home 站点入口**：TV 首页默认展示当前站点的推荐流；Pholix 的 Home 先做站点选择（`点播源` 分节），
   推荐流在 `Browse/List`。时钟与「最近观看」横条已对齐。
2. **Setting 单页分节 + 纯文字入口**：TV 拆成多个设置 Activity 并带 `ic_setting_*` 图标；
   Pholix 保留 8 个 24sp 分节的单页（跨端/键盘/Web 更易发现），不移植 Android Vector 图标。
3. **Player 控件常显**：TV 控件随计时隐藏；Pholix 叠加在画面底部并常显（触屏/键鼠更直接）。
   播放/暂停/上一集/下一集在叠加层，其余在下方控制面板。
4. **TV 图标资源**：`ic_*` 为 Android Vector drawable，Pholix 暂无对应位图资产；功能方块与按钮用文字/符号。
5. **非视觉功能页**：文件管理（`FileActivity`）、DLNA 接收状态页、崩溃页（`CrashActivity`）、
   外部分享（`ExternalActivity`）仍属于功能开发缺口；对应逻辑在 `pholix-server`/`pholix-dlna`/宿主层，
   未在 UI 对齐中新增独立页面。
6. **Search 热词/联想词依赖外部接口**：360kan 热词与爱奇艺 suggest 失败时静默保留缓存/旧列表；
   无网络环境仅显示缓存热词与本地搜索记录。

## 5. 本轮验证

- `cargo fmt --all --check`
- `cargo clippy`（`pholix-ui`、9 个 feature crate、`pholix-app`，`--all-targets -- -D warnings`）
- `cargo test -p pholix-ui -p pholix-feature-* --lib` 与 `cargo test -p pholix-app --lib`
- `bash scripts/arch-check.sh`
- `bash scripts/rune-pkg.sh headless --scene home --scene home-sites --scene list --scene detail --scene search --scene live-list --scene settings --scene player --scene history --scene favorites --theme dark --size 960x600`
  （布局树 `warnings` 为空；截图产物在 `target/dev/headless/*.png`）
- `bash scripts/rune-pkg.sh verify --bless` 重铸 `packaging/golden/home.png`，再次 `verify` 通过
- 第三轮（搜索软键盘/记录、直播分组侧栏、详情展开）：`rune-pkg headless` 960×600 与 390×844 下
  `search`/`live-list`/`detail` 布局 `warnings: []`；测试新增 search 9、live 12、detail 9、app 225 通过
- 第四轮（直播节目单列、详情 16:9 预览）：`live-list`/`detail` 在 960×600 与 390×844 下 `warnings: []`；
  test live 13 / detail 9 / app 225 通过；`ProgramPreview` 随频道/分组/EPG 每分钟刷新
- 第五轮（Home 时钟/最近观看、Search 热词/联想词/注音键盘、Player 叠加控制）：
  `home`/`home-sites`/`search`/`player`/`live-list`/`detail` 在 960×600 与 390×844 下 `warnings: []`；
  test home 6 / search 11 / ui 10 / settings 47 / app 228 通过；`packaging/golden/home.png` 重铸后 `verify` 通过
