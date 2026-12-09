//! 双城天气后台服务（公司 + 家里）、7 日 / 12 小时逐小时预报、可选和风天气双源、IP 自动定位与离线 NOAA 日出日落计算。

pub mod qweather;
pub use qweather::{
    current_qweather_month_usage, delete_qweather_api_key, has_qweather_api_key,
    load_qweather_api_key, normalize_qweather_host, save_qweather_api_key, WeatherSource,
    QWEATHER_MONTHLY_SOFT_LIMIT, WEATHER_CREDENTIAL_SERVICE,
};

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, Offset, TimeZone};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub fn plugin_meta() -> pawkit_core::PluginMeta {
    pawkit_core::PluginMeta {
        id: "weather".into(),
        name: "双城天气".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        description: "工作与家里双城实时天气、7 日预报、IP 自动定位与离线 NOAA 日出日落计算".into(),
        author: "Pawkit".into(),
        category: pawkit_core::PluginCategory::Info,
        origin: pawkit_core::PluginOrigin::Builtin,
        default_enabled: true,
        has_panel: true,
        has_capsule: true,
        has_settings: true,
        keywords: vec![
            "weather".into(),
            "forecast".into(),
            "sun".into(),
            "天气".into(),
            "双城".into(),
            "日出日落".into(),
        ],
    }
}

// ==================== 双城天气后台服务（公司 + 家里） ====================

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SunTimes {
    pub day_start: i64,
    pub day_end: i64,
    pub sunrise: i64,
    pub sunset: i64,
    pub timezone: String,
}

impl SunTimes {
    pub fn midpoint(&self) -> i64 {
        (self.sunrise + self.sunset) / 2
    }

    pub fn daylight_secs(&self) -> i64 {
        (self.sunset - self.sunrise).max(0)
    }

    pub fn night_secs(&self) -> i64 {
        (86_400 - self.daylight_secs()).max(0)
    }

    pub fn progress(&self, now_unix: i64) -> Option<f32> {
        if !(self.sunrise..=self.sunset).contains(&now_unix) {
            return None;
        }
        Some(
            ((now_unix - self.sunrise) as f32 / (self.sunset - self.sunrise).max(1) as f32)
                .clamp(0.0, 1.0),
        )
    }

    pub fn day_fraction_24h(&self, ts: i64) -> f32 {
        ((ts - self.day_start) as f32 / (self.day_end - self.day_start).max(1) as f32)
            .clamp(0.0, 1.0)
    }

    pub fn format_hm(&self, ts: i64) -> String {
        let Some(utc_dt) = DateTime::from_timestamp(ts, 0) else {
            return "--:--".into();
        };
        if let Ok(zone) = self.timezone.parse::<chrono_tz::Tz>() {
            utc_dt.with_timezone(&zone).format("%H:%M").to_string()
        } else {
            utc_dt.with_timezone(&Local).format("%H:%M").to_string()
        }
    }

    pub fn clock(&self, ts: i64) -> String {
        self.format_hm(ts)
    }
}

fn local_ts_for_tz(ndt: NaiveDateTime, tz_opt: Option<chrono_tz::Tz>) -> Option<i64> {
    if let Some(zone) = tz_opt {
        zone.from_local_datetime(&ndt)
            .earliest()
            .or_else(|| zone.from_local_datetime(&ndt).latest())
            .map(|dt| dt.timestamp())
    } else {
        Local
            .from_local_datetime(&ndt)
            .earliest()
            .or_else(|| Local.from_local_datetime(&ndt).latest())
            .map(|dt| dt.timestamp())
    }
}

/// 离线 NOAA 太阳位置算法：在网络缓存缺失日出日落或单测离线输入时，计算指定日期与经纬度的日出日落时间。
pub fn estimate_sun_times_noaa(
    date: NaiveDate,
    lat_deg: f64,
    lon_deg: f64,
    tz_name: Option<&str>,
) -> SunTimes {
    let parsed_tz = tz_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<chrono_tz::Tz>().ok());
    let timezone = if let Some(tz) = parsed_tz {
        tz.to_string()
    } else {
        tz_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Local")
            .to_string()
    };

    let next_date = date.succ_opt().unwrap_or(date);
    let fallback_start = date
        .and_hms_opt(0, 0, 0)
        .map(|ndt| ndt.and_utc().timestamp())
        .unwrap_or(0);
    let day_start = date
        .and_hms_opt(0, 0, 0)
        .and_then(|ndt| local_ts_for_tz(ndt, parsed_tz))
        .unwrap_or(fallback_start);
    let day_end = next_date
        .and_hms_opt(0, 0, 0)
        .and_then(|ndt| local_ts_for_tz(ndt, parsed_tz))
        .filter(|&end| end > day_start)
        .unwrap_or(day_start + 86_400);

    let tz_offset_secs = if let Some(zone) = parsed_tz {
        date.and_hms_opt(12, 0, 0)
            .and_then(|ndt| zone.from_local_datetime(&ndt).earliest())
            .map(|dt| dt.offset().fix().local_minus_utc())
            .unwrap_or(8 * 3600)
    } else {
        date.and_hms_opt(12, 0, 0)
            .and_then(|ndt| Local.from_local_datetime(&ndt).earliest())
            .map(|dt| dt.offset().local_minus_utc())
            .unwrap_or(8 * 3600)
    };
    let tz_offset_hours = tz_offset_secs as f64 / 3600.0;

    let lat_rad = lat_deg.clamp(-89.5, 89.5).to_radians();
    let lon = lon_deg.clamp(-180.0, 180.0);
    let doy = date.ordinal() as f64;
    let diy = if date.leap_year() { 366.0 } else { 365.0 };
    let gamma = 2.0 * std::f64::consts::PI / diy * (doy - 0.5);

    let eqtime = 229.18
        * (0.000075 + 0.001868 * gamma.cos()
            - 0.032077 * gamma.sin()
            - 0.014615 * (2.0 * gamma).cos()
            - 0.040849 * (2.0 * gamma).sin());
    let decl = 0.006918 - 0.399912 * gamma.cos() + 0.070257 * gamma.sin()
        - 0.006758 * (2.0 * gamma).cos()
        + 0.000907 * (2.0 * gamma).sin()
        - 0.002697 * (3.0 * gamma).cos()
        + 0.00148 * (3.0 * gamma).sin();

    let zenith_cos = 90.833_f64.to_radians().cos();
    let denom = (lat_rad.cos() * decl.cos()).max(1e-6);
    let cos_ha = ((zenith_cos / denom) - lat_rad.tan() * decl.tan()).clamp(-0.9999, 0.9999);
    let ha_deg = cos_ha.acos().to_degrees();

    let sunrise_mins = 720.0 - 4.0 * (lon + ha_deg) - eqtime + tz_offset_hours * 60.0;
    let sunset_mins = 720.0 - 4.0 * (lon - ha_deg) - eqtime + tz_offset_hours * 60.0;

    let span_secs = (day_end - day_start).max(3600);
    let sr_hi = (span_secs - 120).max(60);
    let sr_off = ((sunrise_mins * 60.0).round() as i64).clamp(60, sr_hi);
    let ss_lo = sr_off + 60;
    let ss_hi = (span_secs - 60).max(ss_lo);
    let ss_off = ((sunset_mins * 60.0).round() as i64).clamp(ss_lo, ss_hi);

    SunTimes {
        day_start,
        day_end,
        sunrise: day_start + sr_off,
        sunset: day_start + ss_off,
        timezone,
    }
}

fn known_city_coords(city: &str) -> Option<(f64, f64, &'static str)> {
    let trimmed = city.trim();
    if trimmed.is_empty() {
        return None;
    }
    let base = trimmed
        .strip_suffix(['市', '区', '县', '省'])
        .filter(|b| b.chars().count() >= 2)
        .unwrap_or(trimmed);
    const CITIES: &[(&str, f64, f64, &str)] = &[
        ("北京", 39.9042, 116.4074, "Asia/Shanghai"),
        ("上海", 31.2304, 121.4737, "Asia/Shanghai"),
        ("广州", 23.1291, 113.2644, "Asia/Shanghai"),
        ("深圳", 22.5431, 114.0579, "Asia/Shanghai"),
        ("杭州", 30.2741, 120.1551, "Asia/Shanghai"),
        ("成都", 30.5728, 104.0668, "Asia/Shanghai"),
        ("重庆", 29.5630, 106.5516, "Asia/Shanghai"),
        ("武汉", 30.5928, 114.3055, "Asia/Shanghai"),
        ("西安", 34.3416, 108.9398, "Asia/Shanghai"),
        ("南京", 32.0603, 118.7969, "Asia/Shanghai"),
        ("苏州", 31.2989, 120.5853, "Asia/Shanghai"),
        ("天津", 39.0842, 117.2010, "Asia/Shanghai"),
        ("长沙", 28.2282, 112.9388, "Asia/Shanghai"),
        ("郑州", 34.7466, 113.6253, "Asia/Shanghai"),
        ("东莞", 23.0207, 113.7518, "Asia/Shanghai"),
        ("佛山", 23.0215, 113.1214, "Asia/Shanghai"),
        ("宁波", 29.8683, 121.5440, "Asia/Shanghai"),
        ("青岛", 36.0671, 120.3826, "Asia/Shanghai"),
        ("合肥", 31.8206, 117.2272, "Asia/Shanghai"),
        ("福州", 26.0745, 119.2965, "Asia/Shanghai"),
        ("厦门", 24.4798, 118.0894, "Asia/Shanghai"),
        ("济南", 36.6512, 117.1201, "Asia/Shanghai"),
        ("大连", 38.9140, 121.6147, "Asia/Shanghai"),
        ("沈阳", 41.8057, 123.4315, "Asia/Shanghai"),
        ("哈尔滨", 45.8038, 126.5349, "Asia/Shanghai"),
        ("长春", 43.8171, 125.3235, "Asia/Shanghai"),
        ("昆明", 24.8801, 102.8329, "Asia/Shanghai"),
        ("贵阳", 26.6470, 106.6302, "Asia/Shanghai"),
        ("南宁", 22.8170, 108.3665, "Asia/Shanghai"),
        ("海口", 20.0440, 110.1999, "Asia/Shanghai"),
        ("石家庄", 38.0428, 114.5149, "Asia/Shanghai"),
        ("太原", 37.8706, 112.5489, "Asia/Shanghai"),
        ("南昌", 28.6820, 115.8579, "Asia/Shanghai"),
        ("兰州", 36.0611, 103.8343, "Asia/Shanghai"),
        ("西宁", 36.6171, 101.7782, "Asia/Shanghai"),
        ("银川", 38.4872, 106.2309, "Asia/Shanghai"),
        ("呼和浩特", 40.8426, 111.7492, "Asia/Shanghai"),
        ("乌鲁木齐", 43.8256, 87.6168, "Asia/Shanghai"),
        ("拉萨", 29.6525, 91.1721, "Asia/Shanghai"),
        ("香港", 22.3193, 114.1694, "Asia/Hong_Kong"),
        ("澳门", 22.1987, 113.5439, "Asia/Macau"),
        ("台北", 25.0330, 121.5654, "Asia/Taipei"),
        ("无锡", 31.4912, 120.3119, "Asia/Shanghai"),
        ("常州", 31.8107, 119.9741, "Asia/Shanghai"),
        ("温州", 27.9943, 120.6994, "Asia/Shanghai"),
        ("嘉兴", 30.7461, 120.7555, "Asia/Shanghai"),
        ("绍兴", 30.0303, 120.5802, "Asia/Shanghai"),
        ("金华", 29.0791, 119.6474, "Asia/Shanghai"),
        ("珠海", 22.2710, 113.5767, "Asia/Shanghai"),
        ("惠州", 23.1115, 114.4162, "Asia/Shanghai"),
        ("中山", 22.5176, 113.3928, "Asia/Shanghai"),
        ("Tokyo", 35.6762, 139.6503, "Asia/Tokyo"),
        ("东京", 35.6762, 139.6503, "Asia/Tokyo"),
        ("Seoul", 37.5665, 126.9780, "Asia/Seoul"),
        ("首尔", 37.5665, 126.9780, "Asia/Seoul"),
        ("Singapore", 1.3521, 103.8198, "Asia/Singapore"),
        ("新加坡", 1.3521, 103.8198, "Asia/Singapore"),
        ("London", 51.5074, -0.1278, "Europe/London"),
        ("伦敦", 51.5074, -0.1278, "Europe/London"),
        ("New York", 40.7128, -74.0060, "America/New_York"),
        ("纽约", 40.7128, -74.0060, "America/New_York"),
        ("San Francisco", 37.7749, -122.4194, "America/Los_Angeles"),
        ("旧金山", 37.7749, -122.4194, "America/Los_Angeles"),
        ("Sydney", -33.8688, 151.2093, "Australia/Sydney"),
        ("悉尼", -33.8688, 151.2093, "Australia/Sydney"),
    ];
    CITIES
        .iter()
        .find(|(name, _, _, _)| name.eq_ignore_ascii_case(base) || name.eq_ignore_ascii_case(trimmed))
        .map(|&(_, lat, lon, tz)| (lat, lon, tz))
}

fn fallback_coords_for_timezone(tz_name: &str, date: NaiveDate) -> (f64, f64) {
    match tz_name {
        "Asia/Shanghai" | "Asia/Chongqing" | "Asia/Harbin" => (31.2304, 121.4737),
        "Asia/Urumqi" => (43.8256, 87.6168),
        "Asia/Hong_Kong" | "Asia/Macau" => (22.3193, 114.1694),
        "Asia/Taipei" => (25.0330, 121.5654),
        "Asia/Tokyo" => (35.6762, 139.6503),
        "Asia/Seoul" => (37.5665, 126.9780),
        "Asia/Singapore" => (1.3521, 103.8198),
        "Europe/London" => (51.5074, -0.1278),
        "America/New_York" => (40.7128, -74.0060),
        "America/Los_Angeles" => (34.0522, -118.2437),
        "Australia/Sydney" => (-33.8688, 151.2093),
        other => {
            if let Ok(zone) = other.parse::<chrono_tz::Tz>() {
                let offset_secs = date
                    .and_hms_opt(12, 0, 0)
                    .and_then(|ndt| zone.from_local_datetime(&ndt).earliest())
                    .map(|dt| dt.offset().fix().local_minus_utc())
                    .unwrap_or(8 * 3600);
                let lon = (offset_secs as f64 / 3600.0 * 15.0).clamp(-180.0, 180.0);
                (31.0, lon)
            } else {
                (31.2304, 121.4737)
            }
        }
    }
}

fn sun_times_from_hhmm(
    date: NaiveDate,
    sr_hm: &str,
    ss_hm: &str,
    tz_name: Option<&str>,
) -> Option<SunTimes> {
    let sr_min = pawkit_core::fs_util::parse_hhmm(sr_hm)?;
    let ss_min = pawkit_core::fs_util::parse_hhmm(ss_hm)?;
    let parsed_tz = tz_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<chrono_tz::Tz>().ok());
    let timezone = if let Some(tz) = parsed_tz {
        tz.to_string()
    } else {
        tz_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Local")
            .to_string()
    };
    let day_start = local_ts_for_tz(date.and_hms_opt(0, 0, 0)?, parsed_tz)?;
    let day_end = local_ts_for_tz(date.succ_opt()?.and_hms_opt(0, 0, 0)?, parsed_tz)?;
    let sunrise = local_ts_for_tz(
        date.and_hms_opt((sr_min / 60) as u32, (sr_min % 60) as u32, 0)?,
        parsed_tz,
    )?;
    let sunset = local_ts_for_tz(
        date.and_hms_opt((ss_min / 60) as u32, (ss_min % 60) as u32, 0)?,
        parsed_tz,
    )?;
    (day_start <= sunrise && sunrise < sunset && sunset <= day_end).then_some(SunTimes {
        day_start,
        day_end,
        sunrise,
        sunset,
        timezone,
    })
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CityWeather {
    pub city: String,
    pub temp_c: f32,
    pub apparent_c: f32,
    pub wmo_code: u32,
    #[serde(default)]
    pub is_day: Option<bool>,
    #[serde(default)]
    pub humidity_pct: Option<u8>,
    #[serde(default)]
    pub wind_kmh: Option<f32>,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub sunrise: Option<String>,
    #[serde(default)]
    pub sunset: Option<String>,
    #[serde(default)]
    pub sun_times: Option<SunTimes>,
    #[serde(default)]
    pub forecast: Vec<WeatherDay>,
    #[serde(default)]
    pub hourly: Vec<HourlyForecastPoint>,
    #[serde(default)]
    pub source: WeatherSource,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HourlyForecastPoint {
    pub unix_ts: i64,
    pub temp_c: f32,
    pub wmo_code: u32,
    #[serde(default)]
    pub rain_pct: Option<u8>,
    #[serde(default)]
    pub wind_kmh: Option<f32>,
}

/// 严格基于 UTC Unix 时间戳筛选从当前小时起的未来 12 小时预报（天然免疫夏令时回拨重复小时错位）。
pub fn select_next_12_hours(points: &[HourlyForecastPoint], now_unix: i64) -> Vec<HourlyForecastPoint> {
    let hour_floor = now_unix.div_euclid(3600) * 3600;
    let mut selected: Vec<HourlyForecastPoint> = points
        .iter()
        .filter(|p| p.unix_ts >= hour_floor)
        .take(12)
        .cloned()
        .collect();
    if selected.is_empty() {
        selected = points.iter().take(12).cloned().collect();
    }
    selected
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WeatherDay {
    pub date: NaiveDate,
    pub high_c: f32,
    pub low_c: f32,
    pub wmo_code: u32,
    pub rain_pct: Option<u8>,
}

impl CityWeather {
    pub fn summary(&self) -> String {
        format!("{} {:.0}°C {}", self.city, self.temp_c, wmo_desc(self.wmo_code))
    }

    pub fn resolved_sun_times(&self, date: NaiveDate) -> SunTimes {
        let tz_hint = self
            .timezone
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let (lat, lon, inferred_tz) = if let Some((lat, lon, city_tz)) = known_city_coords(&self.city)
        {
            (lat, lon, tz_hint.or(Some(city_tz)))
        } else if let Some(tz) = tz_hint {
            let (lat, lon) = fallback_coords_for_timezone(tz, date);
            (lat, lon, Some(tz))
        } else {
            (31.2304, 121.4737, None)
        };

        if let Some(st) = &self.sun_times {
            let st_date = if let Ok(zone) = st.timezone.parse::<chrono_tz::Tz>() {
                DateTime::from_timestamp(st.midpoint(), 0).map(|dt| dt.with_timezone(&zone).date_naive())
            } else {
                DateTime::from_timestamp(st.midpoint(), 0).map(|dt| dt.with_timezone(&Local).date_naive())
            };
            if st_date == Some(date) && st.sunrise < st.sunset {
                return st.clone();
            }
            let sr_hm = st.format_hm(st.sunrise);
            let ss_hm = st.format_hm(st.sunset);
            if let Some(reanchored) = sun_times_from_hhmm(date, &sr_hm, &ss_hm, Some(&st.timezone))
            {
                return reanchored;
            }
        }

        if let (Some(sr), Some(ss)) = (self.sunrise.as_deref(), self.sunset.as_deref()) {
            if let Some(parsed) = sun_times_from_hhmm(date, sr, ss, inferred_tz) {
                return parsed;
            }
        }

        estimate_sun_times_noaa(date, lat, lon, inferred_tz)
    }

    pub fn effective_sun_times(&self, now: DateTime<Local>) -> SunTimes {
        let now_ts = now.timestamp();
        if let Some(st) = &self.sun_times {
            if (st.day_start..=st.day_end).contains(&now_ts) && st.sunrise < st.sunset {
                return st.clone();
            }
        }
        let tz_for_date = self
            .sun_times
            .as_ref()
            .map(|st| st.timezone.as_str())
            .or(self.timezone.as_deref())
            .or_else(|| known_city_coords(&self.city).map(|(_, _, tz)| tz));
        let target_date = tz_for_date
            .and_then(|tz| tz.parse::<chrono_tz::Tz>().ok())
            .map(|zone| now.with_timezone(&zone).date_naive())
            .unwrap_or_else(|| now.date_naive());
        self.resolved_sun_times(target_date)
    }

    pub fn effective_is_day(&self, now: DateTime<Local>) -> bool {
        self.is_day
            .unwrap_or_else(|| self.effective_sun_times(now).progress(now.timestamp()).is_some())
    }
}

pub fn wmo_desc(code: u32) -> &'static str {
    match code {
        0 => "晴朗",
        1..=3 => "多云",
        45 | 48 => "有雾",
        51..=57 => "毛毛雨",
        61..=64 => "小到中雨",
        65..=67 => "大雨",
        71..=77 => "降雪",
        80..=82 => "阵雨",
        95..=99 => "雷阵雨",
        _ => "阴天",
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeatherAvailability {
    #[default]
    Disabled,
    Fetching,
    Connected,
    Cached,
    Unavailable,
}

impl WeatherAvailability {
    pub fn label(self) -> &'static str {
        match self {
            Self::Disabled => "未开启",
            Self::Fetching => "获取中",
            Self::Connected => "已连接",
            Self::Cached => "缓存",
            Self::Unavailable => "不可用",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherPairSnapshot {
    pub office: Option<CityWeather>,
    pub home: Option<CityWeather>,
    pub status: String,
    pub availability: WeatherAvailability,
    pub updated_at: Option<String>,
    pub updated_unix: Option<i64>,
    pub last_error: Option<String>,
    pub office_query: String,
    pub home_query: String,
}

impl WeatherPairSnapshot {
    pub fn has_data(&self) -> bool {
        self.office.is_some() || self.home.is_some()
    }

    pub fn is_available(&self) -> bool {
        matches!(
            self.availability,
            WeatherAvailability::Connected | WeatherAvailability::Cached
        ) && self.has_data()
    }

    pub fn status_display(&self) -> String {
        match self.availability {
            WeatherAvailability::Disabled => "天气已关闭".into(),
            WeatherAvailability::Fetching => "正在获取天气…".into(),
            WeatherAvailability::Connected => match &self.updated_at {
                Some(ts) => format!("已更新 · {ts}"),
                None => "已更新".into(),
            },
            WeatherAvailability::Cached => match &self.updated_at {
                Some(ts) => format!("缓存 · {ts}"),
                None => "缓存数据".into(),
            },
            WeatherAvailability::Unavailable => {
                if let Some(err) = &self.last_error {
                    let clean = sanitize_weather_error(err);
                    format!("暂不可用：{clean}")
                } else {
                    "暂无法连接天气服务".into()
                }
            }
        }
    }
}

/// 地理定位或城市搜索确认后的标准坐标点（支持同名城市按行政区消歧与坐标持久化）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GeoPosition {
    pub lat: f64,
    pub lon: f64,
    pub label: String,
    #[serde(default)]
    pub region: String,
}

impl GeoPosition {
    pub fn valid(&self) -> bool {
        !self.label.trim().is_empty()
            && self.lat.is_finite()
            && self.lon.is_finite()
            && (-90.0..=90.0).contains(&self.lat)
            && (-180.0..=180.0).contains(&self.lon)
    }

    /// 供设置页下拉候选与已选提示展示的地区描述。
    pub fn display_title(&self) -> String {
        if self.region.trim().is_empty() {
            self.label.clone()
        } else {
            format!("{} · {}", self.label, self.region)
        }
    }
}

struct WeatherCmdConfig {
    enabled: bool,
    office_city: String,
    office_pos: Option<GeoPosition>,
    home_city: String,
    home_pos: Option<GeoPosition>,
    source: WeatherSource,
    qweather_host: String,
}

enum WeatherCmd {
    Config(Box<WeatherCmdConfig>),
    RefreshNow,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct WeatherSourceConfig {
    source: WeatherSource,
    qweather_host: String,
}

pub struct DualWeatherService {
    shared: Arc<Mutex<WeatherPairSnapshot>>,
    config_tx: std::sync::mpsc::Sender<WeatherCmd>,
    poll_cycles: Arc<AtomicU64>,
}

impl DualWeatherService {
    pub fn start(on_update: impl Fn() + Send + 'static) -> Self {
        Self::start_with_fetch_source(
            pawkit_core::fs_util::config_dir().join("weather-pair.json"),
            on_update,
            fetch_city_weather_with_source,
        )
    }

    #[cfg(test)]
    fn start_with_fetch(
        cache_path: std::path::PathBuf,
        on_update: impl Fn() + Send + 'static,
        fetch: impl Fn(&str, Option<&GeoPosition>, &mut AutomaticLocation) -> Result<CityWeather, String>
            + Send
            + 'static,
    ) -> Self {
        Self::start_with_fetch_source(
            cache_path,
            on_update,
            move |city, pos, loc, _src, _host| fetch(city, pos, loc),
        )
    }

    fn start_with_fetch_source(
        cache_path: std::path::PathBuf,
        on_update: impl Fn() + Send + 'static,
        fetch: impl Fn(
                &str,
                Option<&GeoPosition>,
                &mut AutomaticLocation,
                WeatherSource,
                &str,
            ) -> Result<CityWeather, String>
            + Send
            + 'static,
    ) -> Self {
        let shared = Arc::new(Mutex::new(WeatherPairSnapshot {
            availability: WeatherAvailability::Disabled,
            status: "未开启".into(),
            ..Default::default()
        }));
        let shared_bg = shared.clone();
        let (tx, rx) = std::sync::mpsc::channel::<WeatherCmd>();
        let poll_cycles = Arc::new(AtomicU64::new(0));
        let poll_cycles_bg = poll_cycles.clone();

        std::thread::Builder::new()
            .name("pawkit-weather".into())
            .spawn(move || {
                use std::sync::mpsc::RecvTimeoutError;

                let mut current_cfg: (
                    bool,
                    String,
                    Option<GeoPosition>,
                    String,
                    Option<GeoPosition>,
                    WeatherSourceConfig,
                ) = (
                    false,
                    String::new(),
                    None,
                    String::new(),
                    None,
                    WeatherSourceConfig::default(),
                );
                let mut automatic_location: AutomaticLocation = None;
                let mut location_proxy: Option<String> = None;
                // `None` means weather is disabled or paused: block on `rx.recv()` with 0 CPU wakeups.
                let mut next_fetch: Option<Instant> = None;

                loop {
                    poll_cycles_bg.fetch_add(1, Ordering::Relaxed);
                    let cmd = match next_fetch {
                        Some(at) if current_cfg.0 => {
                            let wait = at.saturating_duration_since(Instant::now());
                            match rx.recv_timeout(wait) {
                                Ok(c) => Some(c),
                                Err(RecvTimeoutError::Timeout) => None,
                                Err(RecvTimeoutError::Disconnected) => break,
                            }
                        }
                        _ => match rx.recv() {
                            Ok(c) => Some(c),
                            Err(_) => break,
                        },
                    };

                    if let Some(first_cmd) = cmd {
                        let mut refresh = matches!(first_cmd, WeatherCmd::RefreshNow);
                        let mut latest_cfg = match first_cmd {
                            WeatherCmd::Config(cfg) => Some((
                                cfg.enabled,
                                cfg.office_city,
                                cfg.office_pos,
                                cfg.home_city,
                                cfg.home_pos,
                                WeatherSourceConfig {
                                    source: cfg.source,
                                    qweather_host: cfg.qweather_host,
                                },
                            )),
                            WeatherCmd::RefreshNow => None,
                        };
                        while let Ok(more) = rx.try_recv() {
                            match more {
                                WeatherCmd::Config(cfg) => {
                                    latest_cfg = Some((
                                        cfg.enabled,
                                        cfg.office_city,
                                        cfg.office_pos,
                                        cfg.home_city,
                                        cfg.home_pos,
                                        WeatherSourceConfig {
                                            source: cfg.source,
                                            qweather_host: cfg.qweather_host,
                                        },
                                    ))
                                }
                                WeatherCmd::RefreshNow => refresh = true,
                            }
                        }

                        if refresh {
                            automatic_location = None;
                        }
                        if let Some(cfg) = latest_cfg {
                            if cfg != current_cfg {
                                let pos_changed_only = current_cfg.0
                                    && cfg.0
                                    && cfg.1 == current_cfg.1
                                    && cfg.3 == current_cfg.3
                                    && (cfg.2 != current_cfg.2 || cfg.4 != current_cfg.4);
                                current_cfg = cfg;
                                if !current_cfg.0 {
                                    next_fetch = None;
                                    if let Ok(mut g) = shared_bg.lock() {
                                        g.office = None;
                                        g.home = None;
                                        g.availability = WeatherAvailability::Disabled;
                                        g.status = "天气已关闭".into();
                                        g.updated_at = None;
                                        g.updated_unix = None;
                                        g.last_error = None;
                                        g.office_query = current_cfg.1.clone();
                                        g.home_query = current_cfg.3.clone();
                                    }
                                    on_update();
                                    continue;
                                }

                                // 同名但坐标变更（如北京朝阳 → 辽宁朝阳）时跳过旧磁盘缓存，避免短暂闪现错误城市数据。
                                let disk_cached = if pos_changed_only {
                                    None
                                } else {
                                    load_matching_weather_cache(
                                        &cache_path,
                                        &current_cfg.1,
                                        &current_cfg.3,
                                    )
                                };
                                if let Ok(mut g) = shared_bg.lock() {
                                    if let Some(mut cached) = disk_cached {
                                        cached.availability = WeatherAvailability::Cached;
                                        cached.status = "读取缓存，正在刷新…".into();
                                        cached.last_error = None;
                                        *g = cached;
                                    } else {
                                        g.office = None;
                                        g.home = None;
                                        g.availability = WeatherAvailability::Fetching;
                                        g.status = "正在获取天气…".into();
                                        g.updated_at = None;
                                        g.updated_unix = None;
                                        g.last_error = None;
                                        g.office_query = current_cfg.1.clone();
                                        g.home_query = current_cfg.3.clone();
                                    }
                                }
                                on_update();
                                next_fetch = Some(Instant::now());
                                continue;
                            }
                        }

                        if refresh && current_cfg.0 {
                            if let Ok(mut snapshot) = shared_bg.lock() {
                                if !snapshot.has_data() {
                                    snapshot.availability = WeatherAvailability::Fetching;
                                }
                                snapshot.status = "正在刷新…".into();
                                snapshot.last_error = None;
                            }
                            on_update();
                            next_fetch = Some(Instant::now());
                        }
                        continue;
                    }

                    if !current_cfg.0 {
                        next_fetch = None;
                        continue;
                    }

                    // 代理配置发生变化时清除自动定位缓存，避免沿用旧网络出口位置。
                    let proxy_now = pawkit_core::net::system_proxy_url();
                    if location_proxy != proxy_now {
                        automatic_location = None;
                        location_proxy = proxy_now;
                    }

                    let office = fetch(
                        &current_cfg.1,
                        current_cfg.2.as_ref(),
                        &mut automatic_location,
                        current_cfg.5.source,
                        &current_cfg.5.qweather_host,
                    );
                    let same_city = current_cfg.3.is_empty()
                        || (current_cfg.3 == current_cfg.1
                            && (current_cfg.4.is_none() || current_cfg.4 == current_cfg.2));
                    let home = if same_city {
                        office.clone()
                    } else {
                        fetch(
                            &current_cfg.3,
                            current_cfg.4.as_ref(),
                            &mut automatic_location,
                            current_cfg.5.source,
                            &current_cfg.5.qweather_host,
                        )
                    };
                    let complete = office.is_ok() && home.is_ok();
                    let any_available = office.is_ok() || home.is_ok();
                    let err_msg = office
                        .as_ref()
                        .err()
                        .or_else(|| home.as_ref().err())
                        .cloned();

                    let now_local = Local::now();
                    if any_available {
                        let snap = WeatherPairSnapshot {
                            office: office.ok(),
                            home: home.ok(),
                            status: if complete { "已更新" } else { "部分天气未更新" }.into(),
                            availability: WeatherAvailability::Connected,
                            updated_at: Some(now_local.format("%m-%d %H:%M").to_string()),
                            updated_unix: Some(now_local.timestamp()),
                            last_error: err_msg,
                            office_query: current_cfg.1.clone(),
                            home_query: current_cfg.3.clone(),
                        };
                        if let Ok(bytes) = serde_json::to_vec_pretty(&snap) {
                            let _ = pawkit_core::fs_util::atomic_write(&cache_path, &bytes);
                        }
                        if let Ok(mut g) = shared_bg.lock() {
                            *g = snap;
                        }
                    } else if let Ok(mut g) = shared_bg.lock() {
                        if g.has_data()
                            && g.office_query == current_cfg.1
                            && g.home_query == current_cfg.3
                        {
                            g.availability = WeatherAvailability::Cached;
                            g.status = "更新失败，显示缓存".into();
                            g.last_error = err_msg;
                        } else {
                            g.office = None;
                            g.home = None;
                            g.availability = WeatherAvailability::Unavailable;
                            g.status = "暂无法连接天气服务".into();
                            g.updated_at = None;
                            g.updated_unix = None;
                            g.last_error = err_msg;
                            g.office_query = current_cfg.1.clone();
                            g.home_query = current_cfg.3.clone();
                        }
                    }
                    on_update();
                    next_fetch = Some(
                        Instant::now()
                            + if complete {
                                Duration::from_secs(900)
                            } else {
                                Duration::from_secs(180)
                            },
                    );
                }
            })
            .ok();

        Self {
            shared,
            config_tx: tx,
            poll_cycles,
        }
    }

    pub fn sync_config(&self, enabled: bool, office_city: &str, home_city: &str) {
        self.sync_config_with_positions(enabled, office_city, None, home_city, None);
    }

    pub fn sync_config_with_positions(
        &self,
        enabled: bool,
        office_city: &str,
        office_pos: Option<GeoPosition>,
        home_city: &str,
        home_pos: Option<GeoPosition>,
    ) {
        self.sync_config_full(
            enabled,
            office_city,
            office_pos,
            home_city,
            home_pos,
            WeatherSource::OpenMeteo,
            "",
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync_config_full(
        &self,
        enabled: bool,
        office_city: &str,
        office_pos: Option<GeoPosition>,
        home_city: &str,
        home_pos: Option<GeoPosition>,
        source: WeatherSource,
        qweather_host: &str,
    ) {
        let office_clean = office_city.trim().to_string();
        let home_clean = home_city.trim().to_string();
        let office_pos = office_pos.filter(|p| p.valid() && p.label.trim() == office_clean);
        let home_pos = home_pos.filter(|p| p.valid() && p.label.trim() == home_clean);
        let _ = self.config_tx.send(WeatherCmd::Config(Box::new(WeatherCmdConfig {
            enabled,
            office_city: office_clean,
            office_pos,
            home_city: home_clean,
            home_pos,
            source,
            qweather_host: qweather_host.trim().to_string(),
        })));
    }

    pub fn refresh_now(&self) {
        let _ = self.config_tx.send(WeatherCmd::RefreshNow);
    }

    pub fn snapshot(&self) -> WeatherPairSnapshot {
        self.shared
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// 诊断与测试辅助：返回后台天气线程唤醒循环次数，用于验证关闭天气时 0 空转。
    pub fn poll_cycles(&self) -> u64 {
        self.poll_cycles.load(Ordering::Relaxed)
    }
}

fn load_matching_weather_cache(
    cache_path: &std::path::Path,
    office_query: &str,
    home_query: &str,
) -> Option<WeatherPairSnapshot> {
    let bytes = std::fs::read(cache_path).ok()?;
    let snap: WeatherPairSnapshot = serde_json::from_slice(&bytes).ok()?;
    if !snap.has_data() {
        return None;
    }
    if snap.office_query == office_query && snap.home_query == home_query {
        Some(snap)
    } else {
        None
    }
}

fn sanitize_weather_error(raw: &str) -> String {
    let low = raw.to_ascii_lowercase();
    if low.contains("http://") || low.contains("https://") || low.contains("tls") || low.contains("connection") {
        return "连接超时，请检查网络或代理".into();
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "暂无法连接天气服务".into()
    } else {
        trimmed.chars().take(36).collect()
    }
}

fn urlencode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

type CityCoordinates = (String, f64, f64);
type AutomaticLocation = Option<(CityCoordinates, Instant)>;
const LOCATION_TTL: Duration = Duration::from_secs(3 * 3600);

/// 中文行政区后缀：输入「广州市」时还要查「广州」，地理库里很多城市只收录不带后缀的名称。
const ADMIN_SUFFIXES: [char; 4] = ['市', '县', '区', '省'];

/// 省级行政区 → 省会（首府），输入「新疆」「广东」等省级名称时可匹配对应代表城市。
const PROVINCE_CAPITALS: [(&str, &str); 34] = [
    ("北京", "北京"), ("天津", "天津"), ("上海", "上海"), ("重庆", "重庆"),
    ("河北", "石家庄"), ("山西", "太原"), ("辽宁", "沈阳"), ("吉林", "长春"),
    ("黑龙江", "哈尔滨"), ("江苏", "南京"), ("浙江", "杭州"), ("安徽", "合肥"),
    ("福建", "福州"), ("江西", "南昌"), ("山东", "济南"), ("河南", "郑州"),
    ("湖北", "武汉"), ("湖南", "长沙"), ("广东", "广州"), ("海南", "海口"),
    ("四川", "成都"), ("贵州", "贵阳"), ("云南", "昆明"), ("陕西", "西安"),
    ("甘肃", "兰州"), ("青海", "西宁"), ("台湾", "台北"), ("内蒙古", "呼和浩特"),
    ("广西", "南宁"), ("西藏", "拉萨"), ("宁夏", "银川"), ("新疆", "乌鲁木齐"),
    ("香港", "香港"), ("澳门", "澳门"),
];

fn is_cjk(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
}

/// 去掉行政区后缀后的基础名；去掉后不足两个字（如「津市」）时保留原名。
fn base_name(name: &str) -> &str {
    match name.strip_suffix(ADMIN_SUFFIXES) {
        Some(base) if is_cjk(name) && base.chars().count() >= 2 => base,
        _ => name,
    }
}

/// 规范化中文城市显示名（如「广州市」→「广州」，保留「津市」等两字专名）。
fn normalize_chinese_city_label(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.strip_suffix('市') {
        Some(base) if is_cjk(trimmed) && base.chars().count() >= 2 => base.to_owned(),
        _ => trimmed.to_owned(),
    }
}

/// 输入若是省级地区（含「广东省」「新疆维吾尔自治区」等全称），返回其省会（首府）。
fn province_capital(name: &str) -> Option<&'static str> {
    let short = [
        "维吾尔自治区",
        "壮族自治区",
        "回族自治区",
        "自治区",
        "特别行政区",
        "省",
        "市",
    ]
    .iter()
    .find_map(|suffix| name.strip_suffix(suffix))
    .unwrap_or(name);
    PROVINCE_CAPITALS
        .iter()
        .find(|(province, _)| *province == short)
        .map(|(_, capital)| *capital)
}

fn city_queries(name: &str) -> Vec<String> {
    let mut queries = vec![name.to_string()];
    if name.chars().count() < 2 || !is_cjk(name) {
        return queries;
    }
    if let Some(capital) = province_capital(name).filter(|capital| *capital != base_name(name)) {
        queries.push(capital.to_string());
    }
    let base = base_name(name);
    if base != name {
        queries.push(base.to_string());
    } else if !name.ends_with('州') {
        queries.insert(0, format!("{name}市"));
    }
    queries
}

/// 地理库里的非居住地（机场、车站、学校、医院、酒店等）不作为天气地点。
fn skip_feature(code: &str) -> bool {
    ["AIR", "RSTN", "BUS", "PRT", "HTL", "SCH", "HSP"]
        .iter()
        .any(|prefix| code.starts_with(prefix))
}

fn city_candidates(value: &serde_json::Value) -> Vec<(GeoPosition, u64)> {
    value["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            if skip_feature(item["feature_code"].as_str().unwrap_or_default()) {
                return None;
            }
            let label = item["name"].as_str()?.trim().to_string();
            let mut areas = Vec::new();
            for key in ["admin2", "admin1", "country"] {
                if let Some(area) = item[key].as_str().filter(|s| !s.is_empty() && *s != label) {
                    if !areas.contains(&area) {
                        areas.push(area);
                    }
                }
            }
            let position = GeoPosition {
                lat: item["latitude"].as_f64()?,
                lon: item["longitude"].as_f64()?,
                label,
                region: areas.join(" · "),
            };
            position
                .valid()
                .then_some((position, item["population"].as_u64().unwrap_or(0)))
        })
        .collect()
}

/// 排序：名字与输入（或去后缀基础名）完全一致优先，其次按人口降序；坐标近似重合的同名点只保留一条。
fn rank_cities(name: &str, mut found: Vec<(GeoPosition, u64)>) -> Vec<GeoPosition> {
    let base = base_name(name);
    let exact = |p: &GeoPosition| p.label == name || p.label == base || base_name(&p.label) == base;
    found.sort_by(|(a, pa), (b, pb)| exact(b).cmp(&exact(a)).then(pb.cmp(pa)));
    let mut ranked: Vec<GeoPosition> = Vec::new();
    for (position, _) in found {
        let duplicate = ranked.iter().any(|p| {
            p.label == position.label
                && (p.lat - position.lat).abs() < 0.05
                && (p.lon - position.lon).abs() < 0.05
        });
        if !duplicate {
            ranked.push(position);
        }
    }
    ranked
}

fn valid_coords(city: String, lat: f64, lon: f64) -> Option<CityCoordinates> {
    let clean = normalize_chinese_city_label(&city);
    (!clean.is_empty()
        && lat.is_finite()
        && lon.is_finite()
        && (-90.0..=90.0).contains(&lat)
        && (-180.0..=180.0).contains(&lon))
        .then_some((clean, lat, lon))
}

fn city_label(val: &serde_json::Value, label_fields: &[&str]) -> String {
    label_fields
        .iter()
        .filter_map(|key| val[*key].as_str())
        .map(str::trim)
        .find(|label| !label.is_empty())
        .unwrap_or("当前位置")
        .to_owned()
}

fn parse_ipwho_json(val: &serde_json::Value) -> Option<CityCoordinates> {
    if val["success"].as_bool() == Some(false) {
        return None;
    }
    valid_coords(
        city_label(val, &["city", "region", "country"]),
        val["latitude"].as_f64()?,
        val["longitude"].as_f64()?,
    )
}

fn parse_freeipapi_json(val: &serde_json::Value) -> Option<CityCoordinates> {
    let label = ["cityName", "regionName", "countryName"]
        .iter()
        .filter_map(|key| val[*key].as_str())
        .map(str::trim)
        .find(|s| !s.is_empty())?;
    valid_coords(
        label.to_owned(),
        val["latitude"].as_f64()?,
        val["longitude"].as_f64()?,
    )
}

fn parse_ipinfo_json(val: &serde_json::Value) -> Option<CityCoordinates> {
    let (lat, lon) = val["loc"].as_str()?.split_once(',')?;
    valid_coords(
        city_label(val, &["city", "region"]),
        lat.trim().parse().ok()?,
        lon.trim().parse().ok()?,
    )
}

/// 解析腾讯国内 IP 归属地接口（直连 HTTPS，同时兼容中国大陆 IPv4 与 IPv6）。
/// 仅在返回 `country == "中国"` 时采用，海外用户自动跳过并交由全球源处理。
fn parse_qq_ip2city_json(val: &serde_json::Value) -> Option<(String, Option<String>)> {
    if val["ret"].as_i64() != Some(0) {
        return None;
    }
    if val["country"].as_str().map(str::trim) != Some("中国") {
        return None;
    }
    let province = val["province"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let city = val["city"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(province.as_deref())?;
    let clean = normalize_chinese_city_label(city);
    (!clean.is_empty()).then_some((clean, province))
}

/// 解析 IPIP.net 国内 IP 归属地接口（直连 HTTPS，兼容 IPv4/IPv6）。
fn parse_ipip_json(val: &serde_json::Value) -> Option<(String, Option<String>)> {
    if val["ret"].as_str() != Some("ok") {
        return None;
    }
    let loc = val["data"]["location"].as_array()?;
    if loc.first().and_then(|v| v.as_str()).map(str::trim) != Some("中国") {
        return None;
    }
    let province = loc
        .get(1)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let city = loc
        .get(2)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(province.as_deref())?;
    let clean = normalize_chinese_city_label(city);
    (!clean.is_empty()).then_some((clean, province))
}

/// 海外 GeoIP 数据库对中国大陆运营商动态 IPv6 地址（如 `240e:...`）的城市映射普遍失真，
/// 标记为低置信度候选，优先采用国内源或 IPv4 结果。
fn is_unreliable_cn_ipv6(val: &serde_json::Value) -> bool {
    let ipwho_cn_v6 = val["type"].as_str().is_some_and(|t| t.eq_ignore_ascii_case("IPv6"))
        && val["country_code"]
            .as_str()
            .is_some_and(|c| c.eq_ignore_ascii_case("CN"));
    let freeip_cn_v6 = val["ipVersion"].as_u64() == Some(6)
        && val["countryCode"]
            .as_str()
            .is_some_and(|c| c.eq_ignore_ascii_case("CN"));
    ipwho_cn_v6 || freeip_cn_v6
}

fn fetch_weather_json_status(agent: &ureq::Agent, url: &str) -> Result<serde_json::Value, bool> {
    use std::io::Read;

    match agent
        .get(url)
        .set("Accept", "application/json")
        .set("User-Agent", concat!("Pawkit/", env!("CARGO_PKG_VERSION")))
        .call()
    {
        Ok(response) => serde_json::from_reader(response.into_reader().take(1024 * 1024))
            .map_err(|_| true),
        Err(ureq::Error::Status(code, _)) => Err(code >= 500 || code == 403 || code == 408),
        Err(ureq::Error::Transport(_)) => Err(true),
    }
}

fn fetch_weather_json(agent: &ureq::Agent, url: &str) -> Option<serde_json::Value> {
    fetch_weather_json_status(agent, url).ok()
}

fn geocode_city_with_region(
    agents: &[ureq::Agent],
    city: &str,
    region_hint: Option<&str>,
) -> Result<CityCoordinates, String> {
    let candidates = search_cities_with_agents(agents, city)?;
    if candidates.is_empty() {
        return Err("未找到该城市，请检查名称".into());
    }
    let picked = if let Some(hint) = region_hint.map(str::trim).filter(|s| !s.is_empty()) {
        let hint_base = base_name(hint);
        candidates
            .iter()
            .find(|c| c.region.contains(hint) || c.region.contains(hint_base))
            .unwrap_or(&candidates[0])
    } else {
        &candidates[0]
    };
    Ok((
        normalize_chinese_city_label(&picked.label),
        picked.lat,
        picked.lon,
    ))
}

fn locate_by_network() -> Result<CityCoordinates, String> {
    // 严格直连且优先走 IPv4，避免环境变量代理串流，并优先使用国内高精度 IP 库避免海外 GeoIP 将国内运营商 NAT 地址误判到邻市。
    let direct_agent =
        pawkit_core::net::build_direct_ipv4_https_agent(Duration::from_secs(3), Duration::from_secs(5));
    let weather_agents =
        pawkit_core::net::build_http_agents(Duration::from_secs(4), Duration::from_secs(6));

    let mut any_retryable = false;
    let mut low_confidence_fallback: Option<CityCoordinates> = None;

    // 1. 国内高精度 IP 归属地优先（仅当 country == "中国" 时采信，海外网络自动跳过并交给全球源处理）
    type CnIpParser = fn(&serde_json::Value) -> Option<(String, Option<String>)>;
    let cn_providers: [(&str, CnIpParser); 2] = [
        ("https://myip.ipip.net/json", parse_ipip_json),
        ("https://r.inews.qq.com/api/ip2city", parse_qq_ip2city_json),
    ];
    for (url, parse_cn) in cn_providers {
        match fetch_weather_json_status(&direct_agent, url) {
            Ok(val) => {
                if let Some((city, province)) = parse_cn(&val) {
                    if let Ok(coords) =
                        geocode_city_with_region(&weather_agents, &city, province.as_deref())
                    {
                        return Ok(coords);
                    }
                }
            }
            Err(retryable) => any_retryable |= retryable,
        }
    }

    // 2. 全球公开 HTTPS 地理定位接口（海外用户主力，同时作为国内源不可用时的兜底）
    type GlobalIpParser = fn(&serde_json::Value) -> Option<CityCoordinates>;
    let global_providers: [(&str, GlobalIpParser); 3] = [
        ("https://free.freeipapi.com/api/v1/json", parse_freeipapi_json),
        ("https://ipwho.is/?lang=zh-CN", parse_ipwho_json),
        ("https://ipinfo.io/json", parse_ipinfo_json),
    ];
    for (url, parse) in global_providers {
        match fetch_weather_json_status(&direct_agent, url) {
            Ok(val) => {
                if let Some(coords) = parse(&val) {
                    if is_unreliable_cn_ipv6(&val) {
                        low_confidence_fallback.get_or_insert(coords);
                    } else {
                        return Ok(coords);
                    }
                }
            }
            Err(retryable) => any_retryable |= retryable,
        }
    }

    if let Some(coords) = low_confidence_fallback {
        return Ok(coords);
    }

    // 3. 仅在直连出现可重试网络故障时才回退系统代理，避免主源偶发失败就误用代理节点所在城市
    if any_retryable {
        if let Some(proxy_agent) = pawkit_core::net::build_proxy_https_agent(
            Duration::from_secs(3),
            Duration::from_secs(5),
        ) {
            for (url, parse) in global_providers {
                if let Some(coords) = fetch_weather_json(&proxy_agent, url)
                    .as_ref()
                    .and_then(parse)
                {
                    return Ok(coords);
                }
            }
        }
    }

    Err("自动定位失败，可手动填写工作城市".into())
}

fn automatic_coordinates(cache: &mut AutomaticLocation) -> Result<CityCoordinates, String> {
    if let Some((coords, located_at)) = cache.as_ref() {
        if located_at.elapsed() < LOCATION_TTL {
            return Ok(coords.clone());
        }
    }
    let coords = locate_by_network()?;
    *cache = Some((coords.clone(), Instant::now()));
    Ok(coords)
}

fn search_cities_with_agents(
    agents: &[ureq::Agent],
    query: &str,
) -> Result<Vec<GeoPosition>, String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    let mut any_response = false;
    for cand in city_queries(trimmed) {
        let url = format!(
            "https://geocoding-api.open-meteo.com/v1/search?name={}&count=10&language=zh&format=json",
            urlencode_query(&cand)
        );
        if let Some(val) = agents
            .iter()
            .find_map(|agent| fetch_weather_json(agent, &url))
        {
            any_response = true;
            found.extend(city_candidates(&val));
        }
    }
    if found.is_empty() && !any_response {
        return Err("连接超时，请检查网络或代理".into());
    }
    Ok(rank_cities(trimmed, found))
}

/// 搜索多个同名城市并附带行政区信息，供设置页下拉消歧选择。
pub fn search_cities(query: &str) -> Result<Vec<GeoPosition>, String> {
    let agents =
        pawkit_core::net::build_http_agents(Duration::from_secs(4), Duration::from_secs(6));
    search_cities_with_agents(&agents, query)
}

type CitySearchResult = (String, Result<Vec<GeoPosition>, String>);

/// 输入停顿后再发起城市搜索，最多保留一个在途请求；旧关键词结果不会覆盖新输入。
#[derive(Default)]
pub struct CitySearch {
    pub results: Vec<GeoPosition>,
    pub error: Option<String>,
    query: String,
    changed_at: f64,
    requested: Option<String>,
    rx: Option<std::sync::mpsc::Receiver<CitySearchResult>>,
}

impl CitySearch {
    pub fn pending(&self) -> bool {
        self.error.is_none()
            && self.query.chars().count() >= 2
            && (self.rx.is_some() || self.requested.as_deref() != Some(self.query.as_str()))
    }

    pub fn results_for(&self, query: &str) -> &[GeoPosition] {
        if self.query == query.trim() && !self.pending() {
            &self.results
        } else {
            &[]
        }
    }

    pub fn retry(&mut self) {
        self.requested = None;
        self.error = None;
    }

    pub fn clear(&mut self) {
        self.query.clear();
        self.requested = None;
        self.results.clear();
        self.error = None;
        self.rx = None;
    }

    pub fn update(&mut self, query: &str, now_t: f64) {
        use std::sync::mpsc::TryRecvError;

        let query = query.trim();
        if query != self.query {
            self.query = query.to_string();
            self.changed_at = now_t;
            self.requested = None;
            self.results.clear();
            self.error = None;
        }
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok((done_query, result)) => {
                    self.rx = None;
                    if done_query == self.query {
                        self.requested = Some(done_query);
                        match result {
                            Ok(results) => {
                                self.results = results;
                                self.error = None;
                            }
                            Err(err) => self.error = Some(err),
                        }
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    self.rx = None;
                    if self.requested.as_deref() == Some(self.query.as_str()) {
                        self.error = Some("城市搜索未响应，请重试".into());
                    }
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if !cfg!(test)
            && self.rx.is_none()
            && self.requested.as_deref() != Some(query)
            && query.chars().count() >= 2
            && now_t - self.changed_at >= 0.42
        {
            let q = query.to_string();
            self.requested = Some(q.clone());
            let (tx, rx) = std::sync::mpsc::channel();
            self.rx = Some(rx);
            std::thread::spawn(move || {
                let result = search_cities(&q);
                let _ = tx.send((q, result));
            });
        }
    }
}

fn geocode_city(agents: &[ureq::Agent], query: &str) -> Result<CityCoordinates, String> {
    geocode_city_with_region(agents, query, None)
}

fn fetch_city_weather_with_source(
    city_query: &str,
    selected_pos: Option<&GeoPosition>,
    location: &mut AutomaticLocation,
    source: WeatherSource,
    qweather_host: &str,
) -> Result<CityWeather, String> {
    let agents =
        pawkit_core::net::build_http_agents(Duration::from_secs(5), Duration::from_secs(8));
    let (city, lat, lon) = if city_query.is_empty() {
        automatic_coordinates(location)?
    } else if let Some(pos) =
        selected_pos.filter(|p| p.valid() && p.label.trim() == city_query.trim())
    {
        (normalize_chinese_city_label(&pos.label), pos.lat, pos.lon)
    } else {
        geocode_city(&agents, city_query)?
    };
    let _ = (source, qweather_host);
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.4}&longitude={lon:.4}&current=temperature_2m,apparent_temperature,is_day,weather_code,relative_humidity_2m,wind_speed_10m&hourly=temperature_2m,weather_code,precipitation_probability,wind_speed_10m&forecast_hours=24&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,sunrise,sunset&forecast_days=7&timezone=auto"
    );
    let mut error = "连接超时，请检查网络或代理".to_string();
    let now_unix = Local::now().timestamp();
    for val in agents.iter().filter_map(|agent| fetch_weather_json(agent, &url)) {
        match parse_city_weather_at(city.clone(), &val, now_unix) {
            Ok(mut weather) => {
                if weather.sun_times.is_none() {
                    let date = weather
                        .forecast
                        .first()
                        .map(|d| d.date)
                        .unwrap_or_else(|| Local::now().date_naive());
                    let st = estimate_sun_times_noaa(date, lat, lon, weather.timezone.as_deref());
                    weather.sunrise.get_or_insert_with(|| st.format_hm(st.sunrise));
                    weather.sunset.get_or_insert_with(|| st.format_hm(st.sunset));
                    weather.sun_times = Some(st);
                }
                return Ok(weather);
            }
            Err(reason) => error = reason,
        }
    }
    Err(error)
}

fn parse_hhmm_tag(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    if let Some((_, time_part)) = s.split_once('T') {
        time_part.get(..5).map(str::to_owned)
    } else if s.len() >= 5 && s.as_bytes().get(2) == Some(&b':') {
        s.get(..5).map(str::to_owned)
    } else {
        None
    }
}

fn parse_sun_times(val: &serde_json::Value) -> Option<SunTimes> {
    let daily = &val["daily"];
    let date = NaiveDate::parse_from_str(daily["time"][0].as_str()?, "%Y-%m-%d").ok()?;
    let parse_ndt = |s: &str| {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M")
            .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S"))
            .ok()
    };
    let sunrise_ndt = parse_ndt(daily["sunrise"][0].as_str()?)?;
    let sunset_ndt = parse_ndt(daily["sunset"][0].as_str()?)?;
    let tz_raw = val["timezone"].as_str().map(str::trim).unwrap_or("");
    let parsed_tz = (!tz_raw.is_empty()).then(|| tz_raw.parse::<chrono_tz::Tz>().ok()).flatten();
    let timezone = if let Some(tz) = parsed_tz {
        tz.to_string()
    } else if !tz_raw.is_empty() {
        tz_raw.to_owned()
    } else {
        "Local".to_owned()
    };
    let day_start = local_ts_for_tz(date.and_hms_opt(0, 0, 0)?, parsed_tz)?;
    let day_end = local_ts_for_tz(date.succ_opt()?.and_hms_opt(0, 0, 0)?, parsed_tz)?;
    let sunrise = local_ts_for_tz(sunrise_ndt, parsed_tz)?;
    let sunset = local_ts_for_tz(sunset_ndt, parsed_tz)?;
    (day_start <= sunrise && sunrise < sunset && sunset <= day_end).then_some(SunTimes {
        day_start,
        day_end,
        sunrise,
        sunset,
        timezone,
    })
}

fn parse_hourly_points(val: &serde_json::Value, now_unix: i64) -> Vec<HourlyForecastPoint> {
    fn percent(value: &serde_json::Value) -> Option<u8> {
        let value = value.as_f64()?;
        (0.0..=100.0).contains(&value).then(|| value.round() as u8)
    }
    fn finite_f32(value: &serde_json::Value) -> Option<f32> {
        value.as_f64().map(|v| v as f32).filter(|v| v.is_finite())
    }

    let hourly = &val["hourly"];
    let Some(times) = hourly["time"].as_array() else {
        return Vec::new();
    };
    let tz_opt = val["timezone"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<chrono_tz::Tz>().ok());

    let mut parsed = Vec::with_capacity(times.len());
    let mut prev_unix: Option<i64> = None;
    for (idx, item) in times.iter().enumerate() {
        let Some(raw) = item.as_str() else { continue };
        let Some(temp_c) = finite_f32(&hourly["temperature_2m"][idx]) else {
            continue;
        };
        let unix_ts = if let Ok(rfc) = DateTime::parse_from_rfc3339(raw) {
            rfc.timestamp()
        } else {
            let Some(ndt) = NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M")
                .or_else(|_| NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S"))
                .ok()
            else {
                continue;
            };
            // 夏令时回拨会连续出现两个相同的本地小时：前一个取 earliest()，后一个严格取 latest() 保证 UTC 单调递增。
            let resolved = if let Some(zone) = tz_opt {
                let amb = zone.from_local_datetime(&ndt);
                match (amb.earliest(), amb.latest()) {
                    (Some(e), Some(l)) if prev_unix.is_some_and(|p| e.timestamp() <= p) => {
                        Some(l.timestamp())
                    }
                    (Some(e), _) => Some(e.timestamp()),
                    (None, Some(l)) => Some(l.timestamp()),
                    (None, None) => None,
                }
            } else {
                local_ts_for_tz(ndt, None)
            };
            let Some(mut ts) = resolved else { continue };
            if let Some(prev) = prev_unix {
                if ts <= prev {
                    ts = prev + 3600;
                }
            }
            ts
        };
        prev_unix = Some(unix_ts);
        let wmo_code = hourly["weather_code"][idx].as_u64().unwrap_or(0) as u32;
        parsed.push(HourlyForecastPoint {
            unix_ts,
            temp_c,
            wmo_code,
            rain_pct: percent(&hourly["precipitation_probability"][idx]),
            wind_kmh: finite_f32(&hourly["wind_speed_10m"][idx]),
        });
    }
    select_next_12_hours(&parsed, now_unix)
}

#[cfg(test)]
fn parse_city_weather(city: String, val: &serde_json::Value) -> Result<CityWeather, String> {
    parse_city_weather_at(city, val, Local::now().timestamp())
}

fn parse_city_weather_at(
    city: String,
    val: &serde_json::Value,
    now_unix: i64,
) -> Result<CityWeather, String> {
    fn percent(value: &serde_json::Value) -> Option<u8> {
        let value = value.as_f64()?;
        (0.0..=100.0).contains(&value).then(|| value.round() as u8)
    }
    fn finite_f32(value: &serde_json::Value) -> Option<f32> {
        value.as_f64().map(|v| v as f32).filter(|v| v.is_finite())
    }

    let daily = &val["daily"];
    let forecast = (0..7)
        .filter_map(|index| {
            Some(WeatherDay {
                date: daily["time"][index].as_str()?.parse().ok()?,
                high_c: finite_f32(&daily["temperature_2m_max"][index])?,
                low_c: finite_f32(&daily["temperature_2m_min"][index])?,
                wmo_code: u32::try_from(daily["weather_code"][index].as_u64()?).ok()?,
                rain_pct: percent(&daily["precipitation_probability_max"][index]),
            })
        })
        .collect();
    let hourly = parse_hourly_points(val, now_unix);
    let cur = &val["current"];
    let temp_c = finite_f32(&cur["temperature_2m"])
        .ok_or_else(|| "天气数据暂不可用".to_string())?;
    let apparent_c = finite_f32(&cur["apparent_temperature"]).unwrap_or(temp_c);
    let wmo_code = cur["weather_code"].as_u64().unwrap_or(0) as u32;
    let is_day = cur["is_day"].as_u64().map(|v| v != 0);
    let sun_times = parse_sun_times(val);
    let sunrise = parse_hhmm_tag(daily["sunrise"][0].as_str())
        .or_else(|| sun_times.as_ref().map(|st| st.format_hm(st.sunrise)));
    let sunset = parse_hhmm_tag(daily["sunset"][0].as_str())
        .or_else(|| sun_times.as_ref().map(|st| st.format_hm(st.sunset)));
    Ok(CityWeather {
        city,
        temp_c,
        apparent_c,
        wmo_code,
        is_day,
        humidity_pct: percent(&cur["relative_humidity_2m"]),
        wind_kmh: finite_f32(&cur["wind_speed_10m"]),
        timezone: val["timezone"].as_str().map(str::to_owned),
        sunrise,
        sunset,
        sun_times,
        forecast,
        hourly,
        source: WeatherSource::OpenMeteo,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_forecast_handles_missing_rows_and_legacy_weather_cache() {
        let provider = serde_json::json!({
            "timezone": "Asia/Shanghai",
            "current": {
                "temperature_2m": 9, "apparent_temperature": 6, "weather_code": 51,
                "relative_humidity_2m": 58, "wind_speed_10m": 14.0
            },
            "daily": {
                "time": ["2026-11-22", "2026-11-23", "2026-11-24", "2026-11-25"],
                "temperature_2m_max": [15, 14, null, 19], "temperature_2m_min": [7, 5, 5, 8],
                "weather_code": [51, 2, 0, 61], "precipitation_probability_max": [60, null, 0, 25]
            }
        });
        let city = parse_city_weather("杭州".into(), &provider).unwrap();
        assert_eq!(city.humidity_pct, Some(58));
        assert_eq!(city.wind_kmh, Some(14.0));
        assert_eq!(city.timezone.as_deref(), Some("Asia/Shanghai"));
        assert_eq!(city.forecast.len(), 3);
        assert_eq!(city.forecast[0].rain_pct, Some(60));
        assert_eq!(city.forecast[1].rain_pct, None);
        assert_eq!(city.forecast[2].date.to_string(), "2026-11-25");

        let cached: CityWeather = serde_json::from_value(serde_json::json!({
            "city": "杭州", "temp_c": 9.0, "apparent_c": 6.0, "wmo_code": 51
        })).unwrap();
        assert!(cached.forecast.is_empty());
        assert!(cached.hourly.is_empty());
        assert_eq!(cached.humidity_pct, None);
    }

    #[test]
    fn hourly_forecast_aligns_by_utc_timestamp_across_dst_rollback() {
        // 2026-11-01 America/New_York 夏令时回拨：01:00 连续出现两次（EDT -04:00 与 EST -05:00）
        let provider = serde_json::json!({
            "timezone": "America/New_York",
            "current": { "temperature_2m": 12.0, "apparent_temperature": 11.0, "weather_code": 2 },
            "daily": {
                "time": ["2026-11-01"],
                "temperature_2m_max": [16.0], "temperature_2m_min": [8.0],
                "weather_code": [2], "precipitation_probability_max": [20]
            },
            "hourly": {
                "time": [
                    "2026-11-01T00:00",
                    "2026-11-01T01:00",
                    "2026-11-01T01:00",
                    "2026-11-01T02:00",
                    "2026-11-01T03:00"
                ],
                "temperature_2m": [13.0, 12.0, 11.0, 10.0, 9.0],
                "weather_code": [0, 2, 3, 61, 61],
                "precipitation_probability": [0, 10, 20, 60, 70],
                "wind_speed_10m": [5.0, 6.0, 7.0, 8.0, 9.0]
            }
        });
        // 当前处于第二次 01:30 EST（2026-11-01T06:30:00Z）
        let now_est = DateTime::parse_from_rfc3339("2026-11-01T01:30:00-05:00")
            .unwrap()
            .timestamp();
        let city = parse_city_weather_at("New York".into(), &provider, now_est).unwrap();
        assert_eq!(city.hourly.len(), 3, "应严格按 UTC 从第二次 01:00 EST 起取 3 个小时");
        assert_eq!(city.hourly[0].temp_c, 11.0);
        assert_eq!(city.hourly[1].unix_ts - city.hourly[0].unix_ts, 3600);
        assert_eq!(city.hourly[2].unix_ts - city.hourly[1].unix_ts, 3600);
    }

    #[test]
    fn disabled_weather_service_does_not_spin_and_exposes_disabled_status() {
        let svc = DualWeatherService::start(|| {});
        svc.sync_config(false, "上海", "北京");
        std::thread::sleep(Duration::from_millis(40));
        let c1 = svc.poll_cycles();
        std::thread::sleep(Duration::from_millis(180));
        let c2 = svc.poll_cycles();
        assert_eq!(c1, c2, "天气关闭时后台线程应完全阻塞在 recv()，0 轮询空转");
        let snap = svc.snapshot();
        assert_eq!(snap.availability, WeatherAvailability::Disabled);
        assert!(!snap.is_available());
        assert!(snap.office.is_none() && snap.home.is_none());
        assert!(snap.updated_at.is_none());
    }

    #[test]
    fn manual_weather_refresh_retries_auto_location_with_unchanged_settings() {
        let (tx, requests) = std::sync::mpsc::channel();
        let cache_path = std::env::temp_dir().join(format!("peeko-location-fixture-{}.json", std::process::id()));
        let svc = DualWeatherService::start_with_fetch(cache_path, || {}, move |query, _pos, location| {
            tx.send((query.to_owned(), location.is_some())).unwrap();
            *location = Some((("广州".into(), 23.1, 113.3), Instant::now()));
            Err("天气服务暂不可用".into())
        });
        let wait = Duration::from_secs(2);
        svc.sync_config(true, "", "");
        assert_eq!(requests.recv_timeout(wait).unwrap(), (String::new(), false));
        svc.sync_config(true, " ", "");
        assert!(requests.recv_timeout(Duration::from_millis(40)).is_err());
        svc.refresh_now();
        assert_eq!(requests.recv_timeout(wait).unwrap(), (String::new(), false));
    }

    #[test]
    fn parses_multi_provider_ip_geolocation_and_sanitizes_errors() {
        let ipwho = serde_json::json!({"success": true, "city": "深圳", "latitude": 22.5431, "longitude": 114.0579});
        assert_eq!(parse_ipwho_json(&ipwho), Some(("深圳".into(), 22.5431, 114.0579)));

        let ipinfo = serde_json::json!({"city": "Guangzhou", "loc": "23.1291,113.2644"});
        assert_eq!(parse_ipinfo_json(&ipinfo), Some(("Guangzhou".into(), 23.1291, 113.2644)));


        let freeip = serde_json::json!({"cityName": "Guangzhou", "regionName": "Guangdong", "latitude": 23.1317, "longitude": 113.266});
        assert_eq!(parse_freeipapi_json(&freeip), Some(("Guangzhou".into(), 23.1317, 113.266)));

        assert!(parse_ipwho_json(&serde_json::json!({"success": false, "latitude": 22, "longitude": 114})).is_none());
        assert!(parse_ipinfo_json(&serde_json::json!({"loc": "23.1,181"})).is_none());
        let fallback = serde_json::json!({"city": " ", "region": " 广东 ", "latitude": 23.1, "longitude": 113.3});
        assert_eq!(parse_ipwho_json(&fallback), Some(("广东".into(), 23.1, 113.3)));

        // 国内高速直连源解析（中国大陆命中，海外 IP 自动跳过交由全球源）
        let qq_cn = serde_json::json!({"ret": 0, "country": "中国", "province": "广东省", "city": "广州市"});
        assert_eq!(parse_qq_ip2city_json(&qq_cn), Some(("广州".into(), Some("广东省".into()))));
        let qq_overseas = serde_json::json!({"ret": 0, "country": "日本", "province": "东京都", "city": "东京"});
        assert_eq!(parse_qq_ip2city_json(&qq_overseas), None);

        let ipip_cn = serde_json::json!({"ret": "ok", "data": {"location": ["中国", "广东", "广州", "", "电信"]}});
        assert_eq!(parse_ipip_json(&ipip_cn), Some(("广州".into(), Some("广东".into()))));
        let ipip_jp = serde_json::json!({"ret": "ok", "data": {"location": ["日本", "东京都", "东京", "", ""]}});
        assert_eq!(parse_ipip_json(&ipip_jp), None);

        // 识别海外 GeoIP 对国内动态 IPv6 段的低置信度映射
        let cn_v6_ipwho = serde_json::json!({"type": "IPv6", "country_code": "CN", "city": "儋州"});
        assert!(is_unreliable_cn_ipv6(&cn_v6_ipwho));
        let cn_v4_ipwho = serde_json::json!({"type": "IPv4", "country_code": "CN", "city": "广州"});
        assert!(!is_unreliable_cn_ipv6(&cn_v4_ipwho));
        let cn_v6_freeip = serde_json::json!({"ipVersion": 6, "countryCode": "CN", "cityName": "Beijing"});
        assert!(is_unreliable_cn_ipv6(&cn_v6_freeip));
        let jp_v6_ipwho = serde_json::json!({"type": "IPv6", "country_code": "JP", "city": "東京都"});
        assert!(!is_unreliable_cn_ipv6(&jp_v6_ipwho));

        let snap = WeatherPairSnapshot {
            availability: WeatherAvailability::Unavailable,
            last_error: Some("https://ipwho.is/?lang=zh-CN: Connection Failed: tls connection init failed".into()),
            ..Default::default()
        };
        let disp = snap.status_display();
        assert!(!disp.contains("http://") && !disp.contains("https://") && !disp.contains("tls"));
        assert!(disp.contains("暂不可用"));
    }

    #[test]
    fn smart_city_queries_feature_filtering_and_population_ranking() {
        assert_eq!(city_queries("广州市"), vec!["广州市", "广州"]);
        assert_eq!(city_queries("佛山"), vec!["佛山市", "佛山"]);
        assert_eq!(city_queries("杭州"), vec!["杭州"]);
        assert_eq!(city_queries("新疆"), vec!["新疆市", "新疆", "乌鲁木齐"]);
        assert_eq!(city_queries("广东省"), vec!["广东省", "广州", "广东"]);
        assert_eq!(normalize_chinese_city_label("广州市"), "广州");
        assert_eq!(normalize_chinese_city_label("津市"), "津市");

        let raw = serde_json::json!({
            "results": [
                {"name": "广州白云国际机场", "feature_code": "AIRP", "latitude": 23.39, "longitude": 113.29, "admin1": "广东省", "country": "中国", "population": 0},
                {"name": "广州", "feature_code": "PPLA", "latitude": 23.1167, "longitude": 113.25, "admin1": "广东省", "country": "中国", "population": 14000000},
                {"name": "广州", "feature_code": "PPL", "latitude": 23.12, "longitude": 113.26, "admin1": "广东省", "country": "中国", "population": 10000},
                {"name": "广州镇", "feature_code": "PPL", "latitude": 29.0, "longitude": 115.0, "admin1": "江西省", "country": "中国", "population": 50000}
            ]
        });
        let ranked = rank_cities("广州", city_candidates(&raw));
        assert_eq!(ranked.len(), 2, "机场应被过滤且同坐标广州应去重");
        assert_eq!(ranked[0].label, "广州");
        assert_eq!(ranked[0].region, "广东省 · 中国");
        assert_eq!(ranked[1].label, "广州镇");
    }

    #[test]
    fn sync_config_with_positions_passes_pinned_coordinates() {
        let (tx, requests) = std::sync::mpsc::channel();
        let cache_path = std::env::temp_dir().join(format!("peeko-pos-fixture-{}.json", std::process::id()));
        let svc = DualWeatherService::start_with_fetch(cache_path, || {}, move |query, pos, _loc| {
            tx.send((query.to_owned(), pos.cloned())).unwrap();
            Err("offline".into())
        });
        let pos = GeoPosition {
            lat: 41.5731,
            lon: 120.4508,
            label: "朝阳".into(),
            region: "辽宁省 · 中国".into(),
        };
        svc.sync_config_with_positions(true, "朝阳", Some(pos.clone()), "", None);
        let (q, got_pos) = requests.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(q, "朝阳");
        assert_eq!(got_pos, Some(pos));
    }

    #[test]
    fn seven_day_forecast_sun_times_and_offline_noaa_fallback_are_accurate() {
        let provider = serde_json::json!({
            "timezone": "Asia/Shanghai",
            "current": {
                "temperature_2m": 18.5, "apparent_temperature": 17.0, "is_day": 1,
                "weather_code": 1, "relative_humidity_2m": 62, "wind_speed_10m": 11.2
            },
            "daily": {
                "time": [
                    "2026-11-22", "2026-11-23", "2026-11-24", "2026-11-25",
                    "2026-11-26", "2026-11-27", "2026-11-28"
                ],
                "temperature_2m_max": [18, 17, 16, 19, 20, 15, 14],
                "temperature_2m_min": [9, 8, 7, 10, 11, 6, 5],
                "weather_code": [1, 2, 0, 61, 3, 51, 0],
                "precipitation_probability_max": [10, 20, 0, 75, 30, 50, 5],
                "sunrise": [
                    "2026-11-22T06:31", "2026-11-23T06:32", "2026-11-24T06:33", "2026-11-25T06:34",
                    "2026-11-26T06:35", "2026-11-27T06:36", "2026-11-28T06:37"
                ],
                "sunset": [
                    "2026-11-22T17:01", "2026-11-23T17:01", "2026-11-24T17:00", "2026-11-25T17:00",
                    "2026-11-26T17:00", "2026-11-27T17:00", "2026-11-28T17:00"
                ]
            }
        });
        let city = parse_city_weather("杭州".into(), &provider).unwrap();
        assert_eq!(city.forecast.len(), 7);
        assert_eq!(city.is_day, Some(true));
        assert_eq!(city.sunrise.as_deref(), Some("06:31"));
        assert_eq!(city.sunset.as_deref(), Some("17:01"));
        let st = city.sun_times.as_ref().expect("sun_times parsed");
        assert_eq!(st.format_hm(st.sunrise), "06:31");
        assert_eq!(st.format_hm(st.sunset), "17:01");
        assert_eq!(st.daylight_secs(), 10 * 3600 + 30 * 60);
        assert_eq!(st.night_secs(), 86_400 - st.daylight_secs());
        assert!((st.progress(st.midpoint()).unwrap() - 0.5).abs() < 0.01);
        assert!(st.progress(st.sunrise - 60).is_none());
        assert!(st.progress(st.sunset + 60).is_none());
        assert!((0.25..0.30).contains(&st.day_fraction_24h(st.sunrise)));

        let nov24 = NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
        let noaa = estimate_sun_times_noaa(nov24, 30.2741, 120.1551, Some("Asia/Shanghai"));
        assert_eq!(&noaa.format_hm(noaa.sunrise)[..3], "06:");
        assert!(matches!(&noaa.format_hm(noaa.sunset)[..3], "16:" | "17:"));

        let legacy: CityWeather = serde_json::from_value(serde_json::json!({
            "city": "杭州", "temp_c": 12.0, "apparent_c": 10.0, "wmo_code": 0
        }))
        .unwrap();
        let noon = Local.with_ymd_and_hms(2026, 11, 24, 12, 0, 0).unwrap();
        let midnight = Local.with_ymd_and_hms(2026, 11, 24, 1, 30, 0).unwrap();
        let eff = legacy.effective_sun_times(noon);
        assert!(eff.daylight_secs() > 8 * 3600 && eff.daylight_secs() < 16 * 3600);
        assert!(legacy.effective_is_day(noon));
        assert!(!legacy.effective_is_day(midnight));
    }

    #[test]
    fn plugin_meta_matches_weather_descriptor() {
        let meta = plugin_meta();
        assert_eq!(meta.id, "weather");
        assert_eq!(meta.name, "双城天气");
        assert_eq!(meta.category, pawkit_core::PluginCategory::Info);
        assert_eq!(meta.origin, pawkit_core::PluginOrigin::Builtin);
        assert!(meta.has_panel && meta.has_capsule && meta.has_settings);
    }

    #[test]
    fn non_finite_f32_overflow_in_weather_json_is_rejected_cleanly() {
        let overflow_cur = serde_json::json!({
            "current": { "temperature_2m": 1e308, "weather_code": 0 }
        });
        assert!(parse_city_weather("上海".into(), &overflow_cur).is_err());

        let overflow_fields = serde_json::json!({
            "current": {
                "temperature_2m": 18.0,
                "apparent_temperature": 1e308,
                "weather_code": 1,
                "wind_speed_10m": 1e308
            },
            "daily": {
                "time": ["2026-11-22", "2026-11-23"],
                "temperature_2m_max": [1e308, 22.0],
                "temperature_2m_min": [10.0, 12.0],
                "weather_code": [0, 1],
                "precipitation_probability_max": [10, 20]
            }
        });
        let city = parse_city_weather("上海".into(), &overflow_fields).unwrap();
        assert_eq!(city.temp_c, 18.0);
        assert_eq!(city.apparent_c, 18.0);
        assert_eq!(city.wind_kmh, None);
        assert_eq!(city.forecast.len(), 1);
        assert_eq!(city.forecast[0].high_c, 22.0);
    }
}
