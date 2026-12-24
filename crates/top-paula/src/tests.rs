// SPDX-License-Identifier: MPL-2.0
//! Values are from the manual \[1] chapters 5 and 7.

use super::*;

/// Request bits with their level, from the interrupt priority figure.
const LEVELS: [(u16, u8); 14] = [
    (INT_TBE, 1),
    (INT_DSKBLK, 1),
    (INT_SOFT, 1),
    (INT_PORTS, 2),
    (INT_COPER, 3),
    (INT_VERTB, 3),
    (INT_BLIT, 3),
    (INT_AUD0, 4),
    (INT_AUD0 << 1, 4),
    (INT_AUD0 << 2, 4),
    (INT_AUD0 << 3, 4),
    (INT_RBF, 5),
    (INT_DSKSYN, 5),
    (INT_EXTER, 6),
];

#[test]
fn each_source_has_its_level() {
    let mut seen = 0;
    for (index, (bit, level)) in LEVELS.into_iter().enumerate() {
        assert_eq!(bit, 1 << index);
        assert_eq!(interrupt_level(INT_INTEN | bit, bit), level);
        assert_eq!(interrupt_level(bit, bit), 0, "master enable off");
        assert_eq!(interrupt_level(INT_INTEN, bit), 0, "source disabled");
        seen |= bit;
        // The highest pending level wins.
        assert_eq!(interrupt_level(0x7FFF, seen), level);
    }
    assert_eq!(seen, 0x3FFF);
}

#[test]
fn set_clear_changes_only_the_bits_written_as_ones() {
    let mut paula = PaulaState::reset();
    paula.write_intena(SET_CLR | INT_INTEN | INT_VERTB | INT_PORTS);
    paula.write_intena(INT_PORTS);
    assert_eq!(paula.intena, INT_INTEN | INT_VERTB);
    // The request register has no bit for the master enable.
    paula.write_intreq(SET_CLR | INT_INTEN | INT_VERTB);
    assert_eq!(paula.intreq, INT_VERTB);
    assert_eq!(paula.interrupt_level(), 3);
    paula.write_intreq(INT_VERTB);
    assert_eq!(paula.interrupt_level(), 0);
}

#[test]
fn volume_bit_six_means_full_volume() {
    let mut channel = AudioChannel::idle();
    for (written, effective) in [(0, 0), (1, 1), (0x3F, 63), (0x40, 64), (0x7F, 64)] {
        channel.volume = written;
        assert_eq!(channel.effective_volume(), effective);
    }
}

#[test]
fn audio_state_codes_round_trip() {
    for code in 0..8 {
        if let Some(phase) = AudioPhase::from_code(code) {
            assert_eq!(phase.code(), code);
        } else {
            assert!(matches!(code, 4 | 6 | 7));
        }
    }
}
