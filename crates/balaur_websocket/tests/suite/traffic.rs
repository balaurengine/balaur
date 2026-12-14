//! What the run's traffic log files for a websocket: its handshake, every
//! frame each way with a text frame's start, and how it ended.

use std::net::TcpListener;

use balaur_core::{App, AppConfig};
use balaur_websocket::{SocketOptions, WebSocketPlugin, WebsocketSnapshot, WebsocketState};

fn app_with_websocket(dir: &std::path::Path) -> App {
    let mut app = App::new(AppConfig::bare(dir.to_path_buf())).unwrap();
    balaur_plugin::load(&mut app, &mut WebSocketPlugin).unwrap();
    app.engine.insert_resource(WebsocketSnapshot::default());
    app
}

/// An echo server for one connection, answering nothing it is not sent.
fn serve_echo() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        if let Ok((stream, _)) = listener.accept() {
            let mut connection = tungstenite::accept(stream).unwrap();
            loop {
                match connection.read() {
                    Ok(message) if message.is_text() => {
                        let _ = connection.send(message);
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
    });
    format!("ws://{addr}")
}

/// Tick until the socket's event of `kind` arrives. Wall-clock bounded:
/// network threads take real time, so the test loop has to also.
fn wait_for(app: &mut App, kind: &str) {
    for _ in 0..1000 {
        app.tick(1.0 / 60.0);
        let snapshot = app.engine.resource::<WebsocketSnapshot>();
        let heard = snapshot.borrow().events.iter().any(|event| {
            matches!(event, balaur_script::Value::Map(pairs)
                if pairs.iter().any(|(k, v)| k == "kind" && *v == balaur_script::Value::Str(kind.into())))
        });
        if heard {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("timed out waiting for `{kind}`");
}

#[test]
fn a_socket_files_its_handshake_every_frame_and_its_close() {
    let url = format!("{}/socket/websocket?vsn=2.0.0&token=secret", serve_echo());
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_with_websocket(dir.path());
    let id = app.engine.next_token();
    let state = app.engine.resource::<WebsocketState>();
    let plain = SocketOptions {
        compression: false,
        ..SocketOptions::default()
    };
    state
        .borrow_mut()
        .connect(&app.engine, id, &url, plain, None);
    wait_for(&mut app, "open");
    let join = format!(
        r#"["1","1","room:lobby","phx_join",{{"pad":"{}"}}]"#,
        "x".repeat(100)
    );
    assert!(state.borrow_mut().send_text(id, &join));
    wait_for(&mut app, "message");
    assert!(state.borrow_mut().close(id));
    wait_for(&mut app, "closed");

    let net = balaur_core::traffic::of(&app.engine).json();
    let socket = &net["sockets"][0];
    assert_eq!(socket["path"], "/socket/websocket?vsn&token");
    assert_eq!(socket["outcome"], "closed");
    assert!(socket["handshake_bytes_sent"].as_u64() > Some(0));
    assert!(socket["handshake_bytes_received"].as_u64() > Some(0));
    let frames = socket["frames"].as_array().unwrap();
    let kinds: Vec<(&str, &str)> = frames
        .iter()
        .map(|f| {
            (
                f["direction"].as_str().unwrap(),
                f["kind"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("sent", "text"),
            ("received", "text"),
            ("sent", "close"),
            ("received", "close")
        ]
    );
    let preview: String = join.chars().take(80).collect();
    assert_eq!(frames[0]["text"], preview.as_str());
    assert_eq!(frames[0]["size"], join.len());
    // A client frame carries a 4-byte mask a server's does not; a payload
    // of 126 bytes and more takes two more of length.
    assert_eq!(frames[0]["bytes"], join.len() + 4 + 4);
    assert_eq!(frames[1]["bytes"], join.len() + 4);
    assert!(
        !net.to_string().contains("secret"),
        "a secret was filed: {net}"
    );
}
