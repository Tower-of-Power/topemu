// SPDX-License-Identifier: MPL-2.0
//! Register-only instruction semantics, checked with whole algorithms
//! (division sequences against Rust division) and worked examples.
use top_sh7750::decode;
use top_sh7750::isa::execute_register;
use top_sh7750::regs::{Registers, fpscr, sr};

fn run(regs: &mut Registers, words: &[u16]) {
    for &word in words {
        assert!(
            execute_register(regs, decode::decode(word), word),
            "{word:04X} is not a register-only form"
        );
    }
}

/// Runs one word with R1 = `n` and R2 = `m`; returns R1 and T.
fn binary(word: u16, n: u32, m: u32, t: bool) -> (u32, bool) {
    let mut regs = Registers::power_on();
    regs.r[1] = n;
    regs.r[2] = m;
    regs.sr |= u32::from(t);
    run(&mut regs, &[word]);
    (regs.r[1], regs.sr & sr::T != 0)
}

const SAMPLES: [u32; 12] = [
    0,
    1,
    2,
    7,
    0xFFFF,
    0x1_0000,
    0x1234_5678,
    0x7FFF_FFFF,
    0x8000_0000,
    0x8000_0001,
    0xDEAD_BEEF,
    0xFFFF_FFFF,
];

#[test]
fn unsigned_64_by_32_division() {
    // DIV0U; 32 × (ROTCL R3; DIV1 R2,R1); ROTCL R3: R1:R3 ÷ R2 → R3.
    for high in SAMPLES {
        for low in SAMPLES {
            for divisor in SAMPLES {
                if high >= divisor {
                    continue; // The quotient does not fit.
                }
                let mut regs = Registers::power_on();
                (regs.r[1], regs.r[2], regs.r[3]) = (high, divisor, low);
                run(&mut regs, &[0x0019]);
                for _ in 0..32 {
                    run(&mut regs, &[0x4324, 0x3124]);
                }
                run(&mut regs, &[0x4324]);
                let dividend = (u64::from(high) << 32) | u64::from(low);
                assert_eq!(
                    u64::from(regs.r[3]),
                    dividend / u64::from(divisor),
                    "{dividend:X} / {divisor:X}"
                );
            }
        }
    }
}

#[test]
fn signed_32_by_32_division() {
    // R2 ÷ R0 → R2, with the ones' complement correction of the dividend.
    const PREPARE: [u16; 6] = [
        0x6323, // MOV R2,R3
        0x4324, // ROTCL R3
        0x311A, // SUBC R1,R1
        0x233A, // XOR R3,R3
        0x323A, // SUBC R3,R2
        0x2107, // DIV0S R0,R1
    ];
    for dividend in SAMPLES.map(u32::cast_signed) {
        for divisor in SAMPLES.map(u32::cast_signed) {
            let Some(quotient) = dividend.checked_div(divisor) else {
                continue;
            };
            let mut regs = Registers::power_on();
            regs.r[0] = divisor.cast_unsigned();
            regs.r[2] = dividend.cast_unsigned();
            run(&mut regs, &PREPARE);
            for _ in 0..32 {
                run(&mut regs, &[0x4224, 0x3104]);
            }
            // ROTCL R2; MOV #0,R3; ADDC R3,R2.
            run(&mut regs, &[0x4224, 0xE300, 0x323E]);
            assert_eq!(regs.r[2].cast_signed(), quotient, "{dividend} / {divisor}");
        }
    }
}

#[test]
fn div1_reads_the_divisor_before_the_shift() {
    // DIV1 R1,R1 with Q = M = 0 and T = 1: 0x80000001 − 0x40000000.
    assert_eq!(binary(0x3114, 0x4000_0000, 0, true), (0x4000_0001, true));
}

#[test]
fn carry_and_overflow() {
    // ADDC, SUBC, NEGC.
    assert_eq!(binary(0x312E, 0xFFFF_FFFF, 0, true), (0, true));
    assert_eq!(binary(0x312E, 1, 0xFFFF_FFFF, false), (0, true));
    assert_eq!(binary(0x312E, 1, 1, true), (3, false));
    assert_eq!(binary(0x312A, 0, 0, true), (0xFFFF_FFFF, true));
    assert_eq!(binary(0x312A, 5, 3, true), (1, false));
    assert_eq!(binary(0x612A, 9, 0, false), (0, false));
    assert_eq!(binary(0x612A, 9, 1, true), (0xFFFF_FFFE, true));
    // ADDV, SUBV.
    assert_eq!(binary(0x312F, 0x7FFF_FFFF, 1, false), (0x8000_0000, true));
    assert_eq!(binary(0x312F, 0xFFFF_FFFF, 1, true), (0, false));
    assert_eq!(binary(0x312B, 0x8000_0000, 1, false), (0x7FFF_FFFF, true));
}

#[test]
fn dynamic_shifts() {
    let right = |amount: u32| 0_u32.wrapping_sub(amount);
    // SHAD R2,R1.
    assert_eq!(binary(0x412C, 0x8000_0001, 4, false).0, 0x10);
    assert_eq!(binary(0x412C, 0x8000_0000, right(4), false).0, 0xF800_0000);
    assert_eq!(binary(0x412C, 0x8000_0000, right(32), false).0, 0xFFFF_FFFF);
    assert_eq!(binary(0x412C, 0x7FFF_FFFF, right(32), false).0, 0);
    // SHLD R2,R1.
    assert_eq!(binary(0x412D, 0x8000_0000, right(4), false).0, 0x0800_0000);
    assert_eq!(binary(0x412D, 0xFFFF_FFFF, right(32), false).0, 0);
    // Only the low five bits count when the amount is not negative.
    assert_eq!(binary(0x412D, 1, 0x21, false).0, 2);
}

#[test]
fn shifts_and_rotates_with_t() {
    // ROTL, ROTR, ROTCL, ROTCR, SHLL, SHLR, SHAR of R1.
    assert_eq!(binary(0x4104, 0x8000_0000, 0, false), (1, true));
    assert_eq!(binary(0x4105, 1, 0, false), (0x8000_0000, true));
    assert_eq!(binary(0x4124, 0x8000_0000, 0, true), (1, true));
    assert_eq!(binary(0x4125, 2, 0, true), (0x8000_0001, false));
    assert_eq!(binary(0x4100, 0x8000_0001, 0, false), (2, true));
    assert_eq!(binary(0x4101, 0x8000_0001, 0, false), (0x4000_0000, true));
    assert_eq!(binary(0x4121, 0x8000_0001, 0, false), (0xC000_0000, true));
}

#[test]
fn compares() {
    let t = |word, n, m| binary(word, n, m, false).1;
    let minus = 0xFFFF_FFFF;
    assert!(t(0x3122, minus, 1) && !t(0x3122, 1, minus)); // CMP/HS
    assert!(!t(0x3123, minus, 1) && t(0x3123, 1, minus)); // CMP/GE
    assert!(!t(0x3126, 1, 1) && t(0x3126, 2, 1)); // CMP/HI
    assert!(!t(0x3127, 1, 1) && t(0x3127, 1, minus)); // CMP/GT
    assert!(t(0x4111, 0, 0) && !t(0x4115, 0, 0)); // CMP/PZ, CMP/PL
    // CMP/STR: any byte in the same position.
    assert!(t(0x212C, 0x1122_3344, 0xAA22_BBCC));
    assert!(!t(0x212C, 0x1122_3344, 0x2211_4433));
}

#[test]
fn transfers_and_products() {
    assert_eq!(binary(0x6128, 0, 0x1122_3344, false).0, 0x1122_4433); // SWAP.B
    assert_eq!(binary(0x6129, 0, 0x1122_3344, false).0, 0x3344_1122); // SWAP.W
    assert_eq!(
        binary(0x212D, 0x1122_3344, 0x5566_7788, false).0,
        0x7788_1122 // XTRCT
    );
    assert_eq!(binary(0x612E, 0, 0x80, false).0, 0xFFFF_FF80); // EXTS.B
    assert_eq!(binary(0x612D, 0, 0xFFFF_8000, false).0, 0x8000); // EXTU.W

    let mut regs = Registers::power_on();
    (regs.r[1], regs.r[2]) = (0xFFFF_FFFF, 2);
    run(&mut regs, &[0x312D]); // DMULS.L
    assert_eq!((regs.mach, regs.macl), (0xFFFF_FFFF, 0xFFFF_FFFE));
    run(&mut regs, &[0x3125]); // DMULU.L
    assert_eq!((regs.mach, regs.macl), (1, 0xFFFF_FFFE));
    run(&mut regs, &[0x212F]); // MULS.W leaves MACH alone
    assert_eq!((regs.mach, regs.macl), (1, 0xFFFF_FFFE));
    run(&mut regs, &[0x212E]); // MULU.W
    assert_eq!((regs.mach, regs.macl), (1, 0x1_FFFE));
}

#[test]
fn ldc_sr_reads_its_source_before_the_bank_swap() {
    let mut regs = Registers::power_on();
    regs.r[0] = 0x4000_0000; // MD only: bank 0 becomes visible.
    regs.r_bank[0] = 0x1234;
    run(&mut regs, &[0x400E]);
    assert_eq!(regs.sr, sr::MD);
    assert_eq!(regs.r[0], 0x1234);
    assert_eq!(regs.r_bank[0], 0x4000_0000);
    // STC R0_BANK,R1 reaches the hidden copy.
    run(&mut regs, &[0x0182]);
    assert_eq!(regs.r[1], 0x4000_0000);
}

#[test]
fn fmov_pairs_and_fpu_flags() {
    let mut regs = Registers::power_on();
    regs.fr[2] = 0x1111_1111;
    regs.fr[3] = 0x2222_2222;
    run(&mut regs, &[0xF42C]); // FMOV FR2,FR4: one cell.
    assert_eq!((regs.fr[4], regs.fr[5]), (0x1111_1111, 0));
    run(&mut regs, &[0xF3FD]); // FSCHG
    assert_ne!(regs.fpscr & fpscr::SZ, 0);
    run(&mut regs, &[0xF42C]); // FMOV DR2,DR4: a pair.
    assert_eq!((regs.fr[4], regs.fr[5]), (0x1111_1111, 0x2222_2222));
    run(&mut regs, &[0xF72C]); // FMOV DR2,XD6
    assert_eq!((regs.xf[6], regs.xf[7]), (0x1111_1111, 0x2222_2222));
    run(&mut regs, &[0xFBFD]); // FRCHG swaps the banks.
    assert_eq!((regs.fr[6], regs.fr[7]), (0x1111_1111, 0x2222_2222));

    run(&mut regs, &[0xF09D, 0xF04D]); // FLDI1 FR0; FNEG FR0
    assert_eq!(f32::from_bits(regs.fr[0]).to_bits(), (-1.0_f32).to_bits());
    run(&mut regs, &[0xF05D, 0xF01D]); // FABS FR0; FLDS FR0,FPUL
    assert_eq!(regs.fpul, 1.0_f32.to_bits());
}

#[test]
fn other_forms_are_refused_and_change_nothing() {
    let mut regs = Registers::power_on();
    regs.r[1] = 0x8C00_0000;
    let before = regs;
    // MOV.L @R1,R2; BRA; FADD; TRAPA; an undefined word.
    for word in [0x6212, 0xA000, 0xF010, 0xC300, 0xFFFD] {
        assert!(!execute_register(&mut regs, decode::decode(word), word));
        assert_eq!(regs, before, "{word:04X}");
    }
}
