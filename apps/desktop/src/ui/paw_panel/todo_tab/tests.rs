use super::*;
use crate::config::DesktopSkinPreset;

static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct TempDataDirGuard {
    _lock: std::sync::MutexGuard<'static, ()>,
    prev: Option<std::ffi::OsString>,
    dir: std::path::PathBuf,
}

impl TempDataDirGuard {
    fn new(tag: &str) -> Self {
        let lock = ENV_LOCK.lock().unwrap_or_else(|err| err.into_inner());
        let prev = std::env::var_os("PEEKO_DATA_DIR");
        let dir = std::env::temp_dir().join(format!(
            "pawkit-todo-redesign-test-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("PEEKO_DATA_DIR", &dir);
        Self { _lock: lock, prev, dir }
    }
}

impl Drop for TempDataDirGuard {
    fn drop(&mut self) {
        match &self.prev {
            Some(value) => std::env::set_var("PEEKO_DATA_DIR", value),
            None => std::env::remove_var("PEEKO_DATA_DIR"),
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn key_press(key: Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
    match shape {
        egui::Shape::Text(t) => out.push((t.galley.text().to_owned(), t.visual_bounding_rect())),
        egui::Shape::Vec(list) => {
            for item in list {
                collect_texts(item, out);
            }
        }
        _ => {}
    }
}

fn flatten_shapes<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
    match shape {
        egui::Shape::Vec(list) => {
            for item in list {
                flatten_shapes(item, out);
            }
        }
        other => out.push(other),
    }
}

struct TodoHarness {
    _env: TempDataDirGuard,
    ctx: egui::Context,
    state: PawPanelState,
    settings: Settings,
    daily: DailyState,
    weather: WeatherPairSnapshot,
    clip_svc: SafeClipboardService,
    bag: PawBagSummary,
    now: DateTime<Local>,
}

impl TodoHarness {
    fn new(tag: &str) -> Self {
        let env = TempDataDirGuard::new(tag);
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let mut settings = Settings::default();
        settings.paw_reduce_motion = true;
        Self {
            _env: env,
            ctx,
            state: PawPanelState::default(),
            settings,
            daily: DailyState::default(),
            weather: WeatherPairSnapshot::default(),
            clip_svc: SafeClipboardService::start(false, || {}),
            bag: PawBagSummary {
                icon: PawBagIcon::Paw,
                has_more_dot: false,
                hover_tooltip: String::new(),
                items: Vec::new(),
            },
            now: Local::now(),
        }
    }

    fn frame_out(&mut self, events: Vec<egui::Event>) -> (bool, egui::FullOutput) {
        let mut writing = false;
        let skin = crate::ui::theme::DesktopSkinPalette::resolve(
            self.settings.desktop_skin,
            10 * 60,
            self.settings.desktop_skin == DesktopSkinPreset::ClassicBlack,
        );
        set_desktop_skin(&self.ctx, skin);
        set_active_drawer_scale(&self.ctx, 1.0);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 220.0))),
            focused: true,
            events,
            ..Default::default()
        };
        let output = self.ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut body = PawPanelBodyData {
                    now: self.now,
                    settings: &self.settings,
                    daily: &mut self.daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 0.0,
                    weather: &self.weather,
                    clip_svc: &self.clip_svc,
                    recent_otps: &[],
                    media: None,
                    lyrics: None,
                    calendar: None,
                    bag: &self.bag,
                    unreads_count: 0,
                };
                writing = self.state.render_tab_todo(ui, &mut body);
            });
        });
        (writing, output)
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> bool {
        self.frame_out(events).0
    }

    fn click(&mut self, pos: Pos2) -> (bool, egui::FullOutput) {
        self.frame_out(vec![egui::Event::PointerMoved(pos)]);
        self.frame_out(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        self.frame_out(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ])
    }

    fn texts(&self, output: &egui::FullOutput) -> Vec<(String, Rect)> {
        let mut texts = Vec::new();
        for cs in &output.shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        texts
    }

    fn find_text(&self, output: &egui::FullOutput, label: &str) -> Rect {
        self.texts(output)
            .into_iter()
            .find(|(t, _)| t == label)
            .map(|(_, r)| r)
            .unwrap_or_else(|| {
                panic!(
                    "missing text {label:?}; visible={:?}",
                    self.texts(output)
                )
            })
    }

    fn focused(&self) -> Option<Id> {
        self.ctx.memory(|m| m.focused())
    }
}

#[test]
fn todo_add_inline_input_submits_on_enter_with_single_day_mask_and_respects_ime() {
    let mut h = TodoHarness::new("add");
    let (writing, out) = h.frame_out(vec![]);
    assert!(!writing);
    let hint_rect = h.find_text(&out, "写下第一件事...");
    let _ = h.find_text(&out, "今天还没有待办");

    // 点击首行输入栏聚焦
    let (writing, _) = h.click(hint_rect.center());
    assert!(writing);
    let focused = h.focused().expect("row 1 input should be focused");

    // Frame N: preedit + Enter 不得提交
    assert!(h.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Enabled),
        egui::Event::Ime(egui::ImeEvent::Preedit("kaihui".into())),
        key_press(Key::Enter),
    ]));
    assert!(h.daily.todos.is_empty());
    assert_eq!(h.focused(), Some(focused));

    // Frame N+1: 候选词确认提交文本，保持焦点且不入库
    assert!(h.frame(vec![
        key_press(Key::Enter),
        egui::Event::Ime(egui::ImeEvent::Commit("开会".into())),
        egui::Event::Ime(egui::ImeEvent::Disabled),
    ]));
    assert_eq!(h.state.todo_draft, "开会");
    assert!(h.daily.todos.is_empty());
    assert_eq!(h.focused(), Some(focused));

    // Frame N+2: 普通回车立刻添加单次任务（repeat_mask == 0）并保持输入焦点便于连续录入
    let (writing, _out) = h.frame_out(vec![key_press(Key::Enter)]);
    assert!(writing);
    assert_eq!(h.daily.todos.len(), 1);
    assert_eq!(h.daily.todos[0].text, "开会");
    assert_eq!(h.daily.todos[0].repeat_mask, 0);
    assert!(h.state.todo_draft.is_empty());
    assert_eq!(h.focused(), Some(focused));
    let (_, out) = h.frame_out(vec![]);
    let _ = h.find_text(&out, "添加一条待办...");
    let _ = h.find_text(&out, "开会");
    assert!(out
        .shapes
        .iter()
        .all(|s| !matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "今天还没有待办")));

    // 按 Esc 失焦退出文本编辑
    assert!(!h.frame(vec![key_press(Key::Escape)]));
}

#[test]
fn todo_checkbox_toggles_and_sinks_completed_items_to_bottom() {
    let mut h = TodoHarness::new("sink");
    h.daily.todos.push(TodoItem::new("核对项目进度".into(), 0));
    h.daily.todos.push(TodoItem::new("柴犬角色创作".into(), 0));
    h.daily.todos.push(TodoItem::new("部署代码".into(), 0));

    let (_, out) = h.frame_out(vec![]);
    let r0 = h.find_text(&out, "核对项目进度");
    let r1 = h.find_text(&out, "柴犬角色创作");
    let r2 = h.find_text(&out, "部署代码");
    assert!(r0.center().y < r1.center().y && r1.center().y < r2.center().y);

    // 点击第 1 项左侧复选框位置 -> 标记完成并沉至列表底部
    let check_pos = Pos2::new(r0.left() - 16.0, r0.center().y);
    h.click(check_pos);
    assert!(h.daily.todos[0].done_once);

    let (_, out) = h.frame_out(vec![]);
    let done_r = h.find_text(&out, "核对项目进度");
    let active1_r = h.find_text(&out, "柴犬角色创作");
    let active2_r = h.find_text(&out, "部署代码");
    assert!(
        active1_r.center().y < active2_r.center().y
            && active2_r.center().y < done_r.center().y,
        "已完成项应沉到列表底部: active1={active1_r:?}, active2={active2_r:?}, done={done_r:?}"
    );

    // 再次点击复选框取消完成 -> 恢复原始相对位置
    h.click(Pos2::new(done_r.left() - 16.0, done_r.center().y));
    assert!(!h.daily.todos[0].done_once);
    let (_, out) = h.frame_out(vec![]);
    let restored_r = h.find_text(&out, "核对项目进度");
    let next_r = h.find_text(&out, "柴犬角色创作");
    assert!(restored_r.center().y < next_r.center().y);
}

#[test]
fn todo_row_more_menu_edits_inline_with_ime_and_removes_task() {
    let mut h = TodoHarness::new("menu");
    // 使用每日掩码（含周末），避免测试在周六/周日运行时被工作日过滤
    h.daily.todos.push(TodoItem::new("买菜".into(), 0b0111_1111));
    h.daily.todos.push(TodoItem::new("取快递".into(), 0));

    let (_, out) = h.frame_out(vec![]);
    let row0_text = h.find_text(&out, "买菜");
    // 行末「⋯」位于容器右侧约 360 - 8 (panel margin) - 16 附近
    let more_pos = Pos2::new(336.0, row0_text.center().y);
    h.click(more_pos);
    let (_, out) = h.frame_out(vec![]);
    let edit_btn = h.find_text(&out, "编辑");
    let _remove_btn = h.find_text(&out, "移除");

    // 点击「编辑」进入行内编辑态
    let (writing, _) = h.click(edit_btn.center());
    assert!(writing);
    assert!(h.frame(vec![]));
    let focused = h.focused().expect("inline edit input should be focused");

    // Frame N: preedit + Enter 不得保存
    assert!(h.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Enabled),
        egui::Event::Ime(egui::ImeEvent::Preedit("zuofan".into())),
        key_press(Key::Enter),
    ]));
    assert_eq!(h.daily.todos[0].text, "买菜");
    assert_eq!(h.focused(), Some(focused));

    // Frame N+1: 候选词确认后保持焦点且不立即保存
    assert!(h.frame(vec![
        key_press(Key::Enter),
        egui::Event::Ime(egui::ImeEvent::Commit("做饭".into())),
        egui::Event::Ime(egui::ImeEvent::Disabled),
    ]));
    assert_eq!(h.daily.todos[0].text, "买菜");
    assert_eq!(h.focused(), Some(focused));

    // Frame N+2: 普通回车保存重命名并保留原重复掩码
    assert!(!h.frame(vec![key_press(Key::Enter)]));
    assert_eq!(h.daily.todos[0].text, "买菜做饭");
    assert_eq!(h.daily.todos[0].repeat_mask, 0b0111_1111);

    // 打开第 2 项的「⋯」菜单并点击「移除」
    let (_, out) = h.frame_out(vec![]);
    let row1_text = h.find_text(&out, "取快递");
    h.click(Pos2::new(336.0, row1_text.center().y));
    let (_, out) = h.frame_out(vec![]);
    let remove_btn = h.find_text(&out, "移除");
    h.click(remove_btn.center());
    assert_eq!(h.daily.todos.len(), 1);
    assert_eq!(h.daily.todos[0].text, "买菜做饭");
}

#[test]
fn todo_ime_backspace_and_escape_preserve_prefix_and_editing() {
    let mut h = TodoHarness::new("keys");
    let (_, out) = h.frame_out(vec![]);
    let hint_rect = h.find_text(&out, "写下第一件事...");
    assert!(h.click(hint_rect.center()).0);

    assert!(h.frame(vec![egui::Event::Text("今天".into())]));
    assert_eq!(h.state.todo_draft, "今天");

    assert!(h.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Enabled),
        egui::Event::Ime(egui::ImeEvent::Preedit("kai".into())),
    ]));
    assert_eq!(h.state.todo_draft, "今天kai");

    // 组合态 Backspace 不得误删已提交前缀
    assert!(h.frame(vec![
        key_press(Key::Backspace),
        egui::Event::Ime(egui::ImeEvent::Preedit("ka".into())),
    ]));
    assert_eq!(h.state.todo_draft, "今天ka");

    // 组合态 Escape 不得退出编辑
    assert!(h.frame(vec![
        key_press(Key::Escape),
        egui::Event::Ime(egui::ImeEvent::Preedit(String::new())),
        egui::Event::Ime(egui::ImeEvent::Disabled),
    ]));
    assert_eq!(h.state.todo_draft, "今天");

    // 结束组合后普通 Backspace 与 Escape 恢复正常
    assert!(h.frame(vec![key_press(Key::Backspace)]));
    assert_eq!(h.state.todo_draft, "今");
    assert!(!h.frame(vec![key_press(Key::Escape)]));
}

#[test]
fn todo_ime_backspace_same_frame_disabled_and_no_empty_preedit_preserves_committed_text() {
    let mut h = TodoHarness::new("ime-backspace-sogou");
    let (_, out) = h.frame_out(vec![]);
    let hint_rect = h.find_text(&out, "写下第一件事...");
    assert!(h.click(hint_rect.center()).0);

    // 先提交完整中文前缀
    assert!(h.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Enabled),
        egui::Event::Ime(egui::ImeEvent::Preedit("xichuangdanhebeitao".into())),
    ]));
    assert!(h.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Commit("洗床单和被套".into())),
        egui::Event::Ime(egui::ImeEvent::Disabled),
    ]));
    assert_eq!(h.state.todo_draft, "洗床单和被套");

    // 1. 组合态输入拼音 "bin"，随后同帧收到 Backspace + Disabled（无 Preedit("")）：
    // 必须仅清除未提交拼音 "bin"，完整保留已提交前缀 "洗床单和被套"
    assert!(h.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Enabled),
        egui::Event::Ime(egui::ImeEvent::Preedit("bin".into())),
    ]));
    assert_eq!(h.state.todo_draft, "洗床单和被套bin");
    assert!(h.frame(vec![
        key_press(Key::Backspace),
        egui::Event::Ime(egui::ImeEvent::Disabled),
    ]));
    assert_eq!(h.state.todo_draft, "洗床单和被套");

    // 2. 组合态逐字退格至最后一个拼音并伴随 Preedit("") + Backspace + Disabled：
    // 不得误删已提交中文末字「套」
    assert!(h.frame(vec![
        egui::Event::Ime(egui::ImeEvent::Enabled),
        egui::Event::Ime(egui::ImeEvent::Preedit("bi".into())),
    ]));
    assert_eq!(h.state.todo_draft, "洗床单和被套bi");
    assert!(h.frame(vec![
        key_press(Key::Backspace),
        egui::Event::Ime(egui::ImeEvent::Preedit("b".into())),
    ]));
    assert_eq!(h.state.todo_draft, "洗床单和被套b");
    assert!(h.frame(vec![
        key_press(Key::Backspace),
        egui::Event::Ime(egui::ImeEvent::Preedit(String::new())),
        egui::Event::Ime(egui::ImeEvent::Disabled),
    ]));
    assert_eq!(h.state.todo_draft, "洗床单和被套");

    // 3. 无前置 Enabled 时直接 Preedit("bin") -> Disabled（无 Preedit("")），仍应只删预编辑
    assert!(h.frame(vec![egui::Event::Ime(egui::ImeEvent::Preedit(
        "bin".into(),
    ))]));
    assert_eq!(h.state.todo_draft, "洗床单和被套bin");
    assert!(h.frame(vec![egui::Event::Ime(egui::ImeEvent::Disabled)]));
    assert_eq!(h.state.todo_draft, "洗床单和被套");

    // 4. 即使处于非组合态，同帧 Disabled + Backspace 也不得泄漏 Backspace
    assert!(h.frame(vec![
        key_press(Key::Backspace),
        egui::Event::Ime(egui::ImeEvent::Disabled),
    ]));
    assert_eq!(h.state.todo_draft, "洗床单和被套");

    // 5. IME 彻底结束后的普通 Backspace 应正常删除「套」
    assert!(h.frame(vec![key_press(Key::Backspace)]));
    assert_eq!(h.state.todo_draft, "洗床单和被");
}

#[test]
fn todo_single_column_zero_overflow_and_opaque_strokes_across_skins() {
    for preset in [
        DesktopSkinPreset::ClassicBlack,
        DesktopSkinPreset::FluidCloud,
        DesktopSkinPreset::MochaNight,
        DesktopSkinPreset::WarmPorcelain,
        DesktopSkinPreset::MistMica,
    ] {
        let mut h = TodoHarness::new("skins");
        h.settings.desktop_skin = preset;
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 220.0));

        // 1. 空态检查：零越界 + 所有 22..360 矩形描边不透明且 >= 1px
        let (_, empty_out) = h.frame_out(vec![]);
        let mut flat = Vec::new();
        for cs in &empty_out.shapes {
            flatten_shapes(&cs.shape, &mut flat);
        }
        for shape in &flat {
            if let egui::Shape::Rect(r) = shape {
                if r.stroke.width > 0.0 && r.rect.width() >= 22.0 && r.rect.width() < 360.0 {
                    assert!(
                        r.stroke.width >= 0.99 && r.stroke.color.a() == 255,
                        "{preset:?} 空态矩形描边须 >= 1px 且不透明: rect={:?} stroke={:?}",
                        r.rect,
                        r.stroke
                    );
                }
            }
        }
        for (txt, rect) in h.texts(&empty_out) {
            if txt.is_empty() {
                continue;
            }
            assert!(
                bounds.expand(1.0).contains_rect(rect),
                "{preset:?} 空态文本 {txt:?} 越界: {rect:?}"
            );
        }

        // 2. 单列列表态（含长标题、悬停态、菜单展开态、已完成项）
        h.daily.todos.push(TodoItem::new("核对项目进度与极长单行待办标题溢出回归验证任务".into(), 0));
        h.daily.todos.push(TodoItem::new("柴犬角色创作".into(), 0));
        let mut done_item = TodoItem::new("部署代码".into(), 0);
        done_item.done_once = true;
        h.daily.todos.push(done_item);

        let (_, list_out) = h.frame_out(vec![]);
        let r1 = h.find_text(&list_out, "柴犬角色创作");
        let r2 = h.find_text(&list_out, "部署代码");
        assert!(
            (r1.left() - r2.left()).abs() <= 1.5,
            "{preset:?} 单列任务标题应左对齐: r1={r1:?}, r2={r2:?}"
        );

        // 悬停第 2 行并检查不透明描边与零越界
        let (_, hover_out) = h.frame_out(vec![egui::Event::PointerMoved(r1.center())]);
        let mut flat = Vec::new();
        for cs in &hover_out.shapes {
            flatten_shapes(&cs.shape, &mut flat);
        }
        for shape in &flat {
            if let egui::Shape::Rect(r) = shape {
                if r.stroke.width > 0.0 && r.rect.width() >= 22.0 && r.rect.width() < 360.0 {
                    assert!(
                        r.stroke.width >= 0.99 && r.stroke.color.a() == 255,
                        "{preset:?} 列表态矩形描边须 >= 1px 且不透明: rect={:?} stroke={:?}",
                        r.rect,
                        r.stroke
                    );
                }
            }
        }
        for (txt, rect) in h.texts(&hover_out) {
            if txt.is_empty() {
                continue;
            }
            assert!(
                bounds.expand(1.0).contains_rect(rect),
                "{preset:?} 列表文本 {txt:?} 越界: {rect:?}"
            );
        }
    }
}

#[test]
fn todo_unified_scheduler_sets_repeat_and_shows_other_day_tasks_for_editing() {
    use chrono::TimeZone;

    let mut h = TodoHarness::new("unified-scheduler-other-day");
    h.now = chrono::Local
        .with_ymd_and_hms(2026, 11, 30, 10, 0, 0)
        .unwrap(); // 周一 10:00

    // 1. 空态无任何硬编码模板按钮
    let (_, empty_out) = h.frame_out(vec![]);
    let _ = h.find_text(&empty_out, "今天还没有待办");
    let visible_empty: Vec<String> = h.texts(&empty_out).into_iter().map(|(t, _)| t).collect();
    assert!(!visible_empty.iter().any(|t| t.contains("上下班打卡")));
    assert!(!visible_empty.iter().any(|t| t.contains("周五交周报")));
    assert!(!visible_empty.iter().any(|t| t == "模板"));

    // 2. 在爪垫面板展开统一定时与重复配置卡：选择「五」+「18:00」+ 手动勾选「每15分催」
    h.state.todo_time_open = true;
    let (_, sched_out) = h.frame_out(vec![]);
    let fri_btn = h.find_text(&sched_out, "五");
    h.click(fri_btn.center());
    assert_eq!(h.state.todo_repeat_mask, 0b0001_0000);

    let (_, sched_out) = h.frame_out(vec![]);
    let p_1800 = h.find_text(&sched_out, "18:00");
    h.click(p_1800.center());
    assert_eq!(h.state.todo_remind_time, "18:00");
    assert!(!h.state.todo_nag, "选择时刻默认只提醒一次，不得强制开启催办");

    let (_, sched_out) = h.frame_out(vec![]);
    let nag_btn = h.find_text(&sched_out, "每15分催");
    h.click(nag_btn.center());
    assert!(h.state.todo_nag);

    let (_, out) = h.frame_out(vec![]);
    let hint_rect = h.find_text(&out, "写下第一件事...");
    h.click(hint_rect.center());
    let _ = h.frame(vec![egui::Event::Text("交周报".into())]);
    let _ = h.frame(vec![key_press(Key::Enter)]);

    assert_eq!(h.daily.todos.len(), 1);
    assert_eq!(h.daily.todos[0].text, "交周报");
    assert_eq!(h.daily.todos[0].repeat_mask, 0b0001_0000);
    assert_eq!(h.daily.todos[0].remind_time.as_deref(), Some("18:00"));
    assert!(h.daily.todos[0].nag_until_done);
    assert_eq!(h.daily.todos[0].mute_remind_on, None);
    assert_eq!(h.state.todo_repeat_mask, 0);

    // 3. 周一视角下，周五重复项应展示在「其他日期（1）」区块中且可编辑改为工作日
    let (_, list_out) = h.frame_out(vec![]);
    let _ = h.find_text(&list_out, "其他日期（1）");
    let row_r = h.find_text(&list_out, "交周报");
    h.click(row_r.center());
    let (_, menu_out) = h.frame_out(vec![]);
    let edit_btn = h.find_text(&menu_out, "编辑");
    h.click(edit_btn.center());
    assert!(h.frame(vec![]));

    let (_, edit_out) = h.frame_out(vec![]);
    let workday_btn = h.find_text(&edit_out, "工作日");
    h.click(workday_btn.center());
    let (_, edit_out) = h.frame_out(vec![]);
    let save_btn = h.find_text(&edit_out, "保存");
    h.click(save_btn.center());

    assert_eq!(h.state.todo_composer, TodoComposer::Closed);
    assert_eq!(h.daily.todos[0].repeat_mask, 0b0001_1111);
    let (_, after_out) = h.frame_out(vec![]);
    assert!(
        !h.texts(&after_out).iter().any(|(t, _)| t.starts_with("其他日期")),
        "改为工作日后应直接归入今日列表"
    );
}

#[test]
fn todo_inline_scheduler_creates_and_edits_timed_nag_item_within_168pt_height() {
    use chrono::TimeZone;

    let mut h = TodoHarness::new("inline-scheduler");
    h.now = chrono::Local
        .with_ymd_and_hms(2026, 11, 30, 10, 0, 0)
        .unwrap(); // 周一 10:00
    assert_eq!(h.state.todo_panel_height(0), 168.0);
    assert_eq!(h.state.todo_panel_height(12), 168.0);

    // 1. 打开两行统一定时重复卡并检查全部皮肤零越界与不透明描边
    h.state.todo_time_open = true;
    let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 220.0));
    for preset in [
        DesktopSkinPreset::ClassicBlack,
        DesktopSkinPreset::FluidCloud,
        DesktopSkinPreset::MochaNight,
        DesktopSkinPreset::WarmPorcelain,
        DesktopSkinPreset::MistMica,
    ] {
        h.settings.desktop_skin = preset;
        let (_, sched_out) = h.frame_out(vec![]);
        let mut flat = Vec::new();
        for cs in &sched_out.shapes {
            flatten_shapes(&cs.shape, &mut flat);
        }
        for shape in &flat {
            if let egui::Shape::Rect(r) = shape {
                if r.stroke.width > 0.0 && r.rect.width() >= 22.0 && r.rect.width() < 360.0 {
                    assert!(
                        r.stroke.width >= 0.99 && r.stroke.color.a() == 255,
                        "{preset:?} 定时卡矩形描边须 >= 1px 且不透明: rect={:?} stroke={:?}",
                        r.rect,
                        r.stroke
                    );
                }
            }
        }
        for (txt, rect) in h.texts(&sched_out) {
            if !txt.is_empty() {
                assert!(
                    bounds.expand(1.0).contains_rect(rect),
                    "{preset:?} 定时卡文本 {txt:?} 越界: {rect:?}"
                );
            }
        }
    }

    // 2. 选择 18:00 快捷时刻（默认不强开催办），再手动开启「每15分催」并提交
    let (_, sched_out) = h.frame_out(vec![]);
    let p_1800 = h.find_text(&sched_out, "18:00");
    h.click(p_1800.center());
    assert_eq!(h.state.todo_remind_time, "18:00");
    assert!(!h.state.todo_nag);

    let (_, sched_out) = h.frame_out(vec![]);
    let nag_btn = h.find_text(&sched_out, "每15分催");
    h.click(nag_btn.center());
    assert!(h.state.todo_nag);

    let (_, out) = h.frame_out(vec![]);
    let hint_rect = h.find_text(&out, "写下第一件事...");
    h.click(hint_rect.center());
    let _ = h.frame(vec![egui::Event::Text("提交周报".into())]);
    let _ = h.frame(vec![key_press(Key::Enter)]);

    assert_eq!(h.daily.todos.len(), 1);
    assert_eq!(h.daily.todos[0].text, "提交周报");
    assert_eq!(h.daily.todos[0].remind_time.as_deref(), Some("18:00"));
    assert!(h.daily.todos[0].nag_until_done);
    assert_eq!(h.daily.todos[0].mute_remind_on, None);
    assert!(h.state.todo_remind_time.is_empty());
    assert!(!h.state.todo_nag);
    assert!(!h.state.todo_time_open);

    // 3. 18:05 时 18:00 任务应渲染「18:00·催」且零越界
    h.now = chrono::Local
        .with_ymd_and_hms(2026, 11, 30, 18, 5, 0)
        .unwrap();
    let (_, list_out) = h.frame_out(vec![]);
    let badge_r = h.find_text(&list_out, "18:00·催");
    assert!(bounds.expand(1.0).contains_rect(badge_r));

    // 4. 行内编辑修改定时时刻、关闭「每15分催」并切为工作日
    let row_r = h.find_text(&list_out, "提交周报");
    h.click(Pos2::new(336.0, row_r.center().y));
    let (_, menu_out) = h.frame_out(vec![]);
    let edit_btn = h.find_text(&menu_out, "编辑");
    h.click(edit_btn.center());
    assert!(h.frame(vec![]));
    if let TodoComposer::Edit {
        ref mut remind_time,
        ..
    } = h.state.todo_composer
    {
        *remind_time = "19:30".into();
    }
    let (_, edit_out) = h.frame_out(vec![]);
    let nag_chip = h.find_text(&edit_out, "每15分催");
    h.click(nag_chip.center());
    let (_, edit_out) = h.frame_out(vec![]);
    let workday_chip = h.find_text(&edit_out, "工作日");
    h.click(workday_chip.center());
    assert!(!h.frame(vec![key_press(Key::Enter)]));

    assert_eq!(h.daily.todos[0].remind_time.as_deref(), Some("19:30"));
    assert!(!h.daily.todos[0].nag_until_done);
    assert_eq!(h.daily.todos[0].repeat_mask, 0b0001_1111);
    assert_eq!(h.daily.todos[0].mute_remind_on, None);

    // 5. 18:05 新建已过时刻 09:00 的待办 -> 自动记录今日静音，不立刻补弹
    h.state.todo_draft = "晨间回顾".into();
    h.state.todo_remind_time = "09:00".into();
    let (_, out) = h.frame_out(vec![]);
    let input_r = h.find_text(&out, "晨间回顾");
    h.click(input_r.center());
    let _ = h.frame(vec![key_press(Key::Enter)]);
    assert_eq!(h.daily.todos.len(), 2);
    assert_eq!(
        h.daily.todos[1].mute_remind_on.as_deref(),
        Some("2026-11-30"),
        "新建早于当前时刻的待办应自动静音今日，避免立即补弹"
    );
}

#[test]
fn todo_header_without_templates_pill_preserves_centered_date_time_baseline() {
    use chrono::TimeZone;

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let settings = Settings {
        paw_reduce_motion: true,
        paw_treasure_bag_events: true,
        ..Default::default()
    };
    let bag = PawBagSummary {
        icon: PawBagIcon::Paw,
        has_more_dot: false,
        hover_tooltip: String::new(),
        items: Vec::new(),
    };
    let media = MediaSnapshot::default();
    let service = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
    let now = chrono::Local
        .with_ymd_and_hms(2026, 11, 25, 22, 3, 0)
        .unwrap();
    let mut panel = PawPanelState::default();

    let run_hdr = |panel: &mut PawPanelState,
                   tab: PawTab,
                   daily: &mut DailyState,
                   events: Vec<egui::Event>| {
        panel.active_tab = tab;
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let mut body = PawPanelBodyData {
                            now,
                            settings: &settings,
                            daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &service,
                            recent_otps: &[],
                            media: Some(&media),
                            lyrics: None,
                            calendar: None,
                            bag: &bag,
                            unreads_count: 0,
                        };
                        panel.render_workbench_header(
                            ui,
                            &PawTab::ALL,
                            &mut body,
                            &style,
                            true,
                            false,
                            &mut false,
                            &mut PawFrameOutput::default(),
                        );
                    });
            },
        )
    };

    let find_text_shape = |out: &egui::FullOutput, value: &str| {
        let mut flat = Vec::new();
        for cs in &out.shapes {
            flatten_shapes(&cs.shape, &mut flat);
        }
        flat.into_iter()
            .find_map(|shape| match shape {
                egui::Shape::Text(t) if t.galley.text() == value => {
                    Some((t.pos, t.visual_bounding_rect()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing header text {value:?}"))
    };

    let music_out = run_hdr(&mut panel, PawTab::Music, &mut daily, vec![]);
    let (ref_date_pos, _) = find_text_shape(&music_out, "11月25日 周三");
    let (ref_time_pos, _) = find_text_shape(&music_out, "22:03");

    let todo_out = run_hdr(&mut panel, PawTab::Todo, &mut daily, vec![]);
    let (todo_date_pos, _) = find_text_shape(&todo_out, "11月25日 周三");
    let (todo_time_pos, _) = find_text_shape(&todo_out, "22:03");

    assert_eq!(todo_date_pos, ref_date_pos);
    assert_eq!(todo_time_pos, ref_time_pos);

    let mut todo_texts = Vec::new();
    for cs in &todo_out.shapes {
        collect_texts(&cs.shape, &mut todo_texts);
    }
    assert!(
        !todo_texts.iter().any(|(t, _)| t == "模板"),
        "待办顶栏不应再显示硬编码「模板」按钮"
    );
}

#[test]
fn todo_invalid_hhmm_blocks_silent_schedule_wipe_on_add_and_edit() {
    let mut h = TodoHarness::new("invalid-hhmm-guard");

    // 1. 新增态：输入非法时刻 "25:99" 时回车，绝不静默丢弃时刻，而是展开定时栏并保持草稿
    h.state.todo_draft = "重要汇报".into();
    h.state.todo_remind_time = "25:99".into();
    h.state.todo_nag = true;
    h.state.todo_time_open = false;
    let (_, out) = h.frame_out(vec![]);
    let input_r = h.find_text(&out, "重要汇报");
    h.click(input_r.center());
    assert!(h.frame(vec![key_press(Key::Enter)]));
    assert!(h.daily.todos.is_empty(), "非法 HH:MM 不得直接提交并丢失定时设置");
    assert!(h.state.todo_time_open, "非法 HH:MM 应自动展开定时栏提示红框");
    assert_eq!(h.state.todo_draft, "重要汇报");

    // 修正为全角冒号 "09：30" 后在时间框按回车即可正常提交
    h.state.todo_remind_time = "09：30".into();
    let _ = h.frame(vec![key_press(Key::Enter)]);
    assert_eq!(h.daily.todos.len(), 1);
    assert_eq!(h.daily.todos[0].text, "重要汇报");
    assert_eq!(h.daily.todos[0].remind_time.as_deref(), Some("09:30"));
    assert!(h.daily.todos[0].nag_until_done);

    // 2. 行内编辑态：改成非法时刻 "09:30:extra"
    let (_, list_out) = h.frame_out(vec![]);
    let row_r = h.find_text(&list_out, "重要汇报");
    h.click(Pos2::new(336.0, row_r.center().y));
    let (_, menu_out) = h.frame_out(vec![]);
    let edit_btn = h.find_text(&menu_out, "编辑");
    h.click(edit_btn.center());
    assert!(h.frame(vec![]));

    if let TodoComposer::Edit {
        ref mut draft,
        ref mut remind_time,
        ..
    } = h.state.todo_composer
    {
        *draft = "重要汇报（已改名）".into();
        *remind_time = "09:30:extra".into();
    }
    // 按 Enter：保持编辑态不关闭，不覆盖原 09:30
    assert!(h.frame(vec![key_press(Key::Enter)]));
    assert!(matches!(h.state.todo_composer, TodoComposer::Edit { .. }));
    assert_eq!(h.daily.todos[0].remind_time.as_deref(), Some("09:30"));

    // 点击编辑卡外部区域（列表下方）：提交合法标题修改，同时保留原定时 "09:30" 与催办设置，绝不静默清空
    h.click(Pos2::new(40.0, 104.0));
    assert_eq!(h.state.todo_composer, TodoComposer::Closed);
    assert_eq!(h.daily.todos[0].text, "重要汇报（已改名）");
    assert_eq!(h.daily.todos[0].remind_time.as_deref(), Some("09:30"));
    assert!(h.daily.todos[0].nag_until_done);
}

#[test]
fn todo_two_rows_with_scheduler_bar_fit_cleanly_and_scrolled_menu_never_blocks_top_input() {
    let mut h = TodoHarness::new("two-row-fit-and-scroll-menu");
    h.daily.todos.push(TodoItem::new("第一项任务".into(), 0));
    h.daily.todos.push(TodoItem::new("第二项任务".into(), 0));
    h.state.todo_time_open = true;

    let (_, out) = h.frame_out(vec![egui::Event::PointerMoved(Pos2::new(180.0, 90.0))]);
    let r1 = h.find_text(&out, "第一项任务");
    let _ = h.find_text(&out, "工作日");
    let _ = h.find_text(&out, "每15分催");
    assert!(
        r1.bottom() <= 8.0 + BODY_HEIGHT + 0.5,
        "两行定时重复卡展开时首条任务必须完整容纳无裁剪: r1={r1:?}"
    );

    // 追加更多待办使列表可滚动，展开第 0 行菜单后向下滚动使第 0 行滚出顶部，点击顶部输入栏应正常关闭菜单并聚焦输入栏
    h.state.todo_time_open = false;
    for idx in 3..=7 {
        h.daily.todos.push(TodoItem::new(format!("第{idx}项任务"), 0));
    }
    let (_, list_out) = h.frame_out(vec![]);
    let first_r = h.find_text(&list_out, "第一项任务");
    h.click(Pos2::new(336.0, first_r.center().y));
    assert_eq!(h.state.todo_composer, TodoComposer::Menu { index: 0 });

    // 在列表区大幅向下滚动，使第 0 行滚到顶部输入栏所在 Y 区间
    let _ = h.frame(vec![
        egui::Event::PointerMoved(Pos2::new(180.0, 90.0)),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, -120.0),
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    let _ = h.frame(vec![]);

    // 点击顶部常驻输入栏 -> 必须关闭滚出视口的行菜单并聚焦输入栏
    let (writing, _) = h.click(Pos2::new(120.0, 14.0));
    assert_eq!(h.state.todo_composer, TodoComposer::Closed);
    assert!(writing);
}
