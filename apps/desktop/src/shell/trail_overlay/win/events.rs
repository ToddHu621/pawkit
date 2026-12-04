//! This hook runs on the installing GUI thread and never touches a foreign window's contents.
use super::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};

#[derive(Default)]
struct Pending {
    context: Option<eframe::egui::Context>,
    watched: HashSet<isize>,
    withdrawn: HashSet<isize>,
    dirty: bool,
}
thread_local! {
    static QUEUE: RefCell<Pending> = RefCell::new(Pending::default());
}
unsafe extern "system" fn on_event(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if hwnd.0.is_null() || object != OBJID_WINDOW.0 || child != 0 {
        return;
    }
    let id = hwnd.0 as isize;
    QUEUE.with(|slot| {
        let mut q = slot.borrow_mut();
        let tracked = q.watched.contains(&id);
        if tracked
            && matches!(
                event,
                EVENT_SYSTEM_MINIMIZESTART
                    | EVENT_OBJECT_DESTROY
                    | EVENT_OBJECT_HIDE
                    | EVENT_OBJECT_CLOAKED
            )
        {
            q.withdrawn.insert(id);
        }
        if !tracked && (event == EVENT_OBJECT_DESTROY || GetAncestor(hwnd, GA_ROOT) != hwnd) {
            return;
        }
        if !q.dirty {
            q.dirty = true;
            if let Some(ctx) = &q.context {
                ctx.request_repaint();
            }
        }
    });
}

pub(super) struct Hooks(Vec<HWINEVENTHOOK>);
impl Hooks {
    pub(super) fn start(ctx: Option<eframe::egui::Context>) -> Self {
        QUEUE.with(|q| q.borrow_mut().context = ctx);
        let mut hooks = Vec::new();
        for (first, last) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_REORDER),
            (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ] {
            let h = unsafe {
                SetWinEventHook(
                    first,
                    last,
                    None,
                    Some(on_event),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if !h.is_invalid() {
                hooks.push(h);
            }
        }
        Self(hooks)
    }
    pub(super) fn poll(&self, hosts: &HashMap<TrailHost, HostScene>) -> (bool, HashSet<isize>) {
        QUEUE.with(|slot| {
            let mut q = slot.borrow_mut();
            q.watched.clear();
            for id in hosts.keys() {
                if let TrailHost::Window { handle, .. } = id {
                    q.watched.insert(*handle);
                }
            }
            (
                std::mem::take(&mut q.dirty),
                std::mem::take(&mut q.withdrawn),
            )
        })
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        for h in self.0.drain(..) {
            unsafe {
                let _ = UnhookWinEvent(h);
            }
        }
        QUEUE.with(|q| *q.borrow_mut() = Pending::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restoring_a_tray_window_before_the_next_frame_does_not_cancel_the_hide() {
        let handle = 42_isize;
        let host = TrailHost::Window {
            handle,
            process: 12,
        };
        let hosts = HashMap::from([(host, HostScene::default())]);
        let hooks = Hooks(Vec::new());
        hooks.poll(&hosts);
        for event in [
            EVENT_OBJECT_HIDE,
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_LOCATIONCHANGE,
        ] {
            unsafe {
                on_event(
                    HWINEVENTHOOK::default(),
                    event,
                    HWND(handle as _),
                    OBJID_WINDOW.0,
                    0,
                    0,
                    0,
                )
            };
        }
        let (dirty, withdrawn) = hooks.poll(&hosts);
        assert!(dirty);
        assert_eq!(withdrawn, HashSet::from([handle]));
        assert!(hooks.poll(&hosts).1.is_empty());
    }

    #[test]
    fn cloaking_a_window_marks_it_withdrawn_even_if_uncloaked_before_next_frame() {
        let handle = 77_isize;
        let host = TrailHost::Window {
            handle,
            process: 19,
        };
        let hosts = HashMap::from([(host, HostScene::default())]);
        let hooks = Hooks(Vec::new());
        hooks.poll(&hosts);
        for event in [EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED] {
            unsafe {
                on_event(
                    HWINEVENTHOOK::default(),
                    event,
                    HWND(handle as _),
                    OBJID_WINDOW.0,
                    0,
                    0,
                    0,
                )
            };
        }
        let (dirty, withdrawn) = hooks.poll(&hosts);
        assert!(dirty);
        assert_eq!(withdrawn, HashSet::from([handle]));
        assert!(hooks.poll(&hosts).1.is_empty());
    }
}
