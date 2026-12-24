pub mod client_hub;
pub mod lock_overlay;
pub mod session_hud;

use crate::config::{AppConfig, DataPaths};
use crate::net::client::{ClientUiEvent, LanClient};
use crate::security::backup::PolicyBackupSnapshot;
use crate::security::kbd_hook::{remove_keyboard_hook, SharedHookState};
use crate::security::os_detect::detect_windows_version;
use crate::security::policies::{
    lift_all_lockdown_policies, refresh_explorer_shell, spawn_policy_worker, PolicyWorkItem,
    RestrictionConfig,
};
use crate::security::watchdog::spawn_process_watchdog;
use crate::security::{LockExecutionMode, SecurityJournal, WinRegBackend};
use crate::service::updater::spawn_updated_client_and_exit;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;
use std::sync::Arc;
use windows_sys::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, FillRect, RoundRect, SelectObject,
    SetBkMode, SetTextColor, DT_CENTER, DT_SINGLELINE, DT_VCENTER, HDC, HFONT, PS_SOLID, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, EM_SETCUEBANNER, TTTOOLINFOW, TTM_ADDTOOLW, TTM_SETMAXTIPWIDTH, TTF_IDISHWND,
    TTF_SUBCLASS, TTS_ALWAYSTIP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetWindowTextW, SendMessageW, WS_EX_TOPMOST, WS_POPUP,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientBtnStyle {
    Primary,
    Secondary,
    ActiveTab,
    Danger,
    Amber,
}

const fn c_rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

/// Returns the active Windows DPI scale factor (`1.0` at 96 DPI, `1.25` at 120 DPI, `1.5` at 144 DPI, etc.).
pub unsafe fn system_dpi_scale() -> f32 {
    let dpi = windows_sys::Win32::UI::HiDpi::GetDpiForSystem();
    if dpi >= 96 {
        (dpi as f32 / 96.0).clamp(1.0, 2.0)
    } else {
        1.0
    }
}

/// Scales a 96-DPI logical pixel dimension by `scale`.
#[inline]
pub fn dip(px: i32, scale: f32) -> i32 {
    (px as f32 * scale).round() as i32
}

/// Paints a sleek modern Obsidian rounded dark input container (`#161E2B` fill, `#2B3748` border)
/// behind a borderless Win32 `EDIT` control (eliminating bright gray 1998 `WS_EX_CLIENTEDGE` bevels).
pub unsafe fn draw_dark_input_frame(hdc: HDC, left: i32, top: i32, right: i32, bottom: i32) {
    let br = CreateSolidBrush(c_rgb(0x16, 0x1E, 0x2B));
    let pen = CreatePen(PS_SOLID, 1, c_rgb(0x2B, 0x37, 0x48));
    let old_br = SelectObject(hdc, br);
    let old_pen = SelectObject(hdc, pen);
    RoundRect(hdc, left, top, right, bottom, 8, 8);
    SelectObject(hdc, old_br);
    SelectObject(hdc, old_pen);
    DeleteObject(br);
    DeleteObject(pen);
}

/// Renders a crisp, modern Obsidian-dark flat Win32 owner-drawn button (`0.00% GPU`)
/// replacing Windows' legacy light-gray classic `BUTTON` chrome across Lock Screen, Hub & Widget.
pub unsafe fn draw_modern_button(lparam: LPARAM, style: ClientBtnStyle, font: HFONT, parent_bg: COLORREF) -> isize {
    if lparam == 0 {
        return 0;
    }
    let dis = &*(lparam as *const DRAWITEMSTRUCT);
    let hdc = dis.hDC;
    let rc: RECT = dis.rcItem;
    let pressed = (dis.itemState & 0x0001) != 0; // ODS_SELECTED
    let disabled = (dis.itemState & 0x0004) != 0; // ODS_DISABLED

    // Fill outer corners cleanly with parent background
    let p_br = CreateSolidBrush(parent_bg);
    FillRect(hdc, &rc, p_br);
    DeleteObject(p_br);

    let (fill, border, fg) = if disabled {
        (c_rgb(0x13, 0x1A, 0x26), c_rgb(0x1E, 0x29, 0x3B), c_rgb(0x52, 0x62, 0x77))
    } else {
        match style {
            ClientBtnStyle::Primary => {
                if pressed {
                    (c_rgb(0x1D, 0x4E, 0xD8), c_rgb(0x3B, 0x82, 0xF6), c_rgb(0xFF, 0xFF, 0xFF))
                } else {
                    (c_rgb(0x25, 0x63, 0xEB), c_rgb(0x3B, 0x82, 0xF6), c_rgb(0xFF, 0xFF, 0xFF))
                }
            }
            ClientBtnStyle::ActiveTab => {
                if pressed {
                    (c_rgb(0x1E, 0x3A, 0x68), c_rgb(0x3B, 0x82, 0xF6), c_rgb(0xFF, 0xFF, 0xFF))
                } else {
                    (c_rgb(0x1E, 0x3A, 0x5F), c_rgb(0x3B, 0x82, 0xF6), c_rgb(0xF8, 0xFA, 0xFC))
                }
            }
            ClientBtnStyle::Danger => {
                if pressed {
                    (c_rgb(0x7F, 0x1D, 0x1D), c_rgb(0xEF, 0x44, 0x44), c_rgb(0xFF, 0xFF, 0xFF))
                } else {
                    (c_rgb(0x2A, 0x14, 0x19), c_rgb(0xDC, 0x26, 0x26), c_rgb(0xFC, 0xA5, 0xA5))
                }
            }
            ClientBtnStyle::Amber => {
                if pressed {
                    (c_rgb(0xB4, 0x53, 0x09), c_rgb(0xF5, 0x9E, 0x0B), c_rgb(0x0B, 0x0F, 0x15))
                } else {
                    (c_rgb(0xF5, 0x9E, 0x0B), c_rgb(0xF5, 0x9E, 0x0B), c_rgb(0x0B, 0x0F, 0x15))
                }
            }
            ClientBtnStyle::Secondary => {
                if pressed {
                    (c_rgb(0x22, 0x2D, 0x40), c_rgb(0x3B, 0x82, 0xF6), c_rgb(0xF8, 0xFA, 0xFC))
                } else {
                    (c_rgb(0x1A, 0x23, 0x32), c_rgb(0x2A, 0x37, 0x4C), c_rgb(0xE2, 0xE8, 0xF0))
                }
            }
        }
    };

    let br = CreateSolidBrush(fill);
    let pen = CreatePen(PS_SOLID, 1, border);
    let old_br = SelectObject(hdc, br);
    let old_pen = SelectObject(hdc, pen);
    RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, 8, 8);
    SelectObject(hdc, old_br);
    SelectObject(hdc, old_pen);
    DeleteObject(br);
    DeleteObject(pen);

    let mut text_buf = [0u16; 128];
    let n = GetWindowTextW(dis.hwndItem, text_buf.as_mut_ptr(), text_buf.len() as i32);
    if n > 0 {
        let old_font = if !font.is_null() {
            SelectObject(hdc, font)
        } else {
            std::ptr::null_mut()
        };
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, fg);
        let mut tr = rc;
        DrawTextW(hdc, text_buf.as_ptr(), n, &mut tr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        if !old_font.is_null() {
            SelectObject(hdc, old_font);
        }
    }
    let _ = EM_SETCUEBANNER;
    1
}

pub fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Creates a native Win32 tooltip host window (`tooltips_class32`).
pub unsafe fn create_tooltip_host(hinst: HINSTANCE, owner: HWND) -> HWND {
    let cls = wide("tooltips_class32");
    let tip = CreateWindowExW(
        WS_EX_TOPMOST,
        cls.as_ptr(),
        std::ptr::null(),
        WS_POPUP | TTS_ALWAYSTIP,
        0,
        0,
        0,
        0,
        owner,
        null_mut(),
        hinst,
        std::ptr::null(),
    );
    if !tip.is_null() {
        SendMessageW(tip, TTM_SETMAXTIPWIDTH, 0, 320);
    }
    tip
}

/// Attaches a hover tooltip string to any child HWND control.
pub unsafe fn attach_win32_tooltip(tip_hwnd: HWND, owner: HWND, ctrl: HWND, text: &str) {
    if tip_hwnd.is_null() || ctrl.is_null() {
        return;
    }
    let mut text_w = wide(text);
    let mut ti: TTTOOLINFOW = std::mem::zeroed();
    ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
    ti.uFlags = TTF_IDISHWND | TTF_SUBCLASS;
    ti.hwnd = owner;
    ti.uId = ctrl as usize;
    ti.lpszText = text_w.as_mut_ptr();
    SendMessageW(tip_hwnd, TTM_ADDTOOLW, 0, &ti as *const TTTOOLINFOW as isize);
}

/// Launches the pure Win32 GDI Client (~8-18 MB RAM, 0.00% GPU).
/// Strictly refuses to create topmost windows or hooks unless `exec_mode == Live`.
/// All registry writes & Explorer refreshes run asynchronously on `PolicyWorkItem` worker
/// so cold boot never stalls or displays "Not Responding".
pub fn run_client_ui(cfg: AppConfig, paths: DataPaths, exec_mode: LockExecutionMode) -> Result<(), String> {
    let journal = SecurityJournal::new();
    let client = LanClient::start(cfg.clone(), paths.clone(), exec_mode, None, journal.clone())
        .map_err(|e| e.to_string())?;

    if !exec_mode.is_live() {
        return Ok(());
    }

    let os_ver = detect_windows_version();
    let init_restrictions = RestrictionConfig {
        hidden_drives_mask: cfg.hidden_drives_mask,
        ..RestrictionConfig::default()
    };

    // Dedicated background policy/Explorer worker: cold boot skips Explorer kill if NoDrives already matches!
    let policy_tx = spawn_policy_worker(exec_mode);
    let _ = policy_tx.send(PolicyWorkItem::Apply {
        backup_path: paths.policy_backup_file.clone(),
        cfg: init_restrictions,
        tier: os_ver.tier,
        restart_explorer_if_mask_changed: true,
        journal: journal.clone(),
    });

    let hook_state = Arc::new(SharedHookState::default());
    let in_maint = client.in_maint.clone();
    let restrictions = Arc::new(parking_lot::Mutex::new(init_restrictions));
    let allowlist = Arc::new(parking_lot::Mutex::new(crate::config::DEFAULT_ALLOWLIST_CSV.to_string()));
    spawn_process_watchdog(
        exec_mode,
        in_maint.clone(),
        restrictions.clone(),
        allowlist.clone(),
        client.blocked_apps.clone(),
        client.stop.clone(),
    );

    let maint_flag = paths.maintenance_flag_file();
    let ui_res = lock_overlay::run_win32_client_loop(
        cfg,
        client.clone(),
        hook_state,
        in_maint,
        restrictions,
        allowlist,
        policy_tx,
        paths.policy_backup_file.clone(),
        maint_flag.clone(),
        journal.clone(),
    );

    let _ = std::fs::remove_file(&maint_flag);
    remove_keyboard_hook(exec_mode, &journal);
    client.stop();

    match ui_res {
        Ok(Some(restart_target)) => {
            // Update restart: tray icon & keyboard hook are already cleanly torn down!
            spawn_updated_client_and_exit(exec_mode, &restart_target);
            Ok(())
        }
        Ok(None) => {
            let backend = WinRegBackend;
            if PolicyBackupSnapshot::load(&paths.policy_backup_file).is_some() {
                let _ = lift_all_lockdown_policies(&backend, &journal);
                refresh_explorer_shell(exec_mode, true, &journal);
            }
            Ok(())
        }
        Err(e) => Err(e),
    }
}

#[allow(dead_code)]
pub fn handle_ui_event_summary(ev: &ClientUiEvent) -> Option<String> {
    match ev {
        ClientUiEvent::LowTimeToast { remaining_seconds } => {
            Some(format!("{} remaining — see Cashier to top up!", crate::config::format_duration_hms(*remaining_seconds)))
        }
        ClientUiEvent::ChatReceived { sender, body } => Some(format!("{sender}: {body}")),
        _ => None,
    }
}
