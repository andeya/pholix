# PORTING — `catvod/utils/Json.java` → `json-rs`

## 移植范围

| Java | Rust | 行为 |
| --- | --- | --- |
| `isObj(String)` | `port::is_obj` | trim 后为空 → false；顶层 JSON 对象 → true；其余（含语法错误、`null`、数组）→ false |
| `isArray(String)` | `port::is_array` | trim 后为空 → false；顶层 JSON 数组 → true；其余 → false |

其余导出（`strict`/`parse`/`link`/`isEmpty`/`safeString`/`safeListString`/
`safeListElement`/`safeObject`/`toMap`）依赖 Gson 类型与 Android `TextUtils`，
对应的 Rust 行为已经落在 `pholix-core::config` 的 `safe_string`/`string_list`/
`object_list`/`raw_list`，不再生成第二套实现。

## 工具记录

`rust-anything bridge` 能生成 JNI 脚手架，但 `record` 需要编译整个 TV 源码树，
而 `Json.java` 间接依赖 Android `TextUtils` 与 Gson，主机 JVM 无法解析；
因此本 unit 用 Rust 侧测试（2 个）替代录制回放，`diff`/`gate` 未运行。
生成的 `java/` 与 JNI 包装已删除，仓库保持 100% Rust。

## 验证

```sh
cargo test -p json-rs
cargo clippy -p json-rs --all-targets -- -D warnings
bash scripts/arch-check.sh
```
