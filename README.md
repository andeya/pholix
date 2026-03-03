# Pholix

**通用爬虫阅读器** — 一款基于 Tauri 构建的跨平台内容聚合应用，支持小说、视频、漫画、文章、音乐等多种内容类型的统一阅读与播放体验。

---

## 功能特点

- **多源内容聚合**：支持小说、视频、漫画、文章、音乐等多种内容类型的统一管理
- **JSON DSL 规则系统**：四种选择器类型（CSS / XPath / JSONPath / Regex），灵活定义提取逻辑
- **JavaScript 脚本扩展**：基于 QuickJS 的沙箱脚本引擎，支持复杂站点的自定义抓取逻辑
- **规则兼容性**：可导入 TVBox 配置和 Legado 书源，自动转换为 Pholix 原生规则
- **可视化规则 IDE**：WebView 预览、自动/半自动规则生成，降低规则开发门槛
- **跨平台**：支持 macOS、Windows、Linux（基于 Tauri v2）
- **本地与云端备份**：支持本地备份及 WebDAV（如坚果云）云同步
- **深色/浅色主题**：随系统或手动切换界面主题

---

## 技术栈

| 层级 | 技术 |
|------|------|
| **前端** | Vue 3 + TypeScript + Quasar Framework |
| **后端** | Rust + Tauri v2 |
| **数据库** | SQLite（sqlx） |
| **JS 引擎** | QuickJS（rquickjs） |
| **关键依赖** | reqwest、scraper、sxd-xpath、regex、serde_json_path |

---

## 项目结构

```
src/                   # Vue 3 前端
  pages/               # 页面视图
  components/          # 可复用组件
  services/            # IPC 与 API 层
  stores/              # Pinia 状态管理
  types/               # TypeScript 类型定义

src-tauri/              # Rust 后端
  src/
    engine/             # 爬取引擎（HTTP + WebView）
    models/             # 数据模型
    rule_system/        # 规则执行管线
    rule_compat/        # TVBox / Legado 适配器
    storage/            # SQLite 持久化
    commands/           # Tauri IPC 命令
    webdav/             # WebDAV 客户端
```

---

## 构建方法

### 环境要求

- **Node.js** 20+
- **Rust** 1.75+
- **Tauri 系统依赖**：请参考 [Tauri 官方文档](https://tauri.app/v1/guides/getting-started/prerequisites) 安装各平台所需依赖

### 开发模式

```bash
npm install
npm run tauri dev
```

### 生产构建

```bash
npm run tauri build
```

---

## 规则格式简介

Pholix 使用 JSON DSL 定义内容源的抓取与提取规则，包括：

- **source**：源基本信息（名称、URL、内容类型等）
- **fetch**：抓取策略（HTTP / WebView / 混合模式）
- **extraction**：提取规则（browse / detail / search / chapters / content）
- **search**：搜索 URL 模板与参数
- **pagination**：分页配置

选择器支持 `css:`、`xpath:`、`jsonpath:`、`re:` 四种前缀语法，详见 [规则开发指南](docs/rule-guide.md)。

---

## 法律声明

Pholix 是一款**工具/框架**，用户需对通过本软件访问的内容负责。请遵守目标网站的版权声明与服务条款，合理使用爬虫功能，不得用于非法用途。

---

## 许可证

请参阅项目根目录下的 LICENSE 文件。
