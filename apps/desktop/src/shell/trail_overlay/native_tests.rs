//! Opt-in smoke test with disposable, non-activating Win32 windows on an interactive desktop.
use super::*;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{FILETIME, HWND};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetGuiResources, GetProcessTimes, GR_GDIOBJECTS, GR_USEROBJECTS,
};
use windows::Win32::UI::WindowsAndMessaging::*;

struct Fixture(HWND);
impl Fixture {
    fn open() -> Self {
        let h = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                w!("STATIC"),
                w!("Pawkit 窗沿测试"),
                WS_OVERLAPPEDWINDOW,
                320,
                240,
                460,
                140,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        };
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        Self(h)
    }
    fn id(&self) -> TrailHost {
        TrailHost::Window {
            handle: self.0 .0 as isize,
            process: std::process::id(),
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

fn resources() -> [u32; 2] {
    unsafe {
        [
            GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS),
            GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS),
        ]
    }
}
fn process_millis() -> f64 {
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
        .unwrap();
    }
    let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
    (ticks(kernel) + ticks(user)) as f64 / 10_000.0
}

fn observe(trails: &mut TrailOverlay, style: TrailStyle, elapsed: Duration) -> f64 {
    let start = Instant::now();
    let cpu = process_millis();
    while start.elapsed() < elapsed {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        assert!(!trails.sync(
            style,
            false,
            false,
            false,
            30.0 + start.elapsed().as_secs_f64()
        ));
        std::thread::sleep(Duration::from_millis(10));
    }
    process_millis() - cpu
}
fn plant(trails: &mut TrailOverlay, host: TrailHost, style: TrailStyle) {
    trails.segment(
        host,
        TrailSurface::Top,
        [28., 0.],
        [185., 0.],
        style,
        1.,
        0.,
        false,
        false,
    );
    trails.break_path();
}

#[test]
#[ignore = "opens disposable Win32 windows on the interactive desktop"]
fn native_hosts_release_resources_and_settle_without_repainting() {
    let style = TrailStyle {
        garden: true,
        paws: false,
    };
    let mut trails = TrailOverlay::default();
    // Warm OS class registration and process-wide caches before taking resource counts.
    let warm = Fixture::open();
    plant(&mut trails, warm.id(), style);
    observe(&mut trails, style, Duration::from_millis(80));
    assert!(trails.test_uploads() > 0);
    drop(warm);
    let off_cpu = observe(&mut trails, Default::default(), Duration::from_millis(1250));
    let before = resources();
    let hosts: Vec<_> = (0..20).map(|_| Fixture::open()).collect();
    for h in &hosts {
        plant(&mut trails, h.id(), style);
    }
    observe(&mut trails, style, Duration::from_millis(80));
    assert_eq!(trails.hosts.len(), hosts.len());
    let painted = trails.test_uploads();
    let on_cpu = observe(&mut trails, style, Duration::from_millis(1250));
    assert_eq!(
        trails.test_uploads(),
        painted,
        "static garden uploaded more pixels"
    );

    // This in-process fixture deliberately exercises polling fallback even when hooks skip our PID.
    unsafe {
        let _ = ShowWindow(hosts[0].0, SW_MINIMIZE);
    }
    observe(&mut trails, style, Duration::from_millis(1150));
    assert!(!trails.hosts.contains_key(&hosts[0].id()));
    assert_eq!(trails.hosts.len(), 19);
    unsafe {
        let _ = ShowWindow(hosts[0].0, SW_SHOWNOACTIVATE);
    }
    observe(&mut trails, style, Duration::from_millis(120));
    assert!(!trails.hosts.contains_key(&hosts[0].id()));
    drop(hosts);
    observe(&mut trails, style, Duration::from_millis(1200));
    assert!(trails.hosts.is_empty());
    let after = resources();
    println!("20 hosts released. GDI/USER {before:?} -> {after:?}; stationary uploads 0; CPU ms per 1.25s off {off_cpu:.1}, on {on_cpu:.1}");
    assert!(
        after[0] <= before[0] + 1 && after[1] <= before[1] + 1,
        "{before:?} -> {after:?}"
    );
}

#[test]
#[ignore = "opens a disposable Win32 window on the interactive desktop"]
fn hidden_window_reopens_without_its_previous_garden_or_pawprints() {
    let style = TrailStyle {
        garden: true,
        paws: true,
    };
    let mut trails = TrailOverlay::default();
    let window = Fixture::open();
    let id = window.id();
    trails.segment(
        id,
        TrailSurface::Top,
        [28., 0.],
        [185., 0.],
        style,
        1.,
        30.,
        true,
        false,
    );
    observe(&mut trails, style, Duration::from_millis(80));
    assert!(trails.hosts.contains_key(&id));
    assert_eq!(trails.next_print_expiry(), Some(38.));

    unsafe {
        let _ = ShowWindow(window.0, SW_HIDE);
    }
    observe(&mut trails, style, Duration::from_millis(1150));
    assert!(!trails.hosts.contains_key(&id));
    let uploads = trails.test_uploads();

    unsafe {
        let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
    }
    observe(&mut trails, style, Duration::from_millis(120));
    assert!(!trails.hosts.contains_key(&id));
    assert_eq!(trails.test_uploads(), uploads);
}
