---
title: Bytes
description: "bytes in Balaur Script: packed one to an element, made from ints or text, read, sliced and joined, and handed to and from the engine."
image: /img/social/scripting.png
sidebar_position: 5
---

# Bytes

A `bytes` holds bytes one to an element, as a file, a picture or a network message carries them.
A 3 MB photo takes 3 MB. A `[int]` would take 24 MB, eight bytes to each element.

`encoding::pack` makes one from ints from 0 to 255, and `to_list()` gives the ints back. A
number outside that range traps. `len()` counts the bytes and `at(i)` reads one.

```bs
pub fn packed() -> [int] { encoding::pack([1, 2, 255]).to_list() }
pub fn count() -> int { encoding::pack([9, 8, 7]).len() }
pub fn third() -> int { encoding::pack([9, 8, 7]).at(2) }

// packed() == [1, 2, 255]
// count() == 3
// third() == 7
```

`at` traps on an index past either end, as a list does.

## Never changed in place

A `bytes` is shared, like a `str`, and nothing changes one. `slice(a, b)` makes the part between two
offsets, held within the bytes. `+` joins two, and `==` compares them byte by byte.

```bs
pub fn middle() -> [int] { encoding::pack([1, 2, 3, 4]).slice(1, 3).to_list() }
pub fn joined() -> [int] { (encoding::pack([1]) + encoding::pack([2, 3])).to_list() }
pub fn same() -> bool { encoding::pack([4, 5]) == encoding::pack([4, 5]) }

// middle() == [2, 3]
// joined() == [1, 2, 3]
// same() == true
```

To build bytes a piece at a time, collect the ints in a `[int]` and pack them once.

## Text

`text.bytes()` is a string's UTF-8 as `bytes`, shared rather than copied. `encoding::from_utf8`
turns bytes back into text, and answers nil when they are not UTF-8. `encoding::base64` writes
bytes as base64 text, and `encoding::from_base64` reads them back.

```bs
pub fn size() -> int { "héllo".bytes().len() }
pub fn back() -> str { encoding::from_utf8("hé".bytes()).or("?") }
pub fn written() -> str { encoding::base64("hi".bytes()) }

// size() == 6
// back() == "hé"
// written() == "aGk="
```

## In an any

An `any` holds bytes as they are: `kind()` says `"bytes"`, `as_bytes()` reads them, and
`text()` writes how many there are.

```bs
pub fn held() -> str {
    let value: any = "abc".bytes();
    "{value.kind()} {value.as_bytes().len()} {value}"
}

// held() == "bytes 3 bytes(3)"
```

The engine hands bytes over and takes them as `bytes`: a file read as bytes, a picture, a
WebSocket message, a request's body.
