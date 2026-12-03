pub(crate) const VK_SHIFT: u32 = 0x10;
pub(crate) const VK_CONTROL: u32 = 0x11;
pub(crate) const VK_MENU: u32 = 0x12;
pub(crate) const VK_SPACE: u32 = 0x20;
pub(crate) const VK_LWIN: u32 = 0x5B;
pub(crate) const VK_RWIN: u32 = 0x5C;
pub(crate) const VK_LSHIFT: u32 = 0xA0;
pub(crate) const VK_RSHIFT: u32 = 0xA1;
pub(crate) const VK_LCONTROL: u32 = 0xA2;
pub(crate) const VK_RCONTROL: u32 = 0xA3;
pub(crate) const VK_LMENU: u32 = 0xA4;
pub(crate) const VK_RMENU: u32 = 0xA5;

const MAX_SHIFT_TAP_MS: u32 = 650;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Candidate {
    #[default]
    None,
    ShiftTap {
        vk: u32,
        down_time_ms: u32,
    },
    AltShift,
    CtrlShift,
    CtrlSpace,
    WinSpace,
}

/// 识别有意触发输入法切换的按键组合，过滤普通输入和窗口切换（如 Shift+A、Alt+Tab）。
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ImeHotkeyTracker {
    lshift: bool,
    rshift: bool,
    lctrl: bool,
    rctrl: bool,
    lalt: bool,
    ralt: bool,
    lwin: bool,
    rwin: bool,
    dirty: bool,
    win_space_commit_on_win_up: bool,
    candidate: Candidate,
}

impl ImeHotkeyTracker {
    pub(crate) const fn new() -> Self {
        Self {
            lshift: false,
            rshift: false,
            lctrl: false,
            rctrl: false,
            lalt: false,
            ralt: false,
            lwin: false,
            rwin: false,
            dirty: false,
            win_space_commit_on_win_up: false,
            candidate: Candidate::None,
        }
    }

    fn shift_down(&self) -> bool {
        self.lshift || self.rshift
    }

    fn ctrl_down(&self) -> bool {
        self.lctrl || self.rctrl
    }

    fn alt_down(&self) -> bool {
        self.lalt || self.ralt
    }

    fn win_down(&self) -> bool {
        self.lwin || self.rwin
    }

    fn any_modifier_down(&self) -> bool {
        self.shift_down() || self.ctrl_down() || self.alt_down() || self.win_down()
    }

    /// 清理可能因 UAC / 锁屏安全桌面漏收抬起事件而卡住的修饰键状态。
    #[cfg(windows)]
    pub(crate) fn clear_stale_modifiers(
        &mut self,
        current_vk: u32,
        mut is_physically_down: impl FnMut(u32) -> bool,
    ) {
        let mut check = |flag: &mut bool, vk: u32| {
            if *flag && vk != current_vk && !is_physically_down(vk) {
                *flag = false;
            }
        };
        check(&mut self.lshift, VK_LSHIFT);
        check(&mut self.rshift, VK_RSHIFT);
        check(&mut self.lctrl, VK_LCONTROL);
        check(&mut self.rctrl, VK_RCONTROL);
        check(&mut self.lalt, VK_LMENU);
        check(&mut self.ralt, VK_RMENU);
        check(&mut self.lwin, VK_LWIN);
        check(&mut self.rwin, VK_RWIN);
        if !self.any_modifier_down() {
            self.dirty = false;
            self.win_space_commit_on_win_up = false;
            self.candidate = Candidate::None;
        }
    }

    pub(crate) fn on_key(&mut self, vk: u32, is_down: bool, time_ms: u32) -> bool {
        if is_down {
            self.handle_down(vk, time_ms);
            false
        } else {
            self.handle_up(vk, time_ms)
        }
    }

    fn handle_down(&mut self, vk: u32, time_ms: u32) {
        match vk {
            VK_LSHIFT | VK_RSHIFT | VK_SHIFT => {
                let slot = if vk == VK_RSHIFT {
                    &mut self.rshift
                } else {
                    &mut self.lshift
                };
                let was_down = *slot;
                *slot = true;
                if was_down {
                    if let Candidate::ShiftTap { down_time_ms, .. } = self.candidate {
                        if time_ms.wrapping_sub(down_time_ms) > MAX_SHIFT_TAP_MS {
                            self.candidate = Candidate::None;
                            self.dirty = true;
                        }
                    }
                    return;
                }
                if self.dirty {
                    self.candidate = Candidate::None;
                } else if !self.ctrl_down() && !self.alt_down() && !self.win_down() {
                    if !(self.lshift && self.rshift) {
                        self.candidate = Candidate::ShiftTap {
                            vk,
                            down_time_ms: time_ms,
                        };
                    } else {
                        self.candidate = Candidate::None;
                        self.dirty = true;
                    }
                } else if self.alt_down() && !self.ctrl_down() && !self.win_down() {
                    self.candidate = Candidate::AltShift;
                } else if self.ctrl_down() && !self.alt_down() && !self.win_down() {
                    self.candidate = Candidate::CtrlShift;
                } else {
                    self.candidate = Candidate::None;
                    self.dirty = true;
                }
            }
            VK_LCONTROL | VK_RCONTROL | VK_CONTROL => {
                let slot = if vk == VK_RCONTROL {
                    &mut self.rctrl
                } else {
                    &mut self.lctrl
                };
                let was_down = *slot;
                *slot = true;
                if was_down {
                    return;
                }
                if !self.dirty && self.shift_down() && !self.alt_down() && !self.win_down() {
                    self.candidate = Candidate::CtrlShift;
                } else if self.alt_down() || self.win_down() {
                    self.candidate = Candidate::None;
                    self.dirty = true;
                } else if self.candidate != Candidate::None {
                    self.candidate = Candidate::None;
                }
            }
            VK_LMENU | VK_RMENU | VK_MENU => {
                let slot = if vk == VK_RMENU {
                    &mut self.ralt
                } else {
                    &mut self.lalt
                };
                let was_down = *slot;
                *slot = true;
                if was_down {
                    return;
                }
                if !self.dirty && self.shift_down() && !self.ctrl_down() && !self.win_down() {
                    self.candidate = Candidate::AltShift;
                } else if self.ctrl_down() || self.win_down() {
                    self.candidate = Candidate::None;
                    self.dirty = true;
                } else if self.candidate != Candidate::None {
                    self.candidate = Candidate::None;
                }
            }
            VK_LWIN | VK_RWIN => {
                let slot = if vk == VK_RWIN {
                    &mut self.rwin
                } else {
                    &mut self.lwin
                };
                let was_down = *slot;
                *slot = true;
                if was_down {
                    return;
                }
                if self.shift_down() || self.ctrl_down() || self.alt_down() {
                    self.candidate = Candidate::None;
                    self.dirty = true;
                } else {
                    self.candidate = Candidate::None;
                }
            }
            VK_SPACE => {
                if !self.dirty
                    && self.ctrl_down()
                    && !self.alt_down()
                    && !self.win_down()
                    && !self.shift_down()
                {
                    self.candidate = Candidate::CtrlSpace;
                } else if !self.dirty
                    && self.win_down()
                    && !self.ctrl_down()
                    && !self.alt_down()
                    && !self.shift_down()
                {
                    self.candidate = Candidate::WinSpace;
                } else {
                    self.candidate = Candidate::None;
                    if self.any_modifier_down() {
                        self.dirty = true;
                    }
                }
            }
            _ => {
                self.candidate = Candidate::None;
                self.win_space_commit_on_win_up = false;
                if self.any_modifier_down() {
                    self.dirty = true;
                }
            }
        }
    }

    fn handle_up(&mut self, vk: u32, time_ms: u32) -> bool {
        let mut triggered = false;
        match vk {
            VK_LSHIFT | VK_RSHIFT | VK_SHIFT => {
                if vk == VK_RSHIFT {
                    self.rshift = false;
                } else if vk == VK_LSHIFT {
                    self.lshift = false;
                } else {
                    self.lshift = false;
                    self.rshift = false;
                }
                match self.candidate {
                    Candidate::ShiftTap {
                        vk: down_vk,
                        down_time_ms,
                    } if down_vk == vk || vk == VK_SHIFT => {
                        if time_ms.wrapping_sub(down_time_ms) <= MAX_SHIFT_TAP_MS {
                            triggered = true;
                        }
                        self.candidate = Candidate::None;
                    }
                    Candidate::AltShift | Candidate::CtrlShift => {
                        triggered = true;
                        self.candidate = Candidate::None;
                    }
                    _ => {}
                }
            }
            VK_LCONTROL | VK_RCONTROL | VK_CONTROL => {
                if vk == VK_RCONTROL {
                    self.rctrl = false;
                } else if vk == VK_LCONTROL {
                    self.lctrl = false;
                } else {
                    self.lctrl = false;
                    self.rctrl = false;
                }
                if matches!(self.candidate, Candidate::CtrlShift | Candidate::CtrlSpace) {
                    triggered = true;
                    self.candidate = Candidate::None;
                }
            }
            VK_LMENU | VK_RMENU | VK_MENU => {
                if vk == VK_RMENU {
                    self.ralt = false;
                } else if vk == VK_LMENU {
                    self.lalt = false;
                } else {
                    self.lalt = false;
                    self.ralt = false;
                }
                if self.candidate == Candidate::AltShift {
                    triggered = true;
                    self.candidate = Candidate::None;
                }
            }
            VK_LWIN | VK_RWIN => {
                if vk == VK_RWIN {
                    self.rwin = false;
                } else {
                    self.lwin = false;
                }
                if self.candidate == Candidate::WinSpace {
                    triggered = true;
                    self.candidate = Candidate::None;
                    self.win_space_commit_on_win_up = false;
                } else if self.win_space_commit_on_win_up && !self.win_down() {
                    // Windows 10/11 的 Win+Space 切换器在松开 Win 键时提交目标布局。
                    triggered = true;
                    self.win_space_commit_on_win_up = false;
                }
            }
            VK_SPACE => match self.candidate {
                Candidate::CtrlSpace => {
                    triggered = true;
                    self.candidate = Candidate::None;
                }
                Candidate::WinSpace => {
                    triggered = true;
                    self.candidate = Candidate::None;
                    if self.win_down() {
                        self.win_space_commit_on_win_up = true;
                    }
                }
                _ => {}
            },
            _ => {}
        }

        if !self.any_modifier_down() {
            self.dirty = false;
            self.win_space_commit_on_win_up = false;
        }
        triggered
    }
}
