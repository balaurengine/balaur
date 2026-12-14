use crate::{HostEffect, HostSignature, Options, ScriptLint, Ty, errors, script_lints};

use super::*;
use std::sync::Arc;

mod builtins;
mod contracts;

fn all(source: &str, options: &Options) -> Vec<ScriptLint> {
    let compile = errors(source, options);
    assert!(compile.is_empty(), "{compile:?}");
    // `plain-node-path` has tests of its own; the others spell plain paths.
    let rules = SCRIPT_LINT_RULES
        .iter()
        .filter(|rule| **rule != PLAIN_NODE_PATH)
        .map(|rule| (*rule).to_owned())
        .collect::<Vec<_>>();
    script_lints(source, options, &rules)
}

/// A host function with the effect the engine declares for it.
fn host(key: impl Into<String>, params: Vec<Ty>, ret: Ty) -> HostSignature {
    let key = key.into();
    let (effect, live_receiver, live_result) = match key.as_str() {
        "node.is_valid" | "node.has_tag" | "node.has_component" | "node.name"
        | "node.get_component" | "node.get_node" | "strings::tr" | "input::action_down" => {
            (HostEffect::Reads, false, false)
        }
        "node.visible" => (HostEffect::Reads, true, false),
        "log::info" => (HostEffect::External, false, false),
        "node.set_visible" => (HostEffect::Draws, true, false),
        "scene::patch_components" => (HostEffect::Changes, false, false),
        "node.free" => (HostEffect::Frees, false, false),
        "scene::root" => (HostEffect::Reads, false, true),
        _ => (HostEffect::Calls, false, false),
    };
    HostSignature {
        key,
        params,
        ret,
        effect,
        live_result,
        live_receiver,
        ..HostSignature::default()
    }
}

fn findings(source: &str) -> Vec<(u32, &'static str, bool)> {
    all(source, &Options::default())
        .into_iter()
        .map(|one| (one.pos.line, one.code, one.definite))
        .collect()
}

#[test]
fn nil_guards_follow_short_circuit_branches_and_early_returns() {
    let source = r#"pub fn guarded(value: int?) -> int {
    if value == nil { return 0; }
    value.unwrap()
}
pub fn short(value: int?) -> bool {
    value == nil || value.unwrap() == 0
}
pub fn no(value: int?) -> int {
    if value != nil { return 0; }
    value.unwrap()
}
pub fn unknown(value: int?) -> int { value.unwrap() }
pub fn no_op(value: any) -> any { value.unwrap() }
pub fn read(row: any) -> int { row["missing"].as_int() }
"#;
    assert_eq!(
        findings(source),
        [(10, OPTIONAL_UNWRAP, true), (12, OPTIONAL_UNWRAP, false)]
    );
}

#[test]
fn map_updates_follow_membership_and_mutation() {
    let source = r#"pub fn guarded(key: str) -> int {
    let map: {str: int} = {};
    if !map.has(key) { map[key] = 0; }
    if map.has(key) { map[key] += 1; }
    map[key].or(0)
}
pub fn missing() {
    let map: {str: int} = {"here": 7};
    map["elsewhere"] += 1;
}
pub fn after_remove(map: {str: int}, key: str) {
    if map.has(key) {
        map.remove(key);
        map[key] += 1;
    }
}
pub fn written(map: {str: int}, key: str) -> int {
    map[key] = 9;
    map[key].unwrap()
}
"#;
    assert_eq!(
        findings(source),
        [(9, MAP_UPDATE, true), (14, MAP_UPDATE, false)]
    );
}

#[test]
fn bounds_and_divisors_use_integer_types_and_known_ranges() {
    let source = r"pub fn guarded(rows: [int], index: int, divisor: int) -> int {
    if index < 0 || index >= rows.len() || divisor <= 0 { return 0; }
    rows[index] / divisor
}
pub fn empty() {
    let rows: [int] = [];
    rows.pop();
}
pub fn fixed() -> int { [3, 5][1] % 2 }
pub fn index(rows: [int], at: int) -> int { rows[at] }
pub fn divide(divisor: int) -> int { 20 / divisor }
pub fn float() -> float { 20.0 / 0.0 }
pub fn zero() -> int { 20 / 0 }
pub fn change_after_guard(rows: [int], index: int) -> int {
    if index < 0 || index >= rows.len() { return 0; }
    rows.remove(0);
    rows[index]
}
";
    assert_eq!(
        findings(source),
        [
            (7, LIST_BOUNDS, true),
            (10, LIST_BOUNDS, false),
            (11, INTEGER_DIVISION, false),
            (13, INTEGER_DIVISION, true),
            (17, LIST_BOUNDS, false),
        ]
    );
}

#[test]
fn host_results_and_node_guards_use_resolved_operations() {
    let mut options = Options::default();
    for (name, args, ret) in [
        ("is_valid", vec![Ty::Node], Ty::Bool),
        ("set_visible", vec![Ty::Node, Ty::Bool], Ty::Void),
    ] {
        Arc::make_mut(&mut options.host)
            .functions
            .push(host(format!("node.{name}"), args, ret));
    }
    Arc::make_mut(&mut options.host).functions.push(host(
        "scene::patch_components",
        vec![Ty::Any],
        Ty::Bool,
    ));
    let source = r"pub fn edit(node: Node) -> bool {
    if !node.is_valid() { return false; }
    scene::patch_components(nil);
    if node.is_valid() { return scene::patch_components(nil); }
    false
}
pub fn unknown(node: Node) { node.set_visible(true); }
pub fn missing() {
    let node: Node = nil;
    node.set_visible(true);
}
";
    let found = all(source, &options)
        .into_iter()
        .map(|one| (one.pos.line, one.code, one.definite))
        .collect::<Vec<_>>();
    assert_eq!(
        found,
        [(3, IGNORED_RESULT, false), (10, INVALID_NODE, true)]
    );
}

#[test]
fn exceptions_are_local_and_report_when_the_warning_disappears() {
    let source = r"pub fn expected(value: int?) -> int {
    // expect-lint optional-unwrap Caller supplies a value.
    value.unwrap()
}
pub fn stale(value: int?) -> int {
    // expect-lint optional-unwrap Already checked.
    value.or(0)
}
";
    assert_eq!(findings(source), [(6, STALE_EXPECTATION, false)]);
    assert!(script_lints(source, &Options::default(), &[LIST_BOUNDS.to_owned()]).is_empty());
}

#[test]
fn an_expectation_naming_another_checker_s_rule_is_left_to_it() {
    let source = r"pub fn ring(value: int?) -> int {
    // expect-lint event-cycle it stops at ten
    // expect-lint optional-unwrap
    value.unwrap()
}
";
    assert_eq!(
        findings(source),
        [(3, STALE_EXPECTATION, false), (4, OPTIONAL_UNWRAP, false)]
    );
}

#[test]
fn a_shared_map_guard_does_not_survive_await() {
    let source = r"extern async fn wait();
pub async fn read(map: {str: int}, key: str) -> int {
    if !map.has(key) { return 0; }
    await wait();
    map[key].unwrap()
}
";
    assert_eq!(findings(source), [(5, OPTIONAL_UNWRAP, false)]);
}

#[test]
fn a_dynamic_fallback_is_lazy_and_a_typed_fallback_is_eager() {
    let source = r"pub fn dynamic() -> any {
    let held: any = 3;
    held.or([1][3])
}
pub fn typed() -> int {
    let held: int? = 3;
    held.or([1][3])
}
";
    assert_eq!(findings(source), [(7, LIST_BOUNDS, true)]);
}

#[test]
fn bounds_and_division_use_resolved_constants_and_string_split_contract() {
    let source = r#"const SIZE: int = 200;
const ZERO: int = 0;
const SEPARATOR: str = ":";
pub fn ring(at: int) -> int { at % (2 * SIZE) }
pub fn zero(at: int) -> int { at / ZERO }
pub fn shadow(SIZE: int) -> int { 20 / SIZE }
pub fn split(text: str) -> str { text.split(SEPARATOR)[0] }
pub fn maybe_empty(text: str, separator: str) -> str { text.split(separator)[0] }
pub fn second(text: str) -> str { text.split(":")[1] }
pub fn named_split(text: str) -> str {
    let parts = text.split(":");
    parts[0]
}
"#;
    assert_eq!(
        findings(source),
        [
            (5, INTEGER_DIVISION, true),
            (6, INTEGER_DIVISION, false),
            (8, LIST_BOUNDS, false),
            (9, LIST_BOUNDS, false),
        ]
    );
}

#[test]
fn an_expectation_does_not_hide_a_proven_trap() {
    let source = r"pub fn divide() -> int {
    // expect-lint integer-division believed to have a nonzero divisor
    10 / 0
}
";
    assert_eq!(
        findings(source),
        [(2, STALE_EXPECTATION, false), (3, INTEGER_DIVISION, true)]
    );
}

#[test]
fn guarded_end_relative_indices_use_current_length() {
    let source = r#"pub fn last(rows: [str]) -> str {
    let count = rows.len();
    if count == 0 { return ""; }
    rows[count - 1]
}
pub fn after_read(rows: [str]) -> str {
    if rows.len() != 2 || !rows[1].contains("x") { return ""; }
    rows[1]
}
pub fn second_last(rows: [str]) -> str {
    if rows.len() < 2 { return ""; }
    rows[rows.len() - 2]
}
pub fn definitely_negative(rows: [str]) -> str {
    if rows.len() != 1 { return ""; }
    rows[rows.len() - 2]
}
pub fn after_resize(rows: [str]) -> str {
    let count = rows.len();
    if count == 0 { return ""; }
    rows.pop();
    rows[count - 1]
}
pub fn unrelated(rows: [str], other: [str]) -> str {
    if other.len() == 0 { return ""; }
    rows[other.len() - 1]
}
"#;
    assert_eq!(
        findings(source),
        [
            (16, LIST_BOUNDS, true),
            (22, LIST_BOUNDS, false),
            (26, LIST_BOUNDS, false),
        ]
    );
}

#[test]
fn counted_traversals_need_a_nonnegative_start_and_stable_list() {
    let source = r"pub fn total(rows: [int]) -> int {
    let sum = 0;
    for i in 0..rows.len() {
        sum += rows[i];
    }
    sum
}
pub fn different(rows: [int], other: [int]) -> int {
    let sum = 0;
    for i in 0..other.len() {
        sum += rows[i];
    }
    sum
}
pub fn resize(rows: [int]) -> int {
    let sum = 0;
    let alias = rows;
    for i in 0..rows.len() {
        sum += rows[i];
        alias.pop();
    }
    sum
}
pub fn negative(rows: [int]) -> int {
    let sum = 0;
    for i in -1..rows.len() {
        sum += rows[i];
    }
    sum
}
pub fn shadow(rows: [int]) -> int {
    let sum = 0;
    for i in 0..rows.len() {
        let rows: [int] = [];
        sum += rows[i];
    }
    sum
}
";
    assert_eq!(
        findings(source),
        [
            (11, LIST_BOUNDS, false),
            (19, LIST_BOUNDS, false),
            (20, LIST_BOUNDS, false),
            (27, LIST_BOUNDS, false),
            (35, LIST_BOUNDS, true),
        ]
    );
}

#[test]
fn node_reads_preserve_guards_but_unknown_calls_invalidate_them() {
    let mut options = Options::default();
    for (name, ret) in [
        ("is_valid", Ty::Bool),
        ("name", Ty::Str),
        ("reenter", Ty::Void),
    ] {
        Arc::make_mut(&mut options.host).functions.push(host(
            format!("node.{name}"),
            vec![Ty::Node],
            ret,
        ));
    }
    let source = r#"pub fn read(node: Node, count: int?) -> int {
    if count == nil { return 0; }
    if node.name().contains("item") { return count.unwrap(); }
    node.reenter();
    count.unwrap()
}
"#;
    let found = all(source, &options);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].pos.line, found[0].code), (5, OPTIONAL_UNWRAP));
}

// A library function written in Balaur Script declares no effect: the
// checker reads its body, so a pure one keeps the guard and the unknown call
// after it is the control.
#[test]
fn a_library_function_the_checker_reads_keeps_guards() {
    let source = r"extern fn poke();
pub fn read(map: {str: int}, key: str) -> int {
    if !map.has(key) { return 0; }
    if geometry2d::is_clockwise([]) { return 1; }
    let kept = map[key].unwrap();
    poke();
    kept + map[key].unwrap()
}
";
    assert_eq!(findings(source), [(7, OPTIONAL_UNWRAP, false)]);
}

#[test]
fn updating_one_local_keeps_guards_about_others() {
    let source = r"pub fn guarded(rows: [int], index: int, total: int) -> int {
    if index < 0 || index >= rows.len() { return 0; }
    total += 1;
    rows[index] + total
}
pub fn moved(rows: [int], index: int) -> int {
    if index < 0 || index >= rows.len() { return 0; }
    index += 1;
    rows[index]
}
";
    assert_eq!(findings(source), [(9, LIST_BOUNDS, false)]);
}

#[test]
fn counted_loops_preserve_unwritten_guards_and_check_rewritten_counters() {
    let source = r"pub fn guarded(count: int) -> int {
    if count <= 0 { return 0; }
    let sum = 0;
    for i in 0..3 { sum += i; }
    sum % count
}
pub fn rewritten() -> int {
    let sum = 0;
    let first = true;
    for i in 0..3 {
        sum += [1, 2, 3][i];
        if first { first = false; i = -2; }
    }
    sum
}
pub fn call_between_iterations(rows: [int]) -> int {
    let sum = 0;
    for i in 0..rows.len() {
        sum += [1, 2, 3][i];
        reset(i);
    }
    sum
}
fn reset(index: &mut int) { index = -2; }
";
    assert_eq!(
        findings(source),
        [(11, LIST_BOUNDS, false), (19, LIST_BOUNDS, false)]
    );
}

#[test]
fn successful_reads_guard_later_uses_until_mutation() {
    let source = r"pub fn list(rows: [int]) -> int {
    let last = rows[2];
    let earlier = rows[0];
    rows.pop();
    last + earlier + rows[2]
}
pub fn optional(value: int?) -> int {
    value.unwrap() + value.unwrap()
}
pub fn changed_receiver() -> int {
    let rows = [1];
    rows[if true { rows = []; 0 } else { 0 }]
}
";
    assert_eq!(
        findings(source),
        [
            (2, LIST_BOUNDS, false),
            (5, LIST_BOUNDS, false),
            (8, OPTIONAL_UNWRAP, false),
            (12, LIST_BOUNDS, false),
        ]
    );
}

#[test]
fn arithmetic_and_vector_construction_keep_guards_in_scope() {
    let source = r"pub fn guarded(rows: [float]) -> float {
    if rows.len() != 3 { return 0.0; }
    let origin = vec2(math::abs(rows[0]), rows[1]);
    origin.x + rows[2]
}
pub fn after_argument_change(rows: [float]) -> float {
    if rows.len() != 3 { return 0.0; }
    vec2(remove(rows), rows[2]).x
}
fn remove(rows: [float]) -> float { rows.pop() }
";
    assert_eq!(
        findings(source),
        [(8, LIST_BOUNDS, false), (10, LIST_BOUNDS, false)]
    );
}

#[test]
fn inserting_requires_an_index_that_survives_evaluation_of_the_value() {
    let source = r"pub fn at_end() {
    let rows = [1];
    rows.insert(1, rows.pop());
}
pub fn at_start() {
    let rows = [1];
    rows.insert(0, rows.pop());
}
pub fn never_evaluates_value() {
    let rows = [1];
    rows.insert(2, 1 / 0);
}
";
    assert_eq!(
        findings(source),
        [(3, LIST_BOUNDS, false), (11, LIST_BOUNDS, true)]
    );
}

#[test]
fn safe_list_lookup_does_not_need_a_bounds_guard() {
    let source = r"pub fn safe(rows: [int], at: int) -> int {
    rows.get(at).or(0)
}
pub fn checked(rows: [int], at: int) -> int {
    rows[at]
}
";
    assert_eq!(findings(source), [(5, LIST_BOUNDS, false)]);
}

#[test]
fn writing_a_local_record_field_keeps_guards_about_other_values() {
    let source = r"pub struct Stock { count: int, rows: [int], }
pub fn guarded(rows: [int]) -> int {
    let stock = Stock { count: 0, rows: [] };
    if rows.len() == 0 { return 0; }
    stock.count += 1;
    rows[0]
}
pub fn replaced(stock: Stock) -> int {
    if stock.rows.len() == 0 { return 0; }
    stock.rows = [];
    stock.rows[0]
}
";
    assert_eq!(findings(source), [(11, LIST_BOUNDS, false)]);
}

#[test]
fn character_list_bounds_follow_string_guards() {
    let source = r#"pub fn guarded(text: str) -> str {
    if text == "" { return ""; }
    text.chars()[0]
}
pub fn from_length(text: str) -> str {
    if text.len() == 0 { return ""; }
    let letters = text.chars();
    letters[0]
}
pub fn unknown(text: str) -> str { text.chars()[0] }
pub fn reset(text: str) -> str {
    let changed = text;
    if changed == "" { return ""; }
    changed = "";
    changed.chars()[0]
}
pub fn empty(text: str) -> str {
    if text.len() != 0 { return ""; }
    text.chars()[0]
}
pub fn second(text: str) -> str {
    if text.len() < 2 { return ""; }
    text.chars()[1]
}
pub fn empty_literal() -> str { "".chars()[0] }
"#;
    assert_eq!(
        findings(source),
        [
            (10, LIST_BOUNDS, false),
            (15, LIST_BOUNDS, false),
            (19, LIST_BOUNDS, true),
            (23, LIST_BOUNDS, false),
            (25, LIST_BOUNDS, true),
        ]
    );
}

#[test]
fn positive_node_predicates_prove_liveness_until_the_handle_can_change() {
    let source = r#"pub fn guarded(node: Node) {
    if !node.has_component("widget") { return; }
    node.set_visible(true);
}
pub fn tagged(node: Node) {
    if node.has_tag("panel") { node.set_visible(true); }
}
pub fn checked(node: Node) {
    if node.is_valid() && !node.has_component("widget") { node.set_visible(true); }
}
pub fn absent(node: Node) {
    if !node.has_tag("panel") { node.set_visible(true); }
}
fn replace(node: &mut Node) -> str { node = nil; "panel" }
pub fn changed(node: Node) {
    let at = node;
    if at.has_tag(replace(at)) { at.set_visible(true); }
}
pub fn freed(node: Node) {
    if node.has_tag("panel") {
        node.free();
        node.set_visible(true);
    }
}
"#;
    let mut options = Options::default();
    for (name, args, ret) in [
        ("has_tag", vec![Ty::Node, Ty::Str], Ty::Bool),
        ("has_component", vec![Ty::Node, Ty::Str], Ty::Bool),
        ("is_valid", vec![Ty::Node], Ty::Bool),
        ("set_visible", vec![Ty::Node, Ty::Bool], Ty::Void),
        ("free", vec![Ty::Node], Ty::Void),
    ] {
        Arc::make_mut(&mut options.host)
            .functions
            .push(host(format!("node.{name}"), args, ret));
    }
    let findings = all(source, &options)
        .into_iter()
        .map(|one| (one.pos.line, one.code, one.definite))
        .collect::<Vec<_>>();
    assert_eq!(
        findings,
        [
            (12, INVALID_NODE, false),
            (17, INVALID_NODE, false),
            (17, INVALID_NODE, false),
            (22, INVALID_NODE, true)
        ]
    );
}

#[test]
fn a_successful_visibility_read_guards_later_uses() {
    let source = r"pub fn twice(node: Node) -> bool {
    if !node.visible() { return false; }
    node.visible()
}
pub fn missing() -> bool {
    let node: Node = nil;
    node.visible();
    node.visible()
}
";
    let mut options = Options::default();
    Arc::make_mut(&mut options.host)
        .functions
        .push(host("node.visible", vec![Ty::Node], Ty::Bool));
    let findings = all(source, &options)
        .into_iter()
        .map(|one| (one.pos.line, one.code, one.definite))
        .collect::<Vec<_>>();
    assert_eq!(findings, [(7, INVALID_NODE, true)]);
}

#[test]
fn node_methods_check_the_receiver_captured_before_the_arguments() {
    let source = r"pub fn replaces_nil(live: Node) {
    if !live.is_valid() { return; }
    let node: Node = nil;
    node.set_visible(if true { node = live; true } else { false });
}
pub fn replaces_live(node: Node) {
    if !node.is_valid() { return; }
    node.set_visible(if true { node = nil; true } else { false });
}
pub fn releases(node: Node) {
    if !node.is_valid() { return; }
    node.set_visible(if true { node.free(); true } else { false });
}
";
    let mut options = Options::default();
    for (name, args, ret) in [
        ("is_valid", vec![Ty::Node], Ty::Bool),
        ("set_visible", vec![Ty::Node, Ty::Bool], Ty::Void),
        ("free", vec![Ty::Node], Ty::Void),
    ] {
        Arc::make_mut(&mut options.host)
            .functions
            .push(host(format!("node.{name}"), args, ret));
    }
    let found = all(source, &options)
        .into_iter()
        .map(|one| (one.pos.line, one.code, one.definite))
        .collect::<Vec<_>>();
    assert_eq!(found, [(4, INVALID_NODE, true), (12, INVALID_NODE, false)]);
}

#[test]
fn component_writes_check_the_captured_node_after_evaluating_the_value() {
    let source = r"fn erase(node: Node) -> float {
    node.free();
    10.0
}
pub fn plain(node: Node) {
    if node.is_valid() { node.widget.width = erase(node); }
}
pub fn compound(node: Node) {
    if node.is_valid() { node.widget.width += erase(node); }
}
pub fn local(node: Node) {
    if node.is_valid() {
        node.widget.width = if true { let width = 9.0; width + 1.0 } else { 0.0 };
    }
}
pub fn missing(other: Node) {
    let node: Node = nil;
    node.widget.width = erase(other);
}
";
    let mut options = Options::default();
    for (name, ret) in [("is_valid", Ty::Bool), ("free", Ty::Void)] {
        Arc::make_mut(&mut options.host).functions.push(host(
            format!("node.{name}"),
            vec![Ty::Node],
            ret,
        ));
    }
    Arc::make_mut(&mut options.host)
        .components
        .push(("widget".into(), vec![("width".into(), Ty::Float)]));
    let findings = all(source, &options)
        .into_iter()
        .map(|one| (one.pos.line, one.code, one.definite))
        .collect::<Vec<_>>();
    assert_eq!(
        findings,
        [
            (6, INVALID_NODE, false),
            (9, INVALID_NODE, false),
            (18, INVALID_NODE, true)
        ]
    );
}

#[test]
fn script_heap_writes_keep_only_local_node_liveness() {
    let source = r#"pub class Selection { pub node: Node, }
pub fn edit(node: Node, rows: [int], named: {str: Node}, cell: any, selection: Selection) {
    if !node.is_valid() || !selection.node.is_valid() { return; }
    rows.push(3);
    rows[0] = 4;
    named["first"] = node;
    cell["first"] = node;
    selection.node = nil;
    node.set_visible(cell["enabled"].as_bool());
    selection.node.set_visible(true);
}
"#;
    let mut options = Options::default();
    for (name, args, ret) in [
        ("is_valid", vec![Ty::Node], Ty::Bool),
        ("set_visible", vec![Ty::Node, Ty::Bool], Ty::Void),
    ] {
        Arc::make_mut(&mut options.host)
            .functions
            .push(host(format!("node.{name}"), args, ret));
    }
    let findings = all(source, &options)
        .into_iter()
        .map(|one| (one.pos.line, one.code, one.definite))
        .collect::<Vec<_>>();
    assert_eq!(
        findings,
        [(5, LIST_BOUNDS, false), (10, INVALID_NODE, false)]
    );
}

#[test]
fn inspecting_maps_and_dynamic_values_keeps_membership_guards() {
    let source = r#"pub fn read(rows: {str: int}, data: any) -> int {
    if !rows.has("one") { return 0; }
    let count = rows.len() + rows.keys().len() + rows.values().len();
    let seen = data.kind() + data.text();
    let sorted = data.sorted();
    rows["one"].unwrap() + count + seen.len() + sorted.keys().len()
}
pub fn removed(rows: {str: int}) -> int {
    if !rows.has("one") { return 0; }
    rows.remove("one");
    rows["one"].unwrap()
}
pub fn removed_through_any(rows: {str: int}, data: any) -> int {
    if !rows.has("one") { return 0; }
    data.remove("one");
    rows["one"].unwrap()
}
"#;
    assert_eq!(
        findings(source),
        [(11, OPTIONAL_UNWRAP, false), (16, OPTIONAL_UNWRAP, false)]
    );
}

#[test]
fn list_aliases_share_length_guards_until_a_binding_or_list_changes() {
    let source = r"pub fn guarded(rows: [int]) -> int {
    let alias = rows;
    if rows.len() < 2 { return 0; }
    alias[1]
}
pub fn assigned(rows: [int]) -> int {
    let alias: [int] = [];
    if rows.len() == 0 { return 0; }
    alias = rows;
    alias[0]
}
pub fn resized(rows: [int]) -> int {
    let alias = rows;
    if rows.len() == 0 { return 0; }
    rows.pop();
    alias[0]
}
pub fn rebound(rows: [int]) -> int {
    let live = rows;
    let alias = live;
    live = [];
    if alias.len() == 0 { return 0; }
    live[0]
}
";
    assert_eq!(
        findings(source),
        [(16, LIST_BOUNDS, false), (23, LIST_BOUNDS, true)]
    );
}

#[test]
fn replacing_entries_keeps_outer_list_lengths_but_forgets_nested_lengths() {
    let source = r"pub fn replaced() -> int {
    let rows = [1];
    let held = rows;
    rows[0] = 2;
    held[0]
}
pub fn nested(rows: [[int]]) -> int {
    if rows.len() == 0 || rows[0].len() == 0 { return 0; }
    rows[0] = [];
    rows[0][0]
}
";
    assert_eq!(findings(source), [(10, LIST_BOUNDS, false)]);
}

#[test]
fn branches_with_the_same_list_length_share_that_length() {
    let source = r"pub fn chosen(swap: bool) -> int {
    let rows = if swap { [2, 1] } else { [1, 2] };
    rows[1]
}
pub fn matched(kind: int) -> int {
    let rows = match kind {
        0 => [1],
        _ => [2],
    };
    rows[0]
}
pub fn mixed(swap: bool) -> int {
    let rows = if swap { [1, 2] } else { [1] };
    rows[1]
}
";
    assert_eq!(findings(source), [(14, LIST_BOUNDS, false)]);
}

#[test]
fn counted_loops_keep_bounds_when_their_calls_only_read() {
    let source = r"pub fn guarded(rows: [int]) -> int {
    let sum = 0;
    for i in 0..rows.len() {
        sum += rows[i] + rows.len() + (math::abs(i as float) as int);
    }
    sum
}
";
    assert!(findings(source).is_empty());
}

#[test]
fn list_iteration_keeps_guards_only_when_its_body_preserves_them() {
    let source = r"pub fn guarded(rows: [int], values: [int], index: int) -> int {
    if index < 0 || index >= rows.len() { return 0; }
    let total = 0;
    for value in values { total += rows[index] + value; }
    total + rows[index]
}
pub fn resized(rows: [int], values: [int], index: int) -> int {
    if index < 0 || index >= rows.len() { return 0; }
    for value in values { if rows.len() > 0 { rows.pop(); } }
    rows[index]
}
pub fn rebound(bounds: [int], values: [int], index: int) -> int {
    if index < 0 || index >= bounds.len() { return 0; }
    for value in values { index = value; }
    bounds[index]
}
";
    assert_eq!(
        findings(source),
        [(10, LIST_BOUNDS, false), (15, LIST_BOUNDS, false)]
    );
}

#[test]
fn counted_loops_use_the_bounds_captured_when_entering_the_loop() {
    let source = r"pub fn guarded(rows: [int], start: int) -> int {
    if start < 0 { return 0; }
    let sum = 0;
    for i in start..rows.len() {
        sum += rows[i];
    }
    sum
}
pub fn unguarded(rows: [int], start: int) -> int {
    let sum = 0;
    for i in start..rows.len() {
        sum += rows[i];
    }
    sum
}
pub fn resized(rows: [int], start: int) -> int {
    if start < 0 { return 0; }
    let sum = 0;
    for i in start..rows.len() {
        if rows.len() == 0 { return sum; }
        rows.pop();
        sum += rows[i];
    }
    sum
}
pub fn rebound_during_end(rows: [int]) -> int {
    let start = -1;
    let sum = 0;
    for i in start..(if true { start = 0; rows.len() } else { 0 }) {
        sum += rows[i];
    }
    sum
}
";
    assert_eq!(
        findings(source),
        [
            (12, LIST_BOUNDS, false),
            (22, LIST_BOUNDS, false),
            (30, LIST_BOUNDS, false),
        ]
    );
}

#[test]
fn a_node_operation_that_returned_guards_later_uses_until_an_unknown_call() {
    let source = r"fn elsewhere() { scene::root().free(); }
pub fn write_then_show(node: Node) {
    node.widget.width = 4.0;
    node.set_visible(true);
    let width = node.widget.width;
    node.widget.height = width;
}
pub fn show_then_read(node: Node) -> float {
    node.set_visible(false);
    node.widget.width
}
pub fn call_between(node: Node) {
    node.widget.width = 4.0;
    elsewhere();
    node.set_visible(true);
}
pub fn missing() {
    let node: Node = nil;
    node.widget.width = 1.0;
    node.set_visible(true);
}
";
    let mut options = freeing_options();
    Arc::make_mut(&mut options.host).components.push((
        "widget".into(),
        vec![("width".into(), Ty::Float), ("height".into(), Ty::Float)],
    ));
    let found = all(source, &options)
        .into_iter()
        .map(|one| (one.pos.line, one.code, one.definite))
        .collect::<Vec<_>>();
    assert_eq!(found, [(15, INVALID_NODE, false), (19, INVALID_NODE, true)]);
}

/// `set_visible`, `free` and `scene::root`, for a helper that frees a node.
fn freeing_options() -> Options {
    let mut options = Options::default();
    for (key, params, ret) in [
        ("node.set_visible", vec![Ty::Node, Ty::Bool], Ty::Void),
        ("node.free", vec![Ty::Node], Ty::Void),
        ("node.is_valid", vec![Ty::Node], Ty::Bool),
        ("node.get_component", vec![Ty::Node, Ty::Str], Ty::Any),
        ("scene::root", vec![], Ty::Node),
    ] {
        Arc::make_mut(&mut options.host)
            .functions
            .push(host(key, params, ret));
    }
    options
}

fn script_findings(path: &str, source: &str) -> Vec<(u32, &'static str, bool)> {
    let mut options = freeing_options();
    options.path = path.into();
    all(source, &options)
        .into_iter()
        .map(|one| (one.pos.line, one.code, one.definite))
        .collect()
}

#[test]
fn a_scripts_own_node_is_live_until_an_unknown_call() {
    let source = r#"fn elsewhere() { scene::root().free(); }
async fn later() {}
pub class Panel { node: Node }
impl Panel {
    pub fn init() {
        self.node.set_visible(true);
    }
    pub async fn resumed() {
        await later();
        self.node.set_visible(true);
    }
    pub fn after_a_call() {
        elsewhere();
        self.node.set_visible(true);
    }
    pub fn after_a_read() -> any {
        let seen = self.node.get_component("shape2d");
        self.node.set_visible(true);
        seen
    }
}
pub class Row { node: Node }
impl Row {
    pub fn show() { self.node.set_visible(true); }
}
"#;
    assert_eq!(
        script_findings("scripts/panel.bs", source),
        [(14, INVALID_NODE, false), (24, INVALID_NODE, false)]
    );
}

#[test]
fn a_script_that_reassigns_its_node_proves_nothing_about_it() {
    let source = r"pub class Panel { node: Node }
impl Panel {
    pub fn init() { self.node.set_visible(true); }
    pub fn swap(other: Node) { self.node = other; }
}
";
    assert_eq!(
        script_findings("scripts/panel.bs", source),
        [(3, INVALID_NODE, false)]
    );
}

#[test]
fn reading_host_modules_keep_guards_and_other_host_calls_clear_them() {
    let source = r#"pub fn label(node: Node) {
    if !node.is_valid() { return; }
    node.widget.text = strings::tr("title", {});
    node.widget.visible = input::action_down("jump");
    node.widget.visible = game::reload("jump");
}
"#;
    let mut options = Options::default();
    for (key, params, ret) in [
        ("node.is_valid", vec![Ty::Node], Ty::Bool),
        ("strings::tr", vec![Ty::Str, Ty::Any], Ty::Str),
        ("input::action_down", vec![Ty::Str], Ty::Bool),
        ("game::reload", vec![Ty::Str], Ty::Bool),
    ] {
        Arc::make_mut(&mut options.host)
            .functions
            .push(host(key, params, ret));
    }
    Arc::make_mut(&mut options.host).components.push((
        "widget".into(),
        vec![("text".into(), Ty::Str), ("visible".into(), Ty::Bool)],
    ));
    let found = all(source, &options)
        .into_iter()
        .map(|one| (one.pos.line, one.code, one.definite))
        .collect::<Vec<_>>();
    assert_eq!(found, [(5, INVALID_NODE, false)]);
}

#[test]
fn calls_keep_the_facts_their_callees_cannot_change() {
    let source = r#"fn label(count: int) -> str { log::info("{count}"); "{count}".trim().slice(0, 4) }
fn grow(rows: [int]) { rows.push(1); }
fn close() { scene::root().free(); }
fn through() { close(); }
pub fn pure(node: Node, rows: [int]) -> int {
    if !node.is_valid() || rows.len() == 0 { return 0; }
    let text = label(rows.len());
    node.set_visible(text != "");
    rows[0]
}
pub fn writes(node: Node, rows: [int]) -> int {
    if !node.is_valid() || rows.len() == 0 { return 0; }
    grow(rows);
    node.set_visible(true);
    rows[0]
}
pub fn frees(node: Node) {
    if !node.is_valid() { return; }
    through();
    node.set_visible(true);
}
"#;
    let mut options = freeing_options();
    Arc::make_mut(&mut options.host)
        .functions
        .push(host("log::info", vec![Ty::Str], Ty::Void));
    let found = all(source, &options)
        .into_iter()
        .map(|one| (one.pos.line, one.code, one.definite))
        .collect::<Vec<_>>();
    assert_eq!(found, [(15, LIST_BOUNDS, false), (20, INVALID_NODE, false)]);
}

#[test]
fn a_field_assigned_a_value_that_is_never_nil_is_present() {
    let source = r"pub class Rows { n: int }
fn make() -> Rows { Rows { n: 1 } }
fn maybe() -> Rows? { nil }
fn loose() -> any { nil }
pub class Store { internal held: Rows? }
impl Store {
    fn literal() -> Rows {
        if self.held == nil { self.held = Rows { n: 0 }; }
        self.held.unwrap()
    }
    fn made() -> Rows {
        if self.held == nil { self.held = make(); }
        self.held.unwrap()
    }
    fn optional() -> Rows {
        if self.held == nil { self.held = maybe(); }
        self.held.unwrap()
    }
    fn dynamic() -> Rows {
        if self.held == nil { self.held = loose(); }
        self.held.unwrap()
    }
    fn reset() { self.held = nil; }
    fn cleared() -> Rows {
        if self.held == nil { self.held = make(); }
        self.reset();
        self.held.unwrap()
    }
    fn other(store: Store) -> Rows {
        store.held = make();
        store.held.unwrap()
    }
}
pub fn local() -> int {
    let made: Rows? = nil;
    made = make();
    made.unwrap().n
}
";
    assert_eq!(
        findings(source),
        [
            (17, OPTIONAL_UNWRAP, false),
            (21, OPTIONAL_UNWRAP, false),
            (27, OPTIONAL_UNWRAP, false),
        ]
    );
}
