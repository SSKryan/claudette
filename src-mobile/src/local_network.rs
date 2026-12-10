//! Android 17's local-network permission, asked for at the point of use.
//!
//! An app that targets API 37 cannot open a connection to a computer on the
//! same Wi-Fi or Ethernet network, or look up a `.local` name, until the
//! user grants `ACCESS_LOCAL_NETWORK`; without it the connection does not
//! fail quickly, it times out. Direct pairing is exactly such a connection,
//! so the commands that start one call [`ensure`] first. The relay, a VPN
//! and mobile data are not "the local network" and need nothing.
//!
//! - Asked just before a direct connection to a host that looks local
//!   ([`is_local_host`]), never at launch and never for a public address.
//! - A refusal does not stop the attempt: the guess about the host can be
//!   wrong (a private address reached over a VPN works without the
//!   permission). If the attempt then fails, the error says how to allow it
//!   ([`Access::explain`]).
//! - iOS shows its own prompt on the first local connection and needs no
//!   code (`NSLocalNetworkUsageDescription` in `Info.ios.plist`); before
//!   Android 17 the permission does not exist. Both report
//!   [`Access::NotNeeded`].

use std::net::IpAddr;

/// What the user sees after a failed direct connection the permission would
/// have been needed for. The permission is in Android's Nearby devices group.
pub const DENIED_HINT: &str = "Claudette is not allowed to reach devices on your local network. \
     Allow it in Settings > Apps > Claudette > Permissions > Nearby devices, then try again.";

/// The outcome of [`ensure`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Nothing to ask: not Android 17 or later, or the host is not local.
    NotNeeded,
    Granted,
    /// The user refused, now or earlier.
    Denied,
    /// The permission could not be asked for (the platform call failed).
    Unknown,
}

impl Access {
    /// A connection error, with how to grant the permission when a refusal
    /// is the likely cause.
    pub fn explain(self, error: String) -> String {
        match self {
            Access::Denied => format!("{error}. {DENIED_HINT}"),
            _ => error,
        }
    }
}

/// Whether a direct connection to `host` is likely to stay on the local
/// network, judged by the name or address alone:
///
/// - private and link-local IPv4 (10/8, 172.16/12, 192.168/16, 169.254/16)
///   and IPv6 (fc00::/7, fe80::/10) addresses;
/// - `.local` names (mDNS, which the permission also gates) and names with
///   no dot, which only a local resolver can answer.
///
/// Not loopback, not public addresses or names, and not the carrier-grade
/// NAT range 100.64/10: on a phone that is almost always a VPN such as
/// Tailscale, which the permission does not cover.
pub fn is_local_host(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.');
    let literal = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    // A zone id (`fe80::1%wlan0`) is not part of the address.
    let literal = literal.split('%').next().unwrap_or(literal);
    if let Ok(ip) = literal.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
            IpAddr::V6(v6) => {
                let first = v6.segments()[0];
                (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
            }
        };
    }
    let name = host.to_ascii_lowercase();
    if name.is_empty() || name == "localhost" {
        return false;
    }
    name.ends_with(".local") || !name.contains('.')
}

/// Ask for the local-network permission if a direct connection to `host`
/// will need it. Shows the system prompt at most when the user has not
/// answered it yet.
pub async fn ensure(app: &tauri::AppHandle, host: &str) -> Access {
    if !is_local_host(host) {
        return Access::NotNeeded;
    }
    #[cfg(target_os = "android")]
    {
        crate::android::ensure_local_network(app).await
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Access::NotNeeded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_and_link_local_addresses_are_local() {
        for host in [
            "10.0.2.2",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.1.20",
            "169.254.10.1",
            "fd12:3456:789a::1",
            "[fd12:3456:789a::1]",
            "fe80::1",
            "fe80::1%wlan0",
        ] {
            assert!(is_local_host(host), "{host} should be local");
        }
    }

    #[test]
    fn public_loopback_and_vpn_addresses_are_not_local() {
        for host in [
            "8.8.8.8",
            "172.32.0.1",
            "127.0.0.1",
            "::1",
            // Carrier-grade NAT: Tailscale's range, reached over a VPN.
            "100.101.102.103",
            "2001:db8::1",
        ] {
            assert!(!is_local_host(host), "{host} should not be local");
        }
    }

    #[test]
    fn mdns_and_single_label_names_are_local() {
        for host in ["Ryans-MacBook-Pro.local", "studio.local.", "ryans-mbp"] {
            assert!(is_local_host(host), "{host} should be local");
        }
    }

    #[test]
    fn public_names_and_localhost_are_not_local() {
        for host in ["relay.example.com", "mac.tailnet.ts.net", "localhost", ""] {
            assert!(!is_local_host(host), "{host:?} should not be local");
        }
    }

    #[test]
    fn only_a_refusal_adds_the_hint_to_an_error() {
        let error = "WebSocket connection failed: timed out".to_string();
        assert_eq!(Access::Granted.explain(error.clone()), error);
        assert_eq!(Access::NotNeeded.explain(error.clone()), error);
        assert_eq!(Access::Unknown.explain(error.clone()), error);
        let explained = Access::Denied.explain(error.clone());
        assert!(explained.starts_with(&error));
        assert!(explained.ends_with(DENIED_HINT));
    }
}
