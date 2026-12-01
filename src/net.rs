//! Small HTTP helpers on top of ureq, with the system's TLS (SChannel on
//! Windows).

use std::time::Duration;

use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::Agent;

/// An HTTP agent that reports HTTP errors as responses, not as errors. With
/// insecure, certificates are not checked (only for the game's local API,
/// which uses a self-signed one). Certificates are checked against the
/// system's trusted roots: with ureq's default (Mozilla's list) SChannel
/// rejected CommunityDragon, whose chain Windows completes with a root
/// that isn't on that list.
pub fn agent(timeout: Duration, insecure: bool) -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .disable_verification(insecure)
                .build(),
        )
        .build()
        .into()
}

/// Reads a whole response body, up to limit bytes.
pub fn body(resp: &mut ureq::http::Response<ureq::Body>, limit: u64) -> Result<Vec<u8>, String> {
    resp.body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|e| e.to_string())
}

/// GETs url and returns the body of a 200 response.
pub fn get(agent: &Agent, url: &str, user_agent: &str, limit: u64) -> Result<Vec<u8>, String> {
    let mut resp = agent
        .get(url)
        .header("User-Agent", user_agent)
        .call()
        .map_err(|e| e.to_string())?;
    if resp.status() != 200 {
        return Err(format!("HTTP {} from {url}", resp.status().as_u16()));
    }
    body(&mut resp, limit)
}

/// The first n bytes of s (at a character boundary), with "..." when cut.
pub fn truncate(s: &str, n: usize) -> String {
    if s.len() <= n {
        return s.to_string();
    }
    let mut i = n;
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    format!("{}...", &s[..i])
}
