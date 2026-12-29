// SPDX-License-Identifier: MPL-2.0
//! Native execution, W^X verification, `MXCSR`/`FPCR` preservation, and
//! `top_block::LockstepHarness` parity tests for `top-jit` (ADR-0095 §5).

#![deny(unsafe_code)]

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use top_block::{
    ArchStateSnapshot, BlockBudget, BlockExit, BusEvent, BusEventKind, FallbackReason,
    LockstepHarness, LockstepStep, LockstepSubject, StepTrace,
};
use top_jit::backend::NativeCompiler;
use top_jit::context::{BlockContext, ExitKind, HelperId, HelperTable, encode_fallback_reason};
use top_jit::ir::{Cond, IrBlock, IrBuilder, IrOp, Width};
use top_jit::ir_interp::{InterpOutcome, IrHelperHost, NoopHelperHost, interpret_block};
use top_jit::mem::{ArenaState, ExecError, ExecutableArena, MemError};
use top_jit::regalloc::TargetArch;
use top_time::Time;

/// Compiles `block` for the current host, executes it in a W^X arena, and
/// asserts bit-identical results against [`interpret_block`].
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
fn assert_native_matches_interp(
    block: &IrBlock,
    initial_guest: &[u8],
    remaining_cycles: u64,
    start_pc: u64,
) -> (InterpOutcome, Vec<u8>) {
    let mut interp_guest = initial_guest.to_vec();
    let mut noop = NoopHelperHost;
    let expected = interpret_block(
        block,
        &mut interp_guest,
        remaining_cycles,
        &mut noop,
        100_000,
    )
    .expect("IR interpreter");

    let compiler = NativeCompiler::host().expect("supported host CPU");
    let mut arena = ExecutableArena::new(64 * 1024).expect("allocate W^X arena");
    let handle = compiler
        .compile_into_arena(block, &mut arena)
        .expect("compile into arena");
    arena.seal().expect("seal RX");

    let mut native_guest = initial_guest.to_vec();
    let helpers = HelperTable::default();
    let mut ctx = BlockContext::new(
        native_guest.as_mut_ptr(),
        remaining_cycles,
        start_pc,
        &raw const helpers,
    );
    #[allow(unsafe_code)]
    // SAFETY: `handle` was compiled by `NativeCompiler::host()` into `arena`,
    // `native_guest` covers every guest-state offset accessed by `block`, and
    // `helpers` points to a valid `HelperTable`.
    let ret = unsafe { arena.execute(handle, &mut ctx) }.expect("execute native block");

    assert_eq!(ret, expected.exit_kind.as_u32(), "return code mismatch");
    assert_eq!(
        ctx.exit_code,
        expected.exit_kind.as_u32(),
        "exit_code mismatch"
    );
    assert_eq!(ctx.next_pc, expected.next_pc, "next_pc mismatch");
    assert_eq!(ctx.exit_aux, expected.exit_aux, "exit_aux mismatch");
    assert_eq!(
        ctx.remaining_cycles, expected.remaining_cycles,
        "remaining_cycles mismatch"
    );
    assert_eq!(
        ctx.cycles_consumed, expected.cycles_consumed,
        "cycles_consumed mismatch"
    );
    assert_eq!(
        ctx.instructions_retired, expected.instructions_retired,
        "instructions_retired mismatch"
    );
    assert_eq!(native_guest, interp_guest, "guest_state bytes diverged");

    (expected, native_guest)
}

#[test]
fn wx_arena_state_machine_and_handle_validation() {
    let Some(compiler) = NativeCompiler::host() else {
        return;
    };

    let mut b = IrBuilder::new();
    b.push(IrOp::Exit {
        kind: ExitKind::Branch,
        next_pc: 0x1000,
        aux: 0,
    });
    let block = b.build().unwrap();

    let mut arena = ExecutableArena::new(4096).expect("arena");
    assert_eq!(arena.state(), ArenaState::Writable);
    assert_eq!(arena.generation(), 1);

    let handle1 = compiler.compile_into_arena(&block, &mut arena).unwrap();

    let mut guest = [0u8; 64];
    let helpers = HelperTable::default();
    let mut ctx = BlockContext::new(guest.as_mut_ptr(), 10, 0, &raw const helpers);
    #[allow(unsafe_code)]
    // SAFETY: `handle1` was compiled by `NativeCompiler::host()`; arena is writable so
    // `execute` returns `Err(ArenaNotExecutable)` before branching.
    let res_writable = unsafe { arena.execute(handle1, &mut ctx) };
    assert_eq!(res_writable, Err(ExecError::ArenaNotExecutable));

    arena.seal().unwrap();
    assert_eq!(arena.state(), ArenaState::Executable);
    assert_eq!(
        arena.write_block(compiler.arch(), &[0x90]),
        Err(MemError::ArenaSealed)
    );
    #[allow(unsafe_code)]
    // SAFETY: `handle1` was compiled by `NativeCompiler::host()` into `arena` and
    // `ctx` points to valid `guest` and `helpers`.
    let res_ok = unsafe { arena.execute(handle1, &mut ctx) }.unwrap();
    assert_eq!(res_ok, ExitKind::Branch.as_u32());
    assert_eq!(ctx.next_pc, 0x1000);

    let mut other_arena = ExecutableArena::new(4096).expect("other arena");
    let foreign_handle = compiler
        .compile_into_arena(&block, &mut other_arena)
        .unwrap();
    #[allow(unsafe_code)]
    // SAFETY: Foreign handle is rejected by `arena_id` check before jumping.
    let res_foreign = unsafe { arena.execute(foreign_handle, &mut ctx) };
    assert_eq!(res_foreign, Err(ExecError::ForeignHandle));

    let wrong_arch = match compiler.arch() {
        TargetArch::X86_64 => TargetArch::AArch64,
        TargetArch::AArch64 => TargetArch::X86_64,
    };
    arena.reopen_for_write().unwrap();
    let wrong_handle = arena.write_block(wrong_arch, &[0, 0, 0, 0]).unwrap();
    let handle2 = compiler.compile_into_arena(&block, &mut arena).unwrap();
    arena.seal().unwrap();
    #[allow(unsafe_code)]
    // SAFETY: Cross-arch handle is rejected by `TargetArch::host()` check before jumping.
    let res_wrong_arch = unsafe { arena.execute(wrong_handle, &mut ctx) };
    assert_eq!(
        res_wrong_arch,
        Err(ExecError::ArchMismatch {
            compiled: wrong_arch,
            host: Some(compiler.arch()),
        })
    );
    #[allow(unsafe_code)]
    // SAFETY: Both handles were compiled by `NativeCompiler::host()` into `arena`
    // and `arena` is sealed RX.
    let (res1, res2) = unsafe {
        (
            arena.execute(handle1, &mut ctx),
            arena.execute(handle2, &mut ctx),
        )
    };
    assert_eq!(res1, Ok(ExitKind::Branch.as_u32()));
    assert_eq!(res2, Ok(ExitKind::Branch.as_u32()));

    arena.reset().unwrap();
    assert_eq!(arena.state(), ArenaState::Writable);
    assert_eq!(arena.used(), 0);
    assert_eq!(arena.generation(), 2);
    arena.seal().unwrap();
    #[allow(unsafe_code)]
    // SAFETY: Stale handle is rejected by generation check before jumping.
    let res_stale = unsafe { arena.execute(handle1, &mut ctx) };
    assert_eq!(res_stale, Err(ExecError::StaleHandle));
}

#[cfg(target_os = "linux")]
#[test]
fn linux_proc_maps_verifies_strict_wx_permissions() {
    use std::fs;

    let mut arena = ExecutableArena::new(64 * 1024).expect("allocate arena");
    let compiler = NativeCompiler::host().expect("host compiler");
    let mut b = IrBuilder::new();
    b.push(IrOp::Exit {
        kind: ExitKind::Branch,
        next_pc: 0,
        aux: 0,
    });
    let block = b.build().unwrap();
    let _ = compiler.compile_into_arena(&block, &mut arena).unwrap();

    arena.seal().unwrap();

    let maps = fs::read_to_string("/proc/self/maps").expect("read /proc/self/maps");
    let has_anon_rwx = maps.lines().any(|line| {
        let mut parts = line.split_whitespace();
        let _range = parts.next();
        let perms = parts.next().unwrap_or("");
        let _off = parts.next();
        let _dev = parts.next();
        let _inode = parts.next();
        let pathname = parts.next().unwrap_or("");
        perms == "rwxp" && pathname.is_empty()
    });
    assert!(
        !has_anon_rwx,
        "found forbidden anonymous rwxp mapping in /proc/self/maps"
    );

    arena.reopen_for_write().unwrap();
    arena.reset().unwrap();
    arena.seal().unwrap();
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
type BinOpCtor = fn(top_jit::VReg, top_jit::VReg, top_jit::VReg) -> IrOp;
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
type UnaryOpCtor = fn(top_jit::VReg, top_jit::VReg) -> IrOp;

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
fn emit_bin_ops(
    b: &mut IrBuilder,
    lhs: top_jit::VReg,
    rhs: top_jit::VReg,
    ops: &[(u32, BinOpCtor)],
) {
    for &(offset, make_op) in ops {
        let dst = b.vreg();
        b.push(make_op(dst, lhs, rhs));
        b.push(IrOp::StoreGuest64 { offset, src: dst });
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
fn emit_unary_ops(b: &mut IrBuilder, src: top_jit::VReg, ops: &[(u32, UnaryOpCtor)]) {
    for &(offset, make_op) in ops {
        let dst = b.vreg();
        b.push(make_op(dst, src));
        b.push(IrOp::StoreGuest64 { offset, src: dst });
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
const ARITH_BIN_OPS: &[(u32, BinOpCtor)] = &[
    (16, |dst, lhs, rhs| IrOp::Add {
        width: Width::W32,
        dst,
        lhs,
        rhs,
    }),
    (24, |dst, lhs, rhs| IrOp::Sub {
        width: Width::W32,
        dst,
        lhs,
        rhs,
    }),
    (32, |dst, lhs, rhs| IrOp::Mul {
        width: Width::W32,
        dst,
        lhs,
        rhs,
    }),
    (40, |dst, lhs, rhs| IrOp::Add {
        width: Width::W64,
        dst,
        lhs,
        rhs,
    }),
    (48, |dst, lhs, rhs| IrOp::Sub {
        width: Width::W64,
        dst,
        lhs,
        rhs,
    }),
    (56, |dst, lhs, rhs| IrOp::Mul {
        width: Width::W64,
        dst,
        lhs,
        rhs,
    }),
    (64, |dst, lhs, rhs| IrOp::And {
        width: Width::W64,
        dst,
        lhs,
        rhs,
    }),
    (72, |dst, lhs, rhs| IrOp::Or {
        width: Width::W32,
        dst,
        lhs,
        rhs,
    }),
    (80, |dst, lhs, rhs| IrOp::Xor {
        width: Width::W64,
        dst,
        lhs,
        rhs,
    }),
];

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
const ARITH_UNARY_OPS: &[(u32, UnaryOpCtor)] = &[
    (88, |dst, src| IrOp::Neg {
        width: Width::W32,
        dst,
        src,
    }),
    (96, |dst, src| IrOp::Neg {
        width: Width::W64,
        dst,
        src,
    }),
    (104, |dst, src| IrOp::Not {
        width: Width::W32,
        dst,
        src,
    }),
    (112, |dst, src| IrOp::Not {
        width: Width::W64,
        dst,
        src,
    }),
];

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn native_arithmetic_and_bitwise_match_interpreter() {
    let mut b = IrBuilder::new();
    let a = b.vreg();
    let c = b.vreg();
    b.push(IrOp::LoadGuest64 { dst: a, offset: 0 });
    b.push(IrOp::LoadGuest64 { dst: c, offset: 8 });
    emit_bin_ops(&mut b, a, c, ARITH_BIN_OPS);
    emit_unary_ops(&mut b, a, ARITH_UNARY_OPS);
    b.push(IrOp::SubCycles {
        cycles: 12,
        instructions: 13,
    });
    b.push(IrOp::Exit {
        kind: ExitKind::Branch,
        next_pc: 0x8C01_0080,
        aux: 0,
    });
    let block = b.build().unwrap();

    let mut guest = vec![0u8; 160];
    guest[0..8].copy_from_slice(&0xFEDC_BA98_8000_8080u64.to_le_bytes());
    guest[8..16].copy_from_slice(&0x1234_5678_9ABC_DEF1u64.to_le_bytes());

    let (outcome, _) = assert_native_matches_interp(&block, &guest, 100, 0x8C01_0000);
    assert_eq!(outcome.cycles_consumed, 12);
    assert_eq!(outcome.remaining_cycles, 88);
    assert_eq!(outcome.instructions_retired, 13);
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn native_shifts_and_extensions_match_interpreter() {
    let mut b = IrBuilder::new();
    let a = b.vreg();
    b.push(IrOp::LoadGuest64 { dst: a, offset: 0 });
    let sh_amt = b.const_u64(37); // &31 = 5, &63 = 37

    emit_bin_ops(
        &mut b,
        a,
        sh_amt,
        &[
            (16, |dst, src, amount| IrOp::Shl {
                width: Width::W32,
                dst,
                src,
                amount,
            }),
            (24, |dst, src, amount| IrOp::Lsr {
                width: Width::W32,
                dst,
                src,
                amount,
            }),
            (32, |dst, src, amount| IrOp::Asr {
                width: Width::W32,
                dst,
                src,
                amount,
            }),
            (40, |dst, src, amount| IrOp::Asr {
                width: Width::W64,
                dst,
                src,
                amount,
            }),
        ],
    );
    emit_unary_ops(
        &mut b,
        a,
        &[
            (48, |dst, src| IrOp::ShlImm {
                width: Width::W32,
                dst,
                src,
                amount: 0,
            }),
            (56, |dst, src| IrOp::LsrImm {
                width: Width::W64,
                dst,
                src,
                amount: 13,
            }),
            (64, |dst, src| IrOp::AsrImm {
                width: Width::W32,
                dst,
                src,
                amount: 7,
            }),
            (72, |dst, src| IrOp::Sext8 {
                width: Width::W32,
                dst,
                src,
            }),
            (80, |dst, src| IrOp::Sext8 {
                width: Width::W64,
                dst,
                src,
            }),
            (88, |dst, src| IrOp::Sext16 {
                width: Width::W32,
                dst,
                src,
            }),
            (96, |dst, src| IrOp::Sext16 {
                width: Width::W64,
                dst,
                src,
            }),
            (104, |dst, src| IrOp::Sext32 { dst, src }),
            (112, |dst, src| IrOp::Zext8 { dst, src }),
            (120, |dst, src| IrOp::Zext16 { dst, src }),
            (128, |dst, src| IrOp::Zext32 { dst, src }),
            (0x4004, |dst, src| IrOp::Mov {
                width: Width::W32,
                dst,
                src,
            }),
        ],
    );
    b.push(IrOp::Exit {
        kind: ExitKind::Branch,
        next_pc: 0x8C01_0100,
        aux: 0,
    });
    let block = b.build().unwrap();

    let mut guest = vec![0u8; 0x4100];
    guest[0..8].copy_from_slice(&0xFEDC_BA98_8000_8080u64.to_le_bytes());
    let _ = assert_native_matches_interp(&block, &guest, 50, 0x8C01_0000);
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn native_all_comparisons_and_selects_match_interpreter() {
    let all_conds = [
        Cond::Eq,
        Cond::Ne,
        Cond::Ult,
        Cond::Ule,
        Cond::Ugt,
        Cond::Uge,
        Cond::Slt,
        Cond::Sle,
        Cond::Sgt,
        Cond::Sge,
    ];

    let mut b = IrBuilder::new();
    let lhs = b.vreg();
    let rhs = b.vreg();
    b.push(IrOp::LoadGuest64 {
        dst: lhs,
        offset: 0,
    });
    b.push(IrOp::LoadGuest64 {
        dst: rhs,
        offset: 8,
    });
    let t_val = b.const_u64(0xAAAA_BBBB_CCCC_DDDD);
    let f_val = b.const_u64(0x1111_2222_3333_4444);

    let mut off = 16u32;
    for width in [Width::W32, Width::W64] {
        for cond in all_conds {
            let cmp_r = b.vreg();
            b.push(IrOp::Cmp {
                width,
                cond,
                dst: cmp_r,
                lhs,
                rhs,
            });
            b.push(IrOp::StoreGuest64 {
                offset: off,
                src: cmp_r,
            });
            off += 8;

            let sel_r = b.vreg();
            b.push(IrOp::Select {
                width,
                cond,
                dst: sel_r,
                lhs,
                rhs,
                if_true: t_val,
                if_false: f_val,
            });
            b.push(IrOp::StoreGuest64 {
                offset: off,
                src: sel_r,
            });
            off += 8;
        }
    }
    b.push(IrOp::Exit {
        kind: ExitKind::Branch,
        next_pc: 0x200,
        aux: 0,
    });
    let cmp_block = b.build().unwrap();

    for (x, y) in [
        (0xFFFF_FFFF_FFFF_FFFFu64, 1u64),
        (0x0000_0001_8000_0000u64, 0x0000_0000_7FFF_FFFFu64),
        (0x4242_4242_1234_5678u64, 0x9999_9999_1234_5678u64),
    ] {
        let mut guest = vec![0u8; 512];
        guest[0..8].copy_from_slice(&x.to_le_bytes());
        guest[8..16].copy_from_slice(&y.to_le_bytes());
        assert_native_matches_interp(&cmp_block, &guest, 50, 0x100);
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn native_loop_and_budget_exhaustion_match_interpreter() {
    let mut lb = IrBuilder::new();
    let acc = lb.vreg();
    let i = lb.vreg();
    lb.push(IrOp::LoadGuest32 {
        dst: acc,
        offset: 0,
    });
    lb.push(IrOp::LoadGuest32 { dst: i, offset: 4 });
    let one = lb.const_u32(1);
    let limit = lb.const_u32(100);
    let loop_hdr = lb.label();
    lb.bind_label(loop_hdr);
    lb.push(IrOp::CheckBudget {
        min_cycles: 3,
        exit_pc: 0x4000,
    });
    lb.push(IrOp::SubCycles {
        cycles: 3,
        instructions: 2,
    });
    lb.push(IrOp::Add {
        width: Width::W32,
        dst: acc,
        lhs: acc,
        rhs: i,
    });
    lb.push(IrOp::Add {
        width: Width::W32,
        dst: i,
        lhs: i,
        rhs: one,
    });
    lb.push(IrOp::StoreGuest32 {
        offset: 0,
        src: acc,
    });
    lb.push(IrOp::StoreGuest32 { offset: 4, src: i });
    lb.push(IrOp::CondBranch {
        width: Width::W32,
        cond: Cond::Ult,
        lhs: i,
        rhs: limit,
        target: loop_hdr,
    });
    lb.push(IrOp::Exit {
        kind: ExitKind::Branch,
        next_pc: 0x4020,
        aux: 0,
    });
    let loop_block = lb.build().unwrap();

    let (out_exhaust, _) = assert_native_matches_interp(&loop_block, &[0u8; 16], 20, 0x4000);
    assert_eq!(out_exhaust.exit_kind, ExitKind::BudgetExhausted);
    assert_eq!(out_exhaust.cycles_consumed, 18);
    assert_eq!(out_exhaust.remaining_cycles, 2);
    assert_eq!(out_exhaust.instructions_retired, 12);

    let (out_done, _) = assert_native_matches_interp(&loop_block, &[0u8; 16], 500, 0x4000);
    assert_eq!(out_done.exit_kind, ExitKind::Branch);
    assert_eq!(out_done.cycles_consumed, 300);
    assert_eq!(out_done.remaining_cycles, 200);
    assert_eq!(out_done.next_pc, 0x4020);
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[repr(C)]
struct HelperLog {
    calls: u32,
    last_a0: u64,
    last_a1: u64,
    last_a2: u64,
    observed_cycles: u64,
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
struct InterpLogHost {
    calls: u32,
    observed_cycles: u64,
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
impl IrHelperHost for InterpLogHost {
    fn call(
        &mut self,
        id: HelperId,
        _guest_state: &mut [u8],
        remaining_cycles: &mut u64,
        a0: u64,
        a1: u64,
        a2: u64,
    ) -> u64 {
        assert_eq!(id, HelperId::BusRead);
        self.calls += 1;
        self.observed_cycles = *remaining_cycles;
        *remaining_cycles = remaining_cycles.saturating_sub(2);
        a0.wrapping_mul(3).wrapping_add(a1 ^ a2)
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[allow(unsafe_code)]
unsafe extern "C" fn test_bus_helper(ctx: *mut BlockContext, a0: u64, a1: u64, a2: u64) -> u64 {
    // SAFETY: `ctx` and `helpers->user_data` point to a live, aligned `HelperLog`.
    unsafe {
        let c = &mut *ctx;
        let tbl = &*c.helpers;
        let log = &mut *tbl.user_data.cast::<HelperLog>();
        log.calls += 1;
        log.last_a0 = a0;
        log.last_a1 = a1;
        log.last_a2 = a2;
        log.observed_cycles = c.remaining_cycles;
        c.remaining_cycles = c.remaining_cycles.saturating_sub(2);
        a0.wrapping_mul(3).wrapping_add(a1 ^ a2)
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn native_spills_and_helper_calls_round_trip() {
    let mut b = IrBuilder::new();
    let mut live = Vec::new();
    for k in 0..20u64 {
        live.push(b.const_u64(0x100 + k * 7));
    }
    b.push(IrOp::SubCycles {
        cycles: 5,
        instructions: 3,
    });
    let ret = b.vreg();
    b.push(IrOp::CallHelper {
        helper: HelperId::BusRead,
        dst: Some(ret),
        args: [live[0], live[1], live[2]],
    });
    let mut sum = ret;
    for &v in &live {
        let next = b.vreg();
        b.push(IrOp::Add {
            width: Width::W64,
            dst: next,
            lhs: sum,
            rhs: v,
        });
        sum = next;
    }
    b.push(IrOp::StoreGuest64 {
        offset: 0,
        src: sum,
    });
    b.push(IrOp::ExitDynamic {
        kind: ExitKind::Branch,
        next_pc: sum,
        aux: 0xBEEF,
    });
    let block = b.build().unwrap();

    let mut interp_guest = [0u8; 32];
    let mut interp_host = InterpLogHost {
        calls: 0,
        observed_cycles: 0,
    };
    let expected =
        interpret_block(&block, &mut interp_guest, 50, &mut interp_host, 10_000).unwrap();

    let compiler = NativeCompiler::host().unwrap();
    let artifact = compiler.compile(&block).unwrap();
    assert!(
        artifact.plan.spill_slots > 0,
        "expected spills for 20 call-crossing vregs"
    );

    let mut arena = ExecutableArena::new(64 * 1024).unwrap();
    let handle = arena.write_block(artifact.arch, &artifact.bytes).unwrap();
    arena.seal().unwrap();

    let mut log = HelperLog {
        calls: 0,
        last_a0: 0,
        last_a1: 0,
        last_a2: 0,
        observed_cycles: 0,
    };
    let helpers = HelperTable::new((&raw mut log).cast::<u8>())
        .with_helper(HelperId::BusRead, test_bus_helper);
    let mut native_guest = [0u8; 32];
    let mut ctx = BlockContext::new(native_guest.as_mut_ptr(), 50, 0, &raw const helpers);
    #[allow(unsafe_code)]
    // SAFETY: `handle` contains host-compiled code from `NativeCompiler::host()`,
    // `native_guest` covers offset 0..8, and `helpers` points to live `HelperLog`.
    let rc = unsafe { arena.execute(handle, &mut ctx) }.unwrap();

    assert_eq!(rc, ExitKind::Branch.as_u32());
    assert_eq!(log.calls, 1);
    assert_eq!(log.observed_cycles, 45);
    assert_eq!(interp_host.observed_cycles, 45);
    assert_eq!(ctx.remaining_cycles, expected.remaining_cycles);
    assert_eq!(ctx.remaining_cycles, 43);
    assert_eq!(ctx.next_pc, expected.next_pc);
    assert_eq!(ctx.exit_aux, 0xBEEF);
    assert_eq!(native_guest, interp_guest);
}

#[cfg(target_arch = "x86_64")]
#[test]
#[allow(unsafe_code)]
fn x64_preserves_mxcsr_across_compiled_execution() {
    fn read_mxcsr() -> u32 {
        let mut mxcsr = 0u32;
        // SAFETY: `stmxcsr` stores the architectural MXCSR register into a stack u32.
        unsafe {
            core::arch::asm!("stmxcsr [{}]", in(reg) &raw mut mxcsr, options(nostack, preserves_flags));
        }
        mxcsr
    }

    let mut b = IrBuilder::new();
    let a = b.const_u64(0x1234_5678_9ABC_DEF0);
    let c = b.const_u64(0x0FED_CBA9_8765_4321);
    let d = b.vreg();
    b.push(IrOp::Mul {
        width: Width::W64,
        dst: d,
        lhs: a,
        rhs: c,
    });
    b.push(IrOp::StoreGuest64 { offset: 0, src: d });
    b.push(IrOp::Exit {
        kind: ExitKind::Branch,
        next_pc: 0x10,
        aux: 0,
    });
    let block = b.build().unwrap();

    let before = read_mxcsr();
    let _ = assert_native_matches_interp(&block, &[0u8; 16], 10, 0);
    let after = read_mxcsr();
    assert_eq!(
        before, after,
        "compiled x86-64 block must never alter MXCSR"
    );
}

#[cfg(target_arch = "aarch64")]
#[test]
#[allow(unsafe_code)]
fn a64_preserves_fpcr_across_compiled_execution() {
    fn read_fpcr() -> u64 {
        let fpcr: u64;
        // SAFETY: `mrs x, fpcr` is an EL0 read of the floating-point control register.
        unsafe {
            core::arch::asm!("mrs {}, fpcr", out(reg) fpcr, options(nomem, nostack, preserves_flags));
        }
        fpcr
    }

    let mut b = IrBuilder::new();
    let a = b.const_u64(0x1234_5678_9ABC_DEF0);
    let c = b.const_u64(0x0FED_CBA9_8765_4321);
    let d = b.vreg();
    b.push(IrOp::Mul {
        width: Width::W64,
        dst: d,
        lhs: a,
        rhs: c,
    });
    b.push(IrOp::StoreGuest64 { offset: 0, src: d });
    b.push(IrOp::Exit {
        kind: ExitKind::Branch,
        next_pc: 0x10,
        aux: 0,
    });
    let block = b.build().unwrap();

    let before = read_fpcr();
    let _ = assert_native_matches_interp(&block, &[0u8; 16], 10, 0);
    let after = read_fpcr();
    assert_eq!(before, after, "compiled ARM64 block must never alter FPCR");
}

// ---------------------------------------------------------------------------
// Multi-block Foundation B LockstepHarness fixture
// ---------------------------------------------------------------------------

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
mod lockstep_fixture {
    use super::*;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub(super) struct MiniGuest {
        pub(super) r: [u32; 4],
    }

    pub(super) struct BusState {
        pub(super) mem: BTreeMap<u64, u32>,
        pub(super) events: Vec<BusEvent>,
        pub(super) base_cycle: u64,
        pub(super) budget_start_cycles: u64,
    }

    impl BusState {
        pub(super) fn new() -> Self {
            Self {
                mem: BTreeMap::new(),
                events: Vec::new(),
                base_cycle: 0,
                budget_start_cycles: 0,
            }
        }

        pub(super) fn on_read(&mut self, remaining_cycles: u64, addr: u64, width: u64) -> u64 {
            let v = self.mem.get(&addr).copied().unwrap_or(0);
            let cycle = self.base_cycle + (self.budget_start_cycles - remaining_cycles);
            #[expect(clippy::cast_possible_truncation, reason = "bus width fits in u8")]
            let w = width as u8;
            self.events.push(BusEvent {
                cycle,
                kind: BusEventKind::Read,
                address: addr,
                width: w,
                value: u64::from(v),
            });
            u64::from(v)
        }

        pub(super) fn on_write(
            &mut self,
            remaining_cycles: u64,
            addr: u64,
            value: u64,
            width: u64,
        ) {
            #[expect(clippy::cast_possible_truncation, reason = "32-bit guest bus write")]
            let v32 = value as u32;
            self.mem.insert(addr, v32);
            let cycle = self.base_cycle + (self.budget_start_cycles - remaining_cycles);
            #[expect(clippy::cast_possible_truncation, reason = "bus width fits in u8")]
            let w = width as u8;
            self.events.push(BusEvent {
                cycle,
                kind: BusEventKind::Write,
                address: addr,
                width: w,
                value: u64::from(v32),
            });
        }
    }

    impl IrHelperHost for BusState {
        fn call(
            &mut self,
            id: HelperId,
            _guest_state: &mut [u8],
            remaining_cycles: &mut u64,
            a0: u64,
            a1: u64,
            a2: u64,
        ) -> u64 {
            match id {
                HelperId::BusRead => self.on_read(*remaining_cycles, a0, a1),
                HelperId::BusWrite => {
                    self.on_write(*remaining_cycles, a0, a1, a2);
                    0
                }
                _ => 0,
            }
        }
    }

    #[allow(unsafe_code)]
    unsafe extern "C" fn native_bus_read(
        ctx: *mut BlockContext,
        addr: u64,
        width: u64,
        _a2: u64,
    ) -> u64 {
        // SAFETY: `ctx` and `helpers->user_data` point to a live, aligned `BusState`.
        unsafe {
            let c = &*ctx;
            let tbl = &*c.helpers;
            #[expect(
                clippy::cast_ptr_alignment,
                reason = "user_data was created from &raw mut BusState"
            )]
            let bus = &mut *tbl.user_data.cast::<BusState>();
            bus.on_read(c.remaining_cycles, addr, width)
        }
    }

    #[allow(unsafe_code)]
    unsafe extern "C" fn native_bus_write(
        ctx: *mut BlockContext,
        addr: u64,
        value: u64,
        width: u64,
    ) -> u64 {
        // SAFETY: `ctx` and `helpers->user_data` point to a live, aligned `BusState`.
        unsafe {
            let c = &*ctx;
            let tbl = &*c.helpers;
            #[expect(
                clippy::cast_ptr_alignment,
                reason = "user_data was created from &raw mut BusState"
            )]
            let bus = &mut *tbl.user_data.cast::<BusState>();
            bus.on_write(c.remaining_cycles, addr, value, width);
            0
        }
    }

    fn build_block_0() -> IrBlock {
        let mut b = IrBuilder::new();
        b.push(IrOp::CheckBudget {
            min_cycles: 4,
            exit_pc: 0x1000,
        });
        let r0 = b.vreg();
        let five = b.const_u32(5);
        b.push(IrOp::LoadGuest32 { dst: r0, offset: 0 });
        b.push(IrOp::Add {
            width: Width::W32,
            dst: r0,
            lhs: r0,
            rhs: five,
        });
        b.push(IrOp::StoreGuest32 { offset: 0, src: r0 });
        let addr = b.const_u64(0x2000);
        let w4 = b.const_u64(4);
        b.push(IrOp::CallHelper {
            helper: HelperId::BusWrite,
            dst: None,
            args: [addr, r0, w4],
        });
        b.push(IrOp::SubCycles {
            cycles: 4,
            instructions: 2,
        });
        b.push(IrOp::Exit {
            kind: ExitKind::Branch,
            next_pc: 0x1010,
            aux: 0,
        });
        b.build().unwrap()
    }

    fn build_block_1() -> IrBlock {
        let mut b = IrBuilder::new();
        b.push(IrOp::CheckBudget {
            min_cycles: 5,
            exit_pc: 0x1010,
        });
        let addr = b.const_u64(0x2000);
        let w4 = b.const_u64(4);
        let zero = b.const_u64(0);
        let val = b.vreg();
        b.push(IrOp::CallHelper {
            helper: HelperId::BusRead,
            dst: Some(val),
            args: [addr, w4, zero],
        });
        let r1 = b.vreg();
        let r2 = b.vreg();
        let one = b.const_u32(1);
        let three = b.const_u32(3);
        b.push(IrOp::LoadGuest32 { dst: r1, offset: 4 });
        b.push(IrOp::LoadGuest32 { dst: r2, offset: 8 });
        b.push(IrOp::Add {
            width: Width::W32,
            dst: r1,
            lhs: r1,
            rhs: val,
        });
        b.push(IrOp::Add {
            width: Width::W32,
            dst: r2,
            lhs: r2,
            rhs: one,
        });
        b.push(IrOp::StoreGuest32 { offset: 4, src: r1 });
        b.push(IrOp::StoreGuest32 { offset: 8, src: r2 });
        b.push(IrOp::SubCycles {
            cycles: 5,
            instructions: 3,
        });
        let pc_loop = b.const_u64(0x1000);
        let pc_done = b.const_u64(0x1020);
        let next = b.vreg();
        b.push(IrOp::Select {
            width: Width::W32,
            cond: Cond::Ult,
            dst: next,
            lhs: r2,
            rhs: three,
            if_true: pc_loop,
            if_false: pc_done,
        });
        b.push(IrOp::ExitDynamic {
            kind: ExitKind::Branch,
            next_pc: next,
            aux: 0,
        });
        b.build().unwrap()
    }

    fn build_block_2() -> IrBlock {
        let mut b = IrBuilder::new();
        b.push(IrOp::CheckBudget {
            min_cycles: 3,
            exit_pc: 0x1020,
        });
        let r1 = b.vreg();
        let mask = b.const_u32(0xA5A5);
        let r3 = b.vreg();
        let z0 = b.const_u32(0);
        b.push(IrOp::LoadGuest32 { dst: r1, offset: 4 });
        b.push(IrOp::Xor {
            width: Width::W32,
            dst: r3,
            lhs: r1,
            rhs: mask,
        });
        b.push(IrOp::ShlImm {
            width: Width::W32,
            dst: r3,
            src: r3,
            amount: 1,
        });
        b.push(IrOp::StoreGuest32 {
            offset: 12,
            src: r3,
        });
        b.push(IrOp::StoreGuest32 { offset: 8, src: z0 });
        b.push(IrOp::SubCycles {
            cycles: 3,
            instructions: 2,
        });
        b.push(IrOp::Exit {
            kind: ExitKind::Branch,
            next_pc: 0x1000,
            aux: 0,
        });
        b.build().unwrap()
    }

    pub(super) fn build_program() -> BTreeMap<u64, IrBlock> {
        let mut blocks = BTreeMap::new();
        blocks.insert(0x1000, build_block_0());
        blocks.insert(0x1010, build_block_1());
        blocks.insert(0x1020, build_block_2());
        blocks
    }

    fn guest_to_bytes(g: &MiniGuest) -> [u8; 16] {
        let mut out = [0u8; 16];
        for i in 0..4 {
            out[i * 4..(i + 1) * 4].copy_from_slice(&g.r[i].to_le_bytes());
        }
        out
    }

    fn bytes_to_guest(g: &mut MiniGuest, bytes: &[u8; 16]) {
        for i in 0..4 {
            g.r[i] = u32::from_le_bytes([
                bytes[i * 4],
                bytes[i * 4 + 1],
                bytes[i * 4 + 2],
                bytes[i * 4 + 3],
            ]);
        }
    }

    fn make_snapshot(pc: u64, cycles: u64, time: Time, guest: &MiniGuest) -> ArchStateSnapshot {
        ArchStateSnapshot::new(pc, cycles, time)
            .with_reg("r0", u64::from(guest.r[0]))
            .with_reg("r1", u64::from(guest.r[1]))
            .with_reg("r2", u64::from(guest.r[2]))
            .with_reg("r3", u64::from(guest.r[3]))
    }

    pub(super) struct IrInterpSubject {
        program: BTreeMap<u64, IrBlock>,
        guest: MiniGuest,
        bus: BusState,
        pc: u64,
        cycles: u64,
        time: Time,
    }

    impl IrInterpSubject {
        pub(super) fn new(program: BTreeMap<u64, IrBlock>) -> Self {
            Self {
                program,
                guest: MiniGuest::default(),
                bus: BusState::new(),
                pc: 0x1000,
                cycles: 0,
                time: Time::dc(0),
            }
        }
    }

    impl LockstepSubject for IrInterpSubject {
        type Input = u32;
        type Error = String;

        fn apply_input(&mut self, input: u32) {
            self.guest.r[0] = self.guest.r[0].wrapping_add(input);
        }

        fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
            self.bus.events.clear();
            let mut rem = budget.max_cycles;
            let mut consumed = 0u64;
            while rem > 0 {
                let block = self
                    .program
                    .get(&self.pc)
                    .ok_or_else(|| "bad pc".to_owned())?;
                self.bus.base_cycle = self.cycles + consumed;
                self.bus.budget_start_cycles = rem;
                let mut raw = guest_to_bytes(&self.guest);
                let out = interpret_block(block, &mut raw, rem, &mut self.bus, 10_000)
                    .map_err(|e| e.to_string())?;
                bytes_to_guest(&mut self.guest, &raw);
                self.pc = out.next_pc;
                consumed += out.cycles_consumed;
                rem = out.remaining_cycles;
                if out.exit_kind == ExitKind::BudgetExhausted {
                    break;
                }
            }
            self.cycles += consumed;
            self.time = budget.end_time(consumed).map_err(|e| format!("{e:?}"))?;
            let mut trace = StepTrace::from_snapshot(self.snapshot());
            trace.bus_events = core::mem::take(&mut self.bus.events);
            Ok(trace)
        }

        fn snapshot(&self) -> ArchStateSnapshot {
            make_snapshot(self.pc, self.cycles, self.time, &self.guest)
        }
    }

    pub(super) struct NativeJitSubject {
        program: BTreeMap<u64, IrBlock>,
        handles: BTreeMap<u64, top_jit::CompiledBlockHandle>,
        arena: ExecutableArena,
        fallback_handle: top_jit::CompiledBlockHandle,
        guest: MiniGuest,
        bus: BusState,
        pc: u64,
        cycles: u64,
        time: Time,
        forced_fallback: Option<FallbackReason>,
    }

    impl NativeJitSubject {
        pub(super) fn new(program: BTreeMap<u64, IrBlock>) -> Self {
            let compiler = NativeCompiler::host().expect("supported host");
            let mut arena = ExecutableArena::new(128 * 1024).expect("W^X arena");
            let mut handles = BTreeMap::new();
            for (&pc, block) in &program {
                let h = compiler.compile_into_arena(block, &mut arena).unwrap();
                handles.insert(pc, h);
            }
            let mut fb = IrBuilder::new();
            fb.push(IrOp::Exit {
                kind: ExitKind::FallbackToExact,
                next_pc: 0,
                aux: encode_fallback_reason(FallbackReason::ForcedByTest),
            });
            let fallback_handle = compiler
                .compile_into_arena(&fb.build().unwrap(), &mut arena)
                .unwrap();
            arena.seal().expect("seal RX");

            Self {
                program,
                handles,
                arena,
                fallback_handle,
                guest: MiniGuest::default(),
                bus: BusState::new(),
                pc: 0x1000,
                cycles: 0,
                time: Time::dc(0),
                forced_fallback: None,
            }
        }
    }

    impl LockstepSubject for NativeJitSubject {
        type Input = u32;
        type Error = String;

        fn apply_input(&mut self, input: u32) {
            self.guest.r[0] = self.guest.r[0].wrapping_add(input);
        }

        fn set_forced_fallback(&mut self, reason: Option<FallbackReason>) {
            self.forced_fallback = reason;
        }

        fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
            self.bus.events.clear();
            let mut trace_fallbacks = Vec::new();
            let mut rem = budget.max_cycles;
            let mut consumed = 0u64;

            while rem > 0 {
                if let Some(reason) = self.forced_fallback.take() {
                    let mut raw = guest_to_bytes(&self.guest);
                    let helpers = HelperTable::default();
                    let mut ctx =
                        BlockContext::new(raw.as_mut_ptr(), rem, self.pc, &raw const helpers);
                    #[allow(unsafe_code)]
                    // SAFETY: `fallback_handle` was compiled by `NativeCompiler::host()` into
                    // `self.arena` and `ctx` points to live `raw` and `helpers`.
                    let _ = unsafe { self.arena.execute(self.fallback_handle, &mut ctx) }
                        .map_err(|e| e.to_string())?;
                    assert_eq!(ctx.cycles_consumed, 0);
                    assert_eq!(ctx.instructions_retired, 0);
                    assert_eq!(
                        ctx.decode_exit(),
                        Some(BlockExit::FallbackToExact(FallbackReason::ForcedByTest))
                    );
                    trace_fallbacks.push(reason);

                    let block = self
                        .program
                        .get(&self.pc)
                        .ok_or_else(|| "bad pc".to_owned())?;
                    self.bus.base_cycle = self.cycles + consumed;
                    self.bus.budget_start_cycles = rem;
                    let out = interpret_block(block, &mut raw, rem, &mut self.bus, 10_000)
                        .map_err(|e| e.to_string())?;
                    bytes_to_guest(&mut self.guest, &raw);
                    self.pc = out.next_pc;
                    consumed += out.cycles_consumed;
                    rem = out.remaining_cycles;
                    if out.exit_kind == ExitKind::BudgetExhausted {
                        break;
                    }
                    continue;
                }

                let handle = *self
                    .handles
                    .get(&self.pc)
                    .ok_or_else(|| "bad pc".to_owned())?;
                self.bus.base_cycle = self.cycles + consumed;
                self.bus.budget_start_cycles = rem;
                let mut raw = guest_to_bytes(&self.guest);
                let helpers = HelperTable::new((&raw mut self.bus).cast::<u8>())
                    .with_helper(HelperId::BusRead, native_bus_read)
                    .with_helper(HelperId::BusWrite, native_bus_write);
                let mut ctx = BlockContext::new(raw.as_mut_ptr(), rem, self.pc, &raw const helpers);
                #[allow(unsafe_code)]
                // SAFETY: `handle` was compiled by `NativeCompiler::host()` into `self.arena`,
                // `raw` covers guest offsets 0..16, and `helpers` points to live `self.bus`.
                let rc =
                    unsafe { self.arena.execute(handle, &mut ctx) }.map_err(|e| e.to_string())?;
                bytes_to_guest(&mut self.guest, &raw);
                self.pc = ctx.next_pc;
                consumed += ctx.cycles_consumed;
                rem = ctx.remaining_cycles;
                if ExitKind::from_u32(rc) == Some(ExitKind::BudgetExhausted) {
                    break;
                }
            }

            self.cycles += consumed;
            self.time = budget.end_time(consumed).map_err(|e| format!("{e:?}"))?;
            let mut trace = StepTrace::from_snapshot(self.snapshot());
            trace.bus_events = core::mem::take(&mut self.bus.events);
            for r in trace_fallbacks {
                trace.record_fallback(r);
            }
            Ok(trace)
        }

        fn snapshot(&self) -> ArchStateSnapshot {
            make_snapshot(self.pc, self.cycles, self.time, &self.guest)
        }
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn multi_block_lockstep_ir_interpreter_vs_native_jit() {
    let program = lockstep_fixture::build_program();
    let exact = lockstep_fixture::IrInterpSubject::new(program.clone());
    let play = lockstep_fixture::NativeJitSubject::new(program);

    let mut harness = LockstepHarness::new(exact, play, NonZeroU64::new(10).unwrap());
    let script = [
        LockstepStep::new(11, 32).with_input(1),
        LockstepStep::new(20, 32).with_forced_fallback(FallbackReason::ForcedByTest),
        LockstepStep::new(35, 64).with_input(7),
        LockstepStep::new(50, 64),
    ];

    let summary = harness
        .run_script(&script)
        .expect("native JIT must match IR interpreter bit-for-bit in lockstep");
    assert_eq!(summary.steps_verified, 4);
    assert_eq!(summary.play_fallbacks, 1);
    assert!(summary.total_bus_events > 10);
    assert!(summary.final_cycle > 80);
}
