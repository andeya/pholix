# PORTING — Room v36 → `pholix-store`

## 表映射

`TV/app/schemas/com.fongmi.android.tv.db.AppDatabase/36.json` 的七张表逐列复刻：

| TV | Rust 记录 | 主键 |
| --- | --- | --- |
| `Keep` | `model::KeepRecord` | `key` |
| `Site` | `model::SiteRecord` | `key` |
| `Live` | `model::LiveRecord` | `name` |
| `Track` | `model::TrackRecord` | `id` 自增 |
| `Config` | `model::ConfigRecord` | `id` 自增 |
| `Device` | `model::DeviceRecord` | `id` 自增 |
| `History` | `model::HistoryRecord` | `key` |

计划里写的“八表”包含过早版本的 `collect`；v36 实际只有七张，按真实 schema 落地。

## 行为

- `Database::open`：`user_version = 0` 时建表并设为 36；36 直接沿用；>36 报 `UnsupportedVersion`。
  直接用 36 是为了能打开 TV 导出的数据库。
- 单写连接，未启用 WAL / 读池；迁移在打开时同步执行（后续在 `spawn_blocking` 中调用）。
- `Config`：无 id 时按 `(url, type)` upsert，有 id 时按 id 更新；`configs(kind)` 按 time 倒序。
- `History`：主键 upsert；`histories(cid, since)` 倒序限 60；`history(key)` 不校验 cid（与 Room 的 `find(cid,key)` 差异见下）。
- `Site`/`Live`/`Keep` 主键 upsert；`Track`/`Device` 有 id 更新、无 id 插入。

## 有意差异

1. 不加 Room 的 `insertOrUpdate` 两段式事务；SQLite `ON CONFLICT` 一条语句完成。
2. `history(key)` 只按主键查；需要 `cid` 过滤的调用点应使用 `histories` 或在后续增加 `history_in(cid,key)`。
3. 备份已实现 JSON/gzip 编解码与整库 `snapshot`/`restore`（`backup` 模块，记录字段名对齐 TV、`Config.id` 恢复时重置）；备份文件选择、7 份轮转与 UI 尚未实现。
4. Web 目标只有 `model`，`IndexedDB` 与 wasm 备份实现在 M6 补。

## 验证

```sh
cargo test -p pholix-store
cargo clippy -p pholix-store --all-targets -- -D warnings
cargo check -p pholix-store --target wasm32-unknown-unknown
```
