use crate::security::{LockExecutionMode, SecurityAction, SecurityJournal};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const VK_TAB: u32 = 0x09;
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_SPACE: u32 = 0x20;
pub const VK_F4: u32 = 0x73;
pub const VK_LWIN: u32 = 0x5B;
pub const VK_RWIN: u32 = 0x5C;
pub const VK_U: u32 = 0x55;
pub const VK_T: u32 = 0x54;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyDecision {
    Allow,
    Block,
    TriggerAdminModal,
    ToggleTimerHud,
}

/// Pure deterministic keyboard policy evaluator covering both Windows 10 and Windows 11 shortcuts.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_key_event(
    vk: u32,
    alt_down: bool,
    ctrl_down: bool,
    shift_down: bool,
    win_down: bool,
    is_locked: bool,
    block_alt_tab_when_active: bool,
    block_task_manager: bool,
    in_maintenance: bool,
) -> KeyDecision {
    // Dedicated Admin Maintenance chord: Ctrl+Shift+Alt+U (works to enter AND exit maintenance)
    if ctrl_down && shift_down && alt_down && vk == VK_U {
        return KeyDecision::TriggerAdminModal;
    }
    // Timer pill hide/unhide hotkey: Ctrl+Alt+T (primary) or Ctrl+Shift+T (secondary) outside lock screen
    if !is_locked
        && vk == VK_T
        && ctrl_down
        && ((alt_down && !shift_down) || (shift_down && !alt_down))
    {
        return KeyDecision::ToggleTimerHud;
    }
    if in_maintenance {
        return KeyDecision::Allow;
    }
    // Always block Windows keys (covers Win+X, Win+Z Snap Layouts, Win+W, Win+C, Win+Tab, Ctrl+Win+D/Arrows/F4)
    if vk == VK_LWIN || vk == VK_RWIN || win_down {
        return KeyDecision::Block;
    }
    // Ctrl+Shift+Esc (Task Manager) respects granular toggle
    if ctrl_down && shift_down && vk == VK_ESCAPE {
        return if block_task_manager { KeyDecision::Block } else { KeyDecision::Allow };
    }
    // Ctrl+Esc (Start Menu)
    if ctrl_down && !alt_down && vk == VK_ESCAPE {
        return KeyDecision::Block;
    }
    // Alt+Tab, Alt+Esc, Alt+F4, Alt+Space: blocked when locked; configurable during active session
    if alt_down && matches!(vk, VK_TAB | VK_ESCAPE | VK_F4 | VK_SPACE) {
        if is_locked || block_alt_tab_when_active {
            return KeyDecision::Block;
        }
    }
    KeyDecision::Allow
}

pub struct SharedHookState {
    pub is_locked: AtomicBool,
    pub block_alt_tab_when_active: AtomicBool,
    pub block_task_manager: AtomicBool,
    pub in_maintenance: AtomicBool,
    pub admin_modal_requested: AtomicBool,
    pub hud_toggle_requested: AtomicBool,
    pub user_activity_detected: AtomicBool,
}

impl Default for SharedHookState {
    fn default() -> Self {
        Self {
            is_locked: AtomicBool::new(true),
            block_alt_tab_when_active: AtomicBool::new(false),
            block_task_manager: AtomicBool::new(true),
            in_maintenance: AtomicBool::new(false),
            admin_modal_requested: AtomicBool::new(false),
            hud_toggle_requested: AtomicBool::new(false),
            user_activity_detected: AtomicBool::new(false),
        }
    }
}

static mut GLOBAL_HOOK_STATE: *const SharedHookState = std::ptr::null();
static mut GLOBAL_HHOOK: windows_sys::Win32::UI::WindowsAndMessaging::HHOOK = std::ptr::null_mut();

/// Installs WH_KEYBOARD_LL strictly in `LockExecutionMode::Live`.
/// In `SimulatedHeadless`, records HookInstalled to journal without touching Windows hooks.
pub fn install_keyboard_hook(
    exec_mode: LockExecutionMode,
    state: Arc<SharedHookState>,
    journal: &SecurityJournal,
) -> Option<Arc<SharedHookState>> {
    journal.record(SecurityAction::HookInstalled);
    if !exec_mode.is_live() {
        return Some(state);
    }
    unsafe {
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowsHookExW, WH_KEYBOARD_LL};

        let leaked = Arc::into_raw(state.clone());
        GLOBAL_HOOK_STATE = leaked;
        let hmod = GetModuleHandleW(std::ptr::null());
        let hhook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), hmod, 0);
        GLOBAL_HHOOK = hhook;
    }
    Some(state)
}

pub fn remove_keyboard_hook(exec_mode: LockExecutionMode, journal: &SecurityJournal) {
    journal.record(SecurityAction::HookRemoved);
    if !exec_mode.is_live() {
        return;
    }
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::UnhookWindowsHookEx;
        if !GLOBAL_HHOOK.is_null() {
            let _ = UnhookWindowsHookEx(GLOBAL_HHOOK);
            GLOBAL_HHOOK = std::ptr::null_mut();
        }
        if !GLOBAL_HOOK_STATE.is_null() {
            let _ = Arc::from_raw(GLOBAL_HOOK_STATE);
            GLOBAL_HOOK_STATE = std::ptr::null();
        }
    }
}

unsafe extern "system" fn ll_keyboard_proc(
    code: i32,
    wparam: usize,
    lparam: isize,
) -> isize {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT, WM_KEYDOWN, WM_SYSKEYDOWN,
    };

    if code == HC_ACTION as i32 && (wparam as u32 == WM_KEYDOWN || wparam as u32 == WM_SYSKEYDOWN) {
        if !GLOBAL_HOOK_STATE.is_null() {
            let st = &*GLOBAL_HOOK_STATE;
            st.user_activity_detected.store(true, Ordering::Relaxed);
            let kb = *(lparam as *const KBDLLHOOKSTRUCT);
            let vk = kb.vkCode;
            let alt = (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
            let ctrl = (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
            let shift = (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
            let win = (GetAsyncKeyState(VK_LWIN as i32) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(VK_RWIN as i32) as u16 & 0x8000) != 0;

            match evaluate_key_event(
                vk,
                alt,
                ctrl,
                shift,
                win,
                st.is_locked.load(Ordering::Relaxed),
                st.block_alt_tab_when_active.load(Ordering::Relaxed),
                st.block_task_manager.load(Ordering::Relaxed),
                st.in_maintenance.load(Ordering::Relaxed),
            ) {
                KeyDecision::Block => return 1,
                KeyDecision::TriggerAdminModal => {
                    st.admin_modal_requested.store(true, Ordering::Relaxed);
                    return 1;
                }
                KeyDecision::ToggleTimerHud => {
                    st.hud_toggle_requested.store(true, Ordering::Relaxed);
                    return 1;
                }
                KeyDecision::Allow => {}
            }
        }
    }
    CallNextHookEx(GLOBAL_HHOOK, code, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_lockdown_matrix() {
        // Admin chord always triggers modal outside and inside maintenance
        assert_eq!(
            evaluate_key_event(VK_U, true, true, true, false, true, false, true, false),
            KeyDecision::TriggerAdminModal
        );
        // Ctrl+Alt+T and Ctrl+Shift+T toggle timer HUD when unlocked
        assert_eq!(
            evaluate_key_event(VK_T, true, true, false, false, false, false, true, false),
            KeyDecision::ToggleTimerHud
        );
        assert_eq!(
            evaluate_key_event(VK_T, false, true, true, false, false, false, true, false),
            KeyDecision::ToggleTimerHud
        );
        // Win key, Win+Z, Win+Tab, Ctrl+Win+D always blocked
        assert_eq!(
            evaluate_key_event(VK_LWIN, false, false, false, false, false, false, true, false),
            KeyDecision::Block
        );
        assert_eq!(
            evaluate_key_event(b'Z' as u32, false, false, false, true, false, false, true, false),
            KeyDecision::Block
        );
        assert_eq!(
            evaluate_key_event(VK_TAB, false, false, false, true, false, false, true, false),
            KeyDecision::Block
        );
        assert_eq!(
            evaluate_key_event(b'D' as u32, false, true, false, true, false, false, true, false),
            KeyDecision::Block
        );
        // Ctrl+Shift+Esc obeys block_task_manager toggle
        assert_eq!(
            evaluate_key_event(VK_ESCAPE, false, true, true, false, false, false, true, false),
            KeyDecision::Block
        );
        assert_eq!(
            evaluate_key_event(VK_ESCAPE, false, true, true, false, false, false, false, false),
            KeyDecision::Allow
        );
        // Alt+Tab blocked when locked, allowed when active if toggle is false
        assert_eq!(
            evaluate_key_event(VK_TAB, true, false, false, false, true, false, true, false),
            KeyDecision::Block
        );
        assert_eq!(
            evaluate_key_event(VK_TAB, true, false, false, false, false, false, true, false),
            KeyDecision::Allow
        );
        // Alt+Tab blocked when active if toggle is true
        assert_eq!(
            evaluate_key_event(VK_TAB, true, false, false, false, false, true, true, false),
            KeyDecision::Block
        );
        // Maintenance allows normal OS shortcuts, but chord still toggles exit
        assert_eq!(
            evaluate_key_event(VK_LWIN, false, false, false, false, true, true, true, true),
            KeyDecision::Allow
        );
        assert_eq!(
            evaluate_key_event(VK_U, true, true, true, false, false, false, true, true),
            KeyDecision::TriggerAdminModal
        );
    }
}
