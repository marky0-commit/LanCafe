use crate::error::AppResult;
use crate::security::backup::PolicyBackupSnapshot;
use crate::security::os_detect::WindowsTier;
use crate::security::{RegRoot, RegValue, RegistryBackend, SecurityAction, SecurityJournal};
use std::path::Path;

pub const POL_SYSTEM: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\System";
pub const POL_EXPLORER: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
pub const POL_DISALLOW_RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\DisallowRun";

/// Computes Explorer `NoDrives` / `NoViewOnDrive` bitmask: sum(2^(letter - 'A')).
/// Example: D: (8) + E: (16) = 24.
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

pub fn blocked_executables_for_tier(tier: WindowsTier) -> Vec<&'static str> {
    let mut list = vec![
        "Taskmgr.exe",
        "regedit.exe",
        "regedt32.exe",
        "cmd.exe",
        "powershell.exe",
        "pwsh.exe",
        "SystemSettings.exe",
        "control.exe",
        "mmc.exe",
        "msconfig.exe",
        "netplwiz.exe",
        "procexp.exe",
        "procexp64.exe",
        "ProcessHacker.exe",
        "SystemInformer.exe",
    ];
    if tier == WindowsTier::Windows11 {
        list.push("wt.exe");
        list.push("WindowsTerminal.exe");
        list.push("OpenConsole.exe");
    } else {
        // Also block Windows Terminal if installed on Windows 10
        list.push("wt.exe");
        list.push("WindowsTerminal.exe");
    }
    list
}

/// Captures prior registry values to `backup_path` (first run) and applies kiosk lockdown + NoDrives.
pub fn apply_lockdown_policies(
    backend: &dyn RegistryBackend,
    backup_path: Option<&Path>,
    hidden_drives_mask: u32,
    tier: WindowsTier,
    journal: &SecurityJournal,
) -> AppResult<PolicyBackupSnapshot> {
    let mut snapshot = backup_path
        .and_then(PolicyBackupSnapshot::load)
        .unwrap_or_default();

    let system_dwords = [
        ("DisableTaskMgr", 1u32),
        ("DisableLockWorkstation", 1u32),
        ("DisableChangePassword", 1u32),
        ("DisableRegistryTools", 1u32),
    ];
    for (name, val) in system_dwords {
        snapshot.capture_if_missing(backend, RegRoot::Hkcu, POL_SYSTEM, name);
        backend.set_value(RegRoot::Hkcu, POL_SYSTEM, name, &RegValue::Dword(val))?;
    }

    let explorer_dwords = [
        ("NoLogoff", 1u32),
        ("NoClose", 1u32),
        ("NoControlPanel", 1u32),
        ("NoWinKeys", 1u32),
        ("DisallowRun", 1u32),
        ("NoDrives", hidden_drives_mask),
        ("NoViewOnDrive", hidden_drives_mask),
    ];
    for (name, val) in explorer_dwords {
        snapshot.capture_if_missing(backend, RegRoot::Hkcu, POL_EXPLORER, name);
        backend.set_value(RegRoot::Hkcu, POL_EXPLORER, name, &RegValue::Dword(val))?;
    }

    for (idx, exe) in blocked_executables_for_tier(tier).into_iter().enumerate() {
        let key_name = (idx + 1).to_string();
        snapshot.capture_if_missing(backend, RegRoot::Hkcu, POL_DISALLOW_RUN, &key_name);
        backend.set_value(
            RegRoot::Hkcu,
            POL_DISALLOW_RUN,
            &key_name,
            &RegValue::String(exe.to_string()),
        )?;
    }

    if let Some(p) = backup_path {
        let _ = snapshot.save(p);
    }
    journal.record(SecurityAction::PoliciesApplied { hidden_drives_mask });
    Ok(snapshot)
}

pub fn restore_lockdown_policies(
    backend: &dyn RegistryBackend,
    snapshot: &PolicyBackupSnapshot,
    journal: &SecurityJournal,
) -> AppResult<()> {
    snapshot.restore_all(backend)?;
    journal.record(SecurityAction::PoliciesRestored);
    Ok(())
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
    fn backup_apply_restore_idempotent_on_in_memory_backend() {
        let reg = InMemoryRegBackend::new();
        let journal = SecurityJournal::new();
        // Simulate pre-existing user preference
        reg.set_value(RegRoot::Hkcu, POL_EXPLORER, "NoDrives", &RegValue::Dword(0))
            .unwrap();

        let snap = apply_lockdown_policies(&reg, None, 24, WindowsTier::Windows11, &journal).unwrap();
        assert_eq!(
            reg.get_value(RegRoot::Hkcu, POL_SYSTEM, "DisableTaskMgr"),
            Some(RegValue::Dword(1))
        );
        assert_eq!(
            reg.get_value(RegRoot::Hkcu, POL_EXPLORER, "NoDrives"),
            Some(RegValue::Dword(24))
        );
        assert_eq!(
            reg.get_value(RegRoot::Hkcu, POL_EXPLORER, "NoViewOnDrive"),
            Some(RegValue::Dword(24))
        );
        assert_eq!(
            reg.get_value(RegRoot::Hkcu, POL_EXPLORER, "NoControlPanel"),
            Some(RegValue::Dword(1))
        );
        // Win11 includes wt.exe
        let has_wt = (1..=30).any(|i| {
            reg.get_value(RegRoot::Hkcu, POL_DISALLOW_RUN, &i.to_string())
                == Some(RegValue::String("wt.exe".to_string()))
        });
        assert!(has_wt);

        // Restore must revert pre-existing keys and delete newly added ones
        restore_lockdown_policies(&reg, &snap, &journal).unwrap();
        assert_eq!(reg.get_value(RegRoot::Hkcu, POL_SYSTEM, "DisableTaskMgr"), None);
        assert_eq!(
            reg.get_value(RegRoot::Hkcu, POL_EXPLORER, "NoDrives"),
            Some(RegValue::Dword(0))
        );
    }
}
