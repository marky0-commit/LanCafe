#![cfg_attr(not(test), windows_subsystem = "windows")]

use lancafe::config::{
    detect_existing_installation, report_fatal_startup_error, DataPaths, APP_VERSION,
    CLIENT_EXE_NAME, SERVER_EXE_NAME,
};
use lancafe::security::LockExecutionMode;
use lancafe::service::installer::{
    perform_windows_install, run_uninstall, InstallSpec, UninstallDataChoice,
};
use lancafe::service::payload::{extract_client_binary, extract_server_binary, has_embedded_payloads};
use lancafe::ui_server;
use lancafe::ui_server::setup_wizard::WizardOutcome;
use std::path::{Path, PathBuf};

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

fn launch_installed_app(
    install_dir: &Path,
    exe_name: &str,
    arg: Option<&str>,
    exec_mode: LockExecutionMode,
) {
    if !exec_mode.is_live() {
        return;
    }
    let target_exe = install_dir.join(exe_name);
    if !target_exe.is_file() {
        report_fatal_startup_error(
            Some(&DataPaths::from_root(install_dir.join("data"))),
            exec_mode,
            "LanCafe Setup Launch Error",
            &format!("Installed executable not found at:\n{}", target_exe.display()),
        );
        return;
    }
    let mut cmd = std::process::Command::new(&target_exe);
    if let Some(a) = arg {
        cmd.arg(a);
    }
    cmd.current_dir(install_dir);
    if let Err(e) = cmd.spawn() {
        report_fatal_startup_error(
            Some(&DataPaths::from_root(install_dir.join("data"))),
            exec_mode,
            "LanCafe Setup Launch Error",
            &format!("Failed to launch {}:\n{e}", target_exe.display()),
        );
    }
}

fn run_setup_self_test() -> Result<(), String> {
    if !has_embedded_payloads() {
        return Err("LanCafe-Setup.exe is missing embedded Server/Client payloads".into());
    }
    let scratch = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(".setup_selftest_tmp")))
        .unwrap_or_else(|| PathBuf::from(".setup_selftest_tmp"));
    let _ = std::fs::remove_dir_all(&scratch);
    let res = (|| -> Result<(), String> {
        let srv = scratch.join(SERVER_EXE_NAME);
        let cli = scratch.join(CLIENT_EXE_NAME);
        extract_server_binary(&srv).map_err(|e| e.to_string())?;
        extract_client_binary(&cli).map_err(|e| e.to_string())?;
        let srv_len = std::fs::metadata(&srv).map_err(|e| e.to_string())?.len();
        let cli_len = std::fs::metadata(&cli).map_err(|e| e.to_string())?.len();
        println!(
            "Setup payload extraction OK: {SERVER_EXE_NAME}={srv_len} bytes, {CLIENT_EXE_NAME}={cli_len} bytes"
        );
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&scratch);
    res
}

fn main() {
    enable_dpi_awareness();
    let args: Vec<String> = std::env::args().collect();

    let mut data_dir_override: Option<PathBuf> = None;
    let mut apply_install_spec: Option<PathBuf> = None;
    let mut admin_pass_arg: Option<String> = None;
    let mut uninstall_choice: Option<UninstallDataChoice> = None;
    let mut mode_flag: Option<&str> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" if i + 1 < args.len() => {
                data_dir_override = Some(PathBuf::from(&args[i + 1]));
                i += 2;
                continue;
            }
            "--apply-install" if i + 1 < args.len() => {
                apply_install_spec = Some(PathBuf::from(&args[i + 1]));
                i += 2;
                continue;
            }
            "--admin-pass" if i + 1 < args.len() => {
                admin_pass_arg = Some(args[i + 1].clone());
                i += 2;
                continue;
            }
            "--uninstall-keep-data" => {
                mode_flag = Some("--uninstall");
                uninstall_choice = Some(UninstallDataChoice::KeepData);
            }
            "--uninstall-purge-all" => {
                mode_flag = Some("--uninstall");
                uninstall_choice = Some(UninstallDataChoice::DeleteEverything);
            }
            "--setup" | "--uninstall" | "--self-test" | "--help" | "--version" => {
                mode_flag = Some(args[i].as_str());
            }
            _ => {}
        }
        i += 1;
    }

    let exec_mode = LockExecutionMode::resolve(false);

    if let Some(spec_path) = apply_install_spec {
        let res = (|| -> Result<(), String> {
            let txt = std::fs::read_to_string(&spec_path).map_err(|e| e.to_string())?;
            let spec: InstallSpec = serde_json::from_str(&txt).map_err(|e| e.to_string())?;
            let _ = perform_windows_install(exec_mode, &spec).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(&spec_path);
            Ok(())
        })();
        if let Err(e) = res {
            report_fatal_startup_error(None, exec_mode, "LanCafe Setup Error", &e);
            std::process::exit(1);
        }
        return;
    }

    if matches!(mode_flag, Some("--self-test" | "--help" | "--version" | "--uninstall")) {
        attach_parent_console_if_present();
    }

    if mode_flag == Some("--version") {
        println!(
            "LanCafe-Setup {APP_VERSION} (Self-Extracting Windows Installer; embedded_payloads={})",
            has_embedded_payloads()
        );
        return;
    }
    if mode_flag == Some("--help") {
        println!("LanCafe-Setup {APP_VERSION}");
        println!("  (default)               Open Installer / Updater / Repair / Reconfigure Wizard");
        println!("  --uninstall             Protected Uninstall Dialog (Maintenance Mode / Admin password)");
        println!("  --uninstall-keep-data   Non-interactive uninstall preserving data\\");
        println!("  --uninstall-purge-all   Non-interactive uninstall removing 100% of files & data");
        println!("  --self-test             Verify embedded Server & Client GZIP PE payloads");
        return;
    }
    if mode_flag == Some("--self-test") {
        if let Err(e) = run_setup_self_test() {
            eprintln!("SETUP SELF-TEST FAILED: {e}");
            std::process::exit(1);
        }
        println!("SETUP SELF-TEST PASSED");
        return;
    }

    let existing = detect_existing_installation(exec_mode);

    if mode_flag == Some("--uninstall") {
        let paths = if let Some(ref ov) = data_dir_override {
            DataPaths::from_root(ov.clone())
        } else if let Some(ref ex) = existing {
            DataPaths::from_root(ex.install_dir.join("data"))
        } else {
            match DataPaths::resolve_for_mode(None, exec_mode, false) {
                Ok(p) => p,
                Err(e) => {
                    report_fatal_startup_error(None, exec_mode, "LanCafe Uninstall Error", &e.to_string());
                    std::process::exit(1);
                }
            }
        };
        let cfg = paths.load_config();
        if let Some(choice) = uninstall_choice {
            match run_uninstall(exec_mode, &paths, &cfg, choice, admin_pass_arg.as_deref()) {
                Ok(msg) => println!("{msg}"),
                Err(e) => {
                    eprintln!("Uninstall failed: {e}");
                    std::process::exit(1);
                }
            }
        } else if exec_mode.is_live() {
            if let Err(e) = ui_server::run_uninstall_dialog(paths.clone(), cfg, exec_mode) {
                report_fatal_startup_error(Some(&paths), exec_mode, "LanCafe Uninstall Error", &e);
            }
        } else {
            match run_uninstall(
                exec_mode,
                &paths,
                &cfg,
                UninstallDataChoice::KeepData,
                admin_pass_arg.as_deref(),
            ) {
                Ok(msg) => println!("{msg}"),
                Err(e) => {
                    eprintln!("Uninstall failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        return;
    }

    // Default behavior of LanCafe-Setup.exe: ALWAYS open the Installer / Update / Repair Wizard!
    let wizard_paths = if let Some(ref ov) = data_dir_override {
        DataPaths::from_root(ov.clone())
    } else if let Some(ref ex) = existing {
        DataPaths::from_root(ex.install_dir.join("data"))
    } else {
        DataPaths::from_root(PathBuf::from(lancafe::config::DEFAULT_INSTALL_DIR).join("data"))
    };

    match ui_server::run_setup_wizard(wizard_paths, exec_mode, existing) {
        Ok(WizardOutcome::LaunchServer(install_dir)) => {
            launch_installed_app(&install_dir, SERVER_EXE_NAME, None, exec_mode);
        }
        Ok(WizardOutcome::LaunchClient(install_dir)) => {
            launch_installed_app(&install_dir, CLIENT_EXE_NAME, Some("--client-agent"), exec_mode);
        }
        Ok(WizardOutcome::Rebooting) => {}
        Ok(WizardOutcome::OpenUninstall(install_dir)) => {
            let target_paths = DataPaths::from_root(install_dir.join("data"));
            let c = target_paths.load_config();
            if let Err(e) = ui_server::run_uninstall_dialog(target_paths.clone(), c, exec_mode) {
                report_fatal_startup_error(Some(&target_paths), exec_mode, "LanCafe Uninstall Error", &e);
            }
        }
        Ok(WizardOutcome::Running) => {}
        Err(e) => {
            report_fatal_startup_error(None, exec_mode, "LanCafe Setup Error", &e);
            std::process::exit(1);
        }
    }
}
