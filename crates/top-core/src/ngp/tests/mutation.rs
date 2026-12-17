// SPDX-License-Identifier: MPL-2.0
//! Debugger mutation contract (`docs/debug-mutation.md` §4.3): admitted RAM writes with
//! queue maintenance, and register pokes between instructions.
use super::super::mutation::{NgpMemory, NgpMemoryWrite, NgpMutationError, NgpRegisterChange};
use super::*;
use top_tlcs900::{DebugRegister, Registers};

fn write(space: NgpMemory, offset: u64, bytes: &[u8]) -> NgpMemoryWrite {
    NgpMemoryWrite {
        space,
        offset,
        bytes: bytes.to_vec(),
    }
}

/// A machine whose CPU stands between instructions with `bytes` queued at `pc`.
fn boundary(pc: u32, bytes: &[u8]) -> System<Ngp> {
    let mut s = fixture(Model::Ngpc);
    let regs = Registers {
        pc,
        ..Registers::COLD
    };
    s.machine.sys.cpu = Cpu::queued(regs, bytes).unwrap();
    s
}

#[test]
fn writes_land_in_storage_report_both_images_and_count_once() {
    let mut s = fixture(Model::Ngpc);
    let epoch = s.ngp_debug_epoch();
    let changes = s
        .ngp_debug_write(&[
            write(NgpMemory::Work, 0x10, &[1, 2, 3]),
            write(NgpMemory::Shared, 0, &[9]),
        ])
        .unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0].before, [0, 0, 0]);
    assert_eq!(changes[0].after, [1, 2, 3]);
    assert_eq!(s.ngp_peek(0x4012), 3);
    assert_eq!(s.ngp_peek(0x7000), 9);
    assert_eq!(s.ngp_debug_epoch(), epoch + 1);
    // Identical content is no change: no epoch, no report.
    assert!(
        s.ngp_debug_write(&[write(NgpMemory::Work, 0x10, &[1, 2, 3])])
            .unwrap()
            .is_empty()
    );
    assert_eq!(s.ngp_debug_epoch(), epoch + 1);
}

#[test]
fn a_refused_batch_applies_nothing() {
    let mut s = fixture(Model::Ngpc);
    let epoch = s.ngp_debug_epoch();
    let overlap = [
        write(NgpMemory::Work, 0x20, &[1, 2]),
        write(NgpMemory::Work, 0x21, &[3]),
    ];
    let past_end = [
        write(NgpMemory::Work, 0x20, &[7]),
        write(NgpMemory::Shared, 0xfff, &[1, 2]),
    ];
    for batch in [&overlap[..], &past_end[..]] {
        assert_eq!(
            s.ngp_debug_write(batch),
            Err(NgpMutationError::InvalidTarget)
        );
    }
    assert_eq!(s.ngp_peek(0x4020), 0);
    assert_eq!(s.ngp_debug_epoch(), epoch);
}

#[test]
fn bytes_in_the_queue_are_patched_and_run_as_written() {
    // Four NOPs are queued at the start of work RAM. Overwriting three of them with a
    // store must run the store, not the stale NOPs.
    let mut s = boundary(0x4000, &[0, 0, 0, 0]);
    let code = [0xf1, 0x10, 0x40, 0x00, 0xaa, 0x68, 0xfe];
    s.ngp_debug_write(&[write(NgpMemory::Work, 1, &code)])
        .unwrap();
    run(&mut s, 4000);
    assert_eq!(s.ngp_peek(0x4010), 0xaa);
}

#[test]
fn an_aliasing_write_is_refused_only_while_a_fetch_is_in_flight() {
    let mut refused = 0;
    let mut admitted = 0;
    for end in 1..600 {
        let mut s = boundary(0x4000, &[0, 0, 0, 0]);
        run(&mut s, end);
        let before = s.ngp_memory(NgpMemory::Work)[..8].to_vec();
        let epoch = s.ngp_debug_epoch();
        let in_flight = s.machine.sys.cpu.debug_fetch_in_flight();
        let (head, _) = s.machine.sys.cpu.debug_queue();
        let at = u64::from(head.wrapping_sub(0x4000) & 0xff_ffff);
        if at >= 4 {
            // The program counter left the aliased window, so nothing can alias.
            continue;
        }
        match s.ngp_debug_write(&[write(NgpMemory::Work, at, &[0x5a])]) {
            Ok(_) => {
                assert!(!in_flight, "edge {end}");
                admitted += 1;
            }
            Err(error) => {
                assert_eq!(error, NgpMutationError::Unavailable);
                assert!(in_flight, "edge {end}");
                assert_eq!(s.ngp_memory(NgpMemory::Work)[..8], before[..]);
                assert_eq!(s.ngp_debug_epoch(), epoch);
                refused += 1;
            }
        }
    }
    // A straight run of NOPs refills the queue on nearly every state, so the refusal path
    // is the one exercised here. The admitted path is covered by the boundary tests.
    assert!(refused > 0, "admitted {admitted}, refused {refused}");
}

#[test]
fn registers_poke_at_a_boundary_with_guest_masks_and_one_epoch() {
    let mut s = boundary(0x4000, &[0, 0, 0, 0]);
    assert!(s.ngp_debug_quiescent());
    let epoch = s.ngp_debug_epoch();
    let changes = s
        .ngp_debug_poke(&[
            (DebugRegister::Bank { bank: 1, reg: 2 }, 0xdead_beef),
            (DebugRegister::Index(3), 0x6000),
            (DebugRegister::FAlt, 0xff),
        ])
        .unwrap();
    assert_eq!(changes.len(), 3);
    assert_eq!(s.ngp_registers().banks[1][2], 0xdead_beef);
    assert_eq!(s.ngp_registers().index[3], 0x6000);
    assert_eq!(s.ngp_registers().f_alt, 0xd7);
    assert_eq!(s.ngp_debug_epoch(), epoch + 1);
    let sr = s.ngp_debug_poke(&[(DebugRegister::Sr, 0xffff)]).unwrap();
    assert_eq!(
        sr,
        [NgpRegisterChange {
            register: DebugRegister::Sr,
            before: 0xf800,
            after: 0xfbd7
        }]
    );
    let rfp = s.ngp_debug_poke(&[(DebugRegister::Rfp, 2)]).unwrap();
    assert_eq!(rfp[0].after, 2);
    assert_eq!(s.ngp_registers().bank(), 2);
    assert_eq!(s.ngp_registers().sr & !0x0300, 0xfbd7 & !0x0300);
}

#[test]
fn register_refusals_and_no_ops_change_and_count_nothing() {
    let mut s = boundary(0x4000, &[0, 0, 0, 0]);
    let epoch = s.ngp_debug_epoch();
    let before = *s.ngp_registers();
    for pokes in [
        &[(DebugRegister::Pc, 0x100_0000)][..],
        &[(DebugRegister::Rfp, 4)],
        &[(DebugRegister::Sr, 0x1_0000)],
        &[(DebugRegister::Index(4), 0)],
        &[(DebugRegister::Sr, 0), (DebugRegister::Rfp, 1)],
    ] {
        assert_eq!(
            s.ngp_debug_poke(pokes),
            Err(NgpMutationError::InvalidTarget)
        );
    }
    // The current value, and a value the mask turns into the current one, are no-ops.
    assert!(
        s.ngp_debug_poke(&[(DebugRegister::Pc, 0x4000), (DebugRegister::Sr, 0xf800)])
            .unwrap()
            .is_empty()
    );
    assert_eq!(*s.ngp_registers(), before);
    assert_eq!(s.ngp_debug_epoch(), epoch);
    // A no-op PC poke must not flush the queue: the four NOPs still run.
    run(&mut s, 200);
    assert!(s.ngp_registers().pc > 0x4000);
}

#[test]
fn a_pc_poke_runs_the_new_address_and_drops_the_old_queue() {
    let mut s = boundary(0x4000, &[0x68, 0xfe, 0, 0]);
    let code = [0xf1, 0x10, 0x40, 0x00, 0xaa, 0x68, 0xfe];
    s.ngp_debug_write(&[write(NgpMemory::Work, 0x100, &code)])
        .unwrap();
    s.ngp_debug_poke(&[(DebugRegister::Pc, 0x4100)]).unwrap();
    assert_eq!(s.ngp_debug_register(DebugRegister::Pc), 0x4100);
    run(&mut s, 4000);
    assert_eq!(s.ngp_peek(0x4010), 0xaa);
}

#[test]
fn registers_are_refused_wherever_instruction_work_is_outstanding() {
    let mut quiet = 0;
    for end in 1..400 {
        let mut s = fixture(Model::Ngpc);
        run(&mut s, end);
        let before = *s.ngp_registers();
        let epoch = s.ngp_debug_epoch();
        let result = s.ngp_debug_poke(&[(DebugRegister::Index(0), 0x1234)]);
        if s.ngp_debug_quiescent() {
            quiet += 1;
            assert!(result.is_ok(), "edge {end}");
        } else {
            assert_eq!(result, Err(NgpMutationError::Unavailable), "edge {end}");
            assert_eq!(*s.ngp_registers(), before);
            assert_eq!(s.ngp_debug_epoch(), epoch);
        }
    }
    let _ = quiet;
}
