//! 零驱动硬件监控桥接：
//! - 优先以只读方式打开本机已运行的 **HWiNFO 共享内存**（`Global\HWiNFO_SENS_SM2` + `Global\HWiNFO_SM2_MUTEX`）；
//! - 其次尝试本机已开启的 **LibreHardwareMonitor Web Server**（`http://127.0.0.1:8085/data.json`）；
//! - 仅在需要温度/功耗且未命中时按 `[30s, 120s, 300s]` 退避重扫，零驱动、免管理员权限、未运行时零开销。

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SensorSource {
    HwInfo,
    LibreHardwareMonitor,
}

impl SensorSource {
    pub const fn label(self) -> &'static str {
        match self {
            Self::HwInfo => "HWiNFO",
            Self::LibreHardwareMonitor => "LibreHardwareMonitor",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BridgeKind {
    Temperature,
    Power,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BridgeReading {
    pub sensor_name: String,
    pub label: String,
    pub kind: BridgeKind,
    pub value: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CpuBridgeSample {
    pub temp_c: Option<f32>,
    pub power_w: Option<f32>,
    pub source: Option<SensorSource>,
}

/// 从 HWiNFO / LHM 扁平读数集合中按优先级挑选最可靠的 CPU 封装温度与封装功耗。
pub(crate) fn select_cpu_metrics(readings: &[BridgeReading]) -> (Option<f32>, Option<f32>) {
    let mut best_temp: Option<(u8, f32)> = None;
    let mut best_power: Option<(u8, f32)> = None;

    for r in readings {
        if !r.value.is_finite() {
            continue;
        }
        let s = r.sensor_name.to_ascii_lowercase();
        let l = r.label.to_ascii_lowercase();
        let is_cpu_sensor = s.contains("cpu")
            || s.contains("amd")
            || s.contains("intel")
            || s.contains("ryzen")
            || s.contains("core")
            || s.contains("processor");
        let is_gpu_sensor = s.contains("gpu")
            || s.contains("nvidia")
            || s.contains("geforce")
            || s.contains("radeon");
        if !is_cpu_sensor || is_gpu_sensor {
            continue;
        }

        match r.kind {
            BridgeKind::Temperature => {
                if !(10.0..=125.0).contains(&r.value) {
                    continue;
                }
                let prio = if l.contains("tctl/tdie") || l.contains("cpu package") || l == "package"
                {
                    0
                } else if l.contains("tdie") || l.contains("ccd") || l.contains("core max") {
                    1
                } else if l.contains("cpu") && !l.contains("distance") && !l.contains("limit") {
                    2
                } else {
                    continue;
                };
                if best_temp.is_none_or(|(p, _)| prio < p) {
                    best_temp = Some((prio, r.value as f32));
                }
            }
            BridgeKind::Power => {
                if !(0.5..=600.0).contains(&r.value) {
                    continue;
                }
                let prio = if l.contains("cpu package power") || l == "cpu package" {
                    0
                } else if l.contains("package power") || l.contains("package") {
                    1
                } else if l.contains("ppt") || l.contains("cores") {
                    2
                } else {
                    continue;
                };
                if best_power.is_none_or(|(p, _)| prio < p) {
                    best_power = Some((prio, r.value as f32));
                }
            }
        }
    }

    (best_temp.map(|(_, v)| v), best_power.map(|(_, v)| v))
}

fn cstr_latin1(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    bytes[..end]
        .iter()
        .map(|&b| b as char)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// 解析 HWiNFO `HWiNFO_SENS_SM2` 二进制共享内存快照（遵循公开 `hwisenssm2.h` 布局，纯只读）。
pub(crate) fn parse_hwinfo_sm2(copy: &[u8]) -> Vec<BridgeReading> {
    let mut out = Vec::new();
    if copy.len() < 44 {
        return out;
    }
    let sig = &copy[0..4];
    if sig != b"HWiS" && sig != b"SiWH" {
        return out;
    }
    let read_i32 = |at: usize| -> i32 {
        i32::from_le_bytes([copy[at], copy[at + 1], copy[at + 2], copy[at + 3]])
    };
    let read_f64 = |at: usize| -> f64 {
        f64::from_le_bytes([
            copy[at],
            copy[at + 1],
            copy[at + 2],
            copy[at + 3],
            copy[at + 4],
            copy[at + 5],
            copy[at + 6],
            copy[at + 7],
        ])
    };

    let sensor_at = read_i32(20) as usize;
    let sensor_size = read_i32(24) as usize;
    let sensor_count = read_i32(28).max(0) as usize;
    let reading_at = read_i32(32) as usize;
    let reading_size = read_i32(36) as usize;
    let reading_count = read_i32(40).max(0) as usize;
    if sensor_size < 136 || reading_size < 292 || sensor_count > 4096 || reading_count > 65536 {
        return out;
    }

    let mut sensor_names: Vec<Option<String>> = vec![None; sensor_count];
    for i in 0..reading_count {
        let Some(at) = i
            .checked_mul(reading_size)
            .and_then(|off| reading_at.checked_add(off))
        else {
            break;
        };
        if at + reading_size > copy.len() {
            break;
        }
        let kind = match read_i32(at) {
            1 => BridgeKind::Temperature,
            5 => BridgeKind::Power,
            _ => continue,
        };
        let sensor_idx = read_i32(at + 4);
        if sensor_idx < 0 || (sensor_idx as usize) >= sensor_count {
            continue;
        }
        let sidx = sensor_idx as usize;
        let Some(s_off) = sidx
            .checked_mul(sensor_size)
            .and_then(|off| sensor_at.checked_add(off))
        else {
            continue;
        };
        if s_off + sensor_size > copy.len() {
            continue;
        }
        let sensor_name = sensor_names[sidx]
            .get_or_insert_with(|| cstr_latin1(&copy[s_off + 8..s_off + 136]))
            .clone();
        let label = cstr_latin1(&copy[at + 12..at + 140]);
        let unit = cstr_latin1(&copy[at + 268..at + 284]);
        let mut value = read_f64(at + 284);
        if kind == BridgeKind::Temperature && unit.ends_with('F') {
            value = (value - 32.0) * 5.0 / 9.0;
        }
        out.push(BridgeReading {
            sensor_name,
            label,
            kind,
            value,
        });
    }
    out
}

/// 解析 LibreHardwareMonitor `http://127.0.0.1:8085/data.json` 节点树。
pub(crate) fn parse_lhm_json(raw: &str) -> Vec<BridgeReading> {
    let Ok(val) = pawkit_core::serde_json::from_str::<pawkit_core::serde_json::Value>(raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    fn walk(
        node: &pawkit_core::serde_json::Value,
        parent_name: &str,
        out: &mut Vec<BridgeReading>,
    ) {
        let text = node.get("Text").and_then(|v| v.as_str()).unwrap_or("");
        if let (Some(kind_str), Some(raw_val)) = (
            node.get("Type").and_then(|v| v.as_str()),
            node.get("RawValue").and_then(|v| v.as_f64()),
        ) {
            let kind = match kind_str {
                "Temperature" => Some(BridgeKind::Temperature),
                "Power" => Some(BridgeKind::Power),
                _ => None,
            };
            if let Some(kind) = kind {
                let sensor_id = node
                    .get("SensorId")
                    .and_then(|v| v.as_str())
                    .unwrap_or(parent_name);
                let sensor_name = if parent_name.is_empty() {
                    sensor_id.to_owned()
                } else {
                    format!("{parent_name} {sensor_id}")
                };
                out.push(BridgeReading {
                    sensor_name,
                    label: text.to_owned(),
                    kind,
                    value: raw_val,
                });
            }
        }
        let next_parent = if text.is_empty()
            || text.eq_ignore_ascii_case("Temperatures")
            || text.eq_ignore_ascii_case("Powers")
        {
            parent_name
        } else {
            text
        };
        if let Some(children) = node.get("Children").and_then(|v| v.as_array()) {
            for child in children {
                walk(child, next_parent, out);
            }
        }
    }
    walk(&val, "", &mut out);
    out
}

const RESCAN_SCHEDULE_SECS: [u64; 3] = [30, 120, 300];

struct BridgeSlot {
    found: bool,
    looks: usize,
    started_at: Option<Instant>,
    next_at: Option<Instant>,
    source: SensorSource,
}

impl BridgeSlot {
    fn new(source: SensorSource) -> Self {
        Self {
            found: false,
            looks: 0,
            started_at: None,
            next_at: None,
            source,
        }
    }

    fn reset(&mut self) {
        self.found = false;
        self.looks = 0;
        self.started_at = None;
        self.next_at = None;
    }

    fn poll(
        &mut self,
        now: Instant,
        read_fn: impl FnOnce() -> Vec<BridgeReading>,
    ) -> Option<CpuBridgeSample> {
        let start = *self.started_at.get_or_insert(now);
        if !self.found {
            if let Some(next) = self.next_at {
                if now < next {
                    return None;
                }
            }
        }
        let readings = read_fn();
        let (temp_c, power_w) = select_cpu_metrics(&readings);
        if temp_c.is_some() || power_w.is_some() {
            self.found = true;
            return Some(CpuBridgeSample {
                temp_c,
                power_w,
                source: Some(self.source),
            });
        }
        if self.found {
            self.found = false;
            self.looks = 0;
            self.started_at = Some(now);
        }
        if self.looks < RESCAN_SCHEDULE_SECS.len() {
            let wait = Duration::from_secs(RESCAN_SCHEDULE_SECS[self.looks]);
            self.looks += 1;
            self.next_at = Some(start + wait);
        } else {
            // 超过 3 次未找到后暂停直到面板重新打开或重置
            self.next_at = Some(now + Duration::from_secs(3600));
        }
        None
    }
}

pub(crate) struct MonitorBridgeReader {
    hwinfo: BridgeSlot,
    lhm: BridgeSlot,
    #[cfg(windows)]
    hwinfo_buf: Vec<u8>,
}

impl Default for MonitorBridgeReader {
    fn default() -> Self {
        Self {
            hwinfo: BridgeSlot::new(SensorSource::HwInfo),
            lhm: BridgeSlot::new(SensorSource::LibreHardwareMonitor),
            #[cfg(windows)]
            hwinfo_buf: Vec::new(),
        }
    }
}

impl MonitorBridgeReader {
    pub fn reset(&mut self) {
        self.hwinfo.reset();
        self.lhm.reset();
        #[cfg(windows)]
        {
            self.hwinfo_buf.clear();
            self.hwinfo_buf.shrink_to_fit();
        }
    }

    pub fn read_cpu(&mut self) -> CpuBridgeSample {
        let now = Instant::now();
        #[cfg(windows)]
        {
            let buf = &mut self.hwinfo_buf;
            if let Some(sample) = self.hwinfo.poll(now, || read_hwinfo_shared_memory(buf)) {
                return sample;
            }
            if let Some(sample) = self.lhm.poll(now, read_lhm_localhost) {
                return sample;
            }
        }
        #[cfg(not(windows))]
        let _ = now;
        CpuBridgeSample::default()
    }
}

#[cfg(windows)]
fn read_hwinfo_shared_memory(reuse_buf: &mut Vec<u8>) -> Vec<BridgeReading> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0};
    use windows::Win32::System::Memory::{
        MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ,
    };
    use windows::Win32::System::Threading::{
        OpenMutexW, ReleaseMutex, WaitForSingleObject, SYNCHRONIZATION_ACCESS_RIGHTS,
    };

    const MAP_NAME: &str = "Global\\HWiNFO_SENS_SM2\0";
    const MUTEX_NAME: &str = "Global\\HWiNFO_SM2_MUTEX\0";
    const MAX_MAP_BYTES: usize = 16 * 1024 * 1024;
    const SYNCHRONIZE: u32 = 0x0010_0000;

    let map_w: Vec<u16> = MAP_NAME.encode_utf16().collect();
    let Ok(mapping) = (unsafe { OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(map_w.as_ptr())) })
    else {
        reuse_buf.clear();
        return Vec::new();
    };

    let view = unsafe { MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0) };
    if view.Value.is_null() {
        unsafe {
            let _ = CloseHandle(mapping);
        }
        reuse_buf.clear();
        return Vec::new();
    }

    let mutex_w: Vec<u16> = MUTEX_NAME.encode_utf16().collect();
    let mutex = unsafe {
        OpenMutexW(
            SYNCHRONIZATION_ACCESS_RIGHTS(SYNCHRONIZE),
            false,
            PCWSTR(mutex_w.as_ptr()),
        )
        .ok()
    };
    let held = mutex.is_some_and(|m| {
        let w = unsafe { WaitForSingleObject(m, 50) };
        w == WAIT_OBJECT_0 || w == WAIT_ABANDONED
    });

    let copy_len = unsafe {
        let ptr = view.Value as *const u8;
        let hdr = std::slice::from_raw_parts(ptr, 44);
        let read_i32 = |at: usize| -> i32 {
            i32::from_le_bytes([hdr[at], hdr[at + 1], hdr[at + 2], hdr[at + 3]])
        };
        let s_end = (read_i32(20).max(0) as usize)
            .saturating_add((read_i32(24).max(0) as usize).saturating_mul(read_i32(28).max(0) as usize));
        let r_end = (read_i32(32).max(0) as usize)
            .saturating_add((read_i32(36).max(0) as usize).saturating_mul(read_i32(40).max(0) as usize));
        let end = s_end.max(r_end).clamp(44, MAX_MAP_BYTES);
        reuse_buf.resize(end, 0);
        std::ptr::copy_nonoverlapping(ptr, reuse_buf.as_mut_ptr(), end);
        end
    };

    if held {
        if let Some(m) = mutex {
            unsafe {
                let _ = ReleaseMutex(m);
            }
        }
    }
    if let Some(m) = mutex {
        unsafe {
            let _ = CloseHandle(m);
        }
    }
    unsafe {
        let _ = UnmapViewOfFile(view);
        let _ = CloseHandle(mapping);
    }

    parse_hwinfo_sm2(&reuse_buf[..copy_len])
}

/// 从原始 HTTP/1.x 响应字节中校验 `200` 状态行并提取正文，兼容 `Transfer-Encoding: chunked` 分块传输。
pub(crate) fn extract_http_json_body(raw: &[u8]) -> Option<String> {
    let sep = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let header_str = std::str::from_utf8(&raw[..sep]).ok()?;
    let mut lines = header_str.split("\r\n");
    let status_line = lines.next()?;
    let status_code: u16 = status_line.split_whitespace().nth(1)?.parse().ok()?;
    if status_code != 200 {
        return None;
    }
    let is_chunked = lines.any(|line| {
        if let Some((k, v)) = line.split_once(':') {
            k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
        } else {
            false
        }
    });
    let body_bytes = &raw[sep + 4..];
    if !is_chunked {
        return Some(String::from_utf8_lossy(body_bytes).into_owned());
    }
    let decoded = decode_http_chunked(body_bytes)?;
    Some(String::from_utf8_lossy(&decoded).into_owned())
}

fn decode_http_chunked(mut data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len());
    loop {
        let crlf = data.windows(2).position(|w| w == b"\r\n")?;
        let size_line = std::str::from_utf8(&data[..crlf]).ok()?;
        let size_hex = size_line.split(';').next()?.trim();
        let chunk_len = usize::from_str_radix(size_hex, 16).ok()?;
        data = &data[crlf + 2..];
        if chunk_len == 0 {
            return Some(out);
        }
        if data.len() < chunk_len + 2 || &data[chunk_len..chunk_len + 2] != b"\r\n" {
            return None;
        }
        out.extend_from_slice(&data[..chunk_len]);
        data = &data[chunk_len + 2..];
    }
}

#[cfg(windows)]
fn read_lhm_localhost() -> Vec<BridgeReading> {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};

    let addr = SocketAddr::from(([127, 0, 0, 1], 8085));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(80)) else {
        return Vec::new();
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(350)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    // 使用 HTTP/1.0 优先请求非分块直出正文；同时 extract_http_json_body 仍完整兼容 chunked 响应。
    let req = b"GET /data.json HTTP/1.0\r\nHost: 127.0.0.1:8085\r\nConnection: close\r\n\r\n";
    if stream.write_all(req).is_err() {
        return Vec::new();
    }
    let mut raw = Vec::with_capacity(64 * 1024);
    let mut chunk = [0u8; 8192];
    let max_bytes = 4 * 1024 * 1024;
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if raw.len().saturating_add(n) > max_bytes {
                    return Vec::new();
                }
                raw.extend_from_slice(&chunk[..n]);
            }
            Err(_) => break,
        }
    }
    let Some(body) = extract_http_json_body(&raw) else {
        return Vec::new();
    };
    parse_lhm_json(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hwinfo_sm2_parser_reads_cpu_temp_fahrenheit_conversion_and_package_power() {
        let sensor_size = 136usize;
        let reading_size = 292usize;
        let sensor_at = 44usize;
        let reading_at = sensor_at + sensor_size;
        let mut buf = vec![0u8; reading_at + 2 * reading_size];
        buf[0..4].copy_from_slice(b"HWiS");
        buf[20..24].copy_from_slice(&(sensor_at as i32).to_le_bytes());
        buf[24..28].copy_from_slice(&(sensor_size as i32).to_le_bytes());
        buf[28..32].copy_from_slice(&1i32.to_le_bytes());
        buf[32..36].copy_from_slice(&(reading_at as i32).to_le_bytes());
        buf[36..40].copy_from_slice(&(reading_size as i32).to_le_bytes());
        buf[40..44].copy_from_slice(&2i32.to_le_bytes());

        // Sensor 0 name
        let sname = b"CPU [#0]: AMD Ryzen 9 7950X";
        buf[sensor_at + 8..sensor_at + 8 + sname.len()].copy_from_slice(sname);

        // Reading 0: Temperature in Fahrenheit (140 F == 60 C)
        let r0 = reading_at;
        buf[r0..r0 + 4].copy_from_slice(&1i32.to_le_bytes());
        buf[r0 + 4..r0 + 8].copy_from_slice(&0i32.to_le_bytes());
        let l0 = b"CPU (Tctl/Tdie)";
        buf[r0 + 12..r0 + 12 + l0.len()].copy_from_slice(l0);
        buf[r0 + 268..r0 + 270].copy_from_slice(b" F");
        buf[r0 + 284..r0 + 292].copy_from_slice(&140.0f64.to_le_bytes());

        // Reading 1: CPU Package Power = 68.5 W
        let r1 = reading_at + reading_size;
        buf[r1..r1 + 4].copy_from_slice(&5i32.to_le_bytes());
        buf[r1 + 4..r1 + 8].copy_from_slice(&0i32.to_le_bytes());
        let l1 = b"CPU Package Power";
        buf[r1 + 12..r1 + 12 + l1.len()].copy_from_slice(l1);
        buf[r1 + 268..r1 + 269].copy_from_slice(b"W");
        buf[r1 + 284..r1 + 292].copy_from_slice(&68.5f64.to_le_bytes());

        let parsed = parse_hwinfo_sm2(&buf);
        assert_eq!(parsed.len(), 2);
        let (temp, power) = select_cpu_metrics(&parsed);
        assert!((temp.unwrap() - 60.0).abs() < 0.05);
        assert!((power.unwrap() - 68.5).abs() < 0.05);
    }

    #[test]
    fn lhm_json_parser_extracts_cpu_package_temp_and_power() {
        let json = r#"{
          "Text": "Computer",
          "Children": [{
            "Text": "Intel Core i7-14700K",
            "Children": [
              { "Text": "Temperatures", "Children": [
                { "Text": "CPU Package", "Type": "Temperature", "SensorId": "/intelcpu/0/temperature/1", "RawValue": 57.5 }
              ]},
              { "Text": "Powers", "Children": [
                { "Text": "CPU Package", "Type": "Power", "SensorId": "/intelcpu/0/power/0", "RawValue": 42.3 }
              ]}
            ]
          }]
        }"#;
        let parsed = parse_lhm_json(json);
        let (temp, power) = select_cpu_metrics(&parsed);
        assert_eq!(temp, Some(57.5));
        assert_eq!(power, Some(42.3));
    }

    #[test]
    fn http_json_extractor_handles_plain_chunked_and_rejects_non_200() {
        let plain = b"HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{\"Children\":[]}";
        assert_eq!(
            extract_http_json_body(plain).as_deref(),
            Some("{\"Children\":[]}")
        );

        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n8\r\n{\"Childr\r\n7\r\nen\":[]}\r\n0\r\n\r\n";
        assert_eq!(
            extract_http_json_body(chunked).as_deref(),
            Some("{\"Children\":[]}")
        );

        let err_500 = b"HTTP/1.1 500 Internal Server Error\r\n\r\n{\"error\":true}";
        assert!(extract_http_json_body(err_500).is_none());

        let broken_chunk = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nZZ\r\nbad\r\n";
        assert!(extract_http_json_body(broken_chunk).is_none());
    }
}
