//! 歌词解析、本地/可选联网查找与时间轴同步服务：
//! - 支持标准 LRC 解析（含双语同时间戳合并、`[offset:...]` 标签与纯文本降级）；
//! - 显式区分 `SyncState`（Synced / UnsyncedOnly / Instrumental / NoProgress / Disabled / Unavailable）；
//! - 联网查词与译文严格受 `LyricsConfig::network_enabled` 控制，关闭时 0 网络请求、0 后台空转。

mod cache;
mod matching;
mod model;
mod parser;
mod providers;
mod service;
#[cfg(test)]
mod tests;

pub use cache::find_local_lrc;
pub use model::{
    plugin_meta, FetchError, LyricLine, LyricWord, LyricsConfig, LyricsDoc, LyricsSnapshot,
    SyncState,
};
pub use parser::{parse_lrc, parse_plain};
pub use service::LyricsService;
