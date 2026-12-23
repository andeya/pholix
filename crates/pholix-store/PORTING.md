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
3. 备份已实现 JSON/gzip 编解码、整库 `snapshot`/`restore` 与 `backup_file` 文件层：`yyyy-MM-dd.tv` 命名、原子写入、保留 7 份、旧 `tv-<date>.bk.gz` 迁移；设置页提供「导出备份 / 从最新备份恢复」，恢复前迁移旧文件并取 mtime 最新一份。
4. Web 目标只有 `model`，`IndexedDB` 与 wasm 备份实现在 M6 补。

## JSON 字段兼容（2026-12-23）

- `KeepRecord`/`TrackRecord`/`ConfigRecord`/`DeviceRecord` 的 `kind` 在 JSON 中序列化为 TV 的 `type`（`#[serde(rename = "type", alias = "kind")]`），读取同时接受旧的 `kind`；`LiveRecord.boot`/`pass` 改为布尔值以匹配 TV `Live` Bean 的 `boot`/`pass`。此前备份 JSON 写 `kind`/整数，TV 恢复时会丢失收藏/站点类型或反序列化失败。
- 新增 `Database::sync_history`/`sync_keeps`：局域网同步按主键 upsert（历史只保留 `createTime` 不早于本地的记录，`cid` 统一写 0），`force` 先清空对应表。
- `HistoryRecord` 的 `position`/`duration`/`opening`/`ending` 与 TV `History` 一样是毫秒；此前 pholix 把 `position`/`duration` 存成秒，与 TV 备份/同步 JSON 互导会错位。旧 pholix 库中的秒值不做自动迁移。
- 新增 `Database::histories_named(cid, name)`：按 `createTime DESC` 查同配置同片名的历史，供保存前合并（TV `HistoryDao.findByName`）。
- `HistoryRecord::default()` 对齐 TV `History` 构造函数：`speed = 1.0`、`scale = -1`（未设置）；`Database::open` 对已有库执行幂等迁移，把 `speed <= 0 && scale = 0` 的旧历史行标为 `scale = -1`。

## 备份文件（`backup_file`）

| TV | Rust | 行为 |
| --- | --- | --- |
| `BackupManager.save` | `save(db, dir, date, prefers)` | 快照无 `config` 不写；gzip 写入同目录临时文件后 rename |
| `Formatters.DATE` + `BACKUP_EXTENSION` | `file_name` | 只接受 `yyyy-MM-dd`，拒绝路径分隔符 |
| `getFiles` | `files` | 只认 `.tv` 普通文件，按 mtime 倒序 |
| `trim` | `trim` | 保留最新 7 份，删除其余并返回数量 |
| `restore` | `restore` | 解压校验后 `Database::restore`，返回已应用备份 |
| `migrate` | `migrate_legacy` | 只迁移 `tv-<yyyy-MM-dd>.bk.gz`；目标已存在时保留源文件 |

## 验证

```sh
cargo test -p pholix-store
cargo clippy -p pholix-store --all-targets -- -D warnings
cargo check -p pholix-store --target wasm32-unknown-unknown
```
