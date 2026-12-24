// SPDX-License-Identifier: MPL-2.0
//! Canonical `PowerPC` 603 mnemonics from \[2] appendix F. The nonbranch words
//! below were assembled with LLVM for `powerpc/603` where the assembler
//! supports the corresponding base or simplified form.

use top_ppc::disassemble;

fn check(cases: &[(u32, &str)]) {
    for &(word, expected) in cases {
        let mut text = String::new();
        disassemble(word, 0, &mut text).expect("a String takes any text");
        assert_eq!(text, expected, "{word:08x}");
    }
}

#[test]
fn immediate_integer_and_condition_mnemonics() {
    check(&[
        (0x6000_0000, "nop"),
        (0x3860_FFFB, "li r3,-5"),
        (0x3C60_FFFB, "lis r3,-5"),
        (0x3864_0010, "la r3,16(r4)"),
        (0x3864_FFFB, "subi r3,r4,5"),
        (0x3C64_FFFB, "subis r3,r4,5"),
        (0x3064_FFFB, "subic r3,r4,5"),
        (0x3464_FFFB, "subic. r3,r4,5"),
        (0x7C64_2C51, "subo. r3,r5,r4"),
        (0x7C64_2C11, "subco. r3,r5,r4"),
        (0x7C64_1B78, "mr r4,r3"),
        (0x7C64_1B79, "mr. r4,r3"),
        (0x7C64_18F8, "not r4,r3"),
        (0x7C64_18F9, "not. r4,r3"),
        (0x7C6F_F120, "mtcr r3"),
        (0x7C04_2800, "cmpw r4,r5"),
        (0x7D04_2840, "cmplw cr2,r4,r5"),
        (0x2D04_FFFB, "cmpwi cr2,r4,-5"),
        (0x2804_FFFF, "cmplwi r4,0xffff"),
        (0x4CE7_3982, "crclr 7"),
        (0x4CE7_3A42, "crset 7"),
        (0x4CE9_4B82, "crmove 7,9"),
        (0x4CE9_4842, "crnot 7,9"),
    ]);
}

#[test]
fn rotate_shift_and_field_mnemonics() {
    check(&[
        (0x5464_383E, "rotlwi r4,r3,7"),
        (0x5464_D83E, "rotrwi r4,r3,5"),
        (0x5C64_283E, "rotlw r4,r3,r5"),
        (0x5464_402F, "slwi. r4,r3,8"),
        (0x5464_C23E, "srwi r4,r3,8"),
        (0x5464_043E, "clrlwi r4,r3,16"),
        (0x5464_001E, "clrrwi r4,r3,16"),
        (0x5464_2236, "clrlslwi r4,r3,12,4"),
        (0x5464_280E, "extlwi r4,r3,8,5"),
        (0x5464_6E3E, "extrwi r4,r3,8,5"),
        (0x5064_A326, "inslwi r4,r3,8,12"),
        (0x5064_6326, "insrwi r4,r3,8,12"),
        (0x5464_3F04, "rlwinm r4,r3,7,28,2"),
        (0x5064_2954, "rlwimi r4,r3,5,5,10"),
    ]);
}

#[test]
fn register_and_immediate_traps() {
    check(&[
        (0x7FE0_0008, "trap"),
        (0x7E04_2808, "twlt r4,r5"),
        (0x7E84_2808, "twle r4,r5"),
        (0x7C84_2808, "tweq r4,r5"),
        (0x7D84_2808, "twge r4,r5"),
        (0x7D04_2808, "twgt r4,r5"),
        (0x7F04_2808, "twne r4,r5"),
        (0x7C44_2808, "twllt r4,r5"),
        (0x7CC4_2808, "twlle r4,r5"),
        (0x7CA4_2808, "twlge r4,r5"),
        (0x7C24_2808, "twlgt r4,r5"),
        (0x0E04_FFFB, "twlti r4,-5"),
        (0x0E84_FFFB, "twlei r4,-5"),
        (0x0C84_FFFB, "tweqi r4,-5"),
        (0x0D84_FFFB, "twgei r4,-5"),
        (0x0D04_FFFB, "twgti r4,-5"),
        (0x0F04_FFFB, "twnei r4,-5"),
        (0x0C44_FFFB, "twllti r4,-5"),
        (0x0CC4_FFFB, "twllei r4,-5"),
        (0x0CA4_FFFB, "twlgei r4,-5"),
        (0x0C24_FFFB, "twlgti r4,-5"),
        (0x7CE4_2808, "tw 7,r4,r5"),
        (0x0FE4_0005, "twi 31,r4,5"),
    ]);
}

#[test]
fn named_special_purpose_registers() {
    check(&[
        (0x7C61_02A6, "mfxer r3"),
        (0x7C68_02A6, "mflr r3"),
        (0x7C69_02A6, "mfctr r3"),
        (0x7C72_02A6, "mfdsisr r3"),
        (0x7C73_02A6, "mfdar r3"),
        (0x7C76_02A6, "mfdec r3"),
        (0x7C79_02A6, "mfsdr1 r3"),
        (0x7C7A_02A6, "mfsrr0 r3"),
        (0x7C7B_02A6, "mfsrr1 r3"),
        (0x7C7A_42A6, "mfear r3"),
        (0x7C7F_42A6, "mfpvr r3"),
        (0x7C61_03A6, "mtxer r3"),
        (0x7C68_03A6, "mtlr r3"),
        (0x7C69_03A6, "mtctr r3"),
        (0x7C72_03A6, "mtdsisr r3"),
        (0x7C73_03A6, "mtdar r3"),
        (0x7C76_03A6, "mtdec r3"),
        (0x7C79_03A6, "mtsdr1 r3"),
        (0x7C7A_03A6, "mtsrr0 r3"),
        (0x7C7B_03A6, "mtsrr1 r3"),
        (0x7C7A_43A6, "mtear r3"),
        (0x7C7C_43A6, "mttbl r3"),
        (0x7C7D_43A6, "mttbu r3"),
        (0x7C72_42A6, "mfsprg r3,2"),
        (0x7C73_43A6, "mtsprg 3,r3"),
        (0x7C70_82A6, "mfibatu r3,0"),
        (0x7C77_82A6, "mfibatl r3,3"),
        (0x7C78_82A6, "mfdbatu r3,0"),
        (0x7C7F_82A6, "mfdbatl r3,3"),
        (0x7C70_83A6, "mtibatu 0,r3"),
        (0x7C77_83A6, "mtibatl 3,r3"),
        (0x7C78_83A6, "mtdbatu 0,r3"),
        (0x7C7F_83A6, "mtdbatl 3,r3"),
        (0x7C6C_42A6, "mftb r3"),
        (0x7C6D_42A6, "mftbu r3"),
        (0x7C71_F2A6, "mfspr r3,977"),
        (0x7C7F_43A6, "mtspr 287,r3"),
        // The separate mftb opcode (XO 371), also used by the 603.
        (0x7C6C_42E6, "mftb r3"),
        (0x7C6D_42E6, "mftbu r3"),
    ]);
}

#[test]
fn nonmatching_operands_keep_the_base_form() {
    check(&[
        (0x3864_8000, "addi r3,r4,-32768"),
        (0x3064_0005, "addic r3,r4,5"),
        (0x6064_0000, "ori r4,r3,0x0"),
        (0x7C64_2B78, "or r4,r3,r5"),
        (0x7C64_28F8, "nor r4,r3,r5"),
        (0x4CE9_4A42, "creqv 7,9,9"),
        (0x4CE9_4982, "crxor 7,9,9"),
        (0x7C67_F120, "mtcrf 0x7f,r3"),
    ]);
}

#[test]
fn branches_spell_out_the_conditions_and_ctr_tests() {
    // BO and BI use the encodings in [2] appendix F. The displacement is 8.
    check(&[
        (0x4080_0008, "bge 0x00000008"),
        (0x4081_0008, "ble 0x00000008"),
        (0x4082_0008, "bne 0x00000008"),
        (0x4083_0008, "bns 0x00000008"),
        (0x4180_0008, "blt 0x00000008"),
        (0x4181_0008, "bgt 0x00000008"),
        (0x4182_0008, "beq 0x00000008"),
        (0x4183_0008, "bso 0x00000008"),
        (0x418A_000B, "beqla cr2,0x00000008"),
        (0x4200_0008, "bdnz 0x00000008"),
        (0x4240_0008, "bdz 0x00000008"),
        (0x4007_0008, "bdnzf 7,0x00000008"),
        (0x4047_0008, "bdzf 7,0x00000008"),
        (0x4107_0008, "bdnzt 7,0x00000008"),
        (0x4147_0008, "bdzt 7,0x00000008"),
        (0x4E80_0020, "blr"),
        (0x4E80_0021, "blrl"),
        (0x4E80_0420, "bctr"),
        (0x4E80_0421, "bctrl"),
        (0x4C8A_0021, "bnelrl cr2"),
        (0x4D82_0420, "beqctr"),
        (0x4E40_0020, "bdzlr"),
        (0x4D07_0021, "bdnztlrl 7"),
        (0x4280_0008, "bc 20,0,0x00000008"),
        (0x4207_0008, "bc 16,7,0x00000008"),
        (0x4E00_0420, "bcctr 16,0"),
    ]);
}

#[test]
fn branch_prediction_is_relative_to_the_603_default() {
    check(&[
        (0x40A2_0008, "bne+ 0x00000008"),
        (0x40A2_FFF8, "bne- 0xfffffff8"),
        (0x40A2_FFFA, "bnea- 0xfffffff8"),
        (0x4CA2_0020, "bnelr+"),
        (0x4DA2_0421, "beqctrl+"),
        (0x40E2_0008, "bc 7,2,0x00000008"),
    ]);

    let mut text = String::new();
    disassemble(0x40A2_0008, 0xFFFF_FFFC, &mut text).expect("a String takes any text");
    assert_eq!(text, "bne+ 0x00000004");
}
