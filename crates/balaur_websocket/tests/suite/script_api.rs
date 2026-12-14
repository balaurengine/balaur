//! The websocket bindings called the way a game calls them: from a script,
//! through `balaur::standard_app` — the same wiring a shipped game boots.
//!
//! One app boot per scenario; booting an app dominates the cost.

use std::net::TcpListener;

use balaur_testkit::run_until;

/// An echo server for one websocket connection on a fresh port.
fn serve_echo() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        if let Ok((stream, _)) = listener.accept() {
            let mut connection = tungstenite::accept(stream).unwrap();
            loop {
                match connection.read() {
                    Ok(message) if message.is_text() || message.is_binary() => {
                        let _ = connection.send(message);
                    }
                    // Reading through the close frame lets tungstenite flush
                    // its ack before the stream drops; breaking on Ok(Close)
                    // resets the client mid-handshake instead.
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
    });
    format!("ws://{addr}")
}

// A round trip through the default `on_websocket_event` handler.
#[test]
fn a_script_opens_echoes_and_closes() {
    let echo = serve_echo();
    let source = format!(
        r#"
pub class Scenario {{ node: Node, socket: int }}
impl Scenario {{
    pub fn init() {{
        self.socket = websocket::connect(self.node, "{echo}");
    }}

    pub fn on_websocket_event(e: any) {{
        let kind = e["kind"].as_str();
        if kind == "open" {{
            websocket::send_text(self.socket, "ping");
        }} else if kind == "message" {{
            let text = e["text"];
            log::info("echoed {{text}}");
            websocket::close(self.socket);
        }} else if kind == "closed" {{
            log::info("echo-closed");
        }}
    }}
}}
"#
    );
    run_until(&source, &["echoed ping", "echo-closed"]);
}

#[test]
fn stats_hand_a_script_its_sockets_and_their_frames() {
    let echo = serve_echo();
    let source = format!(
        r#"
pub class Scenario {{ node: Node, socket: int }}
impl Scenario {{
    pub fn init() {{
        self.socket = websocket::connect(self.node, "{echo}/socket?token=abc");
    }}

    pub fn on_websocket_event(e: any) {{
        let kind = e["kind"].as_str();
        if kind == "open" {{
            websocket::send_text(self.socket, "hello");
        }} else if kind == "message" {{
            let row = websocket::stats()[0];
            let path = row.path;
            let outcome = row.outcome;
            let frame = row.frames[0];
            let direction = frame.direction;
            let text = frame.text;
            let counted = row.frames_sent;
            log::info("stats {{path}} {{outcome}} {{direction}} {{text}} {{counted}}");
        }}
    }}
}}
"#
    );
    run_until(&source, &["stats /socket?token open sent hello 1"]);
}

#[test]
fn a_value_sent_as_json_comes_back_parsed() {
    let echo = serve_echo();
    let source = format!(
        r#"
pub class Scenario {{ node: Node, socket: int }}
impl Scenario {{
    pub fn init() {{
        self.socket = websocket::connect(self.node, "{echo}", websocket::ConnectOptions {{ parse_json: true }});
    }}

    pub fn on_websocket_event(e: any) {{
        let kind = e["kind"].as_str();
        if kind == "open" {{
            websocket::send_json(self.socket, {{ "name": "café", "n": 3 }});
        }} else if kind == "message" {{
            let name = e["json"]["name"];
            let text = e["text"] == nil;
            log::info("json {{name}} {{text}}");
            websocket::close(self.socket);
        }} else if kind == "closed" {{
            log::info("json-closed");
        }}
    }}
}}
"#
    );
    run_until(&source, &["json café true", "json-closed"]);
}

#[test]
fn a_script_sends_and_receives_a_binary_frame() {
    let echo = serve_echo();
    let source = format!(
        r#"
pub class Scenario {{ node: Node, socket: int }}
impl Scenario {{
    pub fn init() {{
        self.socket = websocket::connect(self.node, "{echo}");
    }}

    pub fn on_websocket_event(e: any) {{
        let kind = e["kind"].as_str();
        if kind == "open" {{
            // 0, 255, 16, 254
            websocket::send_bytes(self.socket, encoding::from_base64("AP8Q/g=="));
        }} else if kind == "binary" {{
            let count = e["bytes"].len();
            log::info("binary {{count}}");
            websocket::close(self.socket);
        }} else if kind == "closed" {{
            log::info("binary-closed");
        }}
    }}
}}
"#
    );
    run_until(&source, &["binary 4", "binary-closed"]);
}

// `connect`'s id resumes a waiting script with the `open` event, and with
// the `error` event when nothing listens.
#[test]
fn a_script_awaits_connect_until_it_opens_or_fails() {
    let echo = serve_echo();
    let nothing = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("ws://{}", listener.local_addr().unwrap())
    };
    let source = format!(
        r#"
pub class Scenario {{ node: Node }}
impl Scenario {{
    pub async fn init() {{
        let socket = websocket::connect(self.node, "{echo}");
        let opened = await task::wait(socket);
        let kind = opened["kind"];
        log::info("awaited {{kind}}");
        websocket::close(socket);
        let refused = await task::wait(websocket::connect(self.node, "{nothing}"));
        let why = refused["kind"];
        log::info("refused {{why}}");
    }}

    pub fn on_websocket_event(e: any) {{}}
}}
"#
    );
    run_until(&source, &["awaited open", "refused error"]);
}

// The count is read in the call that dials: `open` lands at a later frame's
// pump, so 1 holds however fast the server answers.
#[test]
fn in_flight_counts_a_socket_until_its_open_is_woken() {
    let echo = serve_echo();
    let source = format!(
        r#"
pub class Scenario {{ node: Node }}
impl Scenario {{
    pub async fn init() {{
        let before = websocket::in_flight();
        let socket = websocket::connect(self.node, "{echo}");
        let dialing = websocket::in_flight();
        let opened = await task::wait(socket);
        let kind = opened["kind"];
        let after = websocket::in_flight();
        log::info("sockets {{before}} {{dialing}} {{kind}} {{after}}");
        websocket::close(socket);
    }}

    pub fn on_websocket_event(e: any) {{}}
}}
"#
    );
    run_until(&source, &["sockets 0 1 open 0"]);
}
