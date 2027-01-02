//! Which DNS servers the PC's network adapters use, and switching them to a public provider or back to automatic.
use crate::fix::q;
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
pub struct Adapter {
    #[serde(rename = "Index")]
    pub index: u32,
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Servers", default)]
    pub servers: Vec<String>,
    /// Set by hand rather than handed out by the router (DHCP).
    #[serde(rename = "Manual", default)]
    pub manual: bool,
    #[serde(rename = "Wireless", default)]
    pub wireless: bool,
}

pub struct Provider {
    pub name: &'static str,
    pub note: &'static str,
    pub servers: &'static [&'static str],
}

/// Addresses from each provider's own documentation; Windows knows the first three for encrypted DNS.
pub const PROVIDERS: &[Provider] = &[
    Provider { name: "Cloudflare", note: "fast, no filtering", servers: &["1.1.1.1", "1.0.0.1", "2606:4700:4700::1111", "2606:4700:4700::1001"] },
    Provider { name: "Quad9", note: "blocks known malicious sites", servers: &["9.9.9.9", "149.112.112.112", "2620:fe::fe", "2620:fe::9"] },
    Provider { name: "Google", note: "no filtering", servers: &["8.8.8.8", "8.8.4.4", "2001:4860:4860::8888", "2001:4860:4860::8844"] },
    Provider { name: "Cloudflare for Families", note: "blocks malware and adult sites", servers: &["1.1.1.3", "1.0.0.3", "2606:4700:4700::1113", "2606:4700:4700::1003"] },
    Provider { name: "AdGuard", note: "blocks ads and trackers", servers: &["94.140.14.14", "94.140.15.15", "2a10:50c0::ad1:ff", "2a10:50c0::ad2:ff"] },
];

/// The provider whose addresses an adapter uses, if it's one of these.
pub fn provider_of(a: &Adapter) -> Option<&'static Provider> {
    let first = a.servers.first()?;
    PROVIDERS.iter().find(|p| p.servers.iter().any(|s| s.eq_ignore_ascii_case(first)))
}

/// Adapters that are connected and are real hardware; VPN and virtual adapters are left alone.
pub fn list() -> Result<Vec<Adapter>, String> {
    let script = r#"[Console]::OutputEncoding = [Text.Encoding]::UTF8
ConvertTo-Json -Compress -InputObject @(Get-NetAdapter -Physical | Where-Object Status -eq 'Up' | ForEach-Object {
  $key = "HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\$($_.InterfaceGuid)"
  $set = "$((Get-ItemProperty -LiteralPath $key -Name NameServer -ErrorAction SilentlyContinue).NameServer)".Trim()
  @{ Index = [int]$_.ifIndex; Name = $_.Name; Manual = [bool]$set; Wireless = ($_.PhysicalMediaType -match '802\.11' -or $_.NdisPhysicalMedium -eq 9)
     Servers = @(Get-DnsClientServerAddress -InterfaceIndex $_.ifIndex -ErrorAction SilentlyContinue | ForEach-Object { $_.ServerAddresses } | Where-Object { $_ }) }
})"#;
    crate::maint::powershell_json(script, std::time::Duration::from_secs(30))
}

/// Sets each adapter to `servers`, or back to what the router hands out when None. Needs admin.
pub fn set_script(adapters: &[Adapter], servers: Option<&[&str]>) -> String {
    let mut lines = vec![];
    for a in adapters {
        match servers {
            Some(list) => {
                let addrs = list.iter().map(|s| q(s)).collect::<Vec<_>>().join(", ");
                lines.push(format!("Set-DnsClientServerAddress -InterfaceIndex {} -ServerAddresses @({addrs})", a.index));
                lines.push(format!("Write-Output {}", q(&format!("{}: {}", a.name, list.join(", ")))));
            }
            None => {
                lines.push(format!("Set-DnsClientServerAddress -InterfaceIndex {} -ResetServerAddresses", a.index));
                lines.push(format!("Write-Output {}", q(&format!("{}: back to automatic", a.name))));
            }
        }
    }
    lines.push("Clear-DnsClientCache".into());
    lines.join("\n")
}

/// The Settings page where Windows lets you turn on encrypted DNS for the adapter.
pub fn settings_page(a: &Adapter) -> &'static str {
    if a.wireless {
        "ms-settings:network-wifi"
    } else {
        "ms-settings:network-ethernet"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(servers: &[&str]) -> Adapter {
        Adapter { index: 12, name: "Wi-Fi".into(), servers: servers.iter().map(|s| s.to_string()).collect(), manual: true, wireless: true }
    }

    #[test]
    fn providers_are_recognised_by_their_addresses() {
        assert_eq!(provider_of(&adapter(&["9.9.9.9", "149.112.112.112"])).map(|p| p.name), Some("Quad9"));
        assert_eq!(provider_of(&adapter(&["1.0.0.3"])).map(|p| p.name), Some("Cloudflare for Families"));
        assert!(provider_of(&adapter(&["192.168.1.1"])).is_none());
        assert!(provider_of(&adapter(&[])).is_none());
    }

    #[test]
    fn scripts_name_each_adapter_and_parse() {
        let a = adapter(&[]);
        let s = set_script(std::slice::from_ref(&a), Some(PROVIDERS[0].servers));
        assert!(s.contains("Set-DnsClientServerAddress -InterfaceIndex 12 -ServerAddresses @('1.1.1.1', '1.0.0.1', '2606:4700:4700::1111', '2606:4700:4700::1001')"), "{s}");
        let r = set_script(&[a], None);
        assert!(r.contains("-InterfaceIndex 12 -ResetServerAddresses"), "{r}");
        for script in [s, r] {
            let check = format!("$e = $null; [void][System.Management.Automation.Language.Parser]::ParseInput({}, [ref]$null, [ref]$e); if ($e.Count) {{ throw ($e | Out-String) }}", q(&script));
            assert!(crate::fix::run_wrapped(&check).starts_with("OK"));
        }
    }

    #[test]
    fn this_pc_lists() {
        let l = list().unwrap();
        assert!(l.iter().all(|a| !a.name.is_empty()));
    }
}
