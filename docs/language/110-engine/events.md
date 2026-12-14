---
title: Events
description: "Events between scripts in Balaur Script: emit, listen and on_ methods, how delivery works, and how to await the next event."
image: /img/social/scripting.png
sidebar_position: 4
---

# Events

An event is a name and a payload, sent to whoever hears it. A script declares the events it sends. A node
hears one through a row of its scene, or through `events::listen` when code finds the sender, and its script
answers as `on_<name>`.

```bs
// scripts/enemy.bs
/// The enemy was struck; the payload holds the `damage`.
event hit;

/// An enemy reached the gate, said from no node with the enemy's name.
event alarm;

pub class Enemy {
    node: Node,
}

impl Enemy {
    pub fn strike(damage: int) {
        self.node.emit("hit", { "damage": damage });
    }

    pub fn reach_gate() {
        events::emit("alarm", self.node.name());
    }
}
```

The tower hears the alarm from every enemy through a row on its node, written in the scene:

```toml
[[nodes]]
name = "Tower"
script = { source = "scripts/tower.bs" }
bindings = { rows = [{ event = "emitted:alarm", from = "*" }] }
```

The enemy it watches is one it looks up at run time, so that hearing is code:

```bs
// scripts/tower.bs
pub class Tower {
    node: Node,
    enemy: Node,
    damage: int,
}

impl Tower {
    pub fn init() {
        self.enemy = scene::root().get_node(scene::variable("target").as_str());
        events::listen(self.node, "hit", self.enemy);
    }

    pub fn on_hit(payload: any, source: Node) {
        self.damage += payload["damage"].as_int();
        log::info("{source.name()} has taken {self.damage}");
    }

    pub fn on_alarm(payload: any) {
        log::warn("alarm: {payload}");
    }
}
```

- A row with `from` hears another node's event: `from` is a path from the row's node, or `"*"` for every
  sender and for an event sent from no node. With no `value`, it calls `on_<name>`.
- `events::listen(node, name, from)` hears only that emitter. Leave out `from` to hear every one.
- `events::listen(node, name, from, data)` hands `data` to the handler with every event. A form passes the
  row a widget belongs to. Listening again replaces it.
- A handler is `on_<name>(payload, source, data)`. `source` is the node that sent the event, nil for one
  sent from no node. A handler may leave out `data`, or both.
- `node.emit(name, payload)` sends from a node, and `events::emit(name, payload)` from no node.
- `events::stop_listening` ends a listen, and a freed node stops by itself.
- A subscription is a node and a name. There are no closures to keep alive.

A row is read before the game runs, so `balaur events` and the editor's Event map show it. Use
`events::listen` for a sender code makes or looks up: a spawned enemy, a node found by a variable.

## Declaring an event

`event hit;` at the top of a file names an event the script sends. The `///` lines above it are its
description. The compiler reads the item without running the script, so a tool knows what a node sends:

- The editor's Events view offers `emitted:hit` on a node running the script, and
  `scene::bindable_events(node)` lists it beside what the node's components announce.
- `balaur check` warns about an `emit` whose name the file does not declare.
- It warns too about an `on_<name>` method, an `events::listen`, an `events::next` or a scene row naming an
  event that no hook, component, node or script announces. A method something calls by its own name is left alone.

## The event map

`balaur events` prints who sends each event, who hears it, and which events a handler sends, read from the
scene files and the scripts with nothing running. `--json` writes it for another tool. `balaur check` and
the Problems list warn on what the map shows is wrong:

| Code | What it finds |
| --- | --- |
| `event-unheard` | An `event` no row, listen, await or `on_<name>` method hears. A library's own, under `addons/` or `deps/`, is left out. |
| `event-unsent` | An `event` no `emit` or row sends. |
| `event-heard-twice` | One node hearing one event twice: two equal rows, a row and a listen, or a row calling a hook the engine already calls. |
| `row-calls-nothing` | A `call` row whose target's script has no such method; with no `target`, its own node's. |
| `row-from-nowhere` | A `from` path that names no node of the row's scene. |
| `listen-as-row` | An `events::listen` in `init` a row could say, on a script one scene node carries. The warning writes the row. |
| `untyped-call` | A `node.call("method")` on a node whose script the map knows: the one a scene puts at that path, or the one script declaring the method. A call on the script's own node, an `async` method and a library's file are left out. |
| `event-cycle` | Handlers that send each other's events round a loop. |
| `machine-condition-unset` | An `auto` transition of a scene's state machine waiting on a `condition` no script spells, so nothing turns it on. |
| `machine-check-missing` | A transition's `check` method the check node's script lacks, or a `check_node` naming no node. |
| `machine-state-unreached` | A state no `auto` transition leads to from `start` and no script names to travel or jump to. |

A cycle may be meant, a guarded countdown say. `// expect-lint event-cycle why` on the line above the
`emit` says so, and silences any of the script's codes the same way. A cycle sends one event a frame, as a
script ticking itself does. One whose handlers send two of what they hear doubles each frame, until
`[events] chain_limit`, 1024 a frame by default, drops the rest with a warning.

`event` is a word only where an item starts. Anywhere else it is a name like any other.

```bs
/// The round ended; the payload is the winner's name.
event round_over;

pub fn total(queued: [int]) -> int {
    let sum = 0;
    for event in queued {
        sum += event;
    }
    sum
}

// total([1, 2, 3]) == 6
```

## Delivery

An event arrives at the top of the next frame's update, in emission then subscription order, a row that
hears it before a listener. The frame of
delay keeps a handler from freeing the node being ticked. A replay re-runs the script, which emits again,
so events are reproducible.

## Waiting for one

`events::next` answers a token that [`task::wait`](../async.md) can wait on. It resumes with the payload.

```bs
// scripts/gate.bs
pub class Gate {
    node: Node,
}

impl Gate {
    pub async fn init() {
        let payload = await task::wait(events::next("alarm"));
        log::info("alarm from {payload}");
    }
}
```

## Events from the engine

The engine calls `pub` methods by name too: `on_animation_finished(name, source)` from an animation, and
`on_websocket_event` from an HTTP request. A node hears its own engine events with no `listen`: a button's
script hears its click as `on_pointer_click(button, source)`. Most have a polling twin, such as `input::key_just_pressed`, for code that prefers to ask each frame.
