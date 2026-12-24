//! Certificate fingerprints the user accepted, scoped to one service and one host.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

use au_contracts::platform::Service;

/// Accepted leaf-certificate fingerprints.
///
/// A source's `certificateSha256` option is accepted with `accept(Service::Source(id), host, sha256)`, where
/// `host` is the host of the source's address. The rules are shared with `Net` and with the TLS configuration it
/// lends to other connection types, such as the web sockets of the connect feature.
#[derive(Default)]
pub struct CertificateRules {
    accepted: Mutex<BTreeMap<Service, BTreeMap<String, BTreeSet<String>>>>,
}

impl CertificateRules {
    pub fn new() -> Self {
        Self::default()
    }

    /// Accepts this exact SHA-256 fingerprint for `service` on `host`, and no other host.
    ///
    /// Colons, whitespace and letter case in the fingerprint are ignored.
    pub fn accept(&self, service: Service, host: &str, sha256: &str) {
        let host = normalize_host(host);
        let fingerprint = normalize_fingerprint(sha256);
        if host.is_empty() || fingerprint.is_empty() {
            return;
        }
        lock(&self.accepted)
            .entry(service)
            .or_default()
            .entry(host)
            .or_default()
            .insert(fingerprint);
    }

    /// Forgets a fingerprint that was accepted before.
    pub fn revoke(&self, service: &Service, host: &str, sha256: &str) {
        let host = normalize_host(host);
        let fingerprint = normalize_fingerprint(sha256);
        let mut accepted = lock(&self.accepted);
        let Some(hosts) = accepted.get_mut(service) else {
            return;
        };
        let Some(fingerprints) = hosts.get_mut(&host) else {
            return;
        };
        fingerprints.remove(&fingerprint);
        let empty = fingerprints.is_empty();
        if empty {
            hosts.remove(&host);
            if hosts.is_empty() {
                accepted.remove(service);
            }
        }
    }

    /// Whether `service` accepts this fingerprint for `host`.
    pub fn accepts(&self, service: &Service, host: &str, sha256: &str) -> bool {
        let host = normalize_host(host);
        let fingerprint = normalize_fingerprint(sha256);
        lock(&self.accepted)
            .get(service)
            .and_then(|hosts| hosts.get(&host))
            .is_some_and(|fingerprints| fingerprints.contains(&fingerprint))
    }
}

impl fmt::Debug for CertificateRules {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CertificateRules(***)")
    }
}

fn normalize_host(host: &str) -> String {
    let host = host.trim();
    let host = host
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(host);
    host.trim_end_matches('.').to_ascii_lowercase()
}

fn normalize_fingerprint(value: &str) -> String {
    value
        .chars()
        .filter(|character| *character != ':' && !character.is_ascii_whitespace())
        .map(|character| character.to_ascii_lowercase())
        .collect()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
