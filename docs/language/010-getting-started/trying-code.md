---
title: Trying the examples
description: "Run any example from this chapter with balaur test, and use balaur check and balaur fmt while you work."
image: /img/social/scripting.png
sidebar_position: 2
---

# Trying the examples

`balaur test` runs every script under a project's `tests/` folder, so a test
file is the quickest place to try a piece of code.

```bs
// tests/try.bs
pub class Try {
    node: Node,
}

impl Try {
    pub fn init() {
        log::info("{double(21)}");
    }
}

fn double(x: int) -> int { x * 2 }
```

```bash
balaur test hello --filter try
```

- Each test file gets a fresh node in a headless copy of the project.
- A test runs for 120 frames, so it can wait on timers. `--frames` changes that.
- A logged error or a trap fails the test, and the exit code says so.
- `--filter` keeps the tests whose path contains the text.

To hold a result to a value, log an error when it is wrong:

```bs
// tests/doubles.bs
pub class Doubles {
    node: Node,
}

impl Doubles {
    pub fn init() {
        if double(21) != 42 {
            log::error("double is wrong");
        }
    }
}

fn double(x: int) -> int { x * 2 }
```

## Checking and formatting

```bash
balaur check hello       # compile every script of the project, and print each finding
balaur fmt hello         # lay out every script
balaur fmt hello --check # name the files that would change
```

`balaur fmt` keeps your line breaks and comments, and it changes no token.

## Code written twice

A copy drifts: a fix lands in one and the other keeps the bug. `balaur check`
warns about each family of copies once, at its first member, naming every
place. Make the shared part once and use it from each: a function in a module
both `use`, with what differs passed in, or a scene instanced where each copy
was.

| Code | What it finds |
| --- | --- |
| `script-same` | Functions of 50 tokens or more with the same tokens, names and values aside. The warning says when they match word for word. |
| `script-near` | Functions of 80 tokens or more sharing 85% of their runs of five tokens: the same steps with a line or two changed. |
| `scene-subtree` | A node and its children, 3 nodes or more, built alike in two places, their ids, names, texts, icons and values aside. Only the biggest such subtree is named. |
| `scene-near` | Two scenes of 8 nodes or more whose nodes are 80% alike. |
| `clip-same` | An animation clip with the same tracks and keys in two animation libraries. |

A function whose body is one line repeated, a list such as the events a node
listens to, is compared only word for word: its names are all it holds.

A library's own files, under `addons/` or `deps/`, and what `[application]
ignore` leaves out are not compared. These are warnings, so `--strict` fails on
them.

## In an editor

The Balaur editor's Script workspace completes names, jumps to definitions and
shows errors as you type. `balaur lsp <project>` serves the same over the
Language Server Protocol, for other editors. See
[Tooling](../../manual/scripting.md#tooling).
