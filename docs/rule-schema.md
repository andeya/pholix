# Pholix 通用爬虫规则 JSON DSL Schema

本文档定义 Pholix 通用爬虫阅读器的规则 JSON 文件完整 schema，涵盖所有顶级段落的字段定义、类型约束、必填/可选标注及默认值。

---

## 1. 顶层结构

规则文件为 JSON 对象，包含以下顶级段落：

| 段落 | 必填 | 说明 |
|------|------|------|
| `id` | 是 | 规则唯一标识符 |
| `source` | 是 | 源定义 |
| `fetch` | 是 | 抓取策略配置 |
| `auth` | 否 | 认证配置 |
| `extraction` | 是 | 提取规则集 |
| `search` | 否 | 搜索配置 |
| `pagination` | 否 | 分页配置 |
| `script` | 否 | 脚本扩展配置 |

---

## 2. source（必填）

源定义，描述内容源的基本信息。

| 字段 | 类型 | 必填 | 默认值 | 说明 |
|------|------|------|--------|------|
| `name` | `string` | 是 | — | 源名称，用于展示 |
| `base_url` | `string` | 是 | — | 源基础 URL，用于相对路径拼接 |
| `content_type` | `string` | 是 | — | 内容类型，枚举值见下表 |
| `icon` | `string` | 否 | — | 图标 URL 或路径 |
| `description` | `string` | 否 | — | 源描述 |
| `group` | `string` | 否 | — | 分组名称，用于源分类展示 |
| `enabled` | `boolean` | 否 | `true` | 是否启用该源 |
| `origin_format` | `string` | 否 | — | 来源格式，枚举值见下表 |

### content_type 枚举值

| 值 | 说明 |
|----|------|
| `Novel` | 小说 |
| `Video` | 视频 |
| `Comic` | 漫画 |
| `Article` | 文章 |
| `Music` | 音乐 |

### origin_format 枚举值

| 值 | 说明 |
|----|------|
| `native` | 原生 Pholix JSON DSL 格式 |
| `tvbox` | 从 TVBox 配置转换而来 |
| `legado` | 从 Legado 书源转换而来 |

---

## 3. fetch（必填）

抓取策略配置，控制如何获取页面内容。

| 字段 | 类型 | 必填 | 默认值 | 说明 |
|------|------|------|--------|------|
| `method` | `string` | 否 | `"hybrid"` | 抓取方式，枚举值见下表 |
| `headers` | `object` | 否 | — | 自定义 HTTP 请求头，键值对 |
| `user_agent` | `string` | 否 | — | 自定义 User-Agent |
| `encoding` | `string` | 否 | — | 响应编码，如 `utf-8`、`gbk` |
| `timeout` | `number` | 否 | `10` | 请求超时时间（秒） |

### method 枚举值

| 值 | 说明 |
|----|------|
| `http` | 纯 HTTP 请求，适用于静态页面或 API |
| `webview` | WebView 渲染，适用于需要 JS 执行的动态页面 |
| `hybrid` | 混合模式，优先 HTTP，失败或检测到需要 JS 时降级为 WebView |

---

## 4. auth（可选）

认证配置，用于需要登录的源。

| 字段 | 类型 | 必填 | 默认值 | 说明 |
|------|------|------|--------|------|
| `login_required` | `boolean` | 否 | `false` | 是否必须登录后才能访问 |
| `login_url` | `string` | 否 | — | 登录页 URL |
| `captcha_detect` | `string` | 否 | — | 验证码检测选择器（支持前缀语法） |
| `login_detect` | `string` | 否 | — | 登录成功检测选择器（如用户头像、用户名元素） |
| `auth_complete_detect` | `object` | 否 | — | 认证完成检测策略 |

### auth_complete_detect 结构

| 字段 | 类型 | 必填 | 说明 |
|------|------|------|------|
| `method` | `string` | 是 | 检测方式，枚举值见下表 |
| `value` | `string` | 是 | 与 method 对应的检测值 |

### method 枚举值

| 值 | 说明 | value 含义 |
|----|------|------------|
| `url_change` | URL 变化检测 | 当 WebView 离开登录/验证码页时视为完成 |
| `element_appear` | 元素出现检测 | value 为选择器，匹配到元素即视为完成 |
| `cookie_exist` | Cookie 存在检测 | value 为 Cookie 名称或匹配模式 |

---

## 5. extraction（必填）

提取规则集，定义如何从页面中解析出结构化数据。包含若干子组，每组结构相同。

### 5.1 子组类型

| 子组 | 说明 | 典型用途 |
|------|------|----------|
| `browse` | 浏览/发现页 | 首页分类、推荐列表 |
| `detail` | 详情页 | 书籍/视频/文章详情信息 |
| `search` | 搜索结果页 | 搜索列表项 |
| `chapters` | 章节目录 | 小说章节列表、视频剧集列表 |
| `content` | 正文内容 | 小说正文、文章正文 |

### 5.2 ExtractionGroup 结构

每个子组为 `ExtractionGroup` 对象：

| 字段 | 类型 | 必填 | 说明 |
|------|------|------|------|
| `list_selector` | `string` | 否 | 列表项容器选择器，用于在列表页中定位每个条目 |
| `fields` | `object` | 是 | 字段名到 ExtractionRule 的映射 |

### 5.3 ExtractionRule 结构

单个字段的提取规则：

| 字段 | 类型 | 必填 | 说明 |
|------|------|------|------|
| `selector` | `string` | 是 | 选择器表达式，**必须**带前缀，见下表 |
| `attr` | `string` | 否 | 要提取的属性名（如 `href`、`src`），不指定则提取文本 |
| `filter` | `string` | 否 | 后处理过滤器（如 trim、replace、regex_replace） |
| `default` | `string` | 否 | 提取失败时的默认值 |

### 5.4 选择器前缀语法

| 前缀 | 说明 | 示例 |
|------|------|------|
| `css:` | CSS 选择器 | `css:.book-list .item a.title` |
| `xpath:` | XPath 表达式 | `xpath://div[@class='item']/a/@href` |
| `jsonpath:` | JSONPath 表达式 | `jsonpath:$.data.books[*].title` |
| `re:` | 正则表达式 | `re:title="([^"]+)"` |

---

## 6. search（可选）

搜索配置，定义搜索功能的 URL 模板和请求方式。

| 字段 | 类型 | 必填 | 说明 |
|------|------|------|------|
| `url_template` | `string` | 是 | 搜索 URL 模板，支持 `{{keyword}}`、`{{page}}` 变量 |
| `method` | `string` | 否 | HTTP 方法，`GET` 或 `POST`，默认 `GET` |
| `body` | `string` | 否 | POST 请求体模板（支持变量） |
| `charset` | `string` | 否 | 请求/响应编码 |

---

## 7. pagination（可选）

分页配置，用于列表页翻页。

| 字段 | 类型 | 必填 | 默认值 | 说明 |
|------|------|------|--------|------|
| `next_selector` | `string` | 否 | — | 「下一页」链接的选择器 |
| `page_param` | `string` | 否 | — | URL 中的分页参数名（如 `page`、`pn`） |
| `max_pages` | `number` | 否 | `10` | 最大抓取页数 |

---

## 8. script（可选）

脚本扩展配置，用于复杂站点或无法用声明式规则表达的抓取逻辑。

| 字段 | 类型 | 必填 | 说明 |
|------|------|------|------|
| `file` | `string` | 否 | 脚本文件路径（相对于规则目录） |
| `inline` | `string` | 否 | 内联 JavaScript 代码 |

`file` 与 `inline` 二选一或同时存在（inline 优先执行）。脚本在 QuickJS 沙箱中运行，可调用预定义 API：`fetch`、`parse`、`encode`。

---

## 9. 完整示例

以下为一个虚构小说网站「幻书阁」的完整规则 JSON，覆盖所有段落：

```json
{
  "id": "huanshuge-novel",
  "source": {
    "name": "幻书阁",
    "base_url": "https://www.huanshuge.com",
    "content_type": "Novel",
    "icon": "https://www.huanshuge.com/favicon.ico",
    "description": "优质玄幻小说在线阅读站点",
    "group": "玄幻",
    "enabled": true,
    "origin_format": "native"
  },
  "fetch": {
    "method": "hybrid",
    "headers": {
      "Accept": "text/html,application/xhtml+xml",
      "Accept-Language": "zh-CN,zh;q=0.9"
    },
    "user_agent": "Mozilla/5.0 (compatible; Pholix/1.0)",
    "encoding": "utf-8",
    "timeout": 15
  },
  "auth": {
    "login_required": false,
    "login_url": "https://www.huanshuge.com/login",
    "captcha_detect": "css:#captcha-image",
    "login_detect": "css:.user-avatar",
    "auth_complete_detect": {
      "method": "element_appear",
      "value": "css:.user-avatar"
    }
  },
  "extraction": {
    "browse": {
      "list_selector": "css:.book-list li",
      "fields": {
        "title": {
          "selector": "css:a.title",
          "filter": "trim",
          "default": ""
        },
        "cover": {
          "selector": "css:img.cover",
          "attr": "src",
          "filter": "prepend_base_url",
          "default": ""
        },
        "url": {
          "selector": "css:a.title",
          "attr": "href",
          "filter": "prepend_base_url",
          "default": ""
        },
        "author": {
          "selector": "css:.author",
          "default": "未知"
        }
      }
    },
    "detail": {
      "list_selector": null,
      "fields": {
        "title": {
          "selector": "css:h1.book-title",
          "default": ""
        },
        "cover": {
          "selector": "css:.book-cover img",
          "attr": "src",
          "filter": "prepend_base_url",
          "default": ""
        },
        "author": {
          "selector": "css:.meta .author",
          "default": ""
        },
        "description": {
          "selector": "css:.book-desc",
          "filter": "trim",
          "default": ""
        }
      }
    },
    "search": {
      "list_selector": "css:.search-result .item",
      "fields": {
        "title": {
          "selector": "css:.title",
          "default": ""
        },
        "cover": {
          "selector": "css:img",
          "attr": "src",
          "filter": "prepend_base_url",
          "default": ""
        },
        "url": {
          "selector": "css:a",
          "attr": "href",
          "filter": "prepend_base_url",
          "default": ""
        },
        "author": {
          "selector": "css:.author",
          "default": ""
        }
      }
    },
    "chapters": {
      "list_selector": "css:.chapter-list li",
      "fields": {
        "title": {
          "selector": "css:a",
          "default": ""
        },
        "url": {
          "selector": "css:a",
          "attr": "href",
          "filter": "prepend_base_url",
          "default": ""
        }
      }
    },
    "content": {
      "list_selector": null,
      "fields": {
        "content": {
          "selector": "css:#chapter-content",
          "filter": "trim",
          "default": ""
        }
      }
    }
  },
  "search": {
    "url_template": "{{base_url}}/search?keyword={{keyword}}&page={{page}}",
    "method": "GET",
    "charset": "utf-8"
  },
  "pagination": {
    "next_selector": "css:a.next-page",
    "page_param": "page",
    "max_pages": 20
  },
  "script": {
    "inline": "// 可选：复杂逻辑时使用 JS 脚本\n// 示例: fetch(url).then(r => r.text()).then(html => parse(html, 'css:.result'));"
  }
}
```

---

## 10. 模板变量

规则中以下变量可在运行时替换：

| 变量 | 说明 |
|------|------|
| `{{base_url}}` | 源的 base_url |
| `{{keyword}}` | 搜索关键词 |
| `{{page}}` | 当前页码（通常从 1 开始） |
| `{{timestamp}}` | 当前时间戳 |

---

## 11. 校验规则

- 规则必须包含 `id`、`source`、`fetch`、`extraction`
- `source.name`、`source.base_url`、`source.content_type` 必填
- `extraction` 至少包含一个子组（browse/detail/search/chapters/content 之一）
- 所有 `selector` 必须以 `css:`、`xpath:`、`jsonpath:` 或 `re:` 之一为前缀
- 若存在 `search` 段，`url_template` 必填
- `auth_complete_detect` 若存在，`method` 和 `value` 必填
