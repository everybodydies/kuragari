//! Whether the computer is online over cellular: a mobile broadband modem,
//! a phone's hotspot, or any other connection the system calls metered.
//!
//! Every system answers this its own way: NetworkManager on Linux, the
//! connection profile on Windows, the Network framework on macOS. None of
//! them can see that a plain Wi-Fi router has a SIM card in it; marking
//! that network as metered in the system's settings covers it.

/// How the computer is online.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// No connection to the internet. A server on the local network may
    /// still answer.
    Offline,
    /// Cellular, a phone's hotspot or a metered network.
    Cellular,
    /// Any other connection.
    Other,
}

/// The current connection, `None` if the system can't tell.
/// Blocks for a moment: don't call it on a UI or async thread.
pub fn link() -> Option<Link> {
    imp::link()
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
mod imp {
    use std::sync::Mutex;
    use std::time::Duration;

    use zbus::blocking::{Connection, Proxy, connection, proxy};
    use zbus::proxy::CacheProperties;
    use zbus::zvariant::OwnedObjectPath;

    use super::Link;

    const NM: &str = "org.freedesktop.NetworkManager";

    /// Kept between calls; dropped after an error so the next call reconnects.
    static BUS: Mutex<Option<Connection>> = Mutex::new(None);

    pub fn link() -> Option<Link> {
        // Taken: an earlier call is stuck connecting. Don't queue behind it.
        let mut bus = BUS.try_lock().ok()?;
        if bus.is_none() {
            *bus = connection::Builder::system().ok()?.method_timeout(Duration::from_secs(3)).build().ok();
        }
        match ask(bus.as_ref()?) {
            Ok(link) => link,
            Err(_) => {
                *bus = None;
                None
            }
        }
    }

    fn object<'a>(bus: &Connection, path: &'a str, interface: &'a str) -> zbus::Result<Proxy<'a>> {
        proxy::Builder::new(bus)
            .destination(NM)?
            .path(path)?
            .interface(interface)?
            .cache_properties(CacheProperties::No)
            .build()
    }

    fn ask(bus: &Connection) -> zbus::Result<Option<Link>> {
        let nm = object(bus, "/org/freedesktop/NetworkManager", NM)?;
        let kind: String = nm.get_property("PrimaryConnectionType")?;
        if is_cellular(&kind, nm.get_property("Metered")?) {
            return Ok(Some(Link::Cellular));
        }
        let routes = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
        if kind.is_empty() {
            // None at all, or something else, like systemd-networkd, runs
            // the network.
            return Ok((!is_default_v4(&routes) && !has_default_v6()).then_some(Link::Offline));
        }
        if is_iphone_hotspot(&routes) {
            return Ok(Some(Link::Cellular));
        }
        // A VPN hides what it runs over: look at the connections below it.
        if rank(&kind).is_none() {
            let active: Vec<OwnedObjectPath> = nm.get_property("ActiveConnections")?;
            // One that goes away meanwhile is skipped.
            let below = active.iter().filter_map(|path| physical(bus, path).ok().flatten());
            if let Some((_, true)) = below.min_by_key(|&(rank, cellular)| (rank, !cellular)) {
                return Ok(Some(Link::Cellular));
            }
        }
        Ok(Some(Link::Other))
    }

    /// The order NetworkManager prefers connections in, `None` for VPNs,
    /// bridges and the like.
    fn rank(kind: &str) -> Option<u8> {
        match kind {
            "802-3-ethernet" => Some(0),
            "802-11-wireless" => Some(1),
            "bluetooth" => Some(2),
            "gsm" | "cdma" => Some(3),
            _ => None,
        }
    }

    /// Rank of an active connection and whether it is cellular; `None` if
    /// it isn't a physical one.
    fn physical(bus: &Connection, path: &OwnedObjectPath) -> zbus::Result<Option<(u8, bool)>> {
        let active = object(bus, path.as_str(), "org.freedesktop.NetworkManager.Connection.Active")?;
        let kind: String = active.get_property("Type")?;
        let Some(rank) = rank(&kind) else { return Ok(None) };
        let mut cellular = is_cellular(&kind, 0);
        for device in &active.get_property::<Vec<OwnedObjectPath>>("Devices")? {
            let device = object(bus, device.as_str(), "org.freedesktop.NetworkManager.Device")?;
            cellular |= is_cellular(&kind, device.get_property("Metered")?);
        }
        Ok(Some((rank, cellular)))
    }

    /// `metered` is an `NMMetered`: 0 unknown, 1 yes, 2 no, 3 probably (a
    /// phone's hotspot, recognised by its DHCP answer), 4 probably not.
    fn is_cellular(kind: &str, metered: u32) -> bool {
        matches!(kind, "gsm" | "cdma") || matches!(metered, 1 | 3)
    }

    /// An iPhone doesn't tell NetworkManager that its hotspot is metered,
    /// but always hands out 172.20.10.0/28 with itself as 172.20.10.1.
    /// Tunnels (no gateway) are skipped, so this sees below a VPN.
    fn is_iphone_hotspot(routes: &str) -> bool {
        default_routes_v4(routes)
            .filter(|f| f[2] != "00000000")
            .min_by_key(|f| f[6].parse::<u32>().unwrap_or(u32::MAX))
            .is_some_and(|f| f[2] == "010A14AC")
    }

    fn has_default_v6() -> bool {
        is_default_v6(&std::fs::read_to_string("/proc/net/ipv6_route").unwrap_or_default())
    }

    /// Fields: interface, destination, gateway, flags, uses (2), metric,
    /// mask, ... Addresses are hex, lowest byte first.
    fn default_routes_v4(routes: &str) -> impl Iterator<Item = Vec<&str>> {
        routes
            .lines()
            .skip(1)
            .map(|l| l.split_whitespace().collect::<Vec<_>>())
            .filter(|f| f.len() >= 8 && f[1] == "00000000" && f[7] == "00000000")
    }

    fn is_default_v4(routes: &str) -> bool {
        default_routes_v4(routes).next().is_some()
    }

    /// Destination, prefix length, ..., interface (last). The kernel's own
    /// "unreachable" default is on `lo`.
    fn is_default_v6(routes: &str) -> bool {
        routes.lines().any(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            f.len() == 10 && f[0].bytes().all(|b| b == b'0') && f[1] == "00" && f[9] != "lo"
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn modems_hotspots_and_metered_networks_count() {
            assert!(is_cellular("gsm", 2));
            assert!(is_cellular("802-11-wireless", 1));
            assert!(is_cellular("802-11-wireless", 3));
            assert!(!is_cellular("802-11-wireless", 4));
            assert!(!is_cellular("802-3-ethernet", 2));
            assert!(!is_cellular("wireguard", 0));
        }

        #[test]
        fn iphone_hotspots() {
            let head = "Iface Destination Gateway Flags RefCnt Use Metric Mask MTU Window IRTT\n";
            let route = |dev: &str, gateway: &str, metric: u32| format!("{dev} 00000000 {gateway} 0003 0 0 {metric} 00000000 0 0 0\n");
            let phone = route("wlan0", "010A14AC", 600);
            assert!(is_iphone_hotspot(&format!("{head}{phone}")));
            // Below a VPN.
            assert!(is_iphone_hotspot(&format!("{head}{}{phone}", route("wg0", "00000000", 50))));
            // Plugged into another network as well, which goes first.
            assert!(!is_iphone_hotspot(&format!("{head}{phone}{}", route("eth0", "0101A8C0", 100))));
            assert!(!is_iphone_hotspot(head));
        }

        #[test]
        fn default_routes() {
            let head = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\n";
            assert!(!is_default_v4(head));
            assert!(!is_default_v4(&format!("{head}wlan0\t0001A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n")));
            assert!(is_default_v4(&format!("{head}wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n")));
            let zero = "0".repeat(32);
            let v6 = |dev: &str| format!("{zero} 00 {zero} 00 {zero} 00000400 00000001 00000000 00000003 {dev}\n");
            assert!(is_default_v6(&v6("wlan0")));
            assert!(!is_default_v6(&v6("lo")));
        }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use windows::Networking::Connectivity::{
        ConnectionProfile, NetworkConnectivityLevel, NetworkCostType, NetworkInformation,
    };
    use windows::core::Result;

    use super::Link;

    pub fn link() -> Option<Link> {
        let profile = match NetworkInformation::GetInternetConnectionProfile() {
            Ok(p) => p,
            // A null profile, i.e. no connection, comes back as an "error"
            // whose code is success.
            Err(e) => return e.code().is_ok().then_some(Link::Offline),
        };
        let mut cellular = is_cellular(&profile).ok()?;
        // A VPN hides what it runs over: look at the connections below it.
        if !cellular && rank(&profile).ok()?.is_none() {
            cellular = below_vpn().ok()?;
        }
        Some(if cellular { Link::Cellular } else { Link::Other })
    }

    fn is_cellular(profile: &ConnectionProfile) -> Result<bool> {
        if profile.IsWwanConnectionProfile()? {
            return Ok(true);
        }
        let cost = profile.GetConnectionCost()?.NetworkCostType()?;
        Ok(cost == NetworkCostType::Fixed || cost == NetworkCostType::Variable)
    }

    /// The order Windows prefers connections in, by IANA interface type;
    /// `None` for VPNs and other virtual adapters.
    fn rank(profile: &ConnectionProfile) -> Result<Option<u8>> {
        Ok(match profile.NetworkAdapter()?.IanaInterfaceType()? {
            6 => Some(0),
            71 => Some(1),
            243 | 244 => Some(2),
            _ => None,
        })
    }

    fn below_vpn() -> Result<bool> {
        let mut best: Option<(u8, bool)> = None;
        for profile in NetworkInformation::GetConnectionProfiles()? {
            // Saved networks that aren't connected are listed too.
            if profile.GetNetworkConnectivityLevel()? == NetworkConnectivityLevel::None {
                continue;
            }
            if let Some(rank) = rank(&profile)?
                && best.is_none_or(|(b, _)| rank < b)
            {
                best = Some((rank, is_cellular(&profile)?));
            }
        }
        Ok(best.is_some_and(|(_, cellular)| cellular))
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::c_void;
    use std::sync::{Condvar, Mutex, Once};
    use std::time::Duration;

    use block2::{Block, RcBlock};

    use super::Link;

    // Network.framework's C interface (macOS 10.14; is_constrained 10.15).
    #[link(name = "Network", kind = "framework")]
    unsafe extern "C" {
        fn nw_path_monitor_create() -> *mut c_void;
        fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *mut c_void);
        fn nw_path_monitor_set_update_handler(monitor: *mut c_void, handler: &Block<dyn Fn(*mut c_void)>);
        fn nw_path_monitor_start(monitor: *mut c_void);
        /// Cellular or a personal hotspot.
        fn nw_path_is_expensive(path: *mut c_void) -> bool;
        /// Low Data Mode, the closest macOS has to a metered network.
        fn nw_path_is_constrained(path: *mut c_void) -> bool;
        fn nw_path_get_status(path: *mut c_void) -> i32;
    }
    // In libSystem, which every program links.
    unsafe extern "C" {
        fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
    }

    /// `nw_path_status_unsatisfied`.
    const NO_PATH: i32 = 2;

    static START: Once = Once::new();
    /// What the monitor said last; it reports once at the start and then on
    /// every change.
    static LATEST: Mutex<Option<Link>> = Mutex::new(None);
    static REPORTED: Condvar = Condvar::new();

    pub fn link() -> Option<Link> {
        START.call_once(|| {
            let handler = RcBlock::new(|path: *mut c_void| {
                // SAFETY: the monitor passes a valid path for the call.
                let link = unsafe {
                    if nw_path_get_status(path) == NO_PATH {
                        Link::Offline
                    } else if nw_path_is_expensive(path) || nw_path_is_constrained(path) {
                        Link::Cellular
                    } else {
                        Link::Other
                    }
                };
                *LATEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(link);
                REPORTED.notify_all();
            });
            // SAFETY: plain calls in the documented order. The monitor copies
            // the handler, and is never released: it runs until the app quits.
            unsafe {
                let monitor = nw_path_monitor_create();
                if monitor.is_null() {
                    return;
                }
                nw_path_monitor_set_queue(monitor, dispatch_get_global_queue(0, 0));
                nw_path_monitor_set_update_handler(monitor, &handler);
                nw_path_monitor_start(monitor);
            }
        });
        let latest = LATEST.lock().unwrap_or_else(|e| e.into_inner());
        // The first report arrives moments after the start.
        let (latest, _) = REPORTED
            .wait_timeout_while(latest, Duration::from_secs(2), |l| l.is_none())
            .unwrap_or_else(|e| e.into_inner());
        *latest
    }
}

#[cfg(not(any(unix, target_os = "windows")))]
mod imp {
    pub fn link() -> Option<super::Link> {
        None
    }
}

#[cfg(any(target_os = "ios", target_os = "android"))]
mod imp {
    pub fn link() -> Option<super::Link> {
        None
    }
}
