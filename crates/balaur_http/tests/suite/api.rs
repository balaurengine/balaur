//! The http plugin driven from Rust, against servers on a loopback port.
//!
//! No external network: every test binds `127.0.0.1:0` and speaks to itself,
//! so CI and offline runs behave like any other.

use std::io::{Read, Write};
use std::net::TcpListener;

use balaur_core::{App, AppConfig};
use balaur_http::{HttpCall, HttpPlugin, HttpSnapshot, HttpState};
use balaur_script::Value;

fn app_with_http(dir: &std::path::Path) -> App {
    let mut app = App::new(AppConfig::bare(dir.to_path_buf())).unwrap();
    balaur_plugin::load(&mut app, &mut HttpPlugin).unwrap();
    app.engine.insert_resource(HttpSnapshot::default());
    app
}

/// Tick until `pick` finds its event in the snapshot. Wall-clock bounded:
/// network threads take real time, so the test loop has to also.
fn wait_for<T>(app: &mut App, mut pick: impl FnMut(&HttpSnapshot) -> Option<T>) -> T {
    for _ in 0..1000 {
        app.tick(1.0 / 60.0);
        let snapshot = app.engine.resource::<HttpSnapshot>();
        let found = pick(&snapshot.borrow());
        if let Some(value) = found {
            return value;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("timed out waiting for a network event");
}

fn field<'a>(map: &'a Value, key: &str) -> Option<&'a Value> {
    match map {
        Value::Map(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

fn get_call(url: &str) -> HttpCall {
    HttpCall {
        id: 0,
        method: "GET".into(),
        url: url.into(),
        headers: Vec::new(),
        body: None,
        timeout: Some(5.0),
        save_to: None,
    }
}

/// Serve one canned HTTP/1.1 response on a fresh port, returning the url.
fn serve_one(response: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(response.as_bytes());
        }
    });
    format!("http://{addr}")
}

#[test]
fn a_response_arrives_in_the_snapshot_with_status_and_body() {
    let url = serve_one("HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello");
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_http(dir.path());
    let id = app.engine.next_token();
    {
        let state = app.engine.resource::<HttpState>();
        state.borrow_mut().request(&app.engine, id, get_call(&url));
    }
    let response = wait_for(&mut app, |snapshot| snapshot.responses.first().cloned());
    assert_eq!(
        field(&response, "request"),
        Some(&Value::Int(i64::try_from(id).unwrap()))
    );
    assert_eq!(field(&response, "status"), Some(&Value::Int(200)));
    assert_eq!(field(&response, "body"), Some(&Value::Str("hello".into())));
}

#[test]
fn an_http_error_status_is_a_response_not_an_error() {
    let url =
        serve_one("HTTP/1.1 404 Not Found\r\ncontent-length: 4\r\nconnection: close\r\n\r\ngone");
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_http(dir.path());
    {
        let state = app.engine.resource::<HttpState>();
        let id = app.engine.next_token();
        state.borrow_mut().request(&app.engine, id, get_call(&url));
    }
    let response = wait_for(&mut app, |snapshot| snapshot.responses.first().cloned());
    assert_eq!(field(&response, "status"), Some(&Value::Int(404)));
    assert_eq!(field(&response, "error"), None);
}

#[test]
fn a_failed_transfer_reports_an_error_event() {
    // Bind a port and drop the listener: connecting to it must fail fast.
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_http(dir.path());
    {
        let state = app.engine.resource::<HttpState>();
        let id = app.engine.next_token();
        state.borrow_mut().request(
            &app.engine,
            id,
            get_call(&format!("http://127.0.0.1:{port}")),
        );
    }
    let response = wait_for(&mut app, |snapshot| snapshot.responses.first().cloned());
    assert!(
        matches!(field(&response, "error"), Some(Value::Str(_))),
        "a refused connection should surface as an error event: {response:?}"
    );
    assert_eq!(field(&response, "status"), None);
}

#[test]
fn the_http_table_of_the_manifest_sets_the_default_timeout() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"t\"\nmain_scene = \"scenes/main.toml\"\n\n[http]\ntimeout_seconds = 2.5\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    std::fs::write(dir.path().join("scenes/main.toml"), "").unwrap();
    let mut app = app_with_http(dir.path());
    app.load_project().unwrap();
    let config = std::cell::RefCell::new(balaur_http::HttpConfig::from_settings(&app.engine));
    let config = config.borrow();
    assert!((config.timeout - 2.5).abs() < f64::EPSILON);
}

#[test]
fn save_to_streams_a_body_to_disk_and_reports_progress() {
    let url =
        serve_one("HTTP/1.1 200 OK\r\ncontent-length: 12\r\nconnection: close\r\n\r\npack-of-data");
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("user").join("packs").join("fr.bin");
    let mut app = app_with_http(dir.path());
    let id = app.engine.next_token();
    {
        let state = app.engine.resource::<HttpState>();
        let mut call = get_call(&url);
        call.save_to = Some(target.clone());
        state.borrow_mut().request(&app.engine, id, call);
    }
    let response = wait_for(&mut app, |snapshot| {
        snapshot
            .responses
            .iter()
            .find(|r| field(r, "status").is_some())
            .cloned()
    });
    assert_eq!(field(&response, "status"), Some(&Value::Int(200)));
    assert_eq!(field(&response, "body"), Some(&Value::Str(String::new())));
    assert_eq!(
        field(&response, "path"),
        Some(&Value::Str(target.display().to_string()))
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"pack-of-data");
    let beside: Vec<_> = std::fs::read_dir(target.parent().unwrap())
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.contains(".part"))
        .collect();
    assert!(beside.is_empty(), "the download left {beside:?} beside it");
    // The progress event landed in the same or an earlier tick's snapshot.
    let snapshot = app.engine.resource::<HttpSnapshot>();
    let progress = snapshot
        .borrow()
        .responses
        .iter()
        .find(|r| field(r, "received").is_some())
        .cloned();
    if let Some(progress) = progress {
        assert_eq!(field(&progress, "received"), Some(&Value::Int(12)));
        assert_eq!(field(&progress, "total"), Some(&Value::Int(12)));
    }
}

#[test]
fn a_miss_with_save_to_writes_nothing_and_hands_the_body_back() {
    let url =
        serve_one("HTTP/1.1 404 Not Found\r\ncontent-length: 4\r\nconnection: close\r\n\r\ngone");
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("fr.bin");
    let mut app = app_with_http(dir.path());
    {
        let state = app.engine.resource::<HttpState>();
        let id = app.engine.next_token();
        let mut call = get_call(&url);
        call.save_to = Some(target.clone());
        state.borrow_mut().request(&app.engine, id, call);
    }
    let response = wait_for(&mut app, |snapshot| snapshot.responses.first().cloned());
    assert_eq!(field(&response, "status"), Some(&Value::Int(404)));
    assert_eq!(field(&response, "body"), Some(&Value::Str("gone".into())));
    assert_eq!(field(&response, "path"), None);
    assert!(!target.exists(), "a 404 page is not the pack");
}

#[test]
fn a_cancelled_request_says_so_and_its_late_reply_is_dropped() {
    // The reply waits until the test lets it go, after the cancel.
    let (release, held) = std::sync::mpsc::channel::<()>();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let _ = held.recv();
            let reply = "HTTP/1.1 200 OK\r\ncontent-length: 4\r\nconnection: close\r\n\r\nlate";
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_http(dir.path());
    let id = app.engine.next_token();
    {
        let state = app.engine.resource::<HttpState>();
        let mut state = state.borrow_mut();
        state.request(&app.engine, id, get_call(&format!("http://{addr}")));
        assert!(state.cancel(id), "a request in flight can be cancelled");
        assert!(!state.cancel(id), "and only once");
    }
    let cancelled = wait_for(&mut app, |snapshot| snapshot.responses.first().cloned());
    assert_eq!(
        field(&cancelled, "kind"),
        Some(&Value::Str("cancelled".into()))
    );
    assert_eq!(
        field(&cancelled, "request"),
        Some(&Value::Int(i64::try_from(id).unwrap()))
    );
    release.send(()).unwrap();
    for _ in 0..40 {
        app.tick(1.0 / 60.0);
        std::thread::sleep(std::time::Duration::from_millis(5));
        let snapshot = app.engine.resource::<HttpSnapshot>();
        assert!(
            snapshot.borrow().responses.is_empty(),
            "the late reply reached the snapshot"
        );
    }
}

#[test]
fn a_long_body_reports_going_out_before_the_reply() {
    // Reads the whole body by its stated length, then answers.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut seen = Vec::new();
            let mut chunk = vec![0u8; 64 * 1024];
            let length = loop {
                let n = stream.read(&mut chunk).unwrap_or(0);
                seen.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&seen).to_lowercase();
                if let Some(end) = text.find("\r\n\r\n") {
                    let header = text.split("content-length:").nth(1).unwrap_or("0");
                    let digits: String = header
                        .trim()
                        .chars()
                        .take_while(char::is_ascii_digit)
                        .collect();
                    break end + 4 + digits.parse::<usize>().unwrap_or(0);
                }
                if n == 0 {
                    break seen.len();
                }
            };
            while seen.len() < length {
                let n = stream.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                seen.extend_from_slice(&chunk[..n]);
            }
            let reply = "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok";
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_http(dir.path());
    let id = app.engine.next_token();
    let mut call = get_call(&format!("http://{addr}"));
    call.method = "POST".into();
    call.body = Some(balaur_http::Body::Bytes(vec![b'x'; 600 * 1024]));
    {
        let state = app.engine.resource::<HttpState>();
        state.borrow_mut().request(&app.engine, id, call);
    }
    let mut kinds = Vec::new();
    for _ in 0..1000 {
        app.tick(1.0 / 60.0);
        let snapshot = app.engine.resource::<HttpSnapshot>();
        for event in &snapshot.borrow().responses {
            if let Some(Value::Str(kind)) = field(event, "kind") {
                kinds.push(kind.clone());
            }
        }
        if kinds.iter().any(|k| k == "response") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let uploads = kinds.iter().filter(|k| *k == "upload").count();
    assert!(
        uploads >= 3,
        "600 KB in 256 KB steps and the end: {kinds:?}"
    );
    assert_eq!(
        kinds.last().map(String::as_str),
        Some("response"),
        "{kinds:?}"
    );
}

#[test]
fn a_request_made_while_the_network_is_held_off_fails_offline() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_http(dir.path());
    balaur_core::network::hold(&app.engine, Some(false));
    let id = app.engine.next_token();
    {
        let state = app.engine.resource::<HttpState>();
        state
            .borrow_mut()
            .request(&app.engine, id, get_call("http://127.0.0.1:9"));
    }
    let failed = wait_for(&mut app, |snapshot| snapshot.responses.first().cloned());
    assert_eq!(field(&failed, "kind"), Some(&Value::Str("error".into())));
    assert_eq!(field(&failed, "cause"), Some(&Value::Str("offline".into())));
}

#[test]
fn a_request_in_flight_when_the_network_goes_off_fails_offline_and_its_reply_is_dropped() {
    let (release, held) = std::sync::mpsc::channel::<()>();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let _ = held.recv();
            let reply = "HTTP/1.1 200 OK\r\ncontent-length: 4\r\nconnection: close\r\n\r\nlate";
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_http(dir.path());
    let id = app.engine.next_token();
    {
        let state = app.engine.resource::<HttpState>();
        state
            .borrow_mut()
            .request(&app.engine, id, get_call(&format!("http://{addr}")));
    }
    balaur_core::network::hold(&app.engine, Some(false));
    let failed = wait_for(&mut app, |snapshot| snapshot.responses.first().cloned());
    assert_eq!(field(&failed, "cause"), Some(&Value::Str("offline".into())));
    release.send(()).unwrap();
    for _ in 0..40 {
        app.tick(1.0 / 60.0);
        std::thread::sleep(std::time::Duration::from_millis(5));
        let snapshot = app.engine.resource::<HttpSnapshot>();
        assert!(
            snapshot.borrow().responses.is_empty(),
            "the late reply reached the snapshot"
        );
    }
}
