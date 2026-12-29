// SPDX-License-Identifier: MPL-2.0
//! Cross-platform encoder, register-allocation, and determinism tests for both
//! x86-64 (`K-04`) and ARM64 (`K-05`) back-ends.
//!
//! Runs unconditionally on every host architecture (x86-64, ARM64, Linux,
//! macOS, Windows).

use top_jit::aarch64::{A64Assembler, A64Cond, A64Reg, compile_aarch64};
use top_jit::backend::EmitError;
use top_jit::context::{ExitKind, HelperId};
use top_jit::ir::{IrBuilder, IrOp, LabelId, Width};
use top_jit::regalloc::{TargetArch, X64Abi};
use top_jit::x86_64::{X64Assembler, X64Cond, X64Reg, compile_x86_64};

fn decode_u32_le(bytes: &[u8]) -> Vec<u32> {
    assert_eq!(bytes.len() % 4, 0, "A64 code must be 4-byte aligned");
    bytes
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

#[test]
fn x64_exact_machine_code_bytes() {
    let mut asm = X64Assembler::new();
    // push rbp; mov rbp, rsp; push r12; push r13
    asm.push(X64Reg::Rbp);
    asm.mov_rr(Width::W64, X64Reg::Rbp, X64Reg::Rsp);
    asm.push(X64Reg::R12);
    asm.push(X64Reg::R13);
    // mov r10, [r12] (SIB mandatory for r12!)
    asm.load_mem(Width::W64, X64Reg::R10, X64Reg::R12, 0);
    // mov r13, [r12 + 8]
    asm.load_mem(Width::W64, X64Reg::R13, X64Reg::R12, 8);
    // mov rax, [rsp + 32] (SIB mandatory for rsp!)
    asm.load_mem(Width::W64, X64Reg::Rax, X64Reg::Rsp, 32);
    // mov rax, [r13 + 0] (disp8=0 mandatory for r13/rbp!)
    asm.load_mem(Width::W64, X64Reg::Rax, X64Reg::R13, 0);
    // mov eax, [r10 + 0x100]
    asm.load_mem(Width::W32, X64Reg::Rax, X64Reg::R10, 0x100);
    // movabs rax, 0x1122334455667788
    asm.mov_imm64(X64Reg::Rax, 0x1122_3344_5566_7788);
    // xor eax, eax (imm 0)
    asm.mov_imm64(X64Reg::Rax, 0);
    // movzx eax, sil (REX 0x40 mandatory for sil!)
    asm.movzx_r32_r8(X64Reg::Rax, X64Reg::Rsi);
    // movsxd rax, eax
    asm.movsxd(X64Reg::Rax, X64Reg::Rax);
    // imul rax, rdx
    asm.imul_rr(Width::W64, X64Reg::Rax, X64Reg::Rdx);
    // shl rax, cl
    asm.shl_cl(Width::W64, X64Reg::Rax);
    // sar eax, 5
    asm.sar_imm(Width::W32, X64Reg::Rax, 5);
    // setl al; cmovge r10, r11; call rax; ret
    asm.setcc(X64Cond::L, X64Reg::Rax);
    asm.cmovcc_r64(X64Cond::Ge, X64Reg::R10, X64Reg::R11);
    asm.call_reg(X64Reg::Rax);
    asm.ret();

    let bytes = asm.finish().expect("x64 finish");
    let expected: &[u8] = &[
        0x55, // push rbp
        0x48, 0x89, 0xE5, // mov rbp, rsp
        0x41, 0x54, // push r12
        0x41, 0x55, // push r13
        0x4D, 0x8B, 0x14, 0x24, // mov r10, [r12]
        0x4D, 0x8B, 0x6C, 0x24, 0x08, // mov r13, [r12 + 8]
        0x48, 0x8B, 0x44, 0x24, 0x20, // mov rax, [rsp + 32]
        0x49, 0x8B, 0x45, 0x00, // mov rax, [r13 + 0]
        0x41, 0x8B, 0x82, 0x00, 0x01, 0x00, 0x00, // mov eax, [r10 + 0x100]
        0x48, 0xB8, 0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11, // movabs rax, ...
        0x31, 0xC0, // xor eax, eax
        0x40, 0x0F, 0xB6, 0xC6, // movzx eax, sil
        0x48, 0x63, 0xC0, // movsxd rax, eax
        0x48, 0x0F, 0xAF, 0xC2, // imul rax, rdx
        0x48, 0xD3, 0xE0, // shl rax, cl
        0xC1, 0xF8, 0x05, // sar eax, 5
        0x0F, 0x9C, 0xC0, // setl al
        0x4D, 0x0F, 0x4D, 0xD3, // cmovge r10, r11
        0xFF, 0xD0, // call rax
        0xC3, // ret
    ];
    assert_eq!(bytes, expected);
}

#[test]
fn x64_label_patching_and_errors() {
    let mut asm = X64Assembler::new();
    let l_fwd = LabelId(0);
    let l_back = LabelId(1);
    asm.bind_label(l_back).unwrap();
    asm.jcc(X64Cond::E, l_fwd); // 6 bytes: 0F 84 rel32 (next_ip = 6)
    asm.jmp(l_back); // 5 bytes: E9 rel32 (next_ip = 11, target = 0 -> rel32 = -11)
    asm.bind_label(l_fwd).unwrap(); // offset 11 -> jcc rel32 = 11 - 6 = 5
    asm.ret();

    let bytes = asm.finish().unwrap();
    let mut expected = Vec::new();
    expected.extend_from_slice(&[0x0F, 0x84]);
    expected.extend_from_slice(&5i32.to_le_bytes());
    expected.push(0xE9);
    expected.extend_from_slice(&(-11i32).to_le_bytes());
    expected.push(0xC3);
    assert_eq!(bytes, expected);

    // Duplicate label rejected.
    let mut dup = X64Assembler::new();
    dup.bind_label(LabelId(0)).unwrap();
    assert_eq!(
        dup.bind_label(LabelId(0)),
        Err(EmitError::DuplicateLabel(LabelId(0)))
    );

    // Undefined label rejected.
    let mut undef = X64Assembler::new();
    undef.jmp(LabelId(42));
    assert_eq!(undef.finish(), Err(EmitError::UndefinedLabel(LabelId(42))));
}

#[test]
fn a64_exact_machine_code_words() {
    let mut asm = A64Assembler::new();
    // SUB SP, SP, #32 -> 0xD100_83FF
    asm.sub_imm12(Width::W64, A64Reg::SpOrZr, A64Reg::SpOrZr, 32)
        .unwrap();
    // STP X29, X30, [SP, #0] -> 0xA900_7BFD
    asm.stp_x(A64Reg::X29, A64Reg::X30, A64Reg::SpOrZr, 0)
        .unwrap();
    // MOV X29, SP -> 0x9100_03FD
    asm.mov_from_sp(A64Reg::X29);
    // MOV X0, X1 -> 0xAA01_03E0
    asm.mov_rr(Width::W64, A64Reg::X0, A64Reg::X1);
    // MOVZ X0, #0x1234 -> 0xD282_4680
    asm.movz(Width::W64, A64Reg::X0, 0x1234, 0);
    // MOVK X0, #0x5678, LSL #16 -> 0xF2AA_CF00
    asm.movk(Width::W64, A64Reg::X0, 0x5678, 1);
    // MUL X0, X1, X2 -> 0x9B02_7C20
    asm.mul_rr(Width::W64, A64Reg::X0, A64Reg::X1, A64Reg::X2);
    // UXTB W0, W1 -> 0x5300_1C20
    asm.uxtb(A64Reg::X0, A64Reg::X1);
    // SXTW X0, W1 -> 0x9340_7C20
    asm.sxtw(A64Reg::X0, A64Reg::X1);
    // LSL W0, W1, #4 -> 0x531C_6C20
    asm.lsl_imm(Width::W32, A64Reg::X0, A64Reg::X1, 4);
    // LSR X0, X1, #4 -> 0xD344_FC20
    asm.lsr_imm(Width::W64, A64Reg::X0, A64Reg::X1, 4);
    // ASR X0, X1, #4 -> 0x9344_FC20
    asm.asr_imm(Width::W64, A64Reg::X0, A64Reg::X1, 4);
    // CSET X0, EQ -> 0x9A9F_17E0
    asm.cset(A64Reg::X0, A64Cond::Eq);
    // LDR X0, [X1, X2] -> 0xF862_6820
    asm.ldr_reg(Width::W64, A64Reg::X0, A64Reg::X1, A64Reg::X2);
    // BLR X16 -> 0xD63F_0200
    asm.blr(A64Reg::X16);
    // RET -> 0xD65F_03C0
    asm.ret();

    let words = decode_u32_le(&asm.finish().expect("a64 finish"));
    let expected: &[u32] = &[
        0xD100_83FF,
        0xA900_7BFD,
        0x9100_03FD,
        0xAA01_03E0,
        0xD282_4680,
        0xF2AA_CF00,
        0x9B02_7C20,
        0x5300_1C20,
        0x9340_7C20,
        0x531C_6C20,
        0xD344_FC20,
        0x9344_FC20,
        0x9A9F_17E0,
        0xF862_6820,
        0xD63F_0200,
        0xD65F_03C0,
    ];
    assert_eq!(words, expected);
}

#[test]
fn a64_label_patching_and_bounds_errors() {
    let mut asm = A64Assembler::new();
    let l_loop = LabelId(0);
    let l_done = LabelId(1);
    asm.bind_label(l_loop).unwrap(); // word 0
    asm.b_cond(A64Cond::Ne, l_done); // word 0 -> target word 2 (delta = +2)
    asm.b(l_loop); // word 1 -> target word 0 (delta = -1)
    asm.bind_label(l_done).unwrap(); // word 2
    asm.ret();

    let words = decode_u32_le(&asm.finish().unwrap());
    assert_eq!(words[0], 0x5400_0000 | (2 << 5) | (A64Cond::Ne as u32));
    assert_eq!(words[1], 0x1400_0000 | (0x03FF_FFFF)); // -1 in 26-bit two's complement
    assert_eq!(words[2], 0xD65F_03C0);

    // Unaligned / out-of-range offsets rejected.
    let mut bad = A64Assembler::new();
    assert!(matches!(
        bad.ldr_uoff(Width::W64, A64Reg::X0, A64Reg::X1, 4),
        Err(EmitError::ImmediateOutOfRange { value: 4 })
    ));
    assert!(matches!(
        bad.stp_x(A64Reg::X29, A64Reg::X30, A64Reg::SpOrZr, 512),
        Err(EmitError::ImmediateOutOfRange { value: 512 })
    ));
    assert!(matches!(
        bad.add_imm12(Width::W64, A64Reg::X0, A64Reg::X1, 0x1000),
        Err(EmitError::ImmediateOutOfRange { value: 0x1000 })
    ));
    assert!(matches!(
        bad.sub_imm12(Width::W64, A64Reg::X0, A64Reg::X1, 0x1234),
        Err(EmitError::ImmediateOutOfRange { value: 0x1234 })
    ));
    assert!(matches!(
        bad.cmp_imm12(Width::W64, A64Reg::X0, 0xFFFF),
        Err(EmitError::ImmediateOutOfRange { value: 0xFFFF })
    ));
    assert!(matches!(
        bad.bind_label(LabelId(7))
            .and_then(|()| bad.bind_label(LabelId(7))),
        Err(EmitError::DuplicateLabel(LabelId(7)))
    ));
}

#[test]
fn both_backends_reject_stack_frames_exceeding_guard_page() {
    // 540 simultaneously live values force > 520 spill slots (> 4160 bytes),
    // exceeding the 4 KiB single-guard-page stack frame cap on both x86-64 and ARM64.
    let mut b = IrBuilder::new();
    let mut vals = Vec::with_capacity(540);
    for i in 0..540u64 {
        vals.push(b.const_u64(i + 1));
    }
    let mut acc = vals[0];
    for &v in &vals[1..] {
        let next = b.vreg();
        b.push(IrOp::Add {
            width: Width::W64,
            dst: next,
            lhs: acc,
            rhs: v,
        });
        acc = next;
    }
    b.push(IrOp::StoreGuest64 {
        offset: 0,
        src: acc,
    });
    b.push(IrOp::Exit {
        kind: ExitKind::Branch,
        next_pc: 0,
        aux: 0,
    });
    let block = b.build().expect("valid IR");

    assert!(matches!(
        compile_x86_64(&block, X64Abi::SysV),
        Err(EmitError::FrameTooLarge { bytes }) if bytes > 4096
    ));
    assert!(matches!(
        compile_x86_64(&block, X64Abi::Win64),
        Err(EmitError::FrameTooLarge { bytes }) if bytes > 4096
    ));
    assert!(matches!(
        compile_aarch64(&block),
        Err(EmitError::FrameTooLarge { bytes }) if bytes > 4096
    ));
}

#[test]
fn both_backends_are_byte_for_byte_deterministic_under_spills_and_calls() {
    let mut b = IrBuilder::new();
    // Create 18 live vregs to force spills on both x86-64 and ARM64.
    let mut vals = Vec::new();
    for i in 0..18u64 {
        vals.push(b.const_u64(0x1000_0000_0000_0000u64.wrapping_add(i * 13)));
    }
    let zero = b.const_u64(0);
    let helper_res = b.vreg();
    b.push(IrOp::CallHelper {
        helper: HelperId::BusRead,
        dst: Some(helper_res),
        args: [vals[0], vals[1], zero],
    });
    let mut acc = helper_res;
    for &v in &vals {
        let next = b.vreg();
        b.push(IrOp::Xor {
            width: Width::W64,
            dst: next,
            lhs: acc,
            rhs: v,
        });
        acc = next;
    }
    b.push(IrOp::CheckBudget {
        min_cycles: 4,
        exit_pc: 0x8C01_0000,
    });
    b.push(IrOp::SubCycles {
        cycles: 4,
        instructions: 2,
    });
    b.push(IrOp::StoreGuest64 {
        offset: 0x4004, // unaligned/large offset exercises A64 reg-offset path
        src: acc,
    });
    b.push(IrOp::Exit {
        kind: ExitKind::Branch,
        next_pc: 0x8C01_0020,
        aux: 0,
    });
    let block = b.build().expect("valid IR");

    let x64_sysv_a = compile_x86_64(&block, X64Abi::SysV).expect("x64 SysV");
    let x64_sysv_b = compile_x86_64(&block, X64Abi::SysV).expect("x64 SysV repeat");
    assert_eq!(x64_sysv_a, x64_sysv_b);
    assert_eq!(x64_sysv_a.arch, TargetArch::X86_64);
    assert!(x64_sysv_a.plan.spill_slots > 0);

    let x64_win_a = compile_x86_64(&block, X64Abi::Win64).expect("x64 Win64");
    let x64_win_b = compile_x86_64(&block, X64Abi::Win64).expect("x64 Win64 repeat");
    assert_eq!(x64_win_a, x64_win_b);
    // SysV and Win64 must produce distinct ABI code (different shadow space and incoming arg reg).
    assert_ne!(x64_sysv_a.bytes, x64_win_a.bytes);

    let a64_a = compile_aarch64(&block).expect("aarch64");
    let a64_b = compile_aarch64(&block).expect("aarch64 repeat");
    assert_eq!(a64_a, a64_b);
    assert_eq!(a64_a.arch, TargetArch::AArch64);
    assert_eq!(a64_a.bytes.len() % 4, 0);
    assert!(a64_a.plan.spill_slots > 0);

    // Verify ARM64 plan never assigns platform-reserved x18.
    for loc in a64_a.plan.assignments.values() {
        assert_ne!(*loc, top_jit::HostLocation::Reg(18));
    }
    assert!(!a64_a.plan.used_callee_saved.contains(&18));
}
