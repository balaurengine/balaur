---
title: Conversions
description: "How one type becomes another in Balaur Script: as, an int meeting a float, text and numbers, and reading typed values out of an any."
image: /img/social/scripting.png
sidebar_position: 11
---

# Conversions

Nothing changes type by itself, with one exception: an int meets a float as a float. Everything
else has one spelling.

| From | To | Write |
| --- | --- | --- |
| `int` | `float` | nothing, or `x as float` |
| `float` | `int` | `x as int`, dropping the fraction |
| `bool` | `int` | `x as int`, `1` or `0` |
| `int` | `bool` | `x != 0` |
| anything | `str` | `"{x}"` |
| `str` | `int`, `float` | `s.parse_int()`, `s.parse_float()`, `0` when it is no number |
| `str` | `bytes` | `s.bytes()` |
| `bytes` | `str` | `encoding::from_utf8(b)`, nil when they are not UTF-8 |
| `[int]` | `bytes` | `encoding::pack(xs)` |
| `bytes` | `[int]` | `b.to_list()` |
| `T` | `T?` | nothing |
| `T?` | `T` | `x.or(fallback)`, `x.unwrap()` |
| anything | `any` | nothing |
| `any` | `int`, `float`, `bool`, `str`, `bytes`, `Node` | `.as_int()`, `.as_float()`, `.as_bool()`, `.as_str()`, `.as_bytes()`, `.as_node()` |
| `any` | a struct, a list, a map, a `T?`, a `fn` | nothing, at a typed place |
| `any` | a checked struct | `types::decode(Record, value)` |

```bs
pub fn from_float(x: float) -> int { x as int }
pub fn from_bool(b: bool) -> int { b as int }
pub fn to_text(n: int) -> str { "{n}" }
pub fn from_text(s: str) -> int { s.parse_int() }

// from_float(2.9) == 2
// from_bool(true) == 1
// to_text(7) == "7"
// from_text("12") == 12
// from_text("twelve") == 0
```

`as` covers numbers and bools, and nothing else:

```bs
pub fn a() -> int { "1" as int }
pub fn b() -> str { 1 as str }
pub fn c() -> bool { 1 as bool }
pub fn d(n: float) -> int { n.as_int() }
pub fn e(n: int) -> str { n.as_str() }

// error: 1:25: cannot cast str as int
// error: 2:23: cannot cast int as str
// error: 3:24: cannot cast int as bool
// error: 4:30: float has no methods
// error: 5:28: int has no methods
```

`.as_int()` and its siblings belong to [any](any.md), which is the one type whose kind
is not known until the code runs.

## Decode external data

`types::decode(Record, raw)` checks data from sources such as HTTP replies and save files.
Pass the struct's name as the first argument. On success, `.value` holds that struct
and `.errors` is empty. On failure, `.value` is nil and `.errors` holds the `DecodeError` entries.

```bs
struct Wallet { coins: int, pending_bonus: int = 0 }

pub fn balance(raw: any) -> int? {
    let wallet = types::decode(Wallet, raw).value;
    if wallet == nil { return nil; }
    let value = wallet.unwrap();
    value.coins + value.pending_bonus
}

// balance({"coins":0}) == 0
// balance({"coins":7,"pending_bonus":4}) == 11
// balance({"coins":7,"extra":true}) == 7
// balance({"coins":7,"pending_bonus":"4"}) == nil
```

### Nested structs, lists and maps

The decoder checks each nested record, list element and map value. Each failure has
its own `DecodeError` with a `path`, `expected` kind and `received` kind.
When a container has the wrong kind, decoding continues with its siblings.
Paths start with the struct name and use zero-based indices for list elements.

```bs
struct CargoItem { quantity: int }
struct Cargo { items: [CargoItem], by_name: { str: CargoItem } }

pub fn report(raw: any) -> str {
    let decoded = types::decode(Cargo, raw);
    let messages = "";
    for error in decoded.errors {
        if messages != "" { messages = messages + "; "; }
        messages = messages + "{error.path}: expected {error.expected}, got {error.received}";
    }
    if messages != "" { return messages; }

    let cargo = decoded.value;
    if cargo == nil { return ""; }
    let value = cargo.unwrap();
    let total = 0;
    for item in value.items { total += item.quantity; }
    "total {total}"
}

// report({"items":[{"quantity":2},{"quantity":3}],"by_name":{}}) == "total 5"
// report({"items":[],"by_name":{}}) == "total 0"
// report({"items":[{"quantity":2},{}],"by_name":{}}) == "Cargo.items[1].quantity: expected int, got missing"
// report({"items":[],"by_name":{"gold":{"quantity":"2"}}}) == "Cargo.by_name.gold.quantity: expected int, got str"
// report({"items":{},"by_name":{}}) == "Cargo.items: expected list, got map"
// report([]) == "Cargo: expected map, got list"
// report({"items":[{},{"quantity":false}],"by_name":{}}) == "Cargo.items[0].quantity: expected int, got missing; Cargo.items[1].quantity: expected int, got bool"
```

### Absent fields and explicit nil

| Declaration | Key absent | Key present with nil |
| --- | --- | --- |
| `coins: int` | Error with received kind `missing` | Error with received kind `nil` |
| `coins: int = 0` | Uses `0` | Error with received kind `nil` |
| `expires_at: str?` | Uses nil | Accepts nil |
| `required expires_at: str?` | Error with received kind `missing` | Accepts nil |

```bs
struct Offer { required expires_at: str? }

pub fn offer_issue(raw: any) -> str {
    for error in types::decode(Offer, raw).errors {
        return "{error.path}: expected {error.expected}, got {error.received}";
    }
    ""
}

pub fn never_expires() -> str {
    let raw: any = {"expires_at": nil};
    offer_issue(raw)
}

// offer_issue({}) == "Offer.expires_at: expected str?, got missing"
// offer_issue({"expires_at":17}) == "Offer.expires_at: expected str, got int"
// never_expires() == ""
```

Extra record fields are ignored. Empty collections are valid and preserve
their type. An integer can fill a float field. String contents and numeric
ranges are application checks. An `any` field accepts every kind.

The input for a record must be a map. Nested maps must have string keys.
Classes, enums and recursive structs are rejected at compile time.

### Decode JSON text

`json::decode(Record, text)` parses JSON and validates the result with the same
rules. Malformed JSON produces one error with `message`, `line` and `column`.
Valid JSON `null` is parsed as nil and checked against the struct's shape.

```bs
struct Wallet { coins: int }

pub fn read_coins(text: str) -> int? {
    let wallet = json::decode(Wallet, text).value;
    if wallet == nil { return nil; }
    wallet.unwrap().coins
}
```
