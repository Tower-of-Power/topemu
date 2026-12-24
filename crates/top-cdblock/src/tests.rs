// SPDX-License-Identifier: MPL-2.0
//! Contracts of the register model. The CD block has no public register
//! manual, so these tests pin what this crate states, not a document
//! (unknowns U-4860 and U-4861).

use super::*;

#[test]
fn reset_shows_the_block_signature() {
    let block = CdBlock::new(Config);
    let words = [reg::CR1, reg::CR2, reg::CR3, reg::CR4].map(|offset| block.read(offset));
    let mut bytes = [0; 8];
    for (pair, word) in bytes.chunks_exact_mut(2).zip(words) {
        pair.copy_from_slice(&word.unwrap_or_default().to_be_bytes());
    }
    assert_eq!(&bytes, b"\0CDBLOCK");
}

#[test]
fn the_fourth_command_word_runs_the_command() {
    let mut block = CdBlock::new(Config);
    assert_eq!(block.write(reg::CR1, 0x0400), Effect::None);
    assert_eq!(block.write(reg::CR2, 1), Effect::None);
    assert_eq!(block.write(reg::CR3, 2), Effect::None);
    assert_eq!(
        block.write(reg::CR4, 3),
        Effect::Command(Some(Command::InitializeSystem))
    );
    assert_eq!(block.state().command, [0x0400, 1, 2, 3]);
    assert_eq!(block.state().response, RESET_RESPONSE);
    block.write(reg::CR1, 0xFF00);
    assert_eq!(block.write(reg::CR4, 0), Effect::Command(None));
}

#[test]
fn command_codes_are_unique_and_in_order() {
    assert!(
        Command::ALL
            .windows(2)
            .all(|pair| (pair[0] as u8) < pair[1] as u8)
    );
    for command in Command::ALL {
        assert_eq!(Command::from_code(command as u8), Some(command));
    }
}

#[test]
fn writing_zero_clears_an_interrupt_factor() {
    let mut block = CdBlock::new(Config);
    assert_eq!(block.read(reg::HIRQ), Some(hirq::CMOK));
    assert!(!block.interrupt());
    block.write(reg::HIRQMASK, 0xFFFF);
    assert_eq!(block.read(reg::HIRQMASK), Some(hirq::ALL));
    assert!(block.interrupt());
    block.write(reg::HIRQ, !hirq::CMOK);
    assert_eq!(block.read(reg::HIRQ), Some(0));
    assert!(!block.interrupt());
}

#[test]
fn a_standard_response_packs_status_and_position() {
    let mut state = CdBlockState::power_on();
    state.status = status::PLAY;
    state.flags_repeat = 0x12;
    state.control_adr = 0x41;
    state.track = 2;
    state.index = 1;
    state.fad = 0x0001_2345;
    assert_eq!(
        state.standard_response(status::PERIODIC),
        [0x2312, 0x4102, 0x0101, 0x2345]
    );
}

#[test]
fn every_filter_starts_connected_to_its_own_partition() {
    let state = CdBlockState::power_on();
    for (number, filter) in (0..).zip(&state.filters) {
        assert_eq!(*filter, Filter::reset(number));
    }
    assert_eq!(state.free_blocks(), BLOCKS);
}

#[test]
fn state_survives_a_save_and_rejects_a_missing_filter() {
    let mut block = CdBlock::new(Config);
    block.write(reg::HIRQMASK, 0x55);
    let mut saved = CdBlockState::power_on();
    block.save_scalars(&mut saved);
    assert!(CdBlock::validate(&saved, block.config()).is_ok());
    let mut other = CdBlock::new(Config);
    other.load_scalars(&saved);
    assert_eq!(other.state(), block.state());
    saved.device_connection = 24;
    assert!(CdBlock::validate(&saved, block.config()).is_err());
}
