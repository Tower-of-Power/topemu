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
fn reset_latches_all_end_groups_and_the_host_can_acknowledge_them_separately() {
    let mut block = CdBlock::new(Config);
    assert_eq!(block.peek(reg::HIRQ), Some(0x0BE1));
    assert_eq!(block.peek(reg::HIRQMASK), Some(0));
    assert!(!block.interrupt());
    block.write(reg::HIRQMASK, 0xFFFF);
    assert_eq!(block.peek(reg::HIRQMASK), Some(hirq::ALL));
    assert!(block.interrupt());
    block.write(reg::HIRQ, !hirq::CMOK);
    assert_eq!(block.peek(reg::HIRQ), Some(0x0BE0));
    assert!(block.interrupt());
    block.write(reg::HIRQMASK, hirq::ESEL);
    assert!(block.interrupt());
    block.write(reg::HIRQ, !hirq::ESEL);
    assert_eq!(block.peek(reg::HIRQ), Some(0x0BA0));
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
    assert_eq!(block.peek(reg::CR1), Some(0x27FF));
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

#[test]
fn hardware_info_samples_the_command_and_raises_only_cmok_at_the_deadline() {
    let mut cd = block(status::NO_DISC, FAD_OFFSET);
    cd.write(reg::HIRQMASK, hirq::CMOK);
    cd.write(reg::CR1, 0x0100);
    cd.write_lanes(reg::CR4, 0, 0xFF00);
    assert_eq!(cd.next_event(), report::PERIOD_IDLE);
    cd.write(reg::CR4, 0);
    assert_eq!(cd.next_event(), 84);
    cd.advance(83);
    assert_eq!(cd.next_event(), 1);
    assert_eq!(report(&cd), RESET_RESPONSE.map(Some));
    assert!(!cd.interrupt());
    // Changing the command words cannot replace the sampled query.
    cd.write(reg::CR1, 0);
    cd.write(reg::CR4, 0);
    cd.advance(1);
    assert!(cd.interrupt());
    assert_eq!(cd.peek(reg::HIRQ), Some(hirq::CMOK));
    assert_eq!(report(&cd), [0x0700, 2, 0, 0x0600].map(Some));
    assert!(!cd.state().command_waits);
    assert_eq!(cd.next_event(), report::PERIOD_IDLE - 84);
}

#[test]
fn a_status_reply_survives_coincident_and_later_reports_until_cr4() {
    let mut cd = block(status::PLAY, 200);
    cd.advance(cd.next_event() - 84);
    cd.write(reg::CR1, 0);
    cd.write(reg::CR4, 0);
    cd.advance(84 + report::PERIOD_DOUBLE);
    assert_eq!(cd.peek(reg::HIRQ), Some(hirq::CMOK | hirq::SCDQ));
    assert_eq!(report(&cd), [0x0300, 0x4101, 0x0100, 200].map(Some));
    cd.read(reg::CR4);
    cd.advance(cd.next_event());
    assert_eq!(cd.peek(reg::CR1), Some(0x2300));
}

#[test]
fn unimplemented_commands_have_no_phantom_completion() {
    let mut cd = block(status::NO_DISC, FAD_OFFSET);
    cd.write(reg::CR1, 0x1000);
    cd.write(reg::CR4, 0);
    cd.advance(report::PERIOD_IDLE);
    assert_eq!(cd.peek(reg::HIRQ), Some(hirq::SCDQ));
    assert!(cd.state().command_waits);
    assert_eq!(report(&cd), RESET_RESPONSE.map(Some));
    assert!(CdBlock::validate(cd.state(), &Config).is_ok());
}

#[test]
fn a_saved_query_keeps_its_remaining_time_and_sampled_words() {
    let mut cd = block(status::PAUSE, 150);
    cd.write(reg::CR1, 0x0100);
    cd.write(reg::CR4, 0);
    cd.advance(33);
    cd.write(reg::CR1, 0);
    let mut saved = CdBlockState::power_on();
    cd.save_scalars(&mut saved);
    assert!(CdBlock::validate(&saved, &Config).is_ok());
    let mut restored = CdBlock::new(Config);
    restored.load_scalars(&saved);
    assert_eq!(restored.next_event(), 51);
    restored.advance(51);
    cd.advance(51);
    assert_eq!(restored.state(), cd.state());
    assert_eq!(restored.peek(reg::CR4), Some(0x0600));
    saved.command_waits = false;
    assert_eq!(
        CdBlock::validate(&saved, &Config),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn invalid_reports_hide_the_retained_position_and_repeat_count() {
    for status in [status::NO_DISC, status::OPEN, status::ERROR] {
        let mut cd = block(status, 0x12345);
        cd.state.flags_repeat = 0x14;
        cd.advance(cd.next_event());
        assert_eq!(
            cd.state.response,
            [
                u16::from_be_bytes([status | status::PERIODIC, 0xFF]),
                0xFFFF,
                0xFFFF,
                0xFFFF
            ]
        );
        cd.state.status = status::PAUSE;
        assert_eq!(
            cd.state.standard_response(0),
            [0x0114, 0x4101, 0x0101, 0x2345]
        );
    }
}

#[test]
fn idle_abort_answers_before_efls_and_preserves_the_selector_and_pool() {
    let mut cd = block(status::NO_DISC, 150);
    cd.state.filters[1].mode = 4;
    cd.state.device_connection = 1;
    cd.state.block_partition[12] = 3;
    cd.state.block_fad[12] = 178;
    let before = cd.state;
    cd.write(reg::HIRQMASK, hirq::EFLS);
    cd.write(reg::CR1, 0x7500);
    cd.write(reg::CR4, 0);
    let mut bulk = cd.clone();
    cd.advance(83);
    assert_eq!(cd.state.hirq, 0);
    cd.advance(1);
    assert_eq!(cd.state.hirq, hirq::CMOK);
    assert_eq!(cd.state.response, [0x07FF, 0xFFFF, 0xFFFF, 0xFFFF]);
    assert_eq!(cd.next_event(), 60);
    cd.advance(59);
    assert!(!cd.interrupt());
    cd.advance(1);
    assert!(cd.interrupt());
    assert_eq!(cd.state.hirq, hirq::CMOK | hirq::EFLS);
    assert_eq!(cd.state.filters, before.filters);
    assert_eq!(cd.state.device_connection, before.device_connection);
    assert_eq!(cd.state.block_partition, before.block_partition);
    assert_eq!(cd.state.block_fad, before.block_fad);
    bulk.advance(144);
    assert_eq!(cd.state, bulk.state);
    cd.write(reg::HIRQ, !hirq::EFLS);
    cd.advance(60);
    assert!(!cd.interrupt());
}

#[test]
fn idle_transfer_end_waits_for_the_file_worker_across_saves() {
    let mut cd = block(status::NO_DISC, 150);
    cd.write(reg::CR1, 0x7500);
    cd.write(reg::CR4, 0);
    cd.advance(84);
    cd.read(reg::CR4);
    cd.write(reg::HIRQ, 0);
    cd.write(reg::CR1, 0x0600);
    cd.write(reg::CR4, 0);
    cd.write(reg::CR1, 0x6700);
    cd.advance(59);
    let mut saved = cd.state;
    assert_eq!(CdBlock::validate(&saved, &Config), Ok(()));
    let mut restored = CdBlock::new(Config);
    restored.load_scalars(&saved);
    assert_eq!(restored.next_event(), 1);
    restored.advance(1);
    assert_eq!(restored.state.hirq, hirq::EFLS);
    restored.advance(60 + 83);
    assert_eq!(restored.state.hirq, hirq::EFLS);
    restored.advance(1);
    cd.advance(145);
    assert_eq!(cd.state, restored.state);
    assert_eq!(cd.state.response, [0x07FF, 0xFFFF, 0, 0]);
    assert_eq!(cd.state.hirq, hirq::CMOK | hirq::EFLS);
    cd.read(reg::CR4);
    cd.write(reg::HIRQ, 0);
    cd.write(reg::CR4, 0);
    cd.advance(84);
    assert_eq!(cd.state.response, [0x0700, 0, 0, 0]);
    assert_eq!(cd.state.hirq, hirq::CMOK);
    saved.abort_clock = 121;
    assert_eq!(
        CdBlock::validate(&saved, &Config),
        Err(StateError::InvalidScalar)
    );
}

fn issue_selector(cd: &mut CdBlock, words: [u16; 4]) {
    cd.read(reg::CR4);
    cd.write(reg::HIRQ, !(hirq::ESEL | hirq::CMOK));
    for (address, value) in [reg::CR1, reg::CR2, reg::CR3, reg::CR4]
        .into_iter()
        .zip(words)
    {
        cd.write(address, value);
    }
    cd.advance(83);
    assert_eq!(cd.state.hirq & (hirq::CMOK | hirq::ESEL), 0);
    cd.advance(1);
    assert_ne!(cd.state.hirq & hirq::CMOK, 0);
}

#[test]
fn reset_one_partition_releases_only_its_blocks_and_rejects_an_invalid_number() {
    let mut cd = block(status::NO_DISC, 150);
    cd.state.block_partition[..3].copy_from_slice(&[23, 0, 23]);
    cd.state.block_fad[..3].copy_from_slice(&[199, 205, 206]);
    issue_selector(&mut cd, [0x4800, 0, 0x1700, 0]);
    assert_eq!(
        &cd.state.block_partition[..3],
        &[DISCONNECTED, 0, DISCONNECTED]
    );
    assert_eq!(&cd.state.block_fad[..3], &[0, 205, 0]);
    assert_eq!(cd.next_event(), 150);
    cd.advance(149);
    assert_eq!(cd.state.hirq, hirq::CMOK);
    cd.advance(1);
    assert_eq!(cd.state.hirq, hirq::CMOK | hirq::ESEL);
    issue_selector(&mut cd, [0x4800, 0, 0x1800, 0]);
    assert_eq!(cd.state.response, [0xFFFF; 4]);
    cd.advance(400);
    assert_eq!(cd.state.hirq, hirq::CMOK);
    assert_eq!(cd.state.free_blocks(), BLOCKS - 1);
}

#[test]
fn reset_groups_are_independent_and_applied_only_at_esel() {
    for flags in [4, 8, 16, 32, 64, 128, 0xFC] {
        let mut cd = block(status::NO_DISC, 150);
        cd.state.filters[2].mode = 3;
        cd.state.filters[2].fad_start = 300;
        cd.state.filters[2].true_connection = 5;
        cd.state.filters[2].false_connection = 1;
        cd.state.device_connection = 2;
        cd.state.block_partition[0] = 4;
        let before = cd.state;
        issue_selector(&mut cd, [0x4800 | flags, 0, 0xFFFF, 0]);
        assert_eq!(cd.state.response, [0x07FF, 0xFFFF, 0xFFFF, 0xFFFF]);
        let delay = if matches!(flags, 16 | 64) { 300 } else { 400 };
        assert_eq!(cd.next_event(), delay);
        cd.advance(delay - 1);
        assert_eq!(cd.state.filters, before.filters);
        assert_eq!(cd.state.device_connection, 2);
        assert_eq!(cd.state.block_partition[0], 4);
        assert_eq!(cd.state.hirq, hirq::CMOK);
        cd.advance(1);
        let filter = cd.state.filters[2];
        assert_eq!(cd.state.hirq, hirq::CMOK | hirq::ESEL);
        assert_eq!(cd.state.free_blocks() == BLOCKS, flags & 4 != 0);
        assert_eq!(filter.mode == 0 && filter.fad_start == 0, flags & 16 != 0);
        assert_eq!(cd.state.device_connection == DISCONNECTED, flags & 32 != 0);
        assert_eq!(filter.true_connection == 2, flags & 64 != 0);
        assert_eq!(
            filter.false_connection == DISCONNECTED,
            flags & (32 | 128) != 0
        );
    }
}

#[test]
fn selector_completion_survives_a_save_and_a_following_request() {
    let mut cd = CdBlock::new(Config);
    cd.write(reg::HIRQMASK, hirq::ESEL);
    issue_selector(&mut cd, [0x48FC, 0, 0, 0]);
    cd.write(reg::HIRQ, 0);
    cd.write(reg::CR1, 0x6002);
    cd.write(reg::CR2, 0x0300);
    cd.write(reg::CR4, 0);
    cd.advance(399);
    let mut saved = cd.state;
    assert!(!cd.interrupt());
    assert_eq!(CdBlock::validate(&saved, &Config), Ok(()));
    let mut restored = CdBlock::new(Config);
    restored.load_scalars(&saved);
    assert_eq!(restored.next_event(), 1);
    restored.advance(1);
    assert!(restored.interrupt());
    assert_eq!(restored.state.hirq, hirq::ESEL);
    assert_eq!(restored.next_event(), 84);
    restored.advance(84);
    cd.advance(85);
    assert_eq!(cd.state, restored.state);
    assert_eq!(cd.state.sector_lengths, [2, 3]);
    saved.abort_clock = 1;
    assert_eq!(
        CdBlock::validate(&saved, &Config),
        Err(StateError::InvalidScalar)
    );
    saved.abort_clock = 0;
    saved.selector_reset.remaining = 401;
    assert_eq!(
        CdBlock::validate(&saved, &Config),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn set_sector_length_preserves_each_direction_and_rejects_both_on_error() {
    let mut cd = block(status::PAUSE, 150);
    for (get, put, expected) in [(1, 2, [1, 2]), (0xFF, 0, [1, 0]), (3, 0xFF, [3, 0])] {
        issue_selector(&mut cd, [0x6000 | get, put << 8, 0, 0]);
        assert_eq!(cd.state.hirq, hirq::CMOK | hirq::ESEL);
        assert_eq!(cd.state.sector_lengths, expected);
    }
    for (get, put) in [(4, 1), (2, 0xFE)] {
        issue_selector(&mut cd, [0x6000 | get, put << 8, 0, 0]);
        assert_eq!(cd.state.hirq, hirq::CMOK);
        assert_eq!(cd.state.response[0] >> 8, 0xFF);
        assert_eq!(cd.state.sector_lengths, [3, 0]);
    }
    cd.state.sector_lengths[0] = 4;
    assert_eq!(
        CdBlock::validate(cd.state(), &Config),
        Err(StateError::InvalidScalar)
    );
}
