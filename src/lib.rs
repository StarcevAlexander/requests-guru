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
