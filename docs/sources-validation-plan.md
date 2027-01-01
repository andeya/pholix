# 内容源全量验证计划（2026-12-31）

> 输入：用户提供的 91 行内容源清单（脚本 `scripts/sources-list.txt`，归一化后 **80 个唯一地址**）。
> 目标：用这一份清单压测「配置解析器 → 站点/插件规则执行 → 分类菜单适配」全链路，
> 让每一类规则都有一个可复查的通过样本，并把失败按根因收敛到代码或外部失效。
> 顺序：先钉清单与判定标准（P0），再由便宜到贵逐层执行（P1→P3），最后只修根因（P4）。

## 0. 结论先行（调研与选型）

全部复用现有纯 Rust 资产，无需新引入语言或 FFI：

| 需要的能力 | 现成实现 | 结论 |
| --- | --- | --- |
| 中文域名 / IDN | 根包已依赖 `url = "2"`，`Url::parse` 转 punycode | 直接复用 |
| 配置抓取 | `pholix-net::http::HttpClient`（reqwest/rustls、编码、Cookie） | 直接复用 |
| 配置解析 | `pholix_core::config::{parse_json, parse}`（Depot/Vod、sites/parses/filters/rules） | 直接复用 |
| 普通站点规则（type 0/1/4） | `pholix_spider::plain`（JSON/XML/extend/filter/长 ext/POST/封面） | 直接复用 |
| 插件站点（type 3） | `src/catalog.rs::js_spider`：JS(rquickjs)/Py(rustpython)/Jar(dexvm)/Node(rquickjs) | 直接复用 |
| 分类菜单适配 | `catalog::home_feed`（FeedCategory）→ `HomeState::set_categories` → headless 渲染 | 直接复用 |
| 端到端编排 | 已有忽略测试 `real_config_smoke` + `scripts/real-config-smoke.sh` + `scripts/e2e.sh` | 扩展，不另起工具链 |

扫描器落点：**根包内 `cfg(test)` 模块**（`src/sources_matrix.rs`，只在测试编译），
可从 crate 内部调用私有 `catalog`，不新开 crate、不扩公开 API、不进发布产物。
入口：`cargo test -p pholix-app --lib sources_matrix -- --ignored --nocapture`，
外壳脚本 `scripts/sources-matrix.sh`。报告落 `target/sources-matrix/report.{json,md}`（不进仓库）。

## 1. 清单盘点与归一化

原始文本 91 行、含 4 组制表符双地址、2 处贴尾中文备注、1 处完全重复：

| 类别（按 URL 形态初判，实测以响应为准） | 数量 | 例子 |
| --- | --- | --- |
| `*.json` / js 代理配置 | 52 | `0.12yue.de5.net/tvbox/*.json`、`jijietvbox.lol/*.json`、`raw.githubusercontent.com/*.json` |
| 无扩展名接口（`/tv`、`/wex`、`/xhz`、`/ZB`、`/c/1`、`api.json` 等） | 14 | `www.饭太硬.net/tv`、`www.iyouhun.com/tv/wex` |
| 裸域名 / 疑似网页 | 8 | `肥猫.net`、`boluo.live`、`宝盒接口.top`、`gh-proxy.com` |
| live 源（m3u/txt） | 3 | `migu.m3u`、`iptv.m3u`（本机 127.0.0.1） |
| 指定/非常规端口 | 3 | `home.jundie.top:81`、`47.96.82.41:5188`、`211.101.246.28:3000` |

归一化规则（已在清单文件头注释）：拆分制表符双地址、去掉贴尾备注（王二小/盒子迷）、
去重；中文域名交 `url` crate 转 punycode。归一化本身有**离线单测**（不联网、进默认门禁）。

## 2. 判定标准（什么叫「跑通」）

每个能力一个可观察证据，全部写进报告：

| 能力 | 判定 |
| --- | --- |
| 抓取 | `HTTP 2xx` 且正文非空；重定向后的最终 URL 记录 |
| 配置解析 | `parse_json` 成功；`sites` 非空；Depot 递归展开一层（记录子配置）；`sites/parses/flags/rules/filters` 字段无损 |
| 站点分类 | 每个站点能归类为 `plain(0/1/4)` / `js` / `py` / `node` / `jar` / `unsupported`，且 `site_supported` 判定与运行时一致 |
| 爬虫规则执行 | `homeContent` 返回非空分类或列表；首个分类 `categoryContent(pg=1)` 有列表；首片 `detailContent` 有播放线路；`playerContent` 给出地址或解析标记；`searchContent`（若 searchable）有结果或空而不报协议错 |
| 分类菜单适配 | 首页分类经 `catalog::home_feed` 合成 `FeedCategory` → `HomeState` 标签；标签非空、同名合并、无重复 ID；headless 首页 `warnings: []` 且能渲染 `home-categories` |
| 直播源 | `.m3u/.txt` 走 `pholix_live` 解析，频道数 > 0 |

失败不是一律算 bug。报告分三类：**A 代码缺陷**（进 P4 修复）、**B 外部失效**（域名死/TLS/地域/限流，记录不修）、**C 平台缺口**（jar Guard、node 垫片不足，记录）。

## 3. 扫描器设计（一次抓取，多次复用）

1. **归一化与清单**：逐行 → 去注释/空白 → 制表符拆分 → `Url::parse`（IDN）→ 小写 host、去默认端口、去 fragment → 去重。
2. **抓取缓存**：`target/sources-matrix/cache/<sha256(url)>.{body,meta}`；命中即复用（幂等：重跑不重复打外网，便于修完代码复测同一批响应）。
3. **并发**：8 个抓取 worker，单 URL 连接 10 s / 总 25 s；站点探测同样按 8 并发 + 每站 10 s 硬超时；`--nocapture` 打印逐条 PASS/FAIL/SKIP。
4. **配置层**：解析 `ConfigDocument`；`Depot` 递归一层（上限 3 个子配置、深度 2）；合并站点按 `key`/`name` 去重；统计 kinds。
5. **规则层**：对每个 `site_supported` 站点跑 `catalog::{home, category, detail, player, search_all}`；站点内部已按类型分派 plain/JS/Py/Jar/Node，不改写规则。
6. **UI 层**：对每组含分类的结果跑 `catalog::home_feed` + `HomeState::set_categories` + `Runtime::new` 渲染首页（限 3 份代表配置：站点最多、JS 最多、Depot 一份），断言无布局告警。
7. **报告**：`report.json`（逐源逐站字段：status、耗时、分类数、列表数、失败原因、失败类 A/B/C）+ `report.md`（汇总表与失败分组）。
8. **复跑**：`PHOLIX_SOURCES_LIMIT`（样本上限）、`PHOLIX_SOURCES_MATCH`（按 URL 过滤）、`PHOLIX_SOURCES_SKIP_PROBE`（只做解析层）三个开关，先跑 5 条确认管道再跑全量。

## 4. 排期（按「每小时产出证据」排序；单人；可断点续跑）

| 阶段 | 预算 | 做什么 | 产物 / 退出条件 |
| --- | --- | --- | --- |
| **P0 清单与骨架** | 40 min | 清单文件、归一化单测（IDN/去重/拆分）、扫描器模块与报告骨架、脚本 | 离线单测绿；`cargo test ... sources_matrix --ignored` 空跑能产出 report 骨架 |
| **P1 抓取与解析层** | 80 min | 80 条并发抓取（带缓存）、Depot 展开、配置解析、站点分类统计 | 80 条全部有结论；JSON 汇总：抓取成功/失败、解析成功/失败 |
| **P2 规则执行层** | 120 min | 所有可用站点 `home`；成功站点接 `category(pg=1)`→`detail`→`player`；`search` 抽样；live 源解析 | 每类规则至少 N≥3 个真实通过样本；失败按 A/B/C 分组 |
| **P3 UI 菜单适配** | 60 min | `home_feed` 分类合成、`HomeState` 标签去重、headless 首页渲染（3 份代表配置） | 标签数与分类数一致；`warnings: []`；截图/布局树落 target |
| **P4 根因修复循环** | 120–240 min | 只按报告里的 A 类分组修：配置解析（Depot/编码/BOM/txt）、plain 规则（XML/extend/filter/URL 拼接）、JS 宿主（`fl`/`net`/`req` 垫片）；每条先写失败测试再修 | 每组 A 类失败闭环或降级为 B/C 并写明证据；相关 crate 测试绿 |
| **P5 收口** | 40 min | 报告归档到 `docs/evidence/sources-matrix/`、更新 `docs/gaps.md`（新发现的缺口）、门禁 | `fmt`、`clippy -D warnings`、改动 crate 测试、`scripts/arch-check.sh` 全绿 |

总预算 ≈ 8–10 小时；任何阶段超预算即按「已有证据收口」，不无限重试外网。

**执行顺序的省钱点**：先离线（解析层，0 网络）→ 再抓取（可缓存）→ 再探测（贵）；
外网失败按「同一 host 连续 2 次超时就整 host 跳过」；HTTP 4xx/5xx 只记一次；
死链不重试；同一 URL 的 body 缓存永远是复跑基线。

## 5. 风险与对策

| 风险 | 对策 |
| --- | --- |
| 外网站点大面积失效/限流 | 结论按 A/B/C 三类分开；B 类只记录不修，报告明确样本数 |
| 中文域名被 DNS 或 TLS SNI 拒绝 | `url` crate punycode 后重试一次；仍失败记 B |
| 站点探测很慢（数百站 × 10 s） | 8 并发 + 硬超时 + 每配置总预算；先 home，只有 home 成功才接 detail/player |
| Jar 站点带 native Guard | 归 C（文档已有约定），不试图加载 `.so` |
| JS 站点依赖未覆盖的 `fl`/`net` 面 | 归 A 或 C 并落到 `docs/gaps.md`；用报告里的插件错误原文定位 |
| 与本机时区/网络耦合 | 扫描器不进默认 CI（`#[ignore]`），与 `real_config_smoke` 同约定 |

## 6. 与 AGENTS.md 对齐

- 100% Rust：扫描器、脚本编排均为 Rust/shell；不引入 Python/Node 工具链。
- 领域层不新增依赖边：扫描器在根包 `cfg(test)`，`catalog` 仍是唯一编排入口。
- 只保留最终态：报告与清单不含兼容分支；清单即当前用户真实输入。
- 每个修复一个可验证行为一个提交（P4 期间逐组提交）。

## 7. 执行日志（执行时追加）

见 `docs/evidence/sources-matrix/report.md` 与提交信息；本文件末尾只追加阶段状态。

### 执行结果（2026-12-31，79/79 全量跑完，含缓存与站点复用）

| 指标 | 结果 |
| --- | --- |
| 清单 | 79 个唯一地址（归一化/离线单测见 `sources_list_normalizes_and_dedupes`） |
| 抓取 | 成功 61 · HTTP 4xx/5xx 8 · 网络失败 10（`target/sources-matrix/report.md` 逐条） |
| 配置解析 | 成功 36 份点播配置（33 vod + 3 depot）与 1 份直播；其余为网页/图片/非配置或失效地址 |
| 判定 | 通过 15 · 部分 10 · 失败 29 · 其他 25（第二轮 JAR 宿主补齐后：完整链路 118 → 129） |
| 站点规模 | 2733 个（jar 2397 · js 181 · py 42 · json 101 · xml 5 · node 0） |
| 完整链路 | 118 个站点 `home → category → detail → player/直连地址` 全通；另有大量首页或分类单项通过（逐站见 report.json） |
| 分类菜单 | 3 份代表配置 headless 渲染出分类标签条（`home-tabs`/`home-tab-1` 命中）：92/92/70 个分类、标签 93/93/71；headless Runtime 正常出帧，证据见 report 的 ui 段 |
| 直播 | `migu.m3u` 解析出 25 组 / 545 个频道 |

本轮代码修复（都有单测）：

1. 配置宽松解析：`//`、`/* */`、尾逗号、BOM、字符串内裸控制字符（`pholix-core::config`）。
2. 相对插件路径 `./js/x.js`/`py/x.py`/`./jar/all.jar` 按配置来源补全（`parse_json_with_base`，
   App 远端配置/内置源/扫描器统一传 base）。
3. `url;md5;<hex>` 只取前半段下载，md5 仅当磁盘缓存版本标记（伪装图片 JAR 被 CDN 转码时不判死）。
4. JS 宿主支持 drpy2 规则对象导出与 JSON 文本返回（爱奇艺/优酷/腾讯/B 站等）。
5. Python 垫片：`random`（原依赖 os.urandom）、`os`/`os.path`、`Crypto.Cipher.ARC4`、
   `requests.adapters`。
6. 网络层 `hosts` 允许域名别名值（TVBox 用缓存域名→CDN 别名；此前一条映射就让整份配置全失败）。

剩余缺口与证据归档在 `docs/gaps.md` §4。复跑：`bash scripts/sources-matrix.sh`
（抓取缓存与进程内站点复用，单轮约 10 分钟；`PHOLIX_SOURCES_LIMIT`/`MATCH`/`SKIP_PROBE` 可缩小范围）。

### 第二轮：JAR 宿主补齐（2027-01-01）

目标「资源在 App 内完整跑通」的主要障碍是 JAR 站点（2733 站中的 2397）。本轮：

- OkHttp 拦截器链（`Interceptor`/`Chain`/`CookieJar`/`Dns`/`HttpUrl`）、`Spider.client()`/`safeDns()`。
- JDK/Android 常用面：`Executors`（调用线程同步执行）、`TimeUnit`、`File`、`Application`/
  `ActivityThread`/`Build$VERSION`、`Class.getDeclaredFields`、`URL.openConnection`、`BitSet`、
  `sql/Date`、`Charset.forName`、`StringReader`、异常类登记。
- 按 DEX 引用表自动兜底（`pholix-jar::auto_stubs`）：宿主未实现的外部类/方法/字段按返回类型给默认值。
- 插件调用崩溃（dexvm 在空引用上 panic）只回报错误，不再杀死工作线程。
- 开发杠杆：`bash scripts/jar-probe.sh <配置地址> <站点key>` 单站点探针。

结果：完整链路通过 118 → 129，首页通过 512 个站点（其中 JAR 316），`home_fail_sites` 2370 → 2200。
剩余 JAR 失败的 43% 是原生加固 JAR（`.so` 内 `getSpider`）：非 Android 平台明确不支持；Android 上改为交给系统运行时（ART）执行，见 `docs/gaps.md` §4。

## 内置源选取（debug 构建）

选取标准：社区名气靠前（[awesome-tvbox](https://github.com/jiji262/awesome-tvbox)、
[tvbox.org](https://tvbox.org)、爱盼等 2026-12 推荐列表）且采集规则在目标平台可执行。
「可执行」按 2026-12 全量扫描（`bash scripts/sources-matrix.sh`）判定：JSON/XML/JS/PY 规则站点
全平台可执行；JAR 站点仅 Android（系统运行时）可执行，其它平台只有未加固的可执行。

| 源 | 名气 | 站点构成 | 全平台可执行 |
| --- | --- | --- | --- |
| 饭太硬 | 一线（多份榜单首选） | 49 站：46 JAR（加固）、3 JS | 否（Android 可） |
| 王二小 | 一线 | 99 站全部加固 JAR | 否（Android 可） |
| 肥猫 | 一线 | 43 站：42 JAR | 否 |
| 菜妮丝 | 一线 | 36 站：21 JAR（15 加固）、15 规则 | 否 |
| 摸鱼儿 | 一线 | 100 站全部 JAR | 否 |
| 荐片 `tv.203511.xyz/0821.json` | 二线（饭太硬/tvbox.org 均推荐） | 36 站：26 规则（72%）、10 JAR（2 加固） | 部分，占比最高 |

没有一线源是全平台可执行的；因此 debug 内置源按平台排序：

- Android：饭太硬 → 荐片（失败时按序回退）。
- 其它平台：荐片 → 饭太硬。

改动 `src/app/config.rs` 的 `DEFAULT_CONFIG_URLS` 即可换源。

## 2027-01 全量复测（90 条源）

`bash scripts/sources-matrix.sh`（刷新缓存，桌面 dexvm 运行时）：

- 合计 90 条：通过 23 · 部分 10 · 失败 33 · 其他 24；完整链路（首页→分类→详情→播放）**147 个站点**通过。
- 分类菜单：`菜单站点` 列记录每个源有多少站点解析出分类；headless 渲染「分类标签条」全部通过
  （`m.json` 19 个分类 → 20 个标签、`x.json` 55 个分类 → 56 个标签）。
- 首屏聚合：`home_feed` 原先只试前 4 个站点且「直连优先」，整族采集站失效时首屏空白；
  改为直连/插件交错选取 16 个、4 工作线程、货架够 3 个即停（`FEED_SITE_SUFFICIENT`）。
- 分类标签：按 [`pholix_core::category`] 分组，电影/电影片/影片、电视剧/连续剧/剧集、
  大陆综艺/日韩综艺/综艺、国产动漫/日韩动漫/番剧 各自聚成一个标签，来源全部保留；
  题材（动作片/喜剧片）各自成组。分类内容跨站点按片名+年份去重。
- 观看历史：同一作品按片名归一化去重、保留最近一次、按观看时间倒序（首页横条与历史页同一口径）。

剩余失败按类（桌面）：

| 类别 | 计数 | 说明 |
| --- | ---: | --- |
| 原生加固 JAR（`assets/*.guard` / `*.so`） | 286 | 仅 Android（系统运行时）可执行 |
| 插件 init/构造抛 `NullPointerException` | 96 | dexvm 垫片与插件期望不一致，需逐个 jar 分析 |
| 加密 DEX（`not a dex file`） | 33 | 需插件自身解密路径，桌面不可达 |
| 插件返回空串被当成解析失败 | 已修 | 空正文现在返回空结果 |
| 筛选项 `null` 字段导致整页解析失败 | 已修 | `Filter.key/name/init` 允许 `null` |
| dexvm 内部 panic | 已兜底 | 报「Java 插件执行时崩溃」，不再卡「工作线程未就绪」 |
