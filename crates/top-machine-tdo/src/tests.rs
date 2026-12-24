// SPDX-License-Identifier: MPL-2.0
//! Synthetic big-endian `ARMv3` test ROMs, tie-order witnesses, savestate
//! continuity tests, and ignored stock FZ-1 USA BIOS smoke test for `System<Tdo>`.
//!
//! All inline `ARMv3` big-endian instruction words below were assembled with
//! `/usr/bin/llvm-mc --triple=armeb-none-eabi --show-encoding`.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_madam::abort;
use top_state::xxh64;
use top_time::Time;

use super::{
    ROM_LEN, Tdo, TdoBootError, TdoClockMultiplier, TdoConfig, TdoFirmware, TdoMachine, TdoProfile,
    UNCLAIMED_WORD, machine::KEY, prelude::*,
};
use top_core::{Play, RunOutcome, System};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

// --- Synthetic big-endian ARMv3 test ROMs (assembled via llvm-mc) ---

const ROM_MEMORY_MAP: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // reset: ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE), // undef: b .
    (0x0008, 0xEAFF_FFFE), // swi: b .
    (0x000C, 0xEAFF_FFFE), // pabort: b .
    (0x0010, 0xE59F_F018), // dabort: ldr pc, [pc, #24]
    (0x0014, 0xEAFF_FFFE), // addrexc: b .
    (0x0018, 0xEAFF_FFFE), // irq: b .
    (0x001C, 0xE59F_F018), // fiq: ldr pc, [pc, #24]
    (0x0020, 0x0300_0040), // .word 0x0300_0040 ; reset target
    (0x0030, 0x0300_0004), // .word 0x0300_0004 ; dabort target
    (0x003C, 0x0300_0004), // .word 0x0300_0004 ; fiq target
    (0x0040, 0xE59F_0044), // ldr r0, [pc, #68] ; =val_dram (0x0300_008C)
    (0x0044, 0xE59F_1044), // ldr r1, [pc, #68] ; =addr_dram (0x0300_0090)
    (0x0048, 0xE581_0000), // str r0, [r1]      ; drops reset overlay + writes DRAM
    (0x004C, 0xE591_2000), // ldr r2, [r1]
    (0x0050, 0xE59F_003C), // ldr r0, [pc, #60] ; =val_vram (0x0300_0094)
    (0x0054, 0xE59F_103C), // ldr r1, [pc, #60] ; =addr_vram (0x0300_0098)
    (0x0058, 0xE581_0000), // str r0, [r1]
    (0x005C, 0xE591_3000), // ldr r3, [r1]
    (0x0060, 0xE59F_1034), // ldr r1, [pc, #52] ; =addr_nvram (0x0300_009C)
    (0x0064, 0xE3A0_005A), // mov r0, #0x5a
    (0x0068, 0xE581_0000), // str r0, [r1]      ; NVRAM word index 4 = 0x5A
    (0x006C, 0xE3A0_00A5), // mov r0, #0xa5
    (0x0070, 0xE5C1_0007), // strb r0, [r1, #7] ; NVRAM byte A[1:0]==3, index 5 = 0xA5
    (0x0074, 0xE59F_1024), // ldr r1, [pc, #36] ; =addr_nvram_alias (0x0300_00A0)
    (0x0078, 0xE591_4000), // ldr r4, [r1]
    (0x007C, 0xE5D1_5007), // ldrb r5, [r1, #7]
    (0x0080, 0xE59F_601C), // ldr r6, [pc, #28] ; =addr_unclaimed (0x0300_00A4)
    (0x0084, 0xE596_7000), // ldr r7, [r6]
    (0x0088, 0xEAFF_FFFE), // b .
    (0x008C, 0x1234_5678), // .word 0x1234_5678 ; DRAM pattern
    (0x0090, 0x0000_0100), // .word 0x0000_0100 ; DRAM addr
    (0x0094, 0xCAFE_BABE), // .word 0xCAFE_BABE ; VRAM pattern
    (0x0098, 0x0020_0000), // .word 0x0020_0000 ; VRAM addr
    (0x009C, 0x0314_0010), // .word 0x0314_0010 ; NVRAM base + 0x10 (idx 4)
    (0x00A0, 0x0316_0010), // .word 0x0316_0010 ; NVRAM alias + 0x10
    (0x00A4, 0x0370_0000), // .word 0x0370_0000 ; Unclaimed addr
];

const ROM_ABORT_ROM_WRITE: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // reset: ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE), // undef: b .
    (0x0008, 0xEAFF_FFFE), // swi: b .
    (0x000C, 0xEAFF_FFFE), // pabort: b .
    (0x0010, 0xE59F_F018), // dabort: ldr pc, [pc, #24]
    (0x0014, 0xEAFF_FFFE), // addrexc: b .
    (0x0018, 0xEAFF_FFFE), // irq: b .
    (0x001C, 0xE59F_F018), // fiq: ldr pc, [pc, #24]
    (0x0020, 0x0300_0040), // .word 0x0300_0040 ; reset target
    (0x0030, 0x0300_0080), // .word 0x0300_0080 ; dabort target
    (0x003C, 0x0300_0004), // .word 0x0300_0004 ; fiq target
    (0x0040, 0xE59F_1008), // ldr r1, [pc, #8]  ; =0x0300_0000
    (0x0044, 0xE3A0_0001), // mov r0, #1
    (0x0048, 0xE581_0000), // str r0, [r1]      ; ROM write -> ABORT b1
    (0x004C, 0xEAFF_FFFE), // b .
    (0x0050, 0x0300_0000), // .word 0x0300_0000 ; ROM1 base
    (0x0080, 0xE59F_C010), // ldr r12, [pc, #16] ; =0x0330_0000
    (0x0084, 0xE59C_8020), // ldr r8, [r12, #0x20]
    (0x0088, 0xE3A0_0000), // mov r0, #0
    (0x008C, 0xE58C_0020), // str r0, [r12, #0x20]
    (0x0090, 0xE59C_9020), // ldr r9, [r12, #0x20]
    (0x0094, 0xEAFF_FFFE), // b .
    (0x0098, 0x0330_0000), // .word 0x0330_0000 ; MADAM base
];

const ROM_ABORT_MMIO_BITE: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // reset: ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE), // undef: b .
    (0x0008, 0xEAFF_FFFE), // swi: b .
    (0x000C, 0xEAFF_FFFE), // pabort: b .
    (0x0010, 0xE59F_F018), // dabort: ldr pc, [pc, #24]
    (0x0014, 0xEAFF_FFFE), // addrexc: b .
    (0x0018, 0xEAFF_FFFE), // irq: b .
    (0x001C, 0xE59F_F018), // fiq: ldr pc, [pc, #24]
    (0x0020, 0x0300_0040), // .word 0x0300_0040 ; reset target
    (0x0030, 0x0300_0080), // .word 0x0300_0080 ; dabort target
    (0x003C, 0x0300_0004), // .word 0x0300_0004 ; fiq target
    (0x0040, 0xE59F_1008), // ldr r1, [pc, #8]  ; =0x0330_0008
    (0x0044, 0xE3A0_0001), // mov r0, #1
    (0x0048, 0xE5C1_0000), // strb r0, [r1]     ; MMIO byte write -> ABORT b9 (BITE)
    (0x004C, 0xEAFF_FFFE), // b .
    (0x0050, 0x0330_0008), // .word 0x0330_0008 ; MADAM MCTL
    (0x0080, 0xE59F_C010), // ldr r12, [pc, #16]
    (0x0084, 0xE59C_8020), // ldr r8, [r12, #0x20]
    (0x0088, 0xE3A0_0000), // mov r0, #0
    (0x008C, 0xE58C_0020), // str r0, [r12, #0x20]
    (0x0090, 0xE59C_9020), // ldr r9, [r12, #0x20]
    (0x0094, 0xEAFF_FFFE), // b .
    (0x0098, 0x0330_0000), // .word 0x0330_0000 ; MADAM base
];

const ROM_ABORT_USER_MMIO: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // reset: ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE), // undef: b .
    (0x0008, 0xEAFF_FFFE), // swi: b .
    (0x000C, 0xEAFF_FFFE), // pabort: b .
    (0x0010, 0xE59F_F018), // dabort: ldr pc, [pc, #24]
    (0x0014, 0xEAFF_FFFE), // addrexc: b .
    (0x0018, 0xEAFF_FFFE), // irq: b .
    (0x001C, 0xE59F_F018), // fiq: ldr pc, [pc, #24]
    (0x0020, 0x0300_0040), // .word 0x0300_0040 ; reset target
    (0x0030, 0x0300_0080), // .word 0x0300_0080 ; dabort target
    (0x003C, 0x0300_0004), // .word 0x0300_0004 ; fiq target
    (0x0040, 0xE59F_1008), // ldr r1, [pc, #8]  ; =0x0330_0000
    (0x0044, 0xE321_F0D0), // msr cpsr_c, #0xd0 ; enter Usr32
    (0x0048, 0xE591_0000), // ldr r0, [r1]      ; user MMIO -> ABORT b3
    (0x004C, 0xEAFF_FFFE), // b .
    (0x0050, 0x0330_0000), // .word 0x0330_0000 ; MADAM base
    (0x0080, 0xE59F_C010), // ldr r12, [pc, #16]
    (0x0084, 0xE59C_8020), // ldr r8, [r12, #0x20]
    (0x0088, 0xE3A0_0000), // mov r0, #0
    (0x008C, 0xE58C_0020), // str r0, [r12, #0x20]
    (0x0090, 0xE59C_9020), // ldr r9, [r12, #0x20]
    (0x0094, 0xEAFF_FFFE), // b .
    (0x0098, 0x0330_0000), // .word 0x0330_0000 ; MADAM base
];

const ROM_TIMER_CASCADE_FIQ: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // reset: ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE), // undef: b .
    (0x0008, 0xEAFF_FFFE), // swi: b .
    (0x000C, 0xEAFF_FFFE), // pabort: b .
    (0x0010, 0xE59F_F018), // dabort: ldr pc, [pc, #24]
    (0x0014, 0xEAFF_FFFE), // addrexc: b .
    (0x0018, 0xEAFF_FFFE), // irq: b .
    (0x001C, 0xE59F_F018), // fiq: ldr pc, [pc, #24]
    (0x0020, 0x0300_0040), // .word 0x0300_0040 ; reset target
    (0x0030, 0x0300_0004), // .word 0x0300_0004 ; dabort target
    (0x003C, 0x0300_00C0), // .word 0x0300_00C0 ; fiq target
    (0x0040, 0xE59F_103C), // ldr r1, [pc, #60] ; =0x0340_0000
    (0x0044, 0xE3A0_0000), // mov r0, #0
    (0x0048, 0xE581_0220), // str r0, [r1, #0x220] ; SLACK = 0
    (0x004C, 0xE3A0_0001), // mov r0, #1
    (0x0050, 0xE581_0100), // str r0, [r1, #0x100] ; T0 count = 1
    (0x0054, 0xE581_0104), // str r0, [r1, #0x104] ; T0 reload = 1
    (0x0058, 0xE3A0_0000), // mov r0, #0
    (0x005C, 0xE581_0108), // str r0, [r1, #0x108] ; T1 count = 0
    (0x0060, 0xE581_010C), // str r0, [r1, #0x10c] ; T1 reload = 0
    (0x0064, 0xE3A0_0053), // mov r0, #0x53        ; T0 dec+reload, T1 dec+cascade
    (0x0068, 0xE581_0200), // str r0, [r1, #0x200] ; SetTimerCtrl0
    (0x006C, 0xE3A0_0B01), // mov r0, #0x400       ; bit 10 (Timer 1 FIQ)
    (0x0070, 0xE581_0048), // str r0, [r1, #0x48]  ; SetInt0En
    (0x0074, 0xE3A0_5000), // mov r5, #0
    (0x0078, 0xE3A0_6000), // mov r6, #0
    (0x007C, 0xE321_F093), // msr cpsr_c, #0x93    ; enable FIQ in Svc32
    (0x0080, 0xEAFF_FFFE), // b .
    (0x0084, 0x0340_0000), // .word 0x0340_0000    ; CLIO base
    (0x00C0, 0xE59F_8010), // fiq: ldr r8, [pc, #16]
    (0x00C4, 0xE598_9040), // ldr r9, [r8, #0x40]  ; INT0 pending
    (0x00C8, 0xE186_6009), // orr r6, r6, r9
    (0x00CC, 0xE588_9044), // str r9, [r8, #0x44]  ; W1C ack
    (0x00D0, 0xE285_5001), // add r5, r5, #1
    (0x00D4, 0xE25E_F004), // subs pc, lr, #4
    (0x00D8, 0x0340_0000), // .word 0x0340_0000    ; CLIO base
];

const ROM_VINT_PCSC: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // reset: ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE), // undef: b .
    (0x0008, 0xEAFF_FFFE), // swi: b .
    (0x000C, 0xEAFF_FFFE), // pabort: b .
    (0x0010, 0xE59F_F018), // dabort: ldr pc, [pc, #24]
    (0x0014, 0xEAFF_FFFE), // addrexc: b .
    (0x0018, 0xEAFF_FFFE), // irq: b .
    (0x001C, 0xE59F_F018), // fiq: ldr pc, [pc, #24]
    (0x0020, 0x0300_0040), // .word 0x0300_0040 ; reset target
    (0x0030, 0x0300_0004), // .word 0x0300_0004 ; dabort target
    (0x003C, 0x0300_00C0), // .word 0x0300_00C0 ; fiq target
    (0x0040, 0xE59F_203C), // ldr r2, [pc, #60] ; =0x0330_0000
    (0x0044, 0xE59F_0040), // ldr r0, [pc, #64] ; =0x0020_0000 (HCNT_WRITE_EN)
    (0x0048, 0xE582_0008), // str r0, [r2, #8]
    (0x004C, 0xE59F_003C), // ldr r0, [pc, #60] ; =0x0000_0123
    (0x0050, 0xE582_0040), // str r0, [r2, #0x40] ; MADAM HCNT = 0x123
    (0x0054, 0xE59F_102C), // ldr r1, [pc, #44] ; =0x0340_0000
    (0x0058, 0xE3A0_0001), // mov r0, #1
    (0x005C, 0xE581_0008), // str r0, [r1, #8]  ; VINT0 = 1
    (0x0060, 0xE3A0_0002), // mov r0, #2
    (0x0064, 0xE581_000C), // str r0, [r1, #0x0c] ; VINT1 = 2
    (0x0068, 0xE3A0_0003), // mov r0, #3
    (0x006C, 0xE581_0044), // str r0, [r1, #0x44] ; ClrInt0 (clear line-0 VINT0|VINT1)
    (0x0070, 0xE581_0048), // str r0, [r1, #0x48] ; SetInt0En = VINT0 | VINT1
    (0x0074, 0xE3A0_5000), // mov r5, #0
    (0x0078, 0xE3A0_6000), // mov r6, #0
    (0x007C, 0xE321_F093), // msr cpsr_c, #0x93
    (0x0080, 0xEAFF_FFFE), // b .
    (0x0084, 0x0330_0000), // .word 0x0330_0000 ; MADAM base
    (0x0088, 0x0340_0000), // .word 0x0340_0000 ; CLIO base
    (0x008C, 0x0020_0000), // .word 0x0020_0000 ; MCTL HCNT_WRITE_EN
    (0x0090, 0x0000_0123), // .word 0x0000_0123 ; initial HCNT
    (0x00C0, 0xE59F_8010), // fiq: ldr r8, [pc, #16]
    (0x00C4, 0xE598_9040), // ldr r9, [r8, #0x40]
    (0x00C8, 0xE186_6009), // orr r6, r6, r9
    (0x00CC, 0xE588_9044), // str r9, [r8, #0x44]
    (0x00D0, 0xE285_5001), // add r5, r5, #1
    (0x00D4, 0xE25E_F004), // subs pc, lr, #4
    (0x00D8, 0x0340_0000), // .word 0x0340_0000 ; CLIO base
];

const ROM_XBUS_READ_ID_AND_CLIOT: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // reset: ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE), // undef: b .
    (0x0008, 0xEAFF_FFFE), // swi: b .
    (0x000C, 0xEAFF_FFFE), // pabort: b .
    (0x0010, 0xE59F_F018), // dabort: ldr pc, [pc, #24]
    (0x0014, 0xEAFF_FFFE), // addrexc: b .
    (0x0018, 0xEAFF_FFFE), // irq: b .
    (0x001C, 0xE59F_F018), // fiq: ldr pc, [pc, #24]
    (0x0020, 0x0300_0040), // .word 0x0300_0040 ; reset target
    (0x0030, 0x0300_0100), // .word 0x0300_0100 ; dabort target
    (0x003C, 0x0300_0004), // .word 0x0300_0004 ; fiq target
    (0x0040, 0xE59F_2074), // ldr r2, [pc, #116] ; =vec_ldr_pc
    (0x0044, 0xE3A0_3000), // mov r3, #0
    (0x0048, 0xE583_2010), // str r2, [r3, #0x10] ; install dabort vec in DRAM
    (0x004C, 0xE59F_206C), // ldr r2, [pc, #108] ; =0x0300_0100
    (0x0050, 0xE583_2030), // str r2, [r3, #0x30]
    (0x0054, 0xE59F_1068), // ldr r1, [pc, #104] ; =0x0340_0000
    (0x0058, 0xE3A0_0000), // mov r0, #0
    (0x005C, 0xE581_0500), // str r0, [r1, #0x500] ; select unit 0 (MEI drive)
    (0x0060, 0xE3A0_0083), // mov r0, #0x83        ; Read-ID opcode
    (0x0064, 0xE581_0580), // str r0, [r1, #0x580]
    (0x0068, 0xE3A0_0000), // mov r0, #0
    (0x006C, 0xE581_0580), // str r0, [r1, #0x580] ; arg 1
    (0x0070, 0xE581_0580), // str r0, [r1, #0x580] ; arg 2
    (0x0074, 0xE581_0580), // str r0, [r1, #0x580] ; arg 3
    (0x0078, 0xE581_0580), // str r0, [r1, #0x580] ; arg 4
    (0x007C, 0xE581_0580), // str r0, [r1, #0x580] ; arg 5
    (0x0080, 0xE581_0580), // str r0, [r1, #0x580] ; arg 6
    (0x0084, 0xE591_0540), // poll: ldr r0, [r1, #0x540]
    (0x0088, 0xE310_0010), // tst r0, #0x10
    (0x008C, 0x0AFF_FFFC), // beq poll
    (0x0090, 0xE59F_3030), // ldr r3, [pc, #48] ; =0x0000_0300
    (0x0094, 0xE3A0_7000), // mov r7, #0
    (0x0098, 0xE591_0580), // read_loop: ldr r0, [r1, #0x580]
    (0x009C, 0xE7C3_0007), // strb r0, [r3, r7]
    (0x00A0, 0xE287_7001), // add r7, r7, #1
    (0x00A4, 0xE357_000C), // cmp r7, #12
    (0x00A8, 0x1AFF_FFFA), // bne read_loop
    (0x00AC, 0xE3A0_0003), // mov r0, #3
    (0x00B0, 0xE581_0500), // str r0, [r1, #0x500] ; select absent unit 3
    (0x00B4, 0xE591_0540), // ldr r0, [r1, #0x540] ; poll absent unit -> CLIOT abort
    (0x00B8, 0xEAFF_FFFE), // b .
    (0x00BC, 0xE59F_F018), // .word 0xE59F_F018 ; ldr pc, [pc, #24]
    (0x00C0, 0x0300_0100), // .word 0x0300_0100 ; dabort handler
    (0x00C4, 0x0340_0000), // .word 0x0340_0000 ; CLIO base
    (0x00C8, 0x0000_0300), // .word 0x0000_0300 ; DRAM buffer
    (0x0100, 0xE59F_C004), // dabort: ldr r12, [pc, #4]
    (0x0104, 0xE59C_8020), // ldr r8, [r12, #0x20]
    (0x0108, 0xEAFF_FFFE), // b .
    (0x010C, 0x0330_0000), // .word 0x0330_0000 ; MADAM base
];

const ROM_SOFTRES: &[(u32, u32)] = &[
    (0x0000, 0xE59F_F018), // reset: ldr pc, [pc, #24]
    (0x0004, 0xEAFF_FFFE), // undef: b .
    (0x0008, 0xEAFF_FFFE), // swi: b .
    (0x000C, 0xEAFF_FFFE), // pabort: b .
    (0x0010, 0xE59F_F018), // dabort: ldr pc, [pc, #24]
    (0x0014, 0xEAFF_FFFE), // addrexc: b .
    (0x0018, 0xEAFF_FFFE), // irq: b .
    (0x001C, 0xE59F_F018), // fiq: ldr pc, [pc, #24]
    (0x0020, 0x0300_0040), // .word 0x0300_0040 ; reset target
    (0x0030, 0x0300_0004), // .word 0x0300_0004 ; dabort target
    (0x003C, 0x0300_0004), // .word 0x0300_0004 ; fiq target
    (0x0040, 0xE59F_1040), // ldr r1, [pc, #64] ; =0x0340_0000
    (0x0044, 0xE591_2028), // ldr r2, [r1, #0x28] ; CSTATBITS
    (0x0048, 0xE312_0001), // tst r2, #1          ; PONBIT?
    (0x004C, 0x0A00_0009), // beq warm (0x0300_0078)
    (0x0050, 0xE3A0_0000), // mov r0, #0
    (0x0054, 0xE581_0028), // str r0, [r1, #0x28] ; clear PONBIT
    (0x0058, 0xE59F_302C), // ldr r3, [pc, #44]   ; =0x0000_0100
    (0x005C, 0xE59F_402C), // ldr r4, [pc, #44]   ; =0xDEAD_BEEF
    (0x0060, 0xE583_4000), // str r4, [r3]        ; drop overlay + write sentinel
    (0x0064, 0xE3A0_0010), // mov r0, #0x10       ; SOFTRES
    (0x0068, 0xE350_0010), // cmp r0, #0x10       ; set Z=1, C=1
    (0x006C, 0xE581_0028), // str r0, [r1, #0x28] ; request SOFTRES
    (0x0070, 0xE1A0_0000), // nop
    (0x0074, 0xEAFF_FFFE), // b .
    (0x0078, 0xE3A0_7055), // warm: mov r7, #0x55
    (0x007C, 0xE1A0_500E), // mov r5, lr          ; capture R14_svc
    (0x0080, 0xE14F_6000), // mrs r6, spsr        ; capture SPSR_svc
    (0x0084, 0xEAFF_FFFE), // b .
    (0x0088, 0x0340_0000), // .word 0x0340_0000 ; CLIO base
    (0x008C, 0x0000_0100), // .word 0x0000_0100 ; DRAM sentinel addr
    (0x0090, 0xDEAD_BEEF), // .word 0xDEAD_BEEF ; DRAM sentinel
];

fn build_rom(words: &[(u32, u32)]) -> Box<[u8]> {
    let mut rom = vec![0u8; ROM_LEN];
    for &(offset, word) in words {
        let start = offset as usize;
        rom[start..start + 4].copy_from_slice(&word.to_be_bytes());
    }
    rom.into_boxed_slice()
}

pub(super) fn boot_synthetic(profile: TdoProfile, words: &[(u32, u32)]) -> System<Tdo> {
    let firmware = TdoFirmware::synthetic(build_rom(words), None).unwrap();
    System::<Tdo>::tdo_power_on(TdoConfig::stock(profile), firmware, INSTANCE).unwrap()
}

/// Edits the machine behind its bus, at the current cut.
pub(super) fn tamper<T>(system: &mut System<Tdo>, op: impl FnOnce(&mut TdoMachine) -> T) -> T {
    let cut = system.cut();
    let mut access = system.access(&KEY);
    let mut pass = access.begin_pass();
    let out = op(pass.machine_mut());
    pass.commit(cut);
    out
}

pub(super) fn park_vint_comparators(sys: &mut System<Tdo>) {
    // Program both comparators to a raster beyond the end of the field.
    tamper(sys, |m| {
        let clio = &mut m.bus.clio;
        let _ = clio.write_word(0x0008, 0x01FF);
        let _ = clio.write_word(0x000C, 0x01FF);
    });
}

pub(super) fn run_to(sys: &mut System<Tdo>, edge: u64) {
    let mut slot = sys.slot();
    let target = Time::tdo(edge);
    assert_eq!(
        sys.run_until(&mut Play, target, &mut slot),
        RunOutcome::Reached(target)
    );
}

pub(super) fn run_faults_to(sys: &mut System<Tdo>, edge: u64, probe: &mut super::TdoFaultProbe) {
    let mut slot = sys.slot();
    let target = Time::tdo(edge);
    assert_eq!(
        sys.run_tdo_until_av_with_faults(&mut Play, target, &mut slot, &mut (), &mut (), probe),
        RunOutcome::Reached(target)
    );
}

pub(super) fn positional_bytes(sys: &System<Tdo>) -> Vec<u8> {
    let mut out = vec![0u8; sys.tdo_positional_len()];
    let mut scratch = sys.state_scratch();
    sys.tdo_save_positional(&mut out, &mut scratch).unwrap();
    out
}

pub(super) fn file_bytes(sys: &System<Tdo>) -> Vec<u8> {
    let mut tools = sys.tdo_file_tools().unwrap();
    let mut out = vec![0u8; tools.bound];
    let len = sys.tdo_save_file(&mut out, &mut tools).unwrap();
    out.truncate(len);
    out
}

#[test]
fn reset_shadow_dram_vram_nvram_and_unclaimed_decode() {
    let mut sys = boot_synthetic(TdoProfile::Fz1Usa, ROM_MEMORY_MAP);
    assert!(sys.tdo_overlay_active());
    assert_eq!(sys.tdo_peek_word(0x0000_0000), 0xE59F_F018);
    assert_eq!(sys.tdo_peek_word(0x0000_0020), 0x0300_0040);

    let budget = 2 * u64::from(sys.tdo_timebase().line());
    run_to(&mut sys, budget);

    assert!(!sys.tdo_overlay_active());
    assert_eq!(sys.tdo_registers().r[2], 0x1234_5678);
    assert_eq!(sys.tdo_registers().r[3], 0xCAFE_BABE);
    assert_eq!(sys.tdo_registers().r[4], 0x0000_005A);
    assert_eq!(sys.tdo_registers().r[5], 0x0000_00A5);
    assert_eq!(sys.tdo_registers().r[7], UNCLAIMED_WORD);
    assert_eq!(sys.tdo_peek_word(0x0000_0100), 0x1234_5678);
    assert_eq!(sys.tdo_peek_word(0x0020_0000), 0xCAFE_BABE);
    assert_eq!(sys.tdo_peek_word(0x0314_0010), 0x0000_005A);
    assert_eq!(sys.tdo_peek_byte(0x0314_0017), 0xA5);
    assert_eq!(sys.tdo_peek_byte(0x0316_0017), 0xA5);
    assert_eq!(sys.tdo_nvram()[4], 0x5A);
    assert_eq!(sys.tdo_nvram()[5], 0xA5);
}

#[test]
fn rom_write_mmio_bite_and_user_mmio_trigger_data_aborts() {
    for (rom, expected_bit) in [
        (ROM_ABORT_ROM_WRITE, abort::ROM_WRITE),
        (ROM_ABORT_MMIO_BITE, abort::BITE),
        (ROM_ABORT_USER_MMIO, abort::USER_MMIO),
    ] {
        let mut sys = boot_synthetic(TdoProfile::Fz1Usa, rom);
        let budget = 2 * u64::from(sys.tdo_timebase().line());
        run_to(&mut sys, budget);

        assert_eq!(sys.tdo_registers().cpsr & 0x1F, 0x17); // Abt32
        assert_eq!(sys.tdo_registers().r[8], expected_bit);
        assert_eq!(sys.tdo_registers().r[9], 0);
        assert_eq!(sys.tdo_madam().abort(), 0);
    }
}

#[test]
fn clio_timer_cascade_slack_and_odd_timer_fiq() {
    let mut sys = boot_synthetic(TdoProfile::Fz1Usa, ROM_TIMER_CASCADE_FIQ);
    park_vint_comparators(&mut sys);
    let budget = 2 * u64::from(sys.tdo_timebase().line());
    run_to(&mut sys, budget);

    assert_eq!(sys.tdo_registers().r[5], 1);
    assert_eq!(sys.tdo_registers().r[6], 1 << 10);
    assert_eq!(sys.tdo_clio().int0_pending_effective() & (1 << 10), 0);
}

#[test]
fn vint0_vint1_and_madam_pcsc_tie_witnesses() {
    let mut sys = boot_synthetic(TdoProfile::Fz1Usa, ROM_VINT_PCSC);
    let tb = sys.tdo_timebase();
    let line = u64::from(tb.line());
    let dot = u64::from(tb.dot());

    // t-1 / t / t+1 for PCSC -> MADAM HCNT = 1 at end of line 0 (`line`).
    run_to(&mut sys, line);
    assert_eq!(sys.tdo_madam().hcnt(), 0x0123);

    run_to(&mut sys, line + 1);
    assert_eq!(sys.tdo_madam().hcnt(), 1);

    run_to(&mut sys, line + 2);
    assert_eq!(sys.tdo_madam().hcnt(), 1);

    // t-1 / t / t+1 for VINT0 FIQ assertion at line 1 dot 4 (`line + 4 * dot`).
    let t_vint0 = line + 4 * dot;
    run_to(&mut sys, t_vint0);
    assert!(!sys.tdo_clio().fiq_asserted());
    assert_eq!(sys.tdo_registers().r[5], 0);

    // At `t_vint0` (half-open `[t_vint0, t_vint0 + 1)`): Step 2 raises VINT0,
    // Step 5 sees pre-`t_vint0` `nFIQ == 0`, Step 6 settles `fiq_line = true`
    // with `fiq_since = t_vint0 + 1`.
    run_to(&mut sys, t_vint0 + 1);
    assert!(sys.tdo_clio().fiq_asserted());
    assert!(sys.machine().bus.board.fiq_line);
    assert_eq!(sys.machine().bus.board.fiq_since, t_vint0 + 1);
    assert_eq!(sys.tdo_registers().r[5], 0);

    // Next legal ARM60 sample edge after `t_vint0 + 1` accepts FIQ and runs W1C ack.
    run_to(&mut sys, 3 * line);
    assert_eq!(sys.tdo_registers().r[5], 2);
    assert_eq!(sys.tdo_registers().r[6], 0x3); // VINT0 | VINT1
    assert_eq!(sys.tdo_clio().int0_pending_effective() & 0x3, 0);
}

fn boot_xbus_probe() -> System<Tdo> {
    let mut system = boot_synthetic(TdoProfile::Fz1Usa, ROM_XBUS_READ_ID_AND_CLIOT);
    // This probe starts after the firmware has acknowledged the cold drive.
    tamper(&mut system, |m| m.bus.drive.write_poll(0x80));
    system
}

#[test]
fn xbus_empty_drive_read_id_and_absent_unit_cliot_abort() {
    let mut sys = boot_xbus_probe();
    let budget = 4 * u64::from(sys.tdo_timebase().line());
    run_to(&mut sys, budget);

    let expected_id: [u8; 12] = [
        0x83, 0x00, 0x10, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x83,
    ];
    assert_eq!(&sys.tdo_dram()[0x0300..0x030C], &expected_id);
    assert_eq!(sys.tdo_registers().cpsr & 0x1F, 0x17); // Abt32
    assert_eq!(sys.tdo_registers().r[8], abort::CLIOT);
}

#[test]
fn softres_preserves_dram_reinstalls_overlay_and_defers_until_cycle_end() {
    let mut sys = boot_synthetic(TdoProfile::Fz1Usa, ROM_SOFTRES);
    let bus_period = u64::from(sys.tdo_timebase().dspp());

    // Step in small slices until `pending_soft_reset` latches at `effect`,
    // proving SOFTRES is deferred until the requesting cycle's `end`.
    let mut edge = 0u64;
    let mut saw_deferred = false;
    for _ in 0..4000 {
        edge += bus_period;
        run_to(&mut sys, edge);
        if sys.machine().bus.board.pending_soft_reset {
            saw_deferred = true;
            assert!(!sys.tdo_overlay_active());
            let reset_at = sys.machine().bus.board.soft_reset_at;
            assert!(reset_at >= edge);
            // Right before `reset_at`, reset has not applied yet.
            if reset_at > edge {
                run_to(&mut sys, reset_at);
                assert!(sys.machine().bus.board.pending_soft_reset);
                assert!(!sys.tdo_overlay_active());
            }
            // At `reset_at` (Step 1), SOFTRES applies and reinstalls the ROM shadow.
            run_to(&mut sys, reset_at + 1);
            assert!(!sys.machine().bus.board.pending_soft_reset);
            assert!(sys.tdo_overlay_active());
            break;
        }
    }
    assert!(saw_deferred, "SOFTRES write did not latch pending reset");

    // Continue through the warm reset handler and verify DRAM + R14_svc + SPSR_svc.
    let budget = 2 * u64::from(sys.tdo_timebase().line());
    run_to(&mut sys, budget);

    assert_eq!(sys.tdo_registers().r[7], 0x55);
    assert!(sys.tdo_overlay_active());
    assert_eq!(
        &sys.tdo_dram()[0x0100..0x0104],
        &0xDEAD_BEEF_u32.to_be_bytes()
    );
    let r14_svc = sys.tdo_registers().r[5];
    let spsr_svc = sys.tdo_registers().r[6];
    assert!(
        (0x0300_0070..=0x0300_0080).contains(&r14_svc),
        "unexpected R14_svc = 0x{r14_svc:08X}"
    );
    assert_eq!(spsr_svc & 0x6000_001F, 0x6000_0013); // Z=1, C=1, Svc32
}

#[test]
fn mid_run_split_and_slot_positional_file_restore_match_uninterrupted() {
    let tb = boot_xbus_probe().tdo_timebase();
    let end = 4 * u64::from(tb.line());
    let mid = u64::from(tb.line()) + 37 * u64::from(tb.dspp()) + 13;

    // Uninterrupted baseline.
    let mut straight = boot_xbus_probe();
    run_to(&mut straight, end);
    let straight_pos = xxh64(0, &positional_bytes(&straight));
    let straight_file = xxh64(0, &file_bytes(&straight));

    // Split run with Slot, Positional, and File save/restore mid-run.
    let mut split = boot_xbus_probe();
    run_to(&mut split, mid);

    // 1. Slot round-trip.
    let mut slot = split.slot();
    split.save(&mut slot).unwrap();
    run_to(&mut split, mid + 500_000);
    split.load(&mut slot).unwrap();

    // 2. Positional round-trip into a fresh machine.
    let pos_wire = positional_bytes(&split);
    let mut from_pos = boot_xbus_probe();
    let mut scratch = from_pos.state_scratch();
    from_pos
        .tdo_load_positional(&pos_wire, &mut scratch)
        .unwrap();
    run_to(&mut from_pos, end);
    assert_eq!(xxh64(0, &positional_bytes(&from_pos)), straight_pos);
    assert_eq!(xxh64(0, &file_bytes(&from_pos)), straight_file);

    // 3. File round-trip into a fresh machine.
    let file_wire = file_bytes(&split);
    let mut from_file = boot_xbus_probe();
    let mut tools = from_file.tdo_file_tools().unwrap();
    from_file.tdo_load_file(&file_wire, &mut tools).unwrap();
    run_to(&mut from_file, end);
    assert_eq!(xxh64(0, &positional_bytes(&from_file)), straight_pos);
    assert_eq!(xxh64(0, &file_bytes(&from_file)), straight_file);
    assert_eq!(from_file.tdo_registers(), straight.tdo_registers());
    assert_eq!(from_file.tdo_dram(), straight.tdo_dram());
}

#[test]
fn firmware_admission_rejects_unqualified_and_mismatched_inputs() {
    let dummy = vec![0u8; ROM_LEN].into_boxed_slice();
    assert_eq!(
        TdoFirmware::from_stock_bytes(TdoProfile::Fz1Europe, dummy.clone(), None),
        Err(TdoBootError::UnqualifiedProfile(TdoProfile::Fz1Europe))
    );
    assert_eq!(
        TdoFirmware::from_stock_bytes(TdoProfile::Fz10JapanAnvil, dummy.clone(), None),
        Err(TdoBootError::UnqualifiedProfile(TdoProfile::Fz10JapanAnvil))
    );
    assert_eq!(
        TdoFirmware::from_stock_bytes(TdoProfile::Fz1Usa, dummy.clone(), None),
        Err(TdoBootError::Rom1DigestMismatch)
    );
    assert_eq!(
        TdoFirmware::from_stock_bytes(TdoProfile::Fz1Usa, vec![0u8; 524_288].into(), None),
        Err(TdoBootError::Rom1Length(524_288))
    );
    assert_eq!(
        TdoFirmware::from_patched_norsa_bytes(TdoProfile::Fz1Usa, dummy, None),
        Err(TdoBootError::NoRsaUnsupported(TdoProfile::Fz1Usa))
    );

    // All 8 admitted clock multipliers resolve cleanly on both NTSC and PAL grids.
    for profile in [TdoProfile::Fz1Usa, TdoProfile::Fz10EuropeAnvil] {
        let tb = top_time::TdoTimebase::new(profile.standard());
        for mult in [
            TdoClockMultiplier::X1,
            TdoClockMultiplier::X6_5,
            TdoClockMultiplier::X3_2,
            TdoClockMultiplier::X8_5,
            TdoClockMultiplier::X9_5,
            TdoClockMultiplier::X2,
            TdoClockMultiplier::X3,
            TdoClockMultiplier::X4,
        ] {
            let (arm, bus) = mult.arm_bus_periods(tb);
            assert_eq!(arm, 2 * bus);
        }
    }
}

#[test]
#[ignore = "needs local panafz1.bin via TOP_3DO_FZ1_BIOS"]
fn fz1_usa_stock_bios_reaches_video_setup_and_round_trips_file_state() {
    extern crate std;
    use sha1::{Digest as _, Sha1};
    use sha2::Sha256;

    const EXPECTED_SHA1: &str = "34bf189111295f74d7b7dfc1f304d98b8d36325a";
    const EXPECTED_SHA256: &str =
        "41b5b8e7c44e55eaf5cfd4f2a58df42f4a1bbc776723368fb25bf118dd631b1b";

    let path =
        std::env::var("TOP_3DO_FZ1_BIOS").expect("set TOP_3DO_FZ1_BIOS to local panafz1.bin path");
    let raw = std::fs::read(&path).expect("read local panafz1.bin");
    assert_eq!(raw.len(), ROM_LEN);

    let sha1_hex = hex_lower(&Sha1::digest(&raw));
    assert_eq!(sha1_hex, EXPECTED_SHA1, "unexpected panafz1.bin SHA-1");
    let sha256_hex = hex_lower(&Sha256::digest(&raw));
    assert_eq!(
        sha256_hex, EXPECTED_SHA256,
        "unexpected panafz1.bin SHA-256"
    );

    let firmware =
        TdoFirmware::from_stock_bytes(TdoProfile::Fz1Usa, raw.clone().into_boxed_slice(), None)
            .expect("stock FZ-1 USA firmware admission");
    let mut sys =
        System::<Tdo>::tdo_power_on(TdoConfig::stock(TdoProfile::Fz1Usa), firmware, INSTANCE)
            .expect("power on FZ-1 USA");

    // Emulated budget: up to 5.0 emulated seconds in 50 ms slices.
    let ticks_per_sec = sys.tdo_timebase().ticks_per_second();
    let slice = ticks_per_sec / 20;
    let max_budget = 5 * ticks_per_sec;
    let mut now = 0u64;
    while now < max_budget && !sys.tdo_video_setup_reached() {
        now += slice;
        run_to(&mut sys, now);
    }
    assert!(
        sys.tdo_video_setup_reached(),
        "FZ-1 USA stock BIOS did not reach video setup within 5 emulated seconds"
    );

    // Mid-run File savestate round-trip continuity check.
    let saved = file_bytes(&sys);
    let mut restored = System::<Tdo>::tdo_power_on(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        TdoFirmware::from_stock_bytes(TdoProfile::Fz1Usa, raw.into_boxed_slice(), None).unwrap(),
        INSTANCE,
    )
    .unwrap();
    let mut tools = restored.tdo_file_tools().unwrap();
    restored.tdo_load_file(&saved, &mut tools).unwrap();

    let next_target = now + slice;
    run_to(&mut sys, next_target);
    run_to(&mut restored, next_target);
    assert_eq!(
        xxh64(0, &file_bytes(&sys)),
        xxh64(0, &file_bytes(&restored))
    );
}

fn hex_lower(bytes: &[u8]) -> alloc::string::String {
    use core::fmt::Write as _;
    let mut out = alloc::string::String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[test]
fn nvram_power_cycle_uses_only_the_confirmed_profile_image() {
    use super::{TdoFrameDisposition, TdoNvramProfiles};

    let mut profiles = TdoNvramProfiles::default();
    let mut system = boot_synthetic(TdoProfile::Fz1Usa, ROM_MEMORY_MAP);
    assert_eq!(&system.tdo_nvram()[..7], b"\x01ZZZZZ\x02");
    assert_eq!(system.tdo_peek_word(0x0314_0210), 0x85);
    let end = 2 * u64::from(system.tdo_timebase().line());
    let mut cold = system.slot();
    system.save(&mut cold).unwrap();

    run_to(&mut system, end);
    assert!(!profiles.finish_frame(&system, TdoFrameDisposition::Speculative));
    assert_eq!(profiles.image(TdoProfile::Fz1Usa), None);
    system.load(&mut cold).unwrap();
    run_to(&mut system, end);
    assert!(profiles.finish_frame(&system, TdoFrameDisposition::Confirmed));
    assert!(!profiles.finish_frame(&system, TdoFrameDisposition::Confirmed));

    system.load(&mut cold).unwrap();
    assert_eq!(system.tdo_nvram()[4], b'Z');
    assert!(!profiles.finish_frame(&system, TdoFrameDisposition::Speculative));

    let reboot = |profile| {
        let firmware = TdoFirmware::synthetic(build_rom(&[(0, 0xEAFF_FFFE)]), None).unwrap();
        profiles
            .power_on(
                TdoConfig::stock(profile),
                firmware,
                NonZeroU64::new(2).unwrap(),
            )
            .unwrap()
    };
    let reopened = reboot(TdoProfile::Fz1Usa);
    assert_eq!(reopened.tdo_peek_word(0x0314_0010), 0x5A);
    assert_eq!(reopened.tdo_peek_byte(0x0316_0017), 0xA5);
    for lane in 0..3 {
        assert_eq!(reopened.tdo_peek_byte(0x0314_0014 + lane), 0);
    }
    assert_eq!(reboot(TdoProfile::Fz1Europe).tdo_nvram()[5], b'Z');
}

#[test]
fn memory_visitors_preserve_positional_order() {
    use top_state::Stateful;

    let mut system = boot_synthetic(TdoProfile::Fz1Usa, ROM_MEMORY_MAP);
    let mut ids = Vec::new();
    system
        .machine()
        .blocks(|b| ids.push((b.id().path, b.id().key)));
    assert_eq!(
        ids,
        [
            ([0; 4], 16),
            ([0; 4], 17),
            ([0; 4], 18),
            ([2, 0, 0, 0], 1),
            ([5, 1, 0, 0], 1)
        ]
    );
    let mut writable = Vec::new();
    tamper(&mut system, |m| {
        m.blocks_mut(|b| writable.push((b.id().path, b.id().key)));
    });
    assert_eq!(writable, ids);
}

#[test]
fn pal_eleven_tenths_grid_preserves_a_clipped_line() {
    use top_bus::av::{
        Aperture, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PixelCode, SourceId,
        SourceLine, SourceSpan, Span, VideoStandard,
    };
    use top_time::{TdoStandard, TdoTimebase};
    // Capacity witness only. ADR-0026 profiles still use the stock grid.
    let pal = TdoTimebase::new(TdoStandard::Pal);
    let dot = 11 * u64::from(pal.dot());
    let cut = FieldCut {
        raster: 0,
        offset: 11 * u64::from(pal.half_line()),
        line_ticks: 11 * u64::from(pal.line()),
    };
    assert_eq!(cut.line_ticks, 10_990_425_600);
    assert_eq!(cut.offset, 5_495_212_800);
    let mut lines = [SourceLine::default(); 1];
    let mut spans = [SourceSpan::default(); 1];
    let mut codes = [PixelCode(0); 472];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    writer.span(
        Span {
            raster: 0,
            start: cut.offset,
            period: dot,
        },
        &[PixelCode(1); 472],
    );
    let info = FieldInfo {
        index: 0,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: VideoStandard::Pal,
        start: cut.offset,
        end: cut.line_ticks,
        parity: Parity::Even,
        aligned: false,
        start_cut: Some(cut),
    };
    let field = writer.finish_source(info, SourceId::TdoClio, 0);
    let span = field.spans[0];
    assert_eq!(span.start, cut.offset);
    assert_eq!(
        span.start + u64::from(span.count) * span.period,
        cut.line_ticks
    );
    assert!(field.digest().is_some());
}

#[test]
fn post_overlay_ram_and_slowbus_cpu_cycles() {
    use top_bus::{CycleKind, CycleStatus, Size};
    use top_madam::mctl;

    use super::bus::CpuTransfer;

    let mut system = boot_synthetic(TdoProfile::Fz1Usa, ROM_MEMORY_MAP);
    let mut access = system.access(&KEY);
    let mut pass = access.begin_pass();
    let bus = &mut pass.machine_mut().bus;
    let transfer = |kind, addr, size, data, privileged| CpuTransfer {
        kind,
        addr,
        size,
        data,
        privileged,
        effect_tick: 10,
        cycle_end: 20,
    };
    let read = |addr, size| transfer(CycleKind::Read, addr, size, 0, true);
    let write = |addr, size, data| transfer(CycleKind::Write, addr, size, data, true);

    // VRAM at zero was hidden by the overlay. A byte store to it clears the overlay.
    let _ = bus.apply_cpu_transfer(write(0x0330_0004, Size::Long, 1));
    let rom_word = bus.peek_word(0);
    for addr in [0x0010_0000, 0x00F0_0000, 0x02F0_0000] {
        assert_eq!(bus.apply_cpu_transfer(read(addr, Size::Long)).0, rom_word);
    }
    let _ = bus.apply_cpu_transfer(write(0x0100_0000, Size::Long, 1));
    assert!(bus.board.overlay_active);
    assert_eq!(
        bus.apply_cpu_transfer(write(1, Size::Byte, 0xCC)).1,
        CycleStatus::Ok
    );
    assert!(!bus.board.overlay_active);
    assert_eq!(bus.peek_word(0), 0x00CC_0000);

    // A fenced store drops the overlay while preserving the RAM contents.
    bus.board.overlay_active = true;
    bus.madam.write_word(8, mctl::FENCE_EN);
    assert_eq!(
        bus.apply_cpu_transfer(transfer(CycleKind::Write, 0, Size::Long, 1, false))
            .1,
        CycleStatus::BusError
    );
    assert!(!bus.board.overlay_active);
    assert_eq!(bus.peek_word(0), 0x00CC_0000);
    assert_eq!(bus.madam.abort(), abort::FENCE);
    bus.madam.write_word(0x0020, 0);

    // An unmapped write drops the overlay even when fencing is enabled.
    bus.board.overlay_active = true;
    let _ = bus.apply_cpu_transfer(write(0x0330_0004, Size::Long, 0x22));
    assert_eq!(
        bus.apply_cpu_transfer(transfer(
            CycleKind::Write,
            0x00FF_FFFC,
            Size::Long,
            0,
            false
        ))
        .1,
        CycleStatus::Ok
    );
    assert!(!bus.board.overlay_active);
    assert_eq!(bus.peek_word(0x0010_0000), 0x00CC_0000);
    for addr in [0x0020_0000, 0x0100_0000, 0x02FF_FFFC] {
        let (word, status, _) = bus.apply_cpu_transfer(read(addr, Size::Long));
        assert_eq!((word, status), (UNCLAIMED_WORD, CycleStatus::Ok));
        let (byte, status, _) = bus.apply_cpu_transfer(read(addr + 1, Size::Byte));
        assert_eq!((byte, status), (0xDA, CycleStatus::Ok));
        assert_eq!(
            bus.apply_cpu_transfer(write(addr, Size::Long, 0)).1,
            CycleStatus::Ok
        );
    }
    for (addr, expected) in [
        (0x0310_0000, UNCLAIMED_WORD),
        (0x0318_0000, 0),
        (0x031F_FFFC, 0),
    ] {
        assert_eq!(
            bus.apply_cpu_transfer(write(addr, Size::Long, 1)).1,
            CycleStatus::Ok
        );
        assert_eq!(
            bus.apply_cpu_transfer(read(addr, Size::Long)),
            (expected, CycleStatus::Ok, None)
        );
        assert_eq!(bus.peek_word(addr), expected);
    }
    assert_eq!(bus.madam.abort(), 0);
}

#[test]
fn post_audout_read_leaves_dac_phase_around_sample_edge() {
    use top_bus::{CycleKind, CycleStatus, Size};

    use super::bus::CpuTransfer;

    let mut system = boot_synthetic(TdoProfile::Fz1Usa, ROM_MEMORY_MAP);
    let mut access = system.access(&KEY);
    let mut pass = access.begin_pass();
    let bus = &mut pass.machine_mut().bus;
    let dac = bus.audio.next_dac_tick;
    let audout = 0xE001_1F1F;
    let _ = bus.clio.write_word(0x0024, audout);
    for effect_tick in [dac - 1, dac, dac + 1] {
        let (word, status, _) = bus.apply_cpu_transfer(CpuTransfer {
            kind: CycleKind::Read,
            size: Size::Long,
            addr: 0x0340_0024,
            data: 0,
            privileged: true,
            effect_tick,
            cycle_end: effect_tick + bus.bus_period,
        });
        assert_eq!((word, status), (audout, CycleStatus::Ok));
        assert_eq!(bus.audio.next_dac_tick, dac);
    }
}

#[test]
fn guest_faults_observe_arm_strobes_without_using_sticky_abort_bits() {
    use top_bus::guest::GuestDiagnosticKind as Kind;

    for (rom, key, replacement, expected) in [
        (ROM_ABORT_ROM_WRITE, 0x0050, 0x0000_0100, Kind::TdoRomWrite),
        (ROM_ABORT_MMIO_BITE, 0x0048, 0xE581_0000, Kind::TdoByteMmio),
        (ROM_ABORT_USER_MMIO, 0x0044, 0xE1A0_0000, Kind::TdoUserMmio),
        (ROM_MEMORY_MAP, 0x00A4, 0x0000_0100, Kind::TdoBadDecode),
    ] {
        for warns in [true, false] {
            let mut rom = rom.to_vec();
            if !warns {
                rom.iter_mut().find(|(offset, _)| *offset == key).unwrap().1 = replacement;
            }
            let mut sys = boot_synthetic(TdoProfile::Fz1Usa, &rom);
            let budget = 2 * u64::from(sys.tdo_timebase().line());
            let mut faults = super::TdoFaultProbe::default();
            run_faults_to(&mut sys, budget, &mut faults);
            let found = faults.take();
            if warns {
                assert_eq!(found.len(), 1, "{expected:?}");
                assert_eq!(found[0].kind, expected);
                assert!(faults.take().is_empty());
                assert_eq!(faults.found(), found);
            } else {
                assert!(found.is_empty(), "{expected:?}: {found:?}");
            }
        }
    }
}

#[test]
fn guest_faults_allow_slowbus_post_accesses() {
    for (address, readback) in [(0x0310_0000, UNCLAIMED_WORD), (0x0318_0000, 0)] {
        let mut sys = boot_synthetic(
            TdoProfile::Fz1Usa,
            &[
                (0x00, 0xE59F_0010), // ldr r0, [pc, #16]
                (0x04, 0xE3A0_107F), // mov r1, #0x7f
                (0x08, 0xE580_1000), // str r1, [r0]
                (0x0C, 0xE590_2000), // ldr r2, [r0]
                (0x10, 0xE3A0_3001), // mov r3, #1
                (0x14, 0xEAFF_FFFE), // b .
                (0x18, address),
            ],
        );
        let budget = 2 * u64::from(sys.tdo_timebase().line());
        let mut faults = super::TdoFaultProbe::default();
        run_faults_to(&mut sys, budget, &mut faults);
        assert_eq!(sys.tdo_registers().r[3], 1, "{address:08X}");
        assert_eq!(sys.tdo_registers().r[2], readback, "{address:08X}");
        assert!(
            faults.found().is_empty(),
            "{address:08X}: {:?}",
            faults.found()
        );
    }
}

#[test]
fn guest_faults_report_word_ldr_and_swp_rotation_only() {
    use top_bus::guest::{GuestDetail, GuestDiagnosticKind as Kind};

    for (instruction, address, value) in [
        (0xE591_2000, 0xF1, Some(0x7812_3456)), // ldr r2, [r1], unaligned
        (0xE101_2090, 0xF1, Some(0x7812_3456)), // swp r2, r0, [r1], unaligned
        (0xE591_2000, 0xF0, None),              // aligned ldr
        (0xE101_2090, 0xF0, None),              // aligned swp
        (0xE5D1_2000, 0xF1, None),              // ldrb
        (0xE891_0004, 0xF1, None),              // ldmia r1, {r2}
    ] {
        let mut sys = boot_synthetic(
            TdoProfile::Fz1Usa,
            &[
                (0, 0xE3A0_1000 | address), // mov r1, #address
                (4, instruction),
                (8, 0xEAFF_FFFE), // b .
                (0xF0, 0x1234_5678),
            ],
        );
        let mut faults = super::TdoFaultProbe::default();
        let budget = 2 * u64::from(sys.tdo_timebase().line());
        run_faults_to(&mut sys, budget, &mut faults);
        if let Some(value) = value {
            let [observed] = faults.found() else {
                panic!("{instruction:08X}: {:?}", faults.found());
            };
            assert_eq!(observed.kind, Kind::TdoUnalignedWord);
            assert_eq!(observed.address, address);
            assert_eq!(observed.detail, GuestDetail::TdoArm { pc: Some(4), value });
        } else {
            assert!(
                faults.found().is_empty(),
                "{instruction:08X}: {:?}",
                faults.found()
            );
        }
    }
}

#[test]
fn guest_faults_report_only_new_dspp_fifo_errors() {
    use top_bus::guest::GuestDiagnosticKind as Kind;

    const EI_POP: &[u16] = &[0x9b01, 0x80f0, 0x8380]; // move EI pop to EO RAM, sleep
    const EO_ONCE: &[u16] = &[0x9bf0, 0xc009, 0x8380]; // push one sample, sleep
    const EO_REPEAT: &[u16] = &[0x9bf0, 0xc009, 0x8400, 0x8000]; // push in a loop

    for (program, feed_ei, expected) in [
        (EI_POP, false, Some((Kind::TdoDsppUnderrun, 0x0f0))),
        (EI_POP, true, None),
        (EO_REPEAT, false, Some((Kind::TdoDsppOverrun, 0x3f0))),
        (EO_ONCE, false, None),
    ] {
        let mut sys = boot_synthetic(TdoProfile::Fz1Usa, &[(0, 0xEAFF_FFFE)]);
        tamper(&mut sys, |m| {
            let bus = &mut m.bus;
            for (addr, &word) in (0u16..).zip(program) {
                bus.dspp.write_n(addr, word);
            }
            if feed_ei {
                assert!(bus.dspp.push_ei(0, 0x1234));
            }
            bus.dspp.set_running(true);
            bus.sync_dspp_to_clio();
        });
        let mut faults = super::TdoFaultProbe::default();
        let budget = 100 * u64::from(sys.tdo_timebase().dspp());
        run_faults_to(&mut sys, budget, &mut faults);
        assert_eq!(
            faults
                .found()
                .iter()
                .map(|d| (d.kind, d.address))
                .collect::<Vec<_>>(),
            expected.into_iter().collect::<Vec<_>>()
        );
        let mut late = super::TdoFaultProbe::default();
        run_faults_to(&mut sys, budget * 2, &mut late);
        assert!(late.found().is_empty());
    }
}
