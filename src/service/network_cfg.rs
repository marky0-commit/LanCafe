use crate::error::{AppError, AppResult};
use crate::net::protocol::ClientNetworkConfig;
use crate::security::LockExecutionMode;
use std::net::Ipv4Addr;

/// Validates an IPv4 dotted-quad string strictly.
pub fn is_valid_ipv4(s: &str) -> bool {
    s.trim().parse::<Ipv4Addr>().is_ok()
}

/// Validates a Windows network adapter name against shell metacharacters.
pub fn is_valid_adapter_name(name: &str) -> bool {
    let t = name.trim();
    if t.is_empty() || t.len() > 128 {
        return false;
    }
    const FORBIDDEN: &[char] = &['&', '|', '<', '>', '^', '%', '!', '"', ';', '\r', '\n', '\0'];
    !t.chars().any(|c| FORBIDDEN.contains(&c) || c.is_control())
}

/// Validates a `ClientNetworkConfig` payload before invoking `netsh`.
pub fn validate_network_config(cfg: &ClientNetworkConfig) -> AppResult<()> {
    if !cfg.adapter_name.trim().is_empty() && !is_valid_adapter_name(&cfg.adapter_name) {
        return Err(AppError::Net("Invalid network adapter name".into()));
    }
    if !cfg.dhcp_ip {
        if !is_valid_ipv4(&cfg.ip_address) {
            return Err(AppError::Net(format!("Invalid IPv4 address: '{}'", cfg.ip_address)));
        }
        if !is_valid_ipv4(&cfg.subnet_mask) {
            return Err(AppError::Net(format!("Invalid subnet mask: '{}'", cfg.subnet_mask)));
        }
        if !cfg.gateway.trim().is_empty() && !is_valid_ipv4(&cfg.gateway) {
            return Err(AppError::Net(format!("Invalid gateway IPv4: '{}'", cfg.gateway)));
        }
    }
    if !cfg.dhcp_dns {
        if !is_valid_ipv4(&cfg.dns_primary) {
            return Err(AppError::Net(format!("Invalid primary DNS IPv4: '{}'", cfg.dns_primary)));
        }
        if !cfg.dns_secondary.trim().is_empty() && !is_valid_ipv4(&cfg.dns_secondary) {
            return Err(AppError::Net(format!(
                "Invalid secondary DNS IPv4: '{}'",
                cfg.dns_secondary
            )));
        }
    }
    Ok(())
}

/// Parses `netsh interface ipv4 show config` output into the primary active non-loopback LAN adapter.
pub fn parse_netsh_ipv4_config(output: &str) -> Option<ClientNetworkConfig> {
    let mut best: Option<ClientNetworkConfig> = None;
    let mut cur: Option<ClientNetworkConfig> = None;
    let mut reading_dns = false;

    let flush = |best: &mut Option<ClientNetworkConfig>, cand: Option<ClientNetworkConfig>| {
        if let Some(c) = cand {
            let lower = c.adapter_name.to_ascii_lowercase();
            if lower.contains("loopback") || c.ip_address.starts_with("127.") {
                return;
            }
            if !c.ip_address.is_empty() {
                if best.is_none() || (!c.gateway.is_empty() && best.as_ref().map(|b| b.gateway.is_empty()).unwrap_or(true)) {
                    *best = Some(c);
                }
            }
        }
    };

    for raw_line in output.lines() {
        let line = raw_line.trim();
        if let Some(start) = line.find('"') {
            if line.to_ascii_lowercase().starts_with("configuration for interface") {
                flush(&mut best, cur.take());
                reading_dns = false;
                let rest = &line[start + 1..];
                if let Some(end) = rest.find('"') {
                    cur = Some(ClientNetworkConfig {
                        adapter_name: rest[..end].to_string(),
                        dhcp_ip: true,
                        dhcp_dns: true,
                        ..ClientNetworkConfig::default()
                    });
                }
                continue;
            }
        }
        let Some(ref mut c) = cur else {
            continue;
        };
        if line.is_empty() {
            reading_dns = false;
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let vt = v.trim();
            reading_dns = false;
            if kl.contains("dhcp enabled") {
                c.dhcp_ip = vt.eq_ignore_ascii_case("yes");
            } else if kl.contains("ip address") {
                if let Some(ip) = extract_first_ipv4(vt) {
                    c.ip_address = ip;
                }
            } else if kl.contains("subnet prefix") {
                // Format: 192.168.1.0/24 (mask 255.255.255.0)
                if let Some(m_idx) = vt.to_ascii_lowercase().find("mask") {
                    if let Some(mask) = extract_first_ipv4(&vt[m_idx..]) {
                        c.subnet_mask = mask;
                    }
                }
            } else if kl.contains("default gateway") {
                if let Some(gw) = extract_first_ipv4(vt) {
                    c.gateway = gw;
                }
            } else if kl.contains("dns servers configured through dhcp") {
                c.dhcp_dns = true;
                reading_dns = true;
                if let Some(d) = extract_first_ipv4(vt) {
                    c.dns_primary = d;
                }
            } else if kl.contains("statically configured dns servers") {
                c.dhcp_dns = false;
                reading_dns = true;
                if let Some(d) = extract_first_ipv4(vt) {
                    c.dns_primary = d;
                }
            }
        } else if reading_dns {
            if let Some(d) = extract_first_ipv4(line) {
                if c.dns_primary.is_empty() {
                    c.dns_primary = d;
                } else if c.dns_secondary.is_empty() {
                    c.dns_secondary = d;
                }
            }
        }
    }
    flush(&mut best, cur.take());
    best
}

fn extract_first_ipv4(s: &str) -> Option<String> {
    for tok in s.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
        if tok.contains('.') && tok.parse::<Ipv4Addr>().is_ok() {
            return Some(tok.to_string());
        }
    }
    None
}

/// Reads the Client PC's current active LAN adapter IPv4 & DNS configuration.
/// In `SimulatedHeadless`, returns a safe deterministic mock configuration without touching OS state.
pub fn read_active_lan_network_config(exec_mode: LockExecutionMode) -> ClientNetworkConfig {
    if !exec_mode.is_live() {
        return ClientNetworkConfig {
            adapter_name: "Ethernet".into(),
            dhcp_ip: true,
            ip_address: "127.0.0.1".into(),
            subnet_mask: "255.255.255.0".into(),
            gateway: "127.0.0.1".into(),
            dhcp_dns: true,
            dns_primary: "1.1.1.1".into(),
            dns_secondary: "8.8.8.8".into(),
        };
    }
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if let Ok(out) = Command::new("netsh")
        .args(["interface", "ipv4", "show", "config"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let txt = String::from_utf8_lossy(&out.stdout);
        if let Some(cfg) = parse_netsh_ipv4_config(&txt) {
            return cfg;
        }
    }
    ClientNetworkConfig {
        adapter_name: "Ethernet".into(),
        dhcp_ip: true,
        dhcp_dns: true,
        ..ClientNetworkConfig::default()
    }
}

/// Applies IPv4 and/or DNS configuration via hidden `netsh interface ipv4` strictly in `Live` mode.
/// In `SimulatedHeadless`, validates inputs and returns `Ok(())` without modifying host networking!
pub fn apply_lan_network_config(
    exec_mode: LockExecutionMode,
    requested: &ClientNetworkConfig,
    dns_only: bool,
) -> AppResult<ClientNetworkConfig> {
    validate_network_config(requested)?;
    let mut effective = requested.clone();
    if effective.adapter_name.trim().is_empty() {
        effective.adapter_name = read_active_lan_network_config(exec_mode).adapter_name;
    }
    if !is_valid_adapter_name(&effective.adapter_name) {
        return Err(AppError::Net("Could not resolve a valid LAN network adapter name".into()));
    }
    if !exec_mode.is_live() {
        return Ok(effective);
    }

    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let name_arg = format!("name={}", effective.adapter_name);

    if !dns_only {
        if effective.dhcp_ip {
            let st = Command::new("netsh")
                .args(["interface", "ipv4", "set", "address", &name_arg, "source=dhcp"])
                .creation_flags(CREATE_NO_WINDOW)
                .status()?;
            if !st.success() {
                return Err(AppError::Net("Failed to switch IPv4 adapter to DHCP".into()));
            }
        } else {
            let mut args = vec![
                "interface".to_string(),
                "ipv4".to_string(),
                "set".to_string(),
                "address".to_string(),
                name_arg.clone(),
                "source=static".to_string(),
                format!("addr={}", effective.ip_address.trim()),
                format!("mask={}", effective.subnet_mask.trim()),
            ];
            if !effective.gateway.trim().is_empty() {
                args.push(format!("gateway={}", effective.gateway.trim()));
                args.push("gwmetric=1".to_string());
            }
            let st = Command::new("netsh")
                .args(&args)
                .creation_flags(CREATE_NO_WINDOW)
                .status()?;
            if !st.success() {
                return Err(AppError::Net("Failed to apply Static IPv4 address via netsh".into()));
            }
        }
    }

    if effective.dhcp_dns {
        let st = Command::new("netsh")
            .args(["interface", "ipv4", "set", "dnsservers", &name_arg, "source=dhcp"])
            .creation_flags(CREATE_NO_WINDOW)
            .status()?;
        if !st.success() {
            return Err(AppError::Net("Failed to switch DNS to DHCP".into()));
        }
    } else {
        let st = Command::new("netsh")
            .args([
                "interface",
                "ipv4",
                "set",
                "dnsservers",
                &name_arg,
                "source=static",
                &format!("address={}", effective.dns_primary.trim()),
                "register=primary",
                "validate=no",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status()?;
        if !st.success() {
            return Err(AppError::Net("Failed to apply Primary DNS via netsh".into()));
        }
        if !effective.dns_secondary.trim().is_empty() {
            let _ = Command::new("netsh")
                .args([
                    "interface",
                    "ipv4",
                    "add",
                    "dnsservers",
                    &name_arg,
                    &format!("address={}", effective.dns_secondary.trim()),
                    "index=2",
                    "validate=no",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }
    }

    Ok(read_active_lan_network_config(exec_mode))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netsh_parser_and_ipv4_dns_validation_work_safely() {
        let sample = r#"
Configuration for interface "Ethernet0"
    DHCP enabled:                         No
    IP Address:                           192.168.1.25
    Subnet Prefix:                        192.168.1.0/24 (mask 255.255.255.0)
    Default Gateway:                      192.168.1.1
    Statically Configured DNS Servers:    1.1.1.1
                                          8.8.8.8

Configuration for interface "Loopback Pseudo-Interface 1"
    DHCP enabled:                         No
    IP Address:                           127.0.0.1
"#;
        let parsed = parse_netsh_ipv4_config(sample).unwrap();
        assert_eq!(parsed.adapter_name, "Ethernet0");
        assert!(!parsed.dhcp_ip);
        assert_eq!(parsed.ip_address, "192.168.1.25");
        assert_eq!(parsed.subnet_mask, "255.255.255.0");
        assert_eq!(parsed.gateway, "192.168.1.1");
        assert!(!parsed.dhcp_dns);
        assert_eq!(parsed.dns_primary, "1.1.1.1");
        assert_eq!(parsed.dns_secondary, "8.8.8.8");

        assert!(validate_network_config(&parsed).is_ok());

        // Reject shell injection & invalid IPs
        let mut bad = parsed.clone();
        bad.adapter_name = "Ethernet & calc.exe".into();
        assert!(validate_network_config(&bad).is_err());

        let mut bad_ip = parsed.clone();
        bad_ip.ip_address = "999.999.1.1".into();
        assert!(validate_network_config(&bad_ip).is_err());

        // SimulatedHeadless apply never touches host NIC
        let applied = apply_lan_network_config(LockExecutionMode::SimulatedHeadless, &parsed, false).unwrap();
        assert_eq!(applied.ip_address, "192.168.1.25");
    }
}
