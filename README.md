# requests-guru

**Python requests-style HTTP client for Rust** — sessions with persistent cookies, query params, JSON and form bodies, Basic auth, redirects with history (301/302/303 switch to GET, 307/308 keep the method), `raise_for_status`, `Response.json()/text()/content` and a zero-dependency HTTP/1.1 transport on `std::net`. One dependency (`serde_json`).

## Install

```toml
[dependencies]
requests-guru = "0.1"
```

## Usage

```rust
use requests_guru::{Session, RequestError};
use serde_json::json;

let session = Session::new()
    .header("accept", "application/json")
    .basic_auth("user", "pass")
    .timeout_ms(5000);

let response = session.get("http://127.0.0.1:8080/users/7")?;
let user = response.json()?;
```

## Bodies: JSON and form

```rust
session.post_json("/api", &json!({"a": 1}))?;   // application/json
session.post_form("/form", &fields)?;           // application/x-www-form-urlencoded
```

Query params are appended with `+`-style encoding (`q=hello+world`), matching `urlencode`.

## Cookies

`Set-Cookie` headers from any response (including redirects) land in the session jar and are sent back as a `Cookie` header on subsequent requests.

## Redirects

`Session` follows up to 30 redirects collecting history statuses into `response.history`; `301/302/303` downgrade the method to GET and drop the body, `307/308` keep both. `max_redirects(3)` tightens the limit; `allow_redirects=false` returns the redirect as-is.

## Errors

`RequestError::Connection/Timeout/TooManyRedirects/InvalidUrl/Http`. `response.raise_for_status()` turns 4xx/5xx into `RequestError::Http { status_code, reason, url }`.

## Transport notes

The built-in transport speaks HTTP/1.1 over plain TCP with chunked and content-length bodies and a connect deadline. `https://` URLs return a descriptive connection error — use `http://` or a local TLS-terminating proxy.

## What is verified

Integration tests against a local mock server: JSON round-trip, param encoding, both body flavors, cookie persistence across requests, redirect method switching with history, redirect-limit errors, `allow_redirects=false`, `raise_for_status` payloads, Basic auth encoding, URL resolution and connection failures.
