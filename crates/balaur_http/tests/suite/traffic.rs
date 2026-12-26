//! What the run's traffic log files for each request: its path, its times,
//! its bytes on the wire, and how it ended.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, Sender, channel};

use balaur_core::{App, AppConfig};
use balaur_http::{HttpCall, HttpPlugin, HttpSnapshot, HttpState};
use serde_json::Value;

const OK: &str = "HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello";

fn app_with_http(dir: &std::path::Path) -> App {
    let mut app = App::new(AppConfig::bare(dir.to_path_buf())).unwrap();
    balaur_plugin::load(&mut app, &mut HttpPlugin).unwrap();
    app.engine.insert_resource(HttpSnapshot::default());
    app
}

/// Serve one request with `response`, saying how many bytes the request took.
fn serve_counted(response: &'static str) -> (String, Receiver<usize>) {
    let (url, heard, _) = serve_held(response);
    (url, heard)
}

/// The same, answering only once the sender is dropped.
fn serve_held(response: &'static str) -> (String, Receiver<usize>, Sender<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (told, heard) = channel();
    let (hold, go) = channel::<()>();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut seen = Vec::new();
        let mut chunk = [0u8; 4096];
        while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut chunk).unwrap_or(0);
            if n == 0 {
                break;
            }
            seen.extend_from_slice(&chunk[..n]);
        }
        let _ = told.send(seen.len());
        let _ = go.recv();
        let _ = stream.write_all(response.as_bytes());
    });
    (format!("http://{addr}"), heard, hold)
}

fn get(url: &str) -> HttpCall {
    HttpCall {
        id: 0,
        method: "GET".into(),
        url: url.into(),
        headers: vec![("authorization".into(), "Bearer secret".into())],
        body: None,
        timeout: Some(5.0),
        save_to: None,
    }
}

fn request(app: &App, url: &str) -> u64 {
    let id = app.engine.next_token();
    let state = app.engine.resource::<HttpState>();
    state.borrow_mut().request(&app.engine, id, get(url));
    id
}

/// Tick until every request has woken its waiter. Wall-clock bounded:
/// network threads take real time, so the test loop has to also.
fn settle(app: &mut App) {
    for _ in 0..1000 {
        app.tick(1.0 / 60.0);
        if app.engine.resource::<HttpState>().borrow().in_flight() == 0 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("timed out waiting for the requests to end");
}

fn net(app: &App) -> Value {
    balaur_core::traffic::of(&app.engine).json()
}

#[test]
fn a_request_is_filed_with_its_path_status_and_bytes_on_the_wire() {
    let (url, request_bytes) = serve_counted(OK);
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_http(dir.path());
    request(&app, &format!("{url}/kv?key=secret&user=me"));
    settle(&mut app);
    let net = net(&app);
    let row = &net["requests"][0];
    assert_eq!(row["method"], "GET");
    assert_eq!(row["path"], "/kv?key&user");
    assert_eq!(row["status"], 200);
    assert_eq!(row["outcome"], "ok");
    assert_eq!(row["bytes_sent"], request_bytes.recv().unwrap());
    assert_eq!(row["bytes_received"], OK.len());
    let at = |key: &str| row[key].as_f64().unwrap();
    assert!(at("start_ms") <= at("send_ms") && at("send_ms") <= at("end_ms"));
    assert!(
        !net.to_string().contains("secret"),
        "a secret was filed: {net}"
    );
}

#[test]
fn requests_one_after_another_make_the_longest_chain() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_http(dir.path());
    for _ in 0..2 {
        request(&app, &serve_counted(OK).0);
        settle(&mut app);
    }
    // Held until both are sent, or a quick one ends before the next starts.
    let (first, _, hold) = serve_held(OK);
    request(&app, &first);
    request(&app, &serve_counted(OK).0);
    drop(hold);
    settle(&mut app);
    let totals = &net(&app)["totals"];
    assert_eq!(totals["requests"], 4);
    assert_eq!(totals["most_in_flight"], 2);
    assert_eq!(totals["longest_chain"]["length"], 3);
    assert_eq!(totals["bytes_received"], OK.len() * 4);
}

#[test]
fn a_cancelled_or_failed_request_says_so() {
    let (held, _keep) = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        (
            format!("http://{}", listener.local_addr().unwrap()),
            listener,
        )
    };
    let refused = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_http(dir.path());
    let id = request(&app, &held);
    request(&app, &refused);
    assert!(app.engine.resource::<HttpState>().borrow_mut().cancel(id));
    settle(&mut app);
    let rows = &net(&app)["requests"];
    assert_eq!(rows[0]["outcome"], "cancelled");
    assert_eq!(rows[1]["outcome"], "error");
    assert_eq!(rows[1]["cause"], "refused");
    assert_eq!(rows[1]["status"], Value::Null);
}
