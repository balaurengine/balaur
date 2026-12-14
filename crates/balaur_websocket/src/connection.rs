//! A websocket for Rust callers: text and binary messages over the worker a
//! script's socket runs on. [`crate::transport::WebsocketTransport`] and
//! Gamend's realtime socket both stand on it.

use std::sync::mpsc::{Receiver, channel};

use anyhow::{Result, bail};
use balaur_core::Engine;
use balaur_core::replay;
use balaur_core::wake::Commands;
use balaur_net::transport::LinkState;

use crate::{SocketCommand, SocketEvent, SocketOptions, backend};

/// What reached a connection since the last [`Connection::receive`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arrival {
    Opened,
    Text(String),
    Binary(Vec<u8>),
    /// The close frame's status (RFC 6455 §7.4), and its reason.
    Closed {
        code: u16,
        reason: String,
    },
    /// `status` is the HTTP answer that refused the upgrade, where the
    /// platform says; a browser never does. `retry_after` is the seconds
    /// that answer's `Retry-After` named.
    Failed {
        reason: String,
        status: Option<u16>,
        retry_after: Option<u32>,
        /// One of [`balaur_core::handler::cause`].
        cause: String,
    },
}

/// One websocket, owned by the engine thread.
pub struct Connection {
    events: Receiver<SocketEvent>,
    commands: Option<Commands<SocketCommand>>,
    state: LinkState,
    /// When a handshake still running fails; checked by [`Self::receive`].
    #[cfg(not(target_family = "wasm"))]
    deadline: Option<crate::Deadline>,
}

impl Connection {
    /// Open a connection to `url`.
    ///
    /// Returns at once; the handshake runs on the worker and the connection
    /// answers `Connecting` until [`Arrival::Opened`], or until
    /// `options.handshake_timeout` passes and [`Arrival::Failed`] says so,
    /// leaving it `Closed`. A replay or a
    /// re-simulated tick opens no socket, so the connection stays
    /// `Connecting`: neither may talk to anyone.
    #[must_use]
    pub fn connect(eng: &Engine, url: &str, options: SocketOptions) -> Self {
        let (event_tx, events) = channel();
        let mut connection = Self {
            events,
            commands: None,
            state: LinkState::Connecting,
            #[cfg(not(target_family = "wasm"))]
            deadline: None,
        };
        if replay::suppressed(eng) {
            return connection;
        }
        match backend::queue() {
            Ok((commands, worker)) => {
                #[cfg(not(target_family = "wasm"))]
                {
                    connection.deadline = Some(crate::Deadline::after(options.handshake_timeout));
                }
                // The socket id routes events inside `WebsocketState`; a
                // connection owns its channel, so there is nothing to route.
                let trace = balaur_core::traffic::of(eng).socket(url);
                backend::spawn_socket(0, url.to_string(), options, worker, &event_tx, trace);
                connection.commands = Some(commands);
            }
            Err(err) => {
                connection.state = LinkState::Closed(format!("no worker for the link: {err}"));
            }
        }
        connection
    }

    /// The peer side of a link a listener accepted.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn from_accepted(accepted: crate::listener::Accepted) -> Self {
        Self {
            events: accepted.events,
            commands: Some(accepted.commands),
            state: LinkState::Connecting,
            deadline: None,
        }
    }

    /// Queue a text message.
    ///
    /// # Errors
    /// When the connection is not open.
    pub fn send_text(&mut self, text: &str) -> Result<()> {
        self.send(SocketCommand::SendText(text.to_string()))
    }

    /// Queue a binary message.
    ///
    /// # Errors
    /// When the connection is not open.
    pub fn send_bytes(&mut self, bytes: Vec<u8>) -> Result<()> {
        self.send(SocketCommand::SendBytes(bytes))
    }

    fn send(&mut self, command: SocketCommand) -> Result<()> {
        if self.state != LinkState::Open {
            bail!("the link is {:?}, not open", self.state);
        }
        let Some(commands) = &self.commands else {
            bail!("the link has no worker");
        };
        if !commands.send(command) {
            self.state = LinkState::Closed(String::from("the worker is gone"));
            bail!("the link closed while sending");
        }
        Ok(())
    }

    /// Everything that arrived since the last call, in order.
    pub fn receive(&mut self) -> Vec<Arrival> {
        let mut out = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            let arrival = match event {
                SocketEvent::Open { .. } => {
                    self.state = LinkState::Open;
                    Arrival::Opened
                }
                SocketEvent::Message { text, .. } => Arrival::Text(text),
                SocketEvent::Binary { bytes, .. } => Arrival::Binary(bytes),
                SocketEvent::Closed { code, reason, .. } => {
                    self.state = LinkState::Closed(reason.clone());
                    Arrival::Closed { code, reason }
                }
                SocketEvent::Failed {
                    reason,
                    status,
                    retry_after,
                    cause,
                    ..
                } => {
                    self.state = LinkState::Closed(reason.clone());
                    Arrival::Failed {
                        reason,
                        status,
                        retry_after,
                        cause,
                    }
                }
            };
            out.push(arrival);
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(failed) = self.give_up_late() {
            out.push(failed);
        }
        out
    }

    /// Fail a handshake past its deadline: the worker is told to stop, and
    /// nothing it sends later reaches this connection.
    #[cfg(not(target_family = "wasm"))]
    fn give_up_late(&mut self) -> Option<Arrival> {
        if self.state != LinkState::Connecting {
            self.deadline = None;
            return None;
        }
        let deadline = self.deadline.filter(crate::Deadline::passed)?;
        self.deadline = None;
        self.abandon();
        self.events = channel().1;
        let reason = deadline.missed();
        self.state = LinkState::Closed(reason.clone());
        Some(Arrival::Failed {
            reason,
            status: None,
            retry_after: None,
            cause: balaur_core::handler::cause::CONNECT_TIMEOUT.into(),
        })
    }

    /// Stop a handshake's worker, which a dropped queue alone would not wake.
    #[cfg(not(target_family = "wasm"))]
    fn abandon(&mut self) {
        if let Some(commands) = self.commands.take() {
            let _ = commands.send(SocketCommand::Abandon);
        }
    }

    /// Where the link stands, as of the last [`Self::receive`].
    #[must_use]
    pub fn state(&self) -> LinkState {
        self.state.clone()
    }

    /// Ask the peer to close; [`Arrival::Closed`] follows.
    pub fn close(&mut self) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(SocketCommand::Close);
        }
    }
}

#[cfg(not(target_family = "wasm"))]
impl Drop for Connection {
    fn drop(&mut self) {
        if self.deadline.is_some() && self.state == LinkState::Connecting {
            self.abandon();
        }
    }
}

/// Send what the browser's connections queued; a native worker sends on its
/// own. A caller stepping connections outside the websocket plugin's tick
/// calls this after its sends.
pub fn flush() {
    backend::pump();
}
