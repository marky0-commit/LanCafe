use crate::billing::format_rate_summary;
use crate::config::{
    close_open_hub_event, create_open_hub_listener_event, monotonic_ms, poll_open_hub_event,
    AppConfig, APP_VERSION,
};
use crate::net::client::{ClientSessionSnapshot, ClientUiEvent, LanClient};
use crate::net::protocol::{AppCatalogEntry, ClientPolicyPayload, PowerAction, WireMessage};
use crate::security::kbd_hook::{install_keyboard_hook, SharedHookState};
use crate::security::os_detect::detect_windows_version;
use crate::security::policies::{PolicyWorkItem, RestrictionConfig};
use crate::security::{LockExecutionMode, SecurityJournal};
use crate::service::app_discovery::{merge_server_and_detected_apps, scan_local_installed_apps};
use crossbeam_channel::Sender;
use crate::ui_client::client_hub::{ClientHubSnapshot, ClientHubWindow};
use crate::ui_client::session_hud::{SessionHudState, SessionHudWindow};
use crate::ui_client::{
    attach_win32_tooltip, create_tooltip_host, dip, draw_dark_input_frame, draw_modern_button,
    system_dpi_scale, wide, ClientBtnStyle,
};
use parking_lot::Mutex;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows_sys::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::EM_SETCUEBANNER;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

const IDC_TAB_MEMBER: usize = 101;
const IDC_TAB_VOUCHER: usize = 102;
const IDC_EDIT_USER: usize = 103;
const IDC_EDIT_PASS: usize = 104;
const IDC_EDIT_VOUCHER: usize = 105;
const IDC_BTN_SUBMIT: usize = 106;
const IDC_BTN_ADMIN_OK: usize = 107;
const IDC_BTN_ADMIN_CANCEL: usize = 108;
const IDC_EDIT_ADMIN_PASS: usize = 109;
const IDC_BTN_CANCEL_SHUTDOWN: usize = 110;
const WM_TIMER_POLL: usize = 1;
const IDLE_COUNTDOWN_SECS: u64 = 20;

struct OverlayShared {
    cafe_name: String,
    station_name: String,
    offline_admin_hash: String,
    conn_label: String,
    connected: bool,
    rate_label: String,
    session: ClientSessionSnapshot,
    policy: Option<ClientPolicyPayload>,
    voucher_mode: bool,
    feedback_ok: bool,
    feedback_msg: String,
    admin_modal_open: bool,
    primary_hwnd: HWND,
    secondary_hwnds: Vec<HWND>,
    btn_tab_member: HWND,
    btn_tab_voucher: HWND,
    edit_user: HWND,
    edit_pass: HWND,
    edit_voucher: HWND,
    btn_submit: HWND,
    edit_admin_pass: HWND,
    btn_admin_ok: HWND,
    btn_admin_cancel: HWND,
    btn_cancel_shutdown: HWND,
    client: LanClient,
    hook_state: Arc<SharedHookState>,
    in_maint: Arc<AtomicBool>,
    restrictions: Arc<Mutex<RestrictionConfig>>,
    allowlist: Arc<Mutex<String>>,
    policy_tx: Sender<PolicyWorkItem>,
    backup_path: PathBuf,
    maint_flag_path: PathBuf,
    restart_update_target: Option<PathBuf>,
    idle_since_mono_ms: u64,
    shutdown_countdown_rem: Option<u64>,
    journal: SecurityJournal,
    hud: SessionHudWindow,
    hub: ClientHubWindow,
    detected_apps: Arc<Mutex<Vec<AppCatalogEntry>>>,
    detected_apps_dirty: Arc<AtomicBool>,
    open_hub_event: Option<isize>,
    auto_open_hub: bool,
    desktop_widget_mode: bool,
    member_balance_centavos: Option<i64>,
    was_session_active: bool,
    font_title: HFONT,
    font_station: HFONT,
    font_body: HFONT,
    font_small: HFONT,
    br_dark_edit: HBRUSH,
    dpi_scale: f32,
    last_clock_sec: i64,
}

static mut OVERLAY_PTR: *mut OverlayShared = null_mut();

#[allow(clippy::too_many_arguments)]
pub fn run_win32_client_loop(
    cfg: AppConfig,
    client: LanClient,
    hook_state: Arc<SharedHookState>,
    in_maint: Arc<AtomicBool>,
    restrictions: Arc<Mutex<RestrictionConfig>>,
    allowlist: Arc<Mutex<String>>,
    policy_tx: Sender<PolicyWorkItem>,
    backup_path: PathBuf,
    maint_flag_path: PathBuf,
    journal: SecurityJournal,
) -> Result<Option<PathBuf>, String> {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(std::ptr::null());
        let cls_name = wide("LanCafeGdiLockOverlay");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(overlay_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(rgb(0x0F, 0x14, 0x1B)),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let mut monitors: Vec<RECT> = Vec::new();
        EnumDisplayMonitors(
            null_mut(),
            std::ptr::null(),
            Some(enum_monitors_cb),
            &mut monitors as *mut Vec<RECT> as LPARAM,
        );
        if monitors.is_empty() {
            monitors.push(RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            });
        }

        let scale = system_dpi_scale();
        let font_title = make_font(dip(34, scale), 700);
        let font_station = make_font(dip(24, scale), 600);
        let font_body = make_font(dip(16, scale), 600);
        let font_small = make_font(dip(13, scale), 400);
        let br_dark_edit = CreateSolidBrush(rgb(0x16, 0x1E, 0x2B));

        let primary_rect = monitors[0];
        let pw = primary_rect.right - primary_rect.left;
        let ph = primary_rect.bottom - primary_rect.top;

        let primary_hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            cls_name.as_ptr(),
            wide("LanCafe Lock").as_ptr(),
            WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN,
            primary_rect.left,
            primary_rect.top,
            pw,
            ph,
            null_mut(),
            null_mut(),
            hinst,
            std::ptr::null(),
        );

        let mut secondary_hwnds = Vec::new();
        for r in monitors.iter().skip(1) {
            let h = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                cls_name.as_ptr(),
                wide("LanCafe Lock").as_ptr(),
                WS_POPUP | WS_VISIBLE,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                null_mut(),
                null_mut(),
                hinst,
                std::ptr::null(),
            );
            if !h.is_null() {
                secondary_hwnds.push(h);
            }
        }

        let cx = pw / 2;
        let cy = ph / 2;
        let d = |v: i32| dip(v, scale);
        let edit_cls = wide("EDIT");
        let btn_cls = wide("BUTTON");

        let btn_tab_member = CreateWindowExW(0, btn_cls.as_ptr(), wide("Member Login").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, cx - d(170), cy - d(12), d(166), d(36), primary_hwnd, IDC_TAB_MEMBER as _, hinst, std::ptr::null());
        let btn_tab_voucher = CreateWindowExW(0, btn_cls.as_ptr(), wide("Voucher / Promo").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, cx + d(4), cy - d(12), d(166), d(36), primary_hwnd, IDC_TAB_VOUCHER as _, hinst, std::ptr::null());
        // Borderless dark EDIT controls inset cleanly inside custom-painted rounded dark frames!
        let edit_user = CreateWindowExW(0, edit_cls.as_ptr(), wide("").as_ptr(), WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32, cx - d(162), cy + d(47), d(324), d(22), primary_hwnd, IDC_EDIT_USER as _, hinst, std::ptr::null());
        let edit_pass = CreateWindowExW(0, edit_cls.as_ptr(), wide("").as_ptr(), WS_CHILD | WS_VISIBLE | ES_PASSWORD as u32 | ES_AUTOHSCROLL as u32, cx - d(162), cy + d(93), d(324), d(22), primary_hwnd, IDC_EDIT_PASS as _, hinst, std::ptr::null());
        let edit_voucher = CreateWindowExW(0, edit_cls.as_ptr(), wide("").as_ptr(), WS_CHILD | ES_UPPERCASE as u32 | ES_AUTOHSCROLL as u32, cx - d(162), cy + d(65), d(324), d(24), primary_hwnd, IDC_EDIT_VOUCHER as _, hinst, std::ptr::null());
        let btn_submit = CreateWindowExW(0, btn_cls.as_ptr(), wide("Login & Start").as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32, cx - d(170), cy + d(136), d(340), d(42), primary_hwnd, IDC_BTN_SUBMIT as _, hinst, std::ptr::null());

        let edit_admin_pass = CreateWindowExW(0, edit_cls.as_ptr(), wide("").as_ptr(), WS_CHILD | ES_PASSWORD as u32, cx - d(147), cy + d(27), d(294), d(22), primary_hwnd, IDC_EDIT_ADMIN_PASS as _, hinst, std::ptr::null());
        let btn_admin_ok = CreateWindowExW(0, btn_cls.as_ptr(), wide("Unlock Maintenance").as_ptr(), WS_CHILD | BS_OWNERDRAW as u32, cx - d(155), cy + d(72), d(168), d(38), primary_hwnd, IDC_BTN_ADMIN_OK as _, hinst, std::ptr::null());
        let btn_admin_cancel = CreateWindowExW(0, btn_cls.as_ptr(), wide("Cancel").as_ptr(), WS_CHILD | BS_OWNERDRAW as u32, cx + d(21), cy + d(72), d(134), d(38), primary_hwnd, IDC_BTN_ADMIN_CANCEL as _, hinst, std::ptr::null());
        let btn_cancel_shutdown = CreateWindowExW(0, btn_cls.as_ptr(), wide("Cancel — Keep PC On").as_ptr(), WS_CHILD | BS_OWNERDRAW as u32, cx - d(125), cy + d(296), d(250), d(40), primary_hwnd, IDC_BTN_CANCEL_SHUTDOWN as _, hinst, std::ptr::null());

        // Cue-banner placeholders for clean dark inputs
        SendMessageW(edit_user, EM_SETCUEBANNER, 1, wide("Username").as_ptr() as isize);
        SendMessageW(edit_pass, EM_SETCUEBANNER, 1, wide("Password").as_ptr() as isize);
        SendMessageW(edit_voucher, EM_SETCUEBANNER, 1, wide("Voucher or Promo (e.g. CHRISTMAS2026)").as_ptr() as isize);
        SendMessageW(edit_admin_pass, EM_SETCUEBANNER, 1, wide("Admin Password").as_ptr() as isize);

        for h in [btn_tab_member, btn_tab_voucher, edit_user, edit_pass, edit_voucher, btn_submit, edit_admin_pass, btn_admin_ok, btn_admin_cancel, btn_cancel_shutdown] {
            SendMessageW(h, WM_SETFONT, font_body as usize, 1);
        }

        let tip = create_tooltip_host(hinst, primary_hwnd);
        attach_win32_tooltip(tip, primary_hwnd, btn_tab_member, "Log in with a registered Member account and stored balance");
        attach_win32_tooltip(tip, primary_hwnd, btn_tab_voucher, "Redeem a prepaid voucher or public event promo code");
        attach_win32_tooltip(tip, primary_hwnd, edit_user, "Enter your Member username");
        attach_win32_tooltip(tip, primary_hwnd, edit_pass, "Enter your Member password and press Enter");
        attach_win32_tooltip(tip, primary_hwnd, edit_voucher, "Enter your voucher or event promo code (e.g. CHRISTMAS2026)");
        attach_win32_tooltip(tip, primary_hwnd, btn_submit, "Submit credentials or voucher to unlock this PC (shortcut: Enter)");
        attach_win32_tooltip(tip, primary_hwnd, btn_admin_ok, "Unlock PC into Admin Maintenance Mode (works online or offline)");
        attach_win32_tooltip(tip, primary_hwnd, btn_admin_cancel, "Return to the locked screen");

        let hud = SessionHudWindow::create(hinst, client.clone());
        let hub = ClientHubWindow::create(hinst, client.clone());
        let open_hub_event = create_open_hub_listener_event(LockExecutionMode::Live);

        let shared = Box::new(OverlayShared {
            cafe_name: cfg.cafe_name,
            station_name: cfg.station_name,
            offline_admin_hash: cfg.offline_admin_hash,
            conn_label: "Discovering Server...".into(),
            connected: false,
            rate_label: "₱1 = 6 min (₱10 = 60 min)".into(),
            session: ClientSessionSnapshot::default(),
            policy: None,
            voucher_mode: false,
            feedback_ok: true,
            feedback_msg: String::new(),
            admin_modal_open: false,
            primary_hwnd,
            secondary_hwnds,
            btn_tab_member,
            btn_tab_voucher,
            edit_user,
            edit_pass,
            edit_voucher,
            btn_submit,
            edit_admin_pass,
            btn_admin_ok,
            btn_admin_cancel,
            btn_cancel_shutdown,
            client,
            hook_state,
            in_maint,
            restrictions,
            allowlist,
            policy_tx,
            backup_path,
            maint_flag_path,
            restart_update_target: None,
            idle_since_mono_ms: monotonic_ms(),
            shutdown_countdown_rem: None,
            journal,
            hud,
            hub,
            detected_apps: {
                let list = Arc::new(Mutex::new(Vec::new()));
                let list_bg = list.clone();
                let _ = std::thread::Builder::new()
                    .name("lancafe-app-scan".into())
                    .spawn(move || {
                        let found = scan_local_installed_apps(LockExecutionMode::Live);
                        *list_bg.lock() = found;
                    });
                list
            },
            detected_apps_dirty: Arc::new(AtomicBool::new(false)),
            open_hub_event,
            auto_open_hub: true,
            desktop_widget_mode: false,
            member_balance_centavos: None,
            was_session_active: false,
            font_title,
            font_station,
            font_body,
            font_small,
            br_dark_edit,
            dpi_scale: scale,
            last_clock_sec: 0,
        });
        OVERLAY_PTR = Box::into_raw(shared);

        SetTimer(primary_hwnd, WM_TIMER_POLL, 250, None);
        ShowWindow(primary_hwnd, SW_SHOW);
        UpdateWindow(primary_hwnd);

        // Install WH_KEYBOARD_LL strictly AFTER all window init right before pumping messages (prevents boot freeze!)
        let _ = install_keyboard_hook(
            LockExecutionMode::Live,
            (*OVERLAY_PTR).hook_state.clone(),
            &(*OVERLAY_PTR).journal,
        );

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            // Support Esc key to cleanly hide Client Hub to tray from any child input control
            if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize && !OVERLAY_PTR.is_null() {
                let s = &mut *OVERLAY_PTR;
                if s.hub.handle_escape_key(msg.hwnd) {
                    continue;
                }
            }
            // Support Enter-key submission directly inside Lock Screen & Client Hub inputs
            if msg.message == WM_KEYDOWN && msg.wParam == VK_RETURN as usize && !OVERLAY_PTR.is_null() {
                let s = &mut *OVERLAY_PTR;
                if s.hub.handle_enter_key(msg.hwnd) {
                    continue;
                }
                if s.admin_modal_open {
                    submit_admin_unlock(s);
                    continue;
                } else if !s.session.active || s.session.paused {
                    submit_lock_form(s);
                    continue;
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let mut restart_target = None;
        if !OVERLAY_PTR.is_null() {
            let mut b = Box::from_raw(OVERLAY_PTR);
            OVERLAY_PTR = null_mut();
            restart_target = b.restart_update_target.take();
            b.hud.remove_tray_icon_now();
            close_open_hub_event(b.open_hub_event);
            let _ = DeleteObject(b.font_title);
            let _ = DeleteObject(b.font_station);
            let _ = DeleteObject(b.font_body);
            let _ = DeleteObject(b.font_small);
            let _ = DeleteObject(b.br_dark_edit);
        }
        return Ok(restart_target);
    }
}

unsafe fn submit_lock_form(s: &mut OverlayShared) {
    if s.voucher_mode {
        let code = get_control_text(s.edit_voucher);
        s.client.send(WireMessage::RedeemCodeRequest { code, session_id: None });
    } else {
        let username = get_control_text(s.edit_user);
        let password = get_control_text(s.edit_pass);
        s.client.send(WireMessage::MemberLoginRequest { username, password });
    }
}

unsafe fn submit_admin_unlock(s: &mut OverlayShared) {
    let password = get_control_text(s.edit_admin_pass);
    let local_ok = !s.offline_admin_hash.is_empty()
        && crate::config::verify_password(&password, &s.offline_admin_hash);
    if local_ok {
        s.admin_modal_open = false;
        s.feedback_ok = true;
        s.feedback_msg.clear();
        SetWindowTextW(s.edit_admin_pass, wide("").as_ptr());
        apply_maintenance_toggle(s, true);
        if s.connected {
            s.client.send(WireMessage::AdminUnlockRequest { password });
        }
    } else if s.connected {
        s.client.send(WireMessage::AdminUnlockRequest { password });
    } else {
        s.feedback_ok = false;
        s.feedback_msg = "Server offline & password mismatch".into();
    }
    sync_control_visibility(s);
    InvalidateRect(s.primary_hwnd, std::ptr::null(), 1);
}

unsafe fn make_font(px: i32, weight: i32) -> HFONT {
    CreateFontW(
        px,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        OUT_DEFAULT_PRECIS as u32,
        CLIP_DEFAULT_PRECIS as u32,
        CLEARTYPE_QUALITY as u32,
        DEFAULT_PITCH as u32,
        wide("Segoe UI").as_ptr(),
    )
}

unsafe extern "system" fn enum_monitors_cb(
    _hmon: HMONITOR,
    _hdc: HDC,
    rect: *mut RECT,
    lparam: LPARAM,
) -> i32 {
    let vec = &mut *(lparam as *mut Vec<RECT>);
    vec.push(*rect);
    1
}

unsafe fn get_control_text(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

unsafe fn sync_control_visibility(s: &mut OverlayShared) {
    let admin = s.admin_modal_open;
    let show = |h: HWND, vis: bool| {
        ShowWindow(h, if vis { SW_SHOW } else { SW_HIDE });
    };
    show(s.btn_tab_member, !admin && !s.session.paused);
    show(s.btn_tab_voucher, !admin && !s.session.paused);
    show(s.edit_user, !admin && !s.voucher_mode && !s.session.paused);
    show(s.edit_pass, !admin && !s.voucher_mode && !s.session.paused);
    show(s.edit_voucher, !admin && s.voucher_mode && !s.session.paused);
    show(s.btn_submit, !admin && !s.session.paused);
    SetWindowTextW(
        s.btn_submit,
        wide(if s.voucher_mode { "Redeem & Start" } else { "Login & Start" }).as_ptr(),
    );

    show(s.edit_admin_pass, admin);
    show(s.btn_admin_ok, admin);
    show(s.btn_admin_cancel, admin);
    show(s.btn_cancel_shutdown, s.shutdown_countdown_rem.is_some());
}

unsafe fn set_overlay_visible(s: &mut OverlayShared, visible: bool) {
    let cmd = if visible { SW_SHOW } else { SW_HIDE };
    ShowWindow(s.primary_hwnd, cmd);
    for h in &s.secondary_hwnds {
        ShowWindow(*h, cmd);
    }
    if visible {
        SetWindowPos(s.primary_hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        sync_control_visibility(s);
    }
}

unsafe fn apply_maintenance_toggle(s: &mut OverlayShared, enabled: bool) {
    s.in_maint.store(enabled, Ordering::Relaxed);
    s.hook_state.in_maintenance.store(enabled, Ordering::Relaxed);
    s.client.state.lock().in_maintenance = enabled;
    s.session.in_maintenance = enabled;
    s.idle_since_mono_ms = monotonic_ms();
    s.shutdown_countdown_rem = None;
    if enabled {
        let _ = std::fs::write(&s.maint_flag_path, b"1");
        // Dispatch off UI thread so WH_KEYBOARD_LL / Win32 message pump never stalls!
        let _ = s.policy_tx.send(PolicyWorkItem::LiftAll {
            journal: s.journal.clone(),
        });
        set_overlay_visible(s, false);
        s.hud.hide();
        s.hub.hide();
        s.hud.set_maintenance_banner(true);
    } else {
        let _ = std::fs::remove_file(&s.maint_flag_path);
        s.hud.set_maintenance_banner(false);
        let cfg = *s.restrictions.lock();
        let tier = detect_windows_version().tier;
        let _ = s.policy_tx.send(PolicyWorkItem::Apply {
            backup_path: s.backup_path.clone(),
            cfg,
            tier,
            restart_explorer_if_mask_changed: true,
            journal: s.journal.clone(),
        });
        if !s.session.active || s.session.paused {
            set_overlay_visible(s, true);
        } else {
            refresh_active_hud_and_hub(s);
        }
    }
    if s.connected {
        s.client.send(WireMessage::ClientMaintenanceSync { in_maintenance: enabled });
    }
}

unsafe fn refresh_active_hud_and_hub(s: &OverlayShared) {
    let allow_guest_end = s.policy.as_ref().map(|p| p.allow_guest_self_end).unwrap_or(true);
    let time_only_mode = s.policy.as_ref().map(|p| p.timer_time_only_mode).unwrap_or(true);
    let server_catalog = s.policy.as_ref().map(|p| p.app_catalog.clone()).unwrap_or_default();
    let detected = s.detected_apps.lock().clone();
    let catalog = merge_server_and_detected_apps(&server_catalog, &detected);
    let unread = s.hub.unread_chat_count();
    s.hud.update(SessionHudState {
        session: s.session.clone(),
        allow_guest_end,
        time_only_mode,
        desktop_widget_mode: s.desktop_widget_mode,
        member_balance_centavos: s.member_balance_centavos,
        unread_chat: unread,
        catalog: catalog.clone(),
    });
    s.hub.update_snapshot(ClientHubSnapshot {
        cafe_name: s.cafe_name.clone(),
        station_name: s.station_name.clone(),
        connected: s.connected,
        session: s.session.clone(),
        member_balance_centavos: s.member_balance_centavos,
        allow_guest_end,
        desktop_widget_mode: s.desktop_widget_mode,
        catalog,
    });
}

unsafe fn poll_events(s: &mut OverlayShared) {
    if s.hook_state.admin_modal_requested.swap(false, Ordering::Relaxed) {
        if s.in_maint.load(Ordering::Relaxed) {
            apply_maintenance_toggle(s, false);
        } else {
            s.admin_modal_open = true;
            set_overlay_visible(s, true);
        }
        InvalidateRect(s.primary_hwnd, std::ptr::null(), 1);
    }

    if s.hook_state.hud_toggle_requested.swap(false, Ordering::Relaxed) {
        s.hud.toggle_user_hidden();
    }

    if s.detected_apps_dirty.swap(false, Ordering::Relaxed) {
        if s.session.active && !s.session.paused && !s.in_maint.load(Ordering::Relaxed) {
            refresh_active_hud_and_hub(s);
        }
    }

    if s.hub.take_rescan_request() {
        let list_bg = s.detected_apps.clone();
        let dirty_bg = s.detected_apps_dirty.clone();
        let _ = std::thread::Builder::new()
            .name("lancafe-app-rescan".into())
            .spawn(move || {
                let found = scan_local_installed_apps(LockExecutionMode::Live);
                *list_bg.lock() = found;
                dirty_bg.store(true, Ordering::Relaxed);
            });
    }

    // Handle safe `LanCafe Games.lnk --open-hub` IPC signal, tray click, or widget mode toggle
    if poll_open_hub_event(s.open_hub_event) || s.hud.take_open_hub_request() {
        if s.session.active && !s.session.paused && !s.in_maint.load(Ordering::Relaxed) {
            refresh_active_hud_and_hub(s);
            s.hub.show_and_focus();
        }
    }
    if s.hud.take_toggle_widget_mode_request() || s.hub.take_toggle_widget_request() {
        s.desktop_widget_mode = !s.desktop_widget_mode;
        if s.session.active && !s.session.paused && !s.in_maint.load(Ordering::Relaxed) {
            refresh_active_hud_and_hub(s);
        }
    }
    if s.hub.take_hide_hint_request() {
        s.hud.show_toast("Client Hub minimized to tray — click tray icon or LanCafe Games shortcut to reopen");
    }

    // Idle Auto-Shutdown check (smart 20s cancelable Lock Screen countdown; skipped in Maintenance Mode)
    let any_key = s.hook_state.user_activity_detected.swap(false, Ordering::Relaxed);
    let (idle_enabled, idle_mins) = s
        .policy
        .as_ref()
        .map(|p| (p.idle_shutdown_enabled, p.idle_shutdown_minutes))
        .unwrap_or((false, 15));
    let is_idle_locked = !s.session.active && !s.session.paused && !s.in_maint.load(Ordering::Relaxed) && !s.admin_modal_open;
    if !idle_enabled || idle_mins <= 0 || !is_idle_locked || any_key {
        let had_cd = s.shutdown_countdown_rem.is_some();
        s.idle_since_mono_ms = monotonic_ms();
        s.shutdown_countdown_rem = None;
        if had_cd {
            sync_control_visibility(s);
            InvalidateRect(s.primary_hwnd, std::ptr::null(), 1);
        }
    } else {
        let elapsed_s = monotonic_ms().saturating_sub(s.idle_since_mono_ms) / 1000;
        let trigger_s = (idle_mins as u64) * 60;
        if elapsed_s >= trigger_s + IDLE_COUNTDOWN_SECS {
            s.shutdown_countdown_rem = None;
            s.idle_since_mono_ms = monotonic_ms();
            crate::service::power::execute_power_action(
                LockExecutionMode::Live,
                PowerAction::Shutdown,
                "",
                &s.journal,
            );
        } else if elapsed_s >= trigger_s {
            let rem = IDLE_COUNTDOWN_SECS - (elapsed_s - trigger_s);
            if s.shutdown_countdown_rem != Some(rem) {
                s.shutdown_countdown_rem = Some(rem);
                sync_control_visibility(s);
                InvalidateRect(s.primary_hwnd, std::ptr::null(), 1);
            }
        }
    }

    // Refresh Server-synced clock once per second while Lock Overlay is visible,
    // and keep System Tray icon alive across Explorer restarts.
    s.hud.poll_maintenance_tick();
    let cur_sec = s.client.clock_sync.now_utc_ms() / 1000;
    if cur_sec != s.last_clock_sec && (!s.session.active || s.session.paused) {
        s.last_clock_sec = cur_sec;
        InvalidateRect(s.primary_hwnd, std::ptr::null(), 0);
    }

    while let Ok(ev) = s.client.rx_ui.try_recv() {
        match ev {
            ClientUiEvent::ConnectionChanged { connected, server_label } => {
                s.connected = connected;
                s.conn_label = server_label;
                InvalidateRect(s.primary_hwnd, std::ptr::null(), 1);
            }
            ClientUiEvent::PolicyUpdated(p) => {
                let new_r = RestrictionConfig {
                    block_task_manager: p.block_task_manager,
                    block_control_panel_settings: p.block_control_panel_settings,
                    block_regedit_shells: p.block_regedit_shells,
                    hide_game_drives_enabled: p.hide_game_drives_enabled,
                    hidden_drives_mask: p.hidden_drives_mask,
                };
                let old_mask = s.restrictions.lock().effective_drives_mask();
                *s.restrictions.lock() = new_r;
                s.cafe_name = p.cafe_name.clone();
                s.rate_label = format_rate_summary(p.seconds_per_peso);
                s.hook_state
                    .block_alt_tab_when_active
                    .store(p.block_alt_tab_when_active, Ordering::Relaxed);
                s.hook_state
                    .block_task_manager
                    .store(p.block_task_manager, Ordering::Relaxed);
                *s.allowlist.lock() = p.app_allowlist_csv.clone();
                if !s.in_maint.load(Ordering::Relaxed) {
                    let tier = detect_windows_version().tier;
                    let mask_changed = new_r.effective_drives_mask() != old_mask;
                    let _ = s.policy_tx.send(PolicyWorkItem::Apply {
                        backup_path: s.backup_path.clone(),
                        cfg: new_r,
                        tier,
                        restart_explorer_if_mask_changed: mask_changed,
                        journal: s.journal.clone(),
                    });
                }
                s.policy = Some(p);
                if s.session.active && !s.session.paused && !s.in_maint.load(Ordering::Relaxed) {
                    refresh_active_hud_and_hub(s);
                }
                InvalidateRect(s.primary_hwnd, std::ptr::null(), 1);
            }
            ClientUiEvent::PolicyExtUpdated {
                desktop_widget_mode,
                auto_open_hub,
            } => {
                s.desktop_widget_mode = desktop_widget_mode;
                s.auto_open_hub = auto_open_hub;
                if s.session.active && !s.session.paused && !s.in_maint.load(Ordering::Relaxed) {
                    refresh_active_hud_and_hub(s);
                }
            }
            ClientUiEvent::MemberBalanceUpdated(bal) => {
                s.member_balance_centavos = Some(bal);
                if s.session.active && !s.session.paused && !s.in_maint.load(Ordering::Relaxed) {
                    refresh_active_hud_and_hub(s);
                }
            }
            ClientUiEvent::CodeRedeemFeedback {
                ok,
                message,
                new_balance_centavos,
            } => {
                if let Some(bal) = new_balance_centavos {
                    s.member_balance_centavos = Some(bal);
                }
                s.hub.set_promo_feedback(ok, &message);
                if s.session.active && !s.session.paused && !s.in_maint.load(Ordering::Relaxed) {
                    refresh_active_hud_and_hub(s);
                }
            }
            ClientUiEvent::SessionChanged(snap) => {
                let locked = !snap.active || snap.paused;
                let became_active = !s.was_session_active && !locked;
                s.was_session_active = !locked;
                s.hook_state.is_locked.store(locked, Ordering::Relaxed);
                if snap.mode != "member" {
                    s.member_balance_centavos = None;
                }
                s.session = snap;
                if !s.in_maint.load(Ordering::Relaxed) {
                    if locked {
                        s.idle_since_mono_ms = monotonic_ms();
                        s.shutdown_countdown_rem = None;
                        set_overlay_visible(s, true);
                        s.hud.hide();
                        s.hub.hide();
                    } else {
                        s.shutdown_countdown_rem = None;
                        set_overlay_visible(s, false);
                        refresh_active_hud_and_hub(s);
                        if became_active && s.auto_open_hub {
                            s.hub.show_and_focus();
                        }
                    }
                }
                InvalidateRect(s.primary_hwnd, std::ptr::null(), 1);
            }
            ClientUiEvent::LowTimeToast { remaining_seconds } => {
                let chime = s.policy.as_ref().map(|p| p.low_time_audio_chime).unwrap_or(true);
                s.hud.on_low_time_warning(remaining_seconds, chime);
            }
            ClientUiEvent::StationRenamed(new_name) => {
                s.station_name = new_name;
                InvalidateRect(s.primary_hwnd, std::ptr::null(), 1);
            }
            ClientUiEvent::ChatReceived { sender, body } => {
                let play_ping = !s.hub.is_visible();
                let _ = s.hub.push_cashier_message(&sender, &body, play_ping);
                if s.session.active && !s.session.paused && !s.in_maint.load(Ordering::Relaxed) {
                    refresh_active_hud_and_hub(s);
                }
                s.hud.show_toast(&format!("{sender}: {body}"));
            }
            ClientUiEvent::AuthFeedback { ok, message } => {
                s.feedback_ok = ok;
                s.feedback_msg = message;
                if ok {
                    s.admin_modal_open = false;
                    SetWindowTextW(s.edit_pass, wide("").as_ptr());
                    SetWindowTextW(s.edit_voucher, wide("").as_ptr());
                    SetWindowTextW(s.edit_admin_pass, wide("").as_ptr());
                }
                sync_control_visibility(s);
                InvalidateRect(s.primary_hwnd, std::ptr::null(), 1);
            }
            ClientUiEvent::MaintenanceChanged(enabled) => {
                apply_maintenance_toggle(s, enabled);
            }
            ClientUiEvent::RestartForUpdate(target_exe) => {
                s.restart_update_target = Some(target_exe);
                s.hud.hide();
                s.hub.hide();
                s.hud.remove_tray_icon_now();
                PostQuitMessage(0);
                return;
            }
        }
    }
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => 0,
        WM_DRAWITEM => {
            if !OVERLAY_PTR.is_null() {
                let s = &*OVERLAY_PTR;
                let id = wparam & 0xFFFF;
                let (style, bg) = match id {
                    IDC_TAB_MEMBER => (
                        if !s.voucher_mode { ClientBtnStyle::ActiveTab } else { ClientBtnStyle::Secondary },
                        rgb(0x11, 0x17, 0x22),
                    ),
                    IDC_TAB_VOUCHER => (
                        if s.voucher_mode { ClientBtnStyle::ActiveTab } else { ClientBtnStyle::Secondary },
                        rgb(0x11, 0x17, 0x22),
                    ),
                    IDC_BTN_SUBMIT => (ClientBtnStyle::Primary, rgb(0x11, 0x17, 0x22)),
                    IDC_BTN_ADMIN_OK => (ClientBtnStyle::Amber, rgb(0x11, 0x17, 0x22)),
                    IDC_BTN_CANCEL_SHUTDOWN => (ClientBtnStyle::Amber, rgb(0x0B, 0x0F, 0x15)),
                    _ => (ClientBtnStyle::Secondary, rgb(0x11, 0x17, 0x22)),
                };
                return draw_modern_button(lparam, style, s.font_body, bg);
            }
            0
        }
        WM_CTLCOLOREDIT => {
            if !OVERLAY_PTR.is_null() {
                let hdc = wparam as HDC;
                SetTextColor(hdc, rgb(0xF1, 0xF5, 0xF9));
                SetBkColor(hdc, rgb(0x16, 0x1E, 0x2B));
                return (*OVERLAY_PTR).br_dark_edit as isize;
            }
            0
        }
        WM_TIMER => {
            if !OVERLAY_PTR.is_null() {
                poll_events(&mut *OVERLAY_PTR);
            }
            0
        }
        WM_COMMAND => {
            if !OVERLAY_PTR.is_null() {
                let s = &mut *OVERLAY_PTR;
                match wparam & 0xFFFF {
                    IDC_TAB_MEMBER => {
                        s.voucher_mode = false;
                        s.feedback_msg.clear();
                        sync_control_visibility(s);
                        InvalidateRect(s.primary_hwnd, std::ptr::null(), 1);
                    }
                    IDC_TAB_VOUCHER => {
                        s.voucher_mode = true;
                        s.feedback_msg.clear();
                        sync_control_visibility(s);
                        InvalidateRect(s.primary_hwnd, std::ptr::null(), 1);
                    }
                    IDC_BTN_SUBMIT => submit_lock_form(s),
                    IDC_BTN_ADMIN_OK => submit_admin_unlock(s),
                    IDC_BTN_ADMIN_CANCEL => {
                        s.admin_modal_open = false;
                        sync_control_visibility(s);
                        InvalidateRect(s.primary_hwnd, std::ptr::null(), 1);
                    }
                    IDC_BTN_CANCEL_SHUTDOWN => {
                        s.idle_since_mono_ms = monotonic_ms();
                        s.shutdown_countdown_rem = None;
                        sync_control_visibility(s);
                        InvalidateRect(s.primary_hwnd, std::ptr::null(), 1);
                    }
                    _ => {}
                }
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !OVERLAY_PTR.is_null() {
                let s = &*OVERLAY_PTR;
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let mem_dc = CreateCompatibleDC(hdc);
                let bmp = CreateCompatibleBitmap(hdc, rc.right, rc.bottom);
                let old_bmp = SelectObject(mem_dc, bmp);

                let bg = CreateSolidBrush(rgb(0x0B, 0x0F, 0x15));
                FillRect(mem_dc, &rc, bg);
                DeleteObject(bg);

                SetBkMode(mem_dc, TRANSPARENT as i32);

                // Server-synced clock in top-right corner
                if let Some(dt) = chrono::DateTime::from_timestamp_millis(s.client.clock_sync.now_utc_ms()) {
                    let clk = dt.with_timezone(&chrono::Local).format("%H:%M:%S  %a %d %b").to_string();
                    SelectObject(mem_dc, s.font_small);
                    SetTextColor(mem_dc, rgb(0x8B, 0x9B, 0xB2));
                    let mut cr = RECT { left: rc.right - 220, top: 18, right: rc.right - 24, bottom: 42 };
                    DrawTextW(mem_dc, wide(&clk).as_ptr(), -1, &mut cr, DT_RIGHT | DT_SINGLELINE);
                }

                let cx = rc.right / 2;
                let cy = rc.bottom / 2;
                let d = |v: i32| dip(v, s.dpi_scale);
                let card = RECT {
                    left: cx - d(224),
                    top: cy - d(184),
                    right: cx + d(224),
                    bottom: cy + d(238),
                };
                let card_br = CreateSolidBrush(rgb(0x11, 0x17, 0x22));
                let border_pen = CreatePen(PS_SOLID, 1, rgb(0x24, 0x30, 0x42));
                let old_pen = SelectObject(mem_dc, border_pen);
                let old_br = SelectObject(mem_dc, card_br);
                RoundRect(mem_dc, card.left, card.top, card.right, card.bottom, d(16), d(16));
                SelectObject(mem_dc, old_pen);
                SelectObject(mem_dc, old_br);
                DeleteObject(border_pen);
                DeleteObject(card_br);

                // Sleek flat dark rounded frames behind active EDIT inputs (zero 3D gray borders!)
                if s.admin_modal_open {
                    draw_dark_input_frame(mem_dc, cx - d(155), cy + d(20), cx + d(155), cy + d(56));
                } else if !s.session.paused {
                    if s.voucher_mode {
                        draw_dark_input_frame(mem_dc, cx - d(170), cy + d(56), cx + d(170), cy + d(96));
                    } else {
                        draw_dark_input_frame(mem_dc, cx - d(170), cy + d(40), cx + d(170), cy + d(76));
                        draw_dark_input_frame(mem_dc, cx - d(170), cy + d(86), cx + d(170), cy + d(122));
                    }
                }

                let draw_centered = |txt: &str, y: i32, font: HFONT, color: COLORREF| {
                    SelectObject(mem_dc, font);
                    SetTextColor(mem_dc, color);
                    let mut tr = RECT {
                        left: card.left + d(14),
                        top: y,
                        right: card.right - d(14),
                        bottom: y + d(46),
                    };
                    let w = wide(txt);
                    DrawTextW(mem_dc, w.as_ptr(), -1, &mut tr, DT_CENTER | DT_SINGLELINE);
                };

                draw_centered(&s.cafe_name, cy - d(156), s.font_title, rgb(0x3B, 0x82, 0xF6));
                draw_centered(&s.station_name, cy - d(106), s.font_station, rgb(0xF1, 0xF5, 0xF9));
                draw_centered(
                    &format!("{}  •  {}", s.rate_label, if s.connected { "Connected" } else { &s.conn_label }),
                    cy - d(60),
                    s.font_small,
                    if s.connected { rgb(0x22, 0xC5, 0x5E) } else { rgb(0xF5, 0x9E, 0x0B) },
                );

                if s.admin_modal_open {
                    draw_centered("Admin Maintenance Unlock", cy - d(20), s.font_body, rgb(0xFF, 0xD4, 0x00));
                } else if s.session.paused {
                    draw_centered("SESSION PAUSED — Please see Cashier", cy + d(50), s.font_body, rgb(0xA8, 0x55, 0xF7));
                }

                if !s.feedback_msg.is_empty() {
                    draw_centered(
                        &s.feedback_msg,
                        cy + d(190),
                        s.font_small,
                        if s.feedback_ok { rgb(0x22, 0xC5, 0x5E) } else { rgb(0xEF, 0x44, 0x44) },
                    );
                }

                if let Some(rem) = s.shutdown_countdown_rem {
                    draw_centered(
                        &format!("Idle Power Saver: shutting down in {rem}s (press any key to cancel)"),
                        cy + d(256),
                        s.font_body,
                        rgb(0xF5, 0x9E, 0x0B),
                    );
                }

                draw_centered(
                    "Press Ctrl+Shift+Alt+U for Admin Maintenance",
                    rc.bottom - 38,
                    s.font_small,
                    rgb(0x64, 0x74, 0x8B),
                );

                // Subtle LanCafe version watermark in bottom-right corner
                SelectObject(mem_dc, s.font_small);
                SetTextColor(mem_dc, rgb(0x47, 0x55, 0x69));
                let mut vr = RECT {
                    left: rc.right - 160,
                    top: rc.bottom - 34,
                    right: rc.right - 20,
                    bottom: rc.bottom - 12,
                };
                DrawTextW(mem_dc, wide(&format!("LanCafe v{APP_VERSION}")).as_ptr(), -1, &mut vr, DT_RIGHT | DT_SINGLELINE);

                BitBlt(hdc, 0, 0, rc.right, rc.bottom, mem_dc, 0, 0, SRCCOPY);
                SelectObject(mem_dc, old_bmp);
                DeleteObject(bmp);
                DeleteDC(mem_dc);
            }
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
