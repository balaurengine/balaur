//! The HTTP workers: a pool of threads taking requests off one queue, over
//! one agent that keeps connections alive, reporting back over the channel.
//!
//! A project runs `[http] max_parallel` requests at once and the rest wait
//! their turn, first in first out, on a `balaur_core::task::Pool`: an idle
//! worker sleeps until a request is queued, and the threads end with the
//! engine that owns them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

use anyhow::{Result, anyhow};

use crate::{HttpCall, HttpEvent};

/// One request: everything it needs travels with it, so the worker owns its
/// work outright and the frame loop never waits on it.
struct Job {
    call: HttpCall,
    events: Sender<HttpEvent>,
    cancel: Arc<AtomicBool>,
    trace: balaur_core::traffic::Request,
}

/// The engine's requests, the threads that run them, and the agent they
/// share, so a connection is reused while it is alive.
pub(crate) struct Pool {
    tasks: balaur_core::task::Pool,
    agent: ureq::Agent,
}

impl Pool {
    pub(crate) fn new() -> Self {
        let config = ureq::Agent::config_builder()
            // A 4xx or 5xx is a response the script must see, not a transfer
            // failure.
            .http_status_as_error(false)
            .build();
        let agent = ureq::Agent::with_parts(
            config,
            ureq::unversioned::transport::Connector::chain(
                ureq::unversioned::transport::DefaultConnector::new(),
                Counted,
            ),
            ureq::unversioned::resolver::DefaultResolver::default(),
        );
        Self {
            tasks: balaur_core::task::Pool::new("balaur-http"),
            agent,
        }
    }

    /// Queue a request. A worker takes it at once while fewer than `parallel`
    /// are busy; otherwise it waits behind the ones queued before it.
    pub(crate) fn submit(
        &self,
        call: HttpCall,
        events: Sender<HttpEvent>,
        cancel: Arc<AtomicBool>,
        parallel: usize,
        trace: balaur_core::traffic::Request,
    ) {
        let agent = self.agent.clone();
        let job = Job {
            call,
            events,
            cancel,
            trace,
        };
        self.tasks.submit(move || run(&agent, &job), parallel);
    }
}

fn run(agent: &ureq::Agent, job: &Job) {
    use balaur_core::traffic::outcome;
    let request = job.call.id;
    job.trace.sending();
    WIRE.set((0, 0));
    // Cancelled while it waited: it never goes out, and saying so clears the
    // engine's note of it.
    let outcome = if job.cancel.load(Ordering::Relaxed) {
        Err(anyhow!("cancelled"))
    } else {
        perform(agent, &job.call, &job.events, &job.cancel)
    };
    match &outcome {
        Ok((status, ..)) => job
            .trace
            .finished(Some(*status), WIRE.get(), outcome::OK, None),
        Err(err) => job
            .trace
            .finished(None, WIRE.get(), outcome::ERROR, Some(cause_of(err))),
    }
    let event = match outcome {
        Ok((status, headers, body, saved)) => HttpEvent::Response {
            request,
            status,
            headers,
            body,
            saved,
        },
        Err(err) => HttpEvent::Error {
            request,
            message: err.to_string(),
            cause: cause_of(&err).to_string(),
        },
    };
    // The engine shutting down mid-flight drops the receiver; nothing to
    // report to, nothing to do.
    balaur_core::replay::report(&job.events, event);
}

thread_local! {
    /// The bytes this worker's request has written and read so far, before
    /// TLS: a worker runs one request at a time, start to end.
    static WIRE: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
}

/// The last link of the agent's connector chain: what it makes counts its
/// bytes into [`WIRE`] for whichever request is driving it.
#[derive(Debug)]
struct Counted;

impl ureq::unversioned::transport::Connector<Box<dyn ureq::unversioned::transport::Transport>>
    for Counted
{
    type Out = Counting;

    fn connect(
        &self,
        _: &ureq::unversioned::transport::ConnectionDetails<'_>,
        chained: Option<Box<dyn ureq::unversioned::transport::Transport>>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        Ok(chained.map(Counting))
    }
}

#[derive(Debug)]
struct Counting(Box<dyn ureq::unversioned::transport::Transport>);

impl ureq::unversioned::transport::Transport for Counting {
    fn buffers(&mut self) -> &mut dyn ureq::unversioned::transport::Buffers {
        self.0.buffers()
    }

    fn transmit_output(
        &mut self,
        amount: usize,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<(), ureq::Error> {
        let (sent, received) = WIRE.get();
        WIRE.set((sent + amount as u64, received));
        self.0.transmit_output(amount, timeout)
    }

    fn await_input(
        &mut self,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<bool, ureq::Error> {
        let before = self.0.buffers().input().len();
        let made = self.0.await_input(timeout)?;
        let read = self.0.buffers().input().len().saturating_sub(before);
        let (sent, received) = WIRE.get();
        WIRE.set((sent, received + read as u64));
        Ok(made)
    }

    fn is_open(&mut self) -> bool {
        self.0.is_open()
    }

    fn is_tls(&self) -> bool {
        self.0.is_tls()
    }
}

/// Why `err` failed, from the first error in its chain that says.
fn cause_of(err: &anyhow::Error) -> &'static str {
    use balaur_core::handler::{cause, cause_of_io};
    for e in err.chain() {
        if let Some(e) = e.downcast_ref::<ureq::Error>() {
            return match e {
                ureq::Error::HostNotFound => cause::DNS,
                ureq::Error::ConnectionFailed => cause::REFUSED,
                ureq::Error::Timeout(ureq::Timeout::Resolve | ureq::Timeout::Connect) => {
                    cause::CONNECT_TIMEOUT
                }
                ureq::Error::Timeout(_) => cause::TIMEOUT,
                ureq::Error::Io(io) => cause_of_io(io),
                ureq::Error::Tls(_) | ureq::Error::TlsRequired => cause::TLS,
                _ if TLS_WORDS.iter().any(|word| e.to_string().contains(word)) => cause::TLS,
                _ => cause::OTHER,
            };
        }
        if let Some(e) = e.downcast_ref::<std::io::Error>() {
            return cause_of_io(e);
        }
    }
    cause::OTHER
}

/// How much of a download lands between two progress events.
const PROGRESS_STEP: u64 = 256 * 1024;
/// Words a TLS failure's message carries when no variant says so.
const TLS_WORDS: [&str; 2] = ["tls", "certificate"];

/// The call's own deadline for the whole request.
fn timeout_of(call: &HttpCall) -> Result<Duration> {
    let seconds = call.timeout.unwrap_or(crate::HttpConfig::default().timeout);
    Duration::try_from_secs_f64(seconds)
        .map_err(|_| anyhow!("a timeout of {seconds} seconds is not a duration"))
}

/// A request builder with the call's headers and its deadline.
fn prepared<B>(
    builder: ureq::RequestBuilder<B>,
    call: &HttpCall,
) -> Result<ureq::RequestBuilder<B>> {
    let builder = call.headers.iter().fold(builder, |builder, (name, value)| {
        builder.header(name, value)
    });
    Ok(builder
        .config()
        .timeout_global(Some(timeout_of(call)?))
        .build())
}

/// Status, headers and body — the three parts of a response a script sees —
/// and where the body went instead when the call asked for a file.
type Response = (u16, Vec<(String, String)>, String, Option<String>);

fn perform(
    agent: &ureq::Agent,
    call: &HttpCall,
    events: &Sender<HttpEvent>,
    cancel: &AtomicBool,
) -> Result<Response> {
    let mut response = match call.method.as_str() {
        "GET" => prepared(agent.get(&call.url), call)?.call()?,
        // ureq sends a DELETE body only when forced to.
        "DELETE" => match call.body {
            Some(_) => send(
                prepared(agent.delete(&call.url).force_send_body(), call)?,
                call,
                events,
            )?,
            None => prepared(agent.delete(&call.url), call)?.call()?,
        },
        "HEAD" => prepared(agent.head(&call.url), call)?.call()?,
        "POST" => send(prepared(agent.post(&call.url), call)?, call, events)?,
        "PUT" => send(prepared(agent.put(&call.url), call)?, call, events)?,
        "PATCH" => send(prepared(agent.patch(&call.url), call)?, call, events)?,
        other => return Err(anyhow!("unsupported method `{other}`")),
    };
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect();
    // A miss is handed back as text: a 404 page saved as the pack it was
    // asked for would be worse than no file.
    if let Some(path) = call
        .save_to
        .as_ref()
        .filter(|_| (200..300).contains(&status))
    {
        let total = response.body().content_length();
        let mut reader = response.body_mut().as_reader();
        stream_to_file(call.id, &mut reader, path, total, events, cancel)?;
        return Ok((
            status,
            headers,
            String::new(),
            Some(path.display().to_string()),
        ));
    }
    let body = response.body_mut().read_to_string()?;
    Ok((status, headers, body, None))
}

/// Send the call's body. One long enough to take a while goes out through a
/// reader that reports every few hundred kilobytes, with its length stated
/// so it is not sent chunked.
fn send(
    builder: ureq::RequestBuilder<ureq::typestate::WithBody>,
    call: &HttpCall,
    events: &Sender<HttpEvent>,
) -> Result<ureq::http::Response<ureq::Body>> {
    let body = call.body.as_ref().map_or(&[][..], crate::Body::bytes);
    if (body.len() as u64) < PROGRESS_STEP {
        return Ok(builder.send(body)?);
    }
    let reader = Outgoing {
        request: call.id,
        body: body.to_vec(),
        at: 0,
        reported: 0,
        events: events.clone(),
    };
    let sized = builder.header("content-length", body.len().to_string());
    Ok(sized.send(ureq::SendBody::from_owned_reader(reader))?)
}

/// A body on its way out, telling the frame loop how much has gone.
struct Outgoing {
    request: u64,
    body: Vec<u8>,
    at: usize,
    reported: usize,
    events: Sender<HttpEvent>,
}

impl std::io::Read for Outgoing {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = (&self.body[self.at..]).read(buf)?;
        self.at += n;
        let done = self.at == self.body.len() && self.reported != self.at;
        if done || (self.at - self.reported) as u64 >= PROGRESS_STEP {
            self.reported = self.at;
            let _ = self.events.send(HttpEvent::Sent {
                request: self.request,
                sent: self.at as u64,
                total: self.body.len() as u64,
            });
        }
        Ok(n)
    }
}

/// Copy a body to disk as it arrives, reporting every few hundred kilobytes
/// and once more at the end.
fn stream_to_file(
    request: u64,
    reader: &mut impl std::io::Read,
    path: &std::path::Path,
    total: Option<u64>,
    events: &Sender<HttpEvent>,
    cancel: &AtomicBool,
) -> Result<()> {
    use std::io::Write;
    // Written whole: a download cut short, cancelled or failed never leaves
    // half a file under the name a script trusts, nor beside it.
    let mut file = balaur_core::whole::Whole::create(path)?;
    let mut buffer = vec![0u8; 64 * 1024];
    let mut received = 0u64;
    let mut reported = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(anyhow!("cancelled"));
        }
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])?;
        received += read as u64;
        if received - reported >= PROGRESS_STEP {
            reported = received;
            balaur_core::replay::report(
                events,
                HttpEvent::Progress {
                    request,
                    received,
                    total,
                },
            );
        }
    }
    file.finish()?;
    balaur_core::replay::report(
        events,
        HttpEvent::Progress {
            request,
            received,
            total: Some(total.unwrap_or(received)),
        },
    );
    Ok(())
}
