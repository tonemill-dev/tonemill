//! Lets a page call a function of the program again and again.

use std::env;

fn main() {
    let is_wasm = env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|arch| arch == "wasm32");
    if is_wasm {
        // The page finds the function by its place in this table, as `src/main.rs` says.
        println!("cargo::rustc-link-arg-bins=--export-table");
    }
    println!("cargo::rerun-if-changed=build.rs");
}
