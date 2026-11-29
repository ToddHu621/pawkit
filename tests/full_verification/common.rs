//! 集成验收测试公共导入与辅助函数。
#![allow(unused_imports)]

pub(crate) use chrono::{Local, TimeZone};
pub(crate) use eframe::egui;
pub(crate) use pawkit::assist::mail_otp::MailStatusSnapshot;
pub(crate) use pawkit::assist::safe_clipboard::SafeClipboardService;
pub(crate) use pawkit::assist::{BtDevice, BtDeviceKind, MessengerClient, UnreadItem};
pub(crate) use pawkit::care::{CompanionTrigger, HealthAndCareRuntime, Pomodoro, WeatherPairSnapshot};
pub(crate) use pawkit::config::{
    Activity, AssetPaths, DailyState, Personality, Settings, SittingAction, TodoItem,
};
pub(crate) use pawkit::pet::behavior::{Behavior, Phase, StageEvaluator};
pub(crate) use pawkit::pet::jb6_book::{Jb6Atlas, FRAME_BYTES};
pub(crate) use pawkit::share_card::generate_daily_companion_card;
pub(crate) use pawkit::shell::env_sense::MediaSnapshot;
pub(crate) use pawkit::ui::settings_view::SettingsBookUi;
pub(crate) use pawkit::ui::stage_view::{
    recommended_repaint_interval, ActiveDrawer, BubbleAction, SpeechBubble, StageRenderer,
};
pub(crate) use std::collections::HashSet;
pub(crate) use std::sync::Mutex;
pub(crate) use std::time::{Duration, Instant};

pub(crate) static PEEKO_DATA_DIR_LOCK: Mutex<()> = Mutex::new(());

pub(crate) struct RestorePeekoDataDir(Option<std::ffi::OsString>);

impl RestorePeekoDataDir {
    pub(crate) fn set(path: &std::path::Path) -> Self {
        let old = std::env::var_os("PEEKO_DATA_DIR");
        std::env::set_var("PEEKO_DATA_DIR", path);
        Self(old)
    }
}

impl Drop for RestorePeekoDataDir {
    fn drop(&mut self) {
        match self.0.take() {
            Some(value) => std::env::set_var("PEEKO_DATA_DIR", value),
            None => std::env::remove_var("PEEKO_DATA_DIR"),
        }
    }
}

pub(crate) fn pixel_diff(a: &[u8; FRAME_BYTES], b: &[u8; FRAME_BYTES]) -> f64 {
    let mut sum: u64 = 0;
    for i in 0..FRAME_BYTES {
        sum += (a[i] as i32 - b[i] as i32).unsigned_abs() as u64;
    }
    sum as f64 / FRAME_BYTES as f64
}

pub(crate) fn workbench_tab_strip(frame: &egui::FullOutput, panel: egui::Rect, _ctx: &egui::Context) -> egui::Rect {
    fn find(shape: &egui::Shape, panel: egui::Rect) -> Option<egui::Rect> {
        match shape {
            egui::Shape::Rect(rect)
                if rect.fill == egui::Color32::TRANSPARENT
                    && rect.stroke.width == 0.0
                    && panel.expand(1.5).contains_rect(rect.rect)
                    && (panel.bottom() - rect.rect.bottom()).abs() < 22.0
                    && (8.0..=22.0).contains(&rect.rect.height())
                    && rect.rect.width() >= 28.0 =>
            {
                Some(rect.rect)
            }
            egui::Shape::Vec(children) => children.iter().find_map(|shape| find(shape, panel)),
            _ => None,
        }
    }

    frame
        .shapes
        .iter()
        .find_map(|shape| find(&shape.shape, panel))
        .expect("应渲染底部弹簧页码条")
}

pub(crate) fn workbench_tab_point(
    _frame: &egui::FullOutput,
    _ctx: &egui::Context,
    strip: egui::Rect,
    tabs: &[pawkit::config::PawTab],
    active_tab: pawkit::config::PawTab,
    tab: pawkit::config::PawTab,
) -> egui::Pos2 {
    let visual_pages = pawkit::ui::paw_panel::build_visual_pages(tabs, None, active_tab);
    let target_idx = visual_pages
        .iter()
        .position(|vp| vp.contains(tab))
        .expect("目标页签应映射至对应视觉页");
    let count = visual_pages.len().max(1) as f32;
    let total_w = (strip.width() - 8.0).max(20.0);
    let cell_pitch = total_w / count;
    egui::pos2(
        strip.center().x - total_w * 0.5 + (target_idx as f32 + 0.5) * cell_pitch,
        strip.center().y,
    )
}

pub(crate) fn qq_icon_is_visible(ctx: &egui::Context, output: &egui::FullOutput, bounds: egui::Rect) -> bool {
    let texture = ctx.data(|data| {
        data.get_temp::<egui::TextureHandle>(egui::Id::new("peeko-qq-client-icon"))
    });
    texture.is_some_and(|texture| {
        output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Mesh(mesh)
                if mesh.texture_id == texture.id()
                    && bounds.contains_rect(mesh.calc_bounds())
                    && mesh.vertices.iter().all(|v| {
                        v.color.a() > 0 && v.color == egui::Color32::from_white_alpha(v.color.a())
                    }))
        })
    })
}

pub(crate) fn unread_dot_count(output: &egui::FullOutput) -> usize {
    output.shapes.iter().filter(|shape| matches!(
        &shape.shape,
        egui::Shape::Circle(circle) if circle.fill == egui::Color32::from_rgb(255, 59, 48)
    )).count()
}

pub(crate) fn test_collect_texts_rec(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
    match shape {
        egui::epaint::Shape::Text(ts) => {
            out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
        }
        egui::epaint::Shape::Vec(v) => {
            for s in v {
                test_collect_texts_rec(s, out);
            }
        }
        _ => {}
    }
}
