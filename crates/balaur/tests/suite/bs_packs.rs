//! What an export's pack carries of its `.bs` scripts, and what a runtime
//! that cannot read it says.

#![cfg(any(feature = "bs", feature = "bs-jit"))]

use crate::bs::project;
use balaur::{AppConfig, standard_app};

// A runtime built from another compiler reads none of a pack's units, and
// says which compiler wrote them and which it is.
#[test]
fn a_pack_from_another_compiler_names_both_compilers() {
    balaur_core::logbuf::capture_for_test();
    let dir = project("spinner.bs");
    let mut pack = balaur::build_pack(dir.path()).unwrap();
    drop(dir);
    let theirs = b"0123456789abcdef";
    let units = pack
        .scripts
        .values_mut()
        .chain(pack.assets.get_mut(balaur_script_bs::PROJECT_UNIT));
    for unit in units {
        assert_eq!(
            &unit[..4],
            &16u32.to_le_bytes(),
            "a unit opens with its compiler"
        );
        unit[4..20].copy_from_slice(theirs);
    }
    let Err(refused) =
        standard_app(AppConfig::packed(pack)).and_then(|mut app| app.load_project().map(|_| ()))
    else {
        panic!("a pack of another compiler's units loaded");
    };
    let refused = format!("{refused:#}");
    let said: Vec<String> = balaur_core::logbuf::recent(500)
        .into_iter()
        .filter(|e| e.level == "error")
        .map(|e| e.message)
        .collect();
    let named = |line: &String| {
        let ours = line
            .split("this runtime's compiler is ")
            .nth(1)
            .unwrap_or("");
        line.contains("compiled by balaur_bs 0123456789abcdef")
            && ours.len() > 16
            && ours[..16].bytes().all(|b| b.is_ascii_hexdigit())
            && !ours.starts_with("0123456789abcdef")
    };
    assert!(said.iter().any(named), "the load says nothing: {said:#?}");
    assert!(
        refused.starts_with("scripts/") && named(&refused),
        "the script is not named with both: {refused}"
    );
}

// A unit in a pack names the runs of the engine's records the project's unit
// holds rather than writing them again, and still runs as it came
// (`bs::an_exported_bs_spinner_runs_from_the_pack_alone`).
#[test]
fn a_packed_unit_leaves_the_engine_s_records_to_the_project_s_unit() {
    let dir = project("spinner.bs");
    let pack = balaur::build_pack(dir.path()).unwrap();
    let spinner = pack.scripts["scripts/spinner.bs"].len();
    let project = pack.assets[balaur_script_bs::PROJECT_UNIT].len();
    assert!(
        spinner * 4 < project,
        "the spinner's unit is {spinner} bytes beside the project's {project}"
    );
}
