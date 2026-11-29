//! Windows 11 实时液态玻璃背景模糊（Windows.UI.Composition HostBackdropBrush）。
//!
//! 实现原理：
//! 单独维护一个无重定向位图、完全鼠标穿透、不入任务栏的合成底板窗口，
//! 始终紧贴在宿主透明 egui 窗口正下方，并用 `CompositionRoundedRectangleGeometry`
//! 精确裁剪到胶囊/百宝袋/抽屉的圆角轮廓——这样猫咪本体与透明天空区域零模糊泄漏，
//! 只有玻璃面板区域获得真实的 Windows 11 硬件实时磨砂模糊。

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassBlurPiece {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub radius: f32,
}

#[cfg(windows)]
mod win {
    use super::GlassBlurPiece;
    use windows::core::Interface;
    use windows::Foundation::Numerics::{Vector2, Vector3};
    use windows::System::DispatcherQueueController;
    use windows::UI::Composition::Desktop::DesktopWindowTarget;
    use windows::UI::Composition::{
        CompositionBrush, CompositionRoundedRectangleGeometry, Compositor, ContainerVisual,
        SpriteVisual, VisualCollection,
    };
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_HOSTBACKDROPBRUSH};
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, DeleteObject, SetWindowRgn, RGN_OR,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
    use windows::Win32::System::WinRT::{
        CreateDispatcherQueueController, DispatcherQueueOptions, RoInitialize, DQTAT_COM_NONE,
        DQTYPE_THREAD_CURRENT, RO_INIT_SINGLETHREADED,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindow, GetWindowLongPtrW,
        GetWindowRect, RegisterClassW, SetWindowPos, ShowWindow, GWL_EXSTYLE, GW_HWNDNEXT,
        HTTRANSPARENT, HWND_NOTOPMOST, HWND_TOPMOST, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, WINDOW_EX_STYLE, WM_MOUSEACTIVATE,
        WM_NCHITTEST, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    const CLIP_GRID: i32 = 8;

    unsafe extern "system" fn backdrop_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    fn create_backdrop_window() -> windows::core::Result<HWND> {
        static CLASS: std::sync::Once = std::sync::Once::new();
        let instance = unsafe { GetModuleHandleW(None)? };
        let class = windows::core::w!("PawkitGlassBackdrop");
        CLASS.call_once(|| unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(backdrop_proc),
                hInstance: instance.into(),
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&wc);
        });
        const WS_EX_NOREDIRECTIONBITMAP: WINDOW_EX_STYLE = WINDOW_EX_STYLE(0x0020_0000);
        unsafe {
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                class,
                windows::core::w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                instance,
                None,
            )
        }
    }

    fn clip_rects(pieces: &[GlassBlurPiece]) -> Vec<(i32, i32, i32, i32)> {
        let down = |v: f32| (v.floor() as i32).div_euclid(CLIP_GRID) * CLIP_GRID;
        let up = |v: f32| -((-(v.ceil() as i32)).div_euclid(CLIP_GRID) * CLIP_GRID);
        let mut rects: Vec<_> = pieces
            .iter()
            .filter(|p| p.w >= 1.0 && p.h >= 1.0)
            .map(|p| (down(p.x), down(p.y), up(p.x + p.w), up(p.y + p.h)))
            .collect();
        rects.sort_unstable();
        rects.dedup();
        rects
    }

    fn clip_to_pieces(
        hwnd: HWND,
        pieces: &[GlassBlurPiece],
        applied: &mut Option<Vec<(i32, i32, i32, i32)>>,
    ) {
        let rects = clip_rects(pieces);
        if applied.as_ref() == Some(&rects) {
            return;
        }
        unsafe {
            let all = CreateRectRgn(0, 0, 0, 0);
            if all.0.is_null() {
                return;
            }
            for &(l, t, r, b) in &rects {
                let part = CreateRectRgn(l, t, r, b);
                if part.0.is_null() {
                    continue;
                }
                let _ = CombineRgn(all, all, part, RGN_OR);
                let _ = DeleteObject(part);
            }
            if SetWindowRgn(hwnd, all, false) == 0 {
                let _ = DeleteObject(all);
                return;
            }
        }
        *applied = Some(rects);
    }

    thread_local! {
        static THREAD_DISPATCHER: std::cell::OnceCell<Option<DispatcherQueueController>> =
            const { std::cell::OnceCell::new() };
    }

    fn ensure_thread_dispatcher_queue() {
        THREAD_DISPATCHER.with(|cell| {
            let _ = cell.get_or_init(|| unsafe {
                let _ = RoInitialize(RO_INIT_SINGLETHREADED);
                CreateDispatcherQueueController(DispatcherQueueOptions {
                    dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                    threadType: DQTYPE_THREAD_CURRENT,
                    apartmentType: DQTAT_COM_NONE,
                })
                .ok()
            });
        });
    }

    struct HwndGuard(Option<HWND>);

    impl HwndGuard {
        fn new(hwnd: HWND) -> Self {
            Self(Some(hwnd))
        }

        fn hwnd(&self) -> HWND {
            self.0.unwrap_or_default()
        }

        fn disarm(mut self) -> HWND {
            self.0.take().unwrap_or_default()
        }
    }

    impl Drop for HwndGuard {
        fn drop(&mut self) {
            if let Some(hwnd) = self.0.take() {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
        }
    }

    pub struct GlassBackdrop {
        hwnd: HWND,
        placed: (RECT, bool),
        compositor: Compositor,
        _target: DesktopWindowTarget,
        root: ContainerVisual,
        children: VisualCollection,
        brush: CompositionBrush,
        pool: Vec<(SpriteVisual, CompositionRoundedRectangleGeometry)>,
        shown: Vec<GlassBlurPiece>,
        clip: Option<Vec<(i32, i32, i32, i32)>>,
        morph_clip_envelope: Option<(i32, i32, i32, i32)>,
        visible: bool,
    }

    impl GlassBackdrop {
        pub fn new() -> windows::core::Result<Self> {
            let hwnd_guard = HwndGuard::new(create_backdrop_window()?);
            let hwnd = hwnd_guard.hwnd();
            ensure_thread_dispatcher_queue();
            let compositor = Compositor::new()?;
            let interop: ICompositorDesktopInterop = compositor.cast()?;
            let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, BOOL::from(true)) }?;
            let root = compositor.CreateContainerVisual()?;
            target.SetRoot(&root)?;
            let children = root.Children()?;
            let brush: CompositionBrush = compositor.CreateHostBackdropBrush()?.cast()?;
            unsafe {
                let on = BOOL::from(true);
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_HOSTBACKDROPBRUSH,
                    (&on as *const BOOL).cast(),
                    std::mem::size_of::<BOOL>() as u32,
                );
            }
            root.SetIsVisible(false)?;
            Ok(Self {
                hwnd: hwnd_guard.disarm(),
                placed: (RECT::default(), false),
                compositor,
                _target: target,
                root,
                children,
                brush,
                pool: Vec::new(),
                shown: Vec::new(),
                clip: None,
                morph_clip_envelope: None,
                visible: false,
            })
        }

        fn follow(&mut self, host: HWND) {
            unsafe {
                let mut rect = RECT::default();
                if GetWindowRect(host, &mut rect).is_err() {
                    return;
                }
                let host_topmost =
                    (GetWindowLongPtrW(host, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize) != 0;
                let self_topmost =
                    (GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize) != 0;
                if host_topmost != self_topmost {
                    let _ = SetWindowPos(
                        self.hwnd,
                        if host_topmost {
                            HWND_TOPMOST
                        } else {
                            HWND_NOTOPMOST
                        },
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
                let below = GetWindow(host, GW_HWNDNEXT).ok() == Some(self.hwnd);
                let rect_changed = self.placed.0 != rect;
                if rect_changed || !below || !self.placed.1 {
                    let mut flags = SWP_NOACTIVATE;
                    if !self.placed.1 {
                        flags |= SWP_SHOWWINDOW;
                    }
                    let same_size = (self.placed.0.right - self.placed.0.left)
                        == (rect.right - rect.left)
                        && (self.placed.0.bottom - self.placed.0.top) == (rect.bottom - rect.top);
                    if !rect_changed {
                        flags |= SWP_NOMOVE | SWP_NOSIZE;
                    } else if same_size && self.placed.1 {
                        flags |= SWP_NOSIZE;
                    }
                    if below {
                        flags |= SWP_NOZORDER;
                    }
                    let _ = SetWindowPos(
                        self.hwnd,
                        host,
                        rect.left,
                        rect.top,
                        rect.right - rect.left,
                        rect.bottom - rect.top,
                        flags,
                    );
                    self.placed = (rect, true);
                }
            }
        }

        fn sync_morph_clip(&mut self, pieces: &[GlassBlurPiece]) {
            let down = |v: f32| (v.floor() as i32).div_euclid(CLIP_GRID) * CLIP_GRID;
            let up = |v: f32| -((-(v.ceil() as i32)).div_euclid(CLIP_GRID) * CLIP_GRID);
            let mut min_l = i32::MAX;
            let mut min_t = i32::MAX;
            let mut max_r = i32::MIN;
            let mut max_b = i32::MIN;
            for p in pieces {
                if p.w >= 1.0 && p.h >= 1.0 {
                    min_l = min_l.min(down(p.x));
                    min_t = min_t.min(down(p.y));
                    max_r = max_r.max(up(p.x + p.w));
                    max_b = max_b.max(up(p.y + p.h));
                }
            }
            if min_l >= max_r || min_t >= max_b {
                return;
            }
            let need = (min_l.max(0), min_t.max(0), max_r.max(0), max_b.max(0));
            if let Some(env) = self.morph_clip_envelope {
                if env.0 <= need.0 && env.1 <= need.1 && env.2 >= need.2 && env.3 >= need.3 {
                    // GPU CompositionRoundedRectangleGeometry clips every frame at full Hz;
                    // skip redundant GDI SetWindowRgn while inside the cached bounding rect.
                    return;
                }
            }
            const MARGIN: i32 = 24;
            let expanded = (
                (need.0 - MARGIN).max(0),
                (need.1 - MARGIN).max(0),
                need.2 + MARGIN,
                need.3 + MARGIN,
            );
            let next_env = match self.morph_clip_envelope {
                Some(prev) => (
                    prev.0.min(expanded.0),
                    prev.1.min(expanded.1),
                    prev.2.max(expanded.2),
                    prev.3.max(expanded.3),
                ),
                None => expanded,
            };
            unsafe {
                let rgn = CreateRectRgn(next_env.0, next_env.1, next_env.2, next_env.3);
                if rgn.0.is_null() {
                    return;
                }
                if SetWindowRgn(self.hwnd, rgn, false) == 0 {
                    let _ = DeleteObject(rgn);
                    return;
                }
            }
            self.morph_clip_envelope = Some(next_env);
            self.clip = None;
        }

        pub fn show(
            &mut self,
            host: HWND,
            pieces: &[GlassBlurPiece],
        ) -> windows::core::Result<()> {
            self.show_with_morph(host, pieces, false)
        }

        pub fn show_with_morph(
            &mut self,
            host: HWND,
            pieces: &[GlassBlurPiece],
            morphing: bool,
        ) -> windows::core::Result<()> {
            if pieces.is_empty() {
                self.hide();
                return Ok(());
            }
            self.follow(host);
            let pieces_changed = pieces != self.shown.as_slice();
            if pieces_changed {
                while self.pool.len() < pieces.len() {
                    let visual = self.compositor.CreateSpriteVisual()?;
                    visual.SetBrush(&self.brush)?;
                    let geometry = self.compositor.CreateRoundedRectangleGeometry()?;
                    let clip = self.compositor.CreateGeometricClipWithGeometry(&geometry)?;
                    visual.SetClip(&clip)?;
                    self.children.InsertAtTop(&visual)?;
                    self.pool.push((visual, geometry));
                }
                for (i, (visual, geometry)) in self.pool.iter().enumerate() {
                    match pieces.get(i) {
                        Some(p) => {
                            let size = Vector2 { X: p.w, Y: p.h };
                            let rad = p.radius.min(p.w * 0.5).min(p.h * 0.5).max(0.0);
                            visual.SetOffset(Vector3 {
                                X: p.x,
                                Y: p.y,
                                Z: 0.0,
                            })?;
                            visual.SetSize(size)?;
                            geometry.SetSize(size)?;
                            geometry.SetCornerRadius(Vector2 { X: rad, Y: rad })?;
                            visual.SetIsVisible(true)?;
                        }
                        None => visual.SetIsVisible(false)?,
                    }
                }
                self.shown = pieces.to_vec();
            }
            if morphing {
                if pieces_changed || self.morph_clip_envelope.is_none() {
                    self.sync_morph_clip(pieces);
                }
            } else if pieces_changed || self.morph_clip_envelope.is_some() || self.clip.is_none() {
                self.morph_clip_envelope = None;
                clip_to_pieces(self.hwnd, pieces, &mut self.clip);
            }
            if !self.visible {
                self.root.SetIsVisible(true)?;
                self.visible = true;
            }
            Ok(())
        }

        pub fn hide(&mut self) {
            if self.visible {
                let _ = self.root.SetIsVisible(false);
                self.visible = false;
            }
            if self.placed.1 {
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
                self.placed.1 = false;
            }
            self.morph_clip_envelope = None;
            if !self.shown.is_empty() {
                self.shown.clear();
                clip_to_pieces(self.hwnd, &[], &mut self.clip);
            }
        }
    }

    impl Drop for GlassBackdrop {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

#[cfg(windows)]
pub use win::GlassBackdrop;
