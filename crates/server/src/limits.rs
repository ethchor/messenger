//! Rate limits for the calls anyone can make without signing in: signing up,
//! looking people up, claiming their key packages, and collecting a link
//! bundle. They're kept in memory only, per client address (an IPv6 address
//! by its /64, which one machine usually has whole), hashed under a key made
//! at start, so no address is kept as it is.
//!
//! Behind a reverse proxy (the Cloudflare Tunnel or Caddy) every connection
//! comes from the proxy, so the client's own address is taken from the header
//! the proxy sets. The header is believed only on a connection from a private
//! or loopback address, so someone connecting directly can't pose as someone
//! else.
//!
//! Separately, each device's one-time key packages can only be claimed so
//! fast, by anyone; past that, claims get its last-resort package, which isn't
//! used up. So nobody can run someone's key packages out faster than their
//! device tops them up (the core keeps 20, and tops up below 8 when it checks,
//! every six hours). And each account can open only so many rooms for calls.

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    extract::{ConnectInfo, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use hmac::{Hmac, Mac};
use messenger_protocol::api::error_code;
use sha2::Sha256;

use crate::{ApiError, AppState};

/// What a limit is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    /// Signing up, and moving an account with its recovery key.
    SignUp,
    /// Looking someone up: their directory entry or their devices.
    Directory,
    /// Claiming key packages, to add people to a chat.
    Claim,
    /// Collecting a link bundle, which a new device asks for every 2 s while
    /// it waits.
    Link,
    /// Joining a call, or asking whether it's still going.
    Call,
    /// Opening a room for a call, per account.
    NewCall,
    /// Claims of one device's one-time key packages, from everyone together.
    OneTimeKeyPackage,
}

impl Kind {
    /// How many may come at once, and how often one more is allowed.
    fn rule(self) -> (f64, Duration) {
        match self {
            Kind::SignUp => (10.0, Duration::from_secs(6 * 60)),
            Kind::Directory => (60.0, Duration::from_secs(2)),
            Kind::Claim => (60.0, Duration::from_secs(60)),
            Kind::Link => (60.0, Duration::from_secs(1)),
            Kind::Call => (60.0, Duration::from_secs(2)),
            // 10 at once and 20 more over an hour: at most 30 in any hour.
            Kind::NewCall => (10.0, Duration::from_secs(3 * 60)),
            Kind::OneTimeKeyPackage => (6.0, Duration::from_secs(30 * 60)),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: f64,
    at: Instant,
}

impl Bucket {
    fn refilled(&self, kind: Kind, now: Instant) -> f64 {
        let (burst, every) = kind.rule();
        (self.tokens + now.saturating_duration_since(self.at).as_secs_f64() / every.as_secs_f64()).min(burst)
    }
}

/// Past this many, idle buckets are dropped first; if that isn't enough, new
/// clients go unlimited rather than the server's memory growing without end.
const MAX_BUCKETS: usize = 100_000;

type Buckets = HashMap<(Kind, [u8; 16]), Bucket>;

pub(crate) struct Limits {
    enabled: bool,
    key: [u8; 32],
    buckets: Mutex<Buckets>,
}

impl Limits {
    pub(crate) fn new(enabled: bool) -> anyhow::Result<Self> {
        let mut key = [0u8; 32];
        getrandom::fill(&mut key).map_err(|_| anyhow::anyhow!("no randomness"))?;
        Ok(Self { enabled, key, buckets: Mutex::new(HashMap::new()) })
    }

    fn id(&self, who: &[u8]) -> [u8; 16] {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&self.key).expect("HMAC takes any key length");
        mac.update(who);
        let mut id = [0u8; 16];
        id.copy_from_slice(&mac.finalize().into_bytes()[..16]);
        id
    }

    /// Takes one go from `who`'s allowance for `kind`, or says how long until
    /// the next one.
    fn take(&self, kind: Kind, who: &[u8], now: Instant) -> Result<(), Duration> {
        if !self.enabled {
            return Ok(());
        }
        let id = (kind, self.id(who));
        let Ok(mut buckets) = self.buckets.lock() else {
            return Ok(());
        };
        if buckets.len() >= MAX_BUCKETS && !buckets.contains_key(&id) {
            prune(&mut buckets, now);
            if buckets.len() >= MAX_BUCKETS {
                return Ok(());
            }
        }
        let (burst, every) = kind.rule();
        let bucket = buckets.entry(id).or_insert(Bucket { tokens: burst, at: now });
        bucket.tokens = bucket.refilled(kind, now);
        bucket.at = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            Ok(())
        } else {
            Err(every.mul_f64(1.0 - bucket.tokens))
        }
    }

    /// Whether one of this device's one-time key packages may go out now. If
    /// not, the claim gets its last-resort package.
    pub(crate) fn one_time_key_package(&self, device_id: &[u8]) -> bool {
        self.take(Kind::OneTimeKeyPackage, device_id, Instant::now()).is_ok()
    }

    /// Whether this account may open a room for a call now, or how long until
    /// it may.
    pub(crate) fn new_call(&self, account_id: &[u8]) -> Result<(), Duration> {
        self.take(Kind::NewCall, account_id, Instant::now())
    }

    /// Forgets the clients that have their whole allowance back.
    pub(crate) fn prune(&self, now: Instant) {
        if let Ok(mut buckets) = self.buckets.lock() {
            prune(&mut buckets, now);
        }
    }
}

fn prune(buckets: &mut Buckets, now: Instant) {
    buckets.retain(|(kind, _), bucket| bucket.refilled(*kind, now) < kind.rule().0);
}

/// Middleware: refuses the request with 429 when its client is over the limit
/// for `kind`.
pub(crate) async fn limit(
    State((state, kind)): State<(Arc<AppState>, Kind)>,
    request: Request,
    next: Next,
) -> Response {
    let peer = request.extensions().get::<ConnectInfo<SocketAddr>>().map(|info| info.0.ip());
    if let Some(ip) = client_ip(request.headers(), peer) {
        if let Err(wait) = state.limits.take(kind, &address_key(ip), Instant::now()) {
            return too_many(wait);
        }
    }
    next.run(request).await
}

fn too_many(wait: Duration) -> Response {
    let seconds = (wait.as_secs_f64().ceil() as u64).max(1);
    let mut response = ApiError::new(
        StatusCode::TOO_MANY_REQUESTS,
        error_code::RATE_LIMITED,
        format!("too many requests from this network; try again in {seconds} s"),
    )
    .into_response();
    if let Ok(value) = HeaderValue::from_str(&seconds.to_string()) {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    response
}

/// The client's address: the connection's own, or, on a connection from a
/// proxy on this machine or its private network, the one the proxy names.
/// None without a connection address (a router called directly, in tests).
fn client_ip(headers: &HeaderMap, peer: Option<IpAddr>) -> Option<IpAddr> {
    let peer = peer?;
    if !is_local(peer) {
        return Some(peer);
    }
    // Cloudflare sets this to the address that reached it.
    let cloudflare = headers.get("cf-connecting-ip").and_then(|value| parse_ip(value.to_str().ok()?));
    // Caddy replaces what clients send here with their address; Cloudflare
    // adds theirs at the end. So the last entry is the one to believe.
    let forwarded = || {
        let last = headers.get_all("x-forwarded-for").iter().next_back()?;
        parse_ip(last.to_str().ok()?.rsplit(',').next()?)
    };
    Some(cloudflare.or_else(forwarded).unwrap_or(peer))
}

fn parse_ip(text: &str) -> Option<IpAddr> {
    let text = text.trim();
    text.parse::<IpAddr>().ok().or_else(|| text.parse::<SocketAddr>().ok().map(|socket| socket.ip()))
}

/// Loopback, private and link-local addresses: where a proxy in front of the
/// server connects from.
fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_local(IpAddr::V4(v4)),
            None => {
                let first = v6.segments()[0];
                v6.is_loopback() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
            }
        },
    }
}

/// What a client is counted by: an IPv4 address whole, an IPv6 address by its
/// /64.
fn address_key(ip: IpAddr) -> Vec<u8> {
    match ip {
        IpAddr::V4(v4) => [&[4u8][..], &v4.octets()].concat(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => address_key(IpAddr::V4(v4)),
            None => [&[6u8][..], &v6.octets()[..8]].concat(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
        }
        map
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn a_burst_then_one_more_each_interval() {
        let limits = Limits::new(true).unwrap();
        let start = Instant::now();
        for _ in 0..10 {
            limits.take(Kind::SignUp, b"a", start).unwrap();
        }
        let wait = limits.take(Kind::SignUp, b"a", start).unwrap_err();
        assert_eq!(wait, Duration::from_secs(6 * 60));
        // Others have their own allowance.
        limits.take(Kind::SignUp, b"b", start).unwrap();
        // So does the same client for another kind of call.
        limits.take(Kind::Directory, b"a", start).unwrap();

        let later = start + Duration::from_secs(6 * 60);
        limits.take(Kind::SignUp, b"a", later).unwrap();
        assert!(limits.take(Kind::SignUp, b"a", later).is_err());
        // Half an interval on, the wait is the other half.
        let wait = limits.take(Kind::SignUp, b"a", later + Duration::from_secs(3 * 60)).unwrap_err();
        assert_eq!(wait.as_secs(), 3 * 60);
    }

    #[test]
    fn switched_off_nothing_is_limited() {
        let limits = Limits::new(false).unwrap();
        let now = Instant::now();
        for _ in 0..1000 {
            limits.take(Kind::SignUp, b"a", now).unwrap();
        }
        assert!(limits.buckets.lock().unwrap().is_empty());
    }

    #[test]
    fn one_time_key_packages_go_slowly() {
        let limits = Limits::new(true).unwrap();
        let taken = (0..20).filter(|_| limits.one_time_key_package(b"device")).count();
        assert_eq!(taken, 6);
        assert!(limits.one_time_key_package(b"another device"));
    }

    #[test]
    fn an_account_opens_at_most_30_rooms_an_hour() {
        let limits = Limits::new(true).unwrap();
        let start = Instant::now();
        // One try a second, for an hour.
        let opened =
            (0..3600).filter(|s| limits.take(Kind::NewCall, b"a", start + Duration::from_secs(*s)).is_ok()).count();
        assert!((29..=30).contains(&opened), "{opened}");
    }

    #[test]
    fn clients_with_their_allowance_back_are_forgotten() {
        let limits = Limits::new(true).unwrap();
        let start = Instant::now();
        limits.take(Kind::Directory, b"a", start).unwrap();
        limits.take(Kind::SignUp, b"b", start).unwrap();
        limits.prune(start + Duration::from_secs(2));
        // The directory call has come back; the sign-up hasn't yet.
        assert_eq!(limits.buckets.lock().unwrap().len(), 1);
        limits.prune(start + Duration::from_secs(6 * 60));
        assert!(limits.buckets.lock().unwrap().is_empty());
    }

    #[test]
    fn addresses_are_kept_only_hashed() {
        let limits = Limits::new(true).unwrap();
        let key = address_key(ip("203.0.113.7"));
        limits.take(Kind::Directory, &key, Instant::now()).unwrap();
        let buckets = limits.buckets.lock().unwrap();
        let (_, id) = buckets.keys().next().unwrap();
        assert!(!id.windows(4).any(|w| w == [203, 0, 113, 7]));
    }

    #[test]
    fn a_direct_connection_is_taken_at_its_word() {
        let spoofed = headers(&[("cf-connecting-ip", "198.51.100.1"), ("x-forwarded-for", "198.51.100.2")]);
        assert_eq!(client_ip(&spoofed, Some(ip("203.0.113.7"))), Some(ip("203.0.113.7")));
        assert_eq!(client_ip(&spoofed, Some(ip("2001:db8::1"))), Some(ip("2001:db8::1")));
        assert_eq!(client_ip(&spoofed, None), None);
    }

    #[test]
    fn behind_a_proxy_the_client_is_the_one_it_names() {
        let proxy = Some(ip("172.18.0.3"));
        let cloudflare =
            headers(&[("cf-connecting-ip", "198.51.100.1"), ("x-forwarded-for", "10.0.0.9, 198.51.100.1")]);
        assert_eq!(client_ip(&cloudflare, proxy), Some(ip("198.51.100.1")));
        // Caddy: the last entry is the one it added.
        let caddy = headers(&[("x-forwarded-for", "192.0.2.66, 198.51.100.2")]);
        assert_eq!(client_ip(&caddy, proxy), Some(ip("198.51.100.2")));
        let lines = headers(&[("x-forwarded-for", "192.0.2.66"), ("x-forwarded-for", "198.51.100.3")]);
        assert_eq!(client_ip(&lines, proxy), Some(ip("198.51.100.3")));
        assert_eq!(client_ip(&headers(&[("x-forwarded-for", "[2001:db8::5]:443")]), proxy), Some(ip("2001:db8::5")));
        // Nothing usable named: the proxy itself.
        assert_eq!(client_ip(&headers(&[("x-forwarded-for", "nonsense")]), proxy), proxy);
        assert_eq!(client_ip(&HeaderMap::new(), Some(ip("::1"))), Some(ip("::1")));
        assert_eq!(client_ip(&cloudflare, Some(ip("fd00::2"))), Some(ip("198.51.100.1")));
        assert_eq!(client_ip(&cloudflare, Some(ip("::ffff:127.0.0.1"))), Some(ip("198.51.100.1")));
    }

    #[test]
    fn an_ipv6_client_is_counted_by_its_64() {
        assert_eq!(address_key(ip("2001:db8:1:2::1")), address_key(ip("2001:db8:1:2:ffff::9")));
        assert_ne!(address_key(ip("2001:db8:1:2::1")), address_key(ip("2001:db8:1:3::1")));
        assert_eq!(address_key(ip("::ffff:198.51.100.1")), address_key(ip("198.51.100.1")));
        assert_ne!(address_key(ip("198.51.100.1")), address_key(ip("198.51.100.2")));
    }
}
