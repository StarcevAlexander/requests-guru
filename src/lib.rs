//! requests-style HTTP sessions over a zero-dependency HTTP/1.1
//! transport: GET/POST JSON and forms, headers, cookies, timeouts and
//! typed errors.
//!
//! ```no_run
//! use requests_guru::{get, post_json};
//! use serde_json::json;
//!
//! let response = get("https://example.org/api")?;
//! assert!(response.status_code == 200);
//!
//! let created = post_json("https://example.org/api/items", &json!({"name": "item"}))?;
//! assert_eq!(created.status_code, 200);
//! # Ok::<(), requests_guru::RequestError>(())
//! ```

pub mod response;
pub mod session;
pub mod util;

pub use response::{RequestError, Response};
pub use session::{Session, get, post_json};
pub use util::{
    base64_encode, basic_auth_header, decode, encode, encode_form, encode_params, join_query,
    parse_set_cookie, parse_url, resolve_url,
};

pub type Value = serde_json::Value;
pub type Params = std::collections::BTreeMap<String, String>;
