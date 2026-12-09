//! 可选和风天气（QWeather v7）双源适配：
//! - API Key 严格存放于 Windows 凭据管理器（服务名 `Pawkit.Weather`），绝不落明文配置；
//! - API Key 通过 `X-QW-Api-Key` 请求头传递，绝不拼接在 URL 查询串中；
//! - 强制校验官方 HTTPS 域名防 SSRF，内置本机月度请求计数软上限（5,000 次/月）与异常退避熔断；
//! - 7 日或 24 小时预报单次失败不抹掉实况温度。

use crate::{CityWeather, HourlyForecastPoint, WeatherDay};
use chrono::{DateTime, Datelike, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const WEATHER_CREDENTIAL_SERVICE: &str = "Pawkit.Weather";
const WEATHER_CREDENTIAL_KEY: &str = "qweather_api_key";
pub const QWEATHER_MONTHLY_SOFT_LIMIT: u32 = 5_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeatherSource {
    #[default]
    OpenMeteo,
    QWeather,
}

impl WeatherSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenMeteo => "Open-Meteo（免配）",
            Self::QWeather => "和风天气（自备 Key）",
        }
    }
}

/// 校验并规范化和风天气 API Host（仅允许官方 `.qweatherapi.com` / `.qweather.com` HTTPS 主机，防止 SSRF）。
pub fn normalize_qweather_host(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("请先填写和风天气 API Host（如 abc.re.qweatherapi.com）".into());
    }
    if trimmed.to_ascii_lowercase().starts_with("http://") {
        return Err("和风天气仅支持 HTTPS API Host".into());
    }
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("HTTPS://"))
        .unwrap_or(trimmed);
    let host = without_scheme.trim_end_matches('/').to_ascii_lowercase();
    if host.is_empty()
        || host.contains('/')
        || host.contains('?')
        || host.contains('#')
        || host.contains('@')
        || host.contains(':')
        || host.chars().any(|c| c.is_whitespace())
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
    {
        return Err("和风天气 API Host 格式无效，请填写纯主机名".into());
    }
    let allowed = host == "devapi.qweather.com"
        || host == "api.qweather.com"
        || host.ends_with(".qweatherapi.com")
        || host.ends_with(".qweather.com");
    if !allowed {
        return Err("仅允许和风天气官方域名（*.qweatherapi.com / *.qweather.com）".into());
    }
    Ok(host)
}

#[cfg(windows)]
pub fn save_qweather_api_key(api_key: &str) -> Result<(), String> {
    let cleaned = api_key.trim();
    if cleaned.is_empty() {
        return delete_qweather_api_key();
    }
    let entry = keyring::Entry::new(WEATHER_CREDENTIAL_SERVICE, WEATHER_CREDENTIAL_KEY)
        .map_err(|e| format!("打开系统凭据管理器失败：{e}"))?;
    entry
        .set_password(cleaned)
        .map_err(|e| format!("保存和风天气 API Key 失败：{e}"))
}

#[cfg(windows)]
pub fn load_qweather_api_key() -> Option<String> {
    let entry = keyring::Entry::new(WEATHER_CREDENTIAL_SERVICE, WEATHER_CREDENTIAL_KEY).ok()?;
    entry
        .get_password()
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

#[cfg(windows)]
pub fn delete_qweather_api_key() -> Result<(), String> {
    let entry = keyring::Entry::new(WEATHER_CREDENTIAL_SERVICE, WEATHER_CREDENTIAL_KEY)
        .map_err(|e| format!("打开系统凭据管理器失败：{e}"))?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("删除和风天气 API Key 失败：{e}")),
    }
}

#[cfg(not(windows))]
pub fn save_qweather_api_key(_api_key: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(not(windows))]
pub fn load_qweather_api_key() -> Option<String> {
    None
}

#[cfg(not(windows))]
pub fn delete_qweather_api_key() -> Result<(), String> {
    Ok(())
}

pub fn has_qweather_api_key() -> bool {
    load_qweather_api_key().is_some()
}

/// 本机月度配额与异常退避熔断状态（持久化在 `%APPDATA%\Pawkit\qweather-quota.json`）。
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct QWeatherQuotaState {
    pub year_month: String,
    pub used_requests: u32,
    pub backoff_until_unix: i64,
}

impl QWeatherQuotaState {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let _ = pawkit_core::fs_util::atomic_write(path, &bytes);
        }
    }

    pub fn current_ym(now_unix: i64) -> String {
        DateTime::from_timestamp(now_unix, 0)
            .map(|dt| {
                let l = dt.with_timezone(&Local);
                format!("{:04}-{:02}", l.year(), l.month())
            })
            .unwrap_or_else(|| "1970-01".into())
    }

    pub fn reset_if_new_month(&mut self, now_unix: i64) {
        let ym = Self::current_ym(now_unix);
        if self.year_month != ym {
            self.year_month = ym;
            self.used_requests = 0;
            self.backoff_until_unix = 0;
        }
    }

    pub fn try_reserve(&mut self, now_unix: i64, cost: u32) -> Result<(), String> {
        self.reset_if_new_month(now_unix);
        if self.backoff_until_unix > now_unix {
            let wait_mins = ((self.backoff_until_unix - now_unix + 59) / 60).max(1);
            return Err(format!("和风天气短暂熔断退避中（约 {wait_mins} 分钟后重试）"));
        }
        if self.used_requests.saturating_add(cost) > QWEATHER_MONTHLY_SOFT_LIMIT {
            return Err(format!(
                "和风天气本月请求已达本机软上限（{QWEATHER_MONTHLY_SOFT_LIMIT} 次），可切换回 Open-Meteo"
            ));
        }
        self.used_requests = self.used_requests.saturating_add(cost);
        Ok(())
    }

    pub fn record_http_error(&mut self, now_unix: i64, status: u16) {
        self.reset_if_new_month(now_unix);
        let cooldown = match status {
            401 | 402 | 403 | 429 => 30 * 60,
            500..=599 => 3 * 60,
            _ => 60,
        };
        self.backoff_until_unix = now_unix.saturating_add(cooldown);
    }
}

pub fn qweather_quota_path() -> std::path::PathBuf {
    pawkit_core::fs_util::config_dir().join("qweather-quota.json")
}

pub fn current_qweather_month_usage() -> u32 {
    let mut state = QWeatherQuotaState::load(&qweather_quota_path());
    state.reset_if_new_month(Local::now().timestamp());
    state.used_requests
}

/// 将和风天气图标代码（100..999）映射为标准 WMO 天气码，统一复用图标与胶囊文案。
pub fn qweather_icon_to_wmo(icon: &str) -> u32 {
    match icon.trim().parse::<u32>().unwrap_or(100) {
        100 | 150 => 0,                  // 晴
        101 | 102 | 103 | 151..=153 => 2, // 多云
        104 => 3,                        // 阴
        302..=304 => 95,                 // 雷阵雨
        300 | 301 | 350 | 351 => 80,     // 阵雨
        305 | 309 => 51,                 // 小雨 / 毛毛雨
        306 | 314 | 315 => 61,           // 中雨
        307..=318 | 399 => 65,           // 大雨 / 暴雨
        400..=499 => 71,                 // 雪
        500..=515 => 45,                 // 雾 / 霾
        _ => 2,
    }
}

fn fetch_qweather_json(
    agents: &[ureq::Agent],
    url: &str,
    api_key: &str,
) -> Result<serde_json::Value, (Option<u16>, String)> {
    use std::io::Read;

    let mut last_err = (None, "和风天气连接超时".to_owned());
    for agent in agents {
        match agent
            .get(url)
            .set("Accept", "application/json")
            .set("X-QW-Api-Key", api_key)
            .set("User-Agent", concat!("Pawkit/", env!("CARGO_PKG_VERSION")))
            .call()
        {
            Ok(resp) => {
                match serde_json::from_reader::<_, serde_json::Value>(
                    resp.into_reader().take(512 * 1024),
                ) {
                    Ok(val) => {
                        let code = val["code"].as_str().unwrap_or("");
                        if code == "200" {
                            return Ok(val);
                        }
                        let numeric = code.parse::<u16>().ok();
                        return Err((
                            numeric,
                            match code {
                                "401" | "403" => "和风天气 Key 鉴权失败，请检查凭据与 Host".into(),
                                "402" | "429" => "和风天气请求额度已满或限流".into(),
                                _ => format!("和风天气返回状态码 {code}"),
                            },
                        ));
                    }
                    Err(_) => last_err = (None, "和风天气返回内容解析失败".into()),
                }
            }
            Err(ureq::Error::Status(code, _)) => {
                let msg = match code {
                    401 | 403 => "和风天气 Key 鉴权失败，请检查凭据与 Host".into(),
                    402 | 429 => "和风天气请求额度已满或限流".into(),
                    _ => format!("和风天气服务异常（HTTP {code}）"),
                };
                return Err((Some(code), msg));
            }
            Err(ureq::Error::Transport(_)) => {
                last_err = (None, "和风天气连接超时，请检查网络或代理".into());
            }
        }
    }
    Err(last_err)
}

/// 解析和风天气 `fxTime`（兼容带秒与不带秒的 ISO-8601，如 `2026-12-05T08:00+08:00`）。
fn parse_qweather_time(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    DateTime::parse_from_rfc3339(trimmed)
        .or_else(|_| DateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M%:z"))
        .or_else(|_| DateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M%z"))
        .ok()
        .map(|dt| dt.timestamp())
}

pub(crate) fn parse_qweather_payload(
    city: String,
    now_val: &serde_json::Value,
    daily_val: Option<&serde_json::Value>,
    hourly_val: Option<&serde_json::Value>,
    now_unix: i64,
) -> Result<CityWeather, String> {
    let now_obj = &now_val["now"];
    let temp_c: f32 = now_obj["temp"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .or_else(|| now_obj["temp"].as_f64().map(|v| v as f32))
        .filter(|v| v.is_finite())
        .ok_or_else(|| "和风天气实况温度缺失".to_owned())?;
    let apparent_c: f32 = now_obj["feelsLike"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .or_else(|| now_obj["feelsLike"].as_f64().map(|v| v as f32))
        .filter(|v| v.is_finite())
        .unwrap_or(temp_c);
    let icon_str = now_obj["icon"].as_str().unwrap_or("100");
    let wmo_code = qweather_icon_to_wmo(icon_str);
    let is_day = icon_str
        .trim()
        .parse::<u32>()
        .ok()
        .map(|code| !(150..=154).contains(&code) && !(350..=351).contains(&code));
    let humidity_pct = now_obj["humidity"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| now_obj["humidity"].as_f64())
        .filter(|v| (0.0..=100.0).contains(v))
        .map(|v| v.round() as u8);
    let wind_kmh = now_obj["windSpeed"]
        .as_str()
        .and_then(|s| s.parse::<f32>().ok())
        .or_else(|| now_obj["windSpeed"].as_f64().map(|v| v as f32))
        .filter(|v| v.is_finite() && *v >= 0.0);

    let mut sunrise = None;
    let mut sunset = None;
    let forecast: Vec<WeatherDay> = daily_val
        .and_then(|v| v["daily"].as_array())
        .map(|arr| {
            arr.iter()
                .take(7)
                .enumerate()
                .filter_map(|(idx, item)| {
                    if idx == 0 {
                        sunrise = item["sunrise"].as_str().map(str::to_owned);
                        sunset = item["sunset"].as_str().map(str::to_owned);
                    }
                    let date = NaiveDate::parse_from_str(item["fxDate"].as_str()?, "%Y-%m-%d").ok()?;
                    let high_c = item["tempMax"].as_str()?.parse::<f32>().ok()?;
                    let low_c = item["tempMin"].as_str()?.parse::<f32>().ok()?;
                    let code = qweather_icon_to_wmo(item["iconDay"].as_str().unwrap_or("100"));
                    let rain_pct = item["precip"]
                        .as_str()
                        .and_then(|s| s.parse::<f32>().ok())
                        .map(|mm| {
                            if mm <= 0.0 {
                                0
                            } else {
                                ((mm * 25.0).round() as u32).clamp(15, 95) as u8
                            }
                        });
                    Some(WeatherDay {
                        date,
                        high_c,
                        low_c,
                        wmo_code: code,
                        rain_pct,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let hourly_all: Vec<HourlyForecastPoint> = hourly_val
        .and_then(|v| v["hourly"].as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let fx = item["fxTime"].as_str()?;
                    let unix_ts = parse_qweather_time(fx)?;
                    let temp = item["temp"].as_str()?.parse::<f32>().ok()?;
                    let code = qweather_icon_to_wmo(item["icon"].as_str().unwrap_or("100"));
                    let pop = item["pop"]
                        .as_str()
                        .and_then(|s| s.parse::<f64>().ok())
                        .filter(|v| (0.0..=100.0).contains(v))
                        .map(|v| v.round() as u8);
                    let wind = item["windSpeed"]
                        .as_str()
                        .and_then(|s| s.parse::<f32>().ok())
                        .filter(|v| v.is_finite() && *v >= 0.0);
                    Some(HourlyForecastPoint {
                        unix_ts,
                        temp_c: temp,
                        wmo_code: code,
                        rain_pct: pop,
                        wind_kmh: wind,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let hourly = crate::select_next_12_hours(&hourly_all, now_unix);

    Ok(CityWeather {
        city,
        temp_c,
        apparent_c,
        wmo_code,
        is_day,
        humidity_pct,
        wind_kmh,
        timezone: Some("Asia/Shanghai".into()),
        sunrise,
        sunset,
        sun_times: None,
        forecast,
        hourly,
        source: WeatherSource::QWeather,
    })
}

#[allow(dead_code)]
pub(crate) fn fetch_qweather_city(
    agents: &[ureq::Agent],
    raw_host: &str,
    city: String,
    lat: f64,
    lon: f64,
    quota_path: &Path,
) -> Result<CityWeather, String> {
    let host = normalize_qweather_host(raw_host)?;
    let api_key = load_qweather_api_key()
        .ok_or_else(|| "尚未配置和风天气 API Key，请在设置中保存".to_owned())?;
    let now_unix = Local::now().timestamp();
    let mut quota = QWeatherQuotaState::load(quota_path);
    // 实况 + 7 日 + 24 小时共 3 次轻量 GET；预报允许部分降级但不把实况温度置灰
    quota.try_reserve(now_unix, 3)?;
    quota.save(quota_path);

    let loc = format!("{lon:.2},{lat:.2}");
    let now_url = format!("https://{host}/v7/weather/now?location={loc}&lang=zh");
    let now_val = match fetch_qweather_json(agents, &now_url, &api_key) {
        Ok(v) => v,
        Err((status, msg)) => {
            if let Some(code) = status {
                quota.record_http_error(now_unix, code);
                quota.save(quota_path);
            }
            return Err(msg);
        }
    };

    let daily_url = format!("https://{host}/v7/weather/7d?location={loc}&lang=zh");
    let daily_val = fetch_qweather_json(agents, &daily_url, &api_key).ok();

    let hourly_url = format!("https://{host}/v7/weather/24h?location={loc}&lang=zh");
    let hourly_val = fetch_qweather_json(agents, &hourly_url, &api_key).ok();

    let mut weather = parse_qweather_payload(
        city,
        &now_val,
        daily_val.as_ref(),
        hourly_val.as_ref(),
        now_unix,
    )?;
    if weather.sun_times.is_none() {
        let date = weather
            .forecast
            .first()
            .map(|d| d.date)
            .unwrap_or_else(|| Local::now().date_naive());
        let st = crate::estimate_sun_times_noaa(date, lat, lon, weather.timezone.as_deref());
        weather.sunrise.get_or_insert_with(|| st.format_hm(st.sunrise));
        weather.sunset.get_or_insert_with(|| st.format_hm(st.sunset));
        weather.sun_times = Some(st);
    }
    Ok(weather)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_qweather_host_enforces_https_official_domains() {
        assert_eq!(
            normalize_qweather_host("https://abc123.re.qweatherapi.com/").unwrap(),
            "abc123.re.qweatherapi.com"
        );
        assert_eq!(
            normalize_qweather_host("devapi.qweather.com").unwrap(),
            "devapi.qweather.com"
        );
        assert!(normalize_qweather_host("http://devapi.qweather.com").is_err());
        assert!(normalize_qweather_host("evil.example.com").is_err());
        assert!(normalize_qweather_host("devapi.qweather.com/v7/now").is_err());
        assert!(normalize_qweather_host("user@devapi.qweather.com").is_err());
    }

    #[test]
    fn qweather_quota_enforces_monthly_limit_and_backoff_breaker() {
        let mut q = QWeatherQuotaState::default();
        let now = 1_796_400_000;
        assert!(q.try_reserve(now, 3).is_ok());
        assert_eq!(q.used_requests, 3);
        q.record_http_error(now, 429);
        assert!(q.try_reserve(now + 60, 1).is_err());
        assert!(q.try_reserve(now + 31 * 60, 1).is_ok());
        q.used_requests = QWEATHER_MONTHLY_SOFT_LIMIT;
        assert!(q.try_reserve(now + 32 * 60, 1).is_err());
    }

    #[test]
    fn parse_qweather_payload_preserves_live_temp_when_forecast_missing() {
        let now_json = serde_json::json!({
            "code": "200",
            "now": {
                "temp": "23",
                "feelsLike": "24",
                "icon": "306",
                "humidity": "72",
                "windSpeed": "12"
            }
        });
        let hourly_json = serde_json::json!({
            "code": "200",
            "hourly": [
                {"fxTime": "2026-12-05T08:00+08:00", "temp": "18", "icon": "100", "pop": "10", "windSpeed": "8"},
                {"fxTime": "2026-12-05T09:00+08:00", "temp": "20", "icon": "101", "pop": "20", "windSpeed": "10"},
                {"fxTime": "2026-12-05T10:00+08:00", "temp": "22", "icon": "305", "pop": "55", "windSpeed": "14"}
            ]
        });
        let base_ts = parse_qweather_time("2026-12-05T08:30+08:00").unwrap();
        let city =
            parse_qweather_payload("上海".into(), &now_json, None, Some(&hourly_json), base_ts)
                .unwrap();
        assert_eq!(city.temp_c, 23.0);
        assert_eq!(city.wmo_code, 61);
        assert_eq!(city.source, WeatherSource::QWeather);
        assert!(city.forecast.is_empty());
        assert_eq!(city.hourly.len(), 3);
        assert_eq!(city.hourly[0].temp_c, 18.0);
        assert_eq!(city.hourly[2].rain_pct, Some(55));
    }
}
