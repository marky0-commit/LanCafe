use crate::billing::open_time_billable_pesos;
use crate::config::format_duration_hms;
use crate::db::repo::AppCatalogEntry;
use crate::net::client::{ClientSessionSnapshot, LanClient};
use crate::net::protocol::WireMessage;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

const IDC_HUD_APPS: usize = 201;
const IDC_HUD_CHAT: usize = 202;
const IDC_HUD_END: usize = 203;
const IDC_HUD_CHAT_EDIT: usize = 204;
const IDC_HUD_CHAT_SEND: usize = 205;
const TIMER_TOAST_HIDE: usize = 2;

#[derive(Clone, Default)]
pub struct SessionHudState {
    pub session: ClientSessionSnapshot,
    pub allow_guest_end: bool,
    pub catalog: Vec<AppCatalogEntry>,
}

pub struct SessionHudWindow {
    hwnd: HWND,
    toast_hwnd: HWND,
}

struct HudShared {
    state: SessionHudState,
    client: LanClient,
    btn_end: HWND,
    edit_chat: HWND,
    btn_chat_send: HWND,
    chat_open: bool,
    toast_text: String,
    font: HFONT,
}

static mut HUD_PTR: *mut HudShared = null_mut();

impl SessionHudWindow {
    pub unsafe fn create(hinst: HINSTANCE, client: LanClient) -> Self {
        let cls = wide("LanCafeMiniHud");
        let toast_cls = wide("LanCafeToast");

        RegisterClassW(&WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(hud_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(rgb(0x16, 0x1D, 0x27)),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
        });

        RegisterClassW(&WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(toast_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(rgb(0x1E, 0x29, 0x3B)),
            lpszMenuName: std::ptr::null(),
            lpszClassName: toast_cls.as_ptr(),
        });

        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            cls.as_ptr(),
            wide("LanCafe HUD").as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            screen_w - 310,
            12,
            298,
            56,
            null_mut(),
            null_mut(),
            hinst,
            std::ptr::null(),
        );

        let toast_hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            toast_cls.as_ptr(),
            wide("LanCafe Alert").as_ptr(),
            WS_POPUP,
            screen_w - 350,
            116,
            338,
            48,
            null_mut(),
            null_mut(),
            hinst,
            std::ptr::null(),
        );

        let btn_cls = wide("BUTTON");
        let edit_cls = wide("EDIT");
        let font = CreateFontW(14, 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, DEFAULT_PITCH as u32, wide("Segoe UI").as_ptr());

        let b_apps = CreateWindowExW(0, btn_cls.as_ptr(), wide("Apps").as_ptr(), WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON as u32, 138, 12, 48, 30, hwnd, IDC_HUD_APPS as _, hinst, std::ptr::null());
        let b_chat = CreateWindowExW(0, btn_cls.as_ptr(), wide("Chat").as_ptr(), WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON as u32, 190, 12, 48, 30, hwnd, IDC_HUD_CHAT as _, hinst, std::ptr::null());
        let btn_end = CreateWindowExW(0, btn_cls.as_ptr(), wide("End").as_ptr(), WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON as u32, 242, 12, 46, 30, hwnd, IDC_HUD_END as _, hinst, std::ptr::null());

        let edit_chat = CreateWindowExW(WS_EX_CLIENTEDGE, edit_cls.as_ptr(), wide("").as_ptr(), WS_CHILD | ES_AUTOHSCROLL as u32, 10, 56, 224, 28, hwnd, IDC_HUD_CHAT_EDIT as _, hinst, std::ptr::null());
        let btn_chat_send = CreateWindowExW(0, btn_cls.as_ptr(), wide("Send").as_ptr(), WS_CHILD | BS_PUSHBUTTON as u32, 240, 56, 48, 28, hwnd, IDC_HUD_CHAT_SEND as _, hinst, std::ptr::null());

        for h in [b_apps, b_chat, btn_end, edit_chat, btn_chat_send] {
            SendMessageW(h, WM_SETFONT, font as usize, 1);
        }

        HUD_PTR = Box::into_raw(Box::new(HudShared {
            state: SessionHudState::default(),
            client,
            btn_end,
            edit_chat,
            btn_chat_send,
            chat_open: false,
            toast_text: String::new(),
            font,
        }));

        Self { hwnd, toast_hwnd }
    }

    pub unsafe fn update(&self, state: SessionHudState) {
        if !HUD_PTR.is_null() {
            let s = &mut *HUD_PTR;
            let show_end = state.session.mode == "member" || state.allow_guest_end;
            ShowWindow(s.btn_end, if show_end { SW_SHOW } else { SW_HIDE });
            s.state = state;
            ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            InvalidateRect(self.hwnd, std::ptr::null(), 1);
        }
    }

    pub unsafe fn hide(&self) {
        ShowWindow(self.hwnd, SW_HIDE);
        ShowWindow(self.toast_hwnd, SW_HIDE);
    }

    pub unsafe fn show_toast(&self, text: &str) {
        if !HUD_PTR.is_null() {
            (*HUD_PTR).toast_text = text.to_string();
            ShowWindow(self.toast_hwnd, SW_SHOWNOACTIVATE);
            InvalidateRect(self.toast_hwnd, std::ptr::null(), 1);
            SetTimer(self.toast_hwnd, TIMER_TOAST_HIDE, 6000, None);
        }
    }
}

unsafe fn set_chat_drawer_open(hwnd: HWND, s: &mut HudShared, open: bool) {
    s.chat_open = open;
    let vis = if open { SW_SHOW } else { SW_HIDE };
    ShowWindow(s.edit_chat, vis);
    ShowWindow(s.btn_chat_send, vis);
    let h = if open { 96 } else { 56 };
    SetWindowPos(hwnd, null_mut(), 0, 0, 298, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    if open {
        let _ = windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(s.edit_chat);
    }
}

unsafe extern "system" fn hud_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            if !HUD_PTR.is_null() {
                let s = &mut *HUD_PTR;
                match wparam & 0xFFFF {
                    IDC_HUD_APPS => {
                        let menu = CreatePopupMenu();
                        for (i, app) in s.state.catalog.iter().enumerate() {
                            let label = wide(&format!("[{}] {}", app.category, app.name));
                            AppendMenuW(menu, MF_STRING, 1000 + i, label.as_ptr());
                        }
                        if s.state.catalog.is_empty() {
                            AppendMenuW(menu, MF_GRAYED, 0, wide("No apps configured").as_ptr());
                        }
                        let mut pt = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
                        GetCursorPos(&mut pt);
                        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_LEFTALIGN, pt.x, pt.y, 0, hwnd, std::ptr::null());
                        DestroyMenu(menu);
                        if cmd >= 1000 {
                            if let Some(app) = s.state.catalog.get((cmd - 1000) as usize) {
                                let _ = std::process::Command::new(&app.exe_path).spawn();
                            }
                        }
                    }
                    IDC_HUD_CHAT => {
                        let next = !s.chat_open;
                        set_chat_drawer_open(hwnd, s, next);
                    }
                    IDC_HUD_CHAT_SEND => {
                        let mut buf = [0u16; 256];
                        let n = GetWindowTextW(s.edit_chat, buf.as_mut_ptr(), buf.len() as i32);
                        let raw = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
                        let body = if raw.trim().is_empty() {
                            "Assistance requested at this station.".to_string()
                        } else {
                            raw.trim().to_string()
                        };
                        s.client.send(WireMessage::ChatMsg {
                            sender: s.state.session.display_user.clone(),
                            body,
                            sent_utc_ms: crate::config::now_utc_ms(),
                        });
                        SetWindowTextW(s.edit_chat, wide("").as_ptr());
                        set_chat_drawer_open(hwnd, s, false);
                    }
                    IDC_HUD_END => {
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
            0
        }
        WM_NCHITTEST => {
            let hit = DefWindowProcW(hwnd, msg, wparam, lparam);
            if hit == HTCLIENT as isize { HTCAPTION as isize } else { hit }
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !HUD_PTR.is_null() {
                let s = &*HUD_PTR;
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let br = CreateSolidBrush(rgb(0x16, 0x1D, 0x27));
                FillRect(hdc, &rc, br);
                DeleteObject(br);
                SelectObject(hdc, s.font);
                SetBkMode(hdc, TRANSPARENT as i32);
                SetTextColor(hdc, rgb(0xEE, 0xF2, 0xF7));
                let txt = if s.state.session.mode == "open_time" {
                    let due = open_time_billable_pesos(
                        s.state.session.elapsed_seconds,
                        s.state.session.rate_seconds_per_peso.max(10),
                        s.state.session.min_open_pesos,
                    );
                    format!("{}  ₱{due}", format_duration_hms(s.state.session.elapsed_seconds))
                } else {
                    format_duration_hms(s.state.session.remaining_seconds())
                };
                let mut tr = RECT { left: 12, top: 16, right: 132, bottom: 44 };
                DrawTextW(hdc, wide(&txt).as_ptr(), -1, &mut tr, DT_LEFT | DT_SINGLELINE);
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
                let br = CreateSolidBrush(rgb(0x1E, 0x29, 0x3B));
                FillRect(hdc, &rc, br);
                DeleteObject(br);
                SelectObject(hdc, s.font);
                SetBkMode(hdc, TRANSPARENT as i32);
                SetTextColor(hdc, rgb(0xFF, 0xD4, 0x00));
                let mut tr = RECT { left: 12, top: 14, right: rc.right - 10, bottom: rc.bottom - 8 };
                DrawTextW(hdc, wide(&s.toast_text).as_ptr(), -1, &mut tr, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS);
            }
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
