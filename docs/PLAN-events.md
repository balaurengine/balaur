# Plan: events, and one way to hear each of them

Every engine event goes out through `events::announce` and is heard as
`on_<name>(payload, source)`, a binding row, a listener or an await;
`ARCHITECTURE.md` "The seam" records the rules. A row on the hearer says who
it hears, and a map of every event is read from the files.

## What the map is for

A project's events are a graph: a node sends a name, and nodes hear it. Today
half of that graph is built in `init`, by `events::listen` calls, so no tool
can read it without running the game. Rows put the hearing where a tool
reads it, and the map and the dock are the tools:

- **Where an event goes.** Who sends each name and who hears it, from the
  scene files and the scripts alone.
- **When it goes.** Each delivery as it happens in a running game, with the
  event that caused it.
- **What is wrong.** A name nothing sends, a name nothing hears, one hearing
  declared twice, a row calling a method no script has, and a cycle.

Three rules hold for all of it:

- **Nothing polls.** An event is delivered by the pump to a method, a row or
  an await, as now. A view that shows events listens for one.
- **A game pays nothing for the tools.** The map is built by `balaur events`,
  `balaur check` and the editor, never by a run. The log of deliveries is
  kept only while something listens for it.
- **One way to hear.** A node hears another through a row. `events::listen`
  stays for a sender only code can name: a spawned enemy, a node made in
  `init`.

## What is left

The map, rows with `from`, the chain cut, `events_delivered`, the restore's
change log, the editor's Event map dock and the Problems list's event-name
warnings are built. `ARCHITECTURE.md` "The seam" holds their rules. One step
is left.

1. **Polyglot Pirates moves its listens to rows.** `balaur events` flags 40
   of its listens as rows a scene could say. A store's listens name a sender
   only code can reach (`stores::nav().source()`), so they stay. The app
   moves once it pins an engine with rows that hear. Done: `balaur events`
   flags no `listen-as-row` in the app, and its suites pass.

The Gamend addon keeps its one listen, `log_sink.bs` hearing `logged` on a
node `service.bs` makes in code. The editor keeps three kinds: a plugin
panel's, on a node made in code; the shell's boxes, found by id at boot; and
the Editor hearing its own words, whose guard must clear after every panel
has heard them, which a row delivered before the panels' would not.

## Not planned

- **Hearing declared in the script file**, a `hears` item beside `event`.
  A row already says it and the editor already edits rows. The map reads a
  constant listen in code either way.
- **`events::since(cursor)`.** A view would poll it. `events_delivered` is
  heard instead.
- **A drawn graph of the map.** The dock lists it first. A picture is worth
  planning once the list shows what it needs.
- **A cycle refused at load.** Whether a cycle ends depends on a guard no
  checker reads, so it is listed. A cycle sends one event a frame, and
  `[events] chain_limit` cuts one that grows.
