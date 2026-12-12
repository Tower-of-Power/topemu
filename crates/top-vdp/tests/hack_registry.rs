// SPDX-License-Identifier: MPL-2.0
//! The VDP profile defaults must match the boolean `default` of each
//! `top-vdp` entry in docs/hacks/REGISTRY.toml (prior discussion).

use top_vdp::{HackId, RenderError, VideoHacks};

const REGISTRY: &str = include_str!("../../../docs/hacks/REGISTRY.toml");

const IDS: [HackId; 13] = [
    HackId::H32Phase,
    HackId::NtscV30,
    HackId::FirstBlankSchedule,
    HackId::DisplayTransition,
    HackId::LineZeroPrefetch,
    HackId::OddSatWrite,
    HackId::H32SpriteMask,
    HackId::WindowSliver,
    HackId::DebugForcing,
    HackId::DebugUnresolved,
    HackId::PbcMode4SlotPhase,
    HackId::NativeMode4Timing,
    HackId::TiVdpAccessPhase,
];

/// (registry id, default) for every `top-vdp` entry.
fn registry() -> Vec<(String, bool)> {
    REGISTRY
        .split("[[hacks]]")
        .skip(1)
        .filter_map(|entry| {
            let field = |key: &str| {
                entry.lines().find_map(|line| {
                    let (k, v) = line.split_once('=')?;
                    (k.trim() == key).then(|| v.split('#').next().unwrap().trim().trim_matches('"'))
                })
            };
            (field("component")? == "top-vdp").then(|| {
                let default = match field("default") {
                    Some("true") => true,
                    Some("false") => false,
                    other => panic!("{entry}: default {other:?}"),
                };
                (field("id").unwrap().to_owned(), default)
            })
        })
        .collect()
}

#[test]
fn video_defaults_match_the_registry() {
    let entries = registry();
    assert_eq!(entries.len(), IDS.len(), "one HackId per top-vdp entry");
    for id in IDS {
        let name = format!("HACK-{:04}", id as u16);
        let default = entries
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("{name} is not registered"))
            .1;
        let defaults = match id {
            HackId::PbcMode4SlotPhase => {
                assert!(!VideoHacks::DEFAULT.used(id));
                VideoHacks::PBC_DEFAULT
            }
            HackId::TiVdpAccessPhase => {
                assert!(!VideoHacks::DEFAULT.used(id));
                assert!(!VideoHacks::PBC_DEFAULT.used(id));
                VideoHacks::TI_DEFAULT
            }
            _ => VideoHacks::DEFAULT,
        };
        assert_eq!(defaults.used(id), default, "{name}");
        assert_eq!(VideoHacks::default(), VideoHacks::DEFAULT);
    }
}

/// Strict-mode diagnostics name registry IDs, not bit positions.
#[test]
fn disabled_hypotheses_are_reported_by_registry_id() {
    let missing = VideoHacks::STRICT
        .with(HackId::H32Phase, true)
        .with(HackId::DisplayTransition, true)
        .with(HackId::DebugForcing, true);
    assert_eq!(
        format!("{:?}", RenderError::DisabledHacks(missing)),
        "DisabledHacks({HACK-0001, HACK-0004, HACK-0009})"
    );
}
