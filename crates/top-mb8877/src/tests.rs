// SPDX-License-Identifier: MPL-2.0

use super::*;

fn controller(track: u8, data: u8) -> Mb8877 {
    let mut chip = Mb8877::new();
    chip.write(Register::Track, track);
    chip.write(Register::Data, data);
    chip
}

fn command(chip: &mut Mb8877, byte: u8) {
    chip.write(Register::StatusCommand, byte);
}

#[test]
fn register_selects_and_access() {
    let mut chip = controller(3, 5);
    chip.write(Register::Sector, 10);
    for (select, value) in [0x80, 3, 10, 5].into_iter().enumerate() {
        let reg = Register::from_select(0xfc | u8::try_from(select).unwrap());
        assert_eq!(chip.read(reg), value);
    }
    command(&mut chip, 0x10);
    command(&mut chip, 0x80);
    chip.write(Register::Track, 6);
    chip.write(Register::Sector, 11);
    chip.write(Register::Data, 12);
    assert_eq!(chip.read(Register::StatusCommand), 0x81);
    assert_eq!(chip.read(Register::Track), 3);
    assert_eq!(chip.read(Register::Sector), 10);
    assert_eq!(chip.read(Register::Data), 12);
    assert_eq!(chip.clock(54_024).unwrap().count, 9);
    assert_eq!(chip.read(Register::Track), 12);
    assert!(chip.intrq());
    assert_eq!(chip.read(Register::StatusCommand), 0x80);
    assert!(!chip.intrq());
}

#[test]
fn normal_step_periods_at_both_clocks() {
    for (rate, milliseconds) in (0..4).zip([3, 6, 10, 15]) {
        let mut chip = controller(0, 3);
        command(&mut chip, 0x10 | rate);
        assert!(chip.clock(23).is_none());
        let first = chip.clock(1).unwrap();
        assert_eq!(first.direction, Direction::In);
        assert_eq!(first.count, 1);
        assert_eq!(first.first_clock, 1);
        let period = chip.next_event().unwrap();
        assert_eq!(period, first.period);
        assert_eq!(period / 2_000, milliseconds);
        assert_eq!(period / 1_000, milliseconds * 2);
        assert_eq!(period, milliseconds * 2_000);
        assert!(chip.clock(period - 1).is_none());
        assert_eq!(chip.clock(1).unwrap().count, 1);
        assert_eq!(chip.clock(period).unwrap().count, 1);
        assert!(!chip.intrq());
        assert!(chip.clock(period).is_none());
        assert!(chip.intrq());
        assert_eq!(chip.next_event(), None);
    }
}

// Project research, docs/research/marty/README.md §9.2, single-source (FMT).
#[test]
fn restore_costs_one_thousand_clocks_more_than_seek() {
    let mut seek = controller(3, 0);
    let mut restore = seek;
    command(&mut seek, 0x10);
    command(&mut restore, 0x00);
    assert_eq!(seek.clock(12_024).unwrap().count, 3);
    assert_eq!(restore.clock(13_024).unwrap().count, 3);
    let home = DriveInputs {
        track_zero: true,
        ..DriveInputs::default()
    };
    seek.set_inputs(home);
    restore.set_inputs(home);
    seek.clock(5_999);
    restore.clock(5_999);
    assert!(!seek.intrq());
    assert!(!restore.intrq());
    seek.clock(1);
    restore.clock(1);
    assert!(seek.intrq());
    assert!(restore.intrq());
    assert_eq!(restore.read(Register::Track), 0);

    command(&mut seek, 0x10);
    command(&mut restore, 0x00);
    assert!(seek.clock(24).is_none());
    assert!(restore.clock(1_023).is_none());
    assert!(!restore.intrq());
    assert!(restore.clock(1).is_none());
    assert!(restore.intrq());
}

#[test]
fn restore_stops_after_255_steps_without_track_zero() {
    for (opcode, status) in [(0x00, 0x80), (0x04, 0x90)] {
        let mut chip = controller(3, 7);
        command(&mut chip, opcode);
        assert_eq!(chip.read(Register::Track), 0xff);
        assert_eq!(chip.read(Register::Data), 0);
        let steps = chip.clock(1_024 + 255 * 6_000 - 1).unwrap();
        assert_eq!(steps.count, 255);
        assert_eq!(steps.direction, Direction::Out);
        assert_eq!(chip.status(), 0x81);
        assert!(chip.clock(1).is_none());
        assert_eq!(chip.read(Register::Track), 0);
        assert_eq!(chip.status(), status);
        assert!(chip.intrq());
        assert!(chip.valid());
    }
}

#[test]
fn single_steps_use_direction_update_and_track_zero() {
    let mut chip = controller(5, 0);
    for (opcode, direction, track) in [
        (0x40, Direction::In, 5),
        (0x30, Direction::In, 6),
        (0x60, Direction::Out, 6),
        (0x30, Direction::Out, 5),
        (0x50, Direction::In, 6),
        (0x70, Direction::Out, 5),
    ] {
        command(&mut chip, opcode);
        assert_eq!(chip.direction(), direction);
        let steps = chip.clock(6_024).unwrap();
        assert_eq!(steps.count, 1);
        assert_eq!(steps.direction, direction);
        assert_eq!(chip.read(Register::Track), track);
    }
    chip.set_inputs(DriveInputs {
        track_zero: true,
        ..DriveInputs::default()
    });
    command(&mut chip, 0x70);
    assert!(chip.clock(6_024).is_none());
    assert_eq!(chip.read(Register::Track), 0);
}

#[test]
fn verify_loads_the_head_and_waits_for_settle_and_hlt() {
    let mut chip = controller(1, 1);
    command(&mut chip, 0x14);
    assert!(!chip.head_load());
    chip.clock(24);
    assert!(chip.head_load());
    chip.clock(29_999);
    assert!(!chip.verifying());
    chip.clock(1);
    assert_eq!(chip.next_event(), None);
    assert!(!chip.verifying());
    chip.set_inputs(DriveInputs {
        head_engaged: true,
        ..DriveInputs::default()
    });
    assert!(chip.verifying());
    assert_eq!(chip.status(), 0xa1);
    verify_id(&mut chip, 2, true);
    assert!(chip.verifying());
    verify_id(&mut chip, 1, false);
    assert_eq!(chip.status(), 0xa9);
    verify_id(&mut chip, 1, true);
    assert_eq!(chip.status(), 0xa0);
    assert!(chip.intrq());
    command(&mut chip, 0x10);
    assert!(!chip.head_load());
}

#[test]
fn verify_times_out_on_fifth_new_index_edge() {
    let mut chip = controller(1, 1);
    let mut inputs = DriveInputs {
        index: true,
        ready: true,
        head_engaged: true,
        ..DriveInputs::default()
    };
    chip.set_inputs(inputs);
    command(&mut chip, 0x1c);
    assert!(chip.head_load());
    chip.clock(30_024);
    assert!(chip.verifying());
    verify_id(&mut chip, 1, false);
    for edge in 1..=5 {
        chip.set_inputs(inputs);
        assert!(!chip.intrq());
        inputs.index = false;
        chip.set_inputs(inputs);
        inputs.index = true;
        chip.set_inputs(inputs);
        assert_eq!(chip.intrq(), edge == 5);
    }
    assert_eq!(chip.status(), 0x3a);
    assert!(!chip.verifying());
}

#[test]
fn force_interrupt_zero_aborts_silently() {
    let mut chip = controller(2, 4);
    command(&mut chip, 0x10);
    command(&mut chip, 0xd0);
    assert_eq!(chip.status(), 0x80);
    assert!(!chip.intrq());
    assert!(chip.clock(u32::MAX).is_none());
}

#[test]
fn force_interrupt_immediate_stays_asserted_until_d0() {
    let mut chip = Mb8877::new();
    command(&mut chip, 0xd8);
    assert!(chip.intrq());
    chip.read(Register::StatusCommand);
    assert!(chip.intrq());
    command(&mut chip, 0x10);
    assert!(chip.intrq());
    command(&mut chip, 0xd0);
    assert!(!chip.intrq());
}

#[test]
fn force_interrupt_edge_conditions_and_acknowledgement() {
    let idle = DriveInputs::default();
    let ready = DriveInputs {
        ready: true,
        ..idle
    };
    let index = DriveInputs {
        index: true,
        ..idle
    };
    for (opcode, before, wrong, after) in [
        (0xd1, idle, index, ready),
        (
            0xd2,
            ready,
            DriveInputs {
                index: true,
                ..ready
            },
            idle,
        ),
        (0xd4, idle, ready, index),
    ] {
        let mut chip = Mb8877::new();
        chip.set_inputs(before);
        command(&mut chip, opcode);
        chip.set_inputs(wrong);
        assert!(!chip.intrq());
        for _ in 0..2 {
            chip.set_inputs(after);
            assert!(chip.intrq());
            chip.read(Register::StatusCommand);
            assert!(!chip.intrq());
            chip.set_inputs(after);
            assert!(!chip.intrq());
            chip.set_inputs(before);
            assert!(!chip.intrq());
        }
    }

    let mut chip = Mb8877::new();
    command(&mut chip, 0xd7);
    for inputs in [ready, idle, index] {
        chip.set_inputs(inputs);
        assert!(chip.intrq());
        chip.read(Register::StatusCommand);
    }
    command(&mut chip, 0xd0);
    chip.set_inputs(ready);
    assert!(!chip.intrq());
}

#[test]
fn transfer_status_uses_drq_instead_of_drive_status() {
    let mut chip = Mb8877::new();
    chip.set_inputs(DriveInputs {
        ready: true,
        index: true,
        track_zero: true,
        write_protect: true,
        head_engaged: true,
        ..DriveInputs::default()
    });
    command(&mut chip, 0x18);
    chip.clock(24);
    assert_eq!(chip.status(), 0x66);
    command(&mut chip, 0x80);
    assert_eq!(chip.status(), 0x01);
    command(&mut chip, 0xd0);
    assert_eq!(chip.status(), 0x00);
    command(&mut chip, 0xd0);
    assert_eq!(chip.status(), 0x66);
}

#[test]
fn arbitrary_clock_splits_preserve_state_and_step_edges() {
    let mut array = [0; 255];
    for opcode in [0x00, 0x10, 0x30, 0x56, 0x1f] {
        let mut whole = controller(0, 15);
        command(&mut whole, opcode);
        let original = whole;
        let elapsed = 2_000_000;
        let batch = whole.clock(elapsed);
        for stride in [1, 23, 24, 5_999, 6_000, 6_001, 33_257, elapsed] {
            let mut split = original;
            let mut base = 0;
            let mut count = 0;
            while base < elapsed {
                let elapsed_now = stride.min(elapsed - base);
                if let Some(steps) = split.clock(elapsed_now) {
                    for i in 0..u32::from(steps.count) {
                        array[count] = base + steps.first_clock + i * steps.period;
                        count += 1;
                    }
                    assert_eq!(Some(steps.direction), batch.map(|b| b.direction));
                }
                base += elapsed_now;
            }
            assert_eq!(split, whole);
            assert_eq!(count, batch.map_or(0, |b| usize::from(b.count)));
            if let Some(steps) = batch {
                for (i, &clock) in (0_u32..).zip(&array[..count]) {
                    assert_eq!(clock, steps.first_clock + i * steps.period);
                }
            }
        }
    }
}

#[test]
fn data_write_can_reverse_a_seek_after_a_step() {
    let mut chip = controller(3, 5);
    command(&mut chip, 0x10);
    assert_eq!(chip.clock(24).unwrap().direction, Direction::In);
    assert_eq!(chip.read(Register::Track), 4);
    chip.write(Register::Data, 2);
    assert!(chip.clock(6_000).is_none());
    assert_eq!(chip.direction(), Direction::Out);
    let steps = chip.clock(12_024).unwrap();
    assert_eq!(steps.direction, Direction::Out);
    assert_eq!(steps.count, 2);
    assert_eq!(steps.first_clock, 24);
    assert_eq!(chip.read(Register::Track), 2);
    assert!(chip.intrq());
}

#[test]
fn a_new_command_disarms_each_force_edge_source() {
    let idle = DriveInputs::default();
    let ready = DriveInputs {
        ready: true,
        ..idle
    };
    let index = DriveInputs {
        index: true,
        ..idle
    };
    for (opcode, before, after) in [
        (0xd1, idle, ready),
        (0xd2, ready, idle),
        (0xd4, idle, index),
    ] {
        let mut chip = controller(2, 4);
        chip.set_inputs(before);
        command(&mut chip, opcode);
        command(&mut chip, 0x10);
        chip.set_inputs(after);
        assert!(!chip.intrq());
        assert_eq!(chip.status() & 1, 1);
    }
}

#[test]
fn conditional_and_immediate_force_interrupts_abort_busy_seek() {
    let idle = DriveInputs::default();
    let ready = DriveInputs {
        ready: true,
        ..idle
    };
    let index = DriveInputs {
        index: true,
        ..idle
    };
    for (opcode, before, after) in [
        (0xd1, idle, ready),
        (0xd2, ready, idle),
        (0xd4, idle, index),
        (0xd8, idle, idle),
    ] {
        let mut chip = controller(2, 4);
        chip.set_inputs(before);
        command(&mut chip, 0x10);
        command(&mut chip, opcode);
        assert_eq!(chip.status() & 1, 0);
        assert_eq!(chip.next_event(), None);
        assert_eq!(chip.intrq(), opcode == 0xd8);
        chip.set_inputs(after);
        assert!(chip.intrq());
        assert!(chip.clock(u32::MAX).is_none());
        assert_eq!(chip.read(Register::Track), 2);
        assert!(chip.valid());
    }
}

#[test]
fn transfers_reject_not_ready_without_rnf_or_write_protect() {
    let mut chip = Mb8877::new();
    chip.set_inputs(DriveInputs {
        write_protect: true,
        ..DriveInputs::default()
    });
    for opcode in [0x80, 0xa0, 0xc0, 0xe0, 0xf0] {
        command(&mut chip, opcode);
        assert_eq!(chip.status(), 0x80);
        assert!(chip.intrq());
        assert!(!chip.drq());
        assert!(!chip.head_load());
        assert_eq!(chip.next_event(), None);
        assert!(chip.valid());
    }
}

#[test]
fn validation_rejects_impossible_controller_states() {
    let idle = Mb8877::new();
    let mut restoring = idle;
    command(&mut restoring, 0x00);
    let mut verifying = controller(0, 0);
    verifying.set_inputs(DriveInputs {
        head_engaged: true,
        ..DriveInputs::default()
    });
    command(&mut verifying, 0x14);
    verifying.clock(30_024);
    assert!(idle.valid());
    assert!(restoring.valid());
    assert!(verifying.valid());

    for invalid in [
        Mb8877 {
            remaining: 1,
            ..idle
        },
        Mb8877 {
            remaining: 0,
            ..restoring
        },
        Mb8877 {
            remaining: 1_025,
            ..restoring
        },
        Mb8877 {
            restore_steps: 1,
            ..restoring
        },
        Mb8877 {
            phase: Phase::FinishStep,
            ..restoring
        },
        Mb8877 {
            command: 0x80,
            ..restoring
        },
        Mb8877 {
            force: 0x80,
            ..idle
        },
        Mb8877 {
            force: FORCE_INDEX,
            ..idle
        },
        Mb8877 {
            result: PROTECTED,
            ..idle
        },
        Mb8877 {
            media: {
                let mut media = verifying.media;
                media.indices = 5;
                media
            },
            ..verifying
        },
        Mb8877 {
            media: {
                let mut media = verifying.media;
                media.indices = 255;
                media
            },
            ..verifying
        },
        Mb8877 {
            command: 0x10,
            ..verifying
        },
    ] {
        assert!(!invalid.valid(), "{invalid:?}");
    }
    verifying.media.indices = 255;
    verifying.set_inputs(DriveInputs {
        index: true,
        ..verifying.inputs
    });
    assert!(verifying.intrq());
    assert!(verifying.valid());
}

#[test]
fn state_round_trip_preserves_pending_work_and_outputs() {
    let mut original = controller(9, 3);
    command(&mut original, 0xd8);
    command(&mut original, 0x00);
    original.clock(1_050);
    let mut restored = round_trip(&original);
    assert_eq!(restored, original);
    assert!(restored.intrq());
    assert_eq!(restored.clock(60_000), original.clock(60_000));
    assert_eq!(restored, original);
}

fn round_trip(state: &Mb8877) -> Mb8877 {
    use top_state::{Pod, Put};

    struct StateBytes([u8; Mb8877::WIRE_LEN], usize);
    impl Put for StateBytes {
        fn put(&mut self, bytes: &[u8]) {
            let end = self.1 + bytes.len();
            self.0[self.1..end].copy_from_slice(bytes);
            self.1 = end;
        }
    }

    let mut encoded = StateBytes([0; Mb8877::WIRE_LEN], 0);
    state.put(&mut encoded);
    let mut bytes = encoded.0.as_slice();
    let mut restored = Mb8877::new();
    restored.get(&mut bytes).unwrap();
    assert!(bytes.is_empty());
    assert!(restored.valid());
    restored
}

fn verify_id(chip: &mut Mb8877, track: u8, good: bool) {
    let [high, low]: [u8; 2] = if track == 1 {
        [0xa4, 0x77]
    } else {
        [0x3f, 0xab]
    };
    for (i, value) in [0xfe, track, 0, 1, 0, high, low ^ u8::from(!good)]
        .into_iter()
        .enumerate()
    {
        let deadline = chip.next_event().unwrap();
        chip.clock(deadline);
        chip.track_cell(Some(TrackByte {
            value,
            missing_clock: i == 0,
        }));
    }
}

extern crate std;

use std::vec::Vec;

fn transfer_chip(mfm: bool, sector: u8) -> Mb8877 {
    let mut chip = controller(3, 0);
    chip.write(Register::Sector, sector);
    chip.set_inputs(DriveInputs {
        ready: true,
        head_engaged: true,
        double_density: mfm,
        ..DriveInputs::default()
    });
    chip
}

fn index_pulse(chip: &mut Mb8877) {
    chip.set_inputs(DriveInputs {
        index: false,
        ..chip.inputs
    });
    chip.set_inputs(DriveInputs {
        index: true,
        ..chip.inputs
    });
    chip.set_inputs(DriveInputs {
        index: false,
        ..chip.inputs
    });
}

fn cell(chip: &mut Mb8877, input: Option<TrackByte>) -> Option<TrackByte> {
    let due = chip.next_event().unwrap();
    // Cross the same deadline with different clock partitions and a saved state.
    let mut split = round_trip(chip);
    chip.clock(due);
    assert!(chip.cell_due());
    split.clock(due / 2);
    split.clock(due - due / 2);
    let output = chip.track_cell(input);
    assert_eq!(split.track_cell(input), output);
    assert_eq!(split, *chip);
    assert!(chip.valid(), "{chip:?}");
    output
}

fn plain(value: u8) -> TrackByte {
    TrackByte {
        value,
        missing_clock: false,
    }
}

const fn sector_size(mfm: bool) -> usize {
    if mfm { 256 } else { 128 }
}

fn host_format(mfm: bool, code: u8, size: usize) -> Vec<u8> {
    let mut host = Vec::new();
    let gap = if mfm { 0x4e } else { 0xff };
    let sync = if mfm { 12 } else { 6 };
    host.extend(core::iter::repeat_n(gap, 16));
    host.extend(core::iter::repeat_n(0, sync));
    if mfm {
        host.extend([0xf6; 3]);
    }
    host.push(0xfc);
    for sector in 1..=2 {
        host.extend(core::iter::repeat_n(gap, 26));
        host.extend(core::iter::repeat_n(0, sync));
        if mfm {
            host.extend([0xf5; 3]);
        }
        host.extend([0xfe, 3, 1, sector, code, 0xf7]);
        host.extend(core::iter::repeat_n(gap, if mfm { 22 } else { 11 }));
        host.extend(core::iter::repeat_n(0, sync));
        if mfm {
            host.extend([0xf5; 3]);
        }
        host.push(if sector == 1 { 0xf8 } else { 0xfb });
        host.extend(core::iter::repeat_n(
            if sector == 1 { 0x35 } else { 0x7a },
            size,
        ));
        host.push(0xf7);
    }
    host.extend(core::iter::repeat_n(gap, 32));
    host
}

fn format_track(mfm: bool) -> Vec<TrackByte> {
    format_track_with_size(mfm, u8::from(mfm), sector_size(mfm))
}

fn format_track_with_size(mfm: bool, code: u8, size: usize) -> Vec<TrackByte> {
    let mut chip = transfer_chip(mfm, 1);
    let mut tokens = host_format(mfm, code, size).into_iter();
    command(&mut chip, 0xf0);
    assert!(chip.drq());
    chip.write(Register::Data, tokens.next().unwrap());
    assert_eq!(chip.next_event(), Some(if mfm { 96 } else { 192 }));
    chip.clock(chip.next_event().unwrap());
    assert_eq!(chip.next_event(), None);
    assert!(chip.valid());
    index_pulse(&mut chip);
    let mut cells = Vec::new();
    loop {
        cells.push(cell(&mut chip, None).unwrap());
        if chip.drq() {
            let Some(token) = tokens.next() else {
                break;
            };
            chip.write(Register::Data, token);
        }
    }
    index_pulse(&mut chip);
    assert!(chip.intrq());
    assert_eq!(chip.status(), 0);
    assert!(chip.valid());
    cells
}

fn read_cells(chip: &mut Mb8877, media: &[TrackByte], service: bool) -> Vec<u8> {
    let mut output = Vec::new();
    for &byte in media {
        if chip.next_event().is_none() {
            break;
        }
        assert_eq!(cell(chip, Some(byte)), None);
        if service && chip.drq() {
            output.push(chip.read(Register::Data));
        }
    }
    output
}

fn find_byte(media: &[TrackByte], value: u8) -> usize {
    media.iter().position(|byte| byte.value == value).unwrap()
}

#[test]
fn format_reads_back_in_both_densities() {
    for mfm in [false, true] {
        let media = format_track(mfm);
        let size = sector_size(mfm);
        let first_id = find_byte(&media, 0xfe);
        let first_data = find_byte(&media, 0xf8);
        let index = find_byte(&media, 0xfc);
        assert_eq!(media[index].missing_clock, !mfm);
        assert_eq!(media[first_id].missing_clock, !mfm);
        assert_eq!(media[first_data].missing_clock, !mfm);
        if mfm {
            assert_eq!(
                media[index - 3..index],
                [TrackByte {
                    value: 0xc2,
                    missing_clock: true
                }; 3]
            );
            assert_eq!(
                media[first_id - 3..first_id],
                [TrackByte {
                    value: 0xa1,
                    missing_clock: true
                }; 3]
            );
        }
        // Independent CRC-16/CCITT vectors, big endian.
        let [id_hi, id_lo] = if mfm { [0x56, 0xe0] } else { [0x7e, 0x2f] };
        let [data_hi, data_lo] = if mfm { [0x67, 0x0b] } else { [0xb3, 0x5a] };
        assert_eq!(
            media[first_id + 5..=first_id + 6],
            [plain(id_hi), plain(id_lo)]
        );
        assert_eq!(
            media[first_data + size + 1..=first_data + size + 2],
            [plain(data_hi), plain(data_lo)]
        );

        let mut read = transfer_chip(mfm, 1);
        command(&mut read, 0x8a); // Side compare enabled, side 1.
        assert_eq!(read.next_event(), Some(if mfm { 32 } else { 64 }));
        assert_eq!(read_cells(&mut read, &media, true), std::vec![0x35; size]);
        assert_eq!(read.status(), 0x20);
        assert!(read.intrq());

        read.write(Register::Sector, 1);
        command(&mut read, 0x9a);
        let output = read_cells(&mut read, &media, true);
        assert_eq!(output[..size], std::vec![0x35; size]);
        assert_eq!(output[size..], std::vec![0x7a; size]);
        assert_eq!(read.read(Register::Sector), 3);
        assert!(!read.intrq());

        command(&mut read, 0xd0);
        command(&mut read, 0xc0);
        assert_eq!(
            read_cells(&mut read, &media, true),
            [3, 1, 1, u8::from(mfm), id_hi, id_lo]
        );
        assert_eq!(read.read(Register::Sector), 3);
        assert!(read.intrq());

        command(&mut read, 0xe0);
        assert_eq!(read.next_event(), None);
        index_pulse(&mut read);
        assert_eq!(
            read_cells(&mut read, &media, true),
            media.iter().map(|b| b.value).collect::<Vec<_>>()
        );
        assert!(!read.intrq());
        index_pulse(&mut read);
        assert!(read.intrq());
        assert_eq!(read.status(), 0);
    }
}

fn write_to_media(chip: &mut Mb8877, medium: &mut [TrackByte], payload: u8) {
    for byte in medium {
        if chip.next_event().is_none() {
            break;
        }
        if let Some(output) = cell(chip, Some(*byte)) {
            *byte = output;
        }
        if chip.drq() {
            chip.write(Register::Data, payload);
        }
    }
}

#[test]
fn write_sector_updates_data_and_deleted_mark_in_either_density() {
    for mfm in [false, true] {
        let mut medium = format_track(mfm);
        let size = sector_size(mfm);
        let mut write = transfer_chip(mfm, 2);
        command(&mut write, 0xab);
        write_to_media(&mut write, &mut medium, 0x69);
        assert!(write.intrq());
        assert_eq!(write.status(), 0);

        let mut read = transfer_chip(mfm, 2);
        command(&mut read, 0x8a);
        assert_eq!(read_cells(&mut read, &medium, true), std::vec![0x69; size]);
        assert_eq!(read.status(), 0x20);
        assert!(read.intrq());

        write.write(Register::Sector, 1);
        command(&mut write, 0xba);
        write_to_media(&mut write, &mut medium, 0x56);
        assert_eq!(write.read(Register::Sector), 3);
        assert!(!write.intrq());
        assert_eq!(write.status(), 1);
        command(&mut write, 0xd0);

        read.write(Register::Sector, 1);
        command(&mut read, 0x9a);
        assert_eq!(
            read_cells(&mut read, &medium, true),
            std::vec![0x56; size * 2]
        );
        assert_eq!(read.status(), 1);
    }
}

#[test]
fn crc_errors_and_index_limits_use_the_active_command() {
    let media = format_track(false);
    let mut damaged = media.clone();
    let id = find_byte(&media, 0xfe);
    damaged[id + 5].value ^= 1;
    let mut chip = transfer_chip(false, 1);
    command(&mut chip, 0x80);
    assert!(read_cells(&mut chip, &damaged, true).is_empty());
    assert_eq!(chip.status(), 0x09);
    for _ in 0..4 {
        index_pulse(&mut chip);
        assert!(!chip.intrq());
    }
    index_pulse(&mut chip);
    assert!(chip.intrq());
    assert_eq!(chip.status(), 0x18);

    command(&mut chip, 0xc0);
    assert_eq!(read_cells(&mut chip, &damaged, true).len(), 6);
    assert_eq!(chip.status(), 0x08);
    assert!(chip.intrq());

    let mut damaged = media.clone();
    let data = find_byte(&media, 0xf8);
    damaged[data + 1].value ^= 1;
    chip.write(Register::Sector, 1);
    command(&mut chip, 0x90);
    let output = read_cells(&mut chip, &damaged, true);
    assert_eq!(output[0], 0x34);
    assert_eq!(output[1..], [0x35; 127]);
    assert_eq!(chip.status(), 0x28);
    assert!(chip.intrq());
    assert_eq!(chip.read(Register::Sector), 1);

    command(&mut chip, 0xc0);
    for _ in 0..5 {
        index_pulse(&mut chip);
        assert!(!chip.intrq());
    }
    index_pulse(&mut chip);
    assert_eq!(chip.status(), 0x10);
    assert!(chip.intrq());

    command(&mut chip, 0x82); // Side compare enabled, side 0.
    assert!(read_cells(&mut chip, &media, true).is_empty());
    for _ in 0..5 {
        index_pulse(&mut chip);
    }
    assert_eq!(chip.status(), 0x10);
}

#[test]
fn read_overrun_and_write_underrun_are_byte_timed() {
    let mut media = format_track(false);
    let mut read = transfer_chip(false, 1);
    command(&mut read, 0x80);
    assert!(read_cells(&mut read, &media, false).is_empty());
    assert_eq!(read.status(), 0x26);
    assert_eq!(read.read(Register::Data), 0x35);
    assert_eq!(read.status(), 0x24);

    let mut write = transfer_chip(false, 1);
    command(&mut write, 0xa0);
    assert!(read_cells(&mut write, &media, false).is_empty());
    assert!(write.intrq());
    assert_eq!(write.status(), 4);
    assert!(!write.write_gate());

    command(&mut write, 0xa0);
    let mut primed = false;
    for byte in &mut media {
        if write.next_event().is_none() {
            break;
        }
        if let Some(output) = cell(&mut write, Some(*byte)) {
            *byte = output;
        }
        if write.drq() && !primed {
            primed = true;
            write.write(Register::Data, 0x69);
        }
    }
    assert_eq!(write.status(), 4);
    command(&mut read, 0x80);
    let output = read_cells(&mut read, &media, true);
    assert_eq!(output[0], 0x69);
    assert_eq!(output[1..], [0; 127]);
    assert_eq!(read.status(), 0);

    command(&mut write, 0xf0);
    write.clock(191);
    assert!(write.drq());
    assert!(!write.intrq());
    write.clock(1);
    assert_eq!(write.status(), 4);
    assert!(write.intrq());

    command(&mut write, 0xf0);
    write.write(Register::Data, 0x4e);
    write.clock(192);
    index_pulse(&mut write);
    assert_eq!(cell(&mut write, None), Some(plain(0x4e)));
    assert_eq!(cell(&mut write, None), Some(plain(0)));
    index_pulse(&mut write);
    assert_eq!(write.status(), 4);
}

#[test]
fn transfer_head_delay_ready_protect_and_fault() {
    let mut chip = transfer_chip(true, 1);
    chip.set_inputs(DriveInputs {
        head_engaged: false,
        write_protect: true,
        ..chip.inputs
    });
    command(&mut chip, 0xa4);
    assert!(chip.head_load());
    assert_eq!(chip.next_event(), Some(30_000));
    chip.clock(29_999);
    assert!(!chip.intrq());
    chip.clock(1);
    assert!(!chip.intrq());
    assert_eq!(chip.next_event(), None);
    chip.set_inputs(DriveInputs {
        head_engaged: true,
        ..chip.inputs
    });
    assert!(chip.intrq());
    assert_eq!(chip.status(), 0x40);
    command(&mut chip, 0xf0);
    assert_eq!(chip.status(), 0x40);

    chip.set_inputs(DriveInputs {
        write_protect: false,
        ..chip.inputs
    });
    command(&mut chip, 0xf0);
    chip.write(Register::Data, 0x4e);
    chip.clock(96);
    index_pulse(&mut chip);
    assert!(chip.write_gate());
    chip.set_inputs(DriveInputs {
        write_fault: true,
        ..chip.inputs
    });
    assert_eq!(chip.status(), 0x20);
    assert!(chip.intrq());
    assert!(!chip.write_gate());
}

#[test]
fn force_interrupt_cancels_each_transfer_at_a_cell_boundary() {
    let disk = format_track(false);
    for opcode in [0x80, 0xa0, 0xc0, 0xe0, 0xf0] {
        let mut chip = transfer_chip(false, 1);
        command(&mut chip, opcode);
        if opcode == 0xf0 {
            chip.write(Register::Data, 0x4e);
            chip.clock(192);
        }
        if matches!(opcode, 0xe0 | 0xf0) {
            index_pulse(&mut chip);
            cell(&mut chip, Some(plain(0)));
        } else {
            for &byte in &disk {
                cell(&mut chip, Some(byte));
                if chip.drq() {
                    break;
                }
            }
        }
        assert_eq!(chip.status() & 1, 1);
        assert!(chip.drq());
        for force in [0xd0, 0xd8] {
            let mut copy = round_trip(&chip);
            command(&mut copy, force);
            assert!(copy.valid());
            assert_eq!(copy.next_event(), None);
            assert!(copy.drq());
            assert_eq!(copy.status() & 3, 2);
            assert!(!copy.write_gate());
            assert_eq!(copy.intrq(), force == 0xd8);
            assert_eq!(copy.track_cell(Some(plain(0))), None);
            copy.read(Register::Data);
            assert!(!copy.drq());
            assert_eq!(copy.status() & 3, 0);
        }
    }
}

#[test]
fn out_of_window_data_mark_is_ignored() {
    for mfm in [false, true] {
        let media = format_track(mfm);
        let mut displaced = media.clone();
        let data = find_byte(&media, 0xf8);
        let insert = if mfm { data - 3 } else { data };
        displaced.splice(insert..insert, core::iter::repeat_n(plain(0), 30));
        let mut chip = transfer_chip(mfm, 1);
        command(&mut chip, 0x80);
        assert!(read_cells(&mut chip, &displaced, true).is_empty());
        for _ in 0..5 {
            index_pulse(&mut chip);
        }
        assert_eq!(chip.status(), 0x10);
        assert!(chip.intrq());
    }
}

#[test]
fn transfer_validation_rejects_bad_deadlines_and_stage_mismatches() {
    let mut chip = transfer_chip(true, 1);
    command(&mut chip, 0x80);
    assert!(chip.valid());
    for invalid in [
        Mb8877 {
            remaining: 33,
            ..chip
        },
        Mb8877 {
            phase: Phase::Idle,
            ..chip
        },
        Mb8877 {
            command: 0xe0,
            ..chip
        },
        Mb8877 {
            command: 0x10,
            ..chip
        },
        Mb8877 {
            result: PROTECTED,
            ..chip
        },
    ] {
        assert!(!invalid.valid(), "{invalid:?}");
    }
    assert_eq!(chip.track_cell(Some(plain(0xff))), None);
    assert_eq!(chip.next_event(), Some(32));
    chip.clock(32);
    let at_deadline = chip;
    chip.clock(256);
    assert_eq!(chip, at_deadline);
    assert!(chip.cell_due());
    assert_eq!(chip.track_cell(None), None);
    assert_eq!(chip.next_event(), Some(32));
}

#[test]
fn raw_track_exchanges_the_byte_due_at_closing_index() {
    for mfm in [false, true] {
        let revolution = [0x11, 0x22, 0x33, 0x44];
        let mut writer = transfer_chip(mfm, 1);
        command(&mut writer, 0xf0);
        writer.write(Register::Data, revolution[0]);
        writer.clock(3 * writer.byte_clocks());
        index_pulse(&mut writer);
        let mut written = Vec::new();
        for (i, &value) in revolution.iter().enumerate() {
            if i != 0 {
                writer.write(Register::Data, value);
            }
            if i == revolution.len() - 1 {
                writer.clock(writer.byte_clocks());
                index_pulse(&mut writer);
                assert!(!writer.intrq());
                assert!(writer.cell_due());
            }
            written.push(cell(&mut writer, None).unwrap());
        }
        assert!(writer.intrq());
        assert_eq!(writer.status(), 0);

        let mut reader = transfer_chip(mfm, 1);
        command(&mut reader, 0xe0);
        index_pulse(&mut reader);
        let mut read = Vec::new();
        for (i, &byte) in written.iter().enumerate() {
            if i == revolution.len() - 1 {
                reader.clock(reader.byte_clocks());
                index_pulse(&mut reader);
                assert!(!reader.intrq());
            }
            cell(&mut reader, Some(byte));
            read.push(reader.read(Register::Data));
        }
        assert!(reader.intrq());
        assert_eq!(read, revolution);
        assert_eq!(reader.status(), 0);
    }
}

#[test]
fn transfer_runs_across_ready_drop_and_return() {
    let media = format_track(false);
    let mut chip = transfer_chip(false, 1);
    command(&mut chip, 0x80);
    chip.set_inputs(DriveInputs {
        ready: false,
        ..chip.inputs
    });
    chip.clock(u32::MAX);
    assert_eq!(chip.status(), 0x81);
    assert!(!chip.intrq());
    assert!(chip.cell_due());
    assert!(chip.valid());

    chip.set_inputs(DriveInputs {
        ready: true,
        ..chip.inputs
    });
    assert_eq!(chip.status(), 1);
    assert_eq!(read_cells(&mut chip, &media, true), [0x35; 128]);
    assert!(chip.intrq());
}

#[test]
fn matching_id_and_data_mark_can_straddle_the_last_index() {
    let disk = format_track(false);
    let id = find_byte(&disk, 0xfe);
    for split in [id + 2, id + 8] {
        let mut chip = transfer_chip(false, 1);
        command(&mut chip, 0x80);
        for _ in 0..4 {
            index_pulse(&mut chip);
        }
        assert!(read_cells(&mut chip, &disk[..split], true).is_empty());
        index_pulse(&mut chip);
        assert!(!chip.intrq());
        assert!(chip.valid());
        assert_eq!(read_cells(&mut chip, &disk[split..], true), [0x35; 128]);
        assert_eq!(chip.status(), 0x20);
        assert!(chip.intrq());
    }

    let mut damaged = disk;
    damaged[id + 5].value ^= 1;
    let mut chip = transfer_chip(false, 1);
    command(&mut chip, 0x80);
    for _ in 0..4 {
        index_pulse(&mut chip);
    }
    assert!(read_cells(&mut chip, &damaged[..id + 2], true).is_empty());
    index_pulse(&mut chip);
    assert!(!chip.intrq());
    assert!(read_cells(&mut chip, &damaged[id + 2..], true).is_empty());
    assert!(chip.intrq());
    assert_eq!(chip.status(), 0x18);
}

#[test]
fn data_mark_window_includes_its_last_cell() {
    for mfm in [false, true] {
        let disk = format_track(mfm);
        let id_crc = find_byte(&disk, 0xfe) + 6;
        let mark = find_byte(&disk, 0xf8);
        let limit = if mfm { 43 } else { 30 };
        let sync = if mfm { mark - 3 } else { mark };
        for late in [0, 1] {
            let mut spaced = disk.clone();
            let gap = limit + late + id_crc - mark;
            spaced.splice(sync..sync, core::iter::repeat_n(plain(0), gap));
            let mut chip = transfer_chip(mfm, 1);
            command(&mut chip, 0x80);
            let bytes = read_cells(&mut chip, &spaced, true);
            if late == 0 {
                assert_eq!(bytes, std::vec![0x35; sector_size(mfm)]);
                assert_eq!(chip.status(), 0x20);
            } else {
                assert!(bytes.is_empty());
                for _ in 0..5 {
                    index_pulse(&mut chip);
                }
                assert_eq!(chip.status(), 0x10);
            }
            assert!(chip.intrq());
        }
    }
}

#[test]
fn write_sector_checks_protect_at_entry_to_each_sector() {
    let mut disk = format_track(false);
    let mut chip = transfer_chip(false, 1);
    chip.set_inputs(DriveInputs {
        write_protect: true,
        ..chip.inputs
    });
    command(&mut chip, 0xa0);
    assert_eq!(chip.status(), 0x40);
    assert!(chip.intrq());

    chip.set_inputs(DriveInputs {
        write_protect: false,
        ..chip.inputs
    });
    command(&mut chip, 0xb0);
    let crc_end = find_byte(&disk, 0xf8) + 130;
    write_to_media(&mut chip, &mut disk[..=crc_end], 0x55);
    assert!(chip.write_gate());
    chip.set_inputs(DriveInputs {
        write_protect: true,
        ..chip.inputs
    });
    assert!(chip.write_gate());
    assert_eq!(cell(&mut chip, Some(disk[crc_end + 1])), Some(plain(0xff)));
    assert_eq!(chip.status(), 0x40);
    assert!(chip.intrq());
    assert_eq!(chip.read(Register::Sector), 2);
}

#[test]
fn read_multiple_searches_past_the_last_sector() {
    let disk = format_track(false);
    let mut chip = transfer_chip(false, 1);
    command(&mut chip, 0x90);
    let data = read_cells(&mut chip, &disk, true);
    assert_eq!(data.len(), 256);
    assert_eq!(chip.read(Register::Sector), 3);
    for _ in 0..4 {
        index_pulse(&mut chip);
        assert!(read_cells(&mut chip, &disk, true).is_empty());
        assert!(!chip.intrq());
    }
    index_pulse(&mut chip);
    assert!(chip.intrq());
    assert_eq!(chip.status(), 0x10);
}

#[test]
fn large_lengths_rejected_length_and_mfm_crc() {
    for (code, size) in [(2, 512), (3, 1024)] {
        let disk = format_track_with_size(true, code, size);
        let mut chip = transfer_chip(true, 1);
        command(&mut chip, 0x80);
        assert_eq!(read_cells(&mut chip, &disk, true), std::vec![0x35; size]);
        assert_eq!(chip.status(), 0x20);

        let mut damaged = disk;
        let mark = find_byte(&damaged, 0xf8);
        damaged[mark + size + 1].value ^= 1;
        command(&mut chip, 0x80);
        assert_eq!(read_cells(&mut chip, &damaged, true).len(), size);
        assert_eq!(chip.status(), 0x28);
        assert!(chip.intrq());
    }

    let disk = format_track_with_size(true, 4, 128);
    let mut chip = transfer_chip(true, 1);
    command(&mut chip, 0x80);
    assert!(read_cells(&mut chip, &disk, true).is_empty());
    for _ in 0..5 {
        index_pulse(&mut chip);
    }
    assert!(chip.intrq());
    assert_eq!(chip.status(), 0x10);
}
