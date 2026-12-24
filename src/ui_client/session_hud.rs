use crate::billing::open_time_session_billable_pesos;
use crate::config::{format_duration_hms, format_pesos_exact, monotonic_ms, WM_APP_OPEN_HUB};
use crate::net::client::{ClientSessionSnapshot, LanClient};
use crate::net::protocol::{AppCatalogEntry, WireMessage};
use crate::service::launcher::spawn_as_interactive_user;
use crate::ui_client::client_hub::send_end_or_logout_with_confirm;
use crate::ui_client::{
    attach_win32_tooltip, create_tooltip_host, dip, draw_modern_button, system_dpi_scale, wide,
    ClientBtnStyle,
};
use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::EM_SETCUEBANNER;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

const IDC_PILL_MENU: usize = 201;
const IDC_PILL_HIDE: usize = 202;
const IDC_APPS_CLOSE: usize = 220;
const IDC_APPS_BASE: usize = 1000;
const IDC_CHAT_EDIT: usize = 230;
const IDC_CHAT_SEND: usize = 231;
const IDC_CHAT_CLOSE: usize = 232;
const IDC_DESK_OPEN_HUB: usize = 240;
const IDC_DESK_END_SESSION: usize = 241;

const MENU_OPEN_HUB: usize = 300;
const MENU_TOGGLE_TIMER: usize = 301;
const MENU_TOGGLE_WIDGET_MODE: usize = 305;
const MENU_OPEN_APPS: usize = 302;
const MENU_OPEN_CHAT: usize = 303;
const MENU_END_SESSION: usize = 304;

const WM_TRAY_CALLBACK: u32 = WM_APP + 77;
const TIMER_TOAST_FADE: usize = 2;
const HOTKEY_TOGGLE_TIMER: i32 = 1;
const VK_T_KEY: u32 = 0x54;

const PILL_TIME_ONLY_W: i32 = 108;
const PILL_TIME_ONLY_H: i32 = 28;
const PILL_FULL_W: i32 = 166;
const PILL_FULL_H: i32 = 32;
const MAINT_BANNER_W: i32 = 296;
const MAINT_BANNER_H: i32 = 30;
const DESK_WIDGET_W: i32 = 276;
const DESK_WIDGET_H: i32 = 132;
const TOAST_HOLD_MS: u64 = 3800;
const TOAST_FADE_MS: u64 = 1000;

unsafe fn primary_work_area() -> RECT {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: GetSystemMetrics(SM_CXSCREEN),
        bottom: GetSystemMetrics(SM_CYSCREEN),
    };
    let _ = SystemParametersInfoW(
        SPI_GETWORKAREA,
        0,
        &mut rc as *mut RECT as *mut core::ffi::c_void,
        0,
    );
    rc
}

#[derive(Clone)]
pub struct SessionHudState {
    pub session: ClientSessionSnapshot,
    pub allow_guest_end: bool,
    pub time_only_mode: bool,
    pub desktop_widget_mode: bool,
    pub member_balance_centavos: Option<i64>,
    pub unread_chat: u32,
    pub catalog: Vec<AppCatalogEntry>,
}

impl Default for SessionHudState {
    fn default() -> Self {
        Self {
            session: ClientSessionSnapshot::default(),
            allow_guest_end: true,
            time_only_mode: true,
            desktop_widget_mode: false,
            member_balance_centavos: None,
            unread_chat: 0,
            catalog: Vec::new(),
        }
    }
}

pub struct SessionHudWindow {
    hwnd: HWND,
    desk_hwnd: HWND,
    toast_hwnd: HWND,
    maint_hwnd: HWND,
    apps_hwnd: HWND,
    chat_hwnd: HWND,
}

struct HudShared {
    state: SessionHudState,
    client: LanClient,
    pill_hwnd: HWND,
    desk_hwnd: HWND,
    btn_desk_end: HWND,
    btn_menu: HWND,
    btn_hide: HWND,
    toast_hwnd: HWND,
    apps_hwnd: HWND,
    chat_hwnd: HWND,
    chat_edit: HWND,
    apps_buttons: Vec<HWND>,
    tray_icon: HICON,
    tray_added: bool,
    wm_taskbar_created: u32,
    last_tray_check_mono: u64,
    user_hidden: bool,
    auto_unhid_5m: bool,
    session_visible: bool,
    hide_hint_shown: bool,
    open_hub_requested: bool,
    toggle_widget_mode_requested: bool,
    toast_text: String,
    toast_shown_mono: u64,
    font_timer: HFONT,
    font_desk_timer: HFONT,
    font_ui: HFONT,
    font_small: HFONT,
    br_dark_edit: HBRUSH,
    hinst: HINSTANCE,
}

static mut HUD_PTR: *mut HudShared = null_mut();

impl SessionHudWindow {
    pub unsafe fn create(hinst: HINSTANCE, client: LanClient) -> Self {
        let cls_pill = wide("LanCafeMinimalPill");
        let cls_desk = wide("LanCafeDesktopWidget");
        let cls_toast = wide("LanCafeToast");
        let cls_maint = wide("LanCafeMaintBanner");
        let cls_apps = wide("LanCafeAppsCard");
        let cls_chat = wide("LanCafeChatCard");

        let tray_icon = {
            let embedded = LoadIconW(hinst, 1usize as *const u16);
            if !embedded.is_null() {
                embedded
            } else {
                let info = LoadIconW(null_mut(), IDI_INFORMATION);
                if !info.is_null() {
                    info
                } else {
                    LoadIconW(null_mut(), IDI_APPLICATION)
                }
            }
        };

        for (c, proc_fn, bg) in [
            (&cls_pill, hud_wnd_proc as _, rgb(0x11, 0x18, 0x22)),
            (&cls_desk, desk_widget_wnd_proc as _, rgb(0x16, 0x1D, 0x27)),
            (&cls_toast, toast_wnd_proc as _, rgb(0x1B, 0x24, 0x32)),
            (&cls_maint, maint_wnd_proc as _, rgb(0x0D, 0x22, 0x24)),
            (&cls_apps, apps_wnd_proc as _, rgb(0x13, 0x1A, 0x24)),
            (&cls_chat, chat_wnd_proc as _, rgb(0x13, 0x1A, 0x24)),
        ] {
            RegisterClassW(&WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(proc_fn),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: tray_icon,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: CreateSolidBrush(bg),
                lpszMenuName: std::ptr::null(),
                lpszClassName: c.as_ptr(),
            });
        }

        let work = primary_work_area();

        // Bottom-right minimal timer pill (above taskbar, clears top-right game minimaps)
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            cls_pill.as_ptr(),
            wide("LanCafe Timer").as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            work.right - PILL_TIME_ONLY_W - 12,
            work.bottom - PILL_TIME_ONLY_H - 8,
            PILL_TIME_ONLY_W,
            PILL_TIME_ONLY_H,
            null_mut(),
            null_mut(),
            hinst,
            std::ptr::null(),
        );

        // Desktop-Only Session Widget (non-topmost HWND_BOTTOM — sits behind games, visible on desktop!)
        let desk_hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            cls_desk.as_ptr(),
            wide("LanCafe Session Widget").as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            work.right - DESK_WIDGET_W - 14,
            work.bottom - DESK_WIDGET_H - 12,
            DESK_WIDGET_W,
            DESK_WIDGET_H,
            null_mut(),
            null_mut(),
            hinst,
            std::ptr::null(),
        );

        // Top-right auto-fading layered low-time warning toast (non-intrusive, never stays stuck)
        let toast_hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            cls_toast.as_ptr(),
            wide("LanCafe Alert").as_ptr(),
            WS_POPUP,
            work.right - 352,
            work.top + 14,
            340,
            46,
            null_mut(),
            null_mut(),
            hinst,
            std::ptr::null(),
        );
        SetLayeredWindowAttributes(toast_hwnd, 0, 245, LWA_ALPHA);

        // Persistent visible bottom-right banner while Maintenance Mode is ON
        let maint_hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            cls_maint.as_ptr(),
            wide("Maintenance Mode").as_ptr(),
            WS_POPUP,
            work.right - MAINT_BANNER_W - 12,
            work.bottom - MAINT_BANNER_H - 8,
            MAINT_BANNER_W,
            MAINT_BANNER_H,
            null_mut(),
            null_mut(),
            hinst,
            std::ptr::null(),
        );

        let apps_hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            cls_apps.as_ptr(),
            wide("Allowed Apps").as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            work.right - 332,
            work.bottom - 312,
            320,
            260,
            null_mut(),
            null_mut(),
            hinst,
            std::ptr::null(),
        );

        let chat_hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            cls_chat.as_ptr(),
            wide("Message Cashier").as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            work.right - 332,
            work.bottom - 182,
            320,
            130,
            null_mut(),
            null_mut(),
            hinst,
            std::ptr::null(),
        );

        let btn_cls = wide("BUTTON");
        let edit_cls = wide("EDIT");
        let font_timer = CreateFontW(15, 0, 0, 0, 700, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, DEFAULT_PITCH as u32, wide("Consolas").as_ptr());
        let font_desk_timer = CreateFontW(26, 0, 0, 0, 700, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, DEFAULT_PITCH as u32, wide("Consolas").as_ptr());
        let font_ui = CreateFontW(14, 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, DEFAULT_PITCH as u32, wide("Segoe UI").as_ptr());
        let font_small = CreateFontW(12, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, DEFAULT_PITCH as u32, wide("Segoe UI").as_ptr());
        let br_dark_edit = CreateSolidBrush(rgb(0x1C, 0x25, 0x32));

        let btn_desk_hub = CreateWindowExW(0, btn_cls.as_ptr(), wide("Open Hub").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, 12, DESK_WIDGET_H - 38, 120, 28, desk_hwnd, IDC_DESK_OPEN_HUB as _, hinst, std::ptr::null());
        let btn_desk_end = CreateWindowExW(0, btn_cls.as_ptr(), wide("End Session").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, 140, DESK_WIDGET_H - 38, 124, 28, desk_hwnd, IDC_DESK_END_SESSION as _, hinst, std::ptr::null());
        SendMessageW(btn_desk_hub, WM_SETFONT, font_ui as usize, 1);
        SendMessageW(btn_desk_end, WM_SETFONT, font_ui as usize, 1);
        let tip_desk = create_tooltip_host(hinst, desk_hwnd);
        attach_win32_tooltip(tip_desk, desk_hwnd, btn_desk_hub, "Open LanCafe Games Client Hub (Games, Promo Codes & Chat)");
        attach_win32_tooltip(tip_desk, desk_hwnd, btn_desk_end, "Log out (Members save balance) or End Session (with confirmation)");

        let btn_menu = CreateWindowExW(0, btn_cls.as_ptr(), wide("≡").as_ptr(), WS_CHILD | BS_OWNERDRAW as u32, PILL_FULL_W - 50, 4, 22, 24, hwnd, IDC_PILL_MENU as _, hinst, std::ptr::null());
        let btn_hide = CreateWindowExW(0, btn_cls.as_ptr(), wide("–").as_ptr(), WS_CHILD | BS_OWNERDRAW as u32, PILL_FULL_W - 26, 4, 22, 24, hwnd, IDC_PILL_HIDE as _, hinst, std::ptr::null());
        SendMessageW(btn_menu, WM_SETFONT, font_ui as usize, 1);
        SendMessageW(btn_hide, WM_SETFONT, font_ui as usize, 1);

        let tip = create_tooltip_host(hinst, hwnd);
        attach_win32_tooltip(tip, hwnd, btn_menu, "Menu: Allowed Apps, Message Cashier, or End Session");
        attach_win32_tooltip(tip, hwnd, btn_hide, "Hide timer pill to System Tray (Ctrl+Alt+T or click tray icon to show)");

        let b_apps_close = CreateWindowExW(0, btn_cls.as_ptr(), wide("×").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, 286, 8, 26, 24, apps_hwnd, IDC_APPS_CLOSE as _, hinst, std::ptr::null());
        SendMessageW(b_apps_close, WM_SETFONT, font_ui as usize, 1);

        let b_chat_close = CreateWindowExW(0, btn_cls.as_ptr(), wide("×").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, 286, 8, 26, 24, chat_hwnd, IDC_CHAT_CLOSE as _, hinst, std::ptr::null());
        let chat_edit = CreateWindowExW(WS_EX_CLIENTEDGE, edit_cls.as_ptr(), wide("").as_ptr(), WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32, 14, 48, 292, 30, chat_hwnd, IDC_CHAT_EDIT as _, hinst, std::ptr::null());
        let b_chat_send = CreateWindowExW(0, btn_cls.as_ptr(), wide("Send Message").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, 14, 88, 292, 30, chat_hwnd, IDC_CHAT_SEND as _, hinst, std::ptr::null());
        let _ = (dip(1, system_dpi_scale()),);
        SendMessageW(chat_edit, EM_SETCUEBANNER, 1, wide("Type a message for the Cashier...").as_ptr() as isize);
        for h in [b_chat_close, chat_edit, b_chat_send] {
            SendMessageW(h, WM_SETFONT, font_ui as usize, 1);
        }

        // Register OS-level fullscreen-safe hotkey: Ctrl+Alt+T
        let _ = RegisterHotKey(hwnd, HOTKEY_TOGGLE_TIMER, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_T_KEY);
        let wm_taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());

        HUD_PTR = Box::into_raw(Box::new(HudShared {
            state: SessionHudState::default(),
            client,
            pill_hwnd: hwnd,
            desk_hwnd,
            btn_desk_end,
            btn_menu,
            btn_hide,
            toast_hwnd,
            apps_hwnd,
            chat_hwnd,
            chat_edit,
            apps_buttons: Vec::new(),
            tray_icon,
            tray_added: false,
            wm_taskbar_created,
            last_tray_check_mono: monotonic_ms(),
            user_hidden: false,
            auto_unhid_5m: false,
            session_visible: false,
            hide_hint_shown: false,
            open_hub_requested: false,
            toggle_widget_mode_requested: false,
            toast_text: String::new(),
            toast_shown_mono: 0,
            font_timer,
            font_desk_timer,
            font_ui,
            font_small,
            br_dark_edit,
            hinst,
        }));

        ensure_tray_icon(&mut *HUD_PTR, true);

        Self {
            hwnd,
            desk_hwnd,
            toast_hwnd,
            maint_hwnd,
            apps_hwnd,
            chat_hwnd,
        }
    }

    pub unsafe fn poll_maintenance_tick(&self) {
        if !HUD_PTR.is_null() {
            let s = &mut *HUD_PTR;
            let now = monotonic_ms();
            if now.saturating_sub(s.last_tray_check_mono) >= 2000 {
                s.last_tray_check_mono = now;
                ensure_tray_icon(s, false);
            }
        }
    }

    pub unsafe fn set_maintenance_banner(&self, active: bool) {
        if active {
            let work = primary_work_area();
            SetWindowPos(
                self.maint_hwnd,
                HWND_TOPMOST,
                work.right - MAINT_BANNER_W - 12,
                work.bottom - MAINT_BANNER_H - 8,
                MAINT_BANNER_W,
                MAINT_BANNER_H,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            InvalidateRect(self.maint_hwnd, std::ptr::null(), 1);
        } else {
            ShowWindow(self.maint_hwnd, SW_HIDE);
        }
    }

    pub unsafe fn update(&self, state: SessionHudState) {
        if !HUD_PTR.is_null() {
            let s = &mut *HUD_PTR;
            let is_countdown = state.session.mode == "prepaid" || state.session.mode == "member";
            let rem = state.session.remaining_seconds();
            s.state = state;
            s.session_visible = true;
            if is_countdown {
                if rem > 300 {
                    s.auto_unhid_5m = false;
                } else if rem > 0 && !s.auto_unhid_5m {
                    s.auto_unhid_5m = true;
                    restore_timer_pill(s);
                    return;
                }
            }
            if !s.user_hidden {
                restore_timer_pill(s);
            }
        }
    }

    pub unsafe fn toggle_user_hidden(&self) {
        if !HUD_PTR.is_null() {
            let s = &mut *HUD_PTR;
            toggle_or_restore_pill(s);
        }
    }

    pub unsafe fn on_low_time_warning(&self, remaining_seconds: i64, play_chime: bool) {
        if !HUD_PTR.is_null() {
            let s = &mut *HUD_PTR;
            if s.session_visible {
                restore_timer_pill(s);
            }
            if play_chime {
                use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
                let _ = MessageBeep(MB_ICONASTERISK);
            }
            show_toast_inner(
                s,
                &format!("Low Time: {} remaining!", format_duration_hms(remaining_seconds)),
            );
        }
    }

    pub unsafe fn hide(&self) {
        if !HUD_PTR.is_null() {
            let s = &mut *HUD_PTR;
            s.session_visible = false;
            s.user_hidden = false;
            s.auto_unhid_5m = false;
        }
        ShowWindow(self.hwnd, SW_HIDE);
        ShowWindow(self.desk_hwnd, SW_HIDE);
        ShowWindow(self.toast_hwnd, SW_HIDE);
        ShowWindow(self.apps_hwnd, SW_HIDE);
        ShowWindow(self.chat_hwnd, SW_HIDE);
    }

    pub unsafe fn take_open_hub_request(&self) -> bool {
        if HUD_PTR.is_null() {
            return false;
        }
        let s = &mut *HUD_PTR;
        let v = s.open_hub_requested;
        s.open_hub_requested = false;
        v
    }

    pub unsafe fn take_toggle_widget_mode_request(&self) -> bool {
        if HUD_PTR.is_null() {
            return false;
        }
        let s = &mut *HUD_PTR;
        let v = s.toggle_widget_mode_requested;
        s.toggle_widget_mode_requested = false;
        v
    }

    pub unsafe fn show_toast(&self, text: &str) {
        if !HUD_PTR.is_null() {
            show_toast_inner(&mut *HUD_PTR, text);
        }
    }

    pub unsafe fn remove_tray_icon_now(&self) {
        let _ = ShowWindow(self.maint_hwnd, SW_HIDE);
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = 1;
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        if !HUD_PTR.is_null() {
            (*HUD_PTR).tray_added = false;
        }
    }
}

impl Drop for SessionHudWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_TOGGLE_TIMER);
            self.remove_tray_icon_now();
            if !HUD_PTR.is_null() {
                let b = Box::from_raw(HUD_PTR);
                HUD_PTR = null_mut();
                let _ = DeleteObject(b.font_timer);
                let _ = DeleteObject(b.font_desk_timer);
                let _ = DeleteObject(b.font_ui);
                let _ = DeleteObject(b.font_small);
                let _ = DeleteObject(b.br_dark_edit);
            }
        }
    }
}

unsafe fn ensure_tray_icon(s: &mut HudShared, force_readd: bool) {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = s.pill_hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY_CALLBACK;
    nid.hIcon = s.tray_icon;
    let tip_w = wide("LanCafe Client — Click to show timer (Ctrl+Alt+T)");
    for (i, ch) in tip_w.iter().take(nid.szTip.len() - 1).enumerate() {
        nid.szTip[i] = *ch;
    }

    if force_readd || !s.tray_added {
        s.tray_added = Shell_NotifyIconW(NIM_ADD, &nid) != 0;
    } else if Shell_NotifyIconW(NIM_MODIFY, &nid) == 0 {
        s.tray_added = Shell_NotifyIconW(NIM_ADD, &nid) != 0;
    }
}

unsafe fn restore_timer_pill(s: &mut HudShared) {
    s.user_hidden = false;
    if !s.session_visible {
        return;
    }
    let work = primary_work_area();
    if s.state.desktop_widget_mode {
        // Desktop-Only Mode: hide topmost pill, show non-topmost card strictly at HWND_BOTTOM
        ShowWindow(s.pill_hwnd, SW_HIDE);
        let can_end = s.state.session.mode == "member" || s.state.allow_guest_end;
        ShowWindow(s.btn_desk_end, if can_end { SW_SHOW } else { SW_HIDE });
        SetWindowTextW(
            s.btn_desk_end,
            wide(if s.state.session.mode == "member" {
                "Log Out"
            } else if s.state.session.mode == "open_time" {
                "End & Pay"
            } else {
                "End Session"
            })
            .as_ptr(),
        );
        SetWindowPos(
            s.desk_hwnd,
            HWND_BOTTOM,
            work.right - DESK_WIDGET_W - 14,
            work.bottom - DESK_WIDGET_H - 12,
            DESK_WIDGET_W,
            DESK_WIDGET_H,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        InvalidateRect(s.desk_hwnd, std::ptr::null(), 1);
        return;
    }

    ShowWindow(s.desk_hwnd, SW_HIDE);
    let (pw, ph) = if s.state.time_only_mode {
        (PILL_TIME_ONLY_W, PILL_TIME_ONLY_H)
    } else {
        (PILL_FULL_W, PILL_FULL_H)
    };
    let btn_cmd = if s.state.time_only_mode { SW_HIDE } else { SW_SHOW };
    ShowWindow(s.btn_menu, btn_cmd);
    ShowWindow(s.btn_hide, btn_cmd);

    SetWindowPos(
        s.pill_hwnd,
        HWND_TOPMOST,
        work.right - pw - 12,
        work.bottom - ph - 8,
        pw,
        ph,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
    ShowWindow(s.pill_hwnd, SW_SHOWNOACTIVATE);
    InvalidateRect(s.pill_hwnd, std::ptr::null(), 1);
}

unsafe fn hide_timer_pill(s: &mut HudShared) {
    s.user_hidden = true;
    ShowWindow(s.pill_hwnd, SW_HIDE);
    ShowWindow(s.desk_hwnd, SW_HIDE);
    if !s.hide_hint_shown {
        s.hide_hint_shown = true;
        show_toast_inner(
            s,
            "Timer hidden — click LanCafe tray icon or press Ctrl+Alt+T to show",
        );
    }
}

unsafe fn toggle_or_restore_pill(s: &mut HudShared) {
    if !s.session_visible {
        return;
    }
    if s.user_hidden {
        restore_timer_pill(s);
    } else {
        hide_timer_pill(s);
    }
}

unsafe fn show_toast_inner(s: &mut HudShared, text: &str) {
    let work = primary_work_area();
    s.toast_text = text.to_string();
    s.toast_shown_mono = monotonic_ms();
    SetLayeredWindowAttributes(s.toast_hwnd, 0, 245, LWA_ALPHA);
    SetWindowPos(
        s.toast_hwnd,
        HWND_TOPMOST,
        work.right - 352,
        work.top + 14,
        340,
        46,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
    InvalidateRect(s.toast_hwnd, std::ptr::null(), 1);
    SetTimer(s.toast_hwnd, TIMER_TOAST_FADE, 50, None);
}

unsafe fn rebuild_and_show_apps_popup(s: &mut HudShared) {
    for b in s.apps_buttons.drain(..) {
        let _ = DestroyWindow(b);
    }
    let btn_cls = wide("BUTTON");
    let count = s.state.catalog.len();
    let card_h = (56 + (count.max(1) as i32) * 38).clamp(110, 420);
    let work = primary_work_area();
    let pill_h = if s.state.time_only_mode { PILL_TIME_ONLY_H } else { PILL_FULL_H };
    SetWindowPos(
        s.apps_hwnd,
        HWND_TOPMOST,
        work.right - 332,
        (work.bottom - card_h - pill_h - 16).max(work.top + 10),
        320,
        card_h,
        SWP_SHOWWINDOW,
    );

    for (i, app) in s.state.catalog.iter().enumerate() {
        let label = format!("  [{}]  {}", app.category, app.name);
        let y = 44 + (i as i32) * 36;
        let btn = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            wide(&label).as_ptr(),
            WS_CHILD | WS_VISIBLE | BS_LEFT as u32 | BS_PUSHBUTTON as u32,
            14,
            y,
            292,
            30,
            s.apps_hwnd,
            (IDC_APPS_BASE + i) as _,
            s.hinst,
            std::ptr::null(),
        );
        SendMessageW(btn, WM_SETFONT, s.font_ui as usize, 1);
        s.apps_buttons.push(btn);
    }
    InvalidateRect(s.apps_hwnd, std::ptr::null(), 1);
}

unsafe fn show_pill_or_tray_menu(hwnd: HWND, s: &mut HudShared) {
    let menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, MENU_OPEN_HUB, wide("Open LanCafe Games Hub...").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    let mode_lbl = if s.state.desktop_widget_mode {
        "Switch to Compact Topmost Pill"
    } else {
        "Switch to Desktop-Only Widget"
    };
    AppendMenuW(menu, MF_STRING, MENU_TOGGLE_WIDGET_MODE, wide(mode_lbl).as_ptr());
    let toggle_lbl = if s.user_hidden { "Show Timer" } else { "Hide Timer" };
    AppendMenuW(menu, MF_STRING, MENU_TOGGLE_TIMER, wide(toggle_lbl).as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    AppendMenuW(menu, MF_STRING, MENU_OPEN_APPS, wide("Quick Apps Menu...").as_ptr());
    AppendMenuW(menu, MF_STRING, MENU_OPEN_CHAT, wide("Quick Cashier Message...").as_ptr());
    if s.state.session.mode == "member" || s.state.allow_guest_end {
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        let end_lbl = if s.state.session.mode == "member" {
            "Log Out & Save Balance"
        } else if s.state.session.mode == "open_time" {
            "End & Pay Cashier"
        } else {
            "End Session"
        };
        AppendMenuW(menu, MF_STRING, MENU_END_SESSION, wide(end_lbl).as_ptr());
    }
    // Intentionally NO Exit / Quit / Close item so customers cannot terminate the client!
    let mut pt = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, std::ptr::null());
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);

    match cmd as usize {
        MENU_OPEN_HUB => s.open_hub_requested = true,
        MENU_TOGGLE_WIDGET_MODE => s.toggle_widget_mode_requested = true,
        MENU_TOGGLE_TIMER => toggle_or_restore_pill(s),
        MENU_OPEN_APPS => rebuild_and_show_apps_popup(s),
        MENU_OPEN_CHAT => {
            let work = primary_work_area();
            let pill_h = if s.state.time_only_mode { PILL_TIME_ONLY_H } else { PILL_FULL_H };
            SetWindowPos(
                s.chat_hwnd,
                HWND_TOPMOST,
                work.right - 332,
                (work.bottom - 130 - pill_h - 16).max(work.top + 10),
                320,
                130,
                SWP_SHOWWINDOW,
            );
            let _ = windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(s.chat_edit);
        }
        MENU_END_SESSION => {
            let _ = send_end_or_logout_with_confirm(hwnd, &s.client, &s.state.session);
        }
        _ => {}
    }
}

unsafe extern "system" fn hud_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if !HUD_PTR.is_null() {
        let s = &mut *HUD_PTR;
        if s.wm_taskbar_created != 0 && msg == s.wm_taskbar_created {
            ensure_tray_icon(s, true);
            return 0;
        }
    }

    match msg {
        WM_CLOSE => 0,
        WM_DRAWITEM => {
            if !HUD_PTR.is_null() {
                let s = &*HUD_PTR;
                return draw_modern_button(lparam, ClientBtnStyle::Secondary, s.font_ui, rgb(0x11, 0x18, 0x22));
            }
            0
        }
        WM_NCHITTEST => HTCLIENT as isize, // Fixed position — NON-DRAGGABLE!
        WM_APP_OPEN_HUB => {
            if !HUD_PTR.is_null() {
                (*HUD_PTR).open_hub_requested = true;
            }
            0
        }
        WM_RBUTTONUP | WM_CONTEXTMENU => {
            if !HUD_PTR.is_null() {
                show_pill_or_tray_menu(hwnd, &mut *HUD_PTR);
            }
            0
        }
        WM_HOTKEY => {
            if !HUD_PTR.is_null() && wparam as i32 == HOTKEY_TOGGLE_TIMER {
                toggle_or_restore_pill(&mut *HUD_PTR);
            }
            0
        }
        WM_TRAY_CALLBACK => {
            if !HUD_PTR.is_null() {
                let s = &mut *HUD_PTR;
                let event = (lparam as u32) & 0xFFFF;
                if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                    if s.session_visible {
                        restore_timer_pill(s);
                        s.open_hub_requested = true;
                    }
                } else if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                    show_pill_or_tray_menu(hwnd, s);
                }
            }
            0
        }
        WM_COMMAND => {
            if !HUD_PTR.is_null() {
                let s = &mut *HUD_PTR;
                match wparam & 0xFFFF {
                    IDC_PILL_MENU => show_pill_or_tray_menu(hwnd, s),
                    IDC_PILL_HIDE => hide_timer_pill(s),
                    _ => {}
                }
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !HUD_PTR.is_null() {
                let s = &*HUD_PTR;
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let bg = CreateSolidBrush(rgb(0x11, 0x18, 0x22));
                FillRect(hdc, &rc, bg);
                DeleteObject(bg);

                let accent_col = if s.state.session.mode == "open_time" {
                    rgb(0xF5, 0x9E, 0x0B)
                } else if s.state.session.remaining_seconds() <= 300 {
                    rgb(0xEF, 0x44, 0x44)
                } else {
                    rgb(0x22, 0xC5, 0x5E)
                };
                let bar_br = CreateSolidBrush(accent_col);
                FillRect(hdc, &RECT { left: 0, top: 0, right: 3, bottom: rc.bottom }, bar_br);
                DeleteObject(bar_br);

                SelectObject(hdc, s.font_timer);
                SetBkMode(hdc, TRANSPARENT as i32);
                SetTextColor(hdc, rgb(0xEE, 0xF2, 0xF7));
                let txt = if s.state.session.mode == "open_time" {
                    let due = open_time_session_billable_pesos(
                        s.state.session.elapsed_seconds,
                        s.state.session.rate_seconds_per_peso.max(10),
                        s.state.session.min_open_pesos,
                    );
                    let m = s.state.session.elapsed_seconds / 60;
                    format!("{m}m • ₱{due}")
                } else {
                    format_duration_hms(s.state.session.remaining_seconds())
                };
                if s.state.time_only_mode {
                    let mut tr = RECT { left: 4, top: 0, right: rc.right - 2, bottom: rc.bottom };
                    DrawTextW(hdc, wide(&txt).as_ptr(), -1, &mut tr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                } else {
                    let mut tr = RECT { left: 10, top: 0, right: rc.right - 54, bottom: rc.bottom };
                    DrawTextW(hdc, wide(&txt).as_ptr(), -1, &mut tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                }
            }
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn maint_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => 0,
        WM_DRAWITEM => {
            if !HUD_PTR.is_null() {
                let s = &*HUD_PTR;
                return draw_modern_button(lparam, ClientBtnStyle::Secondary, s.font_ui, rgb(0x11, 0x18, 0x22));
            }
            0
        }
        WM_NCHITTEST => HTCLIENT as isize,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !HUD_PTR.is_null() {
                let s = &*HUD_PTR;
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let bg = CreateSolidBrush(rgb(0x0D, 0x22, 0x24));
                FillRect(hdc, &rc, bg);
                DeleteObject(bg);
                let pen = CreatePen(PS_SOLID, 1, rgb(0x14, 0xB8, 0xA6));
                let old_pen = SelectObject(hdc, pen);
                let old_br = SelectObject(hdc, GetStockObject(NULL_BRUSH));
                Rectangle(hdc, rc.left, rc.top, rc.right, rc.bottom);
                SelectObject(hdc, old_pen);
                SelectObject(hdc, old_br);
                DeleteObject(pen);
                SelectObject(hdc, s.font_small);
                SetBkMode(hdc, TRANSPARENT as i32);
                SetTextColor(hdc, rgb(0x2D, 0xD4, 0xBF));
                let mut tr = RECT { left: 8, top: 0, right: rc.right - 8, bottom: rc.bottom };
                DrawTextW(
                    hdc,
                    wide("▲ MAINTENANCE MODE (UNRESTRICTED)").as_ptr(),
                    -1,
                    &mut tr,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
            }
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn desk_widget_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => 0,
        WM_NCHITTEST => HTCLIENT as isize,
        WM_WINDOWPOSCHANGING => {
            // Keep strictly at desktop level (HWND_BOTTOM), never jumping over fullscreen games!
            if lparam != 0 {
                let wp = &mut *(lparam as *mut WINDOWPOS);
                wp.hwndInsertAfter = HWND_BOTTOM;
            }
            0
        }
        WM_RBUTTONUP | WM_CONTEXTMENU => {
            if !HUD_PTR.is_null() {
                show_pill_or_tray_menu(hwnd, &mut *HUD_PTR);
            }
            0
        }
        WM_DRAWITEM => {
            if !HUD_PTR.is_null() {
                let s = &*HUD_PTR;
                let style = match wparam & 0xFFFF {
                    IDC_DESK_OPEN_HUB => ClientBtnStyle::Primary,
                    IDC_DESK_END_SESSION => ClientBtnStyle::Danger,
                    _ => ClientBtnStyle::Secondary,
                };
                return draw_modern_button(lparam, style, s.font_ui, rgb(0x11, 0x17, 0x22));
            }
            0
        }
        WM_COMMAND => {
            if !HUD_PTR.is_null() {
                let s = &mut *HUD_PTR;
                match wparam & 0xFFFF {
                    IDC_DESK_OPEN_HUB => s.open_hub_requested = true,
                    IDC_DESK_END_SESSION => {
                        let _ = send_end_or_logout_with_confirm(hwnd, &s.client, &s.state.session);
                    }
                    _ => {}
                }
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !HUD_PTR.is_null() {
                let s = &*HUD_PTR;
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let bg = CreateSolidBrush(rgb(0x11, 0x17, 0x22));
                FillRect(hdc, &rc, bg);
                DeleteObject(bg);

                let accent = if s.state.session.mode == "open_time" {
                    rgb(0xF5, 0x9E, 0x0B)
                } else if s.state.session.mode == "member" {
                    rgb(0xA8, 0x55, 0xF7)
                } else if s.state.session.remaining_seconds() <= 300 {
                    rgb(0xEF, 0x44, 0x44)
                } else {
                    rgb(0x22, 0xC5, 0x5E)
                };
                let pen = CreatePen(PS_SOLID, 1, rgb(0x2B, 0x37, 0x48));
                let old_pen = SelectObject(hdc, pen);
                let old_br = SelectObject(hdc, GetStockObject(NULL_BRUSH));
                Rectangle(hdc, rc.left, rc.top, rc.right, rc.bottom);
                SelectObject(hdc, old_pen);
                SelectObject(hdc, old_br);
                DeleteObject(pen);
                let top_br = CreateSolidBrush(accent);
                FillRect(hdc, &RECT { left: 0, top: 0, right: rc.right, bottom: 3 }, top_br);
                DeleteObject(top_br);

                SetBkMode(hdc, TRANSPARENT as i32);
                SelectObject(hdc, s.font_small);
                SetTextColor(hdc, accent);
                let badge = if s.state.unread_chat > 0 {
                    format!("{}  •  {} NEW MSG", s.state.session.display_user, s.state.unread_chat)
                } else {
                    format!("{}  •  DESKTOP WIDGET", s.state.session.display_user)
                };
                let mut br = RECT { left: 12, top: 10, right: rc.right - 12, bottom: 28 };
                DrawTextW(hdc, wide(&badge).as_ptr(), -1, &mut br, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);

                let timer_txt = if s.state.session.mode == "open_time" {
                    format_duration_hms(s.state.session.elapsed_seconds)
                } else {
                    format_duration_hms(s.state.session.remaining_seconds())
                };
                SelectObject(hdc, s.font_desk_timer);
                SetTextColor(hdc, rgb(0xEE, 0xF2, 0xF7));
                let mut tr = RECT { left: 12, top: 28, right: rc.right - 12, bottom: 66 };
                DrawTextW(hdc, wide(&timer_txt).as_ptr(), -1, &mut tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

                SelectObject(hdc, s.font_small);
                SetTextColor(hdc, rgb(0x94, 0xA3, 0xB8));
                let sub = if s.state.session.mode == "open_time" {
                    let due = open_time_session_billable_pesos(
                        s.state.session.elapsed_seconds,
                        s.state.session.rate_seconds_per_peso.max(10),
                        s.state.session.min_open_pesos,
                    );
                    if s.state.session.min_open_pesos > 1 {
                        format!("Current Bill: ₱{due} (Min ₱{})", s.state.session.min_open_pesos)
                    } else {
                        format!("Current Bill: ₱{due}")
                    }
                } else if let Some(bal) = s.state.member_balance_centavos {
                    format!("Wallet Balance: {}", format_pesos_exact(bal))
                } else {
                    "Prepaid Time Remaining".into()
                };
                let mut sr = RECT { left: 12, top: 66, right: rc.right - 12, bottom: 86 };
                DrawTextW(hdc, wide(&sub).as_ptr(), -1, &mut sr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            }
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn apps_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_DRAWITEM => {
            if !HUD_PTR.is_null() {
                let s = &*HUD_PTR;
                let style = if (wparam & 0xFFFF) == IDC_CHAT_SEND {
                    ClientBtnStyle::Primary
                } else {
                    ClientBtnStyle::Secondary
                };
                return draw_modern_button(lparam, style, s.font_ui, rgb(0x13, 0x1A, 0x24));
            }
            0
        }
        WM_COMMAND => {
            if !HUD_PTR.is_null() {
                let s = &*HUD_PTR;
                let id = wparam & 0xFFFF;
                if id == IDC_APPS_CLOSE {
                    ShowWindow(hwnd, SW_HIDE);
                } else if id >= IDC_APPS_BASE {
                    if let Some(app) = s.state.catalog.get(id - IDC_APPS_BASE) {
                        let _ = spawn_as_interactive_user(Path::new(&app.exe_path), &app.args, None);
                        ShowWindow(hwnd, SW_HIDE);
                    }
                }
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !HUD_PTR.is_null() {
                let s = &*HUD_PTR;
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let bg = CreateSolidBrush(rgb(0x13, 0x1A, 0x24));
                FillRect(hdc, &rc, bg);
                DeleteObject(bg);
                SetBkMode(hdc, TRANSPARENT as i32);
                SelectObject(hdc, s.font_ui);
                SetTextColor(hdc, rgb(0xEE, 0xF2, 0xF7));
                let mut tr = RECT { left: 14, top: 10, right: 270, bottom: 34 };
                DrawTextW(hdc, wide("Allowed Apps & Games").as_ptr(), -1, &mut tr, DT_LEFT | DT_SINGLELINE);
                if s.state.catalog.is_empty() {
                    SelectObject(hdc, s.font_small);
                    SetTextColor(hdc, rgb(0x94, 0xA3, 0xB8));
                    let mut er = RECT { left: 14, top: 52, right: rc.right - 14, bottom: 84 };
                    DrawTextW(hdc, wide("No apps configured on the Server yet.").as_ptr(), -1, &mut er, DT_LEFT | DT_SINGLELINE);
                }
            }
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn chat_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_DRAWITEM => {
            if !HUD_PTR.is_null() {
                let s = &*HUD_PTR;
                let style = if (wparam & 0xFFFF) == IDC_CHAT_SEND {
                    ClientBtnStyle::Primary
                } else {
                    ClientBtnStyle::Secondary
                };
                return draw_modern_button(lparam, style, s.font_ui, rgb(0x13, 0x1A, 0x24));
            }
            0
        }
        WM_CTLCOLOREDIT => {
            if !HUD_PTR.is_null() {
                let hdc = wparam as HDC;
                SetTextColor(hdc, rgb(0xEE, 0xF2, 0xF7));
                SetBkColor(hdc, rgb(0x1C, 0x25, 0x32));
                return (*HUD_PTR).br_dark_edit as isize;
            }
            0
        }
        WM_COMMAND => {
            if !HUD_PTR.is_null() {
                let s = &*HUD_PTR;
                match wparam & 0xFFFF {
                    IDC_CHAT_CLOSE => {
                        ShowWindow(hwnd, SW_HIDE);
                    }
                    IDC_CHAT_SEND => {
                        let mut buf = [0u16; 256];
                        let n = GetWindowTextW(s.chat_edit, buf.as_mut_ptr(), buf.len() as i32);
                        let raw = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
                        let body = if raw.trim().is_empty() {
                            "Assistance requested at this station.".to_string()
                        } else {
                            raw.trim().to_string()
                        };
                        s.client.send(WireMessage::ChatMsg {
                            sender: s.state.session.display_user.clone(),
                            body,
                            sent_utc_ms: s.client.clock_sync.now_utc_ms(),
                        });
                        SetWindowTextW(s.chat_edit, wide("").as_ptr());
                        ShowWindow(hwnd, SW_HIDE);
                    }
                    _ => {}
                }
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !HUD_PTR.is_null() {
                let s = &*HUD_PTR;
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let bg = CreateSolidBrush(rgb(0x13, 0x1A, 0x24));
                FillRect(hdc, &rc, bg);
                DeleteObject(bg);
                SetBkMode(hdc, TRANSPARENT as i32);
                SelectObject(hdc, s.font_ui);
                SetTextColor(hdc, rgb(0xEE, 0xF2, 0xF7));
                let mut tr = RECT { left: 14, top: 10, right: 270, bottom: 34 };
                DrawTextW(hdc, wide("Message Cashier").as_ptr(), -1, &mut tr, DT_LEFT | DT_SINGLELINE);
            }
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn toast_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            if !HUD_PTR.is_null() && wparam == TIMER_TOAST_FADE {
                let s = &*HUD_PTR;
                let elapsed = monotonic_ms().saturating_sub(s.toast_shown_mono);
                if elapsed >= TOAST_HOLD_MS + TOAST_FADE_MS {
                    KillTimer(hwnd, TIMER_TOAST_FADE);
                    ShowWindow(hwnd, SW_HIDE);
                } else if elapsed > TOAST_HOLD_MS {
                    let frac = (elapsed - TOAST_HOLD_MS) as f32 / TOAST_FADE_MS as f32;
                    let alpha = ((1.0 - frac.clamp(0.0, 1.0)) * 245.0) as u8;
                    SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
                }
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !HUD_PTR.is_null() {
                let s = &*HUD_PTR;
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let br = CreateSolidBrush(rgb(0x1B, 0x24, 0x32));
                FillRect(hdc, &rc, br);
                DeleteObject(br);
                let accent = CreateSolidBrush(rgb(0xF5, 0x9E, 0x0B));
                FillRect(hdc, &RECT { left: 0, top: 0, right: 4, bottom: rc.bottom }, accent);
                DeleteObject(accent);
                SelectObject(hdc, s.font_ui);
                SetBkMode(hdc, TRANSPARENT as i32);
                SetTextColor(hdc, rgb(0xFF, 0xD4, 0x00));
                let mut tr = RECT { left: 14, top: 0, right: rc.right - 12, bottom: rc.bottom };
                DrawTextW(hdc, wide(&s.toast_text).as_ptr(), -1, &mut tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            }
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
