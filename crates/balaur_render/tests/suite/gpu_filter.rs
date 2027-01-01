//! The hosted runners with no GPU leave the tests that draw out by the name
//! of their module (`.github/workflows/test.yml`): a module that asks for a
//! GPU and is not named there fails on them, where `gpu_present` refuses to
//! skip.

use std::path::Path;

/// The modules of this suite that call `gpu_present`, by file name.
fn drawing_modules(suite: &Path) -> Vec<String> {
    let mut modules: Vec<String> = std::fs::read_dir(suite)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_stem()?.to_str()?.to_owned();
            let draws = path.extension().is_some_and(|ext| ext == "rs")
                && name != "gpu_filter"
                && std::fs::read_to_string(&path)
                    .unwrap()
                    .contains("gpu_present()");
            draws.then_some(name)
        })
        .collect();
    modules.sort();
    modules
}

#[test]
fn every_module_that_draws_is_left_out_where_there_is_no_gpu() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workflow = std::fs::read_to_string(root.join("../../.github/workflows/test.yml")).unwrap();
    let filters: Vec<&str> = workflow
        .lines()
        .filter(|line| line.contains("filter:") && line.contains("package(balaur_render)"))
        .collect();
    assert_eq!(filters.len(), 2, "the Linux and the Windows runner's");
    let modules = drawing_modules(&root.join("tests/suite"));
    assert!(!modules.is_empty(), "no module of the suite draws");
    for module in &modules {
        for filter in &filters {
            let named = filter
                .split(['(', '|', ')'])
                .any(|word| word == module.as_str());
            assert!(named, "`{module}` draws and is not in: {}", filter.trim());
        }
    }
}
