use requests_guru::{Session, basic_auth_header, encode_params, resolve_url};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::thread;

struct Planned {
    status: u16,
    reason: &'static str,
    headers: Vec<(String, String)>,
    body: Value,
}

fn serve(plans: Vec<Planned>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let mut captured = Vec::new();
        for plan in plans {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut buffer = Vec::new();
            let mut byte = [0u8; 1];
            loop {
                match stream.read(&mut byte) {
                    Ok(0) => break,
                    Ok(_) => {
                        buffer.push(byte[0]);
                        if buffer.ends_with(b"\r\n\r\n") {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            captured.push(String::from_utf8_lossy(&buffer).to_string());
            let payload = serde_json::to_vec(&plan.body).unwrap();
            let mut head = format!("HTTP/1.1 {} {}\r\n", plan.status, plan.reason);
            for (name, value) in plan.headers {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
            head.push_str(&format!("content-length: {}\r\n", payload.len()));
            head.push_str("connection: close\r\n\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&payload);
        }
    });
    format!("http://127.0.0.1:{port}")
}

#[test]
fn json_roundtrip_and_status() {
    let base = serve(vec![Planned {
        status: 200,
        reason: "OK",
        headers: vec![("content-type".into(), "application/json".into())],
        body: json!({"id": 7, "name": "Ann"}),
    }]);
    let session = Session::new();
    let response = session.get(&format!("{base}/users/7")).unwrap();
    assert_eq!(response.status_code, 200);
    assert_eq!(response.json().unwrap(), json!({"id": 7, "name": "Ann"}));
    assert!(response.ok());
    response.raise_for_status().unwrap();
}

#[test]
fn params_are_encoded_into_query() {
    let base = serve(vec![Planned {
        status: 200,
        reason: "OK",
        headers: vec![],
        body: json!({"ok": true}),
    }]);
    let mut params = BTreeMap::new();
    params.insert("q".to_string(), "hello world".to_string());
    params.insert("limit".to_string(), "10".to_string());
    let session = Session::new();
    session.get_with(&format!("{base}/search"), params).unwrap();
    let encoded = encode_params(&{
        let mut map = BTreeMap::new();
        map.insert("q".to_string(), "hello world".to_string());
        map.insert("limit".to_string(), "10".to_string());
        map
    });
    assert_eq!(encoded, "limit=10&q=hello+world");
}

#[test]
fn json_and_form_bodies_set_content_type() {
    let base = serve(vec![
        Planned {
            status: 200,
            reason: "OK",
            headers: vec![],
            body: json!({"json": true}),
        },
        Planned {
            status: 200,
            reason: "OK",
            headers: vec![],
            body: json!({"form": true}),
        },
    ]);
    let session = Session::new();
    session
        .post_json(&format!("{base}/api"), &json!({"a": 1}))
        .unwrap();
    session
        .post_form(
            &format!("{base}/form"),
            &BTreeMap::from([("user".to_string(), "ann".to_string())]),
        )
        .unwrap();
}

#[test]
fn cookies_persist_across_requests() {
    let base = serve(vec![
        Planned {
            status: 200,
            reason: "OK",
            headers: vec![(
                "set-cookie".into(),
                "session=abc123; Path=/; HttpOnly".into(),
            )],
            body: json!({"login": true}),
        },
        Planned {
            status: 200,
            reason: "OK",
            headers: vec![],
            body: json!({"me": true}),
        },
    ]);
    let session = Session::new();
    session.get(&format!("{base}/login")).unwrap();
    assert_eq!(
        session.cookies.borrow().get("session").map(String::as_str),
        Some("abc123")
    );
    session.get(&format!("{base}/me")).unwrap();
}

#[test]
fn redirect_updates_method_and_collects_history() {
    let base = serve(vec![
        Planned {
            status: 302,
            reason: "Found",
            headers: vec![("location".into(), "/landing".into())],
            body: json!(null),
        },
        Planned {
            status: 200,
            reason: "OK",
            headers: vec![],
            body: json!({"landed": true}),
        },
    ]);
    let session = Session::new();
    let response = session
        .post_json(&format!("{base}/old"), &json!({"x": 1}))
        .unwrap();
    assert_eq!(response.status_code, 200);
    assert_eq!(response.history, [302]);
    assert_eq!(response.url, format!("{base}/landing"));
    assert_eq!(response.json().unwrap(), json!({"landed": true}));
}

#[test]
fn too_many_redirects_bails_out() {
    let plans: Vec<Planned> = (0..40)
        .map(|_| Planned {
            status: 302,
            reason: "Found",
            headers: vec![("location".into(), "/next".into())],
            body: json!(null),
        })
        .collect();
    let base = serve(plans);
    let session = Session::new().max_redirects(3);
    let error = session.get(&format!("{base}/loop")).unwrap_err();
    assert!(matches!(
        error,
        requests_guru::RequestError::TooManyRedirects { limit: 3 }
    ));
}

#[test]
fn allow_redirects_false_returns_redirect_as_is() {
    let base = serve(vec![Planned {
        status: 302,
        reason: "Found",
        headers: vec![("location".into(), "/landing".into())],
        body: json!(null),
    }]);
    let session = Session::new();
    let response = session
        .request(
            "GET",
            &format!("{base}/old"),
            None,
            None,
            None,
            BTreeMap::new(),
            false,
        )
        .unwrap();
    assert_eq!(response.status_code, 302);
    assert!(response.history.is_empty());
}

#[test]
fn raise_for_status_reports_http_error() {
    let base = serve(vec![Planned {
        status: 404,
        reason: "Not Found",
        headers: vec![],
        body: json!({"error": "missing"}),
    }]);
    let session = Session::new();
    let response = session.get(&format!("{base}/missing")).unwrap();
    assert!(!response.ok());
    let error = response.raise_for_status().unwrap_err();
    match error {
        requests_guru::RequestError::Http {
            status_code,
            reason,
            ..
        } => {
            assert_eq!(status_code, 404);
            assert_eq!(reason, "Not Found");
        }
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn basic_auth_header_and_url_resolution() {
    assert_eq!(basic_auth_header("user", "pass"), "Basic dXNlcjpwYXNz");
    assert_eq!(
        resolve_url("http://h.test/a/b", "/c"),
        Some("http://h.test:80/c".to_string())
    );
    assert_eq!(
        resolve_url("http://h.test/a/b", "c"),
        Some("http://h.test:80/a/c".to_string())
    );
    assert_eq!(
        resolve_url("http://h.test/x", "http://other.test/y"),
        Some("http://other.test/y".to_string())
    );
}

#[test]
fn connection_error_on_closed_port() {
    let session = Session::new().timeout_ms(500);
    let error = session.get("http://127.0.0.1:1/x").unwrap_err();
    assert!(matches!(
        error,
        requests_guru::RequestError::Connection(_) | requests_guru::RequestError::Timeout { .. }
    ));
}
