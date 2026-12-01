use crate::response::{RequestError, Response};
use crate::util;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpStream;
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct Session {
    pub headers: BTreeMap<String, String>,
    pub cookies: std::cell::RefCell<BTreeMap<String, String>>,
    pub auth: Option<(String, String)>,
    pub timeout_ms: Option<u64>,
    pub max_redirects: usize,
}

impl Session {
    pub fn new() -> Self {
        Session {
            max_redirects: 30,
            ..Session::default()
        }
    }

    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.insert(name.into(), value.into());
        self
    }

    pub fn basic_auth(mut self, user: impl Into<String>, password: impl Into<String>) -> Self {
        self.auth = Some((user.into(), password.into()));
        self
    }

    pub fn timeout_ms(mut self, milliseconds: u64) -> Self {
        self.timeout_ms = Some(milliseconds);
        self
    }

    pub fn max_redirects(mut self, limit: usize) -> Self {
        self.max_redirects = limit;
        self
    }

    #[allow(clippy::too_many_arguments)]
    pub fn request(
        &self,
        method: &str,
        url: &str,
        params: Option<BTreeMap<String, String>>,
        json_body: Option<&Value>,
        form_body: Option<&BTreeMap<String, String>>,
        extra_headers: BTreeMap<String, String>,
        allow_redirects: bool,
    ) -> Result<Response, RequestError> {
        let url = util::join_query(url, &params.unwrap_or_default());
        let mut body: Option<Vec<u8>> = None;
        let mut content_type: Option<String> = None;
        if let Some(value) = json_body {
            body = Some(util::body_from_json(value));
            content_type = Some("application/json".to_string());
        } else if let Some(fields) = form_body {
            body = Some(util::body_from_form(fields));
            content_type = Some("application/x-www-form-urlencoded".to_string());
        }
        self.send_following_redirects(
            &url,
            method,
            body,
            content_type,
            extra_headers,
            allow_redirects,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn send_following_redirects(
        &self,
        url: &str,
        method: &str,
        body: Option<Vec<u8>>,
        content_type: Option<String>,
        extra_headers: BTreeMap<String, String>,
        allow_redirects: bool,
    ) -> Result<Response, RequestError> {
        let mut current_url = url.to_string();
        let mut current_method = method.to_string();
        let mut current_body = body;
        let mut current_content_type = content_type;
        let mut history = Vec::new();
        for _ in 0..=self.max_redirects {
            let response = self.send_once(
                &current_url,
                &current_method,
                current_body.clone(),
                current_content_type.clone(),
                extra_headers.clone(),
            )?;
            let redirect_location = if allow_redirects && is_redirect(response.status_code) {
                response
                    .headers
                    .get("location")
                    .map(|value| value.to_string())
            } else {
                None
            };
            match redirect_location {
                Some(location) => {
                    history.push(response.status_code);
                    let next_url = util::resolve_url(&current_url, &location).ok_or_else(|| {
                        RequestError::InvalidUrl(format!("{location} (from {current_url})"))
                    })?;
                    if response.status_code == 301
                        || response.status_code == 302
                        || response.status_code == 303
                    {
                        current_method = String::from("GET");
                        current_body = None;
                        current_content_type = None;
                    }
                    current_url = next_url;
                }
                None => {
                    return Ok(Response {
                        status_code: response.status_code,
                        reason: response.reason,
                        url: current_url,
                        headers: response.headers,
                        content: response.content,
                        history,
                        cookies: response.cookies,
                    });
                }
            }
        }
        Err(RequestError::TooManyRedirects {
            limit: self.max_redirects,
        })
    }

    fn send_once(
        &self,
        url: &str,
        method: &str,
        body: Option<Vec<u8>>,
        content_type: Option<String>,
        extra_headers: BTreeMap<String, String>,
    ) -> Result<RawResponse, RequestError> {
        let parsed =
            util::parse_url(url).ok_or_else(|| RequestError::InvalidUrl(url.to_string()))?;
        if parsed.scheme == "https" {
            return Err(RequestError::Connection(
                "https requires a TLS transport; use http:// or a local TLS-terminating proxy"
                    .to_string(),
            ));
        }
        let authority = format!("{}:{}", parsed.host, parsed.port);
        let stream = self.connect(&authority)?;
        let mut head = format!("{method} {} HTTP/1.1\r\n", parsed.path);
        head.push_str(&format!("host: {}\r\n", parsed.host));
        for (name, value) in &self.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        for (name, value) in &extra_headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        if let Some((user, password)) = &self.auth {
            head.push_str(&format!(
                "authorization: {}\r\n",
                util::basic_auth_header(user, password)
            ));
        }
        if let Some(cookie_header) = util::cookie_header_from(&self.cookies.borrow()) {
            head.push_str(&format!("cookie: {cookie_header}\r\n"));
        }
        let body = body.unwrap_or_default();
        if !body.is_empty() {
            let content_type = content_type.unwrap_or_else(|| "application/json".to_string());
            head.push_str(&format!("content-type: {content_type}\r\n"));
            head.push_str(&format!("content-length: {}\r\n", body.len()));
        }
        head.push_str("connection: close\r\n\r\n");

        let mut stream = stream;
        stream
            .write_all(head.as_bytes())
            .and_then(|()| stream.write_all(&body))
            .map_err(|error| RequestError::Connection(error.to_string()))?;
        self.read_response(stream, url)
    }

    fn connect(&self, authority: &str) -> Result<TcpStream, RequestError> {
        match self.timeout_ms {
            Some(milliseconds) => {
                let deadline = std::time::Instant::now() + Duration::from_millis(milliseconds);
                let addresses: Vec<_> = authority
                    .to_socket_addrs_compat()
                    .ok_or_else(|| RequestError::InvalidUrl(authority.to_string()))?;
                let mut last_error = None;
                for address in addresses {
                    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                    match TcpStream::connect_timeout(&address, remaining) {
                        Ok(stream) => return Ok(stream),
                        Err(error) => last_error = Some(error),
                    }
                }
                if deadline
                    .saturating_duration_since(std::time::Instant::now())
                    .is_zero()
                {
                    return Err(RequestError::Timeout {
                        milliseconds: self.timeout_ms.unwrap_or_default(),
                    });
                }
                Err(RequestError::Connection(
                    last_error
                        .map(|error| error.to_string())
                        .unwrap_or_else(|| "connect failed".to_string()),
                ))
            }
            None => TcpStream::connect(authority)
                .map_err(|error| RequestError::Connection(error.to_string())),
        }
    }

    fn read_response(&self, stream: TcpStream, url: &str) -> Result<RawResponse, RequestError> {
        let mut reader = BufReader::new(stream);
        let mut status_line = String::new();
        reader
            .read_line(&mut status_line)
            .map_err(|error| RequestError::Connection(error.to_string()))?;
        let mut parts = status_line.trim_end().splitn(3, ' ');
        let _version = parts.next().unwrap_or_default();
        let status_code: u16 = parts
            .next()
            .and_then(|code| code.parse().ok())
            .ok_or_else(|| RequestError::InvalidUrl(format!("malformed status for {url}")))?;
        let reason = parts.next().unwrap_or_default().to_string();

        let mut headers = BTreeMap::new();
        let mut cookies = BTreeMap::new();
        let mut content_length = 0usize;
        let mut chunked = false;
        loop {
            let mut line = String::new();
            reader
                .read_line(&mut line)
                .map_err(|error| RequestError::Connection(error.to_string()))?;
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                let name = name.trim().to_lowercase();
                let value = value.trim().to_string();
                if name == "content-length" {
                    content_length = value.parse().unwrap_or(0);
                }
                if name == "transfer-encoding" && value.to_lowercase().contains("chunked") {
                    chunked = true;
                }
                if name == "set-cookie" {
                    util::parse_set_cookie(&value, &mut cookies);
                }
                headers.insert(name, value);
            }
        }
        let content = if chunked {
            read_chunked(&mut reader)?
        } else {
            let mut data = vec![0u8; content_length];
            reader
                .read_exact(&mut data)
                .map_err(|error| RequestError::Connection(error.to_string()))?;
            data
        };
        for (name, value) in &cookies {
            self.cookies
                .borrow_mut()
                .insert(name.clone(), value.clone());
        }
        Ok(RawResponse {
            status_code,
            reason,
            headers,
            content,
            cookies,
        })
    }

    pub fn get(&self, url: &str) -> Result<Response, RequestError> {
        self.request("GET", url, None, None, None, BTreeMap::new(), true)
    }

    pub fn get_with(
        &self,
        url: &str,
        params: BTreeMap<String, String>,
    ) -> Result<Response, RequestError> {
        self.request("GET", url, Some(params), None, None, BTreeMap::new(), true)
    }

    pub fn post_json(&self, url: &str, payload: &Value) -> Result<Response, RequestError> {
        self.request(
            "POST",
            url,
            None,
            Some(payload),
            None,
            BTreeMap::new(),
            true,
        )
    }

    pub fn post_form(
        &self,
        url: &str,
        fields: &BTreeMap<String, String>,
    ) -> Result<Response, RequestError> {
        self.request("POST", url, None, None, Some(fields), BTreeMap::new(), true)
    }

    pub fn put(&self, url: &str, payload: &Value) -> Result<Response, RequestError> {
        self.request("PUT", url, None, Some(payload), None, BTreeMap::new(), true)
    }

    pub fn patch(&self, url: &str, payload: &Value) -> Result<Response, RequestError> {
        self.request(
            "PATCH",
            url,
            None,
            Some(payload),
            None,
            BTreeMap::new(),
            true,
        )
    }

    pub fn delete(&self, url: &str) -> Result<Response, RequestError> {
        self.request("DELETE", url, None, None, None, BTreeMap::new(), true)
    }

    pub fn head(&self, url: &str) -> Result<Response, RequestError> {
        self.request("HEAD", url, None, None, None, BTreeMap::new(), true)
    }
}

pub fn get(url: &str) -> Result<Response, RequestError> {
    Session::new().get(url)
}

pub fn post_json(url: &str, payload: &Value) -> Result<Response, RequestError> {
    Session::new().post_json(url, payload)
}

fn is_redirect(status_code: u16) -> bool {
    matches!(status_code, 301 | 302 | 303 | 307 | 308)
}

trait ToSocketAddrsCompat {
    fn to_socket_addrs_compat(&self) -> Option<Vec<std::net::SocketAddr>>;
}

impl ToSocketAddrsCompat for str {
    fn to_socket_addrs_compat(&self) -> Option<Vec<std::net::SocketAddr>> {
        use std::net::ToSocketAddrs;
        self.to_socket_addrs()
            .ok()
            .map(|addresses| addresses.collect())
    }
}

pub struct RawResponse {
    pub status_code: u16,
    pub reason: String,
    pub headers: BTreeMap<String, String>,
    pub content: Vec<u8>,
    pub cookies: BTreeMap<String, String>,
}

fn read_chunked(reader: &mut BufReader<TcpStream>) -> Result<Vec<u8>, RequestError> {
    let mut data = Vec::new();
    loop {
        let mut size_line = String::new();
        reader
            .read_line(&mut size_line)
            .map_err(|error| RequestError::Connection(error.to_string()))?;
        let size = usize::from_str_radix(size_line.trim(), 16)
            .map_err(|error| RequestError::Connection(format!("bad chunk size: {error}")))?;
        if size == 0 {
            let mut trailing = String::new();
            let _ = reader.read_line(&mut trailing);
            break;
        }
        let mut chunk = vec![0u8; size];
        reader
            .read_exact(&mut chunk)
            .map_err(|error| RequestError::Connection(error.to_string()))?;
        data.extend_from_slice(&chunk);
        let mut crlf = [0u8; 2];
        let _ = reader.read_exact(&mut crlf);
    }
    Ok(data)
}
