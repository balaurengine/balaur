# Plan: editing together on Forge

A project kept on Forge is edited live by everyone in it, from the desktop
editor or a browser tab, the way a design tool is: each change reaches the
others as it is made, and nobody locks anything. Git stays the record. A
version is a commit on the project's branch, made when someone asks for one,
and a push from outside joins the live project as one more writer. F steps
run in the `forge` repository and E steps here.

## How it looks

- **Two states, always on screen.** The status line says where your work is:
  "Live, saved to Forge", or "Offline, 12 changes waiting". Beside it, the
  version: "34 changes since v12", and Commit. Nothing else saves.
- **Live is saved.** An edit is on Forge once the status line says so. A
  closed window, a crash or a second machine loses nothing.
- **A version is a commit.** Commit writes the live project as one commit on
  the branch, with everyone whose changes it holds as co-authors. For a
  project on GitHub the commit is pushed there, as a save is today
  (`Forge.Git.Upstream`). A build reads the branch, so live edits never start
  one.
- **Others are visible.** Each person's selection, camera and open file show
  in their colour, and a change they make appears where you are looking.
- **Undo is yours.** Undo takes back your own changes. One somebody changed
  since is skipped, and the editor says whose change kept it.

## The unit of a change

What two people can both change, and what the last writer wins:

- **A scene property.** `(file, node id, table, key)`: the unit
  `Forge.Git.SceneMerge` merges by and the engine's change log
  (`crates/balaur_core/src/changes.rs`) reports. Adding, freeing, renaming
  and moving a node are changes of their own. Two people moving one node
  converge on the later move; one moving it while the other recolours it
  keeps both.
- **A script or other text file.** A text CRDT per file, so two people typing
  in one script both keep their characters.
- **A binary file.** The whole file. An image replaced twice keeps the later
  one, and the earlier stays in the change history.

Forge orders the changes it receives, and every client applies them in that
order, so every client ends with the same project.

## Offline, git and a folder on disk

- **Offline.** Changes go to disk and to an outbox, each naming the version
  of the property it was made on. Back online, a change whose property nobody
  touched since is applied. One whose property moved meanwhile is held, and
  its author gets a list: keep mine or keep theirs, per property. A late
  change never silently overwrites a newer one, and nothing is dropped
  without its author choosing.
- **A push from git.** Forge already fetches a GitHub project on its push
  webhook. A pushed commit's changes since its parent join the live project as
  changes from the pusher. Where live work changed the same property since
  that parent, the live value stays and the clash is listed on the project
  for anyone to settle. The next Commit has the pushed commit as its parent,
  so the branch never forks.
- **A git clone.** A folder you cloned yourself is a folder. The editor never
  joins it to a live project, and you push as you always have.
- **Another tool on a linked folder.** A desktop project opened from Forge is
  a folder on disk. A script edited in VS Code reaches the editor's file
  watcher, which sends it as a text change, so the tools people already use
  keep working.

## Big projects

The browser editor does not open `polyglot-pirates-app`: 7,581 files and
140 MB as git tracks them, 6,355 of them under `packs/`. E1 opened it in
headless Chrome on nightly 36b16a7, from a local server answering `/sync`
as Forge does:

- **The fetch failed.** Asked for every blob at once, Chrome refused 5,358
  of the 7,579 requests with `net::ERR_INSUFFICIENT_RESOURCES` within 1.5 s,
  and the open stopped. The page now asks for blobs in batches (F2), and
  the project opens in 11 requests.
- **Everything after it holds.** With 64 requests in flight, the blobs took
  6.0 s from localhost, `import_project_files` 1.6 s, and the editor opened
  `scenes/app.toml` 7.7 s after it started.
- **Memory was the cost.** Once open, wasm memory held 326 MB and the JS
  heap 291 MB, for 140 MB of files. The editor alone takes 158 MB of wasm
  memory on a 12-file project. With E4, Polyglot holds 204 MB and a 9 MB
  heap: its own share went from 168 MB to 46 MB.
- **A second open fetches what changed.** The page keeps blobs by id
  (E3). Reopened at the next commit, Polyglot fetched 2 blobs in one
  request.

An open fetches what the cache lacks, in one stream, and holds in memory
only what the editor reads:

- **A cache by blob id.** Files are kept by their git blob id, in IndexedDB
  in a tab and on disk on a desktop. Opening asks Forge for the tree (paths,
  sizes, ids) and fetches only the ids the cache lacks, so a second open
  downloads what changed.
- **One stream for what is missing.** The missing blobs come in one request,
  streamed, each with its id and length. A first open is one download.
- **Bytes when read.** Memory holds the files the editor has read. The rest
  stay in the cache, so a project larger than a tab's memory still opens.

## Steps

- **E1. Measure the big open.** Done: the numbers are under Big projects,
  and the unbounded fetch is the stage that fails.
- **F2. Blobs in batches.** Done: `POST /sync/blobs` answers up to 2,048 ids
  as `git cat-file --batch` writes them, and the page asks in batches of
  about 32 MB. Polyglot's 6,897 distinct blobs came in 6 requests; a
  dependency's blob, which the batch reports missing, comes on its own.
- **E3. The blob cache.** Done in a tab: `forge/assets/js/host_hooks.js`
  keeps blobs in IndexedDB (`forge-blobs`) by git blob id, with each
  project's last tree, and drops a blob no kept tree names. The desktop's
  cache, under the editor's data folder, comes with E7, the first desktop
  open of a Forge project.
- **E4. Bytes when read.** Done. `ProjectFs`
  (`crates/balaur_cli/src/web_store.rs`) opens with every file's path, size
  and stamp, and the bytes of `.toml`, `.bs`, fonts and sounds: 652 of
  Polyglot's 7,579 files. Another file's first read answers
  `files::NotYet` and asks IndexedDB for it. `files::arrived` names it once
  there, and the next tick forgets it as a change on disk and says
  `files_changed`. A rename or append of one fails with `NotYet` until it
  is there; an export loads every file first, and a download reads one at
  a time. The page's `project_tree` gives null bytes for a file
  not read.
- **E4b. Open first, the rest after.** Written, not yet run in a browser.
  The page fetches the files `read_at_open` names (scenes, settings,
  scripts, fonts, sounds), opens the editor on them, and hands the rest to
  `add_project_files` as they come. Each lands in IndexedDB and is heard as
  a change; memory takes it when something reads it. Stop counts a file not
  yet handed as unchanged.
- **F5. Sign-in for the desktop.** The editor opens Forge's sign-in in the
  browser and Forge answers a token to a port on localhost, the flow RFC 8252
  sets for native apps. The sync routes take the token as well as a browser
  session. Ends with: a token from the flow reads `/sync/tree` and a revoked
  one is refused.
- **F6. Your projects.** `/api/v1/forge/deps?mine=1` lists the projects the
  token's account and teams own, and leaves public ones out. Ends with: a
  public project of somebody else's missing from the list.
- **E7. Your projects in the project manager.** The On Forge tab becomes
  Your Projects, shown once signed in, and lists F6's answer. Opening one
  downloads it into the projects folder through E3 and records the link in
  the editor's data folder, not in the project. Public projects leave the
  project manager and stay in the Library, as addons. `forge::copy` goes.
  Ends with: a private project opened from the tab, and a second open
  fetching nothing.
- **F8. The live project.** A `project:<id>` channel. Forge holds each file
  someone has open, orders the changes it receives, and sends them to every
  member in that order. It writes the live state to `refs/live/main` on a
  pause and when the last person leaves, so a restart loses nothing. Drafts
  (`refs/drafts/...`) go. Ends with: two clients' changes to one scene
  arriving at both in one order, and the live ref holding them after a
  restart.
- **E9. Changes out and in.** One client in Rust, the same on a desktop and
  in a tab. The change log feeds scene changes out, and a change in patches
  the open scene and the file. Text files go through the CRDT, binary files
  whole. `host_hooks.js` keeps the canvas and the sign-in and stops syncing.
  Ends with: a headless test where two engines edit one scene and end with
  the same file, byte for byte.
- **E10. The status line and Commit.** The two states above, and Commit,
  which F11 serves. Ends with: an edit shown as saved only after Forge
  answers it.
- **F11. Commit.** Writes the live state as one commit on the branch, its
  co-authors from the changes it holds, pushed first for a GitHub project.
  Ends with: a commit on a GitHub project that holds two people's changes.
- **E12. Presence.** Each member's selection, camera and open file a few
  times a second on the channel, drawn in their colour by the editor's
  scripts. Ends with: a two-client test sees the other's selection.
- **F13. Pushes join live.** A pushed commit's changes since its parent go out
  as changes, and a clash with live work is listed. Ends with: a GitHub push
  appearing in an open editor, and a clashing push listed.
- **E14. Offline.** The outbox, the replay, and the keep-mine-or-theirs list
  for held changes. Ends with: a change made offline to a property someone
  changed meanwhile held, and applied once its author keeps it.
- **E15. Comments.** `(project, scene, node, point, text, author, resolved)`
  on the channel, keyed by the node's id, drawn as pins and listed in a
  Comments dock. Comments never enter the project.
- **E16. The catalogue.** A Gamend `catalogue` table with the manifest
  `editor/library/catalog.toml` already uses, publishable from a project.

Not planned: locks on files or scenes, a git client in the editor, a branch
per person, and voice or video in the editor. Locks block the person who
needs the file; the live project has no stale copy for them to protect.

## Open questions

1. **An export's memory.** A download writes its archive a file at a time,
   reading a file not yet read from IndexedDB and letting it go: Polyglot's
   67 MB archive took wasm memory from 213 MB to 366 MB. An export builds a
   pack through the engine's synchronous reads, so it loads every file
   first, and wasm memory never shrinks.
2. **The text CRDT.** `yrs` in the engine. Forge has to read the same
   documents to write the file on a pause, through `y_ex` (Elixir over
   `yrs`) or by a client writing it. Measured before F8.
3. **Who pays for storage.** A free tier with a quota, or a paid plan. The
   live ref and the blob stream cost the same either way; the number is a
   product decision.
4. **A big binary.** A 50 MB audio file replaced live goes to every member
   at once. A size past which a binary waits for Commit may be needed.
