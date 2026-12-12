# Lifecycle: networking

Every state a link, a match, a socket, an HTTP request, a Gamend session and a store call moves through. [LIFECYCLE.md](LIFECYCLE.md) has the app, nodes and scripts.

## Links and sessions

### Link state

Each link to one peer holds this. Source: `crates/balaur_net/src/transport.rs`, `LinkState`, stored in `Connection.state` (`crates/balaur_websocket/src/connection.rs`) and `WebTransportLink.state` (`crates/balaur_webtransport/src/lib.rs`).

```mermaid
stateDiagram-v2
    [*] --> Connecting: connect or accept
    [*] --> Closed: no worker queue
    Connecting --> Open: Open event read
    Connecting --> Closed: Closed or Failed event read
    Connecting --> Closed: handshake deadline passed
    Open --> Closed: Closed or Failed event read
    Open --> Closed: worker gone on send
    Closed --> [*]
```

| State | What is true |
|---|---|
| `Connecting` | Not usable. Sends are refused, not queued. A link made during a replay or a re-simulated tick has no worker and stays here. |
| `Open` | Sends go to the worker's queue. |
| `Closed(String)` | Ended, with a reason. Sends are refused. |

| From | Trigger | To | What it does |
|---|---|---|---|
| none | `Connection::connect` | `Connecting` | Spawns the socket worker unless `replay::suppressed`. |
| none | `Connection::connect`, `backend::queue` fails | `Closed("no worker for the link: …")` | Spawns nothing. |
| none | `Connection::from_accepted` | `Connecting` | Wraps a peer the listener upgraded. |
| none | `WebTransportLink::connect` | `Connecting` | Runs `link::dial` on a thread, or `browser::dial`. Suppressed, `idle` makes a link with no worker. |
| none | `WebTransportLink::from_accepted` | `Connecting` | Wraps a session the server accepted. |
| `Connecting` | `Connection::receive` reads `SocketEvent::Open` | `Open` | Returns `Arrival::Opened`. |
| `Connecting`, `Open` | `Connection::receive` reads `SocketEvent::Closed` | `Closed(reason)` | Returns `Arrival::Closed`. |
| `Connecting`, `Open` | `Connection::receive` reads `SocketEvent::Failed` | `Closed(reason)` | Returns `Arrival::Failed`. |
| `Connecting` | `Connection::receive` finds `handshake_timeout` passed | `Closed("the handshake took longer than N seconds")` | Sends `SocketCommand::Abandon` and drops the queue and the events channel. Returns `Arrival::Failed` with no status and cause `connect_timeout`. |
| `Open` | `Connection::send`, worker queue gone | `Closed("the worker is gone")` | Returns an error. |
| `Connecting` | `WebTransportLink::receive` reads `LinkEvent::Open` | `Open` | Nothing else. |
| `Connecting`, `Open` | `WebTransportLink::receive` reads `LinkEvent::Closed(reason)` | `Closed(reason)` | Nothing else. |
| `Closed` | `receive` reads another closing event | `Closed(new reason)` | Replaces the reason. The browser's `die` can report more than once. |
| `Open` | `WebTransportLink::send`, worker queue gone | `Closed("the worker is gone")` | Returns an error. |

Starts in `Connecting`, or `Closed` when no worker queue could be made. Ends in `Closed`.

Refused or ignored: `send_reliable` and `send_datagram` return an error unless `Open`. A datagram over the limit returns an error and moves nothing. `Transport::close` only asks, so the state moves on a later `receive`, and a link with no worker never moves.

`Box<T>` and `Faulty<T>` answer the inner link's state. `NetSession::link_states` answers `Closed("closed")` once `Link.closed` is set.

### Session link closed

A `NetSession` holds this for each of its links. Source: `crates/balaur_net/src/netsession.rs`, `Link.closed`.

| State | What is true |
|---|---|
| `false` | The link is read and written. |
| `true` | `read_peers` and `send_bytes` skip it, and `should_wait` ignores it. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `false` | `close_link`, `close_all` | `true` | Calls `Transport::close` once. |

Starts in `false`. Ends in `true`.

### Last heard on a link

A `NetSession` holds this for each link, in wall time, for noticing a silent peer. Source: `crates/balaur_net/src/netsession.rs`, `Link.heard`.

| State | What is true |
|---|---|
| `None` | Nothing has arrived. `silent_for` answers `None`. |
| `Some(Instant)` | `silent_for` answers the seconds since then. |

| From | Trigger | To | What it does |
|---|---|---|---|
| any | `read_peers` reads a payload | `Some(now)` | Sends an `Arrival` into `PeerTraffic`. |

Starts in `None`. Never ends.

Refused or ignored: the read sits inside `ExternalIo::start`, so a replay or a re-simulated tick never sets it.

### Session desync

A `NetSession` holds whether two peers disagreed about a settled tick. Source: `crates/balaur_net/src/netsession.rs`, `NetSession.desync`.

| State | What is true |
|---|---|
| `None` | No mismatch found. |
| `Some(Desync)` | The first mismatch is recorded with `tick`, `ours` and `theirs`. The session keeps running. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `None` | `compare_claims` finds a claim that differs from this peer's digest | `Some(Desync)` | Logs an error. |

Starts in `None`. Ends in `Some(Desync)`: nothing clears it.

Refused or ignored: later mismatches are removed from `claimed` and change nothing.

### Own digest of a tick

A `NetSession` holds how far it has published its digests. This state is derived, by comparing a tick with `published`. Source: `crates/balaur_net/src/netsession.rs`, `NetSession.published`.

| State | What is true |
|---|---|
| `tick > published` | Not walked to yet, or not settled here. |
| `tick <= published` | Sent reliably, or passed over because the ring dropped it. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `tick > published` | `exchange_digests`, `Session::confirmed(tick)` | `tick <= published` | Sends `Message::Digest` when `digest_at` has one. |
| `tick > published` | `exchange_digests`, not confirmed and older than `Session::earliest` | `tick <= published` | Sends nothing. |
| `tick > published` | `exchange_digests`, not confirmed and still in the ring | same | The walk stops here. |

Starts in `tick > published`. Ends in `tick <= published`.

Refused or ignored: nothing is published until the running tick is past `CONFIRM_LAG + 1`.

### A peer's digest claim

A `NetSession` holds what each link claimed about a tick until this peer can compare it. Source: `crates/balaur_net/src/netsession.rs`, `NetSession.claimed`.

| State | What is true |
|---|---|
| in `claimed` | Waits for this peer's own confirmed digest. |
| gone | Compared, or dropped with the ring. |

| From | Trigger | To | What it does |
|---|---|---|---|
| none | `handle` reads `Message::Digest` | in `claimed` | Keyed by tick and link. |
| in `claimed` | `compare_claims`, confirmed and a digest in hand | gone | May set `NetSession.desync`. |
| in `claimed` | `compare_claims`, not confirmed and older than `Session::earliest` | gone | Nothing else. |
| in `claimed` | `compare_claims`, not confirmed and still in the ring | same | The walk stops here, so ticks compare in order. |

Starts in `claimed`. Ends in gone.

### Ping in flight

A `NetSession` holds when each ping went out, to measure a round trip. Source: `crates/balaur_net/src/netsession.rs`, `NetSession.pinged`.

| State | What is true |
|---|---|
| in `pinged` | Sent, keyed by the tick it went out on. A `Pong` may still read it. |
| gone | Older than `PING_EVERY * 8` ticks. |

| From | Trigger | To | What it does |
|---|---|---|---|
| none | `measure`, every `PING_EVERY` ticks | in `pinged` | Sends `Message::Ping` as a datagram. |
| in `pinged` | `handle` reads `Message::Pong` | same | Writes `rtt_ms`. The row stays. |
| in `pinged` | `measure`, row too old | gone | Nothing else. |

Starts in `pinged`. Ends in gone.

### Session relay

A `NetSession` holds whether it forwards each accepted input to its other links. Source: `crates/balaur_net/src/netsession.rs`, `NetSession.relay`.

| State | What is true |
|---|---|
| `false` | Accepted inputs stop here. |
| `true` | `handle` calls `forward` for each accepted input. |

| From | Trigger | To | What it does |
|---|---|---|---|
| any | `set_relay(on)` | `on` | `begin` calls it with `true` on a host. |

Starts in `false`. Never ends.

## Multiplayer matches

### Match phase

One machine's `MultiplayerState` holds this, and scripts read it as a `State` word. Source: `crates/balaur_multiplayer/src/lib.rs`, `Phase` and `MultiplayerState::state`; `crates/balaur_multiplayer/src/vocabulary.rs`, `State`; `crates/balaur_multiplayer/src/lobby.rs`, `Joiner.said_hello` and `Joiner.welcomed`.

```mermaid
stateDiagram-v2
    state "Joining, no hello yet" as JoiningDialed
    state "Joining, hello sent" as JoiningHello
    state "Joining, welcomed" as JoiningWelcomed
    [*] --> Idle
    Idle --> Hosting: host
    Idle --> JoiningDialed: join
    Hosting --> Starting: start or lobby full
    Hosting --> Idle: leave
    JoiningDialed --> JoiningHello: link Open, Hello sent
    JoiningDialed --> Idle: link closed, timeout, leave
    JoiningHello --> JoiningWelcomed: Welcome
    JoiningHello --> Idle: link closed, timeout, Refuse, Bye, leave
    JoiningWelcomed --> Starting: Control Start
    JoiningWelcomed --> Idle: link closed, Bye, leave
    Starting --> Playing: next live frame
    Starting --> Idle: leave
    Playing --> Idle: leave, host gone
```

| State | What is true |
|---|---|
| `Idle` (`"idle"`, `STATE_IDLE`) | Holds nothing. `host` and `join` are allowed. |
| `Hosting(Lobby)` (`"lobby"`, `STATE_LOBBY`) | The listener is bound. `poll_host` runs each frame. |
| `Joining(Joiner)`, `said_hello == false`, `welcomed == false` (`"connecting"`, `STATE_CONNECTING`) | The link is dialed. It is not `Open`, or the Hello send failed. `poll_join` runs each frame and the `since` timeout applies. |
| `Joining(Joiner)`, `said_hello == true`, `welcomed == false` (`"connecting"`) | The Hello is queued. The `since` timeout applies. |
| `Joining(Joiner)`, `welcomed == true` (`"lobby"`) | This machine has a slot. No timeout applies. |
| `Starting(Starting)` (`"playing"`, `STATE_PLAYING`) | Holds links, scene, depth and, on a joiner, the host's world. Nothing polls. |
| `Playing` (`"playing"`) | `play::drive` takes every live frame. A frame with no tick only polls the links. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `Idle` | `multiplayer.host`, `lobby::host`, bind ok | `Hosting` | Resets. Roster is slot 0. Sets role and local. Tells `connected`. Answers `url`, `cert_hash`, `transport`. |
| `Idle` | `multiplayer.join`, `lobby::join`, url scheme has a transport | `Joining`, `said_hello == false` | Resets. Sets role `Client`. Tells nothing. |
| `Joining`, `said_hello == false` | `poll_join`, link `Open`, `send_reliable` ok | `Joining`, `said_hello == true` | Sends `Control::Hello`. |
| `Joining`, `welcomed == false` | `heard` reads `Control::Welcome` | `Joining`, `welcomed == true` | Sets local and roster. Tells `connected`. |
| `Joining` | `heard` reads `Control::Roster` | same | `changed_roster` tells `joined` and `left`. |
| `Joining` | `heard` reads `Control::Start` | `Starting` | Keeps the link as slot 0 and the snapshot. Replaces the roster. Tells nothing. |
| `Joining` | `heard` reads `Control::Refuse` | `Idle` | Sends `Bye`, closes, resets. Tells `error` with the reason. |
| `Joining` | `heard` reads `Control::Bye` | `Idle` | Sends `Bye`, closes, resets. Tells `closed`, "the host closed the lobby". |
| `Joining`, `welcomed == false` | `poll_join`, link `Closed(why)` or `since` past the timeout | `Idle` | Closes, resets. Tells `error`. The timeout's reason is "the host did not answer in time". |
| `Joining`, `welcomed == true` | `poll_join`, link `Closed(why)` | `Idle` | Closes, resets. Tells `closed` with `why`. |
| `Hosting` | `multiplayer.start`, `lobby::start` | `Starting` | Each arriving link gets `Refuse`, "the match has started", and closes. Answers true. |
| `Hosting` | `poll_host`, `players > 0` and the roster is full | `Starting` | Same as `lobby::start`. |
| `Hosting`, `Joining`, `Starting` | `multiplayer.leave`, `lobby::leave` | `Idle` | Sends `Bye` and closes each link. Resets. Tells `closed`, "left". |
| `Starting` | `play::drive` calls `begin` on the next live frame | `Playing` | See the paragraph under this table. Tells `started` with the slot. |
| `Playing` | `multiplayer.leave`, session in `net` | `Idle` | Broadcasts `Bye`, `close_all`, resets. Tells `closed`, "left". |
| `Playing` | `multiplayer.leave` during a tick, the driver holds the session | `Playing`, then `Idle` | Sets `leave_asked`. `settle` broadcasts `Bye` and calls `end` with "left". |
| `Playing`, client | `settle` reads `Control::Bye` | `Idle` | `end` with "the host left". |
| `Playing`, client | `settle`, link silent or `Closed` | `Idle` | `end` with "lost the host". |

`begin` switches to the match scene. A joiner restores the host's world. A host captures its world and sends `Control::Start` on every link. Both build the `NetSession`, and a host turns on relay and adds its bots as local players.

A silent link times out at the `timeout` option once it has been heard. A link never heard from times out at three times that, counted from `began`.

Starts in `Idle`. Never ends.

Refused or ignored: `host` and `join` return an error unless `Idle`. A failed bind or a url with no transport leaves `Idle`. `start` answers false outside `Hosting` and moves nothing. `add_bot` answers nil unless `Hosting` with room. `leave` in `Idle` with no role does nothing and tells nothing. `Hello` and `Absent` are ignored while `Joining`. A host ignores `Control::Absent` while `Playing`. A joined link in a lobby has no silence timeout.

`App::advance` calls the driver only on `Step::Live`, so replay playback runs no `begin` and no match tick. `host` returns an error while a recording plays or a tick re-runs, because the listener refuses to bind. `poll_system` returns at once while `replay::suppressed`, so `poll_host` and `poll_join` do not run. A join made in a replay stays in `Joining`, with no timeout.

Held by a pause or a `process` mode: `poll_system`, `deliver_system` and `drive` read none of them, so a paused game keeps ticking its match. `deliver_system` calls `announce`, which reaches a held script.

### A peer arriving at a host

A host's `Lobby` holds each inbound link before play. This state is derived, from which list holds the link. Source: `crates/balaur_multiplayer/src/lobby.rs`, `Lobby.arriving`, `Lobby.links`, `Starting.links`.

```mermaid
stateDiagram-v2
    state "in Lobby.arriving" as Arriving
    state "in Lobby.links" as Admitted
    state "in Starting.links" as InMatch
    state "gone" as Gone
    [*] --> Arriving: listener accept
    Arriving --> Admitted: Hello accepted
    Arriving --> Gone: refused, closed, timeout, match started
    Admitted --> Gone: Bye or link closed
    Admitted --> InMatch: start
    InMatch --> [*]: begin
    Gone --> [*]
```

| State | What is true |
|---|---|
| in `Lobby.arriving` | Connected, with no Hello yet. Holds the time it arrived. |
| in `Lobby.links` | Has a slot and a roster row. |
| in `Starting.links` | Moves to the session in `begin`. |
| gone | Closed and dropped. |

| From | Trigger | To | What it does |
|---|---|---|---|
| none | `poll_host`, `listener.accept` | in `Lobby.arriving` | Stamps the time. |
| in `Lobby.arriving` | `admit`, protocol and token match, a slot is free | in `Lobby.links` | Roster row, `Control::Welcome`, roster broadcast. Tells `joined`. |
| in `Lobby.arriving` | `admit`, bad protocol, bad token or a full lobby | gone | `refuse` sends the reason and closes. |
| in `Lobby.arriving` | `poll_host`, link closed | gone | Dropped. |
| in `Lobby.arriving` | `poll_host`, past the timeout | gone | Closes. |
| in `Lobby.arriving` | `lobby::start` | gone | `refuse`, "the match has started". |
| in `Lobby.links` | `departures`, `Control::Bye` or link closed | gone | Closes. Removes the roster row, broadcasts the roster, tells `left`. |
| in `Lobby.links` | `lobby::start` | in `Starting.links` | Nothing else. |
| in `Starting.links` | `begin` | a `NetSession` link | `add_bound_peer` with the slot. |

Starts in `Lobby.arriving`. Ends in gone or in the session.

Refused or ignored: slots are the lowest free, capped at `players` or 64.

### Slot status

The roster reports this for each slot. It is derived in `players` from `MultiplayerState.absent`, the phase and the tick. Source: `crates/balaur_multiplayer/src/vocabulary.rs`, `Status`; `crates/balaur_multiplayer/src/lib.rs`, `MultiplayerState.absent`; `crates/balaur_multiplayer/src/api.rs`, `players`.

| State | What is true |
|---|---|
| `Present` (`"present"`, `STATUS_PRESENT`) | Not `Playing`, or no `absent` row, or `clock.tick` is before the row's tick. |
| `Absent` (`"absent"`, `STATUS_ABSENT`) | `Playing`, an `absent` row, and `clock.tick` at or past it. The slot's input is nil. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `Present` | Host: `settle` reads `Control::Bye`, or a link is silent or closed, then `depart` | `Absent` from `from` | `close_link`, broadcast `Control::Absent`, `set_absent`, tells `left`. |
| `Present` | Client: `settle` reads `Control::Absent` | `Absent` from `from` | Submits the leaver's last inputs, `set_absent`, tells `left`. |
| `Absent` | `begin` clears `absent`, or `reset` | `Present` | Nothing else. |

Starts in `Present`. `Absent` lasts until the match ends.

Refused or ignored: `depart` does nothing for a slot already absent. A lobby leaver loses its roster row, so it never reads `Absent`.

### Match role

`MultiplayerState` holds which end this machine is. Source: `crates/balaur_multiplayer/src/lib.rs`, `MultiplayerState.role`; `crates/balaur_multiplayer/src/vocabulary.rs`, `Role`.

```mermaid
stateDiagram-v2
    state "No role" as NoRole
    state "Host" as RoleHost
    state "Client" as RoleClient
    [*] --> NoRole
    NoRole --> RoleHost: host
    NoRole --> RoleClient: join
    RoleHost --> NoRole: reset
    RoleClient --> NoRole: reset
```

| State | What is true |
|---|---|
| `None` (nil) | No match. |
| `Some(Role::Host)` (`"host"`, `ROLE_HOST`) | Listening and playing slot 0. |
| `Some(Role::Client)` (`"client"`, `ROLE_CLIENT`) | Linked to a host. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `None` | `lobby::host` | `Some(Role::Host)` | See Match phase. |
| `None` | `lobby::join` | `Some(Role::Client)` | See Match phase. |
| any | `MultiplayerState::reset` | `None` | Clears every field but `events`. |

Starts in `None`. Never ends.

### Local slot

`MultiplayerState` holds this machine's own slot. Source: `crates/balaur_multiplayer/src/lib.rs`, `MultiplayerState.local`.

| State | What is true |
|---|---|
| `None` (`local_player()` nil) | No slot yet. |
| `Some(slot)` | This machine plays `slot`. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `None` | `lobby::host` | `Some(0)` | See Match phase. |
| `None` | `heard` reads `Control::Welcome` | `Some(slot)` | Tells `connected`. |
| `Some` | `reset` | `None` | Nothing else. |

Starts in `None`. Never ends.

Refused or ignored: `set_input` does nothing while this is `None` or during a re-simulated tick.

### Session in hand

`MultiplayerState` holds the running `NetSession` between ticks. Source: `crates/balaur_multiplayer/src/lib.rs`, `MultiplayerState.net`.

| State | What is true |
|---|---|
| `None` | Not playing, or the driver holds the session this frame. |
| `Some(NetSession)` | Playing, between frames. `session()` answers it. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `None` | `begin` | `Some` | Nothing else. |
| `Some` | `drive` starts its frame | `None` | Takes the session out. |
| `None` | `drive` ends its frame, match goes on | `Some` | Puts the session back with `owed`. |
| `None` | `drive` ends its frame, match over | `None` | The session is dropped. |
| `Some` | `leave`, or `reset` | `None` | `leave` closes the links first. `reset` drops the session. |

Starts in `None`. Never ends.

Refused or ignored: `drive` answers false for `Playing` with no session, and `App::tick` takes the frame.

### Leave asked

`MultiplayerState` holds a leave a script asked for while the driver held the session. Source: `crates/balaur_multiplayer/src/lib.rs`, `MultiplayerState.leave_asked`.

| State | What is true |
|---|---|
| `false` | No leave is waiting. |
| `true` | The next `settle` leaves the match. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `false` | `leave` while `Playing` with `net` empty | `true` | Nothing else. |
| `true` | `settle` | `false` | Broadcasts `Bye`, `end` with "left". |

Starts in `false`. Never ends.

### Desync told

`MultiplayerState` holds whether scripts have heard of the session's desync. Source: `crates/balaur_multiplayer/src/lib.rs`, `MultiplayerState.desync_told`.

| State | What is true |
|---|---|
| `false` | No `desync` event told in this match. |
| `true` | `desync` is queued or delivered. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `false` | `settle`, `NetSession::desync` is `Some` | `true` | Tells `desync` with the tick. The match goes on. |
| `true` | `begin`, `reset` | `false` | Nothing else. |

Starts in `false`. Never ends.

### Play began

`MultiplayerState` holds when play began, to time a link never heard from. Source: `crates/balaur_multiplayer/src/lib.rs`, `MultiplayerState.began`.

| State | What is true |
|---|---|
| `None` | Not playing. |
| `Some(Instant)` | `settle` times silent links from here. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `None` | `begin` | `Some(now)` | Nothing else. |
| `Some` | `reset` | `None` | Nothing else. |

Starts in `None`. Never ends.

### Match options

`MultiplayerState` holds what `host` or `join` opened with. Source: `crates/balaur_multiplayer/src/lib.rs`, `MultiplayerState.options`.

| State | What is true |
|---|---|
| `None` | No match. |
| `Some(Options)` | Timeout, slots, token and scene are read from here. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `None` | `lobby::host`, `lobby::join` | `Some` | Nothing else. |
| `Some` | `reset` | `None` | Nothing else. |

Starts in `None`. Never ends.

## WebSocket

### Script socket status

`WebsocketState` holds this for each socket a script opened, and `websocket.state(id)` answers it. Source: `crates/balaur_websocket/src/lib.rs`, `WebsocketState.status`, `WebsocketState.in_flight` and `mod state`.

```mermaid
stateDiagram-v2
    [*] --> CONNECTING: websocket connect
    CONNECTING --> OPEN: Open drained
    CONNECTING --> CLOSING: close
    OPEN --> CLOSING: close
    CLOSING --> CLOSING: Open drained
    CONNECTING --> CLOSED: Closed or Failed drained
    OPEN --> CLOSED: Closed or Failed drained
    CLOSING --> CLOSED: Closed or Failed drained
    CLOSED --> [*]
```

| State | What is true |
|---|---|
| `state::CONNECTING` (`"connecting"`, `STATE_CONNECTING`) | `connect` ran and no `Open` has drained. |
| `state::OPEN` (`"open"`, `STATE_OPEN`) | `Open` drained while `CONNECTING`. |
| `state::CLOSING` (`"closing"`, `STATE_CLOSING`) | `close` ran and no final event has drained. |
| `state::CLOSED` (`"closed"`, `STATE_CLOSED`) | No row: a final event drained, or the id names nothing. |

| From | Trigger | To | What it does |
|---|---|---|---|
| none | `WebsocketState::connect` | `CONNECTING` | Stores the handler, logs `websocket.connect`, spawns the worker through `io.start`. With no queue it reports `Failed`. |
| `CONNECTING` | `pump_websocket_system` drains `Open` | `OPEN` | Handler hears `open`. `host.wake(id)`. |
| `CONNECTING`, `CLOSING` | After its drain, the pump finds the socket's `deadlines` row passed | same | Sends `SocketCommand::Abandon`, drops the `sockets` row, and reports `Failed`, "the handshake took longer than N seconds" with cause `connect_timeout`, through `io.start`. The next pump drains it. |
| `CLOSING` | pump drains `Open` | same | Handler hears `open`. `host.wake(id)`. |
| `CONNECTING`, `OPEN` | `close` | `CLOSING` | Sends `SocketCommand::Close`. Answers whether a worker took it. |
| any | pump drains `Closed` | `CLOSED` | Removes status, sockets and handler. Handler hears `closed` with `code` and `reason`. No wake. |
| any | pump drains `Failed` | `CLOSED` | Same removal. Handler hears `error` with `reason` and `status`. `host.wake(id)`. |
| `OPEN`, `CLOSING` | pump drains `Message`, `Binary` | same | Handler hears `message` or `binary`. |

`Open` and a final event can drain in one pump. Handlers run after the drain, so a handler hearing `open` can read `closed` from `websocket.state`.

`WebsocketState.deadlines` holds a row only for a socket whose worker started, so a replay holds none and plays back the recorded `Failed`. `connect` adds it with `wake::at`, and the pump drops it on that socket's `Open`, `Closed` or `Failed`. A worker that opens as the deadline passes can still deliver `Open` before the `Failed`. The browser backend keeps no rows: its `pump` gives up on its own.

Starts in `CONNECTING`. Ends in `CLOSED`.

`websocket::in_flight()` counts the rows of `WebsocketState.in_flight`: `connect` adds one, and the pump removes it when it drains that socket's `Open`, `Failed` or `Closed`. 0 means every socket's first answer was delivered.

Refused or ignored: `send_text`, `send_bytes` and `close` answer false once `sockets` has no row, which is every socket during a replay. `close` still marks that row `CLOSING`. `send` is not refused while connecting. The browser backend calls `ws.send_*` and ignores the result. A payload that is not a string or bytes returns an error. An event for a removed id finds no handler, and still enters `WebsocketSnapshot` when one is inserted.

Held by a pause or a `process` mode: `pump_websocket_system` reads none of them. A handler runs through `call_on`, so a paused node hears it. A task awaiting the id stays suspended until its node can tick.

### Native socket worker

The thread behind one websocket holds this. The states are implicit in `spawn_socket` and `run`, apart from the `closing` flag and `closed_at`. Source: `crates/balaur_websocket/src/frames.rs`, `spawn_socket`, `run`, `closing`, `closed_at`.

```mermaid
stateDiagram-v2
    state "inside open" as Handshaking
    state "closing false" as Serving
    state "closing true" as Closing
    state "returned" as Ended
    [*] --> Handshaking
    Handshaking --> Serving: open ok
    Handshaking --> Ended: open failed
    Handshaking --> Ended: Abandon or queue gone
    Serving --> Closing: Close command or queue gone
    Serving --> Ended: peer close, EOF, error
    Closing --> Ended: peer close, EOF, error, grace passed
    Ended --> [*]
```

| State | What is true |
|---|---|
| inside `open` | Only DNS blocks. TCP, TLS and the upgrade sleep in the poll with no timeout. Commands other than `Abandon` are kept for `run`. |
| `closing == false` | Serving frames. The poll has no timeout. |
| `closing == true`, `closed_at` set | The close frame is sent. The poll waits at most what is left of `CLOSE_GRACE`, 5 seconds. |
| returned | The final event is reported and the thread ended. |

| From | Trigger | To | What it does |
|---|---|---|---|
| inside `open` | `open` succeeds | `closing == false` | Reports `SocketEvent::Open`, then `run`. |
| inside `open` | `open` fails | returned | Reports `Failed`, with `status` when the upgrade was refused. |
| inside `open` | `Handshake` reads `Abandon`, or the queue disconnects | returned | Reports nothing: the engine already reported the deadline. |
| `closing == false`, `closing == true` | `run` reads `Abandon` | returned | Reports nothing. |
| `closing == false` | `drain_commands` reads `Close`, or the queue disconnects | `closing == true` | `request_close` sends a close frame, 1000 "bye". |
| `closing == false` | `handle` reads a peer close frame | returned | Answers it. Reports `Closed` with its code and reason. |
| `closing == true` | `handle` reads a peer close frame | returned | Reports `Closed`. Sends no answer. |
| `closing == true` | `CLOSE_GRACE` passes | returned | Reports `Closed`, 1006, "the peer never answered the close". |
| either | `read_all` reads end of stream | returned | Reports `Closed`, 1006, empty reason. |
| either | `register`, `drain_commands`, `flush`, poll or a read fails | returned | Reports `Failed`. |

Starts inside `open`. An accepted peer starts at `run`. Ends in returned.

Commands queued during `open`, a `Close` among them, run first in `run`, in order.

Refused or ignored: a second `Close` does nothing. `drain_commands` still sends frames queued after a `Close`.

### Message assembly

A socket worker holds whether a fragmented message is being put together. Source: `crates/balaur_websocket/src/frames.rs`, `Inbox.open`.

| State | What is true |
|---|---|
| `false` | Between messages. |
| `true` | A text or binary frame started and no final frame has come. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `false` | `Inbox::push` reads a text or binary frame | `true` | Clears the buffer. A final frame goes straight back to `false`. |
| `true` | `Inbox::push` reads a final frame | `false` | Returns `Incoming`, which `deliver` reports. |

Starts in `false`. Never ends.

Refused or ignored: a continuation with no message open, a new message inside one, reserved bits or opcodes, and a message past 64 MiB are errors, and the connection reports `Failed`.

### Websocket listener

A `WebsocketListener` holds a bound port. The state is implicit: whether the value exists, and whether its accept thread still runs. Source: `crates/balaur_websocket/src/listener.rs`, `WebsocketListener`, `_stop`, `accept_until_dropped`.

```mermaid
stateDiagram-v2
    state "alive, accepting" as Accepting
    state "alive, thread returned" as Stopped
    state "dropped" as Dropped
    [*] --> Accepting: bind
    Accepting --> Dropped: listener dropped
    Accepting --> Stopped: poll failed
    Stopped --> Dropped: listener dropped
    Dropped --> [*]
```

| State | What is true |
|---|---|
| alive, accepting | The accept thread sleeps in its poll and hands each knock a thread. `upgrading` holds each peer's queue and `Deadline` until it upgrades or is let go. |
| alive, thread returned | The poll failed, so no new knock gets a thread. |
| dropped | `_stop` is gone, so the accept thread returns at its next wake. |

| From | Trigger | To | What it does |
|---|---|---|---|
| none | `WebsocketListener::bind`, `bind_with_timeout` | alive, accepting | Binds and spawns the accept thread. `bind` gives each peer `[websocket] handshake_timeout_seconds`. |
| alive, accepting | The listener is dropped | dropped | The command queue disconnects. Each peer still upgrading gets `Abandon`. |
| alive, accepting | The poll fails with anything but `Interrupted` | alive, thread returned | Logs a warning. |
| alive, thread returned | The listener is dropped | dropped | Nothing else. |

Starts alive, accepting. Ends dropped.

Refused or ignored: `bind` returns an error while a recording plays, a tick re-runs, or the port will not bind.

### Accepted websocket peer

One knock at a listener holds this on its own thread. The states are implicit in `serve`. Source: `crates/balaur_websocket/src/listener.rs`, `serve`, `upgrade`.

```mermaid
stateDiagram-v2
    state "inside upgrade" as Upgrading
    state "inside frames run" as Serving
    state "discarded" as Discarded
    state "returned" as Ended
    [*] --> Upgrading: TCP accept
    Upgrading --> Serving: upgrade ok
    Upgrading --> Discarded: upgrade failed or listener gone
    Upgrading --> Discarded: deadline passed at accept
    Serving --> Ended: run returned
    Discarded --> [*]
    Ended --> [*]
```

| State | What is true |
|---|---|
| inside `upgrade` | `Peer::Knocked` was sent with a `Deadline` and `wake::at` was asked for it. The server half of the handshake sleeps in this thread's poll. |
| inside `frames::run` | `Peer::Upgraded` is queued for `accept` and `Open` is reported. The worker runs as above. |
| discarded | No `Connection` exists and no event was reported. |
| returned | The final event is reported. |

| From | Trigger | To | What it does |
|---|---|---|---|
| inside `upgrade` | `upgrade` succeeds | inside `frames::run` | Sends `Peer::Upgraded`, reports `SocketEvent::Open`. |
| inside `upgrade` | `WebsocketListener::accept` finds the deadline passed | discarded | Sends `Abandon`. The thread drops the socket and logs nothing. |
| inside `upgrade` | `upgrade` fails | discarded | Logs a warning. |
| inside `upgrade` | `arrivals.send` fails | discarded | Nothing else. |
| inside `frames::run` | `run` returns | returned | Reports the final event. |

Starts inside `upgrade`. Ends in returned or discarded.

### Browser socket entry

The browser backend's `LIVE` list holds this for each `WebSocket`. Source: `crates/balaur_websocket/src/browser.rs`, `LiveSocket.finished`.

| State | What is true |
|---|---|
| `false` | Kept in `LIVE`. `pump` flushes its commands each tick. |
| `true` | The next `pump` drops the entry and its callbacks. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `false` | `onclose` | `true` | Reports `Closed`, code 1006 with no `CloseEvent`. |
| `false` | `onerror` | `true` | Reports `Failed`. |
| `true` | `pump` | entry gone | Nothing else. |

Starts in `false`. Ends with the entry gone.

Refused or ignored: an unreadable frame reports `Failed` and leaves this `false`. A `Close` command or a disconnected queue calls `ws.close` with 1000 "bye" and keeps the entry.

## WebTransport

### Native link worker

The thread behind one `WebTransportLink` holds this. The states are implicit in `dial`, `serve` and `pump`. Source: `crates/balaur_webtransport/src/link.rs`, `dial`, `serve`, `pump`.

```mermaid
stateDiagram-v2
    state "connecting" as Connecting
    state "inside pump" as Pumping
    state "ended" as Ended
    [*] --> Connecting
    Connecting --> Pumping: reliable stream ready
    Connecting --> Ended: failure
    Pumping --> Ended: first task returned
    Ended --> [*]
```

| State | What is true |
|---|---|
| connecting | A dialer awaits `connect` then `open_bi`. An acceptor awaits `accept_bi`. |
| inside `pump` | Three tasks run: `read_datagrams`, `read_reliable`, `write_outbound`. |
| ended | `LinkEvent::Closed` is reported and the thread or task is done. |

| From | Trigger | To | What it does |
|---|---|---|---|
| connecting | `open_bi` or `accept_bi` succeeds | inside `pump` | Reports `LinkEvent::Open`. |
| connecting | No runtime, `connect` fails, or no stream | ended | Reports `Closed` with "no runtime: …", the failure, or "no reliable stream: …". |
| inside `pump` | `read_datagrams` returns | ended | Reason is "the session ended: …" or "the engine dropped the link". |
| inside `pump` | `read_reliable` returns | ended | Reason is "the reliable stream ended: …", "a peer announced a N byte message", "a reliable message was cut short: …" or "the engine dropped the link". |
| inside `pump` | `write_outbound` reads `LinkCommand::Close` | ended | `session.close`. Reason is "closed by the engine". |
| inside `pump` | `write_outbound` returns otherwise | ended | Reason is "the reliable stream closed: …" or "the engine dropped the link". |

Starts in connecting. Ends in ended. The first task to return says why, and `pump` aborts the others.

Refused or ignored: a datagram send that fails only logs a warning, as does a reliable message too long to frame.

### WebTransport server

A `WebTransportServer` holds a bound UDP port, and its worker thread holds the state. The states are implicit in `listen`, with `Serving.live` counting peers. Source: `crates/balaur_webtransport/src/link.rs`, `listen`, `accept_until_dropped`, `refuse_while_serving`, `Serving.live`; `crates/balaur_webtransport/src/lib.rs`, `WebTransportServer._stop`.

```mermaid
stateDiagram-v2
    state "inside accept_until_dropped" as Accepting
    state "inside refuse_while_serving" as Refusing
    state "ended" as Ended
    [*] --> Accepting: bind
    Accepting --> Refusing: server dropped or endpoint stopped
    Refusing --> Ended: last peer ended or endpoint stopped
    Ended --> [*]
```

| State | What is true |
|---|---|
| inside `accept_until_dropped` | Each session that opens goes to `arrivals`. |
| inside `refuse_while_serving` | The server is gone and `Serving.live > 0`. A newcomer gets a 503. |
| ended | `Serving.live == 0`, or the endpoint stopped. |

| From | Trigger | To | What it does |
|---|---|---|---|
| none | `WebTransportServer::bind_with` | `accept_until_dropped` | Returns the bound address. |
| `accept_until_dropped` | `request.ok` succeeds | same | Sends the peer to `arrivals`, `Serving.live` plus one, spawns `serve`. |
| `accept_until_dropped` | `request.ok` fails | same | Logs a warning. |
| `accept_until_dropped` | `_stop` dropped, `accept` answers `None`, or `peers.send` fails | `refuse_while_serving` | Nothing else. |
| `refuse_while_serving` | A newcomer arrives | same | `request.reject(503)`. |
| `refuse_while_serving` | `Serving.live` reaches 0, or `accept` answers `None` | ended | Nothing else. |
| any | A peer's `serve` ends | same | `Serving.live` minus one, `ended.notify_one`. |

Starts in `accept_until_dropped`. Ends in ended.

Refused or ignored: `bind_with` returns an error while a recording plays, a tick re-runs, or the address or the bind fails.

### Browser WebTransport session

Each browser `WebTransport` holds this across a JS handle and a `LiveLink`. Source: `crates/balaur_webtransport/src/browser.rs`, `bt_open`, `handle.reliable`, `handle.datagrams`, `handle.closed`, `LiveLink.finished`.

```mermaid
stateDiagram-v2
    state "handle.reliable null" as Opening
    state "writers set" as Ready
    state "handle.closed true" as HandleClosed
    state "LiveLink.finished true" as Finished
    [*] --> Opening: bt_open
    [*] --> Finished: constructor threw
    Opening --> Ready: ready and stream
    Opening --> Finished: setup failed or wt closed
    Ready --> Finished: wt closed or read failed
    Ready --> HandleClosed: bt_close
    Opening --> HandleClosed: bt_close
    HandleClosed --> Finished: wt closed
    Finished --> [*]
```

| State | What is true |
|---|---|
| `handle.reliable == null` | `ready` or the stream is pending. `bt_send` drops what it is given. |
| writers set | `on_open` fired. `bt_send` writes. |
| `handle.closed == true`, `finished == false` | `bt_close` ran. `bt_send` and `bt_close` do nothing. |
| `LiveLink.finished == true` | `on_closed` ran. The next `pump` drops the entry. |

| From | Trigger | To | What it does |
|---|---|---|---|
| none | `new WebTransport` throws | `finished == true` | `on_closed(e)`. `bt_open` returns null and `dial` keeps no `LiveLink`. |
| none | `bt_open` | `handle.reliable == null` | Registers the `closed` and `ready` handlers. |
| `handle.reliable == null` | `wt.ready`, then `createBidirectionalStream` | writers set | `on_open` reports `LinkEvent::Open`. Starts two read loops. |
| any | `die`: `wt.closed` settles, or setup or a read fails | `finished == true` | Sets `handle.closed`. `on_closed` reports `LinkEvent::Closed`. |
| any | `pump` reads `LinkCommand::Close`, or its queue disconnected | `handle.closed == true` | `bt_close` calls `wt.close`. The entry stays. |
| `finished == true` | `pump` | entry gone | Nothing else. |

Starts in `handle.reliable == null`. Ends with the entry gone. `pump` runs from `WebTransportLink::receive`.

## HTTP

### One request

`HttpState` holds each `http.request` from its id to its delivered end. This state is derived, from which tables hold the id. Source: `crates/balaur_http/src/lib.rs`, `HttpState.in_flight`, `cancelled`, `cancelled_now`, `pump_http_system`.

```mermaid
stateDiagram-v2
    state "in in_flight" as InFlight
    state "in cancelled and cancelled_now" as CancelUntold
    state "in cancelled only" as CancelTold
    state "in no table" as Finished
    [*] --> InFlight: http request
    InFlight --> Finished: Response or Error drained
    InFlight --> CancelUntold: http cancel
    CancelUntold --> CancelTold: next pump
    CancelTold --> Finished: late reply drained
    Finished --> [*]
```

| State | What is true |
|---|---|
| in `in_flight` | The cancel flag is held. The job is queued or running. |
| in `cancelled` and `cancelled_now` | Cancelled, with the waiter not yet woken. Out of `in_flight`. |
| in `cancelled` only | The waiter woke. A late reply is expected. |
| in no table | Finished. |

| From | Trigger | To | What it does |
|---|---|---|---|
| none | `HttpState::request` | in `in_flight` | Logs `http.request`, submits to the pool through `io.start`. A replay submits nothing. |
| in `in_flight` | `pump_http_system` drains `Progress` or `Sent` | same | Emits `http_progress` with `progress` or `upload`, heard as `on_http_progress`. No wake. |
| in `in_flight` | Pump drains `Response` or `Error` | in no table | Removes the row and wakes the id with `response` or `error`. |
| in `in_flight` | `HttpState::cancel` | in `cancelled` and `cancelled_now` | Sets the flag, answers true. |
| in `cancelled` and `cancelled_now` | Next pump | in `cancelled` only | Wakes the id with `cancelled`. |
| in `cancelled` | Pump drains `Progress` or `Sent` | same | Dropped. |
| in `cancelled` | Pump drains `Response` or `Error` | in no table | Dropped, and nothing wakes. |

Starts in `in_flight`. Ends in no table.

`http::in_flight()` counts the rows of `in_flight` plus those of `cancelled_now`: every request whose answer, `cancelled` included, is still to be delivered. 0 means every waiter woke.

Refused or ignored: `cancel` answers false once the id left `in_flight`. A timeout out of range, a bad option type, `body` beside `body_bytes`, or a `body_bytes` item outside 0 to 255 returns an error at the call. An HTTP 4xx or 5xx is a `Response`. The browser backend ignores the flag and only drops the reply.

Held by a pause or a `process` mode: `pump_http_system` reads none of them. A task awaiting the id stays suspended until its node can tick.

### Request job on a worker

A worker in the pool holds one request's execution, on native builds. The states are implicit in `run`, `perform` and `stream_to_file`, with `Job.cancel` as the flag and `<path>.part` as the file. Source: `crates/balaur_http/src/request.rs`, `Job`, `run`, `perform`, `stream_to_file`.

```mermaid
stateDiagram-v2
    state "queued" as Queued
    state "inside perform" as Performing
    state "inside stream_to_file" as Streaming
    state "reported" as Reported
    [*] --> Queued: submit
    Queued --> Performing: worker takes it
    Queued --> Reported: flag set
    Performing --> Streaming: 2xx with save_to
    Performing --> Reported: done or error
    Streaming --> Reported: EOF, flag set, or error
    Reported --> [*]
```

| State | What is true |
|---|---|
| queued | In the `balaur_core::task::Pool` waiting list, first in first out. |
| inside `perform` | The request runs. The flag is not read here. |
| inside `stream_to_file` | The body lands in `<path>.part`. The flag is read before each chunk. |
| reported | The final event is sent. |

| From | Trigger | To | What it does |
|---|---|---|---|
| queued | `run`, flag set | reported | `Error` with the message `"cancelled"`. The request never goes out. |
| queued | `run`, flag clear | inside `perform` | Nothing else. |
| inside `perform` | 2xx and `save_to` | inside `stream_to_file` | Creates `<path>.part`. |
| inside `stream_to_file` | Flag set | reported | Removes `.part`. `Error` with the message `"cancelled"`. |
| inside `stream_to_file` | End of body | reported | Renames over the target, a final `Progress`, `Response` with `saved`. |
| inside `stream_to_file` | A read or write fails | reported | `Error`. `.part` stays on disk. |
| inside `perform` | Done, or failed | reported | `Response` or `Error`. |

Starts queued. Ends reported.

Refused or ignored: dropping the pool clears the queue, and a queued job then reports nothing. An unsupported method is an `Error`.

### HTTP pool

`HttpState` holds the workers, made with the first request. Source: `crates/balaur_http/src/lib.rs`, `HttpState.pool`.

| State | What is true |
|---|---|
| `None` | No request has been submitted. |
| `Some(Pool)` | Workers exist, up to `max_parallel`. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `None` | `HttpState::request`, inside `io.start` | `Some` | `Pool::new`. |

Starts in `None`. Ends in `Some` for the life of the state.

Refused or ignored: a replay never makes it, because `io.start` does not run.

## Gamend

The client is the library's Gamend addon, Balaur Script over `http` and `websocket`, written in Gamend's `clients/balaur_template/`. Its states live in the script store and on each socket's node, so a replay rebuilds them from the two modules' recorded arrivals.

### Realtime socket

A `Socket` holds where it is between one connection and the next. Source: `editor/library/addons/gamend/socket.bs`, `Socket.phase`, `linked`, `joined`.

```mermaid
stateDiagram-v2
    [*] --> waiting: client::connect
    waiting --> renewing: due, token stale
    waiting --> dialing: due, token fresh
    renewing --> dialing: renewal ok
    dialing --> renewing: refused before open, first refusal
    dialing --> live: user channel joined
    dialing --> waiting: dropped, opened before
    live --> waiting: dropped, or retry_network
    renewing --> waiting: renewal failed, opened before
    dialing --> ended: dropped, never opened or out of tries
    live --> ended: close, or out of tries
    waiting --> ended: close, or no session
    renewing --> ended: close, or renewal failed
    ended --> [*]
```

| State | What is true |
|---|---|
| `waiting` | Sitting out a back-off until `retry_at` on the wall clock; at first, until the next frame. |
| `renewing` | `renew` is trading the refresh token through `core::renew`. |
| `dialing` | A `websocket` connection is asked for. `linked` once it opened, then the own-user join waits for its reply. |
| `live` | The user channel is joined: calls, rejoins and heartbeats run. |
| `ended` | Closed for good. `row()` says why until the next `connect` frees the node. |

| From | Trigger | To | What it does |
|---|---|---|---|
| none | `core::connect` | `waiting` | A child node under the game's, `socket.bs` attached, `set_process("always")`. |
| `waiting` | `update`, `retry_at` reached, token stale or with no `expires_at` | `renewing` | `node.call("renew")`. |
| `waiting` | `update`, `retry_at` reached, token fresh | `dialing` | `websocket::connect` on the socket's node, `on_event` `heard`. |
| `waiting` | `begin`, no session | via `dropped` | Reason is "connect needs a logged-in session". |
| `renewing` | renewal ok | `dialing` | Dials with the new token. |
| `renewing` | renewal failed | via `dropped` | The reason is the refresh's. |
| `dialing` | websocket `open` | same, `linked` | Sends the own-user `phx_join`. |
| `dialing` | websocket `error` before `linked`, status 401 or 403 (any in a browser), not yet renewed | `renewing` | Sets `renewed`. |
| `dialing` | own-user join reply `ok`, first time | `live` | Sets `opened_once`, clears `renewed`. Answers `connect` and tells the node `open`, then sends what was queued. |
| `dialing` | own-user join reply `ok`, after a drop | `live` | Clears `renewed`. `rejoin` joins every topic again. |
| `dialing` | own-user join reply not `ok` | via `dropped` | Reason is "joining the user channel was refused: …". |
| `dialing`, `live` | websocket `closed` or `error`, a frame that is no 5-element array, or a heartbeat unanswered | via `dropped` | An empty reason reads "closed". |
| `dialing`, `live` | `retry_network` | via `dropped` | Reason is "interrupted by the game". |
| any but `ended` | `close` | `ended` | Fails what is pending, tells the node `closed`. |
| via `dropped` | `opened_once` and `tries + 1 <= 8` | `waiting` | Fails pending calls, clears rejoins, closes the connection. Tells the node `reconnecting`. |
| via `dropped` | `opened_once` and tries exceeded | `ended` | Tells the node `error`, "gave up after 8 tries: …". |
| via `dropped` | `opened_once == false` | `ended` | Answers `connect` and tells the node `error` with the reason. |

Starts in `waiting`. Ends in `ended`.

Refused or ignored: before the first open a call is queued; after it, in `waiting` and `renewing`, a join, push or hook answers "the socket is reconnecting", and a leave drops its topic and answers `ok`. An event from an earlier connection's `websocket` id is ignored. A frame goes whatever `send_text` answers: a dead link says so with its own `closed`, which a replay reproduces.

Held by a pause or a `process` mode: never, the node runs `always`. A switch away from the scene it hangs in frees it with the scene; a socket made under a node beside the scene outlives the switch.

### Reconnect tries

A `Socket` counts drops since its last full reopen. Source: `socket.bs`, `Socket.tries`.

| State | What is true |
|---|---|
| `0` | No drop since the last reopen. |
| `1` to `RECONNECT_TRIES` (8) | The back-off is 1, 2, 4, 8, 16, then 30 seconds. |
| over `RECONNECT_TRIES` | The socket ends within that `dropped` call. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `n` | `dropped`, `opened_once` | `n + 1` | Waits or ends. |
| `n` | `reopened` | `0` | Tells the node `reopened` with `lost`. |

Starts in `0`. Ends over `RECONNECT_TRIES`.

### A topic on a socket

A `Socket` holds each channel the game asked for. This state is derived, from which map holds the topic. Source: `socket.bs`, `Socket.topics`, `rejoining`, `crashed`, `crash_refs`, `lost`.

| State | What is true |
|---|---|
| in `topics` | Joined, or its join awaits its reply. A reconnect asks for it again. |
| in `rejoining` | A reconnect's join awaits its reply. Still in `topics`. |
| in `crashed` | The server's channel crashed (`phx_error`); joined again at `at`, with the attempt. |
| in `crash_refs` | A crashed channel's join awaits its reply. |
| gone | In none. `lost` names it if a reconnect refused it, until `reopened` takes the list. |

| From | Trigger | To | What it does |
|---|---|---|---|
| none | `join` on a `live` socket | in `topics` | Sends `phx_join`, the call pending by ref. |
| in `topics` | its join reply not `ok` | gone | Answers the call. |
| in `topics` | `phx_error` | in `crashed`, attempt 1 | Due in 1 second. Tells the node. |
| in `topics`, `crashed` | `phx_close` | gone | Tells the node. |
| in `topics` | `leave` | gone | Sends `phx_leave`. |
| in `crashed` | `leave` | gone | No frame: the server's channel is gone. Answers `ok`. |
| in `crashed` | `update`, `at` reached | in `crash_refs` | Sends the join. |
| in `crash_refs` | reply refused, attempt below 8 | in `crashed`, next attempt | Waits `backoff(attempt)`. |
| in `crash_refs` | reply refused, attempt 8 | gone | Nothing else. |
| in `crashed`, `crash_refs` | `dropped` | in `topics` | Both are cleared, and the reconnect asks again. |
| in `topics` | `rejoin` after a reconnect | in `rejoining` | Sends the join. |
| in `rejoining` | reply `ok` | in `topics` | `reopened` once none are left. |
| in `rejoining` | reply not `ok` | gone | Pushed to `lost`. `reopened` once none are left. |

Refused or ignored: a push or a leave on a topic with no join ref answers "not joined to …" and leaves the connection up. A `phx_error` for a topic the game never joined does nothing; the own-user topic is joined again with an empty payload.

### Heartbeat

A `Socket` holds the heartbeat in flight for one connection. Source: `socket.bs`, `Socket.beat_ref`, `beat_at`.

| State | What is true |
|---|---|
| `""` | The next beat may go at `beat_at`. |
| a ref | A beat is unanswered. |

| From | Trigger | To | What it does |
|---|---|---|---|
| `""` | `update`, `live`, `beat_at` reached | a ref | Sends it on `phoenix`; the next is due 30 seconds on. |
| a ref | a frame on `phoenix`, or with that ref | `""` | Swallows it. |
| a ref | `update`, `beat_at` reached | via `dropped` | Reason is "the server missed a heartbeat; the connection is dead". |

Starts in `""` with each dial. Ends with the connection.

### Server pointer

The script store holds the server `client::configure` named. Source: `core.bs`, `URL_KEY`, `target`.

| State | What is true |
|---|---|
| empty | Calls go to `target()`: `GAMEND_URL`, else the editor's `editor/gamend/server` pick of `[gamend] url` and `local_url`, else the local one in a run from the sources. |
| a url | Calls go there. |

| From | Trigger | To | What it does |
|---|---|---|---|
| any | `client::configure(url, plugin)` | `url`, empty for `[gamend]`'s | A different server than before signs out here. |

Starts empty. Never ends.

### Signed-in session

The script store holds who is signed in, and `auth::session()` answers it. Source: `core.bs`, `SESSION_KEY`, `held`, `hold`, `stale`.

| State | What is true |
|---|---|
| none (`auth::session()` nil) | Calls go without a bearer. A socket ends with "connect needs a logged-in session". |
| a session, fresh | The bearer is sent. A socket dials with no renewal. |
| a session, stale | Past `expires_at`, within 30 seconds of it, or with no `expires_at`. A socket renews before it dials. |

| From | Trigger | To | What it does |
|---|---|---|---|
| any | `client::login_device`, `login_email`, `login_google`, `login_apple`, `login_steam` or `confirm_registration` succeeds | fresh | `expires_at` is now plus `expires_in`. |
| any | `auth::sign_in(provider)` completes at the provider's page | fresh | Through `restore`, and kept in the `gamend` save slot. |
| a session | `core::rest` gets a 401, `renew` succeeds | fresh | The call is made once more. |
| a session | a socket's `renew` succeeds | fresh | The socket dials. |
| any | `auth::restore(map)` with an `access_token` | fresh or stale, by its `expires_at` | Answers true. |
| any | `auth::restore(nil)`, or `configure` to another server | none | Answers true. |

Starts as none. Never ends.

Refused or ignored: a failed sign-in or renewal leaves the session as it was, and a call whose renewal failed answers its 401. `restore` answers false for a map with no `access_token`.

### One call

A REST call is one task of its caller's, from `core::rest` to its answer; a socket call is one entry in its `Socket`'s `pending`, answered through an event the socket's node sends. Source: `core.bs`, `rest`, `send`; `socket.bs`, `Socket.pending`, `queued`, `command`.

| From | Trigger | To | What it does |
|---|---|---|---|
| none | `core::rest`, from a generated call | waiting on `http` | Waits for the clock's first reading, then `http::request` with the session's bearer and `x-gamend-session`. |
| waiting on `http` | a 401 with a refresh token | waiting on `http` again | After one `renew`. |
| waiting on `http` | the answer | answered | `{ kind: "rest", status, body, ms }`, the body decoded, or `{ kind: "error", error }`. |
| none | `client::join`, `leave`, `core::push`, a hook | queued, in `pending`, or answered | By the socket's phase, as above. |
| in `pending` | reply by ref | answered | `{ kind: "reply", status, response, ms }`. |
| in `pending` | the connection ended | answered | `error`, "the connection ended before the reply". |
| none | a socket call with no socket | answered | `error`, "no such gamend socket", on the next frame. |

### Activity row status

The addon's activity log holds this for each call `core` and the socket sent, and `activity::rows()` reads it. It lives in the script store, one key per row. Source: `activity.bs`, `Entry.status`.

| State | What is true |
|---|---|
| `"waiting"` (`WAITING`) | No answer. `ms` is nil. |
| `"ok"` | A sign-in answered. |
| status digits | A REST call answered with this HTTP status. |
| reply's `status` | A socket reply answered. |
| message or reason text | The call failed, or a connect row's socket failed to open. |
| `"open"` | A connect row opened. |
| `""` | A `message`, `reconnecting`, `reopened`, `closed` or `error` row from `client::route`, fixed when made. |

| From | Trigger | To | What it does |
|---|---|---|---|
| none | `activity::started` | `"waiting"` | Answers the row's `seq`. |
| none | `activity::noted` | `""` | Keeps the payload or the text. |
| `"waiting"` | `activity::finished(seq, answer)`, from `core` or the socket | the answer | Sets `ms` and keeps `reply`. |

Starts in `"waiting"` or `""`. Ends when the push 200 rows later takes its key, or `activity::clear()` runs.

Refused or ignored: rows past the newest 50 lose `args` and `reply`. An answer to a row already pushed out of the ring changes nothing.

## Platform

### Signed-in player

`PlatformState` holds who the store says is playing. Scripts read it with `platform.player()`. Source: `crates/balaur_platform/src/lib.rs`, `PlatformState.player`.

| State | What is true |
|---|---|
| `None` (nil) | No sign-in has landed, or the player signed out. |
| `Some(Player)` (`id` and `alias`) | The latest `SignedIn`. |

| From | Trigger | To | What it does |
|---|---|---|---|
| any | `pump_platform_system` drains `SignedIn` | `Some(player)` | Emits `platform_event` with `signed_in`, heard as `on_platform_event`. Wakes the request. |
| any | `pump_platform_system` drains `SignedOut` | `None` | Emits `platform_event` with `signed_out`. Wakes request 0. |

Starts in `None`. Never ends.

Refused or ignored: `Failed` and `Unsupported` leave it as it was.

### One platform call

`PlatformState` holds a `platform.*` call from its id to its answer. This state is derived from `pending`. Source: `crates/balaur_platform/src/lib.rs`, `PlatformState.pending`, `PlatformState::start`, `PlatformState::issue`, `PlatformState::release`.

```mermaid
stateDiagram-v2
    state "in pending" as Held
    state "issued" as Issued
    state "answered" as Answered
    state "discarded" as Discarded
    [*] --> Held: write on a tick that can roll back
    [*] --> Issued: anything else
    Held --> Issued: tick settled
    Held --> Discarded: tick re-run
    Issued --> Answered: event drained
    Discarded --> [*]
    Answered --> [*]
```

| State | What is true |
|---|---|
| in `pending` | A write held as tick, id and call, on a tick a late input can still undo. |
| issued | The backend has it. |
| answered | Its event was drained and the id woken. |
| discarded | It left `pending` without being issued. |

| From | Trigger | To | What it does |
|---|---|---|---|
| none | `start`, `Call::writes` and `clock.tick >= clock.settled` | in `pending` | Logs `platform.call`. |
| none | `start`, otherwise | issued | Logs `platform.call`, then `issue`. With no session `settled` is `u64::MAX`, so a write goes out at once. |
| in `pending` | `release` in the pump, tick before `settled`, not suppressed | issued | `issue`. |
| in `pending` | Pump, tick at or past `clock.tick` | discarded | No event. |
| issued | `issue`, no backend | answered at the next pump | `Unsupported`. |
| issued | Pump drains its event | answered | Wakes the id through `handler::wake_all`. |

Starts in `pending` or issued. Ends answered or discarded.

Refused or ignored: `issue` starts nothing during a replay or a re-simulated tick, because the recording answers there. The pump calls `PlatformBackend::discard` instead of `pump` on those ticks.

Held by a pause or a `process` mode: `pump_platform_system` reads none of them. A task awaiting the id stays suspended until its node can tick.

### Store backend

`PlatformState` holds which store answers. Source: `crates/balaur_platform/src/lib.rs`, `PlatformState.backend`.

| State | What is true |
|---|---|
| `None` (`platform.backend()` answers `"none"`) | Every call answers `unsupported`. |
| `Some(backend)` (`backend.name()`) | The backend answers. |

| From | Trigger | To | What it does |
|---|---|---|---|
| any | `set_backend` | `Some(backend)` | The last caller wins. |

Starts in `None`. Never ends.

## Not states

| Name | Source | Values | What it is |
|---|---|---|---|
| `Delivery` | `crates/balaur_net/src/transport.rs` | `Reliable`, `Datagram` | The promise one payload was sent under. |
| `Message` | `crates/balaur_net/src/netsession.rs` | `Inputs`, `Digest`, `Ping`, `Pong`, `Control` | One thing a peer says to another. |
| `Control` | `crates/balaur_multiplayer/src/wire.rs` | `Hello`, `Welcome`, `Refuse`, `Roster`, `Start`, `Absent`, `Bye` | The lobby and match messages the host and its players send reliably. |
| `EventKind` | `crates/balaur_multiplayer/src/vocabulary.rs` | `Connected` (`"connected"`), `Failed` (`"error"`), `Joined` (`"joined"`), `Left` (`"left"`), `Started` (`"started"`), `Desync` (`"desync"`), `Closed` (`"closed"`) | The `kind` of one `on_multiplayer_event` map, each an `EVENT_*` constant. |
| `SocketEvent` | `crates/balaur_websocket/src/lib.rs` | `Open`, `Message`, `Binary`, `Closed`, `Failed` | One report from a socket worker, recorded and replayed through `ExternalIo`. |
| `kind` | `crates/balaur_websocket/src/lib.rs` | `"open"`, `"message"`, `"binary"`, `"closed"`, `"error"` | The `kind` of a websocket event map, each an `EVENT_*` constant. |
| `SocketCommand` | `crates/balaur_websocket/src/lib.rs` | `SendText`, `SendBytes`, `Close`, `Abandon` (native) | What the engine asks a socket worker to do. |
| `Arrival` | `crates/balaur_websocket/src/connection.rs` | `Opened`, `Text`, `Binary`, `Closed`, `Failed` | What `Connection::receive` returns per `SocketEvent`. |
| `LinkEvent` | `crates/balaur_webtransport/src/lib.rs` | `Open`, `Payload`, `Closed` | One report from a link worker. |
| `LinkCommand` | `crates/balaur_webtransport/src/lib.rs` | `Send`, `Close` | What the engine asks a link worker to do. |
| `HttpEvent` | `crates/balaur_http/src/lib.rs` | `Response`, `Progress`, `Sent`, `Error` | One report from a request worker. |
| `kind` | `crates/balaur_http/src/lib.rs` | `"response"`, `"progress"`, `"upload"`, `"cancelled"`, `"error"` | The `kind` of an HTTP event map. `"cancelled"` comes from the pump and has no `HttpEvent`. |
| `PlatformEvent` | `crates/balaur_platform/src/lib.rs` | `SignedIn`, `SignedOut`, `Done`, `Scores`, `Read`, `Failed`, `Unsupported` | One report from a store backend. Unsolicited ones arrive under request 0. |
| `kind` | `crates/balaur_platform/src/lib.rs` | `"signed_in"`, `"signed_out"`, `"done"`, `"scores"`, `"read"`, `"unsupported"`, `"error"` | The `kind` of a platform event map. |
| `Call` | `crates/balaur_platform/src/lib.rs` | `SignIn`, `Unlock`, `Progress`, `SubmitScore`, `Scores`, `CloudRead`, `CloudWrite`, `SetPresence` | One call on its way to a backend. `Call::writes` picks the ones a rollback must wait for. |
