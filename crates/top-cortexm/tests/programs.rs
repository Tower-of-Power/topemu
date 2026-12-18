// SPDX-License-Identifier: MPL-2.0
//! The own-source test programs under `testroms/a2600/elf/core`: every output word carries a
//! hand-derived expectation in its `.s` file, and the same image runs under both timing profiles.

mod common;

use common::check_program;
use top_cortexm::Profile;

macro_rules! program {
    ($test:ident, $name:literal) => {
        #[test]
        fn $test() {
            let image: &[u8] = include_bytes!(concat!(
                "../../../testroms/a2600/elf/core/",
                $name,
                ".thumb"
            ));
            let src = include_str!(concat!("../../../testroms/a2600/elf/core/", $name, ".s"));
            for profile in [Profile::Unit, Profile::M4] {
                check_program(image, src, profile);
            }
        }
    };
}

program!(t0_data_processing, "t0_alu");
program!(t0_loads_and_stores, "t0_mem");
program!(t0_branches, "t0_branch");
program!(t0_system_instructions, "t0_sys");
program!(t1_data_processing, "t1_dp");
program!(t1_loads_and_stores, "t1_mem");
program!(t1_conditional_execution, "t1_it");
program!(cross_checks, "x_cross");
