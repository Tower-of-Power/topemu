// SPDX-License-Identifier: MPL-2.0
//! Exhaustive verification of the SH-4 exception and interrupt priority tables
//! against `docs/research/dc/sh4-exceptions.tsv` and `Intc` arbitration.

use std::collections::{BTreeMap, BTreeSet};

use top_sh7750::Confidence;
use top_sh7750::exception::{
    self, CauseRegister, EXCEPTION_TABLE, Exception, INTERRUPT_TABLE, IRL_ENCODED_TABLE,
    IRL_SEPARATE_TABLE, Interrupt, IprRegister, IrqPriority, Maskability, Semantics, Vector,
};
use top_sh7750::intc::{Intc, Request};
use top_sh7750::peripherals::intc::{ICR, ICR_IRLM, IPRA, IPRB, IPRC};

const EXCEPTIONS_TSV: &str = include_str!("../../../docs/research/dc/sh4-exceptions.tsv");

const ALL_EXCEPTIONS: [Exception; 23] = [
    Exception::PowerOnReset,
    Exception::ManualReset,
    Exception::HudiReset,
    Exception::InstructionTlbMultipleHit,
    Exception::DataTlbMultipleHit,
    Exception::UserBreakBefore,
    Exception::InstructionAddressError,
    Exception::InstructionTlbMiss,
    Exception::InstructionTlbProtection,
    Exception::IllegalInstruction,
    Exception::SlotIllegalInstruction,
    Exception::FpuDisable,
    Exception::SlotFpuDisable,
    Exception::DataAddressErrorRead,
    Exception::DataAddressErrorWrite,
    Exception::DataTlbMissRead,
    Exception::DataTlbMissWrite,
    Exception::DataTlbProtectionRead,
    Exception::DataTlbProtectionWrite,
    Exception::FpuException,
    Exception::InitialPageWrite,
    Exception::Trapa,
    Exception::UserBreakAfter,
];

const ALL_INTERRUPTS: [Interrupt; 26] = [
    Interrupt::Nmi,
    Interrupt::Tuni0,
    Interrupt::Tuni1,
    Interrupt::Tuni2,
    Interrupt::Ticpi2,
    Interrupt::RtcAti,
    Interrupt::RtcPri,
    Interrupt::RtcCui,
    Interrupt::SciEri,
    Interrupt::SciRxi,
    Interrupt::SciTxi,
    Interrupt::SciTei,
    Interrupt::WdtIti,
    Interrupt::RefRcmi,
    Interrupt::RefRovi,
    Interrupt::Hudi,
    Interrupt::Gpio,
    Interrupt::Dmte0,
    Interrupt::Dmte1,
    Interrupt::Dmte2,
    Interrupt::Dmte3,
    Interrupt::Dmae,
    Interrupt::ScifEri,
    Interrupt::ScifRxi,
    Interrupt::ScifBri,
    Interrupt::ScifTxi,
];

#[test]
fn exception_table_completeness_uniqueness_and_priority_order() {
    assert_eq!(EXCEPTION_TABLE.len(), ALL_EXCEPTIONS.len());
    let mut seen = BTreeSet::new();
    let mut decode_stage_2_4 = Vec::new();
    let mut completions = Vec::new();
    let mut dbr_redirects = Vec::new();

    for (i, row) in EXCEPTION_TABLE.iter().enumerate() {
        assert!(
            seen.insert(row.exception as u8),
            "duplicate exception {:?}",
            row.exception
        );
        assert_eq!(row.exception.info(), row);
        assert_eq!(row.exception.code(), row.code);
        assert_eq!(row.exception.vector(), row.vector);
        assert_eq!(row.exception.priority(), (row.level, row.order));
        assert_eq!(row.exception.semantics(), row.semantics);
        assert_eq!(row.exception.maskability(), row.maskability);
        assert_eq!(
            row.exception.completion(),
            row.semantics == Semantics::Completion
        );
        assert_eq!(row.exception.is_reset(), row.semantics == Semantics::Reset);
        assert_eq!(row.register, CauseRegister::Expevt);
        assert_eq!(row.code & 0x1F, 0, "{:?}", row.exception);
        assert!(row.code <= 0xFFE, "{:?}", row.exception);
        assert_eq!(row.confidence, Confidence::Official);
        assert!(!row.source.is_empty());

        if i > 0 {
            let prev = &EXCEPTION_TABLE[i - 1];
            assert!(
                (prev.level, prev.order) <= (row.level, row.order),
                "non-monotonic priority between {:?} and {:?}",
                prev.exception,
                row.exception
            );
        }

        if row.level == 1 {
            assert_eq!(row.vector, Vector::Reset, "{:?}", row.exception);
            assert_eq!(row.semantics, Semantics::Reset, "{:?}", row.exception);
            assert_eq!(
                row.maskability,
                Maskability::Unmaskable,
                "{:?}",
                row.exception
            );
            assert!(!row.dbr_redirect, "{:?}", row.exception);
        } else {
            assert_eq!(row.level, 2, "{:?}", row.exception);
            assert!(
                matches!(row.vector, Vector::General | Vector::TlbMiss),
                "{:?}",
                row.exception
            );
            assert_ne!(row.semantics, Semantics::Reset, "{:?}", row.exception);
            if row.dbr_redirect {
                assert_eq!(
                    row.maskability,
                    Maskability::MaskedByBl,
                    "{:?}",
                    row.exception
                );
                dbr_redirects.push(row.exception);
            } else {
                assert_eq!(
                    row.maskability,
                    Maskability::ResetOnBl,
                    "{:?}",
                    row.exception
                );
            }
            if row.semantics == Semantics::Completion {
                completions.push(row.exception);
            }
            if (row.level, row.order) == (2, 4) {
                decode_stage_2_4.push(row.exception);
            }
        }
    }

    for ex in ALL_EXCEPTIONS {
        assert!(seen.contains(&(ex as u8)), "missing {ex:?}");
    }
    assert_eq!(completions, [Exception::Trapa, Exception::UserBreakAfter]);
    assert_eq!(
        dbr_redirects,
        [Exception::UserBreakBefore, Exception::UserBreakAfter]
    );
    assert_eq!(
        decode_stage_2_4,
        [
            Exception::IllegalInstruction,
            Exception::SlotIllegalInstruction,
            Exception::FpuDisable,
            Exception::SlotFpuDisable,
            Exception::Trapa,
        ]
    );
}

#[test]
fn interrupt_table_completeness_uniqueness_and_tie_order() {
    assert_eq!(INTERRUPT_TABLE.len(), ALL_INTERRUPTS.len());
    let mut seen_variants = BTreeSet::new();
    let mut seen_codes = BTreeSet::new();

    for (i, row) in INTERRUPT_TABLE.iter().enumerate() {
        assert!(
            seen_variants.insert(row.interrupt as u8),
            "duplicate interrupt {:?}",
            row.interrupt
        );
        assert!(
            seen_codes.insert(row.code),
            "duplicate INTEVT code {:#05X}",
            row.code
        );
        assert_eq!(row.interrupt.info(), row);
        assert_eq!(row.interrupt.code(), row.code);
        assert_eq!(row.interrupt.level(), row.level);
        assert_eq!(row.interrupt.tie_rank(), row.tie_rank);
        assert_eq!(row.interrupt.irq_priority(), row.irq_priority);
        assert_eq!(row.interrupt.maskability(), row.maskability);
        assert_eq!(row.register, CauseRegister::Intevt);
        assert_eq!(row.vector, Vector::Interrupt);
        assert_eq!(row.semantics, Semantics::Completion);
        assert_eq!(row.code & 0x1F, 0, "{:?}", row.interrupt);
        assert!(row.code <= 0xFFE, "{:?}", row.interrupt);
        assert_eq!(row.confidence, Confidence::Official);
        assert!(!row.source.is_empty());

        if i == 0 {
            assert_eq!(row.interrupt, Interrupt::Nmi);
            assert_eq!(row.level, 3);
            assert_eq!(row.tie_rank, 0);
            assert_eq!(row.irq_priority, IrqPriority::Fixed(16));
            assert_eq!(row.maskability, Maskability::BlUnlessNmib);
            assert_eq!(row.tie_confidence, Confidence::Official);
        } else {
            assert_ne!(row.interrupt, Interrupt::Nmi);
            assert_eq!(row.level, 4);
            assert!(row.tie_rank >= 20, "{:?}", row.interrupt);
            assert_eq!(row.maskability, Maskability::BlAndImask);
            assert_eq!(row.tie_confidence, Confidence::InferredHigh);
            match row.irq_priority {
                IrqPriority::Ipr { shift, .. } => {
                    assert!(matches!(shift, 0 | 4 | 8 | 12), "{:?}", row.interrupt);
                }
                IrqPriority::Fixed(_) => panic!("on-chip source must use IPR: {:?}", row.interrupt),
            }
            let prev = &INTERRUPT_TABLE[i - 1];
            assert!(
                (prev.level, prev.tie_rank) < (row.level, row.tie_rank),
                "non-strict ordering between {:?} and {:?}",
                prev.interrupt,
                row.interrupt
            );
        }
    }

    for irq in ALL_INTERRUPTS {
        assert!(seen_variants.contains(&(irq as u8)), "missing {irq:?}");
    }
}

#[test]
fn irl_tables_and_helpers_are_consistent() {
    let onchip_codes: BTreeSet<u32> = INTERRUPT_TABLE.iter().map(|row| row.code).collect();
    let min_onchip_tie = INTERRUPT_TABLE
        .iter()
        .filter(|row| row.level == 4)
        .map(|row| row.tie_rank)
        .min()
        .expect("on-chip interrupts");

    let mut irl_codes = BTreeSet::new();
    for (i, row) in IRL_ENCODED_TABLE.iter().enumerate() {
        let encoded = u32::from(row.index);
        assert_eq!(usize::from(row.index), i);
        assert_eq!(row.register, CauseRegister::Intevt);
        assert_eq!(row.vector, Vector::Interrupt);
        assert_eq!(row.level, 4);
        assert_eq!(row.semantics, Semantics::Completion);
        assert_eq!(row.maskability, Maskability::BlAndImask);
        assert_eq!(row.tie_rank, 1);
        assert!(row.tie_rank < min_onchip_tie);
        assert_eq!(exception::irl_code(encoded), Some(row.code));
        assert_eq!(exception::irl_level(encoded), u32::from(row.irq_priority));
        assert!(irl_codes.insert(row.code));
        assert!(!onchip_codes.contains(&row.code));
        if i > 0 {
            assert!(IRL_ENCODED_TABLE[i - 1].irq_priority > row.irq_priority);
            assert!(IRL_ENCODED_TABLE[i - 1].code < row.code);
        }
    }
    assert_eq!(exception::irl_code(15), None);
    assert_eq!(exception::irl_level(15), 0);

    for (i, row) in IRL_SEPARATE_TABLE.iter().enumerate() {
        assert_eq!(usize::from(row.index), i);
        assert_eq!(row.register, CauseRegister::Intevt);
        assert_eq!(row.vector, Vector::Interrupt);
        assert_eq!(row.level, 4);
        assert_eq!(row.semantics, Semantics::Completion);
        assert_eq!(row.maskability, Maskability::BlAndImask);
        assert_eq!(row.tie_rank, 1);
        let encoded_match = IRL_ENCODED_TABLE
            .iter()
            .find(|enc| enc.irq_priority == row.irq_priority)
            .expect("matching encoded IRL level");
        assert_eq!(row.code, encoded_match.code);
        if i > 0 {
            assert!(IRL_SEPARATE_TABLE[i - 1].irq_priority > row.irq_priority);
        }
    }
}

fn format_semantics(s: Semantics) -> &'static str {
    match s {
        Semantics::Reset => "reset",
        Semantics::ReExecution => "re-execution",
        Semantics::Completion => "completion",
    }
}

fn format_maskability(m: Maskability) -> &'static str {
    match m {
        Maskability::Unmaskable => "unmaskable",
        Maskability::ResetOnBl => "reset-on-bl",
        Maskability::MaskedByBl => "masked-by-bl",
        Maskability::BlUnlessNmib => "bl-unless-nmib",
        Maskability::BlAndImask => "bl-and-imask",
    }
}

fn format_confidence(c: Confidence) -> &'static str {
    match c {
        Confidence::Official => "official",
        Confidence::InferredHigh => "inferred-high",
        Confidence::Unknown => "unknown",
    }
}

fn format_register(r: CauseRegister) -> &'static str {
    match r {
        CauseRegister::Expevt => "EXPEVT",
        CauseRegister::Intevt => "INTEVT",
    }
}

fn format_target(vector: Vector, dbr_redirect: bool) -> &'static str {
    match (vector, dbr_redirect) {
        (Vector::Reset, false) => "0xA0000000",
        (Vector::General, false) => "VBR+0x100",
        (Vector::General, true) => "VBR+0x100|DBR",
        (Vector::TlbMiss, false) => "VBR+0x400",
        (Vector::Interrupt, false) => "VBR+0x600",
        other => panic!("unexpected vector combination: {other:?}"),
    }
}

fn format_irq_priority(p: IrqPriority) -> String {
    match p {
        IrqPriority::Fixed(level) => level.to_string(),
        IrqPriority::Ipr { register, shift } => {
            let name = match register {
                IprRegister::Ipra => "IPRA",
                IprRegister::Iprb => "IPRB",
                IprRegister::Iprc => "IPRC",
            };
            format!("{name}.{shift}")
        }
    }
}

fn tsv_interrupt_name(interrupt: Interrupt) -> &'static str {
    match interrupt {
        Interrupt::Nmi => "NMI",
        Interrupt::Hudi => "H-UDI",
        Interrupt::Gpio => "GPIO.GPIOI",
        Interrupt::Dmte0 => "DMAC.DMTE0",
        Interrupt::Dmte1 => "DMAC.DMTE1",
        Interrupt::Dmte2 => "DMAC.DMTE2",
        Interrupt::Dmte3 => "DMAC.DMTE3",
        Interrupt::Dmae => "DMAC.DMAE",
        Interrupt::Tuni0 => "TMU0.TUNI0",
        Interrupt::Tuni1 => "TMU1.TUNI1",
        Interrupt::Tuni2 => "TMU2.TUNI2",
        Interrupt::Ticpi2 => "TMU2.TICPI2",
        Interrupt::RtcAti => "RTC.ATI",
        Interrupt::RtcPri => "RTC.PRI",
        Interrupt::RtcCui => "RTC.CUI",
        Interrupt::SciEri => "SCI.ERI",
        Interrupt::SciRxi => "SCI.RXI",
        Interrupt::SciTxi => "SCI.TXI",
        Interrupt::SciTei => "SCI.TEI",
        Interrupt::ScifEri => "SCIF.ERI",
        Interrupt::ScifRxi => "SCIF.RXI",
        Interrupt::ScifBri => "SCIF.BRI",
        Interrupt::ScifTxi => "SCIF.TXI",
        Interrupt::WdtIti => "WDT.ITI",
        Interrupt::RefRcmi => "REF.RCMI",
        Interrupt::RefRovi => "REF.ROVI",
    }
}

fn expected_tsv_rows() -> BTreeMap<String, Vec<String>> {
    let mut expected = BTreeMap::new();
    for row in EXCEPTION_TABLE {
        let name = format!("{:?}", row.exception);
        let class = if row.level == 1 { "reset" } else { "general" };
        let fields = vec![
            name.clone(),
            class.to_string(),
            row.level.to_string(),
            row.order.to_string(),
            format_register(row.register).to_string(),
            format!("0x{:03X}", row.code),
            format_target(row.vector, row.dbr_redirect).to_string(),
            "-".to_string(),
            "-".to_string(),
            format_semantics(row.semantics).to_string(),
            format_maskability(row.maskability).to_string(),
            row.source.to_string(),
            format_confidence(row.confidence).to_string(),
            "-".to_string(),
        ];
        assert!(expected.insert(name, fields).is_none());
    }
    for row in INTERRUPT_TABLE {
        let name = tsv_interrupt_name(row.interrupt).to_string();
        let (tie, tie_conf) = if row.interrupt == Interrupt::Nmi {
            ("-".to_string(), "-".to_string())
        } else {
            (
                row.tie_rank.to_string(),
                format_confidence(row.tie_confidence).to_string(),
            )
        };
        let fields = vec![
            name.clone(),
            "interrupt".to_string(),
            row.level.to_string(),
            "-".to_string(),
            format_register(row.register).to_string(),
            format!("0x{:03X}", row.code),
            format_target(row.vector, false).to_string(),
            format_irq_priority(row.irq_priority),
            tie,
            format_semantics(row.semantics).to_string(),
            format_maskability(row.maskability).to_string(),
            row.source.to_string(),
            format_confidence(row.confidence).to_string(),
            tie_conf,
        ];
        assert!(expected.insert(name, fields).is_none());
    }
    for row in IRL_ENCODED_TABLE {
        let name = format!("IRL={:X}", row.index);
        let fields = vec![
            name.clone(),
            "interrupt".to_string(),
            row.level.to_string(),
            "-".to_string(),
            format_register(row.register).to_string(),
            format!("0x{:03X}", row.code),
            format_target(row.vector, false).to_string(),
            row.irq_priority.to_string(),
            row.tie_rank.to_string(),
            format_semantics(row.semantics).to_string(),
            format_maskability(row.maskability).to_string(),
            row.source.to_string(),
            format_confidence(row.confidence).to_string(),
            format_confidence(row.tie_confidence).to_string(),
        ];
        assert!(expected.insert(name, fields).is_none());
    }
    for row in IRL_SEPARATE_TABLE {
        let name = format!("IRL{}", row.index);
        let fields = vec![
            name.clone(),
            "interrupt".to_string(),
            row.level.to_string(),
            "-".to_string(),
            format_register(row.register).to_string(),
            format!("0x{:03X}", row.code),
            format_target(row.vector, false).to_string(),
            row.irq_priority.to_string(),
            row.tie_rank.to_string(),
            format_semantics(row.semantics).to_string(),
            format_maskability(row.maskability).to_string(),
            row.source.to_string(),
            format_confidence(row.confidence).to_string(),
            format_confidence(row.tie_confidence).to_string(),
        ];
        assert!(expected.insert(name, fields).is_none());
    }
    expected
}

#[test]
fn exception_and_interrupt_tables_match_research_tsv() {
    let mut expected = expected_tsv_rows();
    assert_eq!(expected.len(), 68);

    let mut lines = EXCEPTIONS_TSV.lines();
    assert_eq!(
        lines.next(),
        Some(
            "event\tclass\tlevel\torder\tregister\tcode\ttarget\tirq_priority\ttie\tsemantics\tmaskability\tsource\tconfidence\ttie_confidence"
        )
    );

    let mut row_count = 0usize;
    for line in lines {
        let cols: Vec<String> = line.split('\t').map(str::to_string).collect();
        assert_eq!(cols.len(), 14, "malformed row: {line}");
        let want = expected
            .remove(&cols[0])
            .unwrap_or_else(|| panic!("unexpected or duplicate TSV row: {}", cols[0]));
        assert_eq!(cols, want, "mismatch for {}", cols[0]);
        row_count += 1;
    }

    assert_eq!(row_count, 68);
    assert!(
        expected.is_empty(),
        "table entries missing from TSV: {:?}",
        expected.keys().collect::<Vec<_>>()
    );
}

#[test]
fn intc_arbitration_matches_interrupt_table_for_all_sources() {
    let mut intc = Intc::new();
    for reg in [IPRA, IPRB, IPRC] {
        assert!(intc.write(reg, 0x5555));
    }

    // Activate all 25 on-chip interrupts in reverse tie-break order: every step
    // must strictly override the previously selected source at the same level.
    for row in INTERRUPT_TABLE.iter().rev() {
        if row.interrupt == Interrupt::Nmi {
            continue;
        }
        intc.set_source(row.interrupt, true);
        assert_eq!(
            intc.request(),
            Some(Request {
                code: row.code,
                level: 5,
            }),
            "{:?} (tie_rank {}) should beat lower-ranked sources",
            row.interrupt,
            row.tie_rank
        );
    }

    // IRL at equal level 5 (pin encoding 10) must beat even H-UDI (tie_rank 20).
    let irl5 = &IRL_ENCODED_TABLE[10];
    assert_eq!(irl5.irq_priority, 5);
    intc.set_irl(u32::from(irl5.index));
    assert_eq!(
        intc.request(),
        Some(Request {
            code: irl5.code,
            level: 5,
        })
    );

    // Independent IRL mode matches IRL_SEPARATE_TABLE.
    intc = Intc::new();
    assert!(intc.write(ICR, ICR_IRLM));
    for row in IRL_SEPARATE_TABLE.iter().rev() {
        let pin = u32::from(row.index);
        // Active-low: pins 0..pin stay high (1); pin and higher stay low (0).
        let pins = (1_u32 << pin) - 1;
        intc.set_irl(pins);
        assert_eq!(
            intc.request(),
            Some(Request {
                code: row.code,
                level: u32::from(row.irq_priority),
            }),
            "IRL{}",
            row.index
        );
    }

    // Verify each on-chip interrupt responds exclusively to its documented IPR field.
    for row in INTERRUPT_TABLE {
        let IrqPriority::Ipr { register, shift } = row.irq_priority else {
            continue;
        };
        let addr = match register {
            IprRegister::Ipra => IPRA,
            IprRegister::Iprb => IPRB,
            IprRegister::Iprc => IPRC,
        };
        let mut isolated = Intc::new();
        isolated.set_source(row.interrupt, true);
        assert!(isolated.write(addr, 9_u16 << shift));
        assert_eq!(
            isolated.request(),
            Some(Request {
                code: row.code,
                level: 9,
            }),
            "{:?} IPR field",
            row.interrupt
        );
    }
}
