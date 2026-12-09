//! 纯 Rust 原生 2.4GHz HID 外设只读电量协议库与 AirPods BLE 广播解析。

pub mod airpods;
pub mod protocols;
pub mod reader;

pub use airpods::{
    fast_pair_consistent_with_hfp, parse_apple_continuity_airpods, parse_google_fast_pair_battery,
    AirPodsBattery, TwsBattery,
};
pub use protocols::{HidBatteryReading, HidProtocolKind};
pub use reader::{HidBatteryWorker, HidTarget, MAX_CONCURRENT_HID_READS};
