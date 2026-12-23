#[path = "support/revision_cost.rs"]
mod revision_cost;

fn main() {
    revision_cost::run(Some(
        rentgen_workbench_runtime::revision::compare_breakpoints,
    ));
}
