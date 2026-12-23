// SPDX-License-Identifier: MPL-2.0
//! Differential test against the public `SingleStepTests` ARM7TDMI vector set (`v1/*.json.bin`).
//!
//! The vectors are media: they are never committed. Point `TOP_ARM_VECTORS` at a directory with
//! the `.json.bin` files fetched by hash (see `docs/process` and the test `README` below) and run
//! `cargo test -p top-arm --test vectors -- --ignored`. `TOP_ARM_VECTOR_LIMIT` caps the number of
//! cases per file (default 2000, 0 means all 20 000).
//!
//! File layout (binary form of the published JSON): `u32 magic 0xD33DBAE0`, `u32 count`, then per
//! test `i32 size`, the initial and final states (`i32 size`, 4 bytes skipped, 40 `u32`), the
//! transactions (`i32 size`, `i32 3`, `i32 count`, count x 6 `u32`) and the opcode block
//! (`i32 size`, 4 bytes skipped, opcode, base address). State words: R0-R15, FIQ R8-R14, SVC, ABT,
//! IRQ and UND R13-R14, CPSR, SPSR (FIQ, SVC, ABT, IRQ, UND), the two pipeline opcodes, access.
//!
//! The set was generated from a third-party emulator; where it disagrees with the specification
//! the difference is recorded in `armv4t.rs` (the vectors are an oracle for architectural state
//! and the order of bus transactions, not for cycle counts).

#![allow(
    clippy::cast_possible_truncation,
    clippy::many_single_char_names,
    clippy::too_many_lines,
    reason = "a test-only binary parser and reporter"
)]

use std::fmt::Write as _;
use std::path::PathBuf;

use top_arm::{Bus, Cpu, Cycle, Dir, Kind, Lines, Mode, Size, State};

/// The word at byte `p`, or why the file ends before it.
fn u32_at(b: &[u8], p: usize) -> Result<u32, String> {
    p.checked_add(4)
        .and_then(|end| b.get(p..end))
        .map(|word| u32::from_le_bytes(word.try_into().expect("four bytes")))
        .ok_or_else(|| {
            format!(
                "truncated vector file: no word at offset {p} of {}",
                b.len()
            )
        })
}

#[derive(Clone, Copy, Default)]
struct VState {
    r: [u32; 16],
    fiq: [u32; 7],
    svc: [u32; 2],
    abt: [u32; 2],
    irq: [u32; 2],
    und: [u32; 2],
    cpsr: u32,
    spsr: [u32; 5],
    pipe: [u32; 2],
    access: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tx {
    kind: u32,
    size: u32,
    addr: u32,
    data: u32,
    access: u32,
}

#[derive(Clone)]
struct Case {
    initial: VState,
    fin: VState,
    tx: Vec<Tx>,
    opcode: u32,
    base: u32,
}

fn parse_state(b: &[u8], p: usize) -> Result<(VState, usize), String> {
    let size = u32_at(b, p)? as usize;
    let v = (0..40)
        .map(|i| u32_at(b, p + 8 + 4 * i))
        .collect::<Result<Vec<u32>, _>>()?;
    let mut s = VState::default();
    s.r.copy_from_slice(&v[0..16]);
    s.fiq.copy_from_slice(&v[16..23]);
    s.svc.copy_from_slice(&v[23..25]);
    s.abt.copy_from_slice(&v[25..27]);
    s.irq.copy_from_slice(&v[27..29]);
    s.und.copy_from_slice(&v[29..31]);
    s.cpsr = v[31];
    s.spsr.copy_from_slice(&v[32..37]);
    s.pipe.copy_from_slice(&v[37..39]);
    s.access = v[39];
    Ok((s, size))
}

fn parse(b: &[u8], limit: usize) -> Result<Vec<Case>, String> {
    if u32_at(b, 0)? != 0xD33D_BAE0 {
        return Err("bad magic".to_owned());
    }
    let count = u32_at(b, 4)? as usize;
    let mut p = 8;
    let mut out = Vec::new();
    for _ in 0..count.min(limit) {
        let total = u32_at(b, p)? as usize;
        let start = p + 4;
        let (initial, s1) = parse_state(b, start)?;
        let (fin, s2) = parse_state(b, start + s1)?;
        let t = start + s1 + s2;
        let ts = u32_at(b, t)? as usize;
        let n = u32_at(b, t + 8)? as usize;
        let tx = (0..n)
            .map(|i| {
                let q = t + 12 + 24 * i;
                Ok(Tx {
                    kind: u32_at(b, q)?,
                    size: u32_at(b, q + 4)?,
                    addr: u32_at(b, q + 8)?,
                    data: u32_at(b, q + 12)?,
                    access: u32_at(b, q + 20)?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let o = t + ts;
        out.push(Case {
            initial,
            fin,
            tx,
            opcode: u32_at(b, o + 8)?,
            base: u32_at(b, o + 12)?,
        });
        p += total;
    }
    Ok(out)
}

const FLAG_C: u32 = 1 << 29;

fn mode_slot(m: u32) -> usize {
    match m & 0x1F {
        0x11 => 1,
        0x12 => 2,
        0x13 => 3,
        0x17 => 4,
        0x1B => 5,
        _ => 0,
    }
}

/// Multiplies leave C meaningless on `ARMv4T` (U-1463): the vectors' value is not modelled.
fn is_multiply(op: u32, thumb: bool) -> bool {
    if thumb {
        op & 0xFFC0 == 0x4340
    } else {
        let hi = (op >> 20) & 0xFF;
        (op >> 4) & 0xF == 9 && (hi <= 0x03 || (0x08..=0x0F).contains(&hi))
    }
}

/// The vectors keep R0-R15 as the user/system registers and the live R13/R14 of an exception
/// mode (and the live R8-R14 of FIQ) in the per-mode arrays, whichever mode is current.
fn load(v: &VState) -> Cpu {
    let mut s = State::reset();
    let cur = mode_slot(v.cpsr);
    s.cpsr = v.cpsr;
    s.spsr = v.spsr;
    s.pipe = v.pipe;
    s.r = v.r;
    s.slot = cur as u8;
    s.bank[0] = [v.r[13], v.r[14]];
    s.bank[1] = [v.fiq[5], v.fiq[6]];
    s.bank[2] = v.irq;
    s.bank[3] = v.svc;
    s.bank[4] = v.abt;
    s.bank[5] = v.und;
    // `fiq_hi` is the R8-R12 set that is not visible.
    s.fiq_hi.copy_from_slice(&v.fiq[0..5]);
    if cur == 1 {
        s.fiq_hi.copy_from_slice(&v.r[8..13]);
        s.r[8..13].copy_from_slice(&v.fiq[0..5]);
    }
    if cur != 0 {
        s.r[13] = s.bank[cur][0];
        s.r[14] = s.bank[cur][1];
    }
    Cpu { state: s }
}

/// Architectural state of `cpu` in the vector layout.
fn dump(cpu: &Cpu) -> VState {
    let s = &cpu.state;
    let cur = usize::from(s.slot);
    let mut o = VState {
        r: s.r,
        cpsr: s.cpsr,
        spsr: s.spsr,
        pipe: s.pipe,
        ..VState::default()
    };
    let bank = |slot: usize| {
        if slot == cur {
            [s.r[13], s.r[14]]
        } else {
            s.bank[slot]
        }
    };
    [o.r[13], o.r[14]] = bank(0);
    o.svc = bank(3);
    o.abt = bank(4);
    o.irq = bank(2);
    o.und = bank(5);
    if cur == 1 {
        o.r[8..13].copy_from_slice(&s.fiq_hi);
        o.fiq[0..5].copy_from_slice(&s.r[8..13]);
    } else {
        o.fiq[0..5].copy_from_slice(&s.fiq_hi);
    }
    [o.fiq[5], o.fiq[6]] = bank(1);
    o
}

struct Rig<'a> {
    case: &'a Case,
    used: Vec<bool>,
    log: Vec<Tx>,
    cycles: u32,
}

impl Bus for Rig<'_> {
    fn cycle(&mut self, c: Cycle, value: u32) -> u32 {
        if c.kind == Kind::I {
            self.cycles += 1;
            return 0;
        }
        self.cycles += 1;
        let size = c.size as u32;
        let mut access =
            u32::from(c.kind == Kind::S) | (u32::from(c.fetch) << 1) | (u32::from(c.lock) << 3);
        if c.lock && c.dir == Dir::Read {
            // The reference marks only the write half of SWP as locked; the spec locks both.
            access &= !8;
        }
        if self.log.is_empty() {
            // The sequential flag of the first fetch is part of the initial vector state (bus
            // history), not of the instruction.
            access = (access & !1) | (self.case.initial.access & 1);
        }
        let (kind, data) = match (c.dir, c.fetch) {
            (Dir::Read, true) => {
                let d = if c.address == self.case.base {
                    self.case.opcode
                } else {
                    c.address
                };
                (0, d)
            }
            (Dir::Read, false) => {
                let found = self
                    .case
                    .tx
                    .iter()
                    .enumerate()
                    .position(|(i, t)| !self.used[i] && t.kind == 1 && t.addr == c.address);
                match found {
                    Some(i) => {
                        self.used[i] = true;
                        (1, self.case.tx[i].data)
                    }
                    None => (1, 0),
                }
            }
            (Dir::Write, _) => (2, value),
        };
        let data = match size {
            1 => data & 0xFF,
            2 => data & 0xFFFF,
            _ => data,
        };
        self.log.push(Tx {
            kind,
            size,
            addr: c.address,
            data,
            access,
        });
        data
    }
}

/// Thumb LDMIA/POP with an empty list load R15 and keep bit 0 of it; recorded as U-1465.
fn is_empty_list_thumb_load(op: u32, thumb: bool) -> bool {
    thumb && op.trailing_zeros() >= 8 && (op & 0xF800 == 0xC800 || op & 0xFF00 == 0xBC00)
}

fn run_case(case: &Case) -> Result<(), String> {
    let mut cpu = load(&case.initial);
    let mut rig = Rig {
        case,
        used: vec![false; case.tx.len()],
        log: Vec::new(),
        cycles: 0,
    };
    cpu.step(&mut rig, Lines::default());
    check_case(case, &dump(&cpu), &rig.log, &case.tx, true)
}

fn check_case(
    case: &Case,
    got: &VState,
    log: &[Tx],
    expected: &[Tx],
    legacy: bool,
) -> Result<(), String> {
    let mut why = String::new();
    let exp = &case.fin;
    for i in 0..16 {
        if got.r[i] != exp.r[i] {
            let _ = write!(why, " r{i}:{:08x}!={:08x}", got.r[i], exp.r[i]);
        }
    }
    let c_mask = if legacy && is_multiply(case.initial.pipe[0], case.initial.cpsr & 0x20 != 0) {
        !FLAG_C
    } else {
        u32::MAX
    };
    if got.cpsr & c_mask != exp.cpsr & c_mask {
        let _ = write!(why, " cpsr:{:08x}!={:08x}", got.cpsr, exp.cpsr);
    }
    for i in 0..5 {
        if got.spsr[i] != exp.spsr[i] {
            let _ = write!(why, " spsr{i}:{:08x}!={:08x}", got.spsr[i], exp.spsr[i]);
        }
    }
    if got.pipe != exp.pipe {
        let _ = write!(why, " pipe:{:08x?}!={:08x?}", got.pipe, exp.pipe);
    }
    for (n, a, b) in [
        ("svc", got.svc, exp.svc),
        ("abt", got.abt, exp.abt),
        ("irq", got.irq, exp.irq),
        ("und", got.und, exp.und),
    ] {
        if a != b {
            let _ = write!(why, " {n}:{a:08x?}!={b:08x?}");
        }
    }
    if got.fiq != exp.fiq {
        let _ = write!(why, " fiq:{:08x?}!={:08x?}", got.fiq, exp.fiq);
    }
    if log != expected {
        let first = log
            .iter()
            .zip(expected)
            .position(|(a, b)| a != b)
            .unwrap_or(log.len().min(expected.len()));
        let _ = write!(
            why,
            "\n   tx differ at {first}: got {:x?} exp {:x?} (lens {} {})",
            log.get(first),
            expected.get(first),
            log.len(),
            expected.len()
        );
    }
    if why.is_empty() { Ok(()) } else { Err(why) }
}

#[test]
#[ignore = "needs the SingleStepTests ARM7TDMI files in TOP_ARM_VECTORS"]
fn single_step_vectors() {
    let Some(dir) = std::env::var_os("TOP_ARM_VECTORS").map(PathBuf::from) else {
        panic!("set TOP_ARM_VECTORS to the directory with the .json.bin files");
    };
    let limit = match std::env::var("TOP_ARM_VECTOR_LIMIT")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
    {
        Some(0) => usize::MAX,
        Some(n) => n,
        None => 2000,
    };
    let only = std::env::var("TOP_ARM_VECTOR_ONLY").ok();
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".json.bin"))
        .filter(|n| only.as_ref().is_none_or(|o| n.contains(o.as_str())))
        .collect();
    names.sort();
    assert!(!names.is_empty(), "no vector files in {}", dir.display());
    let mut failed_files = Vec::new();
    for name in &names {
        let bytes = std::fs::read(dir.join(name)).unwrap();
        let cases = match parse(&bytes, limit) {
            Ok(cases) => cases,
            Err(why) => {
                println!("{name}: {why}");
                failed_files.push(name.clone());
                continue;
            }
        };
        let mut bad = 0;
        let mut shown = 0;
        for case in &cases {
            if is_empty_list_thumb_load(case.initial.pipe[0], case.initial.cpsr & 0x20 != 0) {
                continue;
            }
            if let Err(why) = run_case(case) {
                bad += 1;
                if shown < 2 {
                    shown += 1;
                    println!(
                        "{name} exec {:08x} cpsr {:08x}: {why}",
                        case.initial.pipe[0], case.initial.cpsr
                    );
                    if std::env::var_os("TOP_ARM_VECTOR_DEBUG").is_some() {
                        let i = &case.initial;
                        println!(
                            "   init r {:08x?} fiq {:08x?} svc {:08x?} abt {:08x?} irq {:08x?} und {:08x?} spsr {:08x?}",
                            i.r, i.fiq, i.svc, i.abt, i.irq, i.und, i.spsr
                        );
                    }
                }
            }
        }
        println!("{name}: {} cases, {bad} failed", cases.len());
        if bad > 0 {
            failed_files.push(name.clone());
        }
    }
    assert!(failed_files.is_empty(), "failing files: {failed_files:?}");
    let _ = (Mode::User, Size::Byte);
}

mod gba {
    use super::{Case, Cpu, PathBuf, Tx, check_case, dump, load, parse};
    use std::process::Command;

    use top_arm::gba::{GbaConfig, GbaCpu, GbaInputs};
    use top_bus::arm::ArmCycleKind;
    use top_bus::{
        Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, SampleAt,
    };
    use top_time::DomainId;

    struct VectorBus<'a> {
        case: &'a Case,
        reads: std::vec::IntoIter<Tx>,
        log: Vec<Tx>,
        retired: bool,
    }

    impl Bus for VectorBus<'_> {
        fn cycle(&mut self, req: &CycleReq) -> Access {
            let fetch = req.kind == CycleKind::Fetch;
            let write = req.kind.is_write();
            let kind = if fetch {
                0
            } else if write {
                2
            } else {
                1
            };
            let size = req.size as u32;
            let data = match kind {
                0 if req.addr == self.case.base => self.case.opcode,
                0 => req.addr,
                2 => req.data,
                _ => self.reads.next().map_or(0, |tx| tx.data),
            };
            let data = data & (u32::MAX >> (32 - size * 8));
            let sequential = req.arm_meta().unwrap().cycle == ArmCycleKind::Sequential;
            self.log.push(Tx {
                kind,
                size,
                addr: req.addr,
                data,
                access: u32::from(sequential)
                    | (u32::from(fetch) << 1)
                    | (u32::from(req.kind == CycleKind::RmwWrite) << 3),
            });
            let edge = req.request.edge;
            Access::Done(Cycle {
                grant: edge,
                sample: SampleAt::None,
                effect: edge,
                end: edge + 1,
                data,
                status: CycleStatus::Ok,
            })
        }

        fn finish(&mut self, _: u8, _: u32) -> Finish {
            unreachable!("inline vector bus")
        }
        fn abandon(&mut self, _: u8, at: u64) -> u64 {
            at
        }
        fn dismiss(&mut self, _: u8, _: u64) {}
        fn granted(&self, _: u8, _: u32) -> bool {
            false
        }
        fn until(&self) -> u64 {
            if self.retired { 0 } else { 32 }
        }
        fn charge(&mut self, clocks: u16) -> u32 {
            u32::from(clocks)
        }
        fn instruction_retired(&mut self, _: u64) {
            self.retired = true;
        }
    }

    fn expected_transactions(case: &Case) -> Vec<Tx> {
        let thumb = case.initial.cpsr & 0x20 != 0;
        let op = case.initial.pipe[0];
        let ldrsh = if thumb {
            op & 0xfe00 == 0x5e00
        } else {
            op & 0x0e10_00f0 == 0x0010_00f0
        };
        case.tx
            .iter()
            .map(|&tx| {
                // GBA-4 reports the requested byte where the old vector adapter
                // represented an aligned halfword result with a logical odd address.
                if ldrsh && tx.kind == 1 && tx.addr & 1 != 0 && tx.size == 2 {
                    Tx {
                        size: 1,
                        data: (tx.data >> 8) & 0xff,
                        ..tx
                    }
                } else {
                    tx
                }
            })
            .collect()
    }

    /// An executed MSR that writes the CPSR control field with an invalid mode.
    fn enters_invalid_mode(case: &Case) -> bool {
        let (op, fin) = (case.initial.pipe[0], case.fin.cpsr);
        case.initial.cpsr & 0x20 == 0
            && op & 0x0db1_f000 == 0x0121_f000
            && case.initial.cpsr & 0x1f != 0x10
            && fin & 0x1f != case.initial.cpsr & 0x1f
            && top_arm::Mode::from_bits(fin).is_none()
    }

    fn run_case(case: &Case) -> Result<(), String> {
        let mut regs = load(&case.initial).state;
        if top_arm::Mode::from_bits(regs.cpsr).is_none() {
            regs.slot = 6;
        }
        let config = GbaConfig {
            master: 0,
            domain: DomainId::Gb,
        };
        let mut cpu = GbaCpu::from_prefetched(config, 0, regs, case.initial.access & 1 != 0);
        let expected = expected_transactions(case);
        let mut bus = VectorBus {
            case,
            reads: expected
                .iter()
                .copied()
                .filter(|tx| tx.kind == 1)
                .collect::<Vec<_>>()
                .into_iter(),
            log: Vec::new(),
            retired: false,
        };
        cpu.run(
            &mut bus,
            &GbaInputs::default(),
            Limit {
                until: 32,
                steps: 64,
            },
        );
        if !bus.retired {
            return Err("instruction did not retire within 32 clocks".into());
        }
        let actual = dump(&Cpu {
            state: cpu.snapshot().architecture,
        });
        let mut wanted = case.clone();
        if enters_invalid_mode(case) {
            // GBA-6: an invalid mode selects a cleared bank. The generator of
            // these vectors kept the old one (U-2603). The vector layout holds
            // the user R13 and R14, which the switch must preserve.
            let visible = &cpu.snapshot().architecture.r[8..15];
            if visible.iter().any(|&value| value != 0) {
                return Err(format!("invalid bank is not cleared: {visible:08x?}"));
            }
            wanted.fin.r[8..13].fill(0);
        }
        check_case(&wanted, &actual, &bus.log, &expected, false)
    }

    #[test]
    fn gba_single_step_vectors() {
        let Some(dir) = std::env::var_os("TOP_ARM_VECTORS").map(PathBuf::from) else {
            eprintln!("skipping GBA vectors: TOP_ARM_VECTORS is unset");
            return;
        };
        let only = std::env::var("TOP_ARM_VECTOR_ONLY").ok();
        let limit = match std::env::var("TOP_ARM_VECTOR_LIMIT")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
        {
            Some(0) => usize::MAX,
            Some(n) => n,
            None => 2000,
        };
        let mut failed = Vec::new();
        let mut count = 0;
        for line in include_str!("vectors.sha256").lines() {
            let (hash, name) = line.split_once("  ").unwrap();
            let path = dir.join(name);
            if !path.is_file() || only.as_ref().is_some_and(|o| !name.contains(o)) {
                continue;
            }
            let digest = Command::new("sha256sum").arg(&path).output().unwrap();
            assert!(digest.status.success(), "could not hash {name}");
            let digest = String::from_utf8(digest.stdout).unwrap();
            assert_eq!(digest.split_whitespace().next(), Some(hash), "{name}");
            let cases = parse(&std::fs::read(path).unwrap(), limit).unwrap();
            let mut bad = 0;
            for (index, case) in cases.iter().enumerate() {
                if let Err(why) = run_case(case) {
                    if bad < 2 {
                        println!("{name} [{index}] {:08x}: {why}", case.initial.pipe[0]);
                    }
                    bad += 1;
                }
            }
            if bad > 0 {
                failed.push(format!("{name}: {bad} of {}", cases.len()));
            }
            count += cases.len();
        }
        assert!(failed.is_empty(), "failing files: {failed:?}");
        if count == 0 {
            eprintln!("skipping GBA vectors: no matching pinned files");
        }
    }
}
