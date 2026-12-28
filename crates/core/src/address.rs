//! Server addresses: which are on the local network, and how to show them.

/// `url` to show or log: without the login for a proxy that a server address
/// can carry (`https://user:password@host`).
pub fn without_login(url: &str) -> String {
    let start = url.find("://").map_or(0, |i| i + 3);
    let end = url[start..].find(['/', '\\', '?', '#']).map_or(url.len(), |i| start + i);
    let host = url[start..end].rfind('@').map_or(start, |i| start + i + 1);
    format!("{}{}", &url[..start], &url[host..])
}

/// True for addresses on this machine or the local network: loopback,
/// private, link-local and 100.64/10 IPs, `localhost`, single-label names and the
/// `.local` / `.lan` / `.home.arpa` suffixes.
pub fn is_local_address(base_url: &str) -> bool {
    let rest = base_url.split_once("://").map_or(base_url, |(_, r)| r);
    let authority = rest.split('/').next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                let [a, b, ..] = v4.octets();
                // 100.64.0.0/10: carrier-grade NAT, also used by Tailscale.
                v4.is_loopback() || v4.is_private() || v4.is_link_local() || (a == 100 && b & 0xC0 == 64)
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local()
            }
        };
    }
    host == "localhost"
        || !host.contains('.')
        || [".localhost", ".local", ".lan", ".home.arpa", ".internal"].iter().any(|s| host.ends_with(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shown_address_has_no_login() {
        for address in ["https://nas.example:8920/jellyfin/Items/1?tag=a@b", "http://[fd00::5]:8096", "https://h?to=a@b"] {
            for login in ["", "jo@", "jo:hunter2@", ":hunter2@", "jo:p@ss@", "jo:p%40ss@"] {
                let typed = address.replacen("://", &format!("://{login}"), 1);
                assert_eq!(without_login(&typed), address, "{typed}");
            }
        }
        assert_eq!(without_login("jo:hunter2@nas:8096/x"), "nas:8096/x");
        assert_eq!(without_login(""), "");
    }

    #[test]
    fn local_addresses() {
        for u in [
            "http://192.168.1.5:8096",
            "http://10.0.0.2",
            "http://100.100.1.1:8096",
            "http://[::1]:8096",
            "http://[fd00::5]/jellyfin",
            "http://localhost:8096",
            "http://nas:8096",
            "http://nas.local",
            "http://media.home.arpa/",
        ] {
            assert!(is_local_address(u), "{u}");
        }
        for u in ["http://media.example.com", "http://8.8.8.8:8096", "http://[2001:db8::1]", "http://100.128.0.1"] {
            assert!(!is_local_address(u), "{u}");
        }
    }
}
