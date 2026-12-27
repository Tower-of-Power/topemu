// SPDX-License-Identifier: MPL-2.0
//! Processor registers at the cut, in display order.

use alloc::{vec, vec::Vec};
use top_core::pippin::observe::{Cpu, PVR_603_VERSION};
use top_host_api::Register;

fn word(name: &'static str, value: u32) -> Register {
    Register {
        name,
        value: u64::from(value),
        bits: 32,
    }
}

fn wide(name: &'static str, value: u64) -> Register {
    Register {
        name,
        value,
        bits: 64,
    }
}

pub(super) fn snapshot(cpu: &Cpu) -> Vec<Register> {
    let r = &cpu.reg;
    let mut rows = vec![
        word("PC", r.pc),
        word("MSR", r.msr),
        word("CR", r.cr),
        word("LR", r.lr),
        word("CTR", r.ctr),
        word("XER", r.xer),
        word("FPSCR", r.fpscr),
        wide("TB", r.tb),
        word("DEC", r.dec),
        word("PVR", PVR_603_VERSION | u32::from(cpu.revision)),
        word("HID0", r.hid0),
        word("IABR", r.iabr),
        word("SRR0", r.srr0),
        word("SRR1", r.srr1),
        word("DAR", r.dar),
        word("DSISR", r.dsisr),
        word("EAR", r.ear),
        word("SDR1", r.sdr1),
        word("DMISS", r.dmiss),
        word("DCMP", r.dcmp),
        word("IMISS", r.imiss),
        word("ICMP", r.icmp),
        word("HASH1", r.hash1),
        word("HASH2", r.hash2),
        word("RPA", r.rpa),
    ];
    macro_rules! bank {
        ($name:literal, $values:expr, $make:ident, $($index:literal),+) => {
            rows.extend([$($make(concat!($name, $index), $values[$index])),+]);
        };
    }
    bank!(
        "R", r.gpr, word, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
        21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    );
    bank!(
        "F", r.fpr, wide, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
        21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    );
    bank!("SHADOW", r.shadow, word, 0, 1, 2, 3);
    bank!("SPRG", r.sprg, word, 0, 1, 2, 3);
    bank!(
        "SR", r.sr, word, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    );
    for (names, pairs) in [
        (
            [
                ["IBAT0U", "IBAT0L"],
                ["IBAT1U", "IBAT1L"],
                ["IBAT2U", "IBAT2L"],
                ["IBAT3U", "IBAT3L"],
            ],
            &r.ibat,
        ),
        (
            [
                ["DBAT0U", "DBAT0L"],
                ["DBAT1U", "DBAT1L"],
                ["DBAT2U", "DBAT2L"],
                ["DBAT3U", "DBAT3L"],
            ],
            &r.dbat,
        ),
    ] {
        for ([upper, lower], &[u, l]) in names.into_iter().zip(pairs) {
            rows.extend([word(upper, u), word(lower, l)]);
        }
    }
    rows
}
