// SPDX-License-Identifier: MPL-2.0
//! Word exclusives on flat memory, including cuts with a live local monitor.

extern crate alloc;

use alloc::vec::Vec;
use top_state::{Pod, Put, StateError, Stateful};

use super::{Core, NO_LINES, boot, run};
use crate::level::{V6Extra, sealed::Sealed};
use crate::tests::Ram;
use crate::v6::{Exclusive, V6State, decode::Added, psr};
use crate::{Arch, ArmCore, Dir, Level, Lines, Mode, Size, V6};

const LOAD: u32 = 0xE192_1F9F; // ldrex r1, [r2]
const STORE: u32 = 0xE182_0F93; // strex r0, r3, [r2]
const CLEAR: u32 = 0xF57F_F01F;
const ADDRESS: u32 = 0x200;
const OLD: u32 = 0x1234_5678;
const NEW: u32 = 0x89AB_CDEF;

fn program(ops: &[u32]) -> (Core, Ram) {
    let mut ram = Ram::new();
    ram.arm(0x100, ops);
    ram.put32(ADDRESS, OLD);
    let mut cpu = boot(&mut ram, false);
    cpu.state.r[2] = ADDRESS;
    cpu.state.r[3] = NEW;
    (cpu, ram)
}

#[test]
fn exclusive_success_then_failure_in_both_byte_orders() {
    for big in [false, true] {
        let (mut cpu, mut ram) = program(&[LOAD, STORE, STORE]);
        cpu.set_flag(psr::E, big);
        let flags = cpu.state.cpsr;
        cpu.step(&mut ram, NO_LINES);
        assert_eq!(cpu.state.r[1], if big { OLD.swap_bytes() } else { OLD });
        assert_eq!(
            cpu.snapshot().monitor,
            Some(Exclusive {
                address: ADDRESS,
                size: 4
            })
        );
        cpu.step(&mut ram, NO_LINES);
        assert_eq!(cpu.state.r[0], 0);
        assert_eq!(ram.get32(ADDRESS), if big { NEW.swap_bytes() } else { NEW });
        assert_eq!(cpu.snapshot().monitor, None);
        cpu.state.r[3] = 0;
        cpu.step(&mut ram, NO_LINES);
        assert_eq!(cpu.state.r[0], 1);
        assert_eq!(cpu.state.cpsr, flags);
        assert_eq!(cpu.next_address(), 0x10C);
        let data: Vec<_> = ram.log.iter().filter(|c| !c.fetch).collect();
        assert_eq!(data.len(), 2);
        assert_eq!((data[0].dir, data[1].dir), (Dir::Read, Dir::Write));
        for cycle in data {
            assert_eq!(
                (cycle.address, cycle.size, cycle.lock),
                (ADDRESS, Size::Word, false)
            );
        }
    }
}

#[test]
fn exclusive_replacement_mismatch_and_failed_conditions() {
    let other = 0xE194_1F9F; // ldrex r1, [r4]
    let eq = 0x0FFF_FFFF;
    let (mut cpu, mut ram) = program(&[LOAD, other, STORE, 0xE184_0F93]);
    cpu.state.r[4] = ADDRESS + 4;
    for _ in 0..2 {
        cpu.step(&mut ram, NO_LINES);
    }
    assert_eq!(cpu.snapshot().monitor.unwrap().address, ADDRESS + 4);
    // Mismatch consumes even the reservation on the other address.
    for _ in 0..2 {
        cpu.step(&mut ram, NO_LINES);
        assert_eq!(cpu.state.r[0], 1);
        assert_eq!(cpu.snapshot().monitor, None);
    }
    assert!(ram.log.iter().all(|c| c.dir == Dir::Read));

    let (mut cpu, mut ram) = program(&[LOAD, other & eq, STORE & eq, STORE]);
    cpu.state.r[0] = 7;
    cpu.state.r[4] = ADDRESS + 4;
    for _ in 0..3 {
        cpu.step(&mut ram, NO_LINES);
    }
    assert_eq!(cpu.state.r[0], 7);
    assert_eq!(cpu.state.r[1], OLD);
    assert_eq!(ram.log.iter().filter(|c| !c.fetch).count(), 1);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0);
    assert_eq!(ram.get32(ADDRESS), NEW);
}

#[test]
fn exclusive_invalidation_tracks_actual_written_bytes() {
    for (op, address, fails) in [
        (0xE5C4_5000, ADDRESS + 3, true),  // strb
        (0xE1C4_50B0, ADDRESS + 2, true),  // strh
        (0xE584_5000, ADDRESS - 3, true),  // str crossing the word boundary
        (0xE884_0060, ADDRESS - 4, true),  // stmia r4, {r5, r6}
        (0xE104_6095, ADDRESS, true),      // swp
        (0xE584_5000, ADDRESS + 4, false), // neighbouring word
        (0xE594_5000, ADDRESS, false),     // ordinary ldr
    ] {
        let (mut cpu, mut ram) = program(&[LOAD, op, STORE]);
        cpu.set_unaligned(true);
        cpu.state.r[4] = address;
        for _ in 0..3 {
            cpu.step(&mut ram, NO_LINES);
        }
        assert_eq!(cpu.state.r[0], u32::from(fails), "{op:08x}");
        assert_eq!(ram.get32(ADDRESS) == NEW, !fails);
    }
}

#[test]
fn exclusive_clear_reset_and_exception_entry() {
    let (mut cpu, mut ram) = program(&[LOAD, STORE]);
    cpu.step(&mut ram, NO_LINES);
    let armed = cpu.snapshot();
    cpu.clear_exclusive();
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 1);
    assert_eq!(ram.get32(ADDRESS), OLD);
    cpu.restore_state(&armed).unwrap();
    cpu.reset(&mut ram);
    assert_eq!(cpu.snapshot().monitor, None);
    cpu.restore_state(&armed).unwrap();
    cpu.step(
        &mut ram,
        Lines {
            irq: true,
            fiq: false,
        },
    );
    assert_eq!(cpu.mode(), Some(Mode::Irq));
    assert_eq!(cpu.snapshot().monitor, None);
    assert_eq!(ram.get32(ADDRESS), OLD);
}

#[test]
fn exclusive_rejects_bad_operands_alignment_and_later_sizes() {
    for op in [
        LOAD ^ 1,
        LOAD ^ 0x100,
        STORE ^ 0x800,
        0xE19F_1F9F,
        0xE192_FF9F,
        0xE182_0F9F,
        0xE182_2F93,
        0xE182_3F93,
        0xE182_FF93,
        0xE1B4_2F9F,
        0xE1C3_1F92,
        0xE1F2_1F9F,
        CLEAR,
    ] {
        let (cpu, ram) = run(op, &[(2, ADDRESS)]);
        assert_eq!(cpu.mode(), Some(Mode::Undefined), "{op:08x}");
        assert!(ram.log.iter().all(|c| c.fetch));
    }
    for op in [LOAD, STORE] {
        for unaligned in [false, true] {
            let (mut cpu, mut ram) = program(&[op]);
            cpu.set_unaligned(unaligned);
            cpu.state.r[2] += 1;
            cpu.step(&mut ram, NO_LINES);
            assert_eq!(cpu.mode(), Some(Mode::Abort));
            assert_eq!(cpu.next_address(), 0x10);
            assert!(ram.log.iter().all(|c| c.fetch));
        }
    }
}

/// Exercise the unconditional CLREX row without enabling any K additions on V6.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct WithClrex;

impl Sealed for WithClrex {
    const ADDED: &'static [Added; 4096] = V6::ADDED;
    type Extra = V6Extra;
    const EMPTY_EXTRA: V6Extra = V6::EMPTY_EXTRA;

    fn v6_mut(extra: &mut V6Extra) -> Option<&mut V6Extra> {
        Some(extra)
    }
}

impl Level for WithClrex {
    const ARCH: Arch = Arch::V6K;
    const COPROCESSORS: bool = true;
}

#[test]
fn clrex_clears_without_data_access_at_its_level() {
    let (base, mut ram) = program(&[LOAD, CLEAR, STORE]);
    let mut cpu = ArmCore::<WithClrex>::from_state(base.state);
    cpu.step(&mut ram, NO_LINES);
    assert!(cpu.extra.monitor.is_some());
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.next_address(), 0x108);
    assert_eq!(cpu.extra.monitor, None);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 1);
    assert_eq!(ram.log.iter().filter(|c| !c.fetch).count(), 1);
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn arv6_round_trip_resumes_prefetched_strex_with_live_monitor() {
    let (mut cpu, mut ram) = program(&[LOAD, STORE]);
    cpu.set_unaligned(true);
    cpu.state.cpsr |= psr::E | psr::Q | psr::GE_MASK;
    cpu.state.bank[1] = [11, 12];
    cpu.state.fiq_hi = [1, 2, 3, 4, 5];
    cpu.state.spsr[0] = Mode::User as u32;
    cpu.step(&mut ram, NO_LINES);
    // Changing the backing memory must not change the prefetched STREX.
    ram.put32(0x104, 0);
    let mut saved = Core::new().snapshot();
    cpu.save_scalars(&mut saved);
    for file in [false, true] {
        let mut bytes = Bytes(Vec::new());
        let mut restored = Core::new();
        let mut decoded = restored.snapshot();
        if file {
            saved.put_file(&mut bytes);
            assert_eq!(bytes.0.len(), V6State::FILE_LEN);
            decoded.get_file(&mut bytes.0.as_slice()).unwrap();
        } else {
            saved.put(&mut bytes);
            assert_eq!(bytes.0.len(), V6State::WIRE_LEN);
            decoded.get(&mut bytes.0.as_slice()).unwrap();
        }
        restored.restore_state(&decoded).unwrap();
        assert_eq!(restored, cpu);
        ram.put32(ADDRESS, OLD);
        restored.step(&mut ram, NO_LINES);
        assert_eq!(restored.state.r[0], 0);
        assert_eq!(ram.get32(ADDRESS), NEW.swap_bytes());
        assert_eq!(restored.snapshot().monitor, None);
    }
}

#[test]
fn arv6_rejects_invalid_modes_banks_and_monitor_without_mutation() {
    let (mut cpu, mut ram) = program(&[LOAD]);
    cpu.step(&mut ram, NO_LINES);
    let before = cpu.clone();
    let mut saved = cpu.snapshot();
    for bits in 0..32 {
        saved.regs.cpsr = bits;
        let bank = match bits {
            0x10 | 0x1F => Some(0),
            0x11 => Some(1),
            0x12 => Some(2),
            0x13 => Some(3),
            0x17 => Some(4),
            0x1B => Some(5),
            _ => None,
        };
        for slot in 0..=u8::MAX {
            saved.regs.slot = slot;
            if bank == Some(slot) {
                assert_eq!(Core::validate(&saved, &()), Ok(()));
            } else {
                assert_eq!(cpu.restore_state(&saved), Err(StateError::InvalidScalar));
            }
        }
    }
    saved = cpu.snapshot();
    for size in 0..=u8::MAX {
        saved.monitor = Some(Exclusive {
            address: ADDRESS,
            size,
        });
        if size == 4 {
            assert_eq!(Core::validate(&saved, &()), Ok(()));
        } else {
            assert_eq!(cpu.restore_state(&saved), Err(StateError::InvalidScalar));
        }
    }
    saved.monitor = Some(Exclusive {
        address: ADDRESS + 1,
        size: 4,
    });
    assert_eq!(cpu.restore_state(&saved), Err(StateError::InvalidScalar));
    assert_eq!(cpu, before);
    saved.monitor = None;
    cpu.restore_state(&saved).unwrap();
    assert_eq!(cpu.snapshot().monitor, None);
}
