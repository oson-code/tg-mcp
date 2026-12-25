//! Which client a request comes from.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::extract::{ConnectInfo, Request};

/// The client's address: the peer of the connection or, behind the user's own reverse proxy
/// (`trust_proxy`), the address that proxy added to `X-Forwarded-For`. Only the last entry is
/// believed: the ones before it are whatever the client sent.
///
/// Requests without a known address share one, so they are limited together.
#[must_use]
pub fn client_ip(request: &Request, trust_proxy: bool) -> IpAddr {
    let forwarded = || {
        let last = request
            .headers()
            .get_all("x-forwarded-for")
            .iter()
            .next_back()?;
        let last = last.to_str().ok()?.rsplit(',').next()?.trim();
        last.parse::<IpAddr>().ok()
    };
    let peer = || {
        request
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| addr.ip())
    };
    trust_proxy
        .then(forwarded)
        .flatten()
        .or_else(peer)
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;

    use super::*;

    fn request(forwarded: &[&str]) -> Request {
        let mut builder = Request::builder().uri("/");
        for value in forwarded {
            builder = builder.header("x-forwarded-for", *value);
        }
        let mut request = builder.body(Body::empty()).unwrap();
        let peer: SocketAddr = "172.18.0.2:5000".parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        request
    }

    #[test]
    fn forwarded_addresses_count_only_behind_a_trusted_proxy() {
        let peer: IpAddr = "172.18.0.2".parse().unwrap();
        let real: IpAddr = "203.0.113.9".parse().unwrap();
        assert_eq!(client_ip(&request(&["203.0.113.9"]), false), peer);
        assert_eq!(client_ip(&request(&["203.0.113.9"]), true), real);
        // What the client made up comes first and is ignored.
        assert_eq!(client_ip(&request(&["1.1.1.1, 203.0.113.9"]), true), real);
        assert_eq!(client_ip(&request(&["1.1.1.1", "203.0.113.9"]), true), real);
        assert_eq!(client_ip(&request(&["unknown"]), true), peer);
        assert_eq!(client_ip(&request(&[]), true), peer);
        let bare = Request::builder().uri("/").body(Body::empty()).unwrap();
        assert_eq!(client_ip(&bare, true), IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    }
}
