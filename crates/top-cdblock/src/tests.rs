// SPDX-License-Identifier: MPL-2.0
//! Contracts of the register model. The CD block has no public register
//! manual, so these tests pin what this crate states, not a document
//! (unknowns U-4860 and U-4861). The report periods are those of the
//! technical bulletin, reference 5 of the crate header.

use super::*;

#[test]
fn reset_shows_the_block_signature() {
    let block = CdBlock::new(Config);
    let words = [reg::CR1, reg::CR2, reg::CR3, reg::CR4].map(|offset| block.peek(offset));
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
    assert_eq!(block.peek(reg::HIRQ), Some(hirq::CMOK));
    assert!(!block.interrupt());
    block.write(reg::HIRQMASK, 0xFFFF);
    assert_eq!(block.peek(reg::HIRQMASK), Some(hirq::ALL));
    assert!(block.interrupt());
    block.write(reg::HIRQ, !hirq::CMOK);
    assert_eq!(block.peek(reg::HIRQ), Some(0));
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

/// A block whose reset answer was read, in `state` at `fad`.
fn block(state: u8, fad: u32) -> CdBlock {
    let mut block = CdBlock::new(Config);
    block.state.status = state;
    block.state.fad = fad;
    block.state.control_adr = 0x41;
    block.state.track = 1;
    block.state.index = 1;
    block.write(reg::HIRQ, 0);
    assert_eq!(block.read(reg::CR4), Some(RESET_RESPONSE[3]));
    block
}

fn report(block: &CdBlock) -> [Option<u16>; 4] {
    [reg::CR1, reg::CR2, reg::CR3, reg::CR4].map(|offset| block.peek(offset))
}

#[test]
fn the_report_period_follows_the_drive_state() {
    let milliseconds = |state, double_speed| {
        let state = CdBlockState {
            status: state,
            double_speed,
            ..CdBlockState::power_on()
        };
        state.report_period() / (report::CLOCK_HZ / 10_000)
    };
    // In tenths of a millisecond, rounded down.
    assert_eq!(milliseconds(status::PLAY, false), 133);
    assert_eq!(milliseconds(status::PLAY, true), 66);
    for state in [status::PAUSE, status::SEEK, status::SCAN, status::STANDBY] {
        assert!((150..167).contains(&milliseconds(state, true)));
    }
}

#[test]
fn a_periodic_report_shows_the_position_and_raises_scdq() {
    let mut block = block(status::PAUSE, 0x1_0096);
    let period = block.next_report();
    assert!(!block.advance_report(period - 1));
    assert_eq!(block.peek(reg::HIRQ), Some(0));
    assert_eq!(report(&block), RESET_RESPONSE.map(Some));
    assert!(block.advance_report(1));
    assert_eq!(block.peek(reg::HIRQ), Some(hirq::SCDQ));
    assert_eq!(report(&block), [0x2100, 0x4101, 0x0101, 0x0096].map(Some));
    // It goes on without a read.
    block.state.fad += 1;
    assert!(block.advance_report(block.next_report()));
    assert_eq!(block.peek(reg::CR4), Some(0x0097));
}

#[test]
fn the_reset_words_stay_until_they_are_read() {
    let mut block = CdBlock::new(Config);
    assert!(block.advance_report(1_000_000));
    assert_eq!(report(&block), RESET_RESPONSE.map(Some));
    // Only CR4 counts.
    block.read(reg::CR1);
    block.advance_report(1_000_000);
    assert_eq!(report(&block), RESET_RESPONSE.map(Some));
    block.read(reg::CR4);
    block.advance_report(1_000_000);
    assert_eq!(block.peek(reg::CR1), Some(0x2700));
}

#[test]
fn a_command_during_the_periodic_report_keeps_its_answer() {
    let mut block = block(status::PLAY, 200);
    block.advance_report(block.next_report());
    assert_eq!(block.peek(reg::CR1), Some(0x2300));
    block.write(reg::HIRQ, 0);
    block.write(reg::CR1, 0);
    assert_eq!(
        block.write(reg::CR4, 0),
        Effect::Command(Some(Command::GetStatus))
    );
    // No report comes between the command and its answer.
    block.state.fad = 201;
    block.advance_report(block.next_report());
    assert_eq!(block.peek(reg::CR4), Some(200));
    assert_eq!(block.peek(reg::HIRQ), Some(hirq::SCDQ));
    block.answer_status();
    let answer = [0x0300, 0x4101, 0x0100, 201].map(Some);
    assert_eq!(report(&block), answer);
    assert_eq!(block.peek(reg::HIRQ), Some(hirq::SCDQ | hirq::CMOK));
    // Nor before the answer is read.
    block.state.fad = 202;
    block.advance_report(block.next_report());
    assert_eq!(report(&block), answer);
    assert_eq!(block.read(reg::CR4), Some(201));
    block.advance_report(block.next_report());
    assert_eq!(block.peek(reg::CR1), Some(0x2300));
    assert_eq!(block.peek(reg::CR4), Some(202));
}

#[test]
fn a_refused_command_has_the_reject_status() {
    let mut block = block(status::PAUSE, 150);
    block.write(reg::CR1, 0xFF00);
    assert_eq!(block.write(reg::CR4, 0), Effect::Command(None));
    block.reject();
    assert_eq!(block.peek(reg::CR1), Some(0xFF00));
    assert_eq!(block.peek(reg::HIRQ), Some(hirq::CMOK));
}

#[test]
fn the_mask_opens_the_line_for_each_factor() {
    for bit in 0..14 {
        let factor = 1 << bit;
        let mut block = block(status::PAUSE, 150);
        block.raise(factor);
        assert!(!block.interrupt());
        block.write(reg::HIRQMASK, !factor);
        assert!(!block.interrupt());
        block.write(reg::HIRQMASK, factor);
        assert!(block.interrupt());
        // The mask does not touch the factor; writing 1 keeps it.
        block.write(reg::HIRQMASK, 0);
        block.write(reg::HIRQ, factor);
        assert_eq!(block.peek(reg::HIRQ), Some(factor));
    }
    let mut block = CdBlock::new(Config);
    block.raise(0xFFFF);
    assert_eq!(block.peek(reg::HIRQ), Some(hirq::ALL));
}

#[test]
fn a_byte_write_changes_its_half_and_runs_nothing() {
    let mut block = block(status::PAUSE, 150);
    block.write(reg::CR4, 0x1234);
    block.answer_status();
    let effect = block.write_lanes(reg::CR4, 0xAB00, 0xFF00);
    assert_eq!(effect, Effect::None);
    assert_eq!(block.state().command[3], 0xAB34);
    assert!(!block.state().command_waits);
    block.raise(hirq::SCDQ);
    block.write_lanes(reg::HIRQ, 0, 0x00FF);
    assert_eq!(block.peek(reg::HIRQ), Some(hirq::SCDQ));
}
