#![cfg_attr(not(test), windows_subsystem = "windows")]

use lancafe::billing::{open_time_billable_pesos, prepaid_seconds_for_pesos};
use lancafe::config::{
    acquire_client_single_instance, cleanup_old_update_binary, report_fatal_startup_error,
    signal_open_client_hub, store_active_client_guard, wait_for_pid_exit, AppRole, DataPaths,
    APP_VERSION,
};
use lancafe::net::client::current_process_ram_mb;
use lancafe::security::kbd_hook::{evaluate_key_event, KeyDecision, VK_LWIN, VK_TAB, VK_U};
use lancafe::security::os_detect::classify_build;
use lancafe::security::policies::{
    apply_lockdown_policies, compute_drive_mask, restore_lockdown_policies, RestrictionConfig,
};
use lancafe::security::{InMemoryRegBackend, LockExecutionMode, RegRoot, RegValue, RegistryBackend, SecurityJournal};
use lancafe::{service, ui_client};
use std::path::PathBuf;

fn attach_parent_console_if_present() {
    unsafe {
        use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn enable_dpi_awareness() {
    unsafe {
        use windows_sys::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn run_client_self_test() -> Result<(), String> {
    if open_time_billable_pesos(3600, 360, 1) != 10 || open_time_billable_pesos(3660, 360, 1) != 11 {
        return Err("Billing ceiling math check failed".into());
    }
    if prepaid_seconds_for_pesos(10, 360) != 3600 {
        return Err("Prepaid conversion check failed".into());
    }
    let tier = classify_build(22631);
    if compute_drive_mask(&['D', 'E']) != 24 {
        return Err("NoDrives mask check failed".into());
    }
    if evaluate_key_event(VK_LWIN, false, false, false, false, false, false, true, false) != KeyDecision::Block
        || evaluate_key_event(VK_TAB, true, false, false, false, true, false, true, false) != KeyDecision::Block
        || evaluate_key_event(VK_U, true, true, true, false, true, false, true, false) != KeyDecision::TriggerAdminModal
    {
        return Err("Keyboard lockdown matrix check failed".into());
    }
    let reg = InMemoryRegBackend::new();
    let j = SecurityJournal::new();
    let snap = apply_lockdown_policies(&reg, None, RestrictionConfig::default(), tier, &j)
        .map_err(|e| e.to_string())?;
    if reg.get_value(RegRoot::Hkcu, lancafe::security::policies::POL_EXPLORER, "NoDrives")
        != Some(RegValue::Dword(24))
        || reg.get_value(RegRoot::Hklm, lancafe::security::policies::POL_EXPLORER, "NoViewOnDrive")
            != Some(RegValue::Dword(24))
    {
        return Err("Dual-hive NoDrives policy check failed".into());
    }
    restore_lockdown_policies(&reg, &snap, &j).map_err(|e| e.to_string())?;

    let ram_mb = current_process_ram_mb();
    println!("Client self-test RAM working set: {ram_mb} MB (budget: < 100 MB)");
    if ram_mb >= 100 {
        return Err(format!("Client RAM {ram_mb} MB exceeded 100 MB budget"));
    }
    Ok(())
}

/// Only explicit user launches (`--open-hub` or bare `LanCafeClient.exe`) should pop open the Client Hub
/// when an agent is already running. Background `--client-agent` / `--client` supervisor spawns must exit
/// silently so they NEVER force a hidden Client Hub back onto the screen!
fn should_signal_hub_on_duplicate(mode_flag: Option<&str>) -> bool {
    matches!(mode_flag, None | Some("--open-hub"))
}

fn main() {
    enable_dpi_awareness();
    cleanup_old_update_binary();
    let args: Vec<String> = std::env::args().collect();

    let mut data_dir_override: Option<PathBuf> = None;
    let mut wait_pid_arg: Option<u32> = None;
    let mut mode_flag: Option<&str> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" if i + 1 < args.len() => {
                data_dir_override = Some(PathBuf::from(&args[i + 1]));
                i += 2;
                continue;
            }
            "--wait-pid" if i + 1 < args.len() => {
                wait_pid_arg = args[i + 1].parse::<u32>().ok();
                i += 2;
                continue;
            }
            "--client" | "--client-agent" | "--client-service" | "--open-hub" | "--self-test"
            | "--help" | "--version" => {
                mode_flag = Some(args[i].as_str());
            }
            _ => {}
        }
        i += 1;
    }

    let exec_mode = LockExecutionMode::resolve(false);

    if let Some(old_pid) = wait_pid_arg {
        wait_for_pid_exit(old_pid, 5_000);
        cleanup_old_update_binary();
    }

    if matches!(mode_flag, Some("--self-test" | "--help" | "--version")) {
        attach_parent_console_if_present();
    }

    if mode_flag == Some("--version") {
        println!("LanCafeClient {APP_VERSION} (Windows 10/11 Pure Win32 GDI Client)");
        return;
    }
    if mode_flag == Some("--help") {
        println!("LanCafeClient {APP_VERSION}");
        println!("  --client-agent     Run interactive desktop Client kiosk & Client Hub (default)");
        println!("  --client-service   Run Session 0 Windows Service supervisor (LanCafeClientSvc)");
        println!("  --open-hub         Focus the running LanCafe Client Hub (used by LanCafe Games.lnk)");
        println!("  --self-test        Run headless SimulatedHeadless verification & RAM check");
        println!("  --data-dir <path>  Override canonical data directory");
        return;
    }
    if mode_flag == Some("--self-test") {
        if let Err(e) = run_client_self_test() {
            eprintln!("CLIENT SELF-TEST FAILED: {e}");
            std::process::exit(1);
        }
        println!("CLIENT SELF-TEST PASSED");
        return;
    }
    if mode_flag == Some("--client-service") {
        let _ = service::run_windows_service();
        return;
    }

    let paths = match DataPaths::resolve_for_mode(data_dir_override.as_deref(), exec_mode, false) {
        Ok(p) => p,
        Err(e) => {
            report_fatal_startup_error(None, exec_mode, "LanCafe Client Startup Error", &e.to_string());
            std::process::exit(1);
        }
    };

    if mode_flag == Some("--open-hub") {
        if !exec_mode.is_live() {
            let _ = signal_open_client_hub(exec_mode);
            return;
        }
        if signal_open_client_hub(exec_mode) {
            return;
        }
    }

    // Strict single-instance guard:
    // - Explicit user launches (`LanCafe Games.lnk --open-hub` / bare exe) focus existing Client Hub.
    // - Background `--client-agent` / `--client` launches exit silently without hijacking a hidden Hub!
    let guard = match acquire_client_single_instance(exec_mode, Some(&paths.client_pid_file())) {
        Some(g) => g,
        None => {
            if should_signal_hub_on_duplicate(mode_flag) {
                let _ = signal_open_client_hub(exec_mode);
            }
            return;
        }
    };
    store_active_client_guard(guard);

    let mut cfg = paths.load_config();
    cfg.role = AppRole::Client;
    if let Err(e) = ui_client::run_client_ui(cfg, paths.clone(), exec_mode) {
        report_fatal_startup_error(
            Some(&paths),
            exec_mode,
            "LanCafe Client Startup Error",
            &e.to_string(),
        );
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_client_agent_never_reopens_hidden_hub() {
        assert!(!should_signal_hub_on_duplicate(Some("--client-agent")));
        assert!(!should_signal_hub_on_duplicate(Some("--client")));
        assert!(should_signal_hub_on_duplicate(Some("--open-hub")));
        assert!(should_signal_hub_on_duplicate(None));
    }
}
