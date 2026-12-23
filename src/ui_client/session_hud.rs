use crate::billing::open_time_billable_pesos;
use crate::config::format_duration_hms;
use crate::db::repo::AppCatalogEntry;
use crate::net::client::{ClientSessionSnapshot, LanClient};
use crate::net::protocol::WireMessage;
use crate::ui_client::{attach_win32_tooltip, create_tooltip_host, wide};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::EM_SETCUEBANNER;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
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

const MENU_TOGGLE_TIMER: usize = 301;
const MENU_OPEN_APPS: usize = 302;
const MENU_OPEN_CHAT: usize = 303;
const MENU_END_SESSION: usize = 304;

const WM_TRAY_CALLBACK: u32 = WM_APP + 77;
const TIMER_TOAST_HIDE: usize = 2;

const PILL_W: i32 = 166;
const PILL_H: i32 = 32;

#[derive(Clone, Default)]
pub struct SessionHudState {
    pub session: ClientSessionSnapshot,
    pub allow_guest_end: bool,
    pub catalog: Vec<AppCatalogEntry>,
}

pub struct SessionHudWindow {
    hwnd: HWND,
    toast_hwnd: HWND,
    apps_hwnd: HWND,
    chat_hwnd: HWND,
    tray_added: bool,
}

struct HudShared {
    state: SessionHudState,
    client: LanClient,
    pill_hwnd: HWND,
    toast_hwnd: HWND,
    apps_hwnd: HWND,
    chat_hwnd: HWND,
    chat_edit: HWND,
    apps_buttons: Vec<HWND>,
    user_hidden: bool,
    session_visible: bool,
    hide_hint_shown: bool,
    toast_text: String,
    font_timer: HFONT,
    font_ui: HFONT,
    font_small: HFONT,
    br_dark_edit: HBRUSH,
    hinst: HINSTANCE,
}

static mut HUD_PTR: *mut HudShared = null_mut();

impl SessionHudWindow {
    pub unsafe fn create(hinst: HINSTANCE, client: LanClient) -> Self {
        let cls_pill = wide("LanCafeMinimalPill");
        let cls_toast = wide("LanCafeToast");
        let cls_apps = wide("LanCafeAppsCard");
        let cls_chat = wide("LanCafeChatCard");

        for (c, proc_fn, bg) in [
            (&cls_pill, hud_wnd_proc as _, rgb(0x11, 0x18, 0x22)),
            (&cls_toast, toast_wnd_proc as _, rgb(0x1B, 0x24, 0x32)),
            (&cls_apps, apps_wnd_proc as _, rgb(0x13, 0x1A, 0x24)),
            (&cls_chat, chat_wnd_proc as _, rgb(0x13, 0x1A, 0x24)),
        ] {
            RegisterClassW(&WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(proc_fn),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: null_mut(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: CreateSolidBrush(bg),
                lpszMenuName: std::ptr::null(),
                lpszClassName: c.as_ptr(),
            });
        }

        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        // Fixed non-draggable minimal top-right pill (166 x 32 px)
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            cls_pill.as_ptr(),
            wide("LanCafe Timer").as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            screen_w - PILL_W - 12,
            10,
            PILL_W,
            PILL_H,
            null_mut(),
            null_mut(),
            hinst,
            std::ptr::null(),
        );

        let toast_hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            cls_toast.as_ptr(),
            wide("LanCafe Alert").as_ptr(),
            WS_POPUP,
            screen_w - 352,
            48,
            340,
            42,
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
            screen_w - 332,
            48,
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
            screen_w - 332,
            48,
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
        let font_ui = CreateFontW(14, 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, DEFAULT_PITCH as u32, wide("Segoe UI").as_ptr());
        let font_small = CreateFontW(12, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, DEFAULT_PITCH as u32, wide("Segoe UI").as_ptr());
        let br_dark_edit = CreateSolidBrush(rgb(0x1C, 0x25, 0x32));

        let b_menu = CreateWindowExW(0, btn_cls.as_ptr(), wide("≡").as_ptr(), WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON as u32, PILL_W - 50, 4, 22, 24, hwnd, IDC_PILL_MENU as _, hinst, std::ptr::null());
        let b_hide = CreateWindowExW(0, btn_cls.as_ptr(), wide("–").as_ptr(), WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON as u32, PILL_W - 26, 4, 22, 24, hwnd, IDC_PILL_HIDE as _, hinst, std::ptr::null());
        SendMessageW(b_menu, WM_SETFONT, font_ui as usize, 1);
        SendMessageW(b_hide, WM_SETFONT, font_ui as usize, 1);

        let tip = create_tooltip_host(hinst, hwnd);
        attach_win32_tooltip(tip, hwnd, b_menu, "Menu: Allowed Apps, Message Cashier, or End Session");
        attach_win32_tooltip(tip, hwnd, b_hide, "Hide timer pill to System Tray (Ctrl+Shift+T or click tray icon to unhide)");

        // Allowed Apps popup close button
        let b_apps_close = CreateWindowExW(0, btn_cls.as_ptr(), wide("×").as_ptr(), WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON as u32, 286, 8, 26, 24, apps_hwnd, IDC_APPS_CLOSE as _, hinst, std::ptr::null());
        SendMessageW(b_apps_close, WM_SETFONT, font_ui as usize, 1);

        // Chat popup controls
        let b_chat_close = CreateWindowExW(0, btn_cls.as_ptr(), wide("×").as_ptr(), WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON as u32, 286, 8, 26, 24, chat_hwnd, IDC_CHAT_CLOSE as _, hinst, std::ptr::null());
        let chat_edit = CreateWindowExW(WS_EX_CLIENTEDGE, edit_cls.as_ptr(), wide("").as_ptr(), WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32, 14, 48, 292, 30, chat_hwnd, IDC_CHAT_EDIT as _, hinst, std::ptr::null());
        let b_chat_send = CreateWindowExW(0, btn_cls.as_ptr(), wide("Send Message").as_ptr(), WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON as u32, 14, 88, 292, 30, chat_hwnd, IDC_CHAT_SEND as _, hinst, std::ptr::null());
        SendMessageW(chat_edit, EM_SETCUEBANNER, 1, wide("Type a message for the Cashier...").as_ptr() as isize);
        for h in [b_chat_close, chat_edit, b_chat_send] {
            SendMessageW(h, WM_SETFONT, font_ui as usize, 1);
        }

        // Register System Tray Icon (no Exit option!)
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY_CALLBACK;
        nid.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        let tip_w = wide("LanCafe Timer — Click to show/hide (Ctrl+Shift+T)");
        for (i, ch) in tip_w.iter().take(nid.szTip.len() - 1).enumerate() {
            nid.szTip[i] = *ch;
        }
        let tray_added = Shell_NotifyIconW(NIM_ADD, &nid) != 0;

        HUD_PTR = Box::into_raw(Box::new(HudShared {
            state: SessionHudState::default(),
            client,
            pill_hwnd: hwnd,
            toast_hwnd,
            apps_hwnd,
            chat_hwnd,
            chat_edit,
            apps_buttons: Vec::new(),
            user_hidden: false,
            session_visible: false,
            hide_hint_shown: false,
            toast_text: String::new(),
            font_timer,
            font_ui,
            font_small,
            br_dark_edit,
            hinst,
        }));

        Self {
            hwnd,
            toast_hwnd,
            apps_hwnd,
            chat_hwnd,
            tray_added,
        }
    }

    pub unsafe fn update(&self, state: SessionHudState) {
        if !HUD_PTR.is_null() {
            let s = &mut *HUD_PTR;
            s.state = state;
            s.session_visible = true;
            if !s.user_hidden {
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                InvalidateRect(self.hwnd, std::ptr::null(), 1);
            }
        }
    }

    pub unsafe fn toggle_user_hidden(&self) {
        if !HUD_PTR.is_null() {
            let s = &mut *HUD_PTR;
            if !s.session_visible {
                return;
            }
            s.user_hidden = !s.user_hidden;
            if s.user_hidden {
                ShowWindow(self.hwnd, SW_HIDE);
                if !s.hide_hint_shown {
                    s.hide_hint_shown = true;
                    show_toast_inner(s, "Timer hidden — click tray icon or press Ctrl+Shift+T to unhide");
                }
            } else {
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                InvalidateRect(self.hwnd, std::ptr::null(), 1);
            }
        }
    }

    pub unsafe fn hide(&self) {
        if !HUD_PTR.is_null() {
            let s = &mut *HUD_PTR;
            s.session_visible = false;
        }
        ShowWindow(self.hwnd, SW_HIDE);
        ShowWindow(self.toast_hwnd, SW_HIDE);
        ShowWindow(self.apps_hwnd, SW_HIDE);
        ShowWindow(self.chat_hwnd, SW_HIDE);
    }

    pub unsafe fn show_toast(&self, text: &str) {
        if !HUD_PTR.is_null() {
            show_toast_inner(&mut *HUD_PTR, text);
        }
    }
}

impl Drop for SessionHudWindow {
    fn drop(&mut self) {
        if self.tray_added {
            unsafe {
                let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = self.hwnd;
                nid.uID = 1;
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
        }
    }
}

unsafe fn show_toast_inner(s: &mut HudShared, text: &str) {
    s.toast_text = text.to_string();
    ShowWindow(s.toast_hwnd, SW_SHOWNOACTIVATE);
    InvalidateRect(s.toast_hwnd, std::ptr::null(), 1);
    SetTimer(s.toast_hwnd, TIMER_TOAST_HIDE, 4500, None);
}

unsafe fn rebuild_and_show_apps_popup(s: &mut HudShared) {
    for b in s.apps_buttons.drain(..) {
        let _ = DestroyWindow(b);
    }
    let btn_cls = wide("BUTTON");
    let count = s.state.catalog.len();
    let card_h = (56 + (count.max(1) as i32) * 38).clamp(110, 420);
    let screen_w = GetSystemMetrics(SM_CXSCREEN);
    SetWindowPos(s.apps_hwnd, HWND_TOPMOST, screen_w - 332, 48, 320, card_h, SWP_SHOWWINDOW);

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
    let toggle_lbl = if s.user_hidden { "Show Timer Pill (Ctrl+Shift+T)" } else { "Hide Timer Pill (Ctrl+Shift+T)" };
    AppendMenuW(menu, MF_STRING, MENU_TOGGLE_TIMER, wide(toggle_lbl).as_ptr());
    AppendMenuW(menu, MF_STRING, MENU_OPEN_APPS, wide("Allowed Apps...").as_ptr());
    AppendMenuW(menu, MF_STRING, MENU_OPEN_CHAT, wide("Message Cashier...").as_ptr());
    if s.state.session.mode == "member" || s.state.allow_guest_end {
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        let end_lbl = if s.state.session.mode == "member" { "Logout & Save Balance" } else { "End Session" };
        AppendMenuW(menu, MF_STRING, MENU_END_SESSION, wide(end_lbl).as_ptr());
    }
    // Intentionally NO Exit / Close item so customers cannot terminate the client!
    let mut pt = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTALIGN, pt.x, pt.y, 0, hwnd, std::ptr::null());
    DestroyMenu(menu);

    match cmd as usize {
        MENU_TOGGLE_TIMER => {
            s.user_hidden = !s.user_hidden;
            ShowWindow(s.pill_hwnd, if s.user_hidden { SW_HIDE } else { SW_SHOWNOACTIVATE });
        }
        MENU_OPEN_APPS => {
            rebuild_and_show_apps_popup(s);
        }
        MENU_OPEN_CHAT => {
            let screen_w = GetSystemMetrics(SM_CXSCREEN);
            SetWindowPos(s.chat_hwnd, HWND_TOPMOST, screen_w - 332, 48, 320, 130, SWP_SHOWWINDOW);
            let _ = windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(s.chat_edit);
        }
        MENU_END_SESSION => {
            if let Some(sid) = s.state.session.session_id.clone() {
                if s.state.session.mode == "member" {
                    s.client.send(WireMessage::MemberLogoutRequest { session_id: sid });
                } else {
                    s.client.send(WireMessage::GuestEndRequest { session_id: sid });
                }
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn hud_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => 0, // Customers cannot close the timer pill
        WM_NCHITTEST => HTCLIENT as isize, // Fixed position — NON-DRAGGABLE!
        WM_TRAY_CALLBACK => {
            if !HUD_PTR.is_null() {
                let s = &mut *HUD_PTR;
                let event = (lparam as u32) & 0xFFFF;
                if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                    if s.session_visible {
                        s.user_hidden = !s.user_hidden;
                        ShowWindow(s.pill_hwnd, if s.user_hidden { SW_HIDE } else { SW_SHOWNOACTIVATE });
                    }
                } else if event == WM_RBUTTONUP {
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
                    IDC_PILL_HIDE => {
                        s.user_hidden = true;
                        ShowWindow(s.pill_hwnd, SW_HIDE);
                        if !s.hide_hint_shown {
                            s.hide_hint_shown = true;
                            show_toast_inner(s, "Timer hidden — click tray icon or press Ctrl+Shift+T to unhide");
                        }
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
                let bg = CreateSolidBrush(rgb(0x11, 0x18, 0x22));
                FillRect(hdc, &rc, bg);
                DeleteObject(bg);

                // Subtle 1px border & left status accent
                let accent_col = if s.state.session.mode == "open_time" {
                    rgb(0xF5, 0x9E, 0x0B)
                } else if s.state.session.remaining_seconds() <= 300 {
                    rgb(0xEF, 0x44, 0x44)
                } else {
                    rgb(0x22, 0xC5, 0x5E)
                };
                let bar_br = CreateSolidBrush(accent_col);
                FillRect(hdc, &RECT { left: 0, top: 0, right: 4, bottom: rc.bottom }, bar_br);
                DeleteObject(bar_br);

                SelectObject(hdc, s.font_timer);
                SetBkMode(hdc, TRANSPARENT as i32);
                SetTextColor(hdc, rgb(0xEE, 0xF2, 0xF7));
                let txt = if s.state.session.mode == "open_time" {
                    let due = open_time_billable_pesos(
                        s.state.session.elapsed_seconds,
                        s.state.session.rate_seconds_per_peso.max(10),
                        s.state.session.min_open_pesos,
                    );
                    let m = s.state.session.elapsed_seconds / 60;
                    format!("{m}m • ₱{due}")
                } else {
                    format_duration_hms(s.state.session.remaining_seconds())
                };
                let mut tr = RECT { left: 12, top: 8, right: PILL_W - 54, bottom: rc.bottom - 2 };
                DrawTextW(hdc, wide(&txt).as_ptr(), -1, &mut tr, DT_LEFT | DT_SINGLELINE);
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
        WM_COMMAND => {
            if !HUD_PTR.is_null() {
                let s = &*HUD_PTR;
                let id = wparam & 0xFFFF;
                if id == IDC_APPS_CLOSE {
                    ShowWindow(hwnd, SW_HIDE);
                } else if id >= IDC_APPS_BASE {
                    if let Some(app) = s.state.catalog.get(id - IDC_APPS_BASE) {
                        let _ = std::process::Command::new(&app.exe_path).spawn();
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
            KillTimer(hwnd, TIMER_TOAST_HIDE);
            ShowWindow(hwnd, SW_HIDE);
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
                SelectObject(hdc, s.font_ui);
                SetBkMode(hdc, TRANSPARENT as i32);
                SetTextColor(hdc, rgb(0xFF, 0xD4, 0x00));
                let mut tr = RECT { left: 12, top: 11, right: rc.right - 10, bottom: rc.bottom - 6 };
                DrawTextW(hdc, wide(&s.toast_text).as_ptr(), -1, &mut tr, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS);
            }
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
