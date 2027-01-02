//! The addon's log sink against a server that stands in: which calls carry
//! the player's token, and what a sink made again in the run sends.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use super::run_with_addon;

/// One call the stand-in took: its first line, whether it carried a token,
/// and its body.
struct Call {
    line: String,
    token: bool,
    body: String,
}

/// Read one request off `client` and answer it as core would: 401 to any
/// call with a token (one past its expiry, as far as the server can tell),
/// the policy or a batch's counts to one without.
fn serve(mut client: TcpStream) -> Call {
    client.set_nonblocking(false).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut reader = BufReader::new(&client);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let (mut token, mut length) = (false, 0);
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap() == 0 || header == "\r\n" {
            break;
        }
        let header = header.to_ascii_lowercase();
        token |= header.starts_with("authorization:");
        if let Some(value) = header.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let (status, answer) = if token {
        ("401 Unauthorized", r#"{"error":"unauthorized"}"#)
    } else if line.starts_with("GET ") {
        (
            "200 OK",
            r#"{"data":{"enabled":true,"level":"info","categories":{}}}"#,
        )
    } else {
        ("202 Accepted", r#"{"data":{"dropped":0}}"#)
    };
    write!(
        client,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
        answer.len()
    )
    .unwrap();
    Call {
        line,
        token,
        body: String::from_utf8(body).unwrap(),
    }
}

/// The `seq` of the one line in `batches` whose message is `message`.
fn seq_of(batches: &[serde_json::Value], message: &str) -> i64 {
    let found: Vec<i64> = batches
        .iter()
        .flat_map(|batch| batch["entries"].as_array().unwrap().iter())
        .filter(|entry| entry["message"] == message)
        .map(|entry| entry["seq"].as_i64().unwrap())
        .collect();
    assert_eq!(found.len(), 1, "{message:?} sent {} times", found.len());
    found[0]
}

/// The server that stands in, on a port of its own.
struct StandIn {
    addr: SocketAddr,
    calls: mpsc::Receiver<Call>,
    done: Arc<AtomicBool>,
    serving: JoinHandle<()>,
}

impl StandIn {
    fn start() -> Self {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap();
        server.set_nonblocking(true).unwrap();
        let done = Arc::new(AtomicBool::new(false));
        let (said, calls) = mpsc::channel();
        let serving = {
            let done = Arc::clone(&done);
            std::thread::spawn(move || {
                while !done.load(Ordering::Relaxed) {
                    match server.accept() {
                        Ok((client, _)) => said.send(serve(client)).unwrap(),
                        Err(_) => std::thread::sleep(Duration::from_millis(5)),
                    }
                }
            })
        };
        Self {
            addr,
            calls,
            done,
            serving,
        }
    }

    /// The calls it took, in order, once it serves no more.
    fn finish(self) -> Vec<Call> {
        self.done.store(true, Ordering::Relaxed);
        self.serving.join().unwrap();
        self.calls.try_iter().collect()
    }
}

/// A stale token and a fresh one, then two sinks one after the other in one
/// run, a line logged for each and one the first still held as its node
/// went. `ADDR` is the stand-in's address.
const SCENARIO: &str = r#"
use addons::gamend::auth;
use addons::gamend::client;
use addons::gamend::logs;

const SINK: str = "addons/gamend/log_sink.bs";

pub class Scenario { node: Node, drop_first: bool }
impl Scenario {
    /// The first sink's node freed between the frame's waits, as a scene
    /// built again frees it.
    pub fn update(_dt: float) {
        if self.drop_first {
            self.drop_first = false;
            self.node.get_node("Sink").free();
        }
    }

    pub async fn init() {
        // The clock reads from the first tick on, and a token is stale by it.
        await task::frames(2);
        // First: another server named signs the session out.
        client::configure("http://ADDR", "");
        auth::restore({ "user_id": "u1", "username": "tester", "access_token": "old", "refresh_token": "r", "expires_in": 900, "expires_at": 1 });
        let stale = logs::headers(logs::setup("http://localhost:1", 50, 10.0)).len();
        auth::restore({ "user_id": "u1", "username": "tester", "access_token": "a", "refresh_token": "r", "expires_in": 900, "expires_at": 4000000000 });
        let fresh = logs::headers(logs::setup("http://localhost:1", 50, 10.0)).len();
        log::info("headers {stale} {fresh}");
        let first = self.node.add_child("Sink");
        first.attach_script(SINK);
        await said("[client_logs] on", 1);
        log::info("line one");
        await task::frames(2);
        logs::flush_asked();
        await said("lines sent", 1);
        // Held by the first sink when its node goes: the second sends it.
        log::info("line held");
        self.drop_first = true;
        await task::frames(2);
        let second = self.node.add_child("SinkAgain");
        second.attach_script(SINK);
        await said("[client_logs] on", 2);
        log::info("line two");
        await task::frames(2);
        logs::flush_asked();
        await said("lines sent", 2);
        log::info("sink done");
    }
}

/// Wait until `times` lines logged hold `text`.
async fn said(text: str, times: int) {
    loop {
        let count = 0;
        for entry in log::since(0).entries {
            if entry.message.contains(text) {
                count += 1;
            }
        }
        if count >= times {
            return;
        }
        await task::frames(1);
    }
}
"#;

#[test]
fn a_refused_token_is_left_out_and_a_sink_made_again_reads_on() {
    let server = StandIn::start();
    run_with_addon(
        &SCENARIO.replace("ADDR", &server.addr.to_string()),
        &["headers 2 3", "sink done"],
        Duration::from_secs(30),
    );
    let calls = server.finish();
    let order: Vec<String> = calls
        .iter()
        .map(|c| format!("{} token={}", c.line.trim(), c.token))
        .collect();
    let policies: Vec<&Call> = calls
        .iter()
        .filter(|c| c.line.starts_with("GET "))
        .collect();
    assert!(
        policies.len() >= 3 && policies[0].token && !policies[1].token,
        "the policy asked with the token, then without it once refused: {order:?}"
    );
    let batches: Vec<serde_json::Value> = calls
        .iter()
        .filter(|c| c.line.starts_with("POST ") && !c.token)
        .map(|c| serde_json::from_str(&c.body).unwrap())
        .collect();
    let refused = calls
        .iter()
        .filter(|c| c.line.starts_with("POST ") && c.token)
        .count();
    assert!(
        refused <= 1,
        "a batch goes with a token once at most: {refused}"
    );
    let (one, held, two) = (
        seq_of(&batches, "line one"),
        seq_of(&batches, "line held"),
        seq_of(&batches, "line two"),
    );
    assert!(
        one < held && held < two,
        "the sink made again sends what the first held and numbers on: {one} {held} {two}"
    );
}
