// SPDX-License-Identifier: MPL-2.0
//! GTIA and POKEY inspectors, debug render and presentation mix.

use super::*;
use top_host_api::{GtiaRenderOptions, PokeyMix};

const RENDER: GtiaRenderOptions = GtiaRenderOptions {
    enabled: true,
    ..GtiaRenderOptions::OFF
};
const MUTE: PokeyMix = PokeyMix {
    muted: [true; 4],
    solo: [false; 4],
};

#[test]
fn render_and_mute_leave_the_emulation_and_its_evidence_alone() {
    let mut plain = fixture();
    let mut observed = fixture();
    observed.set_gtia_render(RENDER).unwrap();
    observed.set_pokey_mix(MUTE).unwrap();
    for _ in 0..3 {
        let (hash, digests, pcm, info) = field(&mut plain);
        let (seen_hash, seen_digests, seen_pcm, seen_info) = field(&mut observed);
        assert_eq!((seen_hash, seen_digests, seen_info), (hash, digests, info));
        assert_eq!(seen_pcm.0.len(), pcm.0.len());
    }
}

#[test]
fn the_views_read_what_the_program_wrote() {
    let mut session = fixture();
    session.set_gtia_render(RENDER).unwrap();
    field(&mut session);
    assert_eq!(session.gtia_view().unwrap().colours[8].value, 0x28);

    let frame = session.gtia_render_frame().unwrap();
    assert_eq!((frame.width, frame.height), (188, 240));
    session
        .set_gtia_render(GtiaRenderOptions {
            raw: true,
            ..RENDER
        })
        .unwrap();
    let frame = session.gtia_render_frame().unwrap();
    assert_eq!((frame.width, frame.height), (228, 262));
    assert_eq!(frame.pixels.len(), 228 * 262);

    let pokey = session.pokey_view().unwrap();
    assert_eq!(pokey.clock_hz, 1_789_772);
    assert_eq!(pokey.mix, PokeyMix::default());
}

#[test]
fn turning_the_tools_off_returns_to_play() {
    let mut session = fixture();
    session.set_gtia_render(RENDER).unwrap();
    session.set_pokey_mix(MUTE).unwrap();
    assert_eq!(session.pokey_view().unwrap().mix, MUTE);
    session.set_gtia_render(GtiaRenderOptions::OFF).unwrap();
    session.set_pokey_mix(PokeyMix::default()).unwrap();
    assert!(session.staging.inspect.is_none());
    assert_eq!(
        session.gtia_render_frame(),
        Err(top_host_api::DebugError::Unavailable)
    );
}
