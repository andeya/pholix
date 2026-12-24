# pholix-node 移植说明

## 来源

TV 的 `Node` 插件（`RuntimeModule.NODE`）由宿主提供 Node 运行时。本项目不引入 `libnode`
（需要 C/C++ 胶水与平台预编译产物，违反 `AGENTS.md` §1），改为在已有的 QuickJS 引擎
（`pholix-js`，`rquickjs`）里提供 `node:` 内置模块的纯 JS 子集。

## 覆盖范围

| 模块 | 内容 |
| --- | --- |
| `node:path` | `join`/`resolve`/`normalize`/`basename`/`dirname`/`extname`/`isAbsolute`/`parse`/`format`，POSIX 语义 |
| `node:querystring` | `parse`/`stringify`/`encode`/`decode`/`escape`/`unescape` |
| `node:events` | `EventEmitter`（`on`/`once`/`off`/`emit`/`prependListener`/`listeners`…） |
| `node:buffer` | `Buffer`（`from`/`alloc`/`concat`/`byteLength`/`toString`，支持 `utf8`/`base64`/`hex`/`latin1`） |
| `node:crypto` | `createHash('md5'|'sha256')`、`randomBytes`（走宿主实现） |
| `node:http` / `node:https` | `get`/`request`（事件式，底层是宿主同步 HTTP），`STATUS_CODES` |
| `node:url` | `parse`/`format`/`resolve`/`URL`/`URLSearchParams` |
| `node:os` | `platform`/`arch`/`EOL`/`tmpdir`/`homedir`/`cpus`… |
| `node:process` | `env`/`argv`/`platform`/`version`/`nextTick` |

未提供的模块（`fs`、`zlib`、`stream`、`child_process`、`net`、`tls`）在解析时直接报错并列出
可用模块，不做“静默假实现”。

## 有意差异

- **只支持 ESM 说明符**：`import path from "node:path"`。`require("path")` 不改写（QuickJS 无 CJS
  加载器），裸名 `path` 仍按相对路径解析，避免遮蔽插件自己的文件。
- **`node:crypto` 只接受文本输入**：宿主摘要函数按 UTF-8 文本计算；传 `Buffer`/`TypedArray` 会抛错
  而不是给出错误摘要。
- **`node:http` 是同步宿主请求 + 事件回放**：`get`/`request` 立即返回 emitter，响应在微任务里
  发出 `response`/`data`/`end`；没有 socket 层的 `write` 流式语义，`write()` 只累积请求体。
- **`node:os` 固定 Linux 取值**：插件只用它做 UA/路径判断，取值来自宿主默认，不读真实系统。

## 测试

`cargo test -p pholix-node`（模块源码与导出表）与 `pholix-js` 的
`node_builtin_modules_resolve_and_reject_unknown_names`（真实引擎里 import 后调用）。
