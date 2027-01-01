# Lifecycle

How the app, its nodes and its scripts come to be, what states they pass through, and how they end. Every state is defined, in code's own spelling.

| Page | What it covers |
| --- | --- |
| This page | The app, a frame, what holds what, nodes, components, scripts, tasks, scene switches |
| [LIFECYCLE-runtime.md](LIFECYCLE-runtime.md) | Animation, audio, physics, input, widgets, the window |
| [LIFECYCLE-networking.md](LIFECYCLE-networking.md) | Links, multiplayer, sockets, HTTP, Gamend, the platform |
| [LIFECYCLE-tools.md](LIFECYCLE-tools.md) | Recording, replay, rollback, the debugger, jobs, the editor |

[generated/hooks.md](generated/hooks.md) lists every hook a script can declare. [DETERMINISM.md](DETERMINISM.md) has what a replay and a snapshot keep.

## How it fits

```mermaid
flowchart TD
    process[Process] --> app[App]
    app --> frame[Frame loop]
    app --> root[Root node]
    frame -->|runs each stage| stages[Systems]
    root --> scene[Running scene]
    root --> beside[Nodes beside it]
    scene -. switch: freed, the next built .-> scene
    scene --> node[Nodes]
    node --> component[Components]
    node --> script[Script instance]
    script --> task[Tasks]
    stages -->|update, fixed_update| script
    stages -->|step, draw, sync| component
```

## The app

### From process start to exit

```mermaid
flowchart TD
    start[main: logging starts] --> pack{Pack on this executable?}
    pack -->|yes| own[boot_own_pack]
    pack -->|no| cli[Parse the command line]
    cli --> engine[standard_app: engine, then each plugin's declare]
    own --> engine
    engine --> before[Before scripts: debugger, recording, scene override, device facts]
    before --> load[load_project]
    load --> settings[Settings read, an undeclared key refused]
    settings --> main[Main scene built, every init run]
    main --> after[fixed tick, digest trace, timings]
    after --> loop[Frame loop, by display]
    loop -->|quit asked| ending[Log flushed, timings printed]
    ending --> code[Exit code]
```

Scripts first run inside `load_project`, so what must see an `init` is set up before it: a recording, a debugger, the dark mode fact. Dropping the `App` takes its script host out of the engine, so the host, and the file watch it holds, end with it.

### Run state

Whether the app was asked to stop. Source: `balaur_core/src/engine.rs`, `quit` and `exit_code`.

| State | What is true |
| --- | --- |
| `quit` false | The frame loop runs. |
| `quit` true | The frame in flight finishes, then the loop ends. Nothing clears it. |

| From | Trigger | To | What it does |
| --- | --- | --- | --- |
| false | `engine.quit(code)` | true | Sets `exit_code` |
| false | Window close | true | `on_quit_requested` told to every script first, as a chance to save and not a veto |
| false | `--frames N` reached, windowed or offscreen | true | `--shot` taken on the frame before |
| false | Debug adapter's `terminate` | true | |

Starts false, `exit_code` 0. Ends true. A headless run with `--frames` ends when its count runs out, with `quit` still false. A window the backend lost ends the loop the same way.

### Display

Where a `balaur run` puts its frames, chosen once at start. Source: `balaur_cli/src/main.rs`, `Display`.

| State | Flag | What is true |
| --- | --- | --- |
| `Windowed` | none | A window and a GPU. Measured frame time, capped at 0.1 s, drives `App::advance`. A build without the `window` feature runs `App::run` instead. |
| `Headless` | `--headless` | No renderer. With `--frames`, `App::tick` at the fixed step that many times, with no replay plan. Without, `App::run`. |
| `Offscreen` | `--offscreen` | A GPU and no window. Every step is the fixed step, through `App::advance`. It wins when both flags are given, and a build with no renderer refuses it. |

### Rest

What a windowed loop under `[window] low_processor` owes the simulation before it sleeps. Simulated time moves only on frames, so the loop asks first. Source: `balaur_core/src/rest.rs`, `owed`, `RestState.quiet_at` and `ProbeRegistry`; `balaur_render/src/kiss3d_backend/pacing.rs`, `sleep_until_owed`.

| State | What is true |
| --- | --- |
| Pending (`quiet_at` `None`) | A probe answers that its subsystem has work only frames finish, or the last frame ran for a reason of its own. Frames keep coming. |
| Settling (`quiet_at` `Some`, no fixed step since) | No probe answers but for `task` waits. Frames keep coming until one runs a fixed step, which counts what the frame before it started. |
| Waiting (`quiet_at` `Some`, a fixed step since, `task` waits counting) | The loop sleeps until the soonest wait is a step away, or input, `wake::wake` or a repaint falling due. |
| At rest (`quiet_at` `Some`, a fixed step since) | The loop waits in the window system for input, `wake::wake` or a repaint falling due. |

| From | Trigger | To | What it does |
| --- | --- | --- | --- |
| any | `owed` finds a probe pending other than `task`, or `task` with more than waits or a wait a step away | Pending | Counts the frame under each probe's name |
| any | `disturb`: the loop runs a frame for input, a wake or a repaint | Pending | |
| Pending | `owed` finds no probe pending, or only `task` waits | Settling | Keeps the count of fixed steps run |
| Settling | `owed` finds the same and the count moved, with a wait counting | Waiting | Answers how long the loop may sleep |
| Settling | `owed` finds none pending and the count moved | At rest | The loop sleeps |
| Waiting | the sleep ends, `slept` | Waiting | Counts the fixed steps the sleep spanned off every wait, short of the soonest one's last |

Starts Pending. Never ends.

A recording, a replay and a rollback session keep or share the steps that ran: under one a wait is pending like any other work, and nothing is slept through.

Why each frame ran is counted, `rest::ask`: under the probe's name, `settle` for the step after the last thing pending, `input` and `wake` from the loop, `always` from a loop that never sleeps, and the UI's own (`ui request`, `ui written`, `ui theme`, `ui repaint`). `engine::frame_stats` reads the counts with a stretch's frames, as `asked`.

Each probe reads a count or a flag its subsystem's own step keeps:

| Probe | Pending while |
| --- | --- |
| `task` | A `task::seconds` or `task::frames` wait counts, an awaited call's result is owed, or a stepped job is parked. Waits alone are slept through |
| `timer` | A `timer` component is running |
| `replay` | The replay player has frames to feed |
| `preload` | A pack's scene is still to warm |
| `animation` | A clip plays, a tween runs, or a state machine has a travel, a jump or its start to take |
| `physics` | A dynamic body is awake, a kinematic one moves, or a soft body is not asleep, in either world |
| `particles` | An emitter emits, or the last particles it bore have lifetime left |
| `audio` | A sound that does not loop is playing, or a stopped one is fading out |
| `microphone` | A microphone is opening, open or closing. The person being asked is not: their answer wakes the loop |
| `multiplayer` | The machine hosts, joins or plays a match |

Refused or ignored: `owed` answers nothing under a debugger stop, a held replay, a time scale of zero and while the device fact `suspended` is on (a covered or minimised window, an app in the background), since no fixed step runs. A loop without `low_processor`, an offscreen run and a headless run never ask. A looping sound is not pending: the device plays it on its own thread.

Held by a pause or a `process` mode: a held node's timer, clip, tween, machine, emitter and sound are not pending. A paused game holds every body and every `task` wait, and so does `physics::set_paused` for the bodies. A node under `debug_scope`, the scene an editor has open, is never pending: the editor asks for the frames it plays on.

### Exit codes

| Code | When |
| --- | --- |
| 0 | A clean end, or `engine.quit` with no code |
| N | `engine.quit(N)`. Only `balaur run` applies it. |
| 1 | `engine.quit` with an integer outside 32 bits, or any error returned from `main`: a bad `--size` or `--scale`, a port in use, a project that does not load |
| 2 | A command line clap cannot parse |

## A frame

`App::advance` runs one frame, and its first question is the replay player's plan.

```mermaid
flowchart TD
    advance[App::advance] --> plan{Replay plan}
    plan -->|Live| live[tick at measured or fixed time, scaled]
    plan -->|Hold| hold[tick_held: tick count and clock stand still]
    plan -->|Frames| frames[Feed recorded frames, each a tick]
    live --> stages
    hold --> stages
    frames --> stages
    stages[run_stages] --> changes[Change ticks and messages roll]
    changes --> first[First]
    first --> pre[PreUpdate]
    pre --> update[Update]
    update --> fixed[FixedUpdate, 0 or more times]
    fixed --> post[PostUpdate]
    post --> sync[SceneSync]
    sync --> render[Render]
    render --> last[Last]
```

### Stages

`Stage` in `balaur_core/src/app.rs`. Systems run in the order added, and commands deferred by a stage are applied at its end.

| Stage | What runs |
| --- | --- |
| `First` | A fed replay frame restored, stepped jobs advanced, the clock read, device hooks announced, the pause announced, input and pads read |
| `PreUpdate` | Script hot reloads |
| `Update` | Queued events delivered, then every script's `update` |
| `FixedUpdate` | Task waits, `timer` components, every script's `fixed_update`, physics. Runs once per whole fixed step owed, and not at all under a debugger stop or a paused replay |
| `PostUpdate` | Audio sweeps, ragdoll blends |
| `SceneSync` | Transforms and appearance composed down the tree, cameras, screen notifiers, spatial audio |
| `Render` | Widgets and drawing. Skipped when a rollback re-runs a tick |
| `Last` | Queued frees, variable changes, then the scene switch |

The recorded frame is written after `Last`, once every stage has run, so it holds the frame's last state.

A frame owes the fixed stage its time through one accumulator. At most `MAX_SUBSTEPS` steps' worth is kept, scaled up under fast forward, and the rest is dropped. A debugger stop drops what is owed.

## What holds what

Seven things can stop part of the game. Each row reads as that one thing acting alone.

| Hold | Set by | Fixed stage | `update`, `fixed_update` | `task` waits | Physics | Animation, `timer` | Draws | Hooks and calls |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Game pause | `engine.set_paused(true)` | Runs | Held on `pausable` nodes | All held, `always` nodes too | Both worlds held | Held on `pausable` nodes | Yes | Reach it |
| `process = disabled` | Scene key, `node.set_process` | Runs | Held in the subtree | Count on, its tasks wait | Runs | Held in the subtree | Yes | Reach it, but `call_all` skips it |
| Debugger stop | A breakpoint, a step, a caught error | Skipped | `update` held in the debug scope, or everywhere with none, and in the stopped file. `fixed_update` goes with the stage | Held where `update` is | Held with the stage | Held | Yes | `announce` held there, `call_on` reaches it |
| Paused replay | `replay.pause` | Skipped | Held in the debug scope, or everywhere with none | Held with the stage | Held with the stage | Held | Yes | `announce` held there, `call_on` reaches it |
| `physics.set_paused(true)` | The editor, a script | Runs | Run | Run | Both worlds held | Run | Yes | Reach it |
| Time scale 0 | `engine.set_time_scale(0)` | Owed nothing | `update` runs with 0, `fixed_update` does not | Held with the stage | Held with the stage | Held with the stage | Yes | Reach it |
| Hidden | `node.set_visible(false)` | Runs | Run | Run | Runs | Run | No | Reach it |

`call_all` passes by whatever `update` passes by. `announce` reaches every instance but one a debugger stop or a paused replay holds. A run driving at a fixed step ignores the time scale. Physics is one world, so a game pause holds an `always` node's bodies too.

A node's sound holds with its node: `hold_sounds` asks `process::ticks` and `frozen_root` every frame. So a game pause holds a `pausable` node's sound and an `always` node's plays on. `audio::play_file` plays on a node of its own under the scene's root, which holds like any other.

### Debugger stop and replay hold

The three holds on the whole simulation. Source: `balaur_core/src/engine.rs`, `frozen`, `replay_hold` and `opening_hold`. `Engine::frozen_root` answers all three: the debug scope while any is on, or the root with no scope.

| State | What is true |
| --- | --- |
| `frozen` false | No debugger stop holds the simulation. |
| `frozen` true | A script is stopped at a line or a caught error, or a replay is feeding a frame recorded during a stop. |
| `replay_hold` false | The player is stopped, or feeding frames. |
| `replay_hold` true | A replay is paused or out of frames. |
| `opening_hold` false | No recording started earlier in this frame. |
| `opening_hold` true | A recording started earlier in this frame. The rest of it is not recorded, so nothing may step in it. |

| From | Trigger | To | What it does |
| --- | --- | --- | --- |
| `frozen` false | A stop held by the script host | true | No fixed step runs, what is owed is dropped |
| `frozen` true | `debugger.resume` lets the call finish or wait | false | |
| `frozen` any | `App::replay_frames`, a frame recorded frozen | true for that tick | Put back after it |
| `replay_hold` any | `replay::begin`, or `App::advance` planning `Hold` | true | `tick_held` keeps the tick count and clock |
| `replay_hold` any | `replay::end`, or `App::advance` planning `Live` or `Frames` | false | |
| `opening_hold` any | `replay::start_recording` | true | Holds what is left of the frame, as `replay_hold` holds the frame `begin` runs in |
| `opening_hold` any | The next frame's stages start | false | |

All three start false and never end. [LIFECYCLE-tools.md](LIFECYCLE-tools.md) has the player and the stop itself.

A hold covers `frozen_root` alone. A node outside it, a tool's own, animates on: its clips, tweens and machines step on a remainder of their own, `AnimationState.held_accumulator`, so the game's stays as the hold left it, and a held player's ended and begun clips are told once it lets go. A script on such a node reads the machine's clock from `time::unix_time`, which no recording feeds.

### Process mode

When a node and its subtree tick. Source: `balaur_core/src/process.rs`, `ProcessMode`.

| State | Script spelling | Game running | Game paused |
| --- | --- | --- | --- |
| `Inherit` | `inherit` | The nearest ancestor's answer; `Pausable` with none | Same |
| `Pausable` | `pausable` | Ticks | Held |
| `Always` | `always` | Ticks | Ticks |
| `Disabled` | `disabled` | Held | Held |

Starts `Inherit`. `process::ticks` is the one question every subsystem asks. A debugger's scope (`Engine::debug_scope`) limits a pause to one subtree, which is how an editor keeps running around a paused game.

### Device facts

What the system says about the app, each change told to every script through `announce`, held ones too. Source: `balaur_core/src/facts.rs`, `DeviceFacts`.

| Fact | Values | Hook |
| --- | --- | --- |
| `focused` | true, false | `on_focused_changed` |
| `dark_mode` | true, false | `on_dark_mode_changed` |
| `suspended` | true, false: a hidden tab, a covered window, an app sent back | `on_suspended_changed` |
| `memory_warnings` | A count that only rises. It also ends a pack's warming of its scenes. | `on_low_memory` |
| `safe_area` | Four insets in pixels | `on_safe_area_changed` |
| Orientation, derived from the screen size | `portrait`, `landscape` | `on_orientation_changed` |

Device facts are recorded, so a replay hears each change on the frame the run did. While a replay plays, nothing writes them but the recording.

## Nodes

A node has no state field of its own. These states are derived from where it hangs and what is queued for it.

```mermaid
stateDiagram-v2
    [*] --> building: scene file, instantiate, add_child, a snapshot's respawn
    building --> live: scripts attached, every init run
    live --> queued: queue_free
    queued --> freed: Last stage of this frame
    live --> freed: free, a parent freed, or a switch away from its scene
    freed --> [*]
```

| State | What is true |
| --- | --- |
| `building` | The entity exists with its components. Its script is named, and no `init` in this scene has run. |
| `live` | Under the tree's root, reached by every pass. |
| `queued` | On the frame's free list, and still live until `Last`. |
| `freed` | Despawned. A kept handle is stale. |

### Two switches on a live node

| Key | Values | Reach |
| --- | --- | --- |
| `visible` | true, false | The subtree draws or does not, and a pick skips it. Its logic and physics go on. `visible_in_tree` folds in the ancestors, and answers false, drawn or headless, inside a menu that is shut, a dialog or a window that is closed, a fold that is folded, a tab's page not showing, and a viewport with no size. |
| `process` | See [Process mode](#process-mode) | Whether the subtree ticks. |

### Building a scene

```mermaid
flowchart TD
    file[Scene file, cached while its modified time holds] --> doc[Parsed document]
    doc --> nodes[Nodes spawned, parents first, components applied]
    nodes --> prefabs[Each instance builds its prefab, then its overrides]
    prefabs --> order[Scripts sorted children first]
    order --> hold[hold_inits]
    hold --> attach[Every script attached, each init waiting]
    attach --> release[release_inits]
    release --> init[Every init runs, children first]
```

Every node exists before any `init` runs, so one script can reach another's node. Children go first, so a parent's `init` finds its children's scripts set up.

### Freeing a node

```mermaid
flowchart TD
    ask[queue_free or free] --> leaving[child_removed told by a surviving parent]
    leaving --> onfree[Each script's on_free, then its tasks cancelled]
    onfree --> despawn[Each component: on_despawn, on_replace, on_remove, its remove]
    despawn --> unlink[Taken from its parent's children]
    unlink --> gone[Entity despawned]
```

A batch of frees scans each parent's children once, so a frame freeing many siblings stays linear. A scene switch frees its tree with no `child_removed` from the root.

## Components

A component has no state value either. What a node holds of it moves through these hooks, declared on the component (`on_add`, `on_insert`, `on_replace`, `on_remove`, `on_despawn` in `balaur_core/src/components/derived.rs`).

```mermaid
stateDiagram-v2
    [*] --> absent
    absent --> present: add, on_add then on_insert
    present --> present: patch, on_replace then on_insert
    present --> absent: remove, on_replace then on_remove
    present --> [*]: node freed, on_despawn, on_replace, on_remove
```

| State | What is true |
| --- | --- |
| `absent` | The node's `Attached` bit is clear. `components::has` says false. |
| `present` | The bit is set. `components::get` answers what the component holds. |

| Hook | When | What the component holds then |
| --- | --- | --- |
| `on_add` | First put on the node | Its first values |
| `on_insert` | After every write, the first included | The new values |
| `on_replace` | Before a write over it, or before it comes off | The old values |
| `on_remove` | Before it comes off | The old values |
| `on_despawn` | Its node is being freed, before any `on_replace` or `on_remove` | Everything on the node |

A write the component refuses is logged and answered with an error. If the component was already there, `on_insert` runs for the values put back. A component's `requires` are added first, at their defaults.

### `states` component

A node's named looks. Source: `balaur_core/src/states.rs`, `States`. The state names are the scene's own, with one fixed value.

| State | What is true |
| --- | --- |
| `current` empty | The pose the scene gave it. |
| `current` a name | That state's table was patched over the components it names. |

| From | Trigger | To | What it does |
| --- | --- | --- | --- |
| any | `node.states.set_state`, or a binding's `set_state`, with another name | that name | Each component patched, then the `state_changed` row and `on_state_changed(was, now)` |
| a name | The same name | unchanged | Nothing |
| any | A name not declared | unchanged | An error naming the states it has |

### `timer` component

Counts simulation time down. Source: `balaur_core/src/timer.rs`, `Timer`.

| State | What is true |
| --- | --- |
| `running` false | `left` is 0. |
| `running` true | `left` falls by each fixed step. |

| From | Trigger | To | What it does |
| --- | --- | --- | --- |
| false | `autostart` on being added, or `running` written true | true | `left` set to `wait_time` |
| true | `running` written false | false | `left` cleared |
| true | `left` reaches 0, `one_shot` | false | `timeout` announced |
| true | `left` reaches 0, not `one_shot` | true | `timeout` announced, the next wait counted on from where this one ended |

Starts false. Held by a pause or a `process` mode, and under the scene an editor is editing (`scene::keep_changes`), so play and its replay start from the same count: the count stands.

## Script instances

The object a node's script runs on, one per node. Source: `balaur_script_bs/src/host.rs`, `Instance`, and the host's `instances` and `held` lists.

```mermaid
stateDiagram-v2
    [*] --> waiting_init: attach during a scene build
    [*] --> running: attach alone
    waiting_init --> running: release_inits runs init
    running --> held: pause, process mode, stop or paused replay
    held --> running: the hold ends
    running --> gone: node freed, script detached
    held --> gone: node freed, script detached
    gone --> [*]
```

| State | What is true |
| --- | --- |
| `waiting_init` | In `instances`, its node in `held`. Properties are written, `init` has not run. |
| `running` | In `instances`, and nothing holds it. Gets `update`, `fixed_update`, `call_all`, `announce` and `call_on`. |
| `held` | In `instances`, and a pause, a `process` mode, a debugger stop or a paused replay holds it. A stop holds its debug scope and every instance of the file it stopped in, so an editor around the game runs on. `update`, `fixed_update` and `call_all` pass it by. `call_on` reaches it, and `announce` does under a pause or a mode. |
| `gone` | Out of `instances`, `gone` set, its object dropped. A pass begun before still holds it and calls nothing. |

A pass (`update`, `fixed_update`, a hook told to every script) calls a node's children before it and siblings as the tree has them, as `init` runs; a script attached late or a node moved takes its place in the next pass.

`held` and `running` are not stored: each pass asks. While a method runs, the object is out of the instance (`obj` is none) and a call back in runs on a second holder (`lent`). That is a moment within `running`, not a state of its own.

| From | Trigger | To | What it does |
| --- | --- | --- | --- |
| none | `attach_with_props`, with `hold_inits` in force | `waiting_init` | Properties written |
| none | `attach_with_props`, no hold | `running` | `init` runs at once |
| `waiting_init` | Outermost `release_inits` | `running` | `init` runs, in attach order |
| any | `detach` | `gone` | `on_free`, tasks cancelled |
| any | A reload of its file | same | Fields carried across by name, tasks ended with a warning, `on_hot_reload` told. |
| any | A rebuild for the debugger or the profiler: breakpoints set or cleared, `set_script_profiling` | same | Fields carried across by name, tasks ended with a warning. The code did not change, so `on_hot_reload` is told only where a task was ended: what it was to do next is the script's to start again. |

### Tasks

An async method suspended on the engine. Source: `balaur_script_bs/src/host/tasks.rs`, `Pending`, and the host's `tasks` list. A task has no field for these. They are derived from the list and the runtime.

```mermaid
stateDiagram-v2
    [*] --> first_poll: async method called
    first_poll --> waiting: reached an await
    first_poll --> done: returned without one
    waiting --> woken: token woken
    waiting --> woken: an answer kept for its token
    woken --> waiting: next await
    woken --> done: returned
    waiting --> cancelled: node freed, file reloaded
    first_poll --> stopped: debugger stop
    woken --> stopped: debugger stop
    stopped --> waiting: debugger resume, next await
    stopped --> done: debugger resume, returned
    done --> [*]
    cancelled --> [*]
```

| State | What is true |
| --- | --- |
| `first_poll` | Inside `start`, running up to its first await. |
| `waiting` | In `tasks`, the runtime awaiting its token. Polling finds nothing to do. |
| `woken` | In `tasks`, its token's value kept in the runtime. The next `run_tasks` goes on, unless something holds its node or its file holds a debugger stop. |
| `stopped` | Taken out of the list and held by the debugger's stop with its object. |
| `done` | Returned. A caller awaiting it through `call_async` is woken on the next step. |
| `cancelled` | Dropped: its node was freed, or its file reloaded, which logs a warning. |

A token woken while no task awaits it keeps its answer in the host's `unclaimed`, for the node whose script asked for it (`Engine::next_token` notes the node). A task that then parks on that token is woken with it at once. The node being freed lets go of what was kept for it, as do more than `KEPT_PER_NODE` (256) answers kept for one node, oldest first.

`run_tasks` runs from every `update` and from each wake. A wait from `task::frames` or `task::seconds` counts fixed steps, and stops counting in a paused game.

## Scene switches

### The switch

What a `scene.switch` is doing for one node: the tree's root, or the `under` it names. Source: `balaur_core/src/scene_switch.rs`, `Pending`, `Crossing` and `Scenes`. Derived from the request and the crossing for that node.

```mermaid
stateDiagram-v2
    [*] --> idle
    idle --> asked: scene.switch
    asked --> asked: the scene waits for a named pack
    asked --> idle: no fade, switched at the end of this tick
    asked --> fading_out: a fade asked
    fading_out --> fading_in: half the fade gone, switched
    fading_out --> idle: the switch failed
    fading_in --> idle: the rest of the fade gone
    fading_out --> asked: scene.switch again
    fading_in --> asked: scene.switch again
```

| State | What is true |
| --- | --- |
| `idle` | No request and no crossing for the node. |
| `asked` | A request holds the path. The last request for a node in a tick is the one that happens. A scene that needs a named pack asks for it and stays asked until it is in; if the pack fails, the request is dropped with an error and the standing scene stays (`balaur_core::packs`). |
| `fading_out` | The crossing holds the path. The standing scene's root tint alpha falls to 0. |
| `fading_in` | The crossing holds no scene. The new root's tint alpha rises to 1. |

The switch runs in `Last`, so a script asking inside `update` is not moving the tree it runs in. It frees the root the last switch built under the node, each script's `on_free` running, then builds the file there with every `init`. Other children of the node are left alone. A failed build logs an error, with the scene left already freed.

### A scene

What one scene file is to the engine. Derived from `SceneFiles` (`balaur_core/src/project.rs`) and `Scenes` (`balaur_core/src/scene_switch.rs`).

```mermaid
stateDiagram-v2
    [*] --> cold
    cold --> warm: scene.preload, a pack warming its scenes, or any read
    warm --> standing: switch builds it
    cold --> standing: switch builds it
    standing --> standing: switch to the same file, rebuilt
    standing --> warm: switch elsewhere, freed
    warm --> cold: scene.unload
```

| State | What is true |
| --- | --- |
| `cold` | Nothing kept. A switch reads and parses the file and decodes its pictures on the frame. |
| `warm` | The file and its prefabs are parsed in `SceneFiles`, pictures are decoding or uploaded, and the script files they attach are readied one a frame. No node exists. An edited file is parsed again on its next read, its modified time moved. |
| `standing` | Its root hangs under the node a switch named, and `Scenes` lists the node, the file and the root. `scene.current(under)` answers the root. |

| From | Trigger | To | What it does |
| --- | --- | --- | --- |
| `cold` | `scene.preload` | `warm` | Read and parsed, components handed to their preloaders, script files queued to be readied. An error when a file does not read |
| `standing` | Switch elsewhere under its node | `warm` | Freed, `on_free` running |
| `standing` | Switch to its own file | `standing` | Freed and built again, `init` running |
| `warm` | `scene.unload` | `cold` | Parsed files dropped, pictures let go |

### A named pack

One `[export.packs.<name>]` in an exported game. Derived from `Stage` (`balaur_core/src/packs.rs`). A run from the sources, and a target that leaves the pack out, has no pack to wait for: it is always loaded.

```mermaid
stateDiagram-v2
    [*] --> absent
    absent --> asked: the start, packs.load, or a switch to a scene that needs it
    asked --> here: its file came in and is the one this export wrote
    asked --> failed: no file, or another export's
    failed --> absent: the next tick
    here --> [*]: the app ends
```

| State | What is true |
| --- | --- |
| `absent` | Its assets are not served. A read of one gives an error that names the pack and `packs.load`. `load = "request"` starts here. |
| `asked` | Its file is being opened or fetched, and `packs.progress` counts it. Everyone who asks meanwhile waits on the same file. |
| `here` | Its assets are served like any other. It stays for the rest of the run. |
| `failed` | For one tick, so a switch that waited on it is dropped with the reason. The next ask tries again. |

| From | Trigger | To | What it does |
| --- | --- | --- | --- |
| `absent` | Boot, `load = "start"` | `here` | Opened before the first scene. A pack that does not open ends the boot with an error |
| `absent` | Boot, `load = "background"` | `asked` | Asked for, and the game starts |
| `asked` | Its file is in, at the start of a tick | `here` | Digest checked, files added, every `packs.load` answers `loaded` |
| `asked` | Its file does not open | `failed` | Logged, every `packs.load` answers `error` |

An arrival is recorded, and a replay adds the pack on the tick the recording did.
