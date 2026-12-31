//! SQLite 实现，schema 与 Room v36 逐列一致。

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::model::{
    ConfigRecord, DeviceRecord, HistoryRecord, KeepRecord, LiveRecord, SiteRecord, TrackRecord,
};

/// Room 当前版本。
pub const SCHEMA_VERSION: i64 = 36;

/// 存储错误。
#[derive(Debug)]
pub enum StoreError {
    Sqlite(rusqlite::Error),
    UnsupportedVersion(i64),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sqlite(error) => write!(f, "{error}"),
            Self::UnsupportedVersion(version) => {
                write!(
                    f,
                    "database schema {version} is newer than {SCHEMA_VERSION}"
                )
            }
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sqlite(error) => Some(error),
            Self::UnsupportedVersion(_) => None,
        }
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

type Result<T, E = StoreError> = std::result::Result<T, E>;

const SCHEMA: &str = r"
CREATE TABLE IF NOT EXISTS Keep (`key` TEXT NOT NULL, siteName TEXT, vodName TEXT, vodPic TEXT, createTime INTEGER NOT NULL, type INTEGER NOT NULL, cid INTEGER NOT NULL, siteKey TEXT, vodId TEXT, PRIMARY KEY(`key`));
CREATE TABLE IF NOT EXISTS Site (`key` TEXT NOT NULL, searchable INTEGER, changeable INTEGER, PRIMARY KEY(`key`));
CREATE TABLE IF NOT EXISTS Live (`name` TEXT NOT NULL, keep TEXT, boot INTEGER NOT NULL, pass INTEGER NOT NULL, PRIMARY KEY(`name`));
CREATE TABLE IF NOT EXISTS Track (`id` INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL, type INTEGER NOT NULL, role INTEGER NOT NULL, ordinal INTEGER NOT NULL, `key` TEXT, name TEXT, format TEXT, label TEXT, language TEXT, mimeType TEXT, selected INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS Config (`id` INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL, type INTEGER NOT NULL, time INTEGER NOT NULL, url TEXT, json TEXT, name TEXT, logo TEXT, home TEXT, parse TEXT);
CREATE TABLE IF NOT EXISTS Device (`id` INTEGER PRIMARY KEY AUTOINCREMENT, uuid TEXT, name TEXT, ip TEXT, type INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS History (`key` TEXT NOT NULL, vodPic TEXT, vodName TEXT, vodFlag TEXT, vodRemarks TEXT, episodeName TEXT, episodeUrl TEXT, revSort INTEGER NOT NULL, revPlay INTEGER NOT NULL, createTime INTEGER NOT NULL, opening INTEGER NOT NULL, ending INTEGER NOT NULL, position INTEGER NOT NULL, duration INTEGER NOT NULL, speed REAL NOT NULL, scale INTEGER NOT NULL, cid INTEGER NOT NULL, siteKey TEXT, vodId TEXT, PRIMARY KEY(`key`));
";

/// pholix 私有元数据表：年份/类别等 v36 表里没有的搜索字段，按作品键存放。
/// 不改表结构，导出的库也能直接打开（打开时补建此表）。
const META_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS WorkMeta (`key` TEXT NOT NULL, vodYear TEXT, typeName TEXT, PRIMARY KEY(`key`));";

/// 作品元数据：(年份, 类别)。
type WorkMeta = (Option<String>, Option<String>);

/// 删除库中全部用户表并按当前 `SCHEMA` 重建。
fn rebuild_schema(conn: &Connection) -> Result<()> {
    let names = table_names(conn)?;
    for name in names {
        let escaped = name.replace('"', "\"\"");
        conn.execute_batch(&format!("DROP TABLE IF EXISTS \"{escaped}\""))?;
    }
    conn.execute_batch(SCHEMA)?;
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(())
}

/// 现有库是否覆盖当前 `SCHEMA` 的全部表与列。
fn schema_matches(conn: &Connection) -> Result<bool> {
    let reference = Connection::open_in_memory()?;
    reference.execute_batch(SCHEMA)?;
    let expected = table_columns(&reference)?;
    let actual = table_columns(conn)?;
    Ok(expected.iter().all(|(table, columns)| {
        actual
            .get(table)
            .is_some_and(|have| columns.iter().all(|column| have.contains(column)))
    }))
}

fn table_names(conn: &Connection) -> Result<Vec<String>> {
    let mut statement = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
    )?;
    let names = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(names)
}

fn table_columns(conn: &Connection) -> Result<BTreeMap<String, BTreeSet<String>>> {
    let mut tables = BTreeMap::new();
    for name in table_names(conn)? {
        let escaped = name.replace('"', "\"\"");
        let mut info = conn.prepare(&format!("PRAGMA table_info(\"{escaped}\")"))?;
        let columns = info
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<rusqlite::Result<BTreeSet<_>>>()?;
        tables.insert(name, columns);
    }
    Ok(tables)
}

/// 单写连接的 SQLite 库。
pub struct Database {
    conn: Connection,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Database").finish_non_exhaustive()
    }
}

/// 历史表的列清单只写一处：新增列时同时改这里与 `history_row`。
macro_rules! history_select {
    ($tail:literal) => {
        concat!("SELECT `key`,vodPic,vodName,vodFlag,vodRemarks,episodeName,episodeUrl,revSort,revPlay,createTime,opening,ending,position,duration,speed,scale,cid,siteKey,vodId FROM History ", $tail)
    };
}

impl Database {
    /// 打开（或创建）v36 库。
    ///
    /// # Errors
    /// 文件无法打开、schema 更新失败或版本高于 36。
    pub fn open(path: &std::path::Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    /// 内存库，供测试与临时会话使用。
    ///
    /// # Errors
    /// 建表失败。
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(StoreError::UnsupportedVersion(version));
        }
        // 本地库只保留当前结构：旧版本号或同版本号但缺列（旧构建写下的表）都直接重建，
        // 不做迁移；否则后续读写会因缺列静默失败（收藏点不动、历史写不进去）。
        if version != SCHEMA_VERSION || !schema_matches(&conn)? {
            rebuild_schema(&conn)?;
        }
        conn.execute_batch(META_SCHEMA)?;
        Ok(Self { conn })
    }

    /// # Errors
    /// 查询失败。
    pub fn version(&self) -> Result<i64> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }

    // Config

    /// 全部订阅配置（所有 `type`），备份用。
    ///
    /// # Errors
    /// 查询失败。
    pub fn all_configs(&self) -> Result<Vec<ConfigRecord>> {
        let mut statement = self
            .conn
            .prepare("SELECT id,type,time,url,json,name,logo,home,parse FROM Config ORDER BY id")?;
        let rows = statement.query_map([], config_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// 按 `type` 倒序。
    ///
    /// # Errors
    /// 查询失败。
    pub fn configs(&self, kind: i32) -> Result<Vec<ConfigRecord>> {
        let mut statement = self.conn.prepare(
            "SELECT id,type,time,url,json,name,logo,home,parse FROM Config WHERE type=?1 ORDER BY time DESC",
        )?;
        let rows = statement.query_map([kind], config_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// 插入或按 `(url, type)` 更新；空 id 自动分配。
    ///
    /// # Errors
    /// 写入失败。
    pub fn save_config(&self, record: &ConfigRecord) -> Result<()> {
        if record.id > 0 {
            self.conn.execute(
                "UPDATE Config SET type=?1,time=?2,url=?3,json=?4,name=?5,logo=?6,home=?7,parse=?8 WHERE id=?9",
                params![record.kind, record.time, record.url, record.json, record.name, record.logo, record.home, record.parse, record.id],
            )?;
            return Ok(());
        }
        let existing: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM Config WHERE url IS ?1 AND type=?2 ORDER BY time DESC LIMIT 1",
                params![record.url, record.kind],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            self.conn.execute(
                "UPDATE Config SET time=?1,json=?2,name=?3,logo=?4,home=?5,parse=?6 WHERE id=?7",
                params![
                    record.time,
                    record.json,
                    record.name,
                    record.logo,
                    record.home,
                    record.parse,
                    id
                ],
            )?;
        } else {
            self.conn.execute(
                "INSERT INTO Config (type,time,url,json,name,logo,home,parse) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![record.kind, record.time, record.url, record.json, record.name, record.logo, record.home, record.parse],
            )?;
        }
        Ok(())
    }

    /// 删除某类型下的一个 URL。
    ///
    /// # Errors
    /// 删除失败。
    pub fn delete_config(&self, url: &str, kind: i32) -> Result<()> {
        self.run(
            "DELETE FROM Config WHERE url=?1 AND type=?2",
            params![url, kind],
        )
    }

    /// 单条写语句的公共收尾。
    fn run(&self, sql: &str, params: impl rusqlite::Params) -> Result<()> {
        self.conn.execute(sql, params)?;
        Ok(())
    }

    /// 历史表按条件取行：列清单由 `history_select` 保证唯一。
    fn histories_where(
        &self,
        sql: &str,
        params: impl rusqlite::Params,
    ) -> Result<Vec<HistoryRecord>> {
        let mut statement = self.conn.prepare(sql)?;
        let rows = statement.query_map(params, history_row)?;
        let mut records = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        self.attach_history_meta(&mut records)?;
        Ok(records)
    }

    /// 年份/类别元数据表（按作品键）：`HashMap<key, (vodYear, typeName)>`。
    fn meta_map(&self) -> Result<HashMap<String, WorkMeta>> {
        let mut statement = self
            .conn
            .prepare("SELECT `key`,vodYear,typeName FROM WorkMeta")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                (
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ),
            ))
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let (key, value) = row?;
            map.insert(key, value);
        }
        Ok(map)
    }

    fn attach_history_meta(&self, records: &mut [HistoryRecord]) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let map = self.meta_map()?;
        for record in records {
            if let Some((year, kind)) = map.get(&record.key) {
                if record.vod_year.is_none() {
                    record.vod_year = year.clone();
                }
                if record.type_name.is_none() {
                    record.type_name = kind.clone();
                }
            }
        }
        Ok(())
    }

    fn attach_keep_meta(&self, records: &mut [KeepRecord]) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let map = self.meta_map()?;
        for record in records {
            if let Some((year, kind)) = map.get(&record.key) {
                if record.vod_year.is_none() {
                    record.vod_year = year.clone();
                }
                if record.type_name.is_none() {
                    record.type_name = kind.clone();
                }
            }
        }
        Ok(())
    }

    fn save_meta(&self, key: &str, vod_year: Option<&str>, type_name: Option<&str>) -> Result<()> {
        let year = clean_meta(vod_year);
        let kind = clean_meta(type_name);
        if year.is_none() && kind.is_none() {
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO WorkMeta (`key`,vodYear,typeName) VALUES (?1,?2,?3) ON CONFLICT(`key`) DO UPDATE SET vodYear=COALESCE(excluded.vodYear, WorkMeta.vodYear), typeName=COALESCE(excluded.typeName, WorkMeta.typeName)",
            params![key, year, kind],
        )?;
        Ok(())
    }

    /// 清掉既不在历史也不在收藏里的元数据行。
    fn prune_meta(&self) -> Result<()> {
        self.conn.execute(
            "DELETE FROM WorkMeta WHERE `key` NOT IN (SELECT `key` FROM History) AND `key` NOT IN (SELECT `key` FROM Keep)",
            [],
        )?;
        Ok(())
    }

    // History

    /// 最近 60 条；`since` 为毫秒时间戳下界。
    ///
    /// # Errors
    /// 查询失败。
    pub fn histories(&self, cid: i32, since: i64) -> Result<Vec<HistoryRecord>> {
        self.histories_where(
            history_select!("WHERE cid=?1 AND createTime>=?2 ORDER BY createTime DESC LIMIT 60"),
            params![cid, since],
        )
    }

    /// 最近 60 条历史的条数（与 [`Self::histories`] 同口径，最多 60）。
    ///
    /// 不加载行与元数据，供“我的”页摘要这类只需要计数的场景使用。
    ///
    /// # Errors
    /// 查询失败。
    pub fn histories_count(&self, cid: i32, since: i64) -> Result<i64> {
        let count = self.conn.query_row(
            "SELECT COUNT(*) FROM (SELECT 1 FROM History WHERE cid=?1 AND createTime>=?2 LIMIT 60)",
            params![cid, since],
            |row| row.get(0),
        )?;
        Ok(count)
    }

    /// 按配置与片名查同名历史。
    ///
    /// # Errors
    /// 查询失败。
    pub fn histories_named(&self, cid: i32, name: &str) -> Result<Vec<HistoryRecord>> {
        self.histories_where(
            history_select!("WHERE cid=?1 AND vodName=?2 ORDER BY createTime DESC"),
            params![cid, name],
        )
    }

    /// 全部观看历史，备份用。
    ///
    /// # Errors
    /// 查询失败。
    pub fn all_histories(&self) -> Result<Vec<HistoryRecord>> {
        let mut statement = self
            .conn
            .prepare(history_select!("ORDER BY createTime DESC"))?;
        let rows = statement.query_map([], history_row)?;
        let mut records = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        self.attach_history_meta(&mut records)?;
        Ok(records)
    }

    /// 用导入的数据源数据替换 `Config`/`Site`/`Live` 三张表；历史、收藏等其它表不动。
    ///
    /// # Errors
    /// 清表或任一写入失败；失败时源数据可能处于部分替换状态。
    pub fn replace_sources(
        &self,
        configs: &[ConfigRecord],
        sites: &[SiteRecord],
        live: &[LiveRecord],
    ) -> Result<()> {
        self.conn
            .execute_batch("DELETE FROM Config; DELETE FROM Site; DELETE FROM Live;")?;
        for record in configs {
            let mut record = record.clone();
            record.id = 0;
            self.save_config(&record)?;
        }
        for record in sites {
            self.save_site(record)?;
        }
        for record in live {
            self.save_live(record)?;
        }
        Ok(())
    }

    /// 清空所有表；恢复备份前调用。
    ///
    /// # Errors
    /// 删除失败。
    pub fn clear_all(&self) -> Result<()> {
        self.conn.execute_batch(
            "DELETE FROM Keep; DELETE FROM Site; DELETE FROM Live; DELETE FROM Track; DELETE FROM Config; DELETE FROM Device; DELETE FROM History; DELETE FROM WorkMeta;",
        )?;
        Ok(())
    }

    /// 按主键读取。
    ///
    /// # Errors
    /// 查询失败。
    pub fn history(&self, key: &str) -> Result<Option<HistoryRecord>> {
        let record = self
            .conn
            .query_row(history_select!("WHERE `key`=?1"), [key], history_row)
            .optional()?;
        let mut records: Vec<HistoryRecord> = record.into_iter().collect();
        self.attach_history_meta(&mut records)?;
        Ok(records.pop())
    }

    /// 按主键 upsert。
    ///
    /// # Errors
    /// 写入失败。
    pub fn save_history(&self, record: &HistoryRecord) -> Result<()> {
        self.conn.execute(
            "INSERT INTO History (`key`,vodPic,vodName,vodFlag,vodRemarks,episodeName,episodeUrl,revSort,revPlay,createTime,opening,ending,position,duration,speed,scale,cid,siteKey,vodId) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19) ON CONFLICT(`key`) DO UPDATE SET vodPic=?2,vodName=?3,vodFlag=?4,vodRemarks=?5,episodeName=?6,episodeUrl=?7,revSort=?8,revPlay=?9,createTime=?10,opening=?11,ending=?12,position=?13,duration=?14,speed=?15,scale=?16,cid=?17,siteKey=?18,vodId=?19",
            params![
                record.key, record.vod_pic, record.vod_name, record.vod_flag, record.vod_remarks,
                record.episode_name, record.episode_url, record.rev_sort, record.rev_play,
                record.create_time, record.opening, record.ending, record.position,
                record.duration, record.speed, record.scale, record.cid, record.site_key,
                record.vod_id
            ],
        )?;
        self.save_meta(
            &record.key,
            record.vod_year.as_deref(),
            record.type_name.as_deref(),
        )?;
        Ok(())
    }

    /// # Errors
    /// 删除失败。
    pub fn delete_history(&self, cid: i32, key: &str) -> Result<()> {
        self.run(
            "DELETE FROM History WHERE cid=?1 AND `key`=?2",
            params![cid, key],
        )?;
        self.prune_meta()
    }

    /// 局域网同步历史：按主键 upsert，保留 `createTime` 较新的记录；`force` 先清空全部。
    ///
    /// # Errors
    /// 清空或写入失败。
    pub fn sync_history(&self, records: &[HistoryRecord], force: bool) -> Result<()> {
        if force {
            self.clear_history()?;
        }
        for record in records {
            if record.key.is_empty() {
                continue;
            }
            let mut record = record.clone();
            record.cid = 0;
            if let Some(existing) = self.history(&record.key)?
                && existing.create_time > record.create_time
            {
                continue;
            }
            self.save_history(&record)?;
        }
        Ok(())
    }

    /// 局域网同步收藏：按主键 upsert（`cid` 统一为 0）；`force` 先清空全部。
    ///
    /// # Errors
    /// 清空或写入失败。
    pub fn sync_keeps(&self, records: &[KeepRecord], force: bool) -> Result<()> {
        if force {
            self.clear_keeps()?;
        }
        for record in records {
            if record.key.is_empty() {
                continue;
            }
            let mut record = record.clone();
            record.cid = 0;
            self.save_keep(&record)?;
        }
        Ok(())
    }

    /// 清空全部观看历史（所有 `cid`）。
    ///
    /// # Errors
    /// 删除失败。
    pub fn clear_history(&self) -> Result<()> {
        self.conn.execute("DELETE FROM History", [])?;
        self.prune_meta()
    }

    /// 清空全部收藏（点播与直播）。
    ///
    /// # Errors
    /// 删除失败。
    pub fn clear_keeps(&self) -> Result<()> {
        self.conn.execute("DELETE FROM Keep", [])?;
        self.prune_meta()
    }

    // Site

    /// 全部站点覆盖，备份用。
    ///
    /// # Errors
    /// 查询失败。
    pub fn all_sites(&self) -> Result<Vec<SiteRecord>> {
        let mut statement = self
            .conn
            .prepare("SELECT `key`,searchable,changeable FROM Site ORDER BY `key`")?;
        let rows = statement.query_map([], |row| {
            Ok(SiteRecord {
                key: row.get(0)?,
                searchable: row.get(1)?,
                changeable: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// # Errors
    /// 查询失败。
    pub fn site(&self, key: &str) -> Result<Option<SiteRecord>> {
        Ok(self
            .conn
            .query_row(
                "SELECT `key`,searchable,changeable FROM Site WHERE `key`=?1",
                [key],
                |row| {
                    Ok(SiteRecord {
                        key: row.get(0)?,
                        searchable: row.get(1)?,
                        changeable: row.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    /// # Errors
    /// 写入失败。
    pub fn save_site(&self, record: &SiteRecord) -> Result<()> {
        self.conn.execute(
            "INSERT INTO Site (`key`,searchable,changeable) VALUES (?1,?2,?3) ON CONFLICT(`key`) DO UPDATE SET searchable=?2,changeable=?3",
            params![record.key, record.searchable, record.changeable],
        )?;
        Ok(())
    }

    // Keep

    /// # Errors
    /// 查询失败。
    pub fn keeps(&self) -> Result<Vec<KeepRecord>> {
        let mut statement = self.conn.prepare(
            "SELECT `key`,siteName,vodName,vodPic,createTime,type,cid,siteKey,vodId FROM Keep ORDER BY createTime DESC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(KeepRecord {
                key: row.get(0)?,
                site_name: row.get(1)?,
                vod_name: row.get(2)?,
                vod_pic: row.get(3)?,
                create_time: row.get(4)?,
                kind: row.get(5)?,
                cid: row.get(6)?,
                site_key: row.get(7)?,
                vod_id: row.get(8)?,
                vod_year: None,
                type_name: None,
            })
        })?;
        let mut records = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        self.attach_keep_meta(&mut records)?;
        Ok(records)
    }

    /// 指定类型收藏的条数，不加载行与元数据。
    ///
    /// # Errors
    /// 查询失败。
    pub fn keeps_count(&self, kind: i32) -> Result<i64> {
        let count = self.conn.query_row(
            "SELECT COUNT(*) FROM Keep WHERE type=?1",
            params![kind],
            |row| row.get(0),
        )?;
        Ok(count)
    }

    /// 按主键查收藏；不存在返回 `None`。
    ///
    /// # Errors
    /// 查询失败。
    pub fn keep(&self, key: &str) -> Result<Option<KeepRecord>> {
        let mut statement = self.conn.prepare(
            "SELECT `key`,siteName,vodName,vodPic,createTime,type,cid,siteKey,vodId FROM Keep WHERE `key` = ?1",
        )?;
        let mut rows = statement.query_map([key], |row| {
            Ok(KeepRecord {
                key: row.get(0)?,
                site_name: row.get(1)?,
                vod_name: row.get(2)?,
                vod_pic: row.get(3)?,
                create_time: row.get(4)?,
                kind: row.get(5)?,
                cid: row.get(6)?,
                site_key: row.get(7)?,
                vod_id: row.get(8)?,
                vod_year: None,
                type_name: None,
            })
        })?;
        let record = rows.next().transpose()?;
        let mut records: Vec<KeepRecord> = record.into_iter().collect();
        self.attach_keep_meta(&mut records)?;
        Ok(records.pop())
    }

    /// # Errors
    /// 删除失败。
    pub fn delete_keep(&self, key: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM Keep WHERE `key` = ?1", params![key])?;
        self.prune_meta()
    }

    /// # Errors
    /// 写入失败。
    pub fn save_keep(&self, record: &KeepRecord) -> Result<()> {
        self.conn.execute(
            "INSERT INTO Keep (`key`,siteName,vodName,vodPic,createTime,type,cid,siteKey,vodId) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(`key`) DO UPDATE SET siteName=?2,vodName=?3,vodPic=?4,createTime=?5,type=?6,cid=?7,siteKey=?8,vodId=?9",
            params![record.key, record.site_name, record.vod_name, record.vod_pic, record.create_time, record.kind, record.cid, record.site_key, record.vod_id],
        )?;
        self.save_meta(
            &record.key,
            record.vod_year.as_deref(),
            record.type_name.as_deref(),
        )?;
        Ok(())
    }

    // Device

    /// # Errors
    /// 查询失败。
    pub fn devices(&self) -> Result<Vec<DeviceRecord>> {
        let mut statement = self
            .conn
            .prepare("SELECT id,uuid,name,ip,type FROM Device ORDER BY id")?;
        let rows = statement.query_map([], |row| {
            Ok(DeviceRecord {
                id: row.get(0)?,
                uuid: row.get(1)?,
                name: row.get(2)?,
                ip: row.get(3)?,
                kind: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// # Errors
    /// 写入失败。
    pub fn save_device(&self, record: &DeviceRecord) -> Result<()> {
        if record.id > 0 {
            self.conn.execute(
                "UPDATE Device SET uuid=?1,name=?2,ip=?3,type=?4 WHERE id=?5",
                params![record.uuid, record.name, record.ip, record.kind, record.id],
            )?;
        } else {
            self.conn.execute(
                "INSERT INTO Device (uuid,name,ip,type) VALUES (?1,?2,?3,?4)",
                params![record.uuid, record.name, record.ip, record.kind],
            )?;
        }
        Ok(())
    }

    // Live

    /// 全部直播源记录，备份用。
    ///
    /// # Errors
    /// 查询失败。
    pub fn all_live(&self) -> Result<Vec<LiveRecord>> {
        let mut statement = self
            .conn
            .prepare("SELECT name,keep,boot,pass FROM Live ORDER BY name")?;
        let rows = statement.query_map([], |row| {
            Ok(LiveRecord {
                name: row.get(0)?,
                keep: row.get(1)?,
                boot: row.get(2)?,
                pass: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// # Errors
    /// 查询失败。
    pub fn live(&self, name: &str) -> Result<Option<LiveRecord>> {
        Ok(self
            .conn
            .query_row(
                "SELECT name,keep,boot,pass FROM Live WHERE name=?1",
                [name],
                |row| {
                    Ok(LiveRecord {
                        name: row.get(0)?,
                        keep: row.get(1)?,
                        boot: row.get(2)?,
                        pass: row.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    /// # Errors
    /// 写入失败。
    pub fn save_live(&self, record: &LiveRecord) -> Result<()> {
        self.conn.execute(
            "INSERT INTO Live (name,keep,boot,pass) VALUES (?1,?2,?3,?4) ON CONFLICT(name) DO UPDATE SET keep=?2,boot=?3,pass=?4",
            params![record.name, record.keep, record.boot, record.pass],
        )?;
        Ok(())
    }

    // Track

    /// # Errors
    /// 查询失败。
    pub fn tracks(&self) -> Result<Vec<TrackRecord>> {
        let mut statement = self.conn.prepare(
            "SELECT id,type,role,ordinal,`key`,name,format,label,language,mimeType,selected FROM Track ORDER BY id",
        )?;
        let rows = statement.query_map([], track_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// 插入或按 id 更新。
    ///
    /// # Errors
    /// 写入失败。
    pub fn save_track(&self, record: &TrackRecord) -> Result<()> {
        if record.id > 0 {
            self.conn.execute(
                "UPDATE Track SET type=?1,role=?2,ordinal=?3,`key`=?4,name=?5,format=?6,label=?7,language=?8,mimeType=?9,selected=?10 WHERE id=?11",
                params![
                    record.kind, record.role, record.ordinal, record.key, record.name,
                    record.format, record.label, record.language, record.mime_type,
                    record.selected, record.id
                ],
            )?;
        } else {
            self.conn.execute(
                "INSERT INTO Track (type,role,ordinal,`key`,name,format,label,language,mimeType,selected) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![
                    record.kind, record.role, record.ordinal, record.key, record.name,
                    record.format, record.label, record.language, record.mime_type,
                    record.selected
                ],
            )?;
        }
        Ok(())
    }
}

fn clean_meta(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn history_row(row: &Row<'_>) -> rusqlite::Result<HistoryRecord> {
    Ok(HistoryRecord {
        key: row.get(0)?,
        vod_pic: row.get(1)?,
        vod_name: row.get(2)?,
        vod_flag: row.get(3)?,
        vod_remarks: row.get(4)?,
        episode_name: row.get(5)?,
        episode_url: row.get(6)?,
        rev_sort: row.get(7)?,
        rev_play: row.get(8)?,
        create_time: row.get(9)?,
        opening: row.get(10)?,
        ending: row.get(11)?,
        position: row.get(12)?,
        duration: row.get(13)?,
        speed: row.get(14)?,
        scale: row.get(15)?,
        cid: row.get(16)?,
        site_key: row.get(17)?,
        vod_id: row.get(18)?,
        vod_year: None,
        type_name: None,
    })
}

fn config_row(row: &Row<'_>) -> rusqlite::Result<ConfigRecord> {
    Ok(ConfigRecord {
        id: row.get(0)?,
        kind: row.get(1)?,
        time: row.get(2)?,
        url: row.get(3)?,
        json: row.get(4)?,
        name: row.get(5)?,
        logo: row.get(6)?,
        home: row.get(7)?,
        parse: row.get(8)?,
    })
}

fn track_row(row: &Row<'_>) -> rusqlite::Result<TrackRecord> {
    Ok(TrackRecord {
        id: row.get(0)?,
        kind: row.get(1)?,
        role: row.get(2)?,
        ordinal: row.get(3)?,
        key: row.get(4)?,
        name: row.get(5)?,
        format: row.get(6)?,
        label: row.get(7)?,
        language: row.get(8)?,
        mime_type: row.get(9)?,
        selected: row.get(10)?,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn database() -> Database {
        Database::open_in_memory().unwrap()
    }

    #[test]
    fn fresh_database_is_v36_with_all_eight_tables() {
        let database = database();
        assert_eq!(database.version().unwrap(), SCHEMA_VERSION);
        let mut statement = database
            .conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
            .unwrap();
        let tables: Vec<String> = statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            tables,
            [
                "Config", "Device", "History", "Keep", "Live", "Site", "Track", "WorkMeta"
            ]
        );
    }

    #[test]
    fn history_and_keep_carry_year_and_type_metadata() {
        let database = database();
        database
            .save_history(&HistoryRecord {
                key: "a".into(),
                vod_name: Some("影片".into()),
                create_time: 1,
                vod_year: Some("2025".into()),
                type_name: Some("剧情".into()),
                ..HistoryRecord::default()
            })
            .unwrap();
        database
            .save_keep(&KeepRecord {
                key: "k".into(),
                vod_name: Some("收藏".into()),
                create_time: 1,
                vod_year: Some("2024".into()),
                type_name: Some("喜剧".into()),
                ..KeepRecord::default()
            })
            .unwrap();
        let history = database.history("a").unwrap().unwrap();
        assert_eq!(history.vod_year.as_deref(), Some("2025"));
        assert_eq!(history.type_name.as_deref(), Some("剧情"));
        let history_list = database.histories(0, 0).unwrap();
        assert_eq!(history_list[0].vod_year.as_deref(), Some("2025"));
        let keep = database.keep("k").unwrap().unwrap();
        assert_eq!(keep.vod_year.as_deref(), Some("2024"));
        assert_eq!(keep.type_name.as_deref(), Some("喜剧"));
        let keep_list = database.keeps().unwrap();
        assert_eq!(keep_list[0].type_name.as_deref(), Some("喜剧"));

        // 再次保存不带元数据的记录时，保留已有的年份/类别。
        database
            .save_history(&HistoryRecord {
                key: "a".into(),
                vod_name: Some("影片".into()),
                create_time: 2,
                ..HistoryRecord::default()
            })
            .unwrap();
        let history = database.history("a").unwrap().unwrap();
        assert_eq!(history.vod_year.as_deref(), Some("2025"));
        assert_eq!(history.type_name.as_deref(), Some("剧情"));

        // 删掉记录后，不再被任何记录引用的元数据行一并清理。
        database.delete_history(0, "a").unwrap();
        let meta: i64 = database
            .conn
            .query_row("SELECT COUNT(*) FROM WorkMeta WHERE `key`='a'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(meta, 0);
        // 收藏里的元数据不受影响。
        assert_eq!(
            database.keep("k").unwrap().unwrap().vod_year.as_deref(),
            Some("2024")
        );
    }

    #[test]
    fn tv_export_database_without_work_meta_opens_and_stores_metadata() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)
            .unwrap();
        let database = Database::init(conn).unwrap();
        let tables: i64 = database
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='WorkMeta'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tables, 1, "打开已有数据库时补建 WorkMeta");
        database
            .save_keep(&KeepRecord {
                key: "k".into(),
                vod_name: Some("收藏".into()),
                create_time: 1,
                vod_year: Some("2024".into()),
                type_name: Some("喜剧".into()),
                ..KeepRecord::default()
            })
            .unwrap();
        let keep = database.keep("k").unwrap().unwrap();
        assert_eq!(keep.vod_year.as_deref(), Some("2024"));
        assert_eq!(keep.type_name.as_deref(), Some("喜剧"));
    }

    #[test]
    fn config_upserts_by_url_and_kind_and_orders_by_time() {
        let database = database();
        let mut first = ConfigRecord {
            kind: 0,
            time: 10,
            url: Some("https://a.example".into()),
            name: Some("A".into()),
            ..ConfigRecord::default()
        };
        database.save_config(&first).unwrap();
        first.name = Some("A2".into());
        first.time = 20;
        database.save_config(&first).unwrap();
        database
            .save_config(&ConfigRecord {
                kind: 1,
                time: 5,
                url: Some("https://live.example".into()),
                ..ConfigRecord::default()
            })
            .unwrap();

        let vod = database.configs(0).unwrap();
        assert_eq!(vod.len(), 1);
        assert_eq!(vod[0].name.as_deref(), Some("A2"));
        assert_eq!(vod[0].time, 20);
        assert_eq!(database.configs(1).unwrap().len(), 1);

        database.delete_config("https://a.example", 0).unwrap();
        assert!(database.configs(0).unwrap().is_empty());
    }

    #[test]
    fn keep_round_trips_and_deletes_by_key() {
        let database = database();
        let record = KeepRecord {
            key: "site@@@100@@@0".into(),
            site_name: Some("站点".into()),
            vod_name: Some("影片".into()),
            create_time: 5,
            ..KeepRecord::default()
        };
        database.save_keep(&record).unwrap();
        assert_eq!(database.keep(&record.key).unwrap(), Some(record.clone()));
        assert_eq!(database.keeps().unwrap().len(), 1);
        database.delete_keep(&record.key).unwrap();
        assert!(database.keep(&record.key).unwrap().is_none());
        assert!(database.keeps().unwrap().is_empty());
    }

    #[test]
    fn histories_named_filters_by_cid_and_name() {
        let database = Database::open_in_memory().unwrap();
        for (key, name, cid) in [
            ("a@@@1@@@0", "同名剧", 0),
            ("b@@@2@@@0", "同名剧", 0),
            ("c@@@3@@@0", "另一部", 0),
            ("d@@@4@@@1", "同名剧", 1),
        ] {
            database
                .save_history(&HistoryRecord {
                    key: key.to_owned(),
                    vod_name: Some(name.to_owned()),
                    cid,
                    ..HistoryRecord::default()
                })
                .unwrap();
        }
        let found: Vec<String> = database
            .histories_named(0, "同名剧")
            .unwrap()
            .into_iter()
            .map(|record| record.key)
            .collect();
        assert_eq!(found.len(), 2);
        assert!(found.contains(&"a@@@1@@@0".to_owned()));
        assert!(found.contains(&"b@@@2@@@0".to_owned()));
    }

    #[test]
    fn history_round_trips_and_filters_by_cid_and_time() {
        let database = database();
        let record = HistoryRecord {
            key: "https://v.example/1".into(),
            vod_name: Some("Show".into()),
            create_time: 100,
            speed: 1.25,
            scale: -1,
            cid: 7,
            ..HistoryRecord::default()
        };
        database.save_history(&record).unwrap();
        let loaded = database.history(&record.key).unwrap().unwrap();
        assert_eq!(loaded, record);
        assert_eq!(database.histories(7, 100).unwrap(), vec![record.clone()]);
        assert!(database.histories(7, 101).unwrap().is_empty());
        assert!(database.histories(8, 0).unwrap().is_empty());

        let mut updated = record.clone();
        updated.position = 999;
        database.save_history(&updated).unwrap();
        assert_eq!(
            database.history(&record.key).unwrap().unwrap().position,
            999
        );
        database.delete_history(7, &record.key).unwrap();
        assert!(database.history(&record.key).unwrap().is_none());
    }

    #[test]
    fn site_keep_live_device_and_track_round_trip() {
        let database = database();

        database
            .save_site(&SiteRecord {
                key: "a".into(),
                searchable: Some(1),
                changeable: None,
            })
            .unwrap();
        assert_eq!(database.site("a").unwrap().unwrap().searchable, Some(1));

        let keep = KeepRecord {
            key: "k".into(),
            vod_name: Some("V".into()),
            create_time: 1,
            kind: 0,
            cid: 0,
            ..KeepRecord::default()
        };
        database.save_keep(&keep).unwrap();
        assert_eq!(database.keeps().unwrap(), vec![keep]);

        let live = LiveRecord {
            name: "L".into(),
            boot: true,
            pass: false,
            ..LiveRecord::default()
        };
        database.save_live(&live).unwrap();
        assert_eq!(database.live("L").unwrap(), Some(live));

        let device = DeviceRecord {
            uuid: Some("u".into()),
            name: Some("D".into()),
            ip: Some("1.2.3.4".into()),
            kind: 1,
            ..DeviceRecord::default()
        };
        database.save_device(&device).unwrap();
        assert_eq!(database.devices().unwrap().len(), 1);

        let track = TrackRecord {
            kind: 1,
            role: 2,
            ordinal: 0,
            selected: true,
            ..TrackRecord::default()
        };
        database.save_track(&track).unwrap();
        assert_eq!(database.tracks().unwrap().len(), 1);
        assert!(database.tracks().unwrap()[0].selected);
    }

    #[test]
    fn count_queries_match_list_queries() {
        let database = database();
        for index in 0..70 {
            database
                .save_history(&HistoryRecord {
                    key: format!("h{index}"),
                    create_time: 100 + index,
                    ..HistoryRecord::default()
                })
                .unwrap();
        }
        database
            .save_history(&HistoryRecord {
                key: "old".into(),
                create_time: 1,
                ..HistoryRecord::default()
            })
            .unwrap();
        assert_eq!(database.histories(0, 50).unwrap().len(), 60);
        assert_eq!(database.histories_count(0, 50).unwrap(), 60);
        assert_eq!(database.histories(0, 10_000).unwrap().len(), 0);
        assert_eq!(database.histories_count(0, 10_000).unwrap(), 0);
        for (index, kind) in [0, 1, 1, 2].into_iter().enumerate() {
            database
                .save_keep(&KeepRecord {
                    key: format!("k{index}"),
                    kind,
                    ..KeepRecord::default()
                })
                .unwrap();
        }
        for kind in 0..=2 {
            let listed = database
                .keeps()
                .unwrap()
                .into_iter()
                .filter(|record| record.kind == kind)
                .count();
            assert_eq!(
                usize::try_from(database.keeps_count(kind).unwrap()).unwrap(),
                listed
            );
        }
    }

    #[test]
    fn sync_history_merges_newer_records_and_force_replaces() {
        let database = database();
        let old = HistoryRecord {
            key: "a".into(),
            vod_name: Some("旧".into()),
            create_time: 10,
            cid: 3,
            ..HistoryRecord::default()
        };
        database.save_history(&old).unwrap();
        let newer = HistoryRecord {
            key: "a".into(),
            vod_name: Some("新".into()),
            create_time: 20,
            cid: 5,
            ..HistoryRecord::default()
        };
        let stale = HistoryRecord {
            key: "a".into(),
            vod_name: Some("过期".into()),
            create_time: 5,
            cid: 5,
            ..HistoryRecord::default()
        };
        let added = HistoryRecord {
            key: "b".into(),
            create_time: 1,
            cid: 9,
            ..HistoryRecord::default()
        };
        database
            .sync_history(&[stale, newer, added], false)
            .unwrap();
        assert_eq!(
            database.history("a").unwrap().unwrap().vod_name,
            Some("新".into())
        );
        assert_eq!(database.history("a").unwrap().unwrap().cid, 0);
        assert_eq!(database.history("b").unwrap().unwrap().cid, 0);
        database.sync_history(&[old], true).unwrap();
        assert_eq!(database.histories(0, 0).unwrap().len(), 1);
        assert_eq!(
            database.history("a").unwrap().unwrap().vod_name,
            Some("旧".into())
        );
    }

    #[test]
    fn sync_keeps_upserts_and_force_clears() {
        let database = database();
        let keep = KeepRecord {
            key: "k".into(),
            vod_name: Some("剧".into()),
            kind: 1,
            cid: 4,
            ..KeepRecord::default()
        };
        database
            .sync_keeps(std::slice::from_ref(&keep), false)
            .unwrap();
        let stored = database.keep("k").unwrap().unwrap();
        assert_eq!(stored.kind, 1);
        assert_eq!(stored.cid, 0);
        let other = KeepRecord {
            key: "other".into(),
            ..KeepRecord::default()
        };
        database.sync_keeps(&[other], true).unwrap();
        assert!(database.keep("k").unwrap().is_none());
        assert!(database.keep("other").unwrap().is_some());
    }

    #[test]
    fn replace_sources_swaps_only_source_tables() {
        let database = database();
        database
            .save_history(&HistoryRecord {
                key: "h".into(),
                vod_name: Some("历史".into()),
                create_time: 1,
                ..HistoryRecord::default()
            })
            .unwrap();
        database
            .save_keep(&KeepRecord {
                key: "k".into(),
                vod_name: Some("收藏".into()),
                create_time: 1,
                ..KeepRecord::default()
            })
            .unwrap();
        database
            .save_config(&ConfigRecord {
                url: Some("https://old.example/c.json".into()),
                ..ConfigRecord::default()
            })
            .unwrap();
        database
            .save_site(&SiteRecord {
                key: "old".into(),
                ..SiteRecord::default()
            })
            .unwrap();
        database
            .save_live(&LiveRecord {
                name: "旧直播".into(),
                ..LiveRecord::default()
            })
            .unwrap();

        database
            .replace_sources(
                &[ConfigRecord {
                    id: 99,
                    url: Some("https://new.example/c.json".into()),
                    json: Some("{}".into()),
                    ..ConfigRecord::default()
                }],
                &[SiteRecord {
                    key: "new".into(),
                    ..SiteRecord::default()
                }],
                &[LiveRecord {
                    name: "新直播".into(),
                    ..LiveRecord::default()
                }],
            )
            .unwrap();

        let configs = database.all_configs().unwrap();
        assert_eq!(configs.len(), 1);
        assert_eq!(
            configs[0].url.as_deref(),
            Some("https://new.example/c.json")
        );
        assert_ne!(configs[0].id, 99, "导入的 Config 重新分配自增 id");
        assert_eq!(database.all_sites().unwrap()[0].key, "new");
        assert_eq!(database.all_live().unwrap()[0].name, "新直播");
        assert!(database.history("h").unwrap().is_some(), "历史不受影响");
        assert!(database.keep("k").unwrap().is_some(), "收藏不受影响");
    }

    #[test]
    fn stale_schema_columns_are_rebuilt() {
        let conn = Connection::open_in_memory().unwrap();
        // 旧构建写下的 v36 库：Keep/History 缺 siteKey/vodId/episodeName 列。
        conn.execute_batch(
            "CREATE TABLE Keep (`key` TEXT NOT NULL, siteName TEXT, vodName TEXT, vodPic TEXT, createTime INTEGER NOT NULL, type INTEGER NOT NULL, cid INTEGER NOT NULL, PRIMARY KEY(`key`));
             CREATE TABLE History (`key` TEXT NOT NULL, vodPic TEXT, vodName TEXT, vodFlag TEXT, vodRemarks TEXT, episodeUrl TEXT, revSort INTEGER NOT NULL, revPlay INTEGER NOT NULL, createTime INTEGER NOT NULL, opening INTEGER NOT NULL, ending INTEGER NOT NULL, position INTEGER NOT NULL, duration INTEGER NOT NULL, speed REAL NOT NULL, scale INTEGER NOT NULL, cid INTEGER NOT NULL, PRIMARY KEY(`key`));
             INSERT INTO Keep VALUES ('old', NULL, '旧收藏', NULL, 1, 0, 0);",
        )
        .unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)
            .unwrap();

        let database = Database::init(conn).unwrap();
        assert!(database.keeps().unwrap().is_empty(), "旧结构库直接重建");
        let record = KeepRecord {
            key: "k".into(),
            site_name: Some("站".into()),
            vod_name: Some("收藏".into()),
            create_time: 2,
            ..KeepRecord::default()
        };
        database.save_keep(&record).unwrap();
        assert_eq!(database.keep("k").unwrap(), Some(record));
    }

    #[test]
    fn older_schema_version_is_rebuilt() {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 35).unwrap();
        let database = Database::init(conn).unwrap();
        assert_eq!(database.version().unwrap(), SCHEMA_VERSION);
        database
            .save_keep(&KeepRecord {
                key: "k".into(),
                create_time: 1,
                ..KeepRecord::default()
            })
            .unwrap();
        assert!(database.keep("k").unwrap().is_some());
    }

    #[test]
    fn refuses_newer_schema() {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 37).unwrap();
        assert!(matches!(
            Database::init(conn),
            Err(StoreError::UnsupportedVersion(37))
        ));
    }
}
