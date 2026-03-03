# Pholix 规则开发指南

本文档详细介绍 Pholix 通用爬虫阅读器的规则系统，帮助开发者编写、调试与导入各类内容源规则。

---

## 第一章：规则概述

### 1.1 什么是规则

规则（Rule）是 Pholix 用于描述「如何从某个网站或 API 获取并解析内容」的 JSON 配置。每条规则对应一个内容源，定义了：

- 源的基本信息（名称、URL、内容类型）
- 抓取方式（HTTP 直连、WebView 渲染或混合模式）
- 从页面/响应中提取结构化数据的规则
- 搜索、分页、认证等可选能力

### 1.2 规则生命周期

```
加载 → 抓取 → 提取 → 转换 → 展示
```

1. **加载**：从本地或导入的 JSON 解析规则，校验结构
2. **抓取**：根据 `fetch` 配置请求目标 URL，获取 HTML 或 JSON
3. **提取**：根据 `extraction` 中的选择器从响应中提取字段
4. **转换**：应用 filter 链（trim、replace、prepend_base_url 等）进行后处理
5. **展示**：将结构化数据交给阅读器（小说/视频/漫画等）渲染

---

## 第二章：JSON DSL 结构

### 2.1 顶层字段

| 字段 | 必填 | 说明 |
|------|------|------|
| `id` | 是 | 规则唯一标识符 |
| `source` | 是 | 源定义 |
| `fetch` | 是 | 抓取策略配置 |
| `auth` | 否 | 认证配置 |
| `extraction` | 是 | 提取规则集 |
| `search` | 否 | 搜索配置 |
| `pagination` | 否 | 分页配置 |
| `script` | 否 | 脚本扩展配置 |

### 2.2 source 配置

```json
{
  "source": {
    "name": "幻书阁",
    "base_url": "https://www.huanshu.com",
    "content_type": "Novel",
    "icon": "https://www.huanshu.com/favicon.ico",
    "description": "优质玄幻小说在线阅读站点",
    "group": "玄幻",
    "enabled": true,
    "origin_format": "native"
  }
}
```

| 字段 | 类型 | 必填 | 说明 |
|------|------|------|------|
| `name` | string | 是 | 源名称，用于展示 |
| `base_url` | string | 是 | 源基础 URL，用于相对路径拼接 |
| `content_type` | string | 是 | 内容类型：`Novel` / `Video` / `Comic` / `Article` / `Music` |
| `icon` | string | 否 | 图标 URL 或路径 |
| `description` | string | 否 | 源描述 |
| `group` | string | 否 | 分组名称 |
| `enabled` | boolean | 否 | 是否启用，默认 `true` |
| `origin_format` | string | 否 | 来源格式：`native` / `tvbox` / `legado` |

### 2.3 fetch 配置

```json
{
  "fetch": {
    "method": "hybrid",
    "headers": {
      "Accept": "text/html,application/xhtml+xml",
      "Accept-Language": "zh-CN,zh;q=0.9"
    },
    "user_agent": "Mozilla/5.0 (compatible; Pholix/1.0)",
    "encoding": "utf-8",
    "timeout": 15
  }
}
```

| 字段 | 类型 | 默认值 | 说明 |
|------|------|--------|------|
| `method` | string | `"hybrid"` | `http`：纯 HTTP；`webview`：WebView 渲染；`hybrid`：优先 HTTP，失败时降级 WebView |
| `headers` | object | — | 自定义 HTTP 请求头 |
| `user_agent` | string | — | 自定义 User-Agent |
| `encoding` | string | — | 响应编码，如 `utf-8`、`gbk` |
| `timeout` | number | 10 | 请求超时（秒） |

---

## 第三章：选择器语法

所有选择器**必须**带前缀，系统根据前缀自动分发到对应解析器。无前缀时默认按 CSS 处理。

### 3.1 四种选择器类型

| 前缀 | 说明 | 适用场景 |
|------|------|----------|
| `css:` | CSS 选择器 | HTML 页面，最常用 |
| `xpath:` | XPath 表达式 | 复杂 DOM 结构、属性提取 |
| `jsonpath:` | JSONPath 表达式 | API 返回的 JSON |
| `re:` | 正则表达式 | 非结构化文本、快速匹配 |

### 3.2 CSS 选择器

使用标准 CSS 选择器语法，由 `scraper` 库解析。

```json
"selector": "css:.book-list .item a.title"
"selector": "css:#chapter-content p"
"selector": "css:img.cover"
```

提取属性时配合 `attr` 使用：

```json
{
  "selector": "css:a.title",
  "attr": "href"
}
```

### 3.3 XPath

适用于需要精确路径或属性提取的场景。

```json
"selector": "xpath://div[@class='item']/a/@href"
"selector": "xpath://h1[@class='book-title']/text()"
```

### 3.4 JSONPath

用于解析 JSON API 响应。

```json
"selector": "jsonpath:$.data.books[*].title"
"selector": "jsonpath:$.list[0].vod_name"
```

### 3.5 正则表达式

用于从非结构化文本中提取内容。

```json
"selector": "re:title=\"([^\"]+)\""
"selector": "re:第(\\d+)章"
```

---

## 第四章：提取规则

### 4.1 ExtractionGroup 结构

每个提取组包含：

- `list_selector`：列表项容器选择器，用于在列表页中定位每个条目
- `fields`：字段名到 ExtractionRule 的映射

### 4.2 ExtractionRule 结构

| 字段 | 类型 | 必填 | 说明 |
|------|------|------|------|
| `selector` | string | 是 | 选择器表达式，必须带前缀 |
| `attr` | string | 否 | 要提取的属性名（如 `href`、`src`），不指定则提取文本 |
| `filter` | string | 否 | 后处理过滤器链 |
| `default` | string | 否 | 提取失败时的默认值 |

### 4.3 提取组类型

| 组名 | 说明 | 典型用途 |
|------|------|----------|
| `browse` | 浏览/发现页 | 首页分类、推荐列表 |
| `detail` | 详情页 | 书籍/视频/文章详情信息 |
| `search` | 搜索结果页 | 搜索列表项 |
| `chapters` | 章节目录 | 小说章节、视频剧集列表 |
| `content` | 正文内容 | 小说正文、文章正文 |

### 4.4 过滤器链

`filter` 支持多个过滤器，用 `|` 连接，按顺序执行。

| 过滤器 | 语法 | 说明 |
|--------|------|------|
| `trim` | `trim` | 去除首尾空白 |
| `replace` | `replace:旧文本->新文本` | 简单字符串替换 |
| `regex_replace` | `regex_replace:正则->替换` | 正则替换 |
| `split` | `split:分隔符` | 按分隔符拆分，结果用换行连接 |
| `join` | `join:分隔符` | 按行拆分后用分隔符连接 |
| `prepend_base_url` | `prepend_base_url` 或 `prepend_base_url:base` | 将相对路径补全为绝对 URL |

示例：

```json
"filter": "trim|regex_replace:<script.*?</script>->"
"filter": "prepend_base_url"
```

---

## 第五章：模板变量

在 `search.url_template`、`fetch` 等配置中可使用以下变量：

| 变量 | 说明 |
|------|------|
| `{{base_url}}` | 源的 base_url |
| `{{keyword}}` | 搜索关键词 |
| `{{page}}` | 当前页码（通常从 1 开始） |
| `{{timestamp}}` | 当前时间戳 |

示例：

```json
{
  "search": {
    "url_template": "{{base_url}}/search?q={{keyword}}&page={{page}}",
    "method": "GET",
    "charset": "utf-8"
  }
}
```

---

## 第六章：认证配置

对于需要登录的源，可使用 `auth` 段：

```json
{
  "auth": {
    "login_required": true,
    "login_url": "https://example.com/login",
    "captcha_detect": "css:#captcha-image",
    "login_detect": "css:.user-avatar",
    "auth_complete_detect": {
      "method": "element_appear",
      "value": "css:.user-avatar"
    }
  }
}
```

| 字段 | 说明 |
|------|------|
| `login_required` | 是否必须登录 |
| `login_url` | 登录页 URL |
| `captcha_detect` | 验证码检测选择器 |
| `login_detect` | 登录成功检测选择器 |
| `auth_complete_detect` | 认证完成检测策略 |

`auth_complete_detect.method` 可选值：

- `url_change`：URL 变化时视为完成
- `element_appear`：指定选择器匹配到元素时视为完成
- `cookie_exist`：指定 Cookie 存在时视为完成

Cookie 会持久化并在后续请求中自动注入。

---

## 第七章：JavaScript 脚本扩展

当声明式规则无法满足需求时，可使用 QuickJS 沙箱中的 JavaScript 脚本。

### 7.1 脚本配置

```json
{
  "script": {
    "file": "scripts/my_spider.js"
  }
}
```

或内联脚本：

```json
{
  "script": {
    "inline": "// 自定义逻辑\nreturn fetch(url).then(r => r.text());"
  }
}
```

`file` 与 `inline` 二选一或同时存在（inline 优先执行）。

### 7.2 可用 API

| API | 说明 |
|-----|------|
| `console.log(msg)` | 输出日志 |
| `base64Encode(str)` | Base64 编码 |
| `base64Decode(str)` | Base64 解码 |
| `fetch` | 通过桥接发起 HTTP 请求（若已实现） |

脚本在沙箱中运行，有内存与栈大小限制，超时约 10 秒。

---

## 第八章：TVBox 规则导入

Pholix 支持导入 TVBox 配置中的站点，自动转换为原生规则。

### 8.1 支持的类型

| Type | 说明 | 支持情况 |
|------|------|----------|
| 0 / 1 | CMS API | ✅ 支持 |
| 3 | JS Spider | ⚠️ 部分支持（生成引用脚本的规则） |
| JAR | Java 爬虫 | ❌ 不支持 |
| Python | Python 爬虫 | ❌ 不支持 |

### 8.2 转换逻辑

- **CMS (Type 0/1)**：解析 `api`、`key`，生成基于 JSONPath 的 browse/detail/search 规则，适配常见影视 API 结构（如 `vod_name`、`vod_pic`、`vod_id` 等）
- **JS Spider (Type 3)**：若 `ext` 为远程 JS 地址，生成引用该脚本的规则；若为 `.jar` 或 `.py`，则跳过并提示不支持

---

## 第九章：Legado 书源导入

Pholix 支持导入 Legado 阅读器的书源 JSON，自动转换选择器与字段映射。

### 9.1 选择器语法转换

| Legado 语法 | Pholix 语法 |
|-------------|-------------|
| `@css:` | `css:` |
| `@XPath:` 或 `//` 开头 | `xpath:` |
| `@json:` 或 `$.` 开头 | `jsonpath:` |
| JSOUP Default | 近似转换为 `css:` |

### 9.2 字段映射

| Legado 规则组 | Pholix 提取组 | 字段映射示例 |
|---------------|---------------|--------------|
| `ruleSearch` | `extraction.search` | bookList→list_selector, name→title, bookUrl→url, coverUrl→cover |
| `ruleBookInfo` | `extraction.detail` | name→title, author→author, coverUrl→cover, intro→description |
| `ruleToc` | `extraction.chapters` | chapterList→list_selector, chapterName→title, chapterUrl→url |
| `ruleContent` | `extraction.content` | content→content |
| `ruleExplore` | `extraction.browse` | 同 ruleSearch |

### 9.3 URL 模板转换

Legado 的 `{{key}}`、`searchKey` 等会转换为 Pholix 的 `{{keyword}}`，`{{page}}`、`searchPage` 映射为 `{{page}}`。

---

## 第十章：示例规则

### 10.1 小说源示例（完整注释）

```json
{
  "id": "huanshu-novel",
  "source": {
    "name": "幻书阁",
    "base_url": "https://www.huanshu.com",
    "content_type": "Novel",
    "description": "优质玄幻小说在线阅读站点",
    "group": "玄幻",
    "enabled": true,
    "origin_format": "native"
  },
  "fetch": {
    "method": "http",
    "encoding": "utf-8",
    "timeout": 15
  },
  "extraction": {
    "browse": {
      "list_selector": "css:.book-list .book-item",
      "fields": {
        "title": { "selector": "css:h3 a", "filter": "trim", "default": "" },
        "cover": { "selector": "css:img", "attr": "src", "filter": "prepend_base_url", "default": "" },
        "url": { "selector": "css:h3 a", "attr": "href", "filter": "prepend_base_url", "default": "" },
        "author": { "selector": "css:.author", "default": "未知" },
        "description": { "selector": "css:.desc", "filter": "trim", "default": "" }
      }
    },
    "detail": {
      "fields": {
        "title": { "selector": "css:h1.book-title", "filter": "trim", "default": "" },
        "cover": { "selector": "css:.book-cover img", "attr": "src", "filter": "prepend_base_url", "default": "" },
        "author": { "selector": "css:.book-info .author", "default": "" },
        "description": { "selector": "css:.book-intro p", "filter": "trim", "default": "" }
      }
    },
    "chapters": {
      "list_selector": "css:.chapter-list li",
      "fields": {
        "title": { "selector": "css:a", "default": "" },
        "url": { "selector": "css:a", "attr": "href", "filter": "prepend_base_url", "default": "" }
      }
    },
    "content": {
      "fields": {
        "content": { "selector": "css:#chapter-content", "filter": "trim", "default": "" }
      }
    }
  },
  "search": {
    "url_template": "{{base_url}}/search?q={{keyword}}&page={{page}}",
    "method": "GET",
    "charset": "utf-8"
  },
  "pagination": {
    "next_selector": "css:.pagination .next",
    "page_param": "page",
    "max_pages": 20
  }
}
```

### 10.2 视频源示例（完整注释）

```json
{
  "id": "yingshi-video",
  "source": {
    "name": "影视天堂",
    "base_url": "https://www.yingshi.example",
    "content_type": "Video",
    "description": "影视剧集在线观看",
    "group": "视频",
    "enabled": true,
    "origin_format": "native"
  },
  "fetch": {
    "method": "hybrid",
    "encoding": "utf-8",
    "timeout": 15
  },
  "extraction": {
    "browse": {
      "list_selector": "css:.video-list .video-card",
      "fields": {
        "title": { "selector": "css:.video-title", "filter": "trim", "default": "" },
        "cover": { "selector": "css:.video-poster img", "attr": "src", "filter": "prepend_base_url", "default": "" },
        "url": { "selector": "css:a.video-link", "attr": "href", "filter": "prepend_base_url", "default": "" },
        "category": { "selector": "css:.video-category", "default": "" },
        "description": { "selector": "css:.video-desc", "filter": "trim", "default": "" }
      }
    },
    "detail": {
      "fields": {
        "title": { "selector": "css:h1.video-title", "filter": "trim", "default": "" },
        "cover": { "selector": "css:.detail-poster img", "attr": "src", "filter": "prepend_base_url", "default": "" },
        "author": { "selector": "css:.director-name", "default": "" },
        "description": { "selector": "css:.video-intro", "filter": "trim", "default": "" },
        "year": { "selector": "css:.meta-year", "default": "" },
        "area": { "selector": "css:.meta-area", "default": "" }
      }
    },
    "chapters": {
      "list_selector": "css:.episode-list a",
      "fields": {
        "title": { "selector": "css:a", "default": "" },
        "url": { "selector": "css:a", "attr": "href", "filter": "prepend_base_url", "default": "" }
      }
    }
  },
  "search": {
    "url_template": "{{base_url}}/search/{{keyword}}/page/{{page}}",
    "method": "GET",
    "charset": "utf-8"
  },
  "pagination": {
    "next_selector": "css:a.next-page",
    "page_param": "page",
    "max_pages": 10
  }
}
```

---

## 附录：Schema 参考

完整 JSON Schema 定义见 [rule-schema.md](rule-schema.md)。
