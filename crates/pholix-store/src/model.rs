//! Room v36 的七张表记录；字段名与 Gson 备份 JSON 一致。

use serde::{Deserialize, Serialize};

/// `Keep`：收藏。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct KeepRecord {
    pub key: String,
    pub site_name: Option<String>,
    pub vod_name: Option<String>,
    pub vod_pic: Option<String>,
    pub create_time: i64,
    #[serde(rename = "type")]
    pub kind: i32,
    pub cid: i32,
    /// 来源站点 key：作品键不含站点，重新打开详情时靠它找回来源。
    pub site_key: Option<String>,
    /// 来源站点内的影片 id。
    pub vod_id: Option<String>,
    /// 影片年份（历史/收藏搜索用；收藏表没有这一列，落在 pholix 的 WorkMeta 表）。
    pub vod_year: Option<String>,
    /// 影片类别（如「电影」「国产动漫」；搜索用，同上）。
    pub type_name: Option<String>,
}

/// `Site`：站点开关覆盖。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SiteRecord {
    pub key: String,
    pub searchable: Option<i32>,
    pub changeable: Option<i32>,
}

/// `Live`：直播源收藏与启动项。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LiveRecord {
    pub name: String,
    pub keep: Option<String>,
    pub boot: bool,
    pub pass: bool,
}

/// `Track`：字幕/音轨偏好。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TrackRecord {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: i32,
    pub role: i32,
    pub ordinal: i32,
    pub key: Option<String>,
    pub name: Option<String>,
    pub format: Option<String>,
    pub label: Option<String>,
    pub language: Option<String>,
    pub mime_type: Option<String>,
    pub selected: bool,
}

/// `Config`：订阅配置。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ConfigRecord {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: i32,
    pub time: i64,
    pub url: Option<String>,
    pub json: Option<String>,
    pub name: Option<String>,
    pub logo: Option<String>,
    pub home: Option<String>,
    pub parse: Option<String>,
}

/// `Device`：投屏/遥控设备。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceRecord {
    pub id: i64,
    pub uuid: Option<String>,
    pub name: Option<String>,
    pub ip: Option<String>,
    #[serde(rename = "type")]
    pub kind: i32,
}

/// `History`：播放历史。
///
/// 默认值与 `History` 构造函数一致：`speed = 1.0`，`scale = -1`（未设置）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HistoryRecord {
    pub key: String,
    pub vod_pic: Option<String>,
    pub vod_name: Option<String>,
    pub vod_flag: Option<String>,
    pub vod_remarks: Option<String>,
    /// 上次看到的剧集名（如「第2集」）；续播卡片副标题用。
    pub episode_name: Option<String>,
    pub episode_url: Option<String>,
    pub rev_sort: bool,
    pub rev_play: bool,
    pub create_time: i64,
    pub opening: i64,
    pub ending: i64,
    pub position: i64,
    pub duration: i64,
    pub speed: f32,
    pub scale: i32,
    pub cid: i32,
    /// 来源站点 key：作品键不含站点，续播时靠它找回请求头与站点类型。
    pub site_key: Option<String>,
    /// 来源站点内的影片 id。
    pub vod_id: Option<String>,
    /// 影片年份（历史/收藏搜索用；历史表没有这一列，落在 pholix 的 WorkMeta 表）。
    pub vod_year: Option<String>,
    /// 影片类别（如「电影」「国产动漫」；搜索用，同上）。
    pub type_name: Option<String>,
}

impl Default for HistoryRecord {
    fn default() -> Self {
        Self {
            key: String::new(),
            vod_pic: None,
            vod_name: None,
            vod_flag: None,
            vod_remarks: None,
            episode_name: None,
            episode_url: None,
            rev_sort: false,
            rev_play: false,
            create_time: 0,
            opening: 0,
            ending: 0,
            position: 0,
            duration: 0,
            speed: 1.0,
            scale: -1,
            cid: 0,
            site_key: None,
            vod_id: None,
            vod_year: None,
            type_name: None,
        }
    }
}
