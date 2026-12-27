// SPDX-License-Identifier: MPL-2.0
//! The expected text is what LLVM's disassembler prints for the word (`llvm-mc
//! --disassemble`, LLVM 23.1.5, `armv6k` and `thumbv6`), with three differences: branch
//! targets are absolute, the condition `lo` reads `cc`, and `BLX` suffixes, which LLVM reads
//! only in pairs, follow this module's header.

extern crate std;
use std::string::ToString;

use super::super::decode::{ARM_ROWS, THUMB_ROWS, lookup_arm, lookup_thumb};
use super::{Arm, Thumb};
use crate::level::Arch;

const ADDRESS: u32 = 0x8000;

const ARM_TEXT: &[(u32, &str)] = &[
    (0xFE32_15C4, "cdp2 p5, #3, c1, c2, c4, #6"),
    (0xFE62_15D4, "mcr2 p5, #3, r1, c2, c4, #6"),
    (0xFE72_15D4, "mrc2 p5, #3, r1, c2, c4, #6"),
    (0xFD92_1504, "ldc2 p5, c1, [r2, #16]"),
    (0xFC72_1504, "ldc2l p5, c1, [r2], #-16"),
    (0xFC92_1507, "ldc2 p5, c1, [r2], {7}"),
    (0xFD22_1504, "stc2 p5, c1, [r2, #-16]!"),
    (0xFCE2_1504, "stc2l p5, c1, [r2], #16"),
    (0xFC22_1504, "stc2 p5, c1, [r2], #-16"),
    (0xFC42_1534, "mcrr2 p5, #3, r1, r2, c4"),
    (0xFC52_1534, "mrrc2 p5, #3, r1, r2, c4"),
    (0xFA00_0004, "blx 0x00008018"),
    (0xF551_F004, "pld [r1, #-4]"),
    (0xF7D1_F102, "pld [r1, r2, lsl #2]"),
    (0xF101_0200, "setend be"),
    (0xF10A_01D3, "cpsie aif, #19"),
    (0xF10C_0080, "cpsid i"),
    (0xF102_001F, "cps #31"),
    (0xF96D_0513, "srsdb sp!, #19"),
    (0xF8B3_0A00, "rfeia r3!"),
    (0xF57F_F01F, "clrex"),
    (0xE12F_FF33, "blx r3"),
    (0xE12F_FF23, "bxj r3"),
    (0xE16F_1F12, "clz r1, r2"),
    (0xE121_2374, "bkpt #4660"),
    (0xE103_1052, "qadd r1, r2, r3"),
    (0xE123_1052, "qsub r1, r2, r3"),
    (0xE143_1052, "qdadd r1, r2, r3"),
    (0xE163_1052, "qdsub r1, r2, r3"),
    (0xE101_43A2, "smlatb r1, r2, r3, r4"),
    (0xE121_43C2, "smlawt r1, r2, r3, r4"),
    (0xE121_03A2, "smulwb r1, r2, r3"),
    (0xE142_14C3, "smlalbt r1, r2, r3, r4"),
    (0xE161_03E2, "smultt r1, r2, r3"),
    (0xE1E4_20D8, "ldrd r2, r3, [r4, #8]!"),
    (0xE004_20F6, "strd r2, r3, [r4], -r6"),
    (0xEC43_2714, "mcrr p7, #1, r2, r3, c4"),
    (0xEC53_2714, "mrrc p7, #1, r2, r3, c4"),
    (0xE042_1493, "umaal r1, r2, r3, r4"),
    (0xE192_1F9F, "ldrex r1, [r2]"),
    (0xE183_1F92, "strex r1, r2, [r3]"),
    (0xE1B4_2F9F, "ldrexd r2, r3, [r4]"),
    (0xE1A4_1F92, "strexd r1, r2, r3, [r4]"),
    (0xE1D2_1F9F, "ldrexb r1, [r2]"),
    (0xE1C3_1F92, "strexb r1, r2, [r3]"),
    (0xE1F2_1F9F, "ldrexh r1, [r2]"),
    (0xE1E3_1F92, "strexh r1, r2, [r3]"),
    (0xE6BF_1F32, "rev r1, r2"),
    (0xE6BF_1FB2, "rev16 r1, r2"),
    (0xE6FF_1FB2, "revsh r1, r2"),
    (0xE6A8_1F32, "ssat16 r1, #9, r2"),
    (0xE6E9_1F32, "usat16 r1, #9, r2"),
    (0xE682_1FB3, "sel r1, r2, r3"),
    (0xE682_1473, "sxtab16 r1, r2, r3, ror #8"),
    (0xE68F_1073, "sxtb16 r1, r3"),
    (0xE6A2_1873, "sxtab r1, r2, r3, ror #16"),
    (0xE6AF_1073, "sxtb r1, r3"),
    (0xE6B2_1C73, "sxtah r1, r2, r3, ror #24"),
    (0xE6C2_1073, "uxtab16 r1, r2, r3"),
    (0xE6E2_1073, "uxtab r1, r2, r3"),
    (0xE6F2_1073, "uxtah r1, r2, r3"),
    (0xE682_1F93, "pkhbt r1, r2, r3, lsl #31"),
    (0xE682_1053, "pkhtb r1, r2, r3, asr #32"),
    (0xE6BF_1052, "ssat r1, #32, r2, asr #32"),
    (0xE6FF_1192, "usat r1, #31, r2, lsl #3"),
    (0xE612_1F13, "sadd16 r1, r2, r3"),
    (0xE622_1F33, "qasx r1, r2, r3"),
    (0xE632_1F53, "shsax r1, r2, r3"),
    (0xE652_1F73, "usub16 r1, r2, r3"),
    (0xE662_1F93, "uqadd8 r1, r2, r3"),
    (0xE672_1FF3, "uhsub8 r1, r2, r3"),
    (0xE701_4332, "smladx r1, r2, r3, r4"),
    (0xE701_F312, "smuad r1, r2, r3"),
    (0xE701_4352, "smlsd r1, r2, r3, r4"),
    (0xE742_1433, "smlaldx r1, r2, r3, r4"),
    (0xE742_1473, "smlsldx r1, r2, r3, r4"),
    (0xE751_4332, "smmlar r1, r2, r3, r4"),
    (0xE751_43D2, "smmls r1, r2, r3, r4"),
    (0xE781_4312, "usada8 r1, r2, r3, r4"),
    (0xE781_F312, "usad8 r1, r2, r3"),
    (0xFD12_1504, "ldc2 p5, c1, [r2, #-16]"),
    (0xFD32_1504, "ldc2 p5, c1, [r2, #-16]!"),
    (0xFCB2_1504, "ldc2 p5, c1, [r2], #16"),
    (0xFDD2_1504, "ldc2l p5, c1, [r2, #16]"),
    (0xFDF2_1504, "ldc2l p5, c1, [r2, #16]!"),
    (0xFC62_1504, "stc2l p5, c1, [r2], #-16"),
    (0xFD52_1500, "ldc2l p5, c1, [r2, #-0]"),
    (0xFD92_1500, "ldc2 p5, c1, [r2]"),
    (0xFE32_1504, "cdp2 p5, #3, c1, c2, c4, #0"),
    (0xFE02_1514, "mcr2 p5, #0, r1, c2, c4, #0"),
    (0xFE12_1514, "mrc2 p5, #0, r1, c2, c4, #0"),
    (0xFE12_F514, "mrc2 p5, #0, apsr_nzcv, c2, c4, #0"),
    (0xFB00_0004, "blx 0x0000801a"),
    (0xFAFF_FFFE, "blx 0x00008000"),
    (0xFBFF_FFFE, "blx 0x00008002"),
    (0xF5D1_F004, "pld [r1, #4]"),
    (0xF5D1_F000, "pld [r1]"),
    (0xF551_F000, "pld [r1, #-0]"),
    (0xF7D1_F002, "pld [r1, r2]"),
    (0xF751_F002, "pld [r1, -r2]"),
    (0xF7D1_F122, "pld [r1, r2, lsr #2]"),
    (0xF7D1_F022, "pld [r1, r2, lsr #32]"),
    (0xF7D1_F142, "pld [r1, r2, asr #2]"),
    (0xF7D1_F062, "pld [r1, r2, rrx]"),
    (0xF7D1_F162, "pld [r1, r2, ror #2]"),
    (0xF101_0000, "setend le"),
    (0xF108_00C0, "cpsie if"),
    (0xF10E_01D3, "cpsid aif, #19"),
    (0xF108_0040, "cpsie f"),
    (0xF84D_0513, "srsda sp, #19"),
    (0xF86D_0513, "srsda sp!, #19"),
    (0xF8CD_0513, "srsia sp, #19"),
    (0xF9CD_0513, "srsib sp, #19"),
    (0xF9ED_0513, "srsib sp!, #19"),
    (0xF94D_0513, "srsdb sp, #19"),
    (0xF813_0A00, "rfeda r3"),
    (0xF833_0A00, "rfeda r3!"),
    (0xF893_0A00, "rfeia r3"),
    (0xF913_0A00, "rfedb r3"),
    (0xF933_0A00, "rfedb r3!"),
    (0xF993_0A00, "rfeib r3"),
    (0xF9B3_0A00, "rfeib r3!"),
    (0x012F_FF33, "blxeq r3"),
    (0x112F_FF23, "bxjne r3"),
    (0x016F_1F12, "clzeq r1, r2"),
    (0x0103_1052, "qaddeq r1, r2, r3"),
    (0x3101_4382, "smlabbcc r1, r2, r3, r4"),
    (0xE101_43C2, "smlabt r1, r2, r3, r4"),
    (0xE101_43E2, "smlatt r1, r2, r3, r4"),
    (0xE121_4382, "smlawb r1, r2, r3, r4"),
    (0xE121_03E2, "smulwt r1, r2, r3"),
    (0x0142_1483, "smlalbbeq r1, r2, r3, r4"),
    (0xE142_14A3, "smlaltb r1, r2, r3, r4"),
    (0xE142_14E3, "smlaltt r1, r2, r3, r4"),
    (0xE161_0382, "smulbb r1, r2, r3"),
    (0xE161_03A2, "smultb r1, r2, r3"),
    (0xE161_03C2, "smulbt r1, r2, r3"),
    (0xE1C4_20D8, "ldrd r2, r3, [r4, #8]"),
    (0xE144_20D8, "ldrd r2, r3, [r4, #-8]"),
    (0xE164_20D8, "ldrd r2, r3, [r4, #-8]!"),
    (0xE0C4_20D8, "ldrd r2, r3, [r4], #8"),
    (0xE044_20D8, "ldrd r2, r3, [r4], #-8"),
    (0xE184_20D6, "ldrd r2, r3, [r4, r6]"),
    (0xE1A4_20D6, "ldrd r2, r3, [r4, r6]!"),
    (0xE104_20D6, "ldrd r2, r3, [r4, -r6]"),
    (0xE124_20D6, "ldrd r2, r3, [r4, -r6]!"),
    (0xE084_20D6, "ldrd r2, r3, [r4], r6"),
    (0xE004_20D6, "ldrd r2, r3, [r4], -r6"),
    (0xE1C4_20F8, "strd r2, r3, [r4, #8]"),
    (0xE1C4_20F0, "strd r2, r3, [r4]"),
    (0xE144_20F0, "strd r2, r3, [r4, #-0]"),
    (0xE1CF_20D8, "ldrd r2, r3, [pc, #8]"),
    (0x01C4_20D8, "ldrdeq r2, r3, [r4, #8]"),
    (0xE1C4_C0D8, "ldrd r12, sp, [r4, #8]"),
    (0xEC43_2704, "mcrr p7, #0, r2, r3, c4"),
    (0xEC43_27F4, "mcrr p7, #15, r2, r3, c4"),
    (0x0192_1F9F, "ldrexeq r1, [r2]"),
    (0xE1B4_CF9F, "ldrexd r12, sp, [r4]"),
    (0x01A4_1F92, "strexdeq r1, r2, r3, [r4]"),
    (0x01D2_1F9F, "ldrexbeq r1, [r2]"),
    (0x06BF_1F32, "reveq r1, r2"),
    (0x06BF_1FB2, "rev16eq r1, r2"),
    (0xE6A0_1F32, "ssat16 r1, #1, r2"),
    (0xE6AF_1F32, "ssat16 r1, #16, r2"),
    (0xE6E0_1F32, "usat16 r1, #0, r2"),
    (0x0682_1473, "sxtab16eq r1, r2, r3, ror #8"),
    (0xE682_1073, "sxtab16 r1, r2, r3"),
    (0xE68F_1C73, "sxtb16 r1, r3, ror #24"),
    (0xE6A2_1073, "sxtab r1, r2, r3"),
    (0xE6AF_1873, "sxtb r1, r3, ror #16"),
    (0xE6B2_1073, "sxtah r1, r2, r3"),
    (0xE6BF_1473, "sxth r1, r3, ror #8"),
    (0xE6CF_1073, "uxtb16 r1, r3"),
    (0xE6EF_1073, "uxtb r1, r3"),
    (0xE6FF_1073, "uxth r1, r3"),
    (0xE6FF_1473, "uxth r1, r3, ror #8"),
    (0xE682_1013, "pkhbt r1, r2, r3"),
    (0xE682_1213, "pkhbt r1, r2, r3, lsl #4"),
    (0xE682_1253, "pkhtb r1, r2, r3, asr #4"),
    (0x0682_1053, "pkhtbeq r1, r2, r3, asr #32"),
    (0xE6A0_1012, "ssat r1, #1, r2"),
    (0xE6BF_1212, "ssat r1, #32, r2, lsl #4"),
    (0xE6BF_1252, "ssat r1, #32, r2, asr #4"),
    (0xE6E0_1012, "usat r1, #0, r2"),
    (0xE6FF_1212, "usat r1, #31, r2, lsl #4"),
    (0xE6FF_1052, "usat r1, #31, r2, asr #32"),
    (0xE6E8_1252, "usat r1, #8, r2, asr #4"),
    (0x0612_1F13, "sadd16eq r1, r2, r3"),
    (0xE612_1F33, "sasx r1, r2, r3"),
    (0xE612_1F53, "ssax r1, r2, r3"),
    (0xE612_1F73, "ssub16 r1, r2, r3"),
    (0xE612_1F93, "sadd8 r1, r2, r3"),
    (0xE612_1FF3, "ssub8 r1, r2, r3"),
    (0xE622_1F13, "qadd16 r1, r2, r3"),
    (0xE632_1F13, "shadd16 r1, r2, r3"),
    (0xE652_1F13, "uadd16 r1, r2, r3"),
    (0xE662_1F13, "uqadd16 r1, r2, r3"),
    (0xE672_1F13, "uhadd16 r1, r2, r3"),
    (0xE701_4312, "smlad r1, r2, r3, r4"),
    (0xE701_F332, "smuadx r1, r2, r3"),
    (0x0701_4312, "smladeq r1, r2, r3, r4"),
    (0xE701_4372, "smlsdx r1, r2, r3, r4"),
    (0xE701_F352, "smusd r1, r2, r3"),
    (0xE701_F372, "smusdx r1, r2, r3"),
    (0xE742_1413, "smlald r1, r2, r3, r4"),
    (0xE742_1453, "smlsld r1, r2, r3, r4"),
    (0xE751_4312, "smmla r1, r2, r3, r4"),
    (0xE751_F312, "smmul r1, r2, r3"),
    (0xE751_F332, "smmulr r1, r2, r3"),
    (0xE751_43F2, "smmlsr r1, r2, r3, r4"),
    (0x0781_F312, "usad8eq r1, r2, r3"),
    (0xE120_0070, "bkpt #0"),
    (0xE12F_FF7F, "bkpt #65535"),
];

const THUMB_TEXT: &[(u16, &str)] = &[
    (0x47C8, "blx r9"),
    (0xE880, "blx.lo #128"),
    (0xBE12, "bkpt #18"),
    (0x4611, "mov r1, r2"),
    (0xB211, "sxth r1, r2"),
    (0xB251, "sxtb r1, r2"),
    (0xB291, "uxth r1, r2"),
    (0xB2D1, "uxtb r1, r2"),
    (0xBA11, "rev r1, r2"),
    (0xBA51, "rev16 r1, r2"),
    (0xBAD1, "revsh r1, r2"),
    (0xB658, "setend be"),
    (0xB650, "setend le"),
    (0xB667, "cpsie aif"),
    (0xB672, "cpsid i"),
    (0xB661, "cpsie f"),
    (0xB662, "cpsie i"),
    (0xB664, "cpsie a"),
    (0xB671, "cpsid f"),
    (0xB677, "cpsid aif"),
    (0x4780, "blx r0"),
    (0x47F0, "blx lr"),
    (0xBE00, "bkpt #0"),
    (0xBEFF, "bkpt #255"),
    (0x4600, "mov r0, r0"),
    (0xB23F, "sxth r7, r7"),
];

fn arm(opcode: u32, level: Arch) -> std::string::String {
    Arm {
        opcode,
        address: ADDRESS,
        level,
    }
    .to_string()
}

fn thumb(opcode: u16, level: Arch) -> std::string::String {
    Thumb { opcode, level }.to_string()
}

#[test]
fn every_arm_row_reads_back() {
    for &(word, text) in ARM_TEXT {
        assert_eq!(arm(word, Arch::V6K), text, "{word:08x}");
    }
    for row in ARM_ROWS {
        assert!(
            ARM_TEXT
                .iter()
                .any(|s| lookup_arm(s.0, Arch::V6K) == Some(row)),
            "{}",
            row.name
        );
    }
}

#[test]
fn every_thumb_row_reads_back() {
    for &(half, text) in THUMB_TEXT {
        assert_eq!(thumb(half, Arch::V6K), text, "{half:04x}");
    }
    for row in THUMB_ROWS {
        assert!(
            THUMB_TEXT
                .iter()
                .any(|s| lookup_thumb(s.0, Arch::V6K) == Some(row)),
            "{}",
            row.name
        );
    }
}

#[test]
fn unallocated_words_and_missing_levels_are_undefined() {
    // Parallel prefix 000, parallel operation 101, LDRD with an odd Rd, the space above CDP2.
    for word in [0xE602_1F13, 0xE612_1FB3, 0xE1E4_30D8, 0xFF00_0000] {
        assert_eq!(arm(word, Arch::V6K), "undefined", "{word:08x}");
    }
    // CLREX is ARMv6K, REV is ARMv6, CLZ is ARMv5T.
    assert_eq!(arm(0xF57F_F01F, Arch::V6), "undefined");
    assert_eq!(arm(0xE6BF_1F32, Arch::V5TEJ), "undefined");
    assert_eq!(arm(0xE16F_1F12, Arch::V5T), "clz r1, r2");
    assert_eq!(thumb(0xE801, Arch::V6K), "undefined");
    assert_eq!(thumb(0xBA11, Arch::V5TE), "undefined");
    // ARMv4T instructions are not additions (module header).
    assert_eq!(arm(0xE1A0_0000, Arch::V6K), "undefined");
    assert_eq!(thumb(0x46C0, Arch::V6K), "undefined");
}

#[test]
fn combined_disassembler_gives_every_addition_precedence() {
    use crate::disasm::Instruction;

    for &(opcode, text) in ARM_TEXT {
        let instruction = Instruction {
            opcode,
            address: ADDRESS,
            thumb: false,
            level: Arch::V6K,
        };
        assert_eq!(instruction.to_string(), text, "{opcode:08x}");
    }
    for &(opcode, text) in THUMB_TEXT {
        let instruction = Instruction {
            opcode: u32::from(opcode),
            address: ADDRESS,
            thumb: true,
            level: Arch::V6,
        };
        assert_eq!(instruction.to_string(), text, "{opcode:04x}");
    }
}

#[test]
fn combined_msr_preserves_status_fields_and_rotated_immediates() {
    use crate::disasm::{Arm7Instruction, Instruction};

    for (opcode, text) in [
        (0xE128_F000, "msr cpsr_f, r0"),
        (0xE121_F000, "msr cpsr_c, r0"),
        (0x016F_F00E, "msreq spsr_fsxc, lr"),
        (0xE328_F102, "msr cpsr_f, #0x80000000"),
        (0x1366_F0FF, "msrne spsr_sx, #0xff"),
        (0xE120_F001, ".word 0xe120f001"), // empty mask
        (0xE128_F100, ".word 0xe128f100"), // reserved register bits
    ] {
        let instruction = Instruction {
            opcode,
            address: ADDRESS,
            thumb: false,
            level: Arch::V6,
        };
        assert_eq!(instruction.to_string(), text, "{opcode:08x}");
    }
    let legacy = Arm7Instruction {
        opcode: 0xE128_F000,
        address: ADDRESS,
    };
    assert_eq!(legacy.to_string(), "msr cpsr, r0");
}

#[test]
fn combined_disassembler_falls_back_only_for_base_instructions() {
    use crate::disasm::Instruction;
    use crate::{ArmCore, Cpu, V6};

    let arm_at = |opcode, level| {
        Instruction {
            opcode,
            address: ADDRESS,
            thumb: false,
            level,
        }
        .to_string()
    };
    for (word, expected) in [
        (0xE1A0_0000, "mov r0, r0"),
        (0xEAFF_FFFE, "b 0x00008000"),
        (0xE12F_FF1E, "bx lr"),
        (0xEE32_15C4, "cdp p5, #3, c1, c2, c4, #6"),
        (0x1E72_15D4, "mrcne p5, #3, r1, c2, c4, #6"),
        (0xEE62_15D4, "mcr p5, #3, r1, c2, c4, #6"),
        (0xE1E4_30D8, "undefined"), // odd LDRD, not the GBA's STRH
        (0xF57F_F01F, "undefined"),
        (0xE1D2_1F9F, "undefined"),
        (0xE192_1F9E, "undefined"),
        (0xE182_2F93, "undefined"),
    ] {
        assert_eq!(arm_at(word, Arch::V6), expected, "{word:08x}");
    }
    assert_eq!(arm_at(0xE192_1F9F, Arch::V4T), "undefined");
    assert_eq!(arm_at(0xE1E4_20D8, Arch::V4T), "undefined");
    assert_eq!(arm_at(0xEE72_15D4, Arch::V4T), "undefined");
    assert_eq!(arm_at(0xEE72_15D4, Arch::V5T), "mrc p5, #3, r1, c2, c4, #6");
    let mut cpu = ArmCore::<V6>::new();
    cpu.state.r[15] = ADDRESS + 8;
    cpu.state.pipe[0] = 0xFA00_0004;
    assert_eq!(cpu.disassemble().to_string(), "blx 0x00008018");
    cpu.state.cpsr |= crate::cpu::BIT_T;
    cpu.state.r[15] = ADDRESS + 4;
    cpu.state.pipe[0] = 0xE7FE;
    assert_eq!(cpu.disassemble().to_string(), "b 0x00008000");
    cpu.state.pipe[0] = 0x47F0;
    assert_eq!(cpu.disassemble().to_string(), "blx lr");
    assert_eq!(
        Cpu::from_state(cpu.state).disassemble().to_string(),
        "bx lr"
    );
}
