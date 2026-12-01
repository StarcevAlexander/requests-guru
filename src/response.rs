use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub struct Response {
    pub status_code: u16,
    pub reason: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub content: Vec<u8>,
    pub history: Vec<u16>,
    pub cookies: BTreeMap<String, String>,
}

impl Response {
    pub fn ok(&self) -> bool {
        self.status_code < 400
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.content).to_string()
    }

    pub fn json(&self) -> Result<Value, serde_json::Error> {
        serde_json::from_slice(&self.content)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(&name.to_lowercase()).map(String::as_str)
    }

    pub fn raise_for_status(&self) -> Result<(), RequestError> {
        if self.status_code >= 400 {
            Err(RequestError::Http {
                status_code: self.status_code,
                reason: self.reason.clone(),
                url: self.url.clone(),
            })
        } else {
            Ok(())
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RequestError {
    Connection(String),
    Timeout {
        milliseconds: u64,
    },
    TooManyRedirects {
        limit: usize,
    },
    InvalidUrl(String),
    Http {
        status_code: u16,
        reason: String,
        url: String,
    },
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RequestError::Connection(message) => write!(f, "connection error: {message}"),
            RequestError::Timeout { milliseconds } => {
                write!(f, "request timed out after {milliseconds} ms")
            }
            RequestError::TooManyRedirects { limit } => write!(f, "too many redirects (>{limit})"),
            RequestError::InvalidUrl(url) => write!(f, "invalid url {url:?}"),
            RequestError::Http {
                status_code,
                reason,
                url,
            } => write!(f, "{status_code} {reason} for url {url:?}"),
        }
    }
}

impl std::error::Error for RequestError {}
