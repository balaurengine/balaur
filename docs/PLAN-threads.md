# Plan: threads and work off the frame

The tick runs on one thread by design: `Engine` is an `Rc`, and one order of
writes keeps a run reproducible. Work leaves the frame through
`balaur_core::task`: `compute` and `off_frame` for pure work, `step` for work
cut into slices, `Pool` for a named pool that sleeps until work arrives.
Inside a frame only the physics solver runs on several cores.

The goal: nothing a game or the editor does freezes a frame, and a frame that
has more work than one core finishes it on several.

## The rule

Work that can take longer than a millisecond or two, or that waits on a file,
the network or a device, leaves the frame. In Rust it goes through `task`,
never through a bare `std::thread::spawn`. A script calls the `_async` twin
and awaits its token. A thread of its own is for a device or a socket that
blocks, and it sleeps until its work arrives.

## Built

- The script VM's context pointer is put back by a guard on return and on a
  panic, where a panic used to leave it pointing at a dead context. A binding
  call took 580.2 ns before and 579.8 ns after, six interleaved runs each.
- The app icon is resized on `task::compute`.
- `_async` twins for `json`, `toml`, `hash` and `regex` over a long text, for
  `fs` reads, writes, copies and listings, and for `scene::instantiate_text`,
  `scene::instantiate_file` and `scene::repeat`. [PLAN-loading.md](PLAN-loading.md) holds the rest.
- Every open WebSocket is served from one `balaur-websocket` thread and one
  poll. A dial or an upgrade keeps a thread of its own, since DNS blocks.
  With 200 peers on a listener in one process, 400 sockets, the run added 401
  threads and 62.4 MB before the hub, and 2 threads and 56.2 MB with it.
- `--timings` files each system's time under `system/<module>::<name>`.

## Measured

Debug builds, the engine crates at `opt-level = 1`, 600 frames offscreen at
1600 by 1000. "Systems" is every system of the tick together.

| Run | Systems | Scripts | Render CPU | Render GPU |
| --- | --- | --- | --- | --- |
| `examples/benchmark` | 0.11 ms | 0.003 ms | 0.16 ms | 0 ms |
| `examples/objects` | 0.45 ms | 0.07 ms | 2.0 ms | 11.9 ms |
| the editor on `objects` | 1.17 ms | 0.82 ms | 1.6 ms | 9.3 ms |

No system averages 0.1 ms but the scripts: the editor's event handlers take
0.54 ms and its `update` 0.28 ms. A frame waits on the GPU. The spikes come
on the first frame: the editor's event pump took 180.5 ms and
`resolve_booleans_system` 13.2 ms. The boot costs more: `benchmark` spends
469 ms of its 915 ms to the first frame on shaders.

## Steps

1. **Shader pipelines off the frame.** PLAN-loading's "Steps" 1 to 4: measure
   the first launch, build a missed `object_material` pipeline on
   `task::compute` and skip that object for the frame, then hold ticks until
   the first queue empties. Ends with: PLAN-loading's own measures.

## Not planned

- **Systems on the pool.** `Query::par_for_each` would spread a system over
  cores, but no system measured above averages 0.1 ms outside the scripts,
  and a script runs on the tick thread. A scene with a system over 1 ms
  reopens this.

## Open questions

1. **The web.** A tab without shared memory has no pool, so `compute` runs
   inline. A tab with it has workers, but no GPU object crosses to one.
2. **A rollback session and `repeat_async`.** A peer builds every instance on
   the tick after the call, and the jobs are not in a snapshot, so a rollback
   past that tick builds them again from the call.
