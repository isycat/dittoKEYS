use std::{io::Read, time::Duration};
use ureq::Agent;

/// Lists and manifests are far smaller.
const MOST_TEXT: u64 = 8 << 20;

pub(crate) struct Web(Agent);

impl Web {
    pub fn new() -> Self {
        use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
        let provider = if cfg!(any(windows, target_os = "macos")) {
            TlsProvider::NativeTls
        } else {
            TlsProvider::Rustls
        };
        Self(
            Agent::config_builder()
                .timeout_connect(Some(Duration::from_secs(15)))
                .timeout_global(Some(Duration::from_secs(120)))
                .user_agent("ditto-updates")
                .tls_config(
                    TlsConfig::builder()
                        .provider(provider)
                        .root_certs(RootCerts::PlatformVerifier)
                        .build(),
                )
                .build()
                .into(),
        )
    }

    pub fn whole(&self, url: &str) -> Result<Vec<u8>, String> {
        let reply = self.0.get(url).call().map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        reply
            .into_body()
            .into_reader()
            .take(MOST_TEXT)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        Ok(bytes)
    }

    /// `length` bytes from `at`.
    pub fn part(&self, url: &str, at: u64, length: u64) -> Result<Vec<u8>, String> {
        let reply = self
            .0
            .get(url)
            .header("Range", format!("bytes={at}-{}", at + length - 1))
            .call()
            .map_err(|e| e.to_string())?;
        if reply.status() != 206 {
            return Err(format!(
                "no part of the file was given ({})",
                reply.status()
            ));
        }
        let mut bytes = Vec::new();
        reply
            .into_body()
            .into_reader()
            .take(length)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 != length {
            return Err("the download was cut off".into());
        }
        Ok(bytes)
    }
}
