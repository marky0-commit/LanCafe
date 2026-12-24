use crate::billing::{format_rate_summary, open_time_session_billable_pesos};
use crate::config::{format_duration_hms, format_pesos_exact, APP_VERSION};
use crate::net::client::{ClientSessionSnapshot, LanClient};
use crate::net::protocol::{AppCatalogEntry, WireMessage};
use crate::service::launcher::spawn_as_interactive_user;
use crate::ui_client::{
    attach_win32_tooltip, create_tooltip_host, dip, draw_dark_input_frame, draw_modern_button,
    system_dpi_scale, wide, ClientBtnStyle,
};
use std::collections::HashMap;
use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::EM_SETCUEBANNER;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_RETURN,
};
use windows_sys::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

// Refined Obsidian Dark palette matching Server Console
const COL_BG: COLORREF = rgb(0x0B, 0x0F, 0x15);
const COL_CARD: COLORREF = rgb(0x11, 0x17, 0x22);
const COL_CARD_HOVER: COLORREF = rgb(0x18, 0x22, 0x33);
const COL_HEADER: COLORREF = rgb(0x0E, 0x13, 0x1C);
const COL_INPUT: COLORREF = rgb(0x16, 0x1E, 0x2B);
const COL_BORDER: COLORREF = rgb(0x24, 0x30, 0x42);
const COL_TEXT: COLORREF = rgb(0xF1, 0xF5, 0xF9);
const COL_MUTED: COLORREF = rgb(0x8B, 0x9B, 0xB2);
const COL_DIM: COLORREF = rgb(0x64, 0x74, 0x8B);
const COL_ACCENT: COLORREF = rgb(0x3B, 0x82, 0xF6);
const COL_GREEN: COLORREF = rgb(0x22, 0xC5, 0x5E);
const COL_AMBER: COLORREF = rgb(0xF5, 0x9E, 0x0B);
const COL_PURPLE: COLORREF = rgb(0xA8, 0x55, 0xF7);
const COL_RED: COLORREF = rgb(0xEF, 0x44, 0x44);

const HUB_W: i32 = 940;
const HUB_H: i32 = 620;
const HEADER_H: i32 = 58;
const GRID_LEFT: i32 = 16;
const GRID_W: i32 = 610;
const SIDEBAR_X: i32 = GRID_LEFT + GRID_W + 14;
const SIDEBAR_W: i32 = HUB_W - SIDEBAR_X - 16;
const COLS: usize = 3;
const ROWS: usize = 3;
const PER_PAGE: usize = COLS * ROWS;
const CARD_GAP: i32 = 10;
const CARD_W: i32 = (GRID_W - CARD_GAP * (COLS as i32 - 1)) / COLS as i32;
const CARD_H: i32 = 112;
const GRID_TOP: i32 = 122;

const IDC_HUB_SEARCH: usize = 401;
const IDC_HUB_CAT_ALL: usize = 402;
const IDC_HUB_CAT_GAME: usize = 403;
const IDC_HUB_CAT_OFFICE: usize = 415;
const IDC_HUB_CAT_BROWSER: usize = 404;
const IDC_HUB_CAT_TOOL: usize = 405;
const IDC_HUB_SCAN_APPS: usize = 416;
const IDC_HUB_PREV_PAGE: usize = 406;
const IDC_HUB_NEXT_PAGE: usize = 407;
const IDC_HUB_WIDGET_TOGGLE: usize = 408;
const IDC_HUB_HIDE: usize = 409;
const IDC_HUB_END_SESSION: usize = 410;
const IDC_HUB_PROMO_EDIT: usize = 411;
const IDC_HUB_PROMO_REDEEM: usize = 412;
const IDC_HUB_CHAT_EDIT: usize = 413;
const IDC_HUB_CHAT_SEND: usize = 414;

const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const WM_MOUSEWHEEL_MSG: u32 = 0x020A;
const WM_SYSCOMMAND_MSG: u32 = 0x0112;
const SC_MINIMIZE_CMD: usize = 0xF020;
const SC_CLOSE_CMD: usize = 0xF060;
const VK_ESCAPE_KEY: usize = 0x1B;

/// Pure filter helper for game/app catalog (category + case-insensitive substring search).
pub fn filter_hub_catalog<'a>(
    catalog: &'a [AppCatalogEntry],
    category_filter: &str,
    search_query: &str,
) -> Vec<&'a AppCatalogEntry> {
    let q = search_query.trim().to_ascii_lowercase();
    catalog
        .iter()
        .filter(|entry| {
            let cat_ok = category_filter.eq_ignore_ascii_case("All")
                || entry.category.eq_ignore_ascii_case(category_filter)
                || (category_filter.eq_ignore_ascii_case("Browser")
                    && entry.category.eq_ignore_ascii_case("Web"));
            if !cat_ok {
                return false;
            }
            if q.is_empty() {
                true
            } else {
                entry.name.to_ascii_lowercase().contains(&q)
                    || entry.category.to_ascii_lowercase().contains(&q)
            }
        })
        .collect()
}

/// Shows a clear 2-step confirmation prompt before logging out or ending a session.
pub unsafe fn confirm_end_or_logout(owner: HWND, session: &ClientSessionSnapshot) -> bool {
    let (title, body): (&str, String) = if session.mode == "member" {
        (
            "Log Out & Save Balance",
            "Log out of your Member account and lock this PC?\n\nAny remaining balance (including redeemed promo time) will be saved safely to your wallet for your next visit.".into(),
        )
    } else if session.mode == "open_time" {
        let due_p = crate::billing::open_time_session_billable_pesos(
            session.elapsed_seconds,
            session.rate_seconds_per_peso,
            session.min_open_pesos,
        );
        (
            "End & Pay Cashier",
            format!(
                "End your Open Time session now and lock this PC?\n\nCurrent Total Due at Cashier: ₱{due_p}\nThe Cashier will be alerted immediately for checkout payment."
            ),
        )
    } else {
        (
            "End Prepaid Session",
            "End your Prepaid session now and lock this PC?\n\nWarning: Any unused prepaid time remaining on this session will be forfeited and cannot be resumed.".into(),
        )
    };
    MessageBoxW(
        owner,
        wide(&body).as_ptr(),
        wide(title).as_ptr(),
        MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND,
    ) == IDYES
}

pub unsafe fn send_end_or_logout_with_confirm(owner: HWND, client: &LanClient, session: &ClientSessionSnapshot) -> bool {
    let Some(sid) = session.session_id.clone() else {
        return false;
    };
    if !confirm_end_or_logout(owner, session) {
        return false;
    }
    client.request_self_end_session(sid, session.mode == "member");
    true
}

#[derive(Clone)]
struct HubChatLine {
    from_cashier: bool,
    sender: String,
    body: String,
}

pub struct ClientHubSnapshot {
    pub cafe_name: String,
    pub station_name: String,
    pub connected: bool,
    pub session: ClientSessionSnapshot,
    pub member_balance_centavos: Option<i64>,
    pub allow_guest_end: bool,
    pub desktop_widget_mode: bool,
    pub catalog: Vec<AppCatalogEntry>,
}

struct HubShared {
    hwnd: HWND,
    client: LanClient,
    cafe_name: String,
    station_name: String,
    connected: bool,
    session: ClientSessionSnapshot,
    member_balance_centavos: Option<i64>,
    allow_guest_end: bool,
    desktop_widget_mode: bool,
    catalog: Vec<AppCatalogEntry>,
    category_filter: String,
    search_query: String,
    page: usize,
    hover_card_idx: Option<usize>,
    tracking_mouse: bool,
    promo_feedback_ok: bool,
    promo_feedback_msg: String,
    chat_lines: Vec<HubChatLine>,
    unread_chat: u32,
    icon_cache: HashMap<String, HICON>,
    // Controls
    edit_search: HWND,
    btn_widget_toggle: HWND,
    btn_prev_page: HWND,
    btn_next_page: HWND,
    btn_end_session: HWND,
    edit_promo: HWND,
    edit_chat: HWND,
    // Callback flag read by lock_overlay to flip Desktop-Only Mode immediately
    toggle_widget_requested: bool,
    hide_hint_requested: bool,
    rescan_apps_requested: bool,
    // GDI resources
    font_brand: HFONT,
    font_h2: HFONT,
    font_timer: HFONT,
    font_body: HFONT,
    font_bold: HFONT,
    font_small: HFONT,
    br_input: HBRUSH,
    dpi_scale: f32,
}

static mut HUB_PTR: *mut HubShared = null_mut();

pub struct ClientHubWindow {
    hwnd: HWND,
}

impl ClientHubWindow {
    pub unsafe fn create(hinst: HINSTANCE, client: LanClient) -> Self {
        let cls = wide("LanCafeClientHub");
        let icon = {
            let emb = LoadIconW(hinst, 1usize as *const u16);
            if !emb.is_null() { emb } else { LoadIconW(null_mut(), IDI_APPLICATION) }
        };
        RegisterClassW(&WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(hub_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: icon,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(COL_BG),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
        });

        let mut work = RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
        };
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            &mut work as *mut RECT as *mut core::ffi::c_void,
            0,
        );
        let work_w = (work.right - work.left).max(800);
        let work_h = (work.bottom - work.top).max(600);
        let sys_scale = system_dpi_scale();
        // Adapt dynamically to monitor DPI & resolution while staying cleanly inside 92% of the screen!
        let scale = ((work_w as f32 * 0.92) / HUB_W as f32)
            .min((work_h as f32 * 0.90) / HUB_H as f32)
            .min(sys_scale)
            .clamp(0.85, 1.75);
        let d = |v: i32| dip(v, scale);

        let scaled_w = d(HUB_W);
        let scaled_h = d(HUB_H);
        let wx = work.left + (work_w - scaled_w) / 2;
        let wy = work.top + (work_h - scaled_h) / 2;

        // Standard framed non-topmost app window so games/browsers can cover it naturally
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let mut win_rc = RECT { left: 0, top: 0, right: scaled_w, bottom: scaled_h };
        AdjustWindowRectEx(&mut win_rc, style, 0, 0);
        let full_w = win_rc.right - win_rc.left;
        let full_h = win_rc.bottom - win_rc.top;

        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            wide("LanCafe Games — Client Hub").as_ptr(),
            style,
            wx.max(work.left),
            wy.max(work.top),
            full_w,
            full_h,
            null_mut(),
            null_mut(),
            hinst,
            std::ptr::null(),
        );

        let btn_cls = wide("BUTTON");
        let edit_cls = wide("EDIT");
        let font_brand = CreateFontW(d(22), 0, 0, 0, 700, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, DEFAULT_PITCH as u32, wide("Segoe UI").as_ptr());
        let font_h2 = CreateFontW(d(15), 0, 0, 0, 700, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, DEFAULT_PITCH as u32, wide("Segoe UI").as_ptr());
        let font_timer = CreateFontW(d(28), 0, 0, 0, 700, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, DEFAULT_PITCH as u32, wide("Consolas").as_ptr());
        let font_body = CreateFontW(d(14), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, DEFAULT_PITCH as u32, wide("Segoe UI").as_ptr());
        let font_bold = CreateFontW(d(14), 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, DEFAULT_PITCH as u32, wide("Segoe UI").as_ptr());
        let font_small = CreateFontW(d(12), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, CLEARTYPE_QUALITY as u32, DEFAULT_PITCH as u32, wide("Segoe UI").as_ptr());
        let br_input = CreateSolidBrush(COL_INPUT);

        // Header controls (modern flat owner-drawn buttons!)
        let btn_widget_toggle = CreateWindowExW(
            0, btn_cls.as_ptr(), wide("Timer: Compact Pill").as_ptr(),
            WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32,
            d(HUB_W - 294), d(14), d(166), d(30), hwnd, IDC_HUB_WIDGET_TOGGLE as _, hinst, std::ptr::null(),
        );
        let btn_hide = CreateWindowExW(
            0, btn_cls.as_ptr(), wide("Hide to Tray").as_ptr(),
            WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32,
            d(HUB_W - 120), d(14), d(104), d(30), hwnd, IDC_HUB_HIDE as _, hinst, std::ptr::null(),
        );

        // Category pills (All | Games | Office | Browsers | Tools) + borderless Search + Scan button
        let btn_all = CreateWindowExW(0, btn_cls.as_ptr(), wide("All").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, d(GRID_LEFT), d(76), d(48), d(30), hwnd, IDC_HUB_CAT_ALL as _, hinst, std::ptr::null());
        let btn_game = CreateWindowExW(0, btn_cls.as_ptr(), wide("Games").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, d(GRID_LEFT + 54), d(76), d(66), d(30), hwnd, IDC_HUB_CAT_GAME as _, hinst, std::ptr::null());
        let btn_office = CreateWindowExW(0, btn_cls.as_ptr(), wide("Office").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, d(GRID_LEFT + 126), d(76), d(62), d(30), hwnd, IDC_HUB_CAT_OFFICE as _, hinst, std::ptr::null());
        let btn_browser = CreateWindowExW(0, btn_cls.as_ptr(), wide("Browsers").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, d(GRID_LEFT + 194), d(76), d(76), d(30), hwnd, IDC_HUB_CAT_BROWSER as _, hinst, std::ptr::null());
        let btn_tool = CreateWindowExW(0, btn_cls.as_ptr(), wide("Tools").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, d(GRID_LEFT + 276), d(76), d(56), d(30), hwnd, IDC_HUB_CAT_TOOL as _, hinst, std::ptr::null());
        let edit_search = CreateWindowExW(
            0, edit_cls.as_ptr(), wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
            d(GRID_LEFT + 346), d(82), d(GRID_W - 422), d(18), hwnd, IDC_HUB_SEARCH as _, hinst, std::ptr::null(),
        );
        SendMessageW(edit_search, EM_SETCUEBANNER, 1, wide("Search games & Office...").as_ptr() as isize);
        let btn_scan = CreateWindowExW(
            0, btn_cls.as_ptr(), wide("Scan").as_ptr(),
            WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32,
            d(GRID_LEFT + GRID_W - 64), d(76), d(64), d(30), hwnd, IDC_HUB_SCAN_APPS as _, hinst, std::ptr::null(),
        );

        // Pagination footer below game grid
        let page_y = GRID_TOP + (ROWS as i32) * (CARD_H + CARD_GAP) + 8;
        let btn_prev_page = CreateWindowExW(0, btn_cls.as_ptr(), wide("‹ Prev").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, d(GRID_LEFT), d(page_y), d(78), d(28), hwnd, IDC_HUB_PREV_PAGE as _, hinst, std::ptr::null());
        let btn_next_page = CreateWindowExW(0, btn_cls.as_ptr(), wide("Next ›").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, d(GRID_LEFT + GRID_W - 78), d(page_y), d(78), d(28), hwnd, IDC_HUB_NEXT_PAGE as _, hinst, std::ptr::null());

        // Sidebar Card 1: Session End / Logout button
        let btn_end_session = CreateWindowExW(
            0, btn_cls.as_ptr(), wide("End Session").as_ptr(),
            WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32,
            d(SIDEBAR_X + 14), d(180), d(SIDEBAR_W - 28), d(34), hwnd, IDC_HUB_END_SESSION as _, hinst, std::ptr::null(),
        );

        // Sidebar Card 2: Redeem Promo / Voucher
        let edit_promo = CreateWindowExW(
            0, edit_cls.as_ptr(), wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE | ES_UPPERCASE as u32 | ES_AUTOHSCROLL as u32,
            d(SIDEBAR_X + 20), d(282), d(SIDEBAR_W - 116), d(18), hwnd, IDC_HUB_PROMO_EDIT as _, hinst, std::ptr::null(),
        );
        SendMessageW(edit_promo, EM_SETCUEBANNER, 1, wide("e.g. CHRISTMAS2026").as_ptr() as isize);
        let btn_redeem = CreateWindowExW(
            0, btn_cls.as_ptr(), wide("Redeem").as_ptr(),
            WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32,
            d(SIDEBAR_X + SIDEBAR_W - 84), d(276), d(70), d(30), hwnd, IDC_HUB_PROMO_REDEEM as _, hinst, std::ptr::null(),
        );

        // Sidebar Card 3: Cashier Chat
        let edit_chat = CreateWindowExW(
            0, edit_cls.as_ptr(), wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
            d(SIDEBAR_X + 20), d(HUB_H - 56), d(SIDEBAR_W - 98), d(18), hwnd, IDC_HUB_CHAT_EDIT as _, hinst, std::ptr::null(),
        );
        SendMessageW(edit_chat, EM_SETCUEBANNER, 1, wide("Message Cashier...").as_ptr() as isize);
        let btn_chat_send = CreateWindowExW(
            0, btn_cls.as_ptr(), wide("Send").as_ptr(),
            WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32,
            d(SIDEBAR_X + SIDEBAR_W - 66), d(HUB_H - 62), d(52), d(30), hwnd, IDC_HUB_CHAT_SEND as _, hinst, std::ptr::null(),
        );

        for h in [
            btn_widget_toggle, btn_hide, btn_all, btn_game, btn_office, btn_browser, btn_tool,
            edit_search, btn_scan, btn_prev_page, btn_next_page, btn_end_session, edit_promo,
            btn_redeem, edit_chat, btn_chat_send,
        ] {
            SendMessageW(h, WM_SETFONT, font_body as usize, 1);
        }
        SendMessageW(btn_end_session, WM_SETFONT, font_bold as usize, 1);
        SendMessageW(btn_redeem, WM_SETFONT, font_bold as usize, 1);
        SendMessageW(btn_chat_send, WM_SETFONT, font_bold as usize, 1);

        let tip = create_tooltip_host(hinst, hwnd);
        attach_win32_tooltip(tip, hwnd, btn_widget_toggle, "Switch between Compact Topmost Pill and Desktop-Only non-topmost widget (behind games)");
        attach_win32_tooltip(tip, hwnd, btn_hide, "Hide Client Hub to the System Tray without ending your session");
        attach_win32_tooltip(tip, hwnd, btn_scan, "Re-scan this PC for newly installed games (Roblox, Steam, Riot, Epic) and Office apps");
        attach_win32_tooltip(tip, hwnd, btn_end_session, "Log out (Members save balance) or End Session (asks for confirmation first)");
        attach_win32_tooltip(tip, hwnd, edit_promo, "Enter a custom promo code (e.g. CHRISTMAS2026) or single-use voucher");
        attach_win32_tooltip(tip, hwnd, btn_redeem, "Redeem code immediately onto your active session or Member wallet");
        attach_win32_tooltip(tip, hwnd, btn_chat_send, "Send message to the Cashier desk");

        HUB_PTR = Box::into_raw(Box::new(HubShared {
            hwnd,
            client,
            cafe_name: "LanCafe".into(),
            station_name: "PC".into(),
            connected: false,
            session: ClientSessionSnapshot::default(),
            member_balance_centavos: None,
            allow_guest_end: true,
            desktop_widget_mode: false,
            catalog: Vec::new(),
            category_filter: "All".into(),
            search_query: String::new(),
            page: 0,
            hover_card_idx: None,
            tracking_mouse: false,
            promo_feedback_ok: true,
            promo_feedback_msg: String::new(),
            chat_lines: Vec::new(),
            unread_chat: 0,
            icon_cache: HashMap::new(),
            edit_search,
            btn_widget_toggle,
            btn_prev_page,
            btn_next_page,
            btn_end_session,
            edit_promo,
            edit_chat,
            toggle_widget_requested: false,
            hide_hint_requested: false,
            rescan_apps_requested: false,
            font_brand,
            font_h2,
            font_timer,
            font_body,
            font_bold,
            font_small,
            br_input,
            dpi_scale: scale,
        }));

        Self { hwnd }
    }

    pub unsafe fn update_snapshot(&self, snap: ClientHubSnapshot) {
        if HUB_PTR.is_null() {
            return;
        }
        let s = &mut *HUB_PTR;
        s.cafe_name = snap.cafe_name;
        s.station_name = snap.station_name;
        s.connected = snap.connected;
        s.allow_guest_end = snap.allow_guest_end;
        s.desktop_widget_mode = snap.desktop_widget_mode;
        s.catalog = snap.catalog;
        if let Some(bal) = snap.member_balance_centavos {
            s.member_balance_centavos = Some(bal);
        }
        if snap.session.mode != "member" {
            s.member_balance_centavos = None;
        }
        s.session = snap.session;

        SetWindowTextW(
            s.btn_widget_toggle,
            wide(if s.desktop_widget_mode {
                "Timer: Desktop Widget"
            } else {
                "Timer: Compact Pill"
            })
            .as_ptr(),
        );

        let can_end = s.session.mode == "member" || s.allow_guest_end;
        ShowWindow(s.btn_end_session, if can_end { SW_SHOW } else { SW_HIDE });
        SetWindowTextW(
            s.btn_end_session,
            wide(if s.session.mode == "member" {
                "Log Out & Save Balance"
            } else if s.session.mode == "open_time" {
                "End & Pay Cashier"
            } else {
                "End Session"
            })
            .as_ptr(),
        );

        if IsWindowVisible(self.hwnd) != 0 {
            InvalidateRect(self.hwnd, std::ptr::null(), 0);
        }
    }

    pub unsafe fn show_and_focus(&self) {
        if !HUB_PTR.is_null() {
            let s = &mut *HUB_PTR;
            s.unread_chat = 0;
        }
        ShowWindow(self.hwnd, SW_RESTORE);
        ShowWindow(self.hwnd, SW_SHOW);
        SetForegroundWindow(self.hwnd);
        InvalidateRect(self.hwnd, std::ptr::null(), 1);
    }

    pub unsafe fn hide(&self) {
        ShowWindow(self.hwnd, SW_HIDE);
    }

    pub unsafe fn is_visible(&self) -> bool {
        IsWindowVisible(self.hwnd) != 0
    }

    pub unsafe fn take_rescan_request(&self) -> bool {
        if HUB_PTR.is_null() {
            return false;
        }
        let s = &mut *HUB_PTR;
        let v = s.rescan_apps_requested;
        s.rescan_apps_requested = false;
        v
    }

    pub unsafe fn set_promo_feedback(&self, ok: bool, msg: &str) {
        if HUB_PTR.is_null() {
            return;
        }
        let s = &mut *HUB_PTR;
        s.promo_feedback_ok = ok;
        s.promo_feedback_msg = msg.to_string();
        if ok {
            SetWindowTextW(s.edit_promo, wide("").as_ptr());
        }
        InvalidateRect(self.hwnd, std::ptr::null(), 0);
    }

    pub unsafe fn push_cashier_message(&self, sender: &str, body: &str, play_ping: bool) -> u32 {
        if HUB_PTR.is_null() {
            return 0;
        }
        let s = &mut *HUB_PTR;
        s.chat_lines.push(HubChatLine {
            from_cashier: true,
            sender: sender.to_string(),
            body: body.to_string(),
        });
        if s.chat_lines.len() > 40 {
            let drain = s.chat_lines.len() - 40;
            s.chat_lines.drain(0..drain);
        }
        if IsWindowVisible(self.hwnd) == 0 || GetForegroundWindow() != self.hwnd {
            s.unread_chat = s.unread_chat.saturating_add(1);
        }
        if play_ping {
            use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
            let _ = MessageBeep(MB_OK);
        }
        InvalidateRect(self.hwnd, std::ptr::null(), 0);
        s.unread_chat
    }

    pub unsafe fn unread_chat_count(&self) -> u32 {
        if HUB_PTR.is_null() { 0 } else { (*HUB_PTR).unread_chat }
    }

    pub unsafe fn take_toggle_widget_request(&self) -> bool {
        if HUB_PTR.is_null() {
            return false;
        }
        let s = &mut *HUB_PTR;
        let v = s.toggle_widget_requested;
        s.toggle_widget_requested = false;
        v
    }

    pub unsafe fn take_hide_hint_request(&self) -> bool {
        if HUB_PTR.is_null() {
            return false;
        }
        let s = &mut *HUB_PTR;
        let v = s.hide_hint_requested;
        s.hide_hint_requested = false;
        v
    }

    pub unsafe fn handle_escape_key(&self, target_hwnd: HWND) -> bool {
        if HUB_PTR.is_null() || IsWindowVisible(self.hwnd) == 0 {
            return false;
        }
        let s = &mut *HUB_PTR;
        let is_hub_tree = target_hwnd == self.hwnd
            || target_hwnd == s.edit_search
            || target_hwnd == s.edit_promo
            || target_hwnd == s.edit_chat
            || GetAncestor(target_hwnd, GA_ROOT) == self.hwnd;
        if is_hub_tree {
            hide_hub_to_tray(self.hwnd);
            return true;
        }
        false
    }

    pub unsafe fn handle_enter_key(&self, target_hwnd: HWND) -> bool {
        if HUB_PTR.is_null() {
            return false;
        }
        let s = &mut *HUB_PTR;
        if target_hwnd == s.edit_promo {
            submit_promo_from_hub(s);
            return true;
        }
        if target_hwnd == s.edit_chat {
            submit_chat_from_hub(s);
            return true;
        }
        false
    }
}

impl Drop for ClientHubWindow {
    fn drop(&mut self) {
        unsafe {
            if !HUB_PTR.is_null() {
                let b = Box::from_raw(HUB_PTR);
                HUB_PTR = null_mut();
                for (_, icon) in b.icon_cache {
                    if !icon.is_null() {
                        let _ = DestroyIcon(icon);
                    }
                }
                let _ = DeleteObject(b.font_brand);
                let _ = DeleteObject(b.font_h2);
                let _ = DeleteObject(b.font_timer);
                let _ = DeleteObject(b.font_body);
                let _ = DeleteObject(b.font_bold);
                let _ = DeleteObject(b.font_small);
                let _ = DeleteObject(b.br_input);
            }
        }
    }
}

unsafe fn get_edit_text(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

unsafe fn submit_promo_from_hub(s: &mut HubShared) {
    let code = get_edit_text(s.edit_promo).trim().to_ascii_uppercase();
    if code.is_empty() {
        s.promo_feedback_ok = false;
        s.promo_feedback_msg = "Enter a promo or voucher code first.".into();
        InvalidateRect(s.hwnd, std::ptr::null(), 0);
        return;
    }
    s.promo_feedback_ok = true;
    s.promo_feedback_msg = "Checking code...".into();
    s.client.send(WireMessage::RedeemCodeRequest {
        code,
        session_id: s.session.session_id.clone(),
    });
    InvalidateRect(s.hwnd, std::ptr::null(), 0);
}

unsafe fn submit_chat_from_hub(s: &mut HubShared) {
    let raw = get_edit_text(s.edit_chat);
    let body = raw.trim().to_string();
    if body.is_empty() {
        return;
    }
    s.client.send(WireMessage::ChatMsg {
        sender: s.session.display_user.clone(),
        body: body.clone(),
        sent_utc_ms: s.client.clock_sync.now_utc_ms(),
    });
    s.chat_lines.push(HubChatLine {
        from_cashier: false,
        sender: "You".into(),
        body,
    });
    if s.chat_lines.len() > 40 {
        let drain = s.chat_lines.len() - 40;
        s.chat_lines.drain(0..drain);
    }
    SetWindowTextW(s.edit_chat, wide("").as_ptr());
    InvalidateRect(s.hwnd, std::ptr::null(), 0);
}

unsafe fn get_or_extract_exe_icon(s: &mut HubShared, exe_path: &str) -> HICON {
    if let Some(&cached) = s.icon_cache.get(exe_path) {
        return cached;
    }
    let mut icon: HICON = null_mut();
    if Path::new(exe_path).is_file() {
        let mut sfi: SHFILEINFOW = std::mem::zeroed();
        let w = wide(exe_path);
        let ok = SHGetFileInfoW(
            w.as_ptr(),
            0,
            &mut sfi,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if ok != 0 && !sfi.hIcon.is_null() {
            icon = sfi.hIcon;
        }
    }
    s.icon_cache.insert(exe_path.to_string(), icon);
    icon
}

fn card_rect_scaled(slot: usize, scale: f32) -> RECT {
    let col = (slot % COLS) as i32;
    let row = (slot / COLS) as i32;
    let x = dip(GRID_LEFT + col * (CARD_W + CARD_GAP), scale);
    let y = dip(GRID_TOP + row * (CARD_H + CARD_GAP), scale);
    RECT {
        left: x,
        top: y,
        right: x + dip(CARD_W, scale),
        bottom: y + dip(CARD_H, scale),
    }
}

unsafe fn hit_test_card(pt_x: i32, pt_y: i32, visible_count: usize, scale: f32) -> Option<usize> {
    for slot in 0..visible_count {
        let r = card_rect_scaled(slot, scale);
        if pt_x >= r.left && pt_x < r.right && pt_y >= r.top && pt_y < r.bottom {
            return Some(slot);
        }
    }
    None
}

unsafe fn fill_rounded_rect(hdc: HDC, r: &RECT, fill: COLORREF, border: COLORREF, radius: i32) {
    let br = CreateSolidBrush(fill);
    let pen = CreatePen(PS_SOLID, 1, border);
    let old_br = SelectObject(hdc, br);
    let old_pen = SelectObject(hdc, pen);
    RoundRect(hdc, r.left, r.top, r.right, r.bottom, radius, radius);
    SelectObject(hdc, old_br);
    SelectObject(hdc, old_pen);
    DeleteObject(br);
    DeleteObject(pen);
}

unsafe fn hide_hub_to_tray(hwnd: HWND) {
    let was_visible = IsWindowVisible(hwnd) != 0;
    ShowWindow(hwnd, SW_HIDE);
    if was_visible && !HUB_PTR.is_null() {
        (*HUB_PTR).hide_hint_requested = true;
    }
}

unsafe extern "system" fn hub_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            hide_hub_to_tray(hwnd);
            0
        }
        WM_SYSCOMMAND_MSG if matches!(wparam & 0xFFF0, SC_MINIMIZE_CMD | SC_CLOSE_CMD) => {
            hide_hub_to_tray(hwnd);
            0
        }
        WM_KEYDOWN if wparam == VK_ESCAPE_KEY => {
            hide_hub_to_tray(hwnd);
            0
        }
        WM_DRAWITEM => {
            if !HUB_PTR.is_null() {
                let s = &*HUB_PTR;
                let id = wparam & 0xFFFF;
                let (style, font, bg) = match id {
                    IDC_HUB_CAT_ALL => (
                        if s.category_filter == "All" { ClientBtnStyle::ActiveTab } else { ClientBtnStyle::Secondary },
                        s.font_bold, COL_BG,
                    ),
                    IDC_HUB_CAT_GAME => (
                        if s.category_filter == "Game" { ClientBtnStyle::ActiveTab } else { ClientBtnStyle::Secondary },
                        s.font_bold, COL_BG,
                    ),
                    IDC_HUB_CAT_OFFICE => (
                        if s.category_filter == "Office" { ClientBtnStyle::ActiveTab } else { ClientBtnStyle::Secondary },
                        s.font_bold, COL_BG,
                    ),
                    IDC_HUB_CAT_BROWSER => (
                        if s.category_filter == "Browser" { ClientBtnStyle::ActiveTab } else { ClientBtnStyle::Secondary },
                        s.font_bold, COL_BG,
                    ),
                    IDC_HUB_CAT_TOOL => (
                        if s.category_filter == "Tool" { ClientBtnStyle::ActiveTab } else { ClientBtnStyle::Secondary },
                        s.font_bold, COL_BG,
                    ),
                    IDC_HUB_END_SESSION => (ClientBtnStyle::Danger, s.font_bold, COL_CARD),
                    IDC_HUB_PROMO_REDEEM | IDC_HUB_CHAT_SEND => (ClientBtnStyle::Primary, s.font_bold, COL_CARD),
                    IDC_HUB_WIDGET_TOGGLE | IDC_HUB_HIDE => (ClientBtnStyle::Secondary, s.font_body, COL_HEADER),
                    _ => (ClientBtnStyle::Secondary, s.font_body, COL_BG),
                };
                return draw_modern_button(lparam, style, font, bg);
            }
            0
        }
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) != 0 && !HUB_PTR.is_null() {
                (*HUB_PTR).unread_chat = 0;
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_CTLCOLOREDIT => {
            if !HUB_PTR.is_null() {
                let hdc = wparam as HDC;
                SetTextColor(hdc, COL_TEXT);
                SetBkColor(hdc, COL_INPUT);
                return (*HUB_PTR).br_input as isize;
            }
            0
        }
        WM_KEYDOWN if wparam == VK_RETURN as usize => {
            if !HUB_PTR.is_null() {
                let focus = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus();
                let s = &mut *HUB_PTR;
                if focus == s.edit_promo {
                    submit_promo_from_hub(s);
                    return 0;
                }
                if focus == s.edit_chat {
                    submit_chat_from_hub(s);
                    return 0;
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            if !HUB_PTR.is_null() {
                let s = &mut *HUB_PTR;
                if !s.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut tme);
                    s.tracking_mouse = true;
                }
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let filtered_len = filter_hub_catalog(&s.catalog, &s.category_filter, &s.search_query).len();
                let start = s.page * PER_PAGE;
                let visible = filtered_len.saturating_sub(start).min(PER_PAGE);
                let hit = hit_test_card(x, y, visible, s.dpi_scale);
                if hit != s.hover_card_idx {
                    s.hover_card_idx = hit;
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            0
        }
        WM_MOUSELEAVE_MSG => {
            if !HUB_PTR.is_null() {
                let s = &mut *HUB_PTR;
                s.tracking_mouse = false;
                if s.hover_card_idx.is_some() {
                    s.hover_card_idx = None;
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            0
        }
        WM_LBUTTONDOWN => {
            if !HUB_PTR.is_null() {
                let s = &mut *HUB_PTR;
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let app_opt = {
                    let filtered = filter_hub_catalog(&s.catalog, &s.category_filter, &s.search_query);
                    let start = s.page * PER_PAGE;
                    let visible = filtered.len().saturating_sub(start).min(PER_PAGE);
                    hit_test_card(x, y, visible, s.dpi_scale).and_then(|slot| filtered.get(start + slot).copied().cloned())
                };
                if let Some(app) = app_opt {
                    let _ = spawn_as_interactive_user(Path::new(&app.exe_path), &app.args, None);
                }
            }
            0
        }
        WM_MOUSEWHEEL_MSG => {
            if !HUB_PTR.is_null() {
                let s = &mut *HUB_PTR;
                let delta = ((wparam >> 16) & 0xFFFF) as i16;
                let total = filter_hub_catalog(&s.catalog, &s.category_filter, &s.search_query).len();
                let max_page = total.saturating_sub(1) / PER_PAGE;
                if delta < 0 && s.page < max_page {
                    s.page += 1;
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                } else if delta > 0 && s.page > 0 {
                    s.page -= 1;
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            0
        }
        WM_COMMAND => {
            if !HUB_PTR.is_null() {
                let s = &mut *HUB_PTR;
                let id = wparam & 0xFFFF;
                let code = (wparam >> 16) & 0xFFFF;
                match id {
                    IDC_HUB_SEARCH if code == EN_CHANGE as usize => {
                        s.search_query = get_edit_text(s.edit_search);
                        s.page = 0;
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                    IDC_HUB_CAT_ALL => {
                        s.category_filter = "All".into();
                        s.page = 0;
                        RedrawWindow(hwnd, std::ptr::null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
                    }
                    IDC_HUB_CAT_GAME => {
                        s.category_filter = "Game".into();
                        s.page = 0;
                        RedrawWindow(hwnd, std::ptr::null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
                    }
                    IDC_HUB_CAT_OFFICE => {
                        s.category_filter = "Office".into();
                        s.page = 0;
                        RedrawWindow(hwnd, std::ptr::null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
                    }
                    IDC_HUB_CAT_BROWSER => {
                        s.category_filter = "Browser".into();
                        s.page = 0;
                        RedrawWindow(hwnd, std::ptr::null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
                    }
                    IDC_HUB_CAT_TOOL => {
                        s.category_filter = "Tool".into();
                        s.page = 0;
                        RedrawWindow(hwnd, std::ptr::null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
                    }
                    IDC_HUB_SCAN_APPS => {
                        s.rescan_apps_requested = true;
                    }
                    IDC_HUB_PREV_PAGE => {
                        if s.page > 0 {
                            s.page -= 1;
                            InvalidateRect(hwnd, std::ptr::null(), 0);
                        }
                    }
                    IDC_HUB_NEXT_PAGE => {
                        let total = filter_hub_catalog(&s.catalog, &s.category_filter, &s.search_query).len();
                        let max_page = total.saturating_sub(1) / PER_PAGE;
                        if s.page < max_page {
                            s.page += 1;
                            InvalidateRect(hwnd, std::ptr::null(), 0);
                        }
                    }
                    IDC_HUB_WIDGET_TOGGLE => {
                        s.toggle_widget_requested = true;
                    }
                    IDC_HUB_HIDE if code == 0 => {
                        hide_hub_to_tray(hwnd);
                    }
                    IDC_HUB_END_SESSION => {
                        let _ = send_end_or_logout_with_confirm(hwnd, &s.client, &s.session);
                    }
                    IDC_HUB_PROMO_REDEEM => submit_promo_from_hub(s),
                    IDC_HUB_CHAT_SEND => submit_chat_from_hub(s),
                    _ => {}
                }
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !HUB_PTR.is_null() {
                let s = &mut *HUB_PTR;
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let mem = CreateCompatibleDC(hdc);
                let bmp = CreateCompatibleBitmap(hdc, rc.right, rc.bottom);
                let old_bmp = SelectObject(mem, bmp);

                let sc = s.dpi_scale;
                let d = |v: i32| dip(v, sc);

                let bg_br = CreateSolidBrush(COL_BG);
                FillRect(mem, &rc, bg_br);
                DeleteObject(bg_br);

                // Header band
                let hdr_rc = RECT { left: 0, top: 0, right: rc.right, bottom: d(HEADER_H) };
                let h_br = CreateSolidBrush(COL_HEADER);
                FillRect(mem, &hdr_rc, h_br);
                DeleteObject(h_br);
                let div_br = CreateSolidBrush(COL_BORDER);
                FillRect(mem, &RECT { left: 0, top: d(HEADER_H) - 1, right: rc.right, bottom: d(HEADER_H) }, div_br);
                DeleteObject(div_br);

                SetBkMode(mem, TRANSPARENT as i32);

                // Brand + Station + Status
                SelectObject(mem, s.font_brand);
                SetTextColor(mem, COL_ACCENT);
                let mut br_rc = RECT { left: d(18), top: d(12), right: d(160), bottom: d(46) };
                DrawTextW(mem, wide(&s.cafe_name).as_ptr(), -1, &mut br_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);

                SelectObject(mem, s.font_bold);
                SetTextColor(mem, COL_TEXT);
                let badge_txt = format!("{}  •  {}", s.station_name, s.session.display_user);
                let mut st_rc = RECT { left: d(168), top: d(14), right: d(500), bottom: d(42) };
                DrawTextW(mem, wide(&badge_txt).as_ptr(), -1, &mut st_rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);

                SelectObject(mem, s.font_small);
                SetTextColor(mem, if s.connected { COL_GREEN } else { COL_AMBER });
                let conn_txt = if s.connected { "● LAN Connected" } else { "● Offline (Session Active)" };
                let mut cn_rc = RECT { left: d(440), top: d(14), right: d(HUB_W - 306), bottom: d(42) };
                DrawTextW(mem, wide(conn_txt).as_ptr(), -1, &mut cn_rc, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);

                // Sleek flat dark rounded input frame behind Search box
                draw_dark_input_frame(mem, d(GRID_LEFT + 340), d(76), d(GRID_LEFT + GRID_W - 70), d(106));

                // Section label above pagination
                let filtered: Vec<AppCatalogEntry> = filter_hub_catalog(&s.catalog, &s.category_filter, &s.search_query)
                    .into_iter()
                    .cloned()
                    .collect();
                let total = filtered.len();
                let total_pages = (total.max(1) + PER_PAGE - 1) / PER_PAGE;
                if s.page >= total_pages {
                    s.page = total_pages.saturating_sub(1);
                }
                let start = s.page * PER_PAGE;
                let end = (start + PER_PAGE).min(total);

                // Game / App Cards Grid (with real .exe icons + category fallback!)
                if filtered.is_empty() {
                    let empty_rc = RECT { left: d(GRID_LEFT), top: d(GRID_TOP), right: d(GRID_LEFT + GRID_W), bottom: d(GRID_TOP + 220) };
                    fill_rounded_rect(mem, &empty_rc, COL_CARD, COL_BORDER, d(10));
                    SelectObject(mem, s.font_h2);
                    SetTextColor(mem, COL_MUTED);
                    let mut er = empty_rc;
                    DrawTextW(mem, wide("No matching games or apps found.").as_ptr(), -1, &mut er, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                } else {
                    for (slot, entry) in filtered[start..end].iter().enumerate() {
                        let r = card_rect_scaled(slot, sc);
                        let is_hover = s.hover_card_idx == Some(slot);
                        let cat_col = match entry.category.as_str() {
                            "Game" => COL_ACCENT,
                            "Office" => COL_PURPLE,
                            "Browser" => COL_GREEN,
                            _ => COL_AMBER,
                        };
                        fill_rounded_rect(
                            mem,
                            &r,
                            if is_hover { COL_CARD_HOVER } else { COL_CARD },
                            if is_hover { COL_ACCENT } else { COL_BORDER },
                            d(10),
                        );

                        let icon = get_or_extract_exe_icon(s, &entry.exe_path);
                        let ix = r.left + d(14);
                        let iy = r.top + d(18);
                        let icon_sz = d(36);
                        if !icon.is_null() {
                            DrawIconEx(mem, ix, iy, icon, icon_sz, icon_sz, 0, null_mut(), DI_NORMAL);
                        } else {
                            let badge = RECT { left: ix, top: iy, right: ix + icon_sz, bottom: iy + icon_sz };
                            fill_rounded_rect(mem, &badge, rgb(0x1A, 0x23, 0x32), cat_col, d(8));
                            SelectObject(mem, s.font_h2);
                            SetTextColor(mem, cat_col);
                            let ch = entry.category.chars().next().unwrap_or('A').to_string();
                            let mut br2 = badge;
                            DrawTextW(mem, wide(&ch).as_ptr(), -1, &mut br2, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                        }

                        // Name & category tag
                        SelectObject(mem, s.font_bold);
                        SetTextColor(mem, COL_TEXT);
                        let mut nr = RECT { left: r.left + d(60), top: r.top + d(16), right: r.right - d(12), bottom: r.top + d(40) };
                        DrawTextW(mem, wide(&entry.name).as_ptr(), -1, &mut nr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);

                        SelectObject(mem, s.font_small);
                        SetTextColor(mem, cat_col);
                        let mut cr = RECT { left: r.left + d(60), top: r.top + d(38), right: r.right - d(12), bottom: r.top + d(56) };
                        DrawTextW(mem, wide(&entry.category).as_ptr(), -1, &mut cr, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

                        // Footer hint
                        SelectObject(mem, s.font_small);
                        SetTextColor(mem, if is_hover { COL_TEXT } else { COL_DIM });
                        let mut lr = RECT { left: r.left + d(14), top: r.bottom - d(30), right: r.right - d(14), bottom: r.bottom - d(10) };
                        DrawTextW(
                            mem,
                            wide(if is_hover { "Click to Launch →" } else { "1-Click Launch" }).as_ptr(),
                            -1,
                            &mut lr,
                            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
                        );
                    }
                }

                // Page label & button enable states
                let page_y = GRID_TOP + (ROWS as i32) * (CARD_H + CARD_GAP) + 8;
                SelectObject(mem, s.font_small);
                SetTextColor(mem, COL_MUTED);
                let mut pr = RECT { left: d(GRID_LEFT + 86), top: d(page_y), right: d(GRID_LEFT + GRID_W - 86), bottom: d(page_y + 28) };
                let page_lbl = format!("Category: {}  •  Page {} of {}  ({} item{})", s.category_filter, s.page + 1, total_pages, total, if total == 1 { "" } else { "s" });
                DrawTextW(mem, wide(&page_lbl).as_ptr(), -1, &mut pr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                EnableWindow(s.btn_prev_page, if s.page > 0 { 1 } else { 0 });
                EnableWindow(s.btn_next_page, if s.page + 1 < total_pages { 1 } else { 0 });

                // Sidebar Card 1: Session & Account
                let c1 = RECT { left: d(SIDEBAR_X), top: d(76), right: d(SIDEBAR_X + SIDEBAR_W), bottom: d(228) };
                fill_rounded_rect(mem, &c1, COL_CARD, COL_BORDER, d(10));
                let mode_col = match s.session.mode.as_str() {
                    "open_time" => COL_AMBER,
                    "member" => COL_PURPLE,
                    _ => COL_GREEN,
                };
                SelectObject(mem, s.font_h2);
                SetTextColor(mem, mode_col);
                let mode_title = match s.session.mode.as_str() {
                    "open_time" => "OPEN TIME SESSION",
                    "member" => "MEMBER ACCOUNT",
                    _ => "PREPAID SESSION",
                };
                let mut mtr = RECT { left: c1.left + d(14), top: c1.top + d(10), right: c1.right - d(14), bottom: c1.top + d(32) };
                DrawTextW(mem, wide(mode_title).as_ptr(), -1, &mut mtr, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

                let timer_txt = if s.session.mode == "open_time" {
                    format_duration_hms(s.session.elapsed_seconds)
                } else {
                    format_duration_hms(s.session.remaining_seconds())
                };
                SelectObject(mem, s.font_timer);
                SetTextColor(mem, if s.session.mode != "open_time" && s.session.remaining_seconds() <= 300 { COL_RED } else { COL_TEXT });
                let mut tmr = RECT { left: c1.left + d(14), top: c1.top + d(34), right: c1.right - d(14), bottom: c1.top + d(72) };
                DrawTextW(mem, wide(&timer_txt).as_ptr(), -1, &mut tmr, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

                let sub_txt = if s.session.mode == "open_time" {
                    let due = open_time_session_billable_pesos(s.session.elapsed_seconds, s.session.rate_seconds_per_peso.max(10), s.session.min_open_pesos);
                    if s.session.min_open_pesos > 1 {
                        format!("Due: ₱{due} (Min ₱{})  •  {}", s.session.min_open_pesos, format_rate_summary(s.session.rate_seconds_per_peso))
                    } else {
                        format!("Due: ₱{due}  •  {}", format_rate_summary(s.session.rate_seconds_per_peso))
                    }
                } else if let Some(bal) = s.member_balance_centavos {
                    format!("Wallet: {}  •  {}", format_pesos_exact(bal), format_rate_summary(s.session.rate_seconds_per_peso))
                } else {
                    format_rate_summary(s.session.rate_seconds_per_peso)
                };
                SelectObject(mem, s.font_small);
                SetTextColor(mem, COL_MUTED);
                let mut subr = RECT { left: c1.left + d(14), top: c1.top + d(74), right: c1.right - d(14), bottom: c1.top + d(96) };
                DrawTextW(mem, wide(&sub_txt).as_ptr(), -1, &mut subr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);

                // Sidebar Card 2: Redeem Promo / Voucher Code
                let c2 = RECT { left: d(SIDEBAR_X), top: d(242), right: d(SIDEBAR_X + SIDEBAR_W), bottom: d(344) };
                fill_rounded_rect(mem, &c2, COL_CARD, COL_BORDER, d(10));
                SelectObject(mem, s.font_h2);
                SetTextColor(mem, COL_TEXT);
                let mut p2t = RECT { left: c2.left + d(14), top: c2.top + d(10), right: c2.right - d(14), bottom: c2.top + d(32) };
                DrawTextW(mem, wide("Redeem Promo / Voucher").as_ptr(), -1, &mut p2t, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                draw_dark_input_frame(mem, d(SIDEBAR_X + 14), d(276), d(SIDEBAR_X + SIDEBAR_W - 90), d(306));

                if !s.promo_feedback_msg.is_empty() {
                    SelectObject(mem, s.font_small);
                    SetTextColor(mem, if s.promo_feedback_ok { COL_GREEN } else { COL_RED });
                    let mut fbr = RECT { left: c2.left + d(14), top: d(312), right: c2.right - d(14), bottom: c2.bottom - d(6) };
                    DrawTextW(mem, wide(&s.promo_feedback_msg).as_ptr(), -1, &mut fbr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                }

                // Sidebar Card 3: Cashier Chat (with unread badge!)
                let c3 = RECT { left: d(SIDEBAR_X), top: d(358), right: d(SIDEBAR_X + SIDEBAR_W), bottom: d(HUB_H - 18) };
                fill_rounded_rect(mem, &c3, COL_CARD, COL_BORDER, d(10));
                SelectObject(mem, s.font_h2);
                SetTextColor(mem, COL_TEXT);
                let mut c3t = RECT { left: c3.left + d(14), top: c3.top + d(10), right: c3.right - d(88), bottom: c3.top + d(32) };
                DrawTextW(mem, wide("Message Cashier").as_ptr(), -1, &mut c3t, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                draw_dark_input_frame(mem, d(SIDEBAR_X + 14), d(HUB_H - 62), d(SIDEBAR_X + SIDEBAR_W - 72), d(HUB_H - 32));
                if s.unread_chat > 0 {
                    let badge_rc = RECT { left: c3.right - d(82), top: c3.top + d(10), right: c3.right - d(14), bottom: c3.top + d(30) };
                    fill_rounded_rect(mem, &badge_rc, COL_RED, COL_RED, d(6));
                    SelectObject(mem, s.font_small);
                    SetTextColor(mem, COL_TEXT);
                    let mut ubr = badge_rc;
                    DrawTextW(mem, wide(&format!("NEW {}", s.unread_chat)).as_ptr(), -1, &mut ubr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                }

                let mut cy_msg = c3.top + d(40);
                let max_msg_y = d(HUB_H - 72);
                SelectObject(mem, s.font_small);
                if s.chat_lines.is_empty() {
                    SetTextColor(mem, COL_DIM);
                    let mut empty_c = RECT { left: c3.left + d(14), top: cy_msg, right: c3.right - d(14), bottom: cy_msg + d(24) };
                    DrawTextW(mem, wide("Ask the Cashier for top-ups or help.").as_ptr(), -1, &mut empty_c, DT_LEFT | DT_SINGLELINE);
                } else {
                    for line in s.chat_lines.iter().rev().take(6).rev() {
                        if cy_msg + d(24) > max_msg_y {
                            break;
                        }
                        SetTextColor(mem, if line.from_cashier { COL_AMBER } else { COL_ACCENT });
                        let prefix = if line.from_cashier { format!("{}: ", line.sender) } else { "You: ".into() };
                        let full = format!("{prefix}{}", line.body);
                        let mut mr = RECT { left: c3.left + d(14), top: cy_msg, right: c3.right - d(14), bottom: cy_msg + d(22) };
                        DrawTextW(mem, wide(&full).as_ptr(), -1, &mut mr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                        cy_msg += d(23);
                    }
                }

                // Bottom-left version footer
                SelectObject(mem, s.font_small);
                SetTextColor(mem, COL_DIM);
                let mut vf = RECT { left: d(GRID_LEFT), top: d(HUB_H - 36), right: d(GRID_LEFT + GRID_W), bottom: d(HUB_H - 16) };
                DrawTextW(
                    mem,
                    wide(&format!("LanCafe v{APP_VERSION}  •  Closing hides to System Tray (Ctrl+Alt+T toggles timer)")).as_ptr(),
                    -1,
                    &mut vf,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );

                BitBlt(hdc, 0, 0, rc.right, rc.bottom, mem, 0, 0, SRCCOPY);
                SelectObject(mem, old_bmp);
                DeleteObject(bmp);
                DeleteDC(mem);
            }
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_hub_catalog_filter_matches_category_and_search() {
        let items = vec![
            AppCatalogEntry { id: 1, name: "Valorant".into(), category: "Game".into(), exe_path: "D:\\Riot\\val.exe".into(), args: "".into(), sort_order: 1, enabled: true },
            AppCatalogEntry { id: 2, name: "Dota 2".into(), category: "Game".into(), exe_path: "D:\\Steam\\dota2.exe".into(), args: "".into(), sort_order: 2, enabled: true },
            AppCatalogEntry { id: 3, name: "Microsoft Edge".into(), category: "Browser".into(), exe_path: "C:\\Edge\\msedge.exe".into(), args: "".into(), sort_order: 3, enabled: true },
            AppCatalogEntry { id: 4, name: "Notepad".into(), category: "Tool".into(), exe_path: "C:\\Windows\\notepad.exe".into(), args: "".into(), sort_order: 4, enabled: true },
        ];
        assert_eq!(filter_hub_catalog(&items, "All", "").len(), 4);
        assert_eq!(filter_hub_catalog(&items, "Game", "").len(), 2);
        assert_eq!(filter_hub_catalog(&items, "Browser", "").len(), 1);
        assert_eq!(filter_hub_catalog(&items, "All", "dota").len(), 1);
        assert_eq!(filter_hub_catalog(&items, "Tool", "valorant").len(), 0);
    }
}
