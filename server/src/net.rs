//! Shared host and address validation for outbound network requests.

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use url::Url;

pub(crate) type DnsError = Box<dyn std::error::Error + Send + Sync>;
pub(crate) type LookupFuture =
    Pin<Box<dyn Future<Output = std::io::Result<Vec<SocketAddr>>> + Send>>;

pub(crate) fn system_dns_lookup(host: &str) -> LookupFuture {
    let host = host.to_owned();
    Box::pin(async move { Ok(tokio::net::lookup_host((host.as_str(), 0)).await?.collect()) })
}

/// Resolver that validates every resolved address before reqwest connects.
/// Because reqwest uses the returned socket addresses directly, the address
/// checked here is the address connected to (no second DNS lookup window).
pub(crate) struct PublicOnlyResolver {
    lookup: fn(&str) -> LookupFuture,
}

impl PublicOnlyResolver {
    pub(crate) fn system() -> Self {
        Self {
            lookup: system_dns_lookup,
        }
    }

    pub(crate) fn with_lookup(lookup: fn(&str) -> LookupFuture) -> Self {
        Self { lookup }
    }
}

impl Resolve for PublicOnlyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let lookup = self.lookup;
        Box::pin(async move {
            let addrs = lookup(&host)
                .await
                .map_err(|error| -> DnsError { Box::new(error) })?;
            let addrs = checked_resolved_addrs(&host, addrs)
                .map_err(|error| -> DnsError { Box::new(std::io::Error::other(error)) })?;
            let addrs: Addrs = Box::new(addrs.into_iter());
            Ok(addrs)
        })
    }
}

/// Validate that a URL's scheme is `http`/`https`, its host is public, and
/// any DNS answers resolve solely to public addresses (preventing proxy bypasses).
pub(crate) async fn preflight_public_url(
    url: &Url,
    lookup: fn(&str) -> LookupFuture,
) -> Result<(), String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("URL must use http or https".to_owned());
    }
    if is_non_public_host(url) {
        return Err("URL must point to a public host".to_owned());
    }
    if matches!(url.host(), Some(url::Host::Ipv4(_) | url::Host::Ipv6(_))) {
        return Ok(());
    }
    let Some(host) = url.host_str() else {
        return Err("URL is missing a host".to_owned());
    };
    let addrs = lookup(host)
        .await
        .map_err(|error| format!("failed to resolve host: {error}"))?;
    checked_resolved_addrs(host, addrs)?;
    Ok(())
}

/// Resolve and validate a redirect `Location` against `current`.
pub(crate) fn validate_public_redirect(current: &Url, location: &str) -> Result<Url, String> {
    let next = current
        .join(location)
        .map_err(|error| format!("invalid redirect location: {error}"))?;
    if !matches!(next.scheme(), "http" | "https") {
        return Err("redirect must use http or https".to_owned());
    }
    if is_non_public_host(&next) {
        return Err("redirect must point to a public host".to_owned());
    }
    Ok(next)
}

/// Ranges that must never be reached by a public-network fetch, including
/// private, loopback, link-local, shared/CGNAT, documentation, multicast,
/// and reserved space.
const NON_PUBLIC_IPV4_NETWORKS: [([u8; 4], u8); 15] = [
    ([0, 0, 0, 0], 8),       // "this network"
    ([10, 0, 0, 0], 8),      // private
    ([100, 64, 0, 0], 10),   // carrier-grade NAT
    ([127, 0, 0, 0], 8),     // loopback
    ([169, 254, 0, 0], 16),  // link-local
    ([172, 16, 0, 0], 12),   // private
    ([192, 0, 0, 0], 24),    // IETF protocol assignments
    ([192, 0, 2, 0], 24),    // documentation (TEST-NET-1)
    ([192, 88, 99, 0], 24),  // deprecated 6to4 relay anycast
    ([192, 168, 0, 0], 16),  // private
    ([198, 18, 0, 0], 15),   // benchmarking
    ([198, 51, 100, 0], 24), // documentation (TEST-NET-2)
    ([203, 0, 113, 0], 24),  // documentation (TEST-NET-3)
    ([224, 0, 0, 0], 4),     // multicast
    ([240, 0, 0, 0], 4),     // reserved and broadcast
];

fn ipv4_in_network(ip: Ipv4Addr, network: [u8; 4], prefix: u8) -> bool {
    let mask = u32::MAX << (32 - u32::from(prefix));
    let address = u32::from_be_bytes(ip.octets()) & mask;
    let network = u32::from_be_bytes(network) & mask;
    address == network
}

/// Whether an IPv4 address is not a globally routable public address.
pub(crate) fn is_non_public_ipv4(ip: Ipv4Addr) -> bool {
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || NON_PUBLIC_IPV4_NETWORKS
            .iter()
            .any(|&(network, prefix)| ipv4_in_network(ip, network, prefix))
}

/// Whether an IPv6 address is not a globally routable public address.
fn is_non_public_ipv6(ip: Ipv6Addr) -> bool {
    // An IPv4-mapped address (`::ffff:127.0.0.1`) is not covered by
    // the IPv6 checks below, so apply the IPv4 rules to the mapped
    // address as well.
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_non_public_ipv4(v4);
    }
    let segments = ip.segments();
    ip.is_loopback()
        || ip.is_unspecified()
        || (segments[0] & 0xfe00) == 0xfc00 // unique local
        || (segments[0] & 0xffc0) == 0xfe80 // link-local
        || (segments[0] & 0xff00) == 0xff00 // multicast
        || (segments[0] == 0x2001 && segments[1] == 0x0db8) // documentation
}

/// Whether an IP address is not a globally routable public address.
pub(crate) fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_non_public_ipv4(ip),
        IpAddr::V6(ip) => is_non_public_ipv6(ip),
    }
}

/// Whether a URL's host is a non-public address or local name.
pub(crate) fn is_non_public_host(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => is_non_public_ipv4(ip),
        Some(url::Host::Ipv6(ip)) => is_non_public_ipv6(ip),
        Some(url::Host::Domain(domain)) => {
            domain.eq_ignore_ascii_case("localhost")
                || domain.to_ascii_lowercase().ends_with(".localhost")
        }
        None => true,
    }
}

/// Validate a set of resolved socket addresses and return them for the
/// connection layer to use directly. Rejects the whole result if any
/// address is non-public, so a hostname cannot mix a public answer with
/// a private one to bypass the check.
pub(crate) fn checked_resolved_addrs(
    host: &str,
    addrs: impl IntoIterator<Item = SocketAddr>,
) -> Result<Vec<SocketAddr>, String> {
    let addrs: Vec<SocketAddr> = addrs.into_iter().collect();
    if addrs.is_empty() {
        return Err(format!("host {host} resolved to no addresses"));
    }
    if addrs.iter().any(|addr| is_non_public_ip(addr.ip())) {
        return Err(format!("host {host} resolved to a non-public address"));
    }
    Ok(addrs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_non_public_ipv4_and_mapped_addresses() {
        for blocked in [
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "192.0.0.1",
            "192.0.2.1",
            "192.88.99.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
        ] {
            let ip: IpAddr = blocked.parse().expect("test IP");
            assert!(is_non_public_ip(ip), "{blocked} must be blocked");
        }
        for allowed in ["1.1.1.1", "8.8.8.8", "93.184.216.34"] {
            let ip: IpAddr = allowed.parse().expect("test IP");
            assert!(!is_non_public_ip(ip), "{allowed} must be allowed");
        }
        let mapped: IpAddr = "::ffff:127.0.0.1".parse().expect("mapped IP");
        assert!(is_non_public_ip(mapped), "IPv4-mapped loopback blocked");
    }

    #[test]
    fn blocks_non_public_ipv6() {
        for blocked in [
            "::",
            "::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "ff02::1",
            "2001:db8::1",
            "::ffff:10.0.0.5",
        ] {
            let ip: IpAddr = blocked.parse().expect("test IP");
            assert!(is_non_public_ip(ip), "{blocked} must be blocked");
        }
        for allowed in ["2606:4700:4700::1111", "::ffff:8.8.8.8"] {
            let ip: IpAddr = allowed.parse().expect("test IP");
            assert!(!is_non_public_ip(ip), "{allowed} must be allowed");
        }
    }

    #[test]
    fn checked_resolved_addrs_rejects_private_or_mixed_answers() {
        let public: SocketAddr = "8.8.8.8:80".parse().expect("socket addr");
        let private: SocketAddr = "127.0.0.1:80".parse().expect("socket addr");
        assert_eq!(
            checked_resolved_addrs("subs.example", [public, private]),
            Err("host subs.example resolved to a non-public address".to_owned())
        );
        assert_eq!(
            checked_resolved_addrs("subs.example", Vec::new()),
            Err("host subs.example resolved to no addresses".to_owned())
        );
        assert_eq!(
            checked_resolved_addrs("subs.example", [public]),
            Ok(vec![public])
        );
    }
}
