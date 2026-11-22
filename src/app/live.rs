//! Riot's Live Client Data API, which the game serves on localhost with a
//! self-signed certificate while a match is running.

use std::time::Duration;

use ureq::tls::{TlsConfig, TlsProvider};
use ureq::Agent;

pub struct Live {
    url: String,
    http: Agent,
}

impl Live {
    pub fn new(url: &str) -> Live {
        let http = Agent::config_builder()
            .http_status_as_error(false)
            .proxy(None)
            .timeout_connect(Some(Duration::from_millis(700)))
            .timeout_global(Some(Duration::from_millis(2500)))
            // Local game server, self-signed.
            .tls_config(
                TlsConfig::builder()
                    .provider(TlsProvider::NativeTls)
                    .disable_verification(true)
                    .build(),
            )
            .max_idle_connections(2)
            .max_idle_age(Duration::from_secs(30))
            .build()
            .into();
        Live {
            url: url.into(),
            http,
        }
    }

    /// The raw allgamedata JSON, or an error when no game is running.
    pub fn fetch(&self) -> Result<Vec<u8>, String> {
        // The game closes idle connections; a request on one that was just
        // closed fails, so try once more on a new one. Not when nothing is
        // listening: no game is running, and Windows takes the whole connect
        // timeout to refuse, so a retry would only make every idle poll twice
        // as slow.
        let mut resp = match self.http.get(&self.url).call() {
            Ok(r) => r,
            Err(e) if connect_failed(&e) => return Err(e.to_string()),
            Err(_) => self.http.get(&self.url).call().map_err(|e| e.to_string())?,
        };
        if resp.status() != 200 {
            let _ = crate::net::body(&mut resp, 1 << 20);
            return Err(format!("live client: HTTP {}", resp.status().as_u16()));
        }
        crate::net::body(&mut resp, 8 << 20)
    }
}

fn connect_failed(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::Timeout(ureq::Timeout::Connect)
        | ureq::Error::ConnectionFailed
        | ureq::Error::HostNotFound => true,
        ureq::Error::Io(e) => e.kind() == std::io::ErrorKind::ConnectionRefused,
        _ => false,
    }
}
