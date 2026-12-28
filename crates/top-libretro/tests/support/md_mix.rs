// SPDX-License-Identifier: MPL-2.0
//! The same live edits and integrity report checks run in the core unit
//! suite and through the optional dynamically loaded host.

pub fn check(mut edit: impl FnMut(u64, &'static str, &str) -> String) {
    for (field, key, value, enhanced) in [
        (0, "md_mix_profile", "cdx", true),
        (1, "md_mix_profile", "custom", true),
        (2, "md_mix_profile", "model1_va3", false),
        (3, "md_dac", "off", true),
        (4, "md_dac", "on", false),
        (5, "md_board_filter", "off", true),
        (6, "md_board_filter", "on", false),
    ] {
        let text = edit(field, key, value);
        assert!(text.contains(&format!("option\t{key}\t{value}\n")));
        assert_eq!(
            text.contains("enhancement\tInformedPresentation\n"),
            enhanced
        );
        if value == "custom" {
            assert!(text.contains("option\tmd_psg_volume\t60\n"));
            assert!(text.contains("option\tmd_custom_board\tcdx\n"));
        }
    }
}
