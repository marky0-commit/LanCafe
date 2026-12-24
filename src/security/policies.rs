use crate::error::AppResult;
use crate::security::backup::PolicyBackupSnapshot;
use crate::security::os_detect::WindowsTier;
use crate::security::{
    LockExecutionMode, RegRoot, RegValue, RegistryBackend, SecurityAction, SecurityJournal,
    WinRegBackend,
};
use crossbeam_channel::{unbounded, Sender};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Asynchronous policy & shell refresh tasks executed OFF the Win32 UI / `WH_KEYBOARD_LL` thread
/// so cold boot, policy updates, and Maintenance Mode toggles never freeze the Client UI ("Not Responding").
pub enum PolicyWorkItem {
    Apply {
        backup_path: PathBuf,
        cfg: RestrictionConfig,
        tier: WindowsTier,
        /// Only restarts `explorer.exe` when `NoDrives` actually differs from the currently active registry value.
        restart_explorer_if_mask_changed: bool,
        journal: SecurityJournal,
    },
    LiftAll {
        journal: SecurityJournal,
    },
}

/// Spawns a single serialized background worker for registry writes + bounded Explorer notifications.
pub fn spawn_policy_worker(exec_mode: LockExecutionMode) -> Sender<PolicyWorkItem> {
    let (tx, rx) = unbounded::<PolicyWorkItem>();
    let _ = std::thread::Builder::new()
        .name("lancafe-policy-worker".into())
        .spawn(move || {
            let backend = WinRegBackend;
            while let Ok(item) = rx.recv() {
                if !exec_mode.is_live() {
                    continue;
                }
                match item {
                    PolicyWorkItem::Apply {
                        backup_path,
                        cfg,
                        tier,
                        restart_explorer_if_mask_changed,
                        journal,
                    } => {
                        let prev_mask = match backend.get_value(RegRoot::Hkcu, POL_EXPLORER, "NoDrives") {
                            Some(RegValue::Dword(v)) => v,
                            _ => 0,
                        };
                        let _ = apply_lockdown_policies(
                            &backend,
                            Some(&backup_path),
                            cfg,
                            tier,
                            &journal,
                        );
                        let new_mask = cfg.effective_drives_mask();
                        let should_restart_explorer =
                            restart_explorer_if_mask_changed && prev_mask != new_mask;
                        refresh_explorer_shell(exec_mode, should_restart_explorer, &journal);
                    }
                    PolicyWorkItem::LiftAll { journal } => {
                        let had_hidden_drives = matches!(
                            backend.get_value(RegRoot::Hkcu, POL_EXPLORER, "NoDrives"),
                            Some(RegValue::Dword(v)) if v > 0
                        ) || matches!(
                            backend.get_value(RegRoot::Hklm, POL_EXPLORER, "NoDrives"),
                            Some(RegValue::Dword(v)) if v > 0
                        );
                        let _ = lift_all_lockdown_policies(&backend, &journal);
                        refresh_explorer_shell(exec_mode, had_hidden_drives, &journal);
                    }
                }
            }
        });
    tx
}

pub const POL_SYSTEM: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\System";
pub const POL_EXPLORER: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
pub const POL_DISALLOW_RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\DisallowRun";
const MAX_DISALLOW_SLOTS: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestrictionConfig {
    pub block_task_manager: bool,
    pub block_control_panel_settings: bool,
    pub block_regedit_shells: bool,
    pub hide_game_drives_enabled: bool,
    pub hidden_drives_mask: u32,
}

impl Default for RestrictionConfig {
    fn default() -> Self {
        Self {
            block_task_manager: true,
            block_control_panel_settings: true,
            block_regedit_shells: true,
            hide_game_drives_enabled: true,
            hidden_drives_mask: 24, // D: + E:
        }
    }
}

impl RestrictionConfig {
    pub fn effective_drives_mask(&self) -> u32 {
        if self.hide_game_drives_enabled {
            self.hidden_drives_mask
        } else {
            0
        }
    }
}

/// Computes Explorer `NoDrives` / `NoViewOnDrive` bitmask: sum(2^(letter - 'A')).
/// Example: D: (8) + E: (16) = 24, C: (4) + D: (8) + E: (16) = 28.
pub fn compute_drive_mask(letters: &[char]) -> u32 {
    let mut mask = 0u32;
    for ch in letters {
        let up = ch.to_ascii_uppercase();
        if up.is_ascii_uppercase() {
            let bit = (up as u8 - b'A') as u32;
            mask |= 1u32 << bit;
        }
    }
    mask
}

pub fn decode_drive_mask(mask: u32) -> Vec<char> {
    let mut out = Vec::new();
    for i in 0..26u32 {
        if (mask & (1u32 << i)) != 0 {
            out.push((b'A' + i as u8) as char);
        }
    }
    out
}

pub fn format_drive_mask_label(mask: u32) -> String {
    let chars = decode_drive_mask(mask);
    if chars.is_empty() {
        "None".to_string()
    } else {
        chars.into_iter().map(|c| format!("{c}:")).collect::<Vec<_>>().join(", ")
    }
}

fn set_or_delete_dword(
    backend: &dyn RegistryBackend,
    root: RegRoot,
    path: &str,
    name: &str,
    value: Option<u32>,
) {
    let _ = match value {
        Some(v) => backend.set_value(root, path, name, &RegValue::Dword(v)),
        None => backend.delete_value(root, path, name),
    };
}

/// Applies granular kiosk policies to **both `HKLM` and `HKCU`** (gracefully tolerating HKLM access denied
/// when running un-elevated, while succeeding fully when elevated/Service or on `InMemoryRegBackend`).
///
/// Decision #4 (Zero Explorer `"Restrictions"` modals): never sets `DisallowRun=1`.
/// Blocked executables (`cmd.exe`, `powershell.exe`, `wt.exe`, `regedit.exe`, `Taskmgr.exe`, etc.)
/// are terminated silently by the 300ms process watchdog instead.
pub fn apply_lockdown_policies(
    backend: &dyn RegistryBackend,
    backup_path: Option<&Path>,
    cfg: RestrictionConfig,
    _tier: WindowsTier,
    journal: &SecurityJournal,
) -> AppResult<PolicyBackupSnapshot> {
    let had_backup = backup_path.map(|p| p.exists()).unwrap_or(false);
    let mut snapshot = backup_path
        .and_then(PolicyBackupSnapshot::load)
        .unwrap_or_default();

    let eff_mask = cfg.effective_drives_mask();

    for root in [RegRoot::Hkcu, RegRoot::Hklm] {
        // System policies
        let system_entries = [
            ("DisableTaskMgr", if cfg.block_task_manager { Some(1) } else { None }),
            ("DisableRegistryTools", if cfg.block_regedit_shells { Some(1) } else { None }),
            ("DisableLockWorkstation", Some(1)),
            ("DisableChangePassword", Some(1)),
        ];
        for (name, val) in system_entries {
            if !had_backup {
                // Capture only clean pre-install baselines; never poison backup with self-written `1`s
                let prior = backend.get_value(root, POL_SYSTEM, name);
                if prior != Some(RegValue::Dword(1)) {
                    snapshot.capture_if_missing(backend, root, POL_SYSTEM, name);
                }
            }
            set_or_delete_dword(backend, root, POL_SYSTEM, name, val);
        }

        // Explorer policies including dual-hive NoDrives + NoViewOnDrive (DisallowRun ALWAYS cleared!)
        let drive_val = if eff_mask > 0 { Some(eff_mask) } else { None };
        let explorer_entries = [
            ("NoLogoff", Some(1)),
            ("NoClose", Some(1)),
            ("NoControlPanel", if cfg.block_control_panel_settings { Some(1) } else { None }),
            ("NoWinKeys", Some(1)),
            ("DisallowRun", None),
            ("NoDrives", drive_val),
            ("NoViewOnDrive", drive_val),
        ];
        for (name, val) in explorer_entries {
            if !had_backup && name != "DisallowRun" {
                let prior = backend.get_value(root, POL_EXPLORER, name);
                let is_self_locked = match name {
                    "NoDrives" | "NoViewOnDrive" => prior == Some(RegValue::Dword(eff_mask)) && eff_mask > 0,
                    _ => prior == Some(RegValue::Dword(1)),
                };
                if !is_self_locked {
                    snapshot.capture_if_missing(backend, root, POL_EXPLORER, name);
                }
            }
            set_or_delete_dword(backend, root, POL_EXPLORER, name, val);
        }

        // Clear any leftover DisallowRun executable slots from older versions
        for slot in 1..=MAX_DISALLOW_SLOTS {
            let key_name = slot.to_string();
            let _ = backend.delete_value(root, POL_DISALLOW_RUN, &key_name);
        }
    }

    if let Some(p) = backup_path {
        if !had_backup {
            let _ = snapshot.save(p);
        }
    }
    journal.record(SecurityAction::PoliciesApplied {
        hidden_drives_mask: eff_mask,
    });
    Ok(snapshot)
}

/// Unconditionally lifts EVERY LanCafe OS restriction & hidden drive key in **both `HKCU` and `HKLM`**.
/// Immune to poisoned or missing `policy_backup.json` snapshots (used by Maintenance Mode and Uninstall).
pub fn lift_all_lockdown_policies(
    backend: &dyn RegistryBackend,
    journal: &SecurityJournal,
) -> AppResult<()> {
    for root in [RegRoot::Hkcu, RegRoot::Hklm] {
        for name in [
            "DisableTaskMgr",
            "DisableRegistryTools",
            "DisableLockWorkstation",
            "DisableChangePassword",
        ] {
            let _ = backend.delete_value(root, POL_SYSTEM, name);
        }
        for name in [
            "NoLogoff",
            "NoClose",
            "NoControlPanel",
            "NoWinKeys",
            "DisallowRun",
            "NoDrives",
            "NoViewOnDrive",
        ] {
            let _ = backend.delete_value(root, POL_EXPLORER, name);
        }
        for slot in 1..=MAX_DISALLOW_SLOTS {
            let _ = backend.delete_value(root, POL_DISALLOW_RUN, &slot.to_string());
        }
    }
    journal.record(SecurityAction::PoliciesRestored);
    Ok(())
}

pub fn restore_lockdown_policies(
    backend: &dyn RegistryBackend,
    snapshot: &PolicyBackupSnapshot,
    journal: &SecurityJournal,
) -> AppResult<()> {
    // Ignore individual HKLM errors when restoring un-elevated
    for entry in &snapshot.entries {
        let _ = match &entry.prior_value {
            Some(val) => backend.set_value(entry.root, &entry.path, &entry.name, val),
            None => backend.delete_value(entry.root, &entry.path, &entry.name),
        };
    }
    journal.record(SecurityAction::PoliciesRestored);
    Ok(())
}

/// Immediately notifies Windows Shell & File Explorer to reload `NoDrives` / `NoViewOnDrive`
/// and Explorer policies without requiring a reboot. Strictly no-op in `SimulatedHeadless`.
pub fn refresh_explorer_shell(
    exec_mode: LockExecutionMode,
    restart_explorer_for_drives: bool,
    journal: &SecurityJournal,
) {
    journal.record(SecurityAction::ExplorerShellRefreshed);
    if !exec_mode.is_live() {
        return;
    }

    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    unsafe {
        use windows_sys::Win32::UI::Shell::{
            SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNE_DRIVEADD, SHCNF_IDLIST, SHCNF_PATHW,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, SMTO_NOTIMEOUTIFNOTHUNG,
            WM_SETTINGCHANGE,
        };

        for topic in ["Policy", "Environment", "ShellState"] {
            let w: Vec<u16> = OsStr::new(topic).encode_wide().chain(std::iter::once(0)).collect();
            let mut result: usize = 0;
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                w.as_ptr() as isize,
                SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG,
                300,
                &mut result,
            );
        }
        SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
        for drv in ["C:\\", "D:\\", "E:\\", "F:\\", "G:\\"] {
            if Path::new(drv).exists() {
                let w: Vec<u16> = OsStr::new(drv).encode_wide().chain(std::iter::once(0)).collect();
                SHChangeNotify(
                    SHCNE_DRIVEADD as i32,
                    SHCNF_PATHW,
                    w.as_ptr() as *const core::ffi::c_void,
                    std::ptr::null(),
                );
            }
        }

        if restart_explorer_for_drives {
            // Close open File Explorer windows first
            let _ = windows_sys::Win32::UI::WindowsAndMessaging::EnumWindows(
                Some(close_explorer_folder_windows),
                0,
            );
            restart_current_session_explorer();
        }
    }
}

unsafe extern "system" fn close_explorer_folder_windows(
    hwnd: windows_sys::Win32::Foundation::HWND,
    _lparam: isize,
) -> i32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClassNameW, PostMessageW, WM_CLOSE};
    let mut cls = [0u16; 64];
    let n = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32);
    if n > 0 {
        let name = String::from_utf16_lossy(&cls[..n as usize]);
        if name == "CabinetWClass" || name == "ExploreWClass" {
            let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
    }
    1
}

unsafe fn restart_current_session_explorer() {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, TerminateProcess, PROCESS_TERMINATE,
    };

    let mut self_session: u32 = 0;
    let _ = windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(
        GetCurrentProcessId(),
        &mut self_session,
    );

    let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    let mut killed_any = false;
    if snap != INVALID_HANDLE_VALUE {
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                let mut sid = u32::MAX;
                if windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(
                    pe.th32ProcessID,
                    &mut sid,
                ) != 0
                    && sid == self_session
                {
                    let end = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                    let name = String::from_utf16_lossy(&pe.szExeFile[..end]);
                    if name.eq_ignore_ascii_case("explorer.exe") {
                        let h = OpenProcess(PROCESS_TERMINATE, 0, pe.th32ProcessID);
                        if !h.is_null() {
                            let _ = TerminateProcess(h, 0);
                            let _ = CloseHandle(h);
                            killed_any = true;
                        }
                    }
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }

    if killed_any {
        // Wait up to 1.5s for Winlogon to respawn Explorer as the logged-in user
        let mut alive = false;
        for _ in 0..10 {
            std::thread::sleep(std::time::Duration::from_millis(150));
            let snap2 = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap2 != INVALID_HANDLE_VALUE {
                let mut pe: PROCESSENTRY32W = std::mem::zeroed();
                pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
                if Process32FirstW(snap2, &mut pe) != 0 {
                    loop {
                        let mut sid = u32::MAX;
                        if windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(
                            pe.th32ProcessID,
                            &mut sid,
                        ) != 0
                            && sid == self_session
                        {
                            let end = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                            let name = String::from_utf16_lossy(&pe.szExeFile[..end]);
                            if name.eq_ignore_ascii_case("explorer.exe") {
                                alive = true;
                                break;
                            }
                        }
                        if Process32NextW(snap2, &mut pe) == 0 {
                            break;
                        }
                    }
                }
                let _ = CloseHandle(snap2);
            }
            if alive {
                break;
            }
        }
        if !alive {
            // Always spawn Explorer under the interactive logged-in user token (never SYSTEM!)
            let _ = crate::service::launcher::spawn_as_interactive_user(
                Path::new(r"C:\Windows\explorer.exe"),
                "",
                None,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::security::InMemoryRegBackend;

    #[test]
    fn no_drives_bitmask_roundtrip() {
        assert_eq!(compute_drive_mask(&['D']), 8);
        assert_eq!(compute_drive_mask(&['E']), 16);
        assert_eq!(compute_drive_mask(&['D', 'E']), 24);
        assert_eq!(compute_drive_mask(&['d', 'e', 'D']), 24);
        assert_eq!(compute_drive_mask(&['C', 'D', 'E']), 28); // C=4, D=8, E=16
        assert_eq!(decode_drive_mask(24), vec!['D', 'E']);
    }

    #[test]
    fn dual_hive_hklm_hkcu_granular_toggles_and_restore() {
        let reg = InMemoryRegBackend::new();
        let journal = SecurityJournal::new();
        reg.set_value(RegRoot::Hkcu, POL_EXPLORER, "NoDrives", &RegValue::Dword(0))
            .unwrap();

        let cfg_all = RestrictionConfig::default();
        let snap = apply_lockdown_policies(&reg, None, cfg_all, WindowsTier::Windows11, &journal).unwrap();

        // Both HKCU and HKLM must receive NoDrives and NoViewOnDrive = 24
        for root in [RegRoot::Hkcu, RegRoot::Hklm] {
            assert_eq!(reg.get_value(root, POL_SYSTEM, "DisableTaskMgr"), Some(RegValue::Dword(1)));
            assert_eq!(reg.get_value(root, POL_SYSTEM, "DisableRegistryTools"), Some(RegValue::Dword(1)));
            assert_eq!(reg.get_value(root, POL_EXPLORER, "NoControlPanel"), Some(RegValue::Dword(1)));
            assert_eq!(reg.get_value(root, POL_EXPLORER, "NoDrives"), Some(RegValue::Dword(24)));
            assert_eq!(reg.get_value(root, POL_EXPLORER, "NoViewOnDrive"), Some(RegValue::Dword(24)));
        }

        // Toggle TaskMgr & Hide Game Drives OFF -> clears both HKLM & HKCU
        let cfg_partial = RestrictionConfig {
            block_task_manager: false,
            block_control_panel_settings: true,
            block_regedit_shells: false,
            hide_game_drives_enabled: false,
            hidden_drives_mask: 24,
        };
        let _ = apply_lockdown_policies(&reg, None, cfg_partial, WindowsTier::Windows11, &journal).unwrap();
        for root in [RegRoot::Hkcu, RegRoot::Hklm] {
            assert_eq!(reg.get_value(root, POL_SYSTEM, "DisableTaskMgr"), None);
            assert_eq!(reg.get_value(root, POL_SYSTEM, "DisableRegistryTools"), None);
            assert_eq!(reg.get_value(root, POL_EXPLORER, "NoDrives"), None);
            assert_eq!(reg.get_value(root, POL_EXPLORER, "NoViewOnDrive"), None);
            assert_eq!(reg.get_value(root, POL_EXPLORER, "NoControlPanel"), Some(RegValue::Dword(1)));
        }

        refresh_explorer_shell(LockExecutionMode::SimulatedHeadless, true, &journal);
        assert!(journal.snapshot().contains(&SecurityAction::ExplorerShellRefreshed));

        // Restore reverts original snapshot
        restore_lockdown_policies(&reg, &snap, &journal).unwrap();
        assert_eq!(reg.get_value(RegRoot::Hkcu, POL_SYSTEM, "DisableTaskMgr"), None);
        assert_eq!(reg.get_value(RegRoot::Hkcu, POL_EXPLORER, "NoDrives"), Some(RegValue::Dword(0)));
        assert_eq!(reg.get_value(RegRoot::Hklm, POL_EXPLORER, "NoDrives"), None);
    }

    #[test]
    fn maintenance_lift_clears_both_hives_even_without_clean_backup() {
        let reg = InMemoryRegBackend::new();
        let journal = SecurityJournal::new();

        // Simulate a poisoned/locked registry with DisallowRun left over from v1.2
        for root in [RegRoot::Hkcu, RegRoot::Hklm] {
            reg.set_value(root, POL_SYSTEM, "DisableTaskMgr", &RegValue::Dword(1)).unwrap();
            reg.set_value(root, POL_SYSTEM, "DisableRegistryTools", &RegValue::Dword(1)).unwrap();
            reg.set_value(root, POL_EXPLORER, "NoControlPanel", &RegValue::Dword(1)).unwrap();
            reg.set_value(root, POL_EXPLORER, "NoClose", &RegValue::Dword(1)).unwrap();
            reg.set_value(root, POL_EXPLORER, "NoDrives", &RegValue::Dword(24)).unwrap();
            reg.set_value(root, POL_EXPLORER, "NoViewOnDrive", &RegValue::Dword(24)).unwrap();
            reg.set_value(root, POL_EXPLORER, "DisallowRun", &RegValue::Dword(1)).unwrap();
            reg.set_value(root, POL_DISALLOW_RUN, "1", &RegValue::String("cmd.exe".into())).unwrap();
        }

        // Apply v1.3 lockdown -> DisallowRun MUST be cleared to prevent Explorer Restrictions popups
        let _ = apply_lockdown_policies(&reg, None, RestrictionConfig::default(), WindowsTier::Windows11, &journal).unwrap();
        for root in [RegRoot::Hkcu, RegRoot::Hklm] {
            assert_eq!(reg.get_value(root, POL_EXPLORER, "DisallowRun"), None);
            assert_eq!(reg.get_value(root, POL_DISALLOW_RUN, "1"), None);
            assert_eq!(reg.get_value(root, POL_SYSTEM, "DisableTaskMgr"), Some(RegValue::Dword(1)));
        }

        // Unconditional maintenance lift clears EVERYTHING in BOTH hives without needing a backup
        lift_all_lockdown_policies(&reg, &journal).unwrap();
        for root in [RegRoot::Hkcu, RegRoot::Hklm] {
            assert_eq!(reg.get_value(root, POL_SYSTEM, "DisableTaskMgr"), None);
            assert_eq!(reg.get_value(root, POL_SYSTEM, "DisableRegistryTools"), None);
            assert_eq!(reg.get_value(root, POL_EXPLORER, "NoControlPanel"), None);
            assert_eq!(reg.get_value(root, POL_EXPLORER, "NoClose"), None);
            assert_eq!(reg.get_value(root, POL_EXPLORER, "NoDrives"), None);
            assert_eq!(reg.get_value(root, POL_EXPLORER, "NoViewOnDrive"), None);
            assert_eq!(reg.get_value(root, POL_EXPLORER, "DisallowRun"), None);
        }
    }

    #[test]
    fn multi_hive_system_and_interactive_user_sids_unlocked_in_maintenance() {
        let user1 = "S-1-5-21-399001-1001";
        let user2 = "S-1-5-21-399001-1002";
        // Simulate running as NT AUTHORITY\SYSTEM (.DEFAULT) while two interactive users have hives loaded
        let reg = InMemoryRegBackend::with_user_sids(&[user1, user2], ".DEFAULT");
        let journal = SecurityJournal::new();

        // Seed stale locked policies in BOTH real user hives + .DEFAULT + HKLM
        for sid in [user1, user2, ".DEFAULT"] {
            reg.set_user_hive_value(sid, POL_SYSTEM, "DisableTaskMgr", &RegValue::Dword(1));
            reg.set_user_hive_value(sid, POL_SYSTEM, "DisableRegistryTools", &RegValue::Dword(1));
            reg.set_user_hive_value(sid, POL_EXPLORER, "NoControlPanel", &RegValue::Dword(1));
            reg.set_user_hive_value(sid, POL_EXPLORER, "NoDrives", &RegValue::Dword(24));
            reg.set_user_hive_value(sid, POL_EXPLORER, "NoViewOnDrive", &RegValue::Dword(24));
        }
        reg.set_value(RegRoot::Hklm, POL_SYSTEM, "DisableTaskMgr", &RegValue::Dword(1)).unwrap();
        reg.set_value(RegRoot::Hklm, POL_EXPLORER, "NoDrives", &RegValue::Dword(24)).unwrap();

        // Entering Maintenance Mode as SYSTEM MUST clear BOTH interactive user SIDs AND HKLM!
        lift_all_lockdown_policies(&reg, &journal).unwrap();
        for sid in [user1, user2, ".DEFAULT"] {
            assert_eq!(reg.get_user_hive_value(sid, POL_SYSTEM, "DisableTaskMgr"), None);
            assert_eq!(reg.get_user_hive_value(sid, POL_SYSTEM, "DisableRegistryTools"), None);
            assert_eq!(reg.get_user_hive_value(sid, POL_EXPLORER, "NoControlPanel"), None);
            assert_eq!(reg.get_user_hive_value(sid, POL_EXPLORER, "NoDrives"), None);
            assert_eq!(reg.get_user_hive_value(sid, POL_EXPLORER, "NoViewOnDrive"), None);
        }
        assert_eq!(reg.get_value(RegRoot::Hklm, POL_SYSTEM, "DisableTaskMgr"), None);
        assert_eq!(reg.get_value(RegRoot::Hklm, POL_EXPLORER, "NoDrives"), None);

        // Exiting Maintenance Mode re-applies restrictions cleanly to all interactive user SIDs + HKLM
        let _ = apply_lockdown_policies(&reg, None, RestrictionConfig::default(), WindowsTier::Windows11, &journal).unwrap();
        for sid in [user1, user2] {
            assert_eq!(reg.get_user_hive_value(sid, POL_SYSTEM, "DisableTaskMgr"), Some(RegValue::Dword(1)));
            assert_eq!(reg.get_user_hive_value(sid, POL_EXPLORER, "NoDrives"), Some(RegValue::Dword(24)));
        }
        assert_eq!(reg.get_value(RegRoot::Hklm, POL_EXPLORER, "NoViewOnDrive"), Some(RegValue::Dword(24)));

        // Switching HKCU back to user1 also sees clean values after lift
        reg.set_active_hkcu_sid(user1);
        lift_all_lockdown_policies(&reg, &journal).unwrap();
        assert_eq!(reg.get_user_hive_value(user1, POL_SYSTEM, "DisableTaskMgr"), None);
        assert_eq!(reg.get_user_hive_value(user2, POL_EXPLORER, "NoViewOnDrive"), None);
    }
}
