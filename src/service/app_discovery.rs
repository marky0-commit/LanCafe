use crate::net::protocol::AppCatalogEntry;
use crate::security::LockExecutionMode;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Scans standard Windows game & productivity/Office install locations without touching game files.
/// Safe & fast: runs on a background thread on Client startup and on-demand Refresh.
/// In `SimulatedHeadless`, returns empty unless tested via helper parsers.
pub fn scan_local_installed_apps(exec_mode: LockExecutionMode) -> Vec<AppCatalogEntry> {
    if !exec_mode.is_live() {
        return Vec::new();
    }
    let mut found: Vec<AppCatalogEntry> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut push_unique = |name: &str, category: &str, exe_path: &str, args: &str| {
        let clean = name.trim();
        if clean.is_empty() || exe_path.trim().is_empty() {
            return;
        }
        let key = clean.to_ascii_lowercase();
        if seen.insert(key) {
            let next_id = -((found.len() as i64) + 1);
            found.push(AppCatalogEntry {
                id: next_id,
                name: clean.to_string(),
                category: category.to_string(),
                exe_path: exe_path.to_string(),
                args: args.to_string(),
                sort_order: 100 + found.len() as i64,
                enabled: true,
            });
        }
    };

    // 1. Roblox (checks current user + all C:\Users\*\AppData\Local\Roblox + Program Files)
    if let Some(roblox_exe) = find_roblox_executable() {
        push_unique("Roblox", "Game", &roblox_exe.to_string_lossy(), "");
    }

    // 2. Steam games (libraryfolders.vdf + appmanifest_*.acf across all Steam libraries)
    for (name, exe, args) in scan_steam_games() {
        push_unique(&name, "Game", &exe, &args);
    }

    // 3. Riot Games (Valorant, League of Legends)
    for (name, exe, args) in scan_riot_games() {
        push_unique(&name, "Game", &exe, &args);
    }

    // 4. Epic Games manifests
    for (name, exe, args) in scan_epic_games() {
        push_unique(&name, "Game", &exe, &args);
    }

    // 5. Microsoft Office, LibreOffice, WPS Office, Browsers & Common Tools via App Paths + known dirs
    for (name, cat, exe) in scan_office_browsers_and_tools() {
        push_unique(&name, &cat, &exe, "");
    }

    // 6. Common standalone launchers & popular cafe games via Uninstall Registry
    for (name, cat, exe) in scan_uninstall_registry_games() {
        push_unique(&name, &cat, &exe, "");
    }

    found
}

/// Merges Server-managed `app_catalog` entries with locally auto-detected apps.
/// - Server entries appear first (preserving admin order & custom paths).
/// - Any Server entry with `enabled == false` hides a matching auto-detected app by name.
/// - Auto-detected apps not already present are appended cleanly without duplicates.
pub fn merge_server_and_detected_apps(
    server_catalog: &[AppCatalogEntry],
    detected: &[AppCatalogEntry],
) -> Vec<AppCatalogEntry> {
    let mut out: Vec<AppCatalogEntry> = Vec::new();
    let mut claimed_names: HashSet<String> = HashSet::new();

    for entry in server_catalog {
        let key = entry.name.trim().to_ascii_lowercase();
        if !key.is_empty() {
            claimed_names.insert(key);
        }
        if entry.enabled {
            out.push(entry.clone());
        }
    }

    for entry in detected {
        let key = entry.name.trim().to_ascii_lowercase();
        if !key.is_empty() && claimed_names.insert(key) {
            out.push(entry.clone());
        }
    }

    out
}

fn find_roblox_executable() -> Option<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("Roblox").join("Versions"));
    }
    if let Ok(entries) = fs::read_dir(r"C:\Users") {
        for e in entries.flatten() {
            let p = e.path().join("AppData").join("Local").join("Roblox").join("Versions");
            if p.is_dir() {
                roots.push(p);
            }
        }
    }
    roots.push(PathBuf::from(r"C:\Program Files (x86)\Roblox\Versions"));
    roots.push(PathBuf::from(r"C:\Program Files\Roblox\Versions"));

    for versions_dir in roots {
        if let Ok(entries) = fs::read_dir(&versions_dir) {
            for e in entries.flatten() {
                let candidate = e.path().join("RobloxPlayerBeta.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// Parses Steam `libraryfolders.vdf` text and returns all library root paths.
pub fn parse_steam_library_folders(vdf: &str) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for line in vdf.lines() {
        let t = line.trim();
        let parts: Vec<&str> = t.split('"').collect();
        // Format: "path"    "D:\\SteamLibrary"
        if parts.len() >= 4 && parts[1].eq_ignore_ascii_case("path") {
            let raw = parts[3].replace("\\\\", "\\");
            if !raw.is_empty() {
                dirs.push(PathBuf::from(raw));
            }
        }
    }
    dirs
}

/// Parses a Steam `appmanifest_*.acf` file to extract `(appid, name)`.
pub fn parse_steam_app_manifest(acf: &str) -> Option<(String, String)> {
    let mut appid = String::new();
    let mut name = String::new();
    for line in acf.lines() {
        let parts: Vec<&str> = line.trim().split('"').collect();
        if parts.len() >= 4 {
            if parts[1].eq_ignore_ascii_case("appid") {
                appid = parts[3].trim().to_string();
            } else if parts[1].eq_ignore_ascii_case("name") {
                name = parts[3].trim().to_string();
            }
        }
    }
    if appid.is_empty() || name.is_empty() {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    if lower.contains("redistributable") || lower.contains("proton") || lower.contains("steam linux") {
        return None;
    }
    Some((appid, name))
}

fn find_steam_install_dir() -> Option<PathBuf> {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::RegKey;
    for sub in [r"SOFTWARE\WOW6432Node\Valve\Steam", r"SOFTWARE\Valve\Steam"] {
        if let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(sub, KEY_READ) {
            if let Ok(p) = k.get_value::<String, _>("InstallPath") {
                let pb = PathBuf::from(p.trim());
                if pb.join("steam.exe").is_file() {
                    return Some(pb);
                }
            }
        }
    }
    for fallback in [r"C:\Program Files (x86)\Steam", r"D:\Steam", r"E:\Steam"] {
        let pb = PathBuf::from(fallback);
        if pb.join("steam.exe").is_file() {
            return Some(pb);
        }
    }
    None
}

fn scan_steam_games() -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let Some(steam_dir) = find_steam_install_dir() else {
        return out;
    };
    let steam_exe = steam_dir.join("steam.exe").to_string_lossy().into_owned();
    let mut libs = vec![steam_dir.clone()];
    let vdf_path = steam_dir.join("steamapps").join("libraryfolders.vdf");
    if let Ok(txt) = fs::read_to_string(&vdf_path) {
        for p in parse_steam_library_folders(&txt) {
            if !libs.iter().any(|x| x.eq_ignore_ascii_case_path(&p)) {
                libs.push(p);
            }
        }
    }
    for lib in libs {
        let apps_dir = lib.join("steamapps");
        let Ok(entries) = fs::read_dir(&apps_dir) else {
            continue;
        };
        for e in entries.flatten() {
            let fname = e.file_name().to_string_lossy().to_ascii_lowercase();
            if fname.starts_with("appmanifest_") && fname.ends_with(".acf") {
                if let Ok(acf) = fs::read_to_string(e.path()) {
                    if let Some((appid, name)) = parse_steam_app_manifest(&acf) {
                        out.push((name, steam_exe.clone(), format!("-applaunch {appid}")));
                    }
                }
            }
        }
    }
    out
}

trait PathEqIgnoreCase {
    fn eq_ignore_ascii_case_path(&self, other: &Path) -> bool;
}
impl PathEqIgnoreCase for PathBuf {
    fn eq_ignore_ascii_case_path(&self, other: &Path) -> bool {
        self.to_string_lossy()
            .eq_ignore_ascii_case(&other.to_string_lossy())
    }
}

fn scan_riot_games() -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let riot_json = Path::new(r"C:\ProgramData\Riot Games\RiotClientInstalls.json");
    let mut client_exe: Option<PathBuf> = None;
    if let Ok(txt) = fs::read_to_string(riot_json) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
            for k in ["rc_live", "rc_default", "rc_beta"] {
                if let Some(s) = val.get(k).and_then(|v| v.as_str()) {
                    let p = PathBuf::from(s);
                    if p.is_file() {
                        client_exe = Some(p);
                        break;
                    }
                }
            }
        }
    }
    if client_exe.is_none() {
        for p in [
            r"C:\Riot Games\Riot Client\RiotClientServices.exe",
            r"D:\Riot Games\Riot Client\RiotClientServices.exe",
        ] {
            let pb = PathBuf::from(p);
            if pb.is_file() {
                client_exe = Some(pb);
                break;
            }
        }
    }
    let Some(rc_exe) = client_exe else {
        return out;
    };
    let rc_str = rc_exe.to_string_lossy().into_owned();

    // Detect installed Riot titles across C:/D:/E:
    let mut has_val = false;
    let mut has_lol = false;
    for drive in ['C', 'D', 'E', 'F'] {
        if PathBuf::from(format!(r"{drive}:\Riot Games\VALORANT")).is_dir() {
            has_val = true;
        }
        if PathBuf::from(format!(r"{drive}:\Riot Games\League of Legends")).is_dir() {
            has_lol = true;
        }
    }
    if has_val {
        out.push((
            "VALORANT".into(),
            rc_str.clone(),
            "--launch-product=valorant --launch-patchline=live".into(),
        ));
    }
    if has_lol {
        out.push((
            "League of Legends".into(),
            rc_str,
            "--launch-product=league_of_legends --launch-patchline=live".into(),
        ));
    }
    out
}

fn scan_epic_games() -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let dir = Path::new(r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests");
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for e in entries.flatten() {
        if e.path()
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case("item"))
            .unwrap_or(false)
        {
            if let Ok(txt) = fs::read_to_string(e.path()) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
                    let name = val.get("DisplayName").and_then(|v| v.as_str()).unwrap_or("").trim();
                    let loc = val.get("InstallLocation").and_then(|v| v.as_str()).unwrap_or("").trim();
                    let launch = val.get("LaunchExecutable").and_then(|v| v.as_str()).unwrap_or("").trim();
                    if !name.is_empty() && !loc.is_empty() && !launch.is_empty() {
                        let exe = PathBuf::from(loc).join(launch);
                        if exe.is_file() {
                            out.push((name.to_string(), exe.to_string_lossy().into_owned(), String::new()));
                        }
                    }
                }
            }
        }
    }
    out
}

fn lookup_app_path_exe(exe_name: &str) -> Option<PathBuf> {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::RegKey;
    for base in [
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths",
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths",
    ] {
        let sub = format!(r"{base}\{exe_name}");
        if let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(&sub, KEY_READ) {
            if let Ok(val) = k.get_value::<String, _>("") {
                let cleaned = val.trim().trim_matches('"');
                let pb = PathBuf::from(cleaned);
                if pb.is_file() {
                    return Some(pb);
                }
            }
        }
    }
    None
}

fn scan_office_browsers_and_tools() -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let app_path_specs: &[(&str, &str, &str)] = &[
        // Microsoft Office
        ("WINWORD.EXE", "Microsoft Word", "Office"),
        ("EXCEL.EXE", "Microsoft Excel", "Office"),
        ("POWERPNT.EXE", "Microsoft PowerPoint", "Office"),
        ("MSPUB.EXE", "Microsoft Publisher", "Office"),
        ("MSACCESS.EXE", "Microsoft Access", "Office"),
        // LibreOffice / WPS
        ("swriter.exe", "LibreOffice Writer", "Office"),
        ("scalc.exe", "LibreOffice Calc", "Office"),
        ("simpress.exe", "LibreOffice Impress", "Office"),
        // Browsers
        ("chrome.exe", "Google Chrome", "Browser"),
        ("msedge.exe", "Microsoft Edge", "Browser"),
        ("firefox.exe", "Mozilla Firefox", "Browser"),
        ("brave.exe", "Brave Browser", "Browser"),
        ("opera.exe", "Opera Browser", "Browser"),
        // Creative & Media Tools
        ("Photoshop.exe", "Adobe Photoshop", "Tool"),
        ("vlc.exe", "VLC Media Player", "Tool"),
    ];

    for (exe_key, label, cat) in app_path_specs {
        if let Some(p) = lookup_app_path_exe(exe_key) {
            out.push((label.to_string(), cat.to_string(), p.to_string_lossy().into_owned()));
        }
    }

    // Fallback well-known install directories for LibreOffice / WPS / OBS / Minecraft / Battle.net
    let direct_candidates: &[(&str, &str, &[&str])] = &[
        (
            "LibreOffice Writer",
            "Office",
            &[
                r"C:\Program Files\LibreOffice\program\swriter.exe",
                r"C:\Program Files (x86)\LibreOffice\program\swriter.exe",
            ],
        ),
        (
            "LibreOffice Calc",
            "Office",
            &[
                r"C:\Program Files\LibreOffice\program\scalc.exe",
                r"C:\Program Files (x86)\LibreOffice\program\scalc.exe",
            ],
        ),
        (
            "OBS Studio",
            "Tool",
            &[r"C:\Program Files\obs-studio\bin\64bit\obs64.exe"],
        ),
        (
            "Battle.net",
            "Game",
            &[
                r"C:\Program Files (x86)\Battle.net\Battle.net Launcher.exe",
                r"D:\Battle.net\Battle.net Launcher.exe",
            ],
        ),
        (
            "Minecraft Launcher",
            "Game",
            &[
                r"C:\Program Files (x86)\Minecraft Launcher\MinecraftLauncher.exe",
                r"C:\XboxGames\Minecraft Launcher\Content\Minecraft.exe",
            ],
        ),
    ];

    for (label, cat, paths) in direct_candidates {
        for p in *paths {
            let pb = Path::new(p);
            if pb.is_file() {
                out.push((label.to_string(), cat.to_string(), p.to_string()));
                break;
            }
        }
    }

    out
}

fn scan_uninstall_registry_games() -> Vec<(String, String, String)> {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::RegKey;

    let mut out = Vec::new();
    let known_game_keywords = [
        "crossfire",
        "genshin",
        "honkai",
        "wuthering",
        "dota",
        "counter-strike",
        "gta",
        "grand theft auto",
        "minecraft",
        "fortnite",
        "apex legends",
        "pubg",
        "call of duty",
        "overwatch",
        "diablo",
        "warcraft",
        "starcraft",
        "point blank",
        "special force",
        "ragnarok",
        "ran online",
        "mu online",
        "cabals",
        "audition",
        "left 4 dead",
        "terraria",
        "stardew",
    ];
    let skip_words = [
        "uninstall",
        "redistributable",
        "runtime",
        "driver",
        "sdk",
        "update",
        "lancafe",
        "helper",
        "crash",
        "anti-cheat",
        "vanguard",
    ];

    for root_path in [
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    ] {
        let Ok(uninst) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(root_path, KEY_READ) else {
            continue;
        };
        for sub_name in uninst.enum_keys().flatten() {
            let Ok(sub) = uninst.open_subkey_with_flags(&sub_name, KEY_READ) else {
                continue;
            };
            let Ok(display_name) = sub.get_value::<String, _>("DisplayName") else {
                continue;
            };
            let lower = display_name.to_ascii_lowercase();
            if skip_words.iter().any(|w| lower.contains(w)) {
                continue;
            }
            if !known_game_keywords.iter().any(|kw| lower.contains(kw)) {
                continue;
            }
            if let Ok(icon_str) = sub.get_value::<String, _>("DisplayIcon") {
                let raw = icon_str.split(',').next().unwrap_or("").trim().trim_matches('"');
                let pb = Path::new(raw);
                if raw.to_ascii_lowercase().ends_with(".exe")
                    && !raw.to_ascii_lowercase().contains("unins")
                    && pb.is_file()
                {
                    out.push((display_name.trim().to_string(), "Game".into(), raw.to_string()));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_vdf_and_manifest_parsing_and_catalog_merge() {
        let vdf = r#"
"libraryfolders"
{
    "0"
    {
        "path"      "C:\\Program Files (x86)\\Steam"
    }
    "1"
    {
        "path"      "D:\\SteamLibrary"
    }
}
"#;
        let libs = parse_steam_library_folders(vdf);
        assert_eq!(libs.len(), 2);
        assert_eq!(libs[1], PathBuf::from(r"D:\SteamLibrary"));

        let acf = r#"
"AppState"
{
    "appid"     "730"
    "name"      "Counter-Strike 2"
}
"#;
        assert_eq!(
            parse_steam_app_manifest(acf),
            Some(("730".into(), "Counter-Strike 2".into()))
        );

        let redist = r#"
"AppState"
{
    "appid"     "228980"
    "name"      "Steamworks Common Redistributables"
}
"#;
        assert_eq!(parse_steam_app_manifest(redist), None);

        // Merge rules: Server enabled comes first; Server disabled hides matching detected app!
        let server_cat = vec![
            AppCatalogEntry {
                id: 1,
                name: "Microsoft Word".into(),
                category: "Office".into(),
                exe_path: r"C:\Office\WINWORD.EXE".into(),
                args: String::new(),
                sort_order: 1,
                enabled: true,
            },
            AppCatalogEntry {
                id: 2,
                name: "HiddenGame".into(),
                category: "Game".into(),
                exe_path: String::new(),
                args: String::new(),
                sort_order: 2,
                enabled: false,
            },
        ];
        let detected = vec![
            AppCatalogEntry {
                id: -1,
                name: "microsoft word".into(),
                category: "Office".into(),
                exe_path: r"C:\Auto\WINWORD.EXE".into(),
                args: String::new(),
                sort_order: 100,
                enabled: true,
            },
            AppCatalogEntry {
                id: -2,
                name: "Roblox".into(),
                category: "Game".into(),
                exe_path: r"C:\Roblox\RobloxPlayerBeta.exe".into(),
                args: String::new(),
                sort_order: 101,
                enabled: true,
            },
            AppCatalogEntry {
                id: -3,
                name: "HiddenGame".into(),
                category: "Game".into(),
                exe_path: r"D:\Games\hidden.exe".into(),
                args: String::new(),
                sort_order: 102,
                enabled: true,
            },
        ];
        let merged = merge_server_and_detected_apps(&server_cat, &detected);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].name, "Microsoft Word");
        assert_eq!(merged[0].exe_path, r"C:\Office\WINWORD.EXE");
        assert_eq!(merged[1].name, "Roblox");
    }
}
