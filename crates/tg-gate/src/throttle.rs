//! How many wrong passcodes are accepted.
//!
//! Attempts are counted before the passcode is checked, so many at once cannot slip through, and
//! given back when it was right. Only new sign-ins are held back: apps and browsers that are
//! signed in already do not pass through here, so someone guessing cannot lock them out. An
//! address that has given the right passcode before is held back by its own mistakes only, so
//! using up the total limit does not lock the owner out either.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Wrong attempts one client address may make in [`CLIENT_SPAN`].
const PER_CLIENT: u32 = 5;
const CLIENT_SPAN: Duration = Duration::from_mins(15);
/// Wrong attempts everyone together may make in [`TOTAL_SPAN`], for guesses spread over many
/// addresses.
const IN_TOTAL: u32 = 100;
const TOTAL_SPAN: Duration = Duration::from_hours(1);
/// Client addresses remembered at once; the total limit covers what does not fit.
const MAX_CLIENTS: usize = 10_000;
/// Addresses remembered for giving the right passcode.
const MAX_KNOWN: usize = 100;

#[derive(Debug, Clone, Copy)]
struct Window {
    started: Instant,
    count: u32,
    /// Somebody was held back in this window already.
    told: bool,
}

/// An attempt that is not checked, because there were too many wrong ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    /// How long to wait.
    pub wait: Duration,
    /// The first one in this window. Only this one is worth a line in the log: strangers could
    /// push everything else out of it otherwise.
    pub first: bool,
}

impl Window {
    fn new(now: Instant) -> Self {
        Self {
            started: now,
            count: 0,
            told: false,
        }
    }

    /// Turns an attempt away.
    fn hold(&mut self, now: Instant, span: Duration) -> Held {
        Held {
            wait: self.left(now, span).unwrap_or_default(),
            first: !std::mem::replace(&mut self.told, true),
        }
    }

    /// Time until the window ends; `None` when it is over.
    fn left(&self, now: Instant, span: Duration) -> Option<Duration> {
        span.checked_sub(now.saturating_duration_since(self.started))
            .filter(|d| !d.is_zero())
    }
}

#[derive(Debug, Default)]
struct State {
    clients: HashMap<IpAddr, Window>,
    total: Option<Window>,
    known: HashSet<IpAddr>,
}

/// Counts passcode attempts.
#[derive(Debug, Default)]
pub struct Throttle {
    state: Mutex<State>,
}

/// The address an attempt counts against: an IPv6 network of 64 bits belongs to one customer, so
/// it counts as one client.
fn bucket(client: IpAddr) -> IpAddr {
    match client.to_canonical() {
        IpAddr::V6(v6) => {
            let [a, b, c, d, ..] = v6.segments();
            IpAddr::V6(Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0))
        }
        v4 @ IpAddr::V4(_) => v4,
    }
}

impl Throttle {
    /// Counts an attempt by `client`.
    ///
    /// # Errors
    /// There were too many wrong ones. The passcode must not be checked then.
    pub fn attempt(&self, client: IpAddr, now: Instant) -> Result<(), Held> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let client = bucket(client);

        let mut total = state
            .total
            .filter(|w| w.left(now, TOTAL_SPAN).is_some())
            .unwrap_or_else(|| Window::new(now));
        if total.count >= IN_TOTAL && !state.known.contains(&client) {
            let held = total.hold(now, TOTAL_SPAN);
            state.total = Some(total);
            return Err(held);
        }

        let mut own = state
            .clients
            .get(&client)
            .copied()
            .filter(|w| w.left(now, CLIENT_SPAN).is_some())
            .unwrap_or_else(|| Window::new(now));
        if own.count >= PER_CLIENT {
            let held = own.hold(now, CLIENT_SPAN);
            state.clients.insert(client, own);
            return Err(held);
        }

        total.count = total.count.saturating_add(1);
        own.count += 1;
        state.total = Some(total);
        if state.clients.len() >= MAX_CLIENTS && !state.clients.contains_key(&client) {
            state
                .clients
                .retain(|_, w| w.left(now, CLIENT_SPAN).is_some());
        }
        if state.clients.len() < MAX_CLIENTS || state.clients.contains_key(&client) {
            state.clients.insert(client, own);
        }
        Ok(())
    }

    /// Gives the last attempt of `client` back: the passcode was right.
    pub fn succeeded(&self, client: IpAddr) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let client = bucket(client);
        state.clients.remove(&client);
        if state.known.len() >= MAX_KNOWN {
            state.known.clear();
        }
        state.known.insert(client);
        if let Some(total) = &mut state.total {
            total.count = total.count.saturating_sub(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn a_client_waits_after_five_wrong_attempts() {
        let t = Throttle::default();
        let start = Instant::now();
        for _ in 0..PER_CLIENT {
            assert_eq!(t.attempt(ip("192.0.2.1"), start), Ok(()));
        }
        let wait = t.attempt(ip("192.0.2.1"), start + Duration::from_mins(5));
        let held = |first| {
            Err(Held {
                wait: Duration::from_mins(10),
                first,
            })
        };
        assert_eq!(wait, held(true));
        let again = t.attempt(ip("192.0.2.1"), start + Duration::from_mins(5));
        assert_eq!(again, held(false));
        // The same client written as an IPv4-mapped address; other clients are not held back.
        assert!(t.attempt(ip("::ffff:192.0.2.1"), start).is_err());
        assert_eq!(t.attempt(ip("192.0.2.2"), start), Ok(()));
        // Trying while held back does not extend the wait.
        assert_eq!(t.attempt(ip("192.0.2.1"), start + CLIENT_SPAN), Ok(()));
    }

    #[test]
    fn a_right_passcode_clears_the_count() {
        let t = Throttle::default();
        let now = Instant::now();
        for _ in 0..50 {
            assert_eq!(t.attempt(ip("192.0.2.1"), now), Ok(()));
            t.succeeded(ip("192.0.2.1"));
        }
        assert_eq!(t.state.lock().unwrap().total.unwrap().count, 0);
    }

    #[test]
    fn one_ipv6_network_is_one_client() {
        let t = Throttle::default();
        let now = Instant::now();
        for i in 0..PER_CLIENT {
            assert_eq!(t.attempt(ip(&format!("2001:db8:1:2::{i}")), now), Ok(()));
        }
        assert!(t.attempt(ip("2001:db8:1:2:ffff::1"), now).is_err());
        assert_eq!(t.attempt(ip("2001:db8:1:3::1"), now), Ok(()));
    }

    #[test]
    fn guesses_from_many_addresses_share_a_limit() {
        let t = Throttle::default();
        let now = Instant::now();
        let client = |i: u32| IpAddr::from(std::net::Ipv4Addr::from(0x0a00_0000 + i));
        for i in 0..IN_TOTAL {
            assert_eq!(t.attempt(client(i), now), Ok(()), "{i}");
        }
        for first in [true, false] {
            let held = Held {
                wait: TOTAL_SPAN,
                first,
            };
            assert_eq!(t.attempt(client(IN_TOTAL), now), Err(held));
        }
        assert_eq!(t.attempt(client(IN_TOTAL), now + TOTAL_SPAN), Ok(()));
    }

    #[test]
    fn using_up_the_total_does_not_lock_the_owner_out() {
        let t = Throttle::default();
        let now = Instant::now();
        let owner = ip("192.0.2.1");
        assert_eq!(t.attempt(owner, now), Ok(()));
        t.succeeded(owner);
        for i in 0..IN_TOTAL {
            let other = IpAddr::from(std::net::Ipv4Addr::from(0x0a00_0000 + i));
            assert_eq!(t.attempt(other, now), Ok(()));
        }
        assert!(t.attempt(ip("192.0.2.2"), now).is_err());
        // The owner's address still has its own limit.
        for _ in 0..PER_CLIENT {
            assert_eq!(t.attempt(owner, now), Ok(()));
        }
        assert!(t.attempt(owner, now).is_err());
    }
}
