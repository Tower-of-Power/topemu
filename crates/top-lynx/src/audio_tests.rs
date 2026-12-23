// SPDX-License-Identifier: MPL-2.0
use super::{LynxMixer, MIXER_REV, boundary, expected_phase_rem};

#[test]
fn lynx_audio_exact_rational_48khz_long_run() {
    assert_eq!(MIXER_REV, 1);

    for n in [0u64, 1, 2, 3, 4, 1_199, 1_200, 47_999, 48_000, 48_001] {
        assert_eq!(boundary(n), top_audio::grid_tick(n, 16_000_000));
    }
    assert_eq!(boundary(0), 0);
    assert_eq!(boundary(1), 333);
    assert_eq!(boundary(2), 666);
    assert_eq!(boundary(3), 1_000);
    assert_eq!(boundary(4), 1_333);
    assert_eq!(boundary(48_000), 16_000_000);

    let weights = [[15, 0, 0, 0], [15, 0, 0, 0]];
    let stems = [10i8, 0, 0, 0];
    let mut mixer = LynxMixer::power_on(weights);
    mixer.set_state(stems, weights);
    let mut next_edge = mixer.next_edge();
    let mut prev_edge = 0u64;
    let mut emitted = 0u64;

    for i in 0u64..48_000 {
        let edge = next_edge;
        let width = edge - prev_edge;
        let expected_width = if i % 3 == 2 { 334 } else { 333 };
        assert_eq!(width, expected_width);
        if i == 47_999 {
            assert_eq!(edge, 16_000_000);
            assert_eq!(mixer.phase_rem(), 0);
        }
        let frame = mixer
            .close_due(edge, &mut next_edge, true)
            .expect("exact sample closure at B(i + 1)");
        assert_eq!(frame, [600, 600]);
        prev_edge = edge;
        emitted += 1;
    }
    assert_eq!(emitted, 48_000);
    assert_eq!(prev_edge, 16_000_000);
    assert_eq!(mixer.index(), 48_000);
    assert_eq!(mixer.at(), 16_000_000);
    assert_eq!(mixer.phase_rem(), expected_phase_rem(48_000));
    assert_eq!(mixer.partial_area(), [0, 0]);
    assert!(mixer.valid(stems, weights));
}
