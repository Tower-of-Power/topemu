// SPDX-License-Identifier: MPL-2.0
//! Filtered ARM60 architectural comparisons against the pinned ARM7TDMI vectors.
//! File layout follows the repository's `ARMv4T` vector runner. `ARMv3` note 14
//! describes the partition and filters. Cycle timing and ARM60-only behavior
//! are exercised by the synthetic unit tests.

#![allow(
    clippy::cast_possible_truncation,
    reason = "register and byte fields have fixed widths"
)]

use std::collections::BTreeSet;
use std::path::PathBuf;

use top_arm::armv3::{Arm60, Arm60Config, Arm60Mode, Armv3Class, PSR_MASK, class_of};
use top_arm::{Bus, Cycle, Dir, Kind, Lines};

const INCLUDED: [&str; 16] = [
    "arm_b_bl",
    "arm_cdp",
    "arm_data_proc_immediate",
    "arm_data_proc_immediate_shift",
    "arm_data_proc_register_shift",
    "arm_ldm_stm",
    "arm_ldr_str_immediate_offset",
    "arm_ldr_str_register_offset",
    "arm_mcr_mrc",
    "arm_mrs",
    "arm_msr_imm",
    "arm_msr_reg",
    "arm_mul_mla",
    "arm_stc_ldc",
    "arm_swi",
    "arm_swp",
];
const ARMV4_ONLY: [&str; 4] = [
    "arm_bx",
    "arm_ldrh_strh",
    "arm_ldrsb_ldrsh",
    "arm_mull_mlal",
];
const CONFIG: Arm60Config = Arm60Config::st018(0);

#[test]
fn armv3_vector_partition() {
    let names = include_str!("vectors.sha256")
        .lines()
        .map(|line| {
            line.split_whitespace()
                .nth(1)
                .unwrap()
                .strip_suffix(".json.bin")
                .unwrap()
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(names.len(), 45);
    let include = BTreeSet::from(INCLUDED);
    let exclude = BTreeSet::from(ARMV4_ONLY);
    assert!(include.is_disjoint(&exclude));
    assert!(include.is_subset(&names));
    assert!(exclude.is_subset(&names));
    let thumb: BTreeSet<_> = names
        .difference(&include)
        .copied()
        .filter(|name| !exclude.contains(name))
        .collect();
    assert_eq!(thumb.len(), 25);
    assert!(thumb.iter().all(|name| name.starts_with("thumb_")));
}

type Registers = [u32; 40];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Transaction {
    kind: u32,
    size: u32,
    addr: u32,
    data: u32,
    access: u32,
}

struct Vector {
    initial: Registers,
    final_state: Registers,
    transactions: Vec<Transaction>,
    opcode: u32,
    base: u32,
}

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn state(bytes: &[u8], start: usize) -> Registers {
    std::array::from_fn(|i| word(bytes, start + 8 + 4 * i))
}

fn vectors(mut bytes: &[u8], limit: usize) -> impl Iterator<Item = Vector> + '_ {
    assert_eq!(word(bytes, 0), 0xD33D_BAE0);
    let count = word(bytes, 4) as usize;
    bytes = &bytes[8..];
    (0..count.min(limit)).map(move |_| {
        let total = word(bytes, 0) as usize;
        let final_start = 4 + word(bytes, 4) as usize;
        let tx_start = final_start + word(bytes, final_start) as usize;
        let op_start = tx_start + word(bytes, tx_start) as usize;
        let result = Vector {
            initial: state(bytes, 4),
            final_state: state(bytes, final_start),
            transactions: (0..word(bytes, tx_start + 8) as usize)
                .map(|i| {
                    let offset = tx_start + 12 + i * 24;
                    Transaction {
                        kind: word(bytes, offset),
                        size: word(bytes, offset + 4),
                        addr: word(bytes, offset + 8),
                        data: word(bytes, offset + 12),
                        access: word(bytes, offset + 20),
                    }
                })
                .collect(),
            opcode: word(bytes, op_start + 8),
            base: word(bytes, op_start + 12),
        };
        bytes = &bytes[total..];
        result
    })
}

fn exclude_vector(vector: &Vector) -> bool {
    use Armv3Class as Class;
    let valid =
        |psr| psr & 0x20 == 0 && Arm60Mode::from_bits(psr).is_some_and(|mode| !mode.is_26bit());
    let initial = &vector.initial;
    if !valid(initial[31]) || !valid(vector.final_state[31]) {
        return true;
    }
    let user = initial[31] & 31 == 0x10;
    let op = initial[37];
    let rn = (op >> 16) & 15;
    let rd = (op >> 12) & 15;
    let rs = (op >> 8) & 15;
    let rm = op & 15;
    match class_of(op) {
        Class::Mul => rn == rm || [rn, rd, rs, rm].contains(&15),
        Class::MsrImm | Class::MsrReg => {
            let value = if class_of(op) == Class::MsrReg {
                if rm == 15 {
                    return true;
                }
                let cpu = load_cpu(initial);
                cpu.state().r[rm as usize]
            } else {
                (op & 255).rotate_right(((op >> 8) & 15) * 2)
            };
            let control = op & 0x0001_0000 != 0;
            // The ARM7TDMI reads CPSR M4 as 1 and ignores writes to it. The ARM60
            // stores 0 and enters a 26-bit mode, so the two cannot be compared.
            let enters_26bit = control && !user && op & 0x0040_0000 == 0 && value & 0x10 == 0;
            op & 0x0006_0000 != 0 || (control && value & 0x20 != 0) || enters_26bit
        }
        Class::DpImm | Class::DpReg => {
            let reg_shift = class_of(op) == Class::DpReg && op & 0x10 != 0;
            // User mode has no SPSR to restore. The vectors write the ALU flags
            // instead, which the ARM60 data sheet does not support (U-1017).
            (user && rd == 15 && op & 0x0010_0000 != 0)
                || (reg_shift && rs == 15)
                || vector.final_state[15] & 3 != 0
        }
        Class::Mrs => rd == 15,
        Class::Single => {
            let writeback = op & 0x0100_0000 == 0 || op & 0x0020_0000 != 0;
            (rn == 15 && writeback) || (rd == 15 && vector.final_state[15] & 3 != 0)
        }
        Class::Block => op as u16 == 0 || rn == 15 || vector.final_state[15] & 3 != 0,
        Class::Swp => [rn, rd, rm].contains(&15),
        _ => false,
    }
}

fn load_cpu(initial: &Registers) -> Arm60 {
    let mut scalars = Arm60::power_on(CONFIG);
    scalars.r.copy_from_slice(&initial[..16]);
    scalars.cpsr = initial[31] & PSR_MASK;
    for (saved, value) in scalars.spsr.iter_mut().zip(&initial[32..37]) {
        *saved = value & PSR_MASK;
    }
    scalars.fiq_hi.copy_from_slice(&initial[16..21]);
    scalars.bank = [
        [initial[13], initial[14]],
        [initial[21], initial[22]],
        [initial[27], initial[28]],
        [initial[23], initial[24]],
        [initial[25], initial[26]],
        [initial[29], initial[30]],
    ];
    let slot = Arm60Mode::from_bits(scalars.cpsr).unwrap().bank_slot();
    if slot == 1 {
        scalars.r[8..13].swap_with_slice(&mut scalars.fiq_hi);
    }
    [scalars.r[13], scalars.r[14]] = scalars.bank[slot];
    let mut cpu = Arm60::from_state(CONFIG, scalars);
    assert!(cpu.seed_pipeline(initial[15], [initial[37], initial[38]]));
    cpu
}

fn registers(cpu: &Arm60) -> Registers {
    let mut result = [0; 40];
    let scalars = cpu.state();
    result[..16].copy_from_slice(&scalars.r);
    for reg in 8..=14 {
        result[reg] = cpu.reg_in(Arm60Mode::Usr32, reg).unwrap();
        result[reg + 8] = cpu.reg_in(Arm60Mode::Fiq32, reg).unwrap();
    }
    for (mode, offset) in [
        (Arm60Mode::Svc32, 23),
        (Arm60Mode::Abt32, 25),
        (Arm60Mode::Irq32, 27),
        (Arm60Mode::Und32, 29),
    ] {
        result[offset] = cpu.reg_in(mode, 13).unwrap();
        result[offset + 1] = cpu.reg_in(mode, 14).unwrap();
    }
    result[31] = scalars.cpsr;
    result[32..37].copy_from_slice(&scalars.spsr);
    result[37..39].copy_from_slice(&scalars.pipe);
    result
}

struct VectorBus<'a> {
    vector: &'a Vector,
    read_index: usize,
    actual: Vec<Transaction>,
}
impl Bus for VectorBus<'_> {
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        if cycle.kind == Kind::I {
            return 0;
        }
        let addr = cycle.address;
        let size = cycle.size as u32;
        // The vector generator propagates the first sequential flag from bus history.
        // On SWP read its trace omits LOCK, which ARM60 drives on both halves.
        let mut access = u32::from(cycle.kind == Kind::S)
            | (u32::from(cycle.fetch) << 1)
            | (u32::from(cycle.lock && cycle.dir == Dir::Write) << 3);
        if self.actual.is_empty() {
            access = (access & !1) | (self.vector.initial[39] & 1);
        }
        let (kind, data) = match (cycle.dir, cycle.fetch) {
            (Dir::Read, true) => (
                0,
                if addr == self.vector.base {
                    self.vector.opcode
                } else {
                    addr
                },
            ),
            (Dir::Write, _) => (2, value),
            (Dir::Read, false) => {
                let found = self.vector.transactions[self.read_index..]
                    .iter()
                    .enumerate()
                    .find(|(_, tx)| tx.kind == 1 && tx.addr == addr);
                match found {
                    Some((index, tx)) => {
                        self.read_index += index + 1;
                        (1, tx.data)
                    }
                    None => (1, 0),
                }
            }
        };
        let data = if size == 1 { data & 255 } else { data };
        self.actual.push(Transaction {
            kind,
            size,
            addr,
            data,
            access,
        });
        data
    }
}

fn compare(vector: &Vector) -> Result<(), String> {
    let mut cpu = load_cpu(&vector.initial);
    let mut bus = VectorBus {
        vector,
        read_index: 0,
        actual: Vec::new(),
    };
    cpu.step_bus(&mut bus, Lines::default());
    let mut expected = vector.final_state;
    for status in &mut expected[31..37] {
        *status &= PSR_MASK;
    }
    let mut actual = registers(&cpu);
    if class_of(vector.initial[37]) == Armv3Class::Mul {
        // ARM7TDMI leaves C meaningless. ARM60 preserves C (U-1015 baseline).
        actual[31] &= !(1 << 29);
        expected[31] &= !(1 << 29);
    }
    if let Some(index) = (0..39).find(|&index| actual[index] != expected[index]) {
        return Err(format!(
            "word {index}: {:08x} != {:08x}",
            actual[index], expected[index]
        ));
    }
    if bus.actual != vector.transactions {
        return Err(format!(
            "transactions: {:?} != {:?}",
            bus.actual, vector.transactions
        ));
    }
    Ok(())
}

/// One condition-AL opcode with R1 = `source`, ready to run at `0x100`.
fn synthetic(opcode: u32, cpsr: u32, source: u32) -> Vector {
    let mut initial = [0; 40];
    initial[1] = source;
    initial[15] = 0x108;
    initial[31] = cpsr;
    initial[32..37].fill(0x4000_0010);
    initial[37] = opcode;
    initial[38] = 0xE1A0_0000;
    let mut final_state = initial;
    final_state[15] = 0x10C;
    Vector {
        initial,
        final_state,
        transactions: Vec::new(),
        opcode,
        base: 0x100,
    }
}

/// Step a filtered case and return the CPSR and R15 that the ARM60 leaves.
fn step_filtered(vector: &Vector) -> [u32; 2] {
    assert!(exclude_vector(vector), "{:08x}", vector.opcode);
    let mut cpu = load_cpu(&vector.initial);
    let mut bus = VectorBus {
        vector,
        read_index: 0,
        actual: Vec::new(),
    };
    cpu.step_bus(&mut bus, Lines::default());
    [cpu.state().cpsr, cpu.state().r[15]]
}

#[test]
fn user_flag_setting_pc_write_keeps_cpsr() {
    // MOVS PC, R1. ARMv3 notes 6 and 14, U-1017.
    let movs = 0xE1B0_F001;
    assert_eq!(
        step_filtered(&synthetic(movs, 0x2000_0010, 0x8000_0200)),
        [0x2000_0010, 0x8000_0208]
    );
    // In a privileged mode the same opcode restores SPSR and stays compared.
    assert!(!exclude_vector(&synthetic(movs, 0x2000_0013, 0x8000_0200)));
    // Without S there is nothing to filter.
    assert!(!exclude_vector(&synthetic(
        movs & !0x0010_0000,
        0x2000_0010,
        0x8000_0200
    )));
}

#[test]
fn privileged_msr_with_m4_clear_enters_a_26bit_mode() {
    // MSR CPSR, R1 with M[4:0] = 00001 (FIQ26). ARMv3 notes 4, 9 and 14.
    let msr = 0xE129_F001;
    let mut vector = synthetic(msr, 0x0000_0013, 0x8000_0001);
    vector.initial[15] = 0x7400_0108;
    vector.base = 0x7400_0100;
    // The PC keeps bits 25:2 only.
    assert_eq!(step_filtered(&vector), [0x8000_0001, 0x10C]);
    // User mode cannot write the control bits, and M4 = 1 selects a 32-bit mode.
    assert!(!exclude_vector(&synthetic(msr, 0x10, 0x8000_0001)));
    assert!(!exclude_vector(&synthetic(msr, 0x13, 0x8000_0011)));
    // The filter covers CPSR only: an SPSR write changes no mode.
    assert!(!exclude_vector(&synthetic(
        msr | 0x0040_0000,
        0x13,
        0x8000_0001
    )));
}

#[test]
#[ignore = "needs the SingleStepTests ARM7TDMI files in TOP_ARM_VECTORS"]
fn armv3_single_step_vectors() {
    let dir = PathBuf::from(std::env::var_os("TOP_ARM_VECTORS").expect("set TOP_ARM_VECTORS"));
    let limit = std::env::var("TOP_ARM_VECTOR_LIMIT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2000);
    let limit = if limit == 0 { usize::MAX } else { limit };
    let only = std::env::var("TOP_ARM_VECTOR_ONLY").ok();
    let mut failed = Vec::new();
    let mut files = 0;
    for name in INCLUDED {
        if only
            .as_ref()
            .is_some_and(|filter| !name.contains(filter.as_str()))
        {
            continue;
        }
        files += 1;
        let bytes = std::fs::read(dir.join(format!("{name}.json.bin"))).unwrap();
        let mut exercised = 0;
        let mut failures = 0;
        for (index, vector) in vectors(&bytes, limit).enumerate() {
            if exclude_vector(&vector) {
                continue;
            }
            exercised += 1;
            if let Err(why) = compare(&vector) {
                if failures < 2 {
                    eprintln!(
                        "{name} case {index}, opcode {:08x}: {why}",
                        vector.initial[37]
                    );
                }
                failures += 1;
            }
        }
        assert!(exercised > 0, "{name}: no cases passed the filters");
        if failures > 0 {
            failed.push((name, failures, exercised));
        }
    }
    assert!(files > 0, "no included files matched the filter");
    assert!(failed.is_empty(), "{failed:?}");
}
