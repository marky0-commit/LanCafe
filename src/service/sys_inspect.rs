use crate::net::protocol::{ClientSystemSpecs, DriveHealthInfo, RemoteProcessInfo};
use crate::security::os_detect::{detect_windows_version, os_tier_label};
use crate::security::LockExecutionMode;
use std::collections::HashMap;
use winreg::enums::HKEY_LOCAL_MACHINE;
use winreg::RegKey;

/// Critical Windows kernel/session processes that remote Task Manager strictly refuses to terminate
/// so a cashier can never BSOD or break a Client session by mistake.
const CRITICAL_PROTECTED_EXES: &[&str] = &[
    "system",
    "idle",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "winlogon.exe",
    "svchost.exe",
    "dwm.exe",
    "explorer.exe",
    "lancafeclient.exe",
    "lancafeserver.exe",
    "lancafe.exe",
];

pub fn is_protected_system_exe(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    CRITICAL_PROTECTED_EXES.contains(&lower.as_str())
}

/// Collects live running processes on the Client PC (strictly on-demand, zero idle overhead).
pub fn collect_running_processes(exec_mode: LockExecutionMode) -> Vec<RemoteProcessInfo> {
    if !exec_mode.is_live() {
        return vec![
            RemoteProcessInfo {
                pid: 4120,
                name: "VALORANT-Win64-Shipping.exe".into(),
                window_title: "VALORANT".into(),
                ram_mb: 2150,
                is_user_app: true,
            },
            RemoteProcessInfo {
                pid: 5280,
                name: "firefox.exe".into(),
                window_title: "YouTube — Mozilla Firefox".into(),
                ram_mb: 640,
                is_user_app: true,
            },
            RemoteProcessInfo {
                pid: 6104,
                name: "steamwebhelper.exe".into(),
                window_title: String::new(),
                ram_mb: 180,
                is_user_app: false,
            },
        ];
    }

    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };
        use windows_sys::Win32::System::ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
            IsWindowVisible,
        };

        // 1. Collect visible top-level window titles keyed by PID
        let mut win_titles: HashMap<u32, String> = HashMap::new();
        unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return 1;
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 {
                return 1;
            }
            let mut buf = vec![0u16; (len as usize) + 2];
            let got = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if got > 0 {
                let title = String::from_utf16_lossy(&buf[..got as usize]).trim().to_string();
                if !title.is_empty() && title != "Program Manager" {
                    let map = &mut *(lparam as *mut HashMap<u32, String>);
                    map.entry(pid).or_insert(title);
                }
            }
            1
        }
        let _ = EnumWindows(Some(enum_cb), &mut win_titles as *mut _ as LPARAM);

        // 2. Enumerate running processes + working set RAM
        let self_pid = GetCurrentProcessId();
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                let pid = pe.th32ProcessID;
                if pid > 4 && pid != self_pid {
                    let end = pe
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(pe.szExeFile.len());
                    let name = String::from_utf16_lossy(&pe.szExeFile[..end]);
                    let mut ram_mb = 0u32;
                    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
                    if !h.is_null() {
                        let mut pmc: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
                        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                        if K32GetProcessMemoryInfo(h, &mut pmc, pmc.cb) != 0 {
                            ram_mb = (pmc.WorkingSetSize / (1024 * 1024)) as u32;
                        }
                        let _ = CloseHandle(h);
                    }
                    let title = win_titles.remove(&pid).unwrap_or_default();
                    let is_user_app = !title.is_empty() && !is_protected_system_exe(&name);
                    out.push(RemoteProcessInfo {
                        pid,
                        name,
                        window_title: title,
                        ram_mb,
                        is_user_app,
                    });
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);

        // Sort user apps first, then by RAM descending
        out.sort_by(|a, b| {
            b.is_user_app
                .cmp(&a.is_user_app)
                .then_with(|| b.ram_mb.cmp(&a.ram_mb))
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
        });
        out.truncate(160);
        out
    }
}

/// Safely closes (`force == false`) or terminates (`force == true`) a process by PID.
/// Refuses to terminate itself or critical Windows system processes.
pub fn kill_process_by_pid(
    exec_mode: LockExecutionMode,
    pid: u32,
    force: bool,
) -> Result<String, String> {
    if pid <= 4 {
        return Err("Refused: cannot terminate Windows kernel process.".into());
    }
    if !exec_mode.is_live() {
        return Ok(format!(
            "Simulated {} PID {pid}",
            if force { "force-kill" } else { "close" }
        ));
    }

    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcessId, OpenProcess, TerminateProcess, PROCESS_TERMINATE,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
        };

        if pid == GetCurrentProcessId() {
            return Err("Refused: cannot terminate LanCafeClient.exe.".into());
        }

        // Lookup process name to enforce critical-system guard
        let mut proc_name = String::new();
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap != windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            let mut pe: PROCESSENTRY32W = std::mem::zeroed();
            pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut pe) != 0 {
                loop {
                    if pe.th32ProcessID == pid {
                        let end = pe
                            .szExeFile
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(pe.szExeFile.len());
                        proc_name = String::from_utf16_lossy(&pe.szExeFile[..end]);
                        break;
                    }
                    if Process32NextW(snap, &mut pe) == 0 {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
        if proc_name.is_empty() {
            return Err(format!("Process PID {pid} is no longer running."));
        }
        if is_protected_system_exe(&proc_name) {
            return Err(format!("Refused: '{proc_name}' is a protected Windows/LanCafe process."));
        }

        if !force {
            struct CloseTarget {
                pid: u32,
                sent: u32,
            }
            let mut target = CloseTarget { pid, sent: 0 };
            unsafe extern "system" fn close_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
                let t = &mut *(lparam as *mut CloseTarget);
                let mut wpid: u32 = 0;
                GetWindowThreadProcessId(hwnd, &mut wpid);
                if wpid == t.pid {
                    let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    t.sent += 1;
                }
                1
            }
            let _ = EnumWindows(Some(close_cb), &mut target as *mut _ as LPARAM);
            if target.sent > 0 {
                return Ok(format!("Sent graceful close to {proc_name} (PID {pid})"));
            }
            // No GUI window -> fall through to TerminateProcess
        }

        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return Err(format!("Access denied terminating {proc_name} (PID {pid})."));
        }
        let ok = TerminateProcess(h, 1) != 0;
        let _ = CloseHandle(h);
        if ok {
            Ok(format!("Terminated {proc_name} (PID {pid})"))
        } else {
            Err(format!("Failed to terminate {proc_name} (PID {pid})."))
        }
    }
}

/// Collects hardware specs, OS version, display mode, uptime, and fixed-drive storage health.
/// Uses pure Win32 + Registry reads (instant, ~0ms CPU, zero WMI/PowerShell overhead).
pub fn collect_system_specs(exec_mode: LockExecutionMode) -> ClientSystemSpecs {
    if !exec_mode.is_live() {
        return ClientSystemSpecs {
            cpu_name: "Intel(R) Core(TM) i5-12400F".into(),
            cpu_cores: 12,
            gpu_name: "NVIDIA GeForce RTX 3060".into(),
            gpu_vram_mb: 12288,
            ram_total_mb: 16384,
            ram_used_mb: 6144,
            motherboard: "ASUS PRIME B660M-A".into(),
            os_label: "Windows 11 (Build 22631)".into(),
            display_mode: "1920x1080 @ 144Hz".into(),
            uptime_seconds: 14_400,
            drives: vec![
                DriveHealthInfo {
                    letter: "C:".into(),
                    label: "System".into(),
                    total_gb: 238,
                    free_gb: 96,
                },
                DriveHealthInfo {
                    letter: "D:".into(),
                    label: "Games".into(),
                    total_gb: 931,
                    free_gb: 110,
                },
            ],
        };
    }

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let cpu_name = hklm
        .open_subkey(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0")
        .ok()
        .and_then(|k| k.get_value::<String, _>("ProcessorNameString").ok())
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown CPU".into());

    let motherboard = hklm
        .open_subkey(r"HARDWARE\DESCRIPTION\System\BIOS")
        .ok()
        .map(|k| {
            let mfg = k.get_value::<String, _>("BaseBoardManufacturer").unwrap_or_default();
            let prod = k.get_value::<String, _>("BaseBoardProduct").unwrap_or_default();
            let sys = k.get_value::<String, _>("SystemProductName").unwrap_or_default();
            let combined = format!("{} {}", mfg.trim(), prod.trim()).trim().to_string();
            if !combined.is_empty() && !combined.eq_ignore_ascii_case("to be filled by o.e.m.") {
                combined
            } else if !sys.trim().is_empty() {
                sys.trim().to_string()
            } else {
                "Standard PC".into()
            }
        })
        .unwrap_or_else(|| "Standard PC".into());

    let (cpu_cores, ram_total_mb, ram_used_mb, uptime_seconds) = unsafe {
        use windows_sys::Win32::System::SystemInformation::{
            GetSystemInfo, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
        };
        let mut si: SYSTEM_INFO = std::mem::zeroed();
        GetSystemInfo(&mut si);
        let mut ms: MEMORYSTATUSEX = std::mem::zeroed();
        ms.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        let _ = GlobalMemoryStatusEx(&mut ms);
        let total = (ms.ullTotalPhys / (1024 * 1024)) as u32;
        let avail = (ms.ullAvailPhys / (1024 * 1024)) as u32;
        (si.dwNumberOfProcessors, total, total.saturating_sub(avail), GetTickCount64() / 1000)
    };

    let (gpu_name, gpu_vram_mb) = detect_primary_gpu();
    let display_mode = detect_primary_display_mode();
    let drives = detect_fixed_drives();
    let ver = detect_windows_version();
    let os_label = format!("{} (Build {})", os_tier_label(ver.build as i64), ver.build);

    ClientSystemSpecs {
        cpu_name,
        cpu_cores,
        gpu_name,
        gpu_vram_mb,
        ram_total_mb,
        ram_used_mb,
        motherboard,
        os_label,
        display_mode,
        uptime_seconds,
        drives,
    }
}

fn detect_primary_gpu() -> (String, u32) {
    let mut name = String::new();
    let mut vram_mb = 0u32;

    // 1. Primary adapter via EnumDisplayDevicesW
    unsafe {
        use windows_sys::Win32::Graphics::Gdi::{EnumDisplayDevicesW, DISPLAY_DEVICEW};
        let mut idx = 0u32;
        while idx < 8 {
            let mut dd: DISPLAY_DEVICEW = std::mem::zeroed();
            dd.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
            if EnumDisplayDevicesW(std::ptr::null(), idx, &mut dd, 0) == 0 {
                break;
            }
            let end = dd
                .DeviceString
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(dd.DeviceString.len());
            let s = String::from_utf16_lossy(&dd.DeviceString[..end]).trim().to_string();
            if !s.is_empty() && !s.to_ascii_lowercase().contains("basic display") {
                name = s;
                break;
            } else if name.is_empty() && !s.is_empty() {
                name = s;
            }
            idx += 1;
        }
    }

    // 2. Read VRAM from Display Class registry (`qwMemorySize` u64 preferred, fallback `MemorySize` u32)
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    if let Ok(cls) = hklm.open_subkey(r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}") {
        for sub_name in cls.enum_keys().flatten() {
            if let Ok(sk) = cls.open_subkey(&sub_name) {
                let desc = sk.get_value::<String, _>("DriverDesc").unwrap_or_default();
                let matches = name.is_empty()
                    || desc.eq_ignore_ascii_case(&name)
                    || desc.to_ascii_lowercase().contains(&name.to_ascii_lowercase());
                if matches {
                    if let Ok(qw) = sk.get_value::<u64, _>("HardwareInformation.qwMemorySize") {
                        vram_mb = (qw / (1024 * 1024)) as u32;
                    } else if let Ok(dw) = sk.get_value::<u32, _>("HardwareInformation.MemorySize") {
                        vram_mb = dw / (1024 * 1024);
                    }
                    if name.is_empty() && !desc.is_empty() {
                        name = desc;
                    }
                    if vram_mb > 0 {
                        break;
                    }
                }
            }
        }
    }

    if name.is_empty() {
        name = "Standard Display Adapter".into();
    }
    (name, vram_mb)
}

fn detect_primary_display_mode() -> String {
    unsafe {
        use windows_sys::Win32::Graphics::Gdi::{
            EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS,
        };
        let mut dm: DEVMODEW = std::mem::zeroed();
        dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        if EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &mut dm) != 0
            && dm.dmPelsWidth > 0
            && dm.dmPelsHeight > 0
        {
            if dm.dmDisplayFrequency > 0 {
                return format!("{}x{} @ {}Hz", dm.dmPelsWidth, dm.dmPelsHeight, dm.dmDisplayFrequency);
            }
            return format!("{}x{}", dm.dmPelsWidth, dm.dmPelsHeight);
        }
    }
    "Unknown".into()
}

fn detect_fixed_drives() -> Vec<DriveHealthInfo> {
    let mut out = Vec::new();
    unsafe {
        use windows_sys::Win32::Storage::FileSystem::{
            GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
        };
        const DRIVE_FIXED: u32 = 3;
        let mask = GetLogicalDrives();
        for bit in 0..26u32 {
            if (mask & (1u32 << bit)) == 0 {
                continue;
            }
            let ch = (b'A' + bit as u8) as char;
            let root = format!("{ch}:\\");
            let root_w: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
            if GetDriveTypeW(root_w.as_ptr()) != DRIVE_FIXED {
                continue;
            }
            let mut free_avail: u64 = 0;
            let mut total_bytes: u64 = 0;
            let mut total_free: u64 = 0;
            if GetDiskFreeSpaceExW(
                root_w.as_ptr(),
                &mut free_avail,
                &mut total_bytes,
                &mut total_free,
            ) == 0
            {
                continue;
            }
            let mut vol_buf = [0u16; 64];
            let got_vol = GetVolumeInformationW(
                root_w.as_ptr(),
                vol_buf.as_mut_ptr(),
                vol_buf.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            ) != 0;
            let label = if got_vol {
                let end = vol_buf.iter().position(|&c| c == 0).unwrap_or(vol_buf.len());
                String::from_utf16_lossy(&vol_buf[..end]).trim().to_string()
            } else {
                String::new()
            };
            const GB: u64 = 1024 * 1024 * 1024;
            out.push(DriveHealthInfo {
                letter: format!("{ch}:"),
                label,
                total_gb: (total_bytes / GB) as u32,
                free_gb: (free_avail / GB) as u32,
            });
        }
    }
    out
}

/// Hardware tamper / anti-theft baseline comparison.
/// Returns `Some(alert_summary)` if RAM dropped (>512 MB), GPU changed, or fixed drives went missing.
pub fn detect_hardware_tamper(
    baseline: &ClientSystemSpecs,
    current: &ClientSystemSpecs,
) -> Option<String> {
    let mut issues: Vec<String> = Vec::new();
    if baseline.ram_total_mb > 0 && current.ram_total_mb + 512 < baseline.ram_total_mb {
        issues.push(format!(
            "RAM dropped {} GB → {} GB",
            (baseline.ram_total_mb + 512) / 1024,
            (current.ram_total_mb + 512) / 1024
        ));
    }
    if !baseline.gpu_name.is_empty()
        && !current.gpu_name.is_empty()
        && !baseline.gpu_name.eq_ignore_ascii_case(&current.gpu_name)
    {
        issues.push(format!(
            "GPU changed '{}' → '{}'",
            baseline.gpu_name, current.gpu_name
        ));
    }
    if !baseline.drives.is_empty() && current.drives.len() < baseline.drives.len() {
        let missing: Vec<&str> = baseline
            .drives
            .iter()
            .filter(|bd| !current.drives.iter().any(|cd| cd.letter.eq_ignore_ascii_case(&bd.letter)))
            .map(|d| d.letter.as_str())
            .collect();
        if !missing.is_empty() {
            issues.push(format!("Missing drive(s): {}", missing.join(", ")));
        }
    }
    if issues.is_empty() {
        None
    } else {
        Some(issues.join(" • "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_tamper_detection_and_protected_process_guard() {
        assert!(is_protected_system_exe("csrss.exe"));
        assert!(is_protected_system_exe("LanCafeClient.exe"));
        assert!(!is_protected_system_exe("valorant.exe"));

        let base = collect_system_specs(LockExecutionMode::SimulatedHeadless);
        assert!(detect_hardware_tamper(&base, &base).is_none());

        // Missing RAM stick + missing D: game drive must fire alert!
        let mut tampered = base.clone();
        tampered.ram_total_mb = 8192;
        tampered.drives.retain(|d| d.letter == "C:");
        let alert = detect_hardware_tamper(&base, &tampered).expect("Tamper must alert");
        assert!(alert.contains("RAM dropped 16 GB → 8 GB"));
        assert!(alert.contains("Missing drive(s): D:"));
    }
}
