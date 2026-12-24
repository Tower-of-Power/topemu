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
    chip.observe_id(TrackId {
        track: 2,
        crc_valid: true,
    });
    assert!(chip.verifying());
    chip.observe_id(TrackId {
        track: 1,
        crc_valid: false,
    });
    assert_eq!(chip.status(), 0xa9);
    chip.observe_id(TrackId {
        track: 1,
        crc_valid: true,
    });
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
    chip.observe_id(TrackId {
        track: 1,
        crc_valid: false,
    });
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
fn deferred_transfers_use_transfer_status() {
    let mut chip = Mb8877::new();
    chip.set_inputs(DriveInputs {
        ready: true,
        index: true,
        track_zero: true,
        write_protect: true,
        head_engaged: true,
    });
    command(&mut chip, 0x18);
    chip.clock(24);
    assert_eq!(chip.status(), 0x66);
    for (byte, kind, status) in [
        (0x9e, Command::ReadSector, 0x10),
        (0xbf, Command::WriteSector, 0x50),
        (0xc4, Command::ReadAddress, 0x10),
        (0xe4, Command::ReadTrack, 0x10),
        (0xf4, Command::WriteTrack, 0x50),
    ] {
        assert_eq!(Command::decode(byte), kind);
        command(&mut chip, byte);
        assert!(!chip.drq());
        assert!(chip.intrq());
        assert_eq!(chip.read(Register::StatusCommand), status);
        assert!(!chip.intrq());
    }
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
            verify_indices: 5,
            ..verifying
        },
        Mb8877 {
            verify_indices: 255,
            ..verifying
        },
        Mb8877 {
            command: 0x10,
            ..verifying
        },
    ] {
        assert!(!invalid.valid(), "{invalid:?}");
    }
    verifying.verify_indices = 255;
    verifying.set_inputs(DriveInputs {
        index: true,
        ..verifying.inputs
    });
    assert!(verifying.intrq());
    assert!(verifying.valid());
}

#[test]
fn state_round_trip_preserves_pending_work_and_outputs() {
    use top_state::{Pod, Put};

    struct StateBytes([u8; Mb8877::WIRE_LEN], usize);
    impl Put for StateBytes {
        fn put(&mut self, bytes: &[u8]) {
            let end = self.1 + bytes.len();
            self.0[self.1..end].copy_from_slice(bytes);
            self.1 = end;
        }
    }

    let mut original = controller(9, 3);
    command(&mut original, 0xd8);
    command(&mut original, 0x00);
    original.clock(1_050);
    let mut encoded = StateBytes([0; Mb8877::WIRE_LEN], 0);
    original.put(&mut encoded);
    let mut bytes = encoded.0.as_slice();
    let mut restored = Mb8877::new();
    restored.get(&mut bytes).unwrap();
    assert!(bytes.is_empty());
    assert!(restored.valid());
    assert_eq!(restored, original);
    assert!(restored.intrq());
    assert_eq!(restored.clock(60_000), original.clock(60_000));
    assert_eq!(restored, original);
}
