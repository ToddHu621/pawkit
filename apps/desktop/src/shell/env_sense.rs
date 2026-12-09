//! 环境感知的宿主入口，覆盖桌面会话、全屏避让和系统媒体。

mod activity;
mod avoidance;
pub(crate) mod perch;
mod fullscreen;
mod media;

pub use activity::{display_powered_off, mark_display_active, screen_locked, user_idle_seconds};
#[cfg(windows)]
pub(crate) use avoidance::foreground_overlaps_top_capsule;
pub(crate) use avoidance::{
    avoidance_exe_name, is_avoidance_browser, running_avoidance_apps, same_avoidance_app,
    AvoidanceApp,
};
pub use fullscreen::{foreground_app_info, foreground_is_fullscreen, ForegroundAppInfo};
#[cfg(windows)]
pub use fullscreen::{fullscreen_covering_stage, query_process_exe_name};
pub use media::{
    is_likely_video_title_or_source, live_spectrum_bands, sync_spectrum_demand, MediaSenseService,
    MediaSourceInfo,
};
pub use pawkit_core::media::{
    snapshots_meaningfully_equal, MediaPlaybackState, MediaSnapshot, MediaThumbnail, MediaTransport,
};
pub use pawkit_core::net::{
    build_http_agents, build_http_agents_for_url, parse_proxy_server_str, system_proxy_url,
};

/// 判断某个进程名是否属于桌面壁纸引擎，避免点击桌面时误判为全屏游戏而把进宝藏起来。
pub fn is_desktop_wallpaper_process(exe_name: &str) -> bool {
    matches!(
        exe_name.trim().to_ascii_lowercase().as_str(),
        "explorer.exe"
            | "wallpaper32.exe"
            | "wallpaper64.exe"
            | "ui32.exe"
            | "lively.exe"
            | "livelywpf.exe"
            | "mpv.exe" // Lively 桌面背景子进程仅在无边框壁纸层时由类名进一步保护，此处不盲排除独立播放器
    ) && !exe_name.eq_ignore_ascii_case("mpv.exe")
}

/// Tests whether the foreground window overlaps the top capsule.
#[inline]
pub fn rect_overlaps_top_zone(
    win_rect: (i32, i32, i32, i32),
    zone_rect: (i32, i32, i32, i32),
) -> bool {
    let (wl, wt, wr, wb) = win_rect;
    let (zl, zt, zr, zb) = zone_rect;
    wr > wl && wb > wt && zr > zl && zb > zt && wl < zr && wr > zl && wt < zb && wb > zt
}
