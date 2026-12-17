//! Alle Netzzugriffe laufen hier durch. Die Seiten antworten auf einfache
//! HTTP-Anfragen, deshalb braucht der Katalog keinen Browser.

use std::sync::Arc;
use std::time::Duration;

use scraper::Html;

use super::errors::{AppError, AppResult};

pub const UA: &str = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 \
(KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36";

type TransportFn = Arc<dyn Fn(&str) -> AppResult<String> + Send + Sync>;

/// HTTP-Client mit Cookies und einer Test-Schnittstelle: Ein Transport kann
/// Server-Antworten aus gespeicherten Seiten liefern.
#[derive(Clone)]
pub struct Net {
    agent: ureq::Agent,
    transport: Option<TransportFn>,
}

impl Net {
    pub fn http() -> Net {
        let jar = cookie_store::CookieStore::default();
        let agent = ureq::AgentBuilder::new()
            .cookie_store(jar)
            .timeout_connect(Duration::from_secs(20))
            .timeout_read(Duration::from_secs(40))
            .timeout_write(Duration::from_secs(40))
            .timeout(Duration::from_secs(60))
            .redirects(10)
            .user_agent(UA)
            .build();
        Net {
            agent,
            transport: None,
        }
    }

    /// Test-Schnittstelle: Ein Leser beantwortet Server-Aufrufe aus gespeicherten Seiten.
    pub fn with_transport(
        f: impl Fn(&str) -> AppResult<String> + Send + Sync + 'static,
    ) -> Net {
        Net {
            agent: Net::http().agent,
            transport: Some(Arc::new(f)),
        }
    }

    pub fn text(&self, url: &str, referer: Option<&str>) -> AppResult<String> {
        if let Some(transport) = &self.transport {
            return transport(url);
        }
        let mut req = self
            .agent
            .get(url)
            .set("User-Agent", UA)
            .set(
                "Accept",
                "text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.8",
            )
            .set("Accept-Language", "de-DE,de;q=0.9,en;q=0.6")
            .set("Upgrade-Insecure-Requests", "1");
        if let Some(r) = referer {
            req = req.set("Referer", r);
        }
        let resp = req.call().map_err(|e| map_ureq(e, url))?;
        resp.into_string()
            .map_err(|e| AppError::Other(e.to_string()))
    }

    pub fn doc(&self, url: &str, referer: Option<&str>) -> AppResult<Html> {
        let text = self.text(url, referer)?;
        Ok(Html::parse_document(&text))
    }

    /// Lädt binäre Daten (z. B. Poster) herunter.
    pub fn bytes(&self, url: &str, referer: Option<&str>) -> AppResult<Vec<u8>> {
        let mut req = self
            .agent
            .get(url)
            .set("User-Agent", UA)
            .set(
                "Accept",
                "image/avif,image/webp,image/png,image/jpeg,*/*;q=0.8",
            )
            .set("Accept-Language", "de-DE,de;q=0.9,en;q=0.6");
        if let Some(r) = referer {
            req = req.set("Referer", r);
        }
        let resp = req.call().map_err(|e| map_ureq(e, url))?;
        const MAX_BYTES: u64 = 25 * 1024 * 1024;
        let mut buf = Vec::new();
        use std::io::Read;
        resp.into_reader()
            .take(MAX_BYTES + 1)
            .read_to_end(&mut buf)
            .map_err(|e| AppError::Other(e.to_string()))?;
        if buf.len() as u64 > MAX_BYTES {
            return Err(AppError::msg("Die Datei ist zu groß."));
        }
        Ok(buf)
    }

    /// Folgt der Antwortkette und meldet die letzte Adresse, auf die sich Hoster verlassen.
    pub fn follow(&self, url: &str, referer: Option<&str>) -> AppResult<(String, String)> {
        if let Some(transport) = &self.transport {
            let body = transport(url)?;
            return Ok((url.to_string(), body));
        }
        let mut req = self
            .agent
            .get(url)
            .set("User-Agent", UA)
            .set(
                "Accept",
                "text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.8",
            )
            .set("Accept-Language", "de-DE,de;q=0.9,en;q=0.6")
            .set("Upgrade-Insecure-Requests", "1");
        if let Some(r) = referer {
            req = req.set("Referer", r);
        }
        let resp = req.call().map_err(|e| map_ureq(e, url))?;
        let final_url = resp.get_url().to_string();
        let body = resp
            .into_string()
            .map_err(|e| AppError::Other(e.to_string()))?;
        Ok((final_url, body))
    }

    pub fn post_json(
        &self,
        url: &str,
        body: &str,
        referer: Option<&str>,
        csrf: Option<&str>,
    ) -> AppResult<String> {
        if let Some(transport) = &self.transport {
            return transport(url);
        }
        let mut req = self
            .agent
            .post(url)
            .set("User-Agent", UA)
            .set("Accept", "application/json, text/plain, */*")
            .set("Content-Type", "application/json")
            .set("Accept-Language", "de-DE,de;q=0.9")
            .set("X-Requested-With", "XMLHttpRequest");
        if let Some(r) = referer {
            req = req.set("Referer", r);
        }
        if let Some(c) = csrf {
            req = req.set("X-CSRF-TOKEN", c);
        }
        let resp = req
            .send_string(body)
            .map_err(|e| map_ureq(e, url))?;
        resp.into_string()
            .map_err(|e| AppError::Other(e.to_string()))
    }

    /// Macht einen Link absolut und entschlüsselt HTML-Zeichen.
    pub fn absolute(base: &str, href: Option<&str>) -> Option<String> {
        let raw = href?.trim();
        if raw.is_empty() {
            return None;
        }
        let h = unescape_html(raw);
        let h = h.trim();
        if h.starts_with("http://") || h.starts_with("https://") {
            return Some(h.to_string());
        }
        if let Some(rest) = h.strip_prefix("//") {
            return Some(format!("https:{rest}"));
        }
        url::Url::parse(base)
            .ok()
            .and_then(|b| b.join(h).ok())
            .map(|u| u.to_string())
    }
}

pub fn unescape_html(s: &str) -> String {
    let fragment = Html::parse_fragment(s);
    let text: String = fragment.root_element().text().collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.trim().is_empty() {
        s.to_string()
    } else {
        text
    }
}

fn map_ureq(err: ureq::Error, url: &str) -> AppError {
    match err {
        ureq::Error::Status(code, _) => AppError::Http {
            code,
            url: url.to_string(),
        },
        ureq::Error::Transport(t) => {
            let msg = t.message().unwrap_or("").to_lowercase();
            if msg.contains("certificate") || msg.contains("tls") || msg.contains("ssl") {
                return AppError::Ssl;
            }
            if msg.contains("timed out") || msg.contains("timeout") {
                return AppError::Timeout;
            }
            match t.kind() {
                ureq::ErrorKind::Dns => AppError::NoNet,
                ureq::ErrorKind::ConnectionFailed => AppError::Connect,
                ureq::ErrorKind::Io => {
                    if let Some(io) = std::error::Error::source(&t)
                        .and_then(|s| s.downcast_ref::<std::io::Error>())
                    {
                        match io.kind() {
                            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => {
                                AppError::Timeout
                            }
                            std::io::ErrorKind::ConnectionRefused
                            | std::io::ErrorKind::ConnectionReset
                            | std::io::ErrorKind::ConnectionAborted => AppError::Connect,
                            _ => AppError::Other(t.to_string()),
                        }
                    } else {
                        AppError::Other(t.to_string())
                    }
                }
                _ => AppError::Other(t.to_string()),
            }
        }
    }
}
