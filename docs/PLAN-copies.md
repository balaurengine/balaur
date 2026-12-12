# Plan: copies

A value is looked at through a reference. It is copied only where the copy
is the point. One `v.clone()` in a `map` copies every value of every map
at every level of nesting. This plan is the rule, what holds it, and the
copies a review of the whole engine found, to be taken down.

## The rule

1. **Borrow to read.** A function that only reads takes `&T`, `&str`,
   `&[T]`, an iterator of references. It does not take `T` and it does not
   clone what it was lent.
2. **Move what is done with.** A value its holder will not read again is
   moved (`into_iter`, `std::mem::take`, `mem::replace`, an `_owned`
   variant of a converter), not converted by reference and dropped.
3. **Share what does not change.** Data many hold and nobody writes (a
   parsed document, a schema, a table of names) is behind `Rc` or `Arc`; a
   holder that must end a `RefCell` or world borrow before something
   re-enters clones the `Rc`, not the data.
4. **A copy that stays says why.** Where the copy is the point, the line
   above it says so, starting `// copy:`. The reasons there are:
   - the value must outlive what it was read from (it crosses a thread, a
     frame, a call back into a script that may change the source);
   - a snapshot is wanted: the original is about to change and the old
     value is still needed (an undo, a put-back on refusal, a rollback);
   - a borrow must end before code runs that takes the same cell or the
     world, and the data is small or cannot be shared.
5. **A reference is not free either.** What is written through a shared
   value is seen by everyone holding it. So before a copy becomes a
   reference or an `Rc`: who else holds it, who writes it, and whether a
   reader was counting on the old value. Shared data is immutable data; a
   writer gets its own (`Rc::make_mut`, or the copy of rule 4).

Cheap handles are not copies in this sense: `Rc`, `Arc`, `SmolStr`,
`Entity`, an id, a `Copy` type. Cloning one is how it is shared.

## What holds it

- `scripts/copy_lints.py` (run by `scripts/precommit.sh --lints`): the
  shapes below, each a finding unless the line above says `// copy:`.
  - **copy-per-item**: `.clone()`, `.to_vec()`, `.to_owned()` or
    `.to_string()` inside the closure of a `map`, `for_each`, `filter_map`
    or `flat_map`, or `.cloned()` before a `collect`: a copy an item, of
    what the items were lent from.
  - **copy-to-iterate**: `for x in y.clone()`, `for x in y.to_vec()`.
  - **copy-to-borrow**: `&x.clone()`, `&x.to_vec()`, `&x.to_owned()`.
  - **copy-out-of-a-cell**: `.borrow().<...>.get(k).cloned()` and
    `.borrow().clone()`.
  A fifth shape is reported and never fails, since only a reader can tell:
  **convert-by-reference**, a `from_*`/`to_*`/`dynamic` converter called on
  `&local`, which is a second copy where `local` is not read again.
  The lint cannot see a type, so a cheap handle cloned inside a closure is
  a finding too: `// copy: a handle`, or `.map(Rc::clone)`.
  It holds a baseline, `scripts/copy_lints.baseline`: a finding not in the
  baseline fails, and so does a baseline line that no longer matches, so the
  file only shrinks.
- clippy's `needless_pass_by_value`, `implicit_clone`,
  `unnecessary_to_owned`, `assigning_clones` and
  `large_types_passed_by_value`, on with `pedantic`. `redundant_clone` is
  in `nursery`, which the workspace leaves off, so it is turned on by name.
- Benches in `crates/balaur_bench/benches/`: `json`, a megabyte document
  read and handed to a script, and `controls`, a hundred form controls
  filled through `ui::write`, so the two costs this plan holds to have a number a change is held
  against. A time is taken on a quiet machine, or by the CPU the process
  spent: a load of about 300 inflates it tenfold.

## The review

The copy sites of every crate outside tests number about 3,560
(`.clone()`, `.to_vec()`, `.to_owned()`, `.to_string()`, `.cloned()`).
About 770 are cheap handles, about 2,000 are needed (an owned answer to a
script, a stored name, an error's text, a move across threads, a snapshot
that ends a borrow), and about **300 are avoidable**, listed here by where
they run. `[V]` was verified by reading the function and its callers; `[I]`
was inferred from the line. None is taken down until it is read again and,
where it is hot, measured. Paths are under `crates/`.

### Left, each across crates

Each needs one change in two or more crates at once, so it waits for its
own commit. Paths are under `crates/`.

1. `balaur_script_bs/src/host/tasks.rs` (`deliver`): a wake's payload is
   lent to each waiting home and moved into the last, but
   `ScriptHost::wake` takes it by reference, so the first convert still
   copies. Fix: `wake` takes the value, with its callers in `balaur_core`
   (events, handler, timers) and `balaur_websocket`.
2. `balaur_script/src/value.rs` (`FromArg`): a text property read and
   every `String` parameter copied to a host `String` only to be copied
   again. Needs bindings that read to take `&str`, valid only until the
   binding re-enters the script, in every crate with bindings.
3. `balaur_asset/src/texture_asset.rs`: a path `String` for each sprite
   drawn. `TextureSource.path` becomes `Rc<str>` with its readers in
   `balaur_render` and `balaur_ui`.
4. `balaur_core/src/scene/place.rs`: every placed node's `Entity` in a
   `Vec` for each reader a frame. Fix: `Rc<[Entity]>`, with
   `balaur_render/src/mirror.rs` iterating it by reference.
5. `balaur_core/src/components/derived.rs` `[I]`: one archetype move a
   component a node at instantiate. Each component applies through its
   own type-erased `apply`, so one insert a node needs a batched builder.
6. `balaur_ui/src/widget/schema.rs`: the whole `Widget` rebuilt on a
   write of two or more keys, because core reports `Written::Whole`.
   Fix: `Written` names the indexes it wrote.
7. `balaur_ui/src/widget/input.rs` by `balaur_core/src/ids.rs`: a click
   or an edit resolves its id by walking the subtree, once a tick now.
   Fix: an index in `ids`, picking the same duplicate `ids::find` does.
8. `balaur_ui/src/widget/kinds.rs` (`stack`): every child's subtree
   measured again each frame. A cache needs one epoch over what a
   measure reads: the theme, the text generation, the scale, the fonts.
9. `balaur_ui/src/widget/taffy.rs` (`gather`): a new map for every root
   and every scroll, tab, stack and fold solve. Reuse threads a pool
   through the solve, and the file is at the 1,200-line limit.

## Steps

1. **Across crates.** The nine items above, one commit each. Done: the
   list is empty.

Each step: read the site again, change it, run the crate's tests, and
where it was hot, the bench before and after. Each copy turned into a
reference answers rule 5 in its commit.
