#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsTier {
    Windows10,
    Windows11,
}

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct WindowsVersion {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    pub tier: WindowsTier,
}

pub fn classify_build(build: u32) -> WindowsTier {
    if build >= 22000 {
        WindowsTier::Windows11
    } else {
        WindowsTier::Windows10
    }
}

/// Calls `ntdll.dll!RtlGetVersion` directly so Windows 10 & 11 builds are reported accurately.
pub fn detect_windows_version() -> WindowsVersion {
    #[repr(C)]
    struct OsVersionInfoW {
        dw_os_version_info_size: u32,
        dw_major_version: u32,
        dw_minor_version: u32,
        dw_build_number: u32,
        dw_platform_id: u32,
        sz_csd_version: [u16; 128],
    }

    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(lp_version_information: *mut OsVersionInfoW) -> i32;
    }

    unsafe {
        let mut info: OsVersionInfoW = std::mem::zeroed();
        info.dw_os_version_info_size = std::mem::size_of::<OsVersionInfoW>() as u32;
        if RtlGetVersion(&mut info) == 0 {
            WindowsVersion {
                major: info.dw_major_version,
                minor: info.dw_minor_version,
                build: info.dw_build_number,
                tier: classify_build(info.dw_build_number),
            }
        } else {
            WindowsVersion {
                major: 10,
                minor: 0,
                build: 19045,
                tier: WindowsTier::Windows10,
            }
        }
    }
}

pub fn os_tier_label(build: i64) -> &'static str {
    if build >= 22000 {
        "Win11"
    } else if build > 0 {
        "Win10"
    } else {
        "Unknown"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win10_and_win11_build_classification() {
        assert_eq!(classify_build(19045), WindowsTier::Windows10);
        assert_eq!(classify_build(21999), WindowsTier::Windows10);
        assert_eq!(classify_build(22000), WindowsTier::Windows11);
        assert_eq!(classify_build(22631), WindowsTier::Windows11);
        assert_eq!(classify_build(26100), WindowsTier::Windows11);
    }
}
