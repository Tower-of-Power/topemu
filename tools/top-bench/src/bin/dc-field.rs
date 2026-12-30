// SPDX-License-Identifier: MPL-2.0
//! Fixed run of the same workload as `top-bench dc --warmup 2 --fields 12`.
//! Build with `--no-default-features` to omit the host session stack.

#[path = "../dc.rs"]
mod dc;

fn main() -> Result<(), String> {
    dc::run(&dc::Options {
        warmup: 2,
        fields: 12,
        json: None,
    })
}
