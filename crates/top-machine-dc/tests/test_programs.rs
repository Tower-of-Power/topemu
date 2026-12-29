// SPDX-License-Identifier: MPL-2.0
//! Dreamcast hardware test-program runner and recorded-result schema
//! (`TST-01`, `docs/research/dc/test-programs.md` R-08).
//!
//! This integration test provides:
//! 1. A structured, deterministic recorded-result schema matching R-08 §1 and §3
//!    (`SuiteId`, `Confidence`, `CaseVerdict`, per-subsystem observations, and
//!    canonical text report formatting).
//! 2. Self-contained, project-authored MPL-2.0 `SH-4` and `ARM7DI` synthetic
//!    test programs executed through [`Machine`] with zero external ROMs or
//!    media, covering all six R-08 hardware categories (`SH-4` ALU/FPU/TMU,
//!    MMU/TLB, `PowerVR2` VRAM/TA/blend, `ARM7DI`/AICA stereo, Maple, and
//!    GD-ROM) and verifying deterministic re-run identity.
//! 3. Environment-gated external-suite runner entrypoints under
//!    `TOP_DC_TEST_PROGRAMS_DIR` / `$TOP_CORPUS_DIR/testroms/dc/` that skip
//!    cleanly in CI when external test images are absent.
mod common;

use core::fmt::{self, Write as _};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use common::{CORE, CORE_REGS, MAPLE, NOP, Program, RAM, SECOND, run, word};
use sha2::{Digest, Sha256};
use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};
use top_dc::{Broadcast, Cable, ConsoleProfile, ConsoleRegion};
use top_disc::{CdMedia, open_gdi};
use top_gdrom::Register;
use top_holly::sb::normal;
use top_holly::vram::{self, Path as VramPath};
use top_machine_dc::{ControllerCondition, DiscSet, Machine, Setup};
use top_maple::frame::{Address, Command, Header};
use top_maple::function::FunctionSet;
use top_time::Time;

/// Suites catalogued in `docs/research/dc/test-programs.md` (R-08), plus the
/// project-authored synthetic self-test suite.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SuiteId {
    SingleStepSh4,
    WashingtonDcDctest,
    Sh4MmuTest,
    Pvr2MemTest,
    FpgaDcDreamcastTests,
    DcArm7Wrestler,
    Arm7diTestsDreamcast,
    DcStickTester,
    Suite240pTestSuite,
    LxdreamConsoleTests,
    KallistiOsExamples,
    SyntheticSelfTest,
}

impl SuiteId {
    const fn code(self) -> &'static str {
        match self {
            Self::SingleStepSh4 => "S:singlestep-sh4",
            Self::WashingtonDcDctest => "D:dctest",
            Self::Sh4MmuTest => "M:sh4_mmu_test",
            Self::Pvr2MemTest => "V:pvr2_mem_test",
            Self::FpgaDcDreamcastTests => "F:dreamcast-tests",
            Self::DcArm7Wrestler => "A:dc-arm7wrestler",
            Self::Arm7diTestsDreamcast => "B:arm7di-tests-dreamcast",
            Self::DcStickTester => "C:dc-stick-tester",
            Self::Suite240pTestSuite => "P:240p-test-suite",
            Self::LxdreamConsoleTests => "L:lxdream-tests",
            Self::KallistiOsExamples => "K:kallistios-examples",
            Self::SyntheticSelfTest => "T:synthetic-self-test",
        }
    }
}

impl fmt::Display for SuiteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// Provenance confidence level per R-08 §1 and `CLEAN-ROOM.md`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Confidence {
    /// External expectation or author-reported console result without an
    /// archived hardware log covering the exact case.
    SingleSource,
    /// Exact cases covered by a published or archived run log on named
    /// hardware.
    HwMeasured,
    /// Project-authored MPL-2.0 fixture checked against its specified
    /// expectation.
    SyntheticSelfTest,
}

impl fmt::Display for Confidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::SingleSource => "single-source",
            Self::HwMeasured => "hw-measured",
            Self::SyntheticSelfTest => "synthetic-self-test",
        };
        f.write_str(label)
    }
}

/// Outcome of a single recorded test case (R-08 §3 item 4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CaseVerdict {
    Pass,
    Fail,
    Timeout,
    Skipped,
    ObservationOnly,
}

impl fmt::Display for CaseVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::Timeout => "timeout",
            Self::Skipped => "skipped",
            Self::ObservationOnly => "observation-only",
        };
        f.write_str(label)
    }
}

/// Per-category structured observation matching the R-08 §1 recording tables.
#[derive(Clone, Debug, Eq, PartialEq)]
enum SubsystemObservation {
    Sh4AluFpuTmu {
        alu_actual: u32,
        alu_expected: u32,
        fpu_actual_bits: u32,
        fpu_expected_bits: u32,
        tmu_elapsed_ticks: u32,
        tmu_min_ticks: u32,
        tmu_max_ticks: u32,
    },
    MmuTlb {
        asid: u8,
        virtual_addr: u32,
        physical_addr: u32,
        mapped_word: u32,
        expected_word: u32,
        miss_expevt: u32,
        miss_tea: u32,
    },
    Pvr2VramTaBlend {
        vram_low_bank: u32,
        vram_high_bank: u32,
        ta_opaque_done: bool,
        blended_pixel_0888: u32,
        expected_pixel_0888: u32,
        first_diff_offset: Option<u32>,
    },
    Arm7AicaStereo {
        arm_mailbox: u32,
        expected_mailbox: u32,
        left_peak: i16,
        right_peak: i16,
        sample_window: usize,
    },
    Maple {
        port: u8,
        status_header: u32,
        expected_status_header: u32,
        condition_buttons: u16,
        expected_buttons: u16,
        empty_port_word: u32,
    },
    GdRom {
        drive_status: u16,
        start_lba: u32,
        sectors_read: u32,
        first_byte: u8,
        last_byte: u8,
        first_diff_offset: Option<u32>,
    },
    ExternalStaging {
        staging_subdir: &'static str,
        artifact_sha256: Option<String>,
        detail: String,
    },
}

impl SubsystemObservation {
    fn format_fields(&self) -> String {
        match self {
            Self::Sh4AluFpuTmu {
                alu_actual,
                alu_expected,
                fpu_actual_bits,
                fpu_expected_bits,
                tmu_elapsed_ticks,
                tmu_min_ticks,
                tmu_max_ticks,
            } => format!(
                "alu=0x{alu_actual:08x}/0x{alu_expected:08x} \
                 fpu=0x{fpu_actual_bits:08x}/0x{fpu_expected_bits:08x} \
                 tmu={tmu_elapsed_ticks} in [{tmu_min_ticks}..={tmu_max_ticks}]"
            ),
            Self::MmuTlb {
                asid,
                virtual_addr,
                physical_addr,
                mapped_word,
                expected_word,
                miss_expevt,
                miss_tea,
            } => format!(
                "asid=0x{asid:02x} va=0x{virtual_addr:08x}->pa=0x{physical_addr:08x} \
                 word=0x{mapped_word:08x}/0x{expected_word:08x} \
                 miss_expevt=0x{miss_expevt:03x} miss_tea=0x{miss_tea:08x}"
            ),
            Self::Pvr2VramTaBlend {
                vram_low_bank,
                vram_high_bank,
                ta_opaque_done,
                blended_pixel_0888,
                expected_pixel_0888,
                first_diff_offset,
            } => format!(
                "vram_low=0x{vram_low_bank:08x} vram_high=0x{vram_high_bank:08x} \
                 ta_opaque_done={ta_opaque_done} \
                 blend=0x{blended_pixel_0888:08x}/0x{expected_pixel_0888:08x} \
                 first_diff={first_diff_offset:?}"
            ),
            Self::Arm7AicaStereo {
                arm_mailbox,
                expected_mailbox,
                left_peak,
                right_peak,
                sample_window,
            } => format!(
                "mailbox=0x{arm_mailbox:08x}/0x{expected_mailbox:08x} \
                 left_peak={left_peak} right_peak={right_peak} samples={sample_window}"
            ),
            Self::Maple {
                port,
                status_header,
                expected_status_header,
                condition_buttons,
                expected_buttons,
                empty_port_word,
            } => format!(
                "port={port} status_hdr=0x{status_header:08x}/0x{expected_status_header:08x} \
                 buttons=0x{condition_buttons:04x}/0x{expected_buttons:04x} \
                 empty_timeout=0x{empty_port_word:08x}"
            ),
            Self::GdRom {
                drive_status,
                start_lba,
                sectors_read,
                first_byte,
                last_byte,
                first_diff_offset,
            } => format!(
                "status=0x{drive_status:02x} lba={start_lba} sectors={sectors_read} \
                 first=0x{first_byte:02x} last=0x{last_byte:02x} first_diff={first_diff_offset:?}"
            ),
            Self::ExternalStaging {
                staging_subdir,
                artifact_sha256,
                detail,
            } => {
                let digest = artifact_sha256.as_deref().unwrap_or("none");
                format!("subdir={staging_subdir} sha256={digest} detail={detail}")
            }
        }
    }
}

/// Environment and configuration metadata for a recorded run (R-08 §3 items 1–2).
#[derive(Clone, Debug, Eq, PartialEq)]
struct RunMetadata {
    profile_name: &'static str,
    region: ConsoleRegion,
    broadcast: Broadcast,
    cable: Cable,
    rtc_seed_seconds: u64,
    baseline: &'static str,
}

/// One recorded row per case and configuration (R-08 §3 item 3).
#[derive(Clone, Debug, Eq, PartialEq)]
struct CaseRecord {
    suite: SuiteId,
    case_id: &'static str,
    program_sha256: String,
    confidence: Confidence,
    verdict: CaseVerdict,
    stop_ticks: u64,
    observation: SubsystemObservation,
    notes: &'static str,
}

/// Aggregate verdict counters (R-08 §3 item 4).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct VerdictCounts {
    pass: usize,
    fail: usize,
    timeout: usize,
    skipped: usize,
    observation_only: usize,
}

/// Complete recorded report for a suite execution.
#[derive(Clone, Debug, Eq, PartialEq)]
struct SuiteReport {
    metadata: RunMetadata,
    records: Vec<CaseRecord>,
}

impl SuiteReport {
    fn counts(&self) -> VerdictCounts {
        let mut totals = VerdictCounts::default();
        for record in &self.records {
            match record.verdict {
                CaseVerdict::Pass => totals.pass += 1,
                CaseVerdict::Fail => totals.fail += 1,
                CaseVerdict::Timeout => totals.timeout += 1,
                CaseVerdict::Skipped => totals.skipped += 1,
                CaseVerdict::ObservationOnly => totals.observation_only += 1,
            }
        }
        totals
    }

    /// Formats the report deterministically without host timestamps or paths.
    fn format_deterministic(&self) -> String {
        let counts = self.counts();
        let mut out = String::new();
        let _ = writeln!(
            out,
            "# Dreamcast Test-Program Report (R-08)\n\
             profile={} region={:?} broadcast={:?} cable={:?} rtc_seed={} baseline={}",
            self.metadata.profile_name,
            self.metadata.region,
            self.metadata.broadcast,
            self.metadata.cable,
            self.metadata.rtc_seed_seconds,
            self.metadata.baseline,
        );
        let _ = writeln!(
            out,
            "totals: pass={} fail={} timeout={} skipped={} observation_only={}",
            counts.pass, counts.fail, counts.timeout, counts.skipped, counts.observation_only
        );
        for record in &self.records {
            let fields = record.observation.format_fields();
            let _ = writeln!(
                out,
                "case\tsuite={}\tid={}\tverdict={}\tconfidence={}\tstop_ticks={}\t\
                 prog_sha256={}\tobs=[{fields}]\tnotes={}",
                record.suite,
                record.case_id,
                record.verdict,
                record.confidence,
                record.stop_ticks,
                record.program_sha256,
                record.notes,
            );
        }
        out
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

fn raised_normal(machine: &Machine, bit: u32) -> bool {
    machine.board().irq.read(0x100).unwrap() & (1 << bit) != 0
}

/// Emits a compact 5-instruction `SH-4` loop that writes `(address, value)`
/// longword pairs stored in the boot ROM at `rom_offset`.
fn write_pairs(program: &mut Program, rom_offset: usize, pairs: &[(u32, u32)]) {
    let mut words = Vec::with_capacity(pairs.len() * 2);
    for &(addr, val) in pairs {
        words.push(addr);
        words.push(val);
    }
    program.data(rom_offset, &words);
    program
        .set(1, 0xA000_0000 + u32::try_from(rom_offset).unwrap())
        .set(2, u32::try_from(pairs.len()).unwrap())
        // mov.l @r1+,r3; mov.l @r1+,r0; mov.l r0,@r3; dt r2; bf -6
        .code(&[0x6316, 0x6016, 0x2302, 0x4210, 0x8BFA]);
}

/// Emits a 5-instruction `SH-4` loop that copies `words.len()` longwords from
/// ROM `rom_offset` to `dst_addr`.
fn copy_words(program: &mut Program, rom_offset: usize, dst_addr: u32, words: &[u32]) {
    program.data(rom_offset, words);
    program
        .set(1, 0xA000_0000 + u32::try_from(rom_offset).unwrap())
        .set(2, dst_addr)
        .set(3, u32::try_from(words.len()).unwrap())
        // mov.l @r1+,r0; mov.l r0,@r2; add #4,r2; dt r3; bf -6
        .code(&[0x6016, 0x2202, 0x7204, 0x4310, 0x8BFA]);
}

// ---------------------------------------------------------------------------
// 1. SH-4 ALU / FPU / TMU synthetic self-test
// ---------------------------------------------------------------------------

fn run_sh4_alu_fpu_tmu(profile: ConsoleProfile) -> CaseRecord {
    const ALU_EXPECTED: u32 = (0x1234 + 0x5678) * 3 - 0x100;
    const FPU_EXPECTED: u32 = 1.625_f32.to_bits();
    const TMU_MIN: u32 = 40;
    const TMU_MAX: u32 = 140;
    const STOP_TICKS: u64 = 20_000 * CORE;

    let mut program = Program::new();
    // ALU: ((0x1234 + 0x5678) * 3) - 0x100 -> RAM+0x00
    program
        .set(2, 0x1234)
        .set(3, 0x5678)
        .code(&[0x323C]) // add r3, r2
        .set(3, 3)
        .code(&[0x0237, 0x041A]) // mul.l r3, r2; sts macl, r4
        .set(5, 0x100)
        .code(&[0x3458]) // sub r5, r4
        .set(1, RAM)
        .code(&[0x2142]); // mov.l r4, @r1

    // FPU (single-precision, round-to-nearest): (1.5 * 2.0 + 0.25) / 2.0 = 1.625 -> RAM+0x04
    program
        .set(0, 0)
        .code(&[0x406A]) // lds r0, fpscr
        .set(0, 1.5_f32.to_bits())
        .code(&[0x405A, 0xF00D]) // lds r0, fpul; fsts fpul, fr0
        .set(0, 2.0_f32.to_bits())
        .code(&[0x405A, 0xF10D]) // fr1 = 2.0
        .set(0, 0.25_f32.to_bits())
        .code(&[0x405A, 0xF20D]) // fr2 = 0.25
        .code(&[0xF21E, 0xF213]) // fmac fr0, fr1, fr2; fdiv fr1, fr2
        .code(&[0xF21D, 0x005A]) // flds fr2, fpul; sts fpul, r0
        .set(1, RAM + 4)
        .code(&[0x2102]);

    // TMU0: count down from u32::MAX across 400 DT iterations -> RAM+0x08
    program
        .store(&[(0xFFD8_000C, u32::MAX)])
        .set(0, 1)
        .set(1, 0xFFD8_0004)
        .code(&[0x2100]) // TSTR = 1 (start TMU0)
        .set(3, 400)
        .code(&[0x4310, 0x8BFD]) // dt r3; bf -3
        .set(1, 0xFFD8_000C)
        .code(&[0x6012]) // mov.l @r1, r0
        .set(1, RAM + 8)
        .code(&[0x2102])
        .halt();

    let setup = program.setup(profile);
    let prog_hash = sha256_hex(&setup.boot);
    let mut machine = Machine::new(setup).unwrap();
    run(&mut machine, STOP_TICKS);

    let alu_actual = word(&machine, 0);
    let fpu_actual_bits = word(&machine, 4);
    let tmu_elapsed_ticks = u32::MAX.wrapping_sub(word(&machine, 8));
    let ok = alu_actual == ALU_EXPECTED
        && fpu_actual_bits == FPU_EXPECTED
        && (TMU_MIN..=TMU_MAX).contains(&tmu_elapsed_ticks);

    CaseRecord {
        suite: SuiteId::SyntheticSelfTest,
        case_id: "sh4-alu-fpu-tmu",
        program_sha256: prog_hash,
        confidence: Confidence::SyntheticSelfTest,
        verdict: if ok {
            CaseVerdict::Pass
        } else {
            CaseVerdict::Fail
        },
        stop_ticks: STOP_TICKS,
        observation: SubsystemObservation::Sh4AluFpuTmu {
            alu_actual,
            alu_expected: ALU_EXPECTED,
            fpu_actual_bits,
            fpu_expected_bits: FPU_EXPECTED,
            tmu_elapsed_ticks,
            tmu_min_ticks: TMU_MIN,
            tmu_max_ticks: TMU_MAX,
        },
        notes: "SH-4 integer ALU, single-precision FMAC/FDIV, and TMU0 peripheral clock ratio",
    }
}

// ---------------------------------------------------------------------------
// 2. SH-4 MMU / TLB synthetic self-test
// ---------------------------------------------------------------------------

fn run_sh4_mmu_tlb(profile: ConsoleProfile) -> CaseRecord {
    const VIRT_MAPPED: u32 = 0x0040_0000;
    const VIRT_UNMAPPED: u32 = 0x0050_0000;
    const PHYS_TARGET: u32 = 0x0C00_2000;
    const ASID: u8 = 0x15;
    const SENTINEL: u32 = 0xCAFE_BABE;
    const DATA_TLB_MISS_READ: u32 = 0x040;
    const STOP_TICKS: u64 = 20_000 * CORE;

    // PTEL: valid (bit 8) | PR=3 RW user+priv (bits 6:5) | 4 KiB (bit 4) | dirty (bit 2).
    let ptel_flags: u32 = 0x0174;
    let vbr_base: u32 = 0xA000_0000_u32.wrapping_sub(0x400).wrapping_add(0x200);

    let mut program = Program::new();
    program.set(0, vbr_base).code(&[0x402E]); // ldc r0, vbr
    write_pairs(
        &mut program,
        0x1000,
        &[
            (0xFF00_0010, 0x0000_0004),                   // MMUCR: TI invalidate
            (0xFF00_0000, VIRT_MAPPED | u32::from(ASID)), // PTEH
            (0xFF00_0004, PHYS_TARGET | ptel_flags),      // PTEL
        ],
    );
    program
        .code(&[0x0038]) // ldtlb
        .store(&[(0xFF00_0010, 0x0000_0001)]) // MMUCR: AT enable
        .set(0, 0x4000_00F0) // SR: MD=1, RB=0, BL=0, IMASK=15
        .code(&[0x400E]) // ldc r0, sr
        .set(0, SENTINEL)
        .set(1, VIRT_MAPPED)
        .code(&[0x2102, 0x6212]) // store via VA, then reload via VA into r2
        .set(1, RAM)
        .code(&[0x2122]) // save virtual readback to P2 RAM+0x00
        .set(1, VIRT_UNMAPPED)
        .code(&[0x6212]) // triggers Data TLB Miss Read -> VBR + 0x400 (0xA000_0200)
        .halt();

    // TLB miss handler at 0xA000_0200.
    assert!(program.at < 0x200);
    program.at = 0x200;
    program
        .set(1, 0xFF00_0024) // EXPEVT
        .code(&[0x6212])
        .set(1, RAM + 4)
        .code(&[0x2122])
        .set(1, 0xFF00_000C) // TEA
        .code(&[0x6212])
        .set(1, RAM + 8)
        .code(&[0x2122])
        .store(&[(0xFF00_0010, 0)]) // disable MMU before sleeping
        .halt();

    let setup = program.setup(profile);
    let prog_hash = sha256_hex(&setup.boot);
    let mut machine = Machine::new(setup).unwrap();
    run(&mut machine, STOP_TICKS);

    let virtual_readback = word(&machine, 0);
    let physical_backing = word(&machine, 0x2000);
    let miss_expevt = word(&machine, 4);
    let miss_tea = word(&machine, 8);
    let ok = virtual_readback == SENTINEL
        && physical_backing == SENTINEL
        && miss_expevt == DATA_TLB_MISS_READ
        && miss_tea == VIRT_UNMAPPED;

    CaseRecord {
        suite: SuiteId::SyntheticSelfTest,
        case_id: "sh4-mmu-tlb",
        program_sha256: prog_hash,
        confidence: Confidence::SyntheticSelfTest,
        verdict: if ok {
            CaseVerdict::Pass
        } else {
            CaseVerdict::Fail
        },
        stop_ticks: STOP_TICKS,
        observation: SubsystemObservation::MmuTlb {
            asid: ASID,
            virtual_addr: VIRT_MAPPED,
            physical_addr: PHYS_TARGET,
            mapped_word: virtual_readback,
            expected_word: SENTINEL,
            miss_expevt,
            miss_tea,
        },
        notes: "LDTLB 4 KiB ASID translation to physical main RAM plus Data TLB Miss Read handler",
    }
}

// ---------------------------------------------------------------------------
// 3. PowerVR2 VRAM 64/32-bit interleave, TA Channel 2 DMA, and Blend
// ---------------------------------------------------------------------------

fn build_ta_opaque_triangle_units() -> Vec<u32> {
    let one = 1.0_f32.to_bits();
    let ten = 10.0_f32.to_bits();
    let mut units = Vec::with_capacity(5 * 8);
    // Opaque polygon header (list 0, strip len 2).
    units.extend_from_slice(&[0x8084_0000, 0, 0, 0, 0, 0, 0, 0]);
    // Three vertices forming one opaque triangle in tile (0, 0).
    units.extend_from_slice(&[0xE000_0000, one, one, one, 0, 0, 0x00FF_0000, 0]);
    units.extend_from_slice(&[0xE000_0000, one, ten, one, 0, 0, 0x00FF_0000, 0]);
    units.extend_from_slice(&[0xF000_0000, ten, one, one, 0, 0, 0x00FF_0000, 0]);
    // End of list.
    units.extend_from_slice(&[0; 8]);
    units
}

fn build_single_tile_blend_scene() -> Vec<u32> {
    const EMPTY: u32 = 1 << 31;
    const LAST: u32 = 1 << 31;
    const NO_FOG: u32 = 2 << 22;
    const GREATER: u32 = 4 << 29;
    const REPLACE: u32 = (1 << 29) | NO_FOG;
    const ADD: u32 = (1 << 29) | (1 << 26) | NO_FOG;

    let mut words = vec![0_u32; 0x2600 / 4];
    let mut param_cursor = 0_usize;
    let mut push_quad = |tsp: u32, z: f32, colour: u32| -> u32 {
        let start = param_cursor;
        let mut block = vec![GREATER, tsp, 0];
        for (x, y) in [(0.0_f32, 0.0_f32), (32.0, 0.0), (32.0, 32.0), (0.0, 32.0)] {
            block.extend([x.to_bits(), y.to_bits(), z.to_bits(), colour]);
        }
        words[start..start + block.len()].copy_from_slice(&block);
        param_cursor += block.len();
        u32::try_from(start).unwrap()
    };

    let _bg = push_quad(REPLACE, 0.25, 0);
    let opaque_blk = push_quad(REPLACE, 0.5, 0x0080_0000);
    let trans_blk = push_quad(ADD, 1.0, 0x0000_0040);

    // Object lists at 0x2000 (words 0x800..).
    let opaque_list_word = 0x2000 / 4;
    words[opaque_list_word..opaque_list_word + 2]
        .copy_from_slice(&[0xA020_0000 | opaque_blk, 0xF000_0000]);
    let trans_list_word = opaque_list_word + 2;
    words[trans_list_word..trans_list_word + 2]
        .copy_from_slice(&[0xA020_0000 | trans_blk, 0xF000_0000]);

    // Single tile (0, 0) region array entry at 0x2400 (word 0x900).
    let region_word = 0x2400 / 4;
    words[region_word..region_word + 6]
        .copy_from_slice(&[LAST, 0x2000, EMPTY, 0x2008, EMPTY, EMPTY]);
    words
}

fn run_vram_and_ta_probe(profile: ConsoleProfile, stop_ticks: u64) -> (u32, u32, bool, Vec<u8>) {
    const LOW_EXPECTED: u32 = 0x1122_3344;
    const HIGH_EXPECTED: u32 = 0x5566_7788;

    let mut vram_ta = Program::new();
    let ta_units = build_ta_opaque_triangle_units();
    copy_words(&mut vram_ta, 0x1000, RAM + 0x1000, &ta_units);
    write_pairs(
        &mut vram_ta,
        0x1400,
        &[
            (0xA400_0008, LOW_EXPECTED),
            (0xA400_000C, HIGH_EXPECTED),
            (CORE_REGS + 0x008, 0),           // SOFTRESET
            (CORE_REGS + 0x124, 0x0020_0000), // TA_OL_BASE
            (CORE_REGS + 0x12C, 0x0027_FFE0), // TA_OL_LIMIT
            (CORE_REGS + 0x128, 0x0028_0000), // TA_ISP_BASE
            (CORE_REGS + 0x130, 0x0030_0000), // TA_ISP_LIMIT
            (CORE_REGS + 0x13C, 0x0001_0001), // TA_GLOB_TILE_CLIP
            (CORE_REGS + 0x140, 0x0002_1212), // TA_ALLOC_CTRL
            (CORE_REGS + 0x164, 0x0020_0600), // TA_NEXT_OPB_INIT
            (CORE_REGS + 0x144, 0x8000_0000), // TA_LIST_INIT
            (0xFFA0_0020, 0x0C00_1000),       // SAR2
            (0xFFA0_0028, 5),                 // DMATCR2 (5 * 32 bytes)
            (0xFFA0_002C, 0x12C1),            // CHCR2
            (0xFFA0_0040, 0x8201),            // DMAOR
            (0xA05F_6800, 0x1000_0000),       // SB_C2DSTAT (TA polygon FIFO)
            (0xA05F_6804, 160),               // SB_C2DLEN
            (0xA05F_6808, 1),                 // SB_C2DST
        ],
    );
    vram_ta
        .set(1, 0xA500_0004)
        .code(&[0x6212])
        .set(1, RAM)
        .code(&[0x2122])
        .set(1, 0xA540_0004)
        .code(&[0x6212])
        .set(1, RAM + 4)
        .code(&[0x2122])
        .halt();

    let vram_setup = vram_ta.setup(profile);
    let boot_bytes = vram_setup.boot.to_vec();
    let mut vram_machine = Machine::new(vram_setup).unwrap();
    run(&mut vram_machine, stop_ticks);

    (
        word(&vram_machine, 0),
        word(&vram_machine, 4),
        raised_normal(&vram_machine, normal::OPAQUE_DONE),
        boot_bytes,
    )
}

fn run_blend_probe(
    profile: ConsoleProfile,
    expected_pixel: u32,
    stop_ticks: u64,
) -> (u32, Option<u32>, Vec<u8>) {
    const FB_W_SOF1: u32 = 0x0010_0000;

    let mut blend = Program::new();
    let scene = build_single_tile_blend_scene();
    copy_words(&mut blend, 0x1000, 0xA500_0000, &scene);
    write_pairs(
        &mut blend,
        0x4000,
        &[
            (CORE_REGS + 0x008, 0),                  // SOFTRESET
            (CORE_REGS + 0x020, 0),                  // PARAM_BASE
            (CORE_REGS + 0x02C, 0x2400),             // REGION_BASE
            (CORE_REGS + 0x048, 5),                  // FB_W_CTRL (RGB0888)
            (CORE_REGS + 0x04C, 160),                // FB_W_LINESTRIDE
            (CORE_REGS + 0x060, FB_W_SOF1),          // FB_W_SOF1
            (CORE_REGS + 0x068, 0x07FF_0000),        // FB_X_CLIP
            (CORE_REGS + 0x06C, 0x03FF_0000),        // FB_Y_CLIP
            (CORE_REGS + 0x07C, 1 << 21),            // FPU_PARAM_CFG
            (CORE_REGS + 0x088, 0.25_f32.to_bits()), // ISP_BACKGND_D
            (CORE_REGS + 0x08C, 1 << 24),            // ISP_BACKGND_T
            (CORE_REGS + 0x014, 1),                  // STARTRENDER
        ],
    );
    blend.halt();

    let blend_setup = blend.setup(profile);
    let boot_bytes = blend_setup.boot.to_vec();
    let mut blend_machine = Machine::new(blend_setup).unwrap();
    run(&mut blend_machine, stop_ticks);

    // `texture_memory()` is stored in 64-bit (`Wide`) order; `FB_W_SOF1` is a 32-bit (`Narrow`) offset.
    let tex = blend_machine.texture_memory();
    let blended_pixel_0888 = u32::from_le_bytes(vram::read::<4>(tex, VramPath::Narrow, FB_W_SOF1));
    let first_diff_offset = (0..32_u32).find(|&col| {
        let pixel = u32::from_le_bytes(vram::read::<4>(tex, VramPath::Narrow, FB_W_SOF1 + col * 4));
        pixel != expected_pixel
    });
    (blended_pixel_0888, first_diff_offset, boot_bytes)
}

fn run_pvr2_vram_ta_blend(profile: ConsoleProfile) -> CaseRecord {
    const LOW_EXPECTED: u32 = 0x1122_3344;
    const HIGH_EXPECTED: u32 = 0x5566_7788;
    const BLEND_EXPECTED: u32 = 0x0080_0040;
    const VRAM_STOP_TICKS: u64 = SECOND / 1_000;
    const BLEND_STOP_TICKS: u64 = 400_000 * CORE;

    let (vram_low_bank, vram_high_bank, ta_opaque_done, vram_boot) =
        run_vram_and_ta_probe(profile, VRAM_STOP_TICKS);
    let (blended_pixel_0888, first_diff_offset, blend_boot) =
        run_blend_probe(profile, BLEND_EXPECTED, BLEND_STOP_TICKS);

    let mut hasher = Sha256::new();
    hasher.update(&vram_boot);
    hasher.update(&blend_boot);
    let mut prog_hash = String::with_capacity(64);
    for byte in hasher.finalize() {
        let _ = write!(prog_hash, "{byte:02x}");
    }

    let ok = vram_low_bank == LOW_EXPECTED
        && vram_high_bank == HIGH_EXPECTED
        && ta_opaque_done
        && blended_pixel_0888 == BLEND_EXPECTED
        && first_diff_offset.is_none();

    CaseRecord {
        suite: SuiteId::SyntheticSelfTest,
        case_id: "pvr2-vram-ta-blend",
        program_sha256: prog_hash,
        confidence: Confidence::SyntheticSelfTest,
        verdict: if ok {
            CaseVerdict::Pass
        } else {
            CaseVerdict::Fail
        },
        stop_ticks: VRAM_STOP_TICKS + BLEND_STOP_TICKS,
        observation: SubsystemObservation::Pvr2VramTaBlend {
            vram_low_bank,
            vram_high_bank,
            ta_opaque_done,
            blended_pixel_0888,
            expected_pixel_0888: BLEND_EXPECTED,
            first_diff_offset,
        },
        notes: "VRAM 64/32-bit interleaving, TA Ch2 DMA opaque-list completion, and additive blend",
    }
}

// ---------------------------------------------------------------------------
// 4. ARM7DI / AICA stereo separation self-test
// ---------------------------------------------------------------------------

#[derive(Default)]
struct StereoPeakSink {
    left_peak: i16,
    right_peak: i16,
    frames: usize,
}

impl FrameSink for StereoPeakSink {
    fn wants_pixels(&self) -> bool {
        false
    }

    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.frames += batch.frames.len();
        for &[left, right] in batch.frames {
            self.left_peak = self.left_peak.max(left.saturating_abs());
            self.right_peak = self.right_peak.max(right.saturating_abs());
        }
    }
}

fn run_arm7_aica_stereo(profile: ConsoleProfile) -> CaseRecord {
    const MAILBOX_EXPECTED: u32 = 0x55;
    const STOP_TICKS: u64 = SECOND / 200; // 5 ms (~240 host PCM frames)

    let mut program = Program::new();
    // ARM7DI program loaded into AICA wave RAM 0x0000:
    //   MOV r1, #0x42
    //   ADD r1, r1, #0x13        -> r1 = 0x55
    //   MOV r2, #0x1000
    //   STR r1, [r2]             -> sound RAM 0x1000 = 0x55
    //   B .
    write_pairs(
        &mut program,
        0x1000,
        &[
            (0xA080_0000, 0xE3A0_1042),
            (0xA080_0004, 0xE281_1013),
            (0xA080_0008, 0xE3A0_2A01),
            (0xA080_000C, 0xE582_1000),
            (0xA080_0010, 0xEAFF_FFFE),
            // Looping 4-sample PCM16 square wave at sound RAM 0x2000.
            (0xA080_2000, 0x4000_4000),
            (0xA080_2004, 0xC000_C000),
            // AICA master volume + slot 0 panned hard LEFT (0x0F1F: right silenced).
            (0xA070_2800, 0x000F),
            (0xA070_0004, 0x2000), // sample address low = 0x2000
            (0xA070_0008, 0),
            (0xA070_000C, 4),
            (0xA070_0010, 0x1F), // instant attack
            (0xA070_0014, (0x0F << 10) | (0x1F << 5) | 0x1F),
            (0xA070_0018, 0x0E << 11),                       // octave -2
            (0xA070_0024, 0x0F1F), // max direct send, hard-left pan (right = silence)
            (0xA070_0028, 0x0020), // filter bypass
            (0xA070_0000, (1 << 15) | (1 << 14) | (1 << 9)), // key-on execute + loop
            (0xA070_2C00, 0),      // release ARM7DI from reset
        ],
    );
    program.halt();

    let setup = program.setup(profile);
    let prog_hash = sha256_hex(&setup.boot);
    let mut machine = Machine::new(setup).unwrap();
    let mut sink = StereoPeakSink::default();
    machine
        .run(Time::dc(STOP_TICKS), &mut sink, &mut ())
        .unwrap();

    let sound_ram = machine.sound_memory();
    let arm_mailbox = u32::from_le_bytes(sound_ram[0x1000..0x1004].try_into().unwrap());
    let ok = arm_mailbox == MAILBOX_EXPECTED
        && sink.frames >= 200
        && sink.left_peak > 0x1000
        && sink.right_peak == 0;

    CaseRecord {
        suite: SuiteId::SyntheticSelfTest,
        case_id: "arm7-aica-stereo",
        program_sha256: prog_hash,
        confidence: Confidence::SyntheticSelfTest,
        verdict: if ok {
            CaseVerdict::Pass
        } else {
            CaseVerdict::Fail
        },
        stop_ticks: STOP_TICKS,
        observation: SubsystemObservation::Arm7AicaStereo {
            arm_mailbox,
            expected_mailbox: MAILBOX_EXPECTED,
            left_peak: sink.left_peak,
            right_peak: sink.right_peak,
            sample_window: sink.frames,
        },
        notes: "ARM7DI sound-RAM mailbox execution plus left-only AICA stereo separation check",
    }
}

// ---------------------------------------------------------------------------
// 5. Maple controller condition & empty-port timeout self-test
// ---------------------------------------------------------------------------

fn push_maple_frame(
    table: &mut Vec<u32>,
    last: bool,
    port: u8,
    reply_phys: u32,
    header: u32,
    payload: &[u32],
) {
    let words = u32::try_from(payload.len()).unwrap();
    let instr = (u32::from(last) << 31) | (u32::from(port & 3) << 16) | words;
    table.push(instr);
    table.push(reply_phys);
    table.push(header);
    table.extend_from_slice(payload);
}

fn run_maple_controller(profile: ConsoleProfile) -> CaseRecord {
    const EXPECTED_STATUS_HDR: u32 = 0x1C20_0005;
    const EXPECTED_BUTTONS: u16 = !(ControllerCondition::A | ControllerCondition::START);
    const STOP_TICKS: u64 = 2 * (SECOND / 1_000); // 2 ms

    let mut table = Vec::new();
    let port0_info_hdr = Header {
        command: Command::DeviceRequest.to_byte(),
        recipient: Address::main(0),
        sender: Address::host(0),
        words: 0,
    }
    .to_word();
    let port0_cond_hdr = Header {
        command: Command::GetCondition.to_byte(),
        recipient: Address::main(0),
        sender: Address::host(0),
        words: 1,
    }
    .to_word();
    let empty_port_hdr = Header {
        command: Command::DeviceRequest.to_byte(),
        recipient: Address::main(1),
        sender: Address::host(1),
        words: 0,
    }
    .to_word();

    push_maple_frame(&mut table, false, 0, 0x0C00_0200, port0_info_hdr, &[]);
    push_maple_frame(
        &mut table,
        false,
        0,
        0x0C00_0300,
        port0_cond_hdr,
        &[FunctionSet::CONTROLLER.to_wire()],
    );
    push_maple_frame(&mut table, true, 1, 0x0C00_0400, empty_port_hdr, &[]);

    let mut program = Program::new();
    copy_words(&mut program, 0x1000, RAM + 0x100, &table);
    program
        .store(&[
            (MAPLE + 0x8C, 0x6155_007F),
            (MAPLE + 0x04, 0x0C00_0100),
            (MAPLE + 0x14, 1),
            (MAPLE + 0x18, 1),
        ])
        .halt();

    let setup = program.setup(profile);
    let prog_hash = sha256_hex(&setup.boot);
    let mut machine = Machine::new(setup).unwrap();
    let input = ControllerCondition {
        buttons: EXPECTED_BUTTONS,
        triggers: [0xA5, 0x5A],
        axes: [0x20, 0xE0, 0x80, 0x80],
    };
    machine.set_controller(0, Some(input));
    run(&mut machine, STOP_TICKS);

    let status_header = word(&machine, 0x200);
    let cond_header = word(&machine, 0x300);
    let cond_word1 = word(&machine, 0x308);
    let condition_buttons = u16::try_from(cond_word1 & 0xFFFF).unwrap();
    let empty_port_word = word(&machine, 0x400);
    let ok = status_header == EXPECTED_STATUS_HDR
        && (cond_header & 0xFF) == u32::from(Command::DataTransfer.to_byte())
        && condition_buttons == EXPECTED_BUTTONS
        && empty_port_word == u32::MAX
        && raised_normal(&machine, normal::MAPLE_DMA_DONE);

    CaseRecord {
        suite: SuiteId::SyntheticSelfTest,
        case_id: "maple-controller-and-timeout",
        program_sha256: prog_hash,
        confidence: Confidence::SyntheticSelfTest,
        verdict: if ok {
            CaseVerdict::Pass
        } else {
            CaseVerdict::Fail
        },
        stop_ticks: STOP_TICKS,
        observation: SubsystemObservation::Maple {
            port: 0,
            status_header,
            expected_status_header: EXPECTED_STATUS_HDR,
            condition_buttons,
            expected_buttons: EXPECTED_BUTTONS,
            empty_port_word,
        },
        notes: "Maple device status, GetCondition button sampling, and empty-port timeout",
    }
}

// ---------------------------------------------------------------------------
// 6. GD-ROM synthetic disc & G1 DMA read self-test
// ---------------------------------------------------------------------------

fn synthetic_gdrom() -> CdMedia {
    let gdi = b"3\n1 0 4 2352 ld0 0\n2 4 0 2352 ld1 0\n3 45000 4 2048 hd0 0\n";
    open_gdi(gdi, |name| {
        let (frames, size) = match name {
            "ld0" | "ld1" => (4_u8, 2352),
            _ => (6_u8, 2048),
        };
        let mut bytes = Vec::new();
        for frame in 0..frames {
            let mut sector = vec![0x40_u8.wrapping_add(frame); size];
            if name == "ld0" {
                sector[15] = 1;
            }
            bytes.extend(sector);
        }
        Some(bytes)
    })
    .unwrap()
}

fn gdrom_write8(program: &mut Program, reg_offset: u32, value: u32) {
    program
        .set(0, value)
        .set(1, 0xA05F_7000 + reg_offset)
        .code(&[0x2100]);
}

fn gdrom_wait(program: &mut Program, wanted: u16) {
    program.set(1, 0xA05F_7018);
    // mov.b @r1,r0; and #0x88,r0; cmp/eq #wanted,r0; bf -5
    program.code(&[0x6010, 0xC988, 0x8800 | wanted, 0x8BFB]);
}

fn gdrom_packet(program: &mut Program, bytes: [u8; 12]) {
    gdrom_write8(program, 0x9C, 0xA0);
    gdrom_wait(program, 8);
    program.set(1, 0xA05F_7080);
    for pair in bytes.chunks_exact(2) {
        let half = u16::from_le_bytes([pair[0], pair[1]]);
        program.set(0, u32::from(half)).code(&[0x2101]);
    }
}

fn build_gdrom_dma_program(start_lba: u32, sectors: u8) -> Program {
    const DRIVE: u32 = 0xA05F_7000;

    let mut program = Program::new();
    program.listen(0xA000_0000 - 0x600 + 0x200);
    program.store(&[(0xFFD8_000C, 13_200_000), (0xFFD8_0008, 13_200_000)]);
    program.store16(&[(0xFFD8_0010, 0x20), (0xFFD0_0004, 0xF000)]);
    program
        .set(0, 1)
        .set(1, 0xFFD8_0004)
        .code(&[0x2100, common::SLEEP, NOP]);
    gdrom_packet(&mut program, [0; 12]);
    gdrom_wait(&mut program, 0);
    gdrom_write8(&mut program, 0x84, 1);
    let lba = start_lba.to_be_bytes();
    gdrom_packet(
        &mut program,
        [
            0x30, 0x20, lba[1], lba[2], lba[3], 0, 0, 0, 0, 0, sectors, 0,
        ],
    );
    write_pairs(
        &mut program,
        0x1000,
        &[
            (DRIVE + 0x4B8, 0x8843_007F),
            (DRIVE + 0x404, 0x0C00_1000),
            (DRIVE + 0x408, 0x1000),
            (DRIVE + 0x40C, 1),
            (DRIVE + 0x414, 1),
            // Trampoline in main RAM so G1 DMA does not collide with boot ROM fetch.
            (RAM + 0x800, 0x001B_2102),
            (RAM + 0x804, 0x0009_AFFD),
        ],
    );
    program
        .set(2, RAM + 0x800)
        .set(1, DRIVE + 0x418)
        .set(0, 1)
        .code(&[0x422B, NOP]);

    assert!(program.at < 0x200);
    program.at = 0x200;
    program
        .set(0, 0)
        .set(1, 0xFFD8_0004)
        .code(&[0x2100])
        .set(1, 0xFFD8_0010)
        .code(&[0x2101, 0x002B, NOP]);
    program
}

fn run_gdrom_dma_read(profile: ConsoleProfile) -> CaseRecord {
    const START_LBA: u32 = 45_150;
    const SECTORS: u32 = 2;
    const STOP_TICKS: u64 = SECOND / 10 * 11;

    let program = build_gdrom_dma_program(START_LBA, u8::try_from(SECTORS).unwrap());
    let discs = DiscSet::new(vec![synthetic_gdrom()].into()).unwrap();
    let setup = Setup {
        discs,
        ..program.setup(profile)
    };
    let prog_hash = sha256_hex(&setup.boot);
    let mut machine = Machine::new(setup).unwrap();
    run(&mut machine, STOP_TICKS);

    let buffer = &machine.main_memory()[0x1000..0x2000];
    let first_diff_offset = buffer.iter().enumerate().find_map(|(idx, &byte)| {
        let expected = if idx < 0x800 { 0x40 } else { 0x41 };
        (byte != expected).then(|| u32::try_from(idx).unwrap())
    });
    let drive_status = machine.board().drive.clone().read(Register::SectorNumber);
    let ok = drive_status == 0x81 && first_diff_offset.is_none();

    CaseRecord {
        suite: SuiteId::SyntheticSelfTest,
        case_id: "gdrom-synthetic-dma-read",
        program_sha256: prog_hash,
        confidence: Confidence::SyntheticSelfTest,
        verdict: if ok {
            CaseVerdict::Pass
        } else {
            CaseVerdict::Fail
        },
        stop_ticks: STOP_TICKS,
        observation: SubsystemObservation::GdRom {
            drive_status,
            start_lba: START_LBA,
            sectors_read: SECTORS,
            first_byte: buffer[0],
            last_byte: buffer[buffer.len() - 1],
            first_diff_offset,
        },
        notes: "Synthetic high-density GD-ROM spin-up and 2-sector G1 DMA read at LBA 45150",
    }
}

fn run_synthetic_suite(profile: ConsoleProfile) -> SuiteReport {
    SuiteReport {
        metadata: RunMetadata {
            profile_name: "Exact",
            region: profile.region,
            broadcast: profile.broadcast,
            cable: profile.cable,
            rtc_seed_seconds: 1_000_000_000,
            baseline: "project-authored MPL-2.0 synthetic fixtures",
        },
        records: vec![
            run_sh4_alu_fpu_tmu(profile),
            run_sh4_mmu_tlb(profile),
            run_pvr2_vram_ta_blend(profile),
            run_arm7_aica_stereo(profile),
            run_maple_controller(profile),
            run_gdrom_dma_read(profile),
        ],
    }
}

// ---------------------------------------------------------------------------
// External-suite runner entrypoints (env-gated / skip-when-absent)
// ---------------------------------------------------------------------------

struct ExternalSuiteSpec {
    suite: SuiteId,
    case_id: &'static str,
    staging_subdir: &'static str,
    probe_file: &'static str,
    confidence: Confidence,
    notes: &'static str,
}

const EXTERNAL_SUITES: [ExternalSuiteSpec; 11] = [
    ExternalSuiteSpec {
        suite: SuiteId::SingleStepSh4,
        case_id: "singlestep-sh4-corpus",
        staging_subdir: "../../singlestep/sh4",
        probe_file: "README.md",
        confidence: Confidence::SingleSource,
        notes: "External SingleStepTests/sh4 vectors (MIT); run top-sh7750 singlestep test",
    },
    ExternalSuiteSpec {
        suite: SuiteId::WashingtonDcDctest,
        case_id: "dctest-sh4div-sh4tmu",
        staging_subdir: "dctest",
        probe_file: "sh4div_test.elf",
        confidence: Confidence::SingleSource,
        notes: "WashingtonDC dctest (BSD-3-Clause); KOS 2.0.0 build outside TopEmu",
    },
    ExternalSuiteSpec {
        suite: SuiteId::Sh4MmuTest,
        case_id: "sh4-mmu-test-suite",
        staging_subdir: "sh4_mmu_test",
        probe_file: "sh4_mmu_test.elf",
        confidence: Confidence::SingleSource,
        notes: "snickerbockers/sh4_mmu_test (Beerware rev 42)",
    },
    ExternalSuiteSpec {
        suite: SuiteId::Pvr2MemTest,
        case_id: "pvr2-mem-test-suite",
        staging_subdir: "pvr2_mem_test",
        probe_file: "pvr2_mem_test.elf",
        confidence: Confidence::SingleSource,
        notes: "snickerbockers/pvr2_mem_test (Beerware rev 42)",
    },
    ExternalSuiteSpec {
        suite: SuiteId::FpgaDcDreamcastTests,
        case_id: "fpgadc-ta-probe-blend",
        staging_subdir: "dreamcast-tests",
        probe_file: "ta-probe.elf",
        confidence: Confidence::SingleSource,
        notes: "fpgadc/dreamcast-tests probes (no grant found; local staging only)",
    },
    ExternalSuiteSpec {
        suite: SuiteId::DcArm7Wrestler,
        case_id: "dc-arm7wrestler-suite",
        staging_subdir: "dc-arm7wrestler",
        probe_file: "dc-arm7wrestler.bin",
        confidence: Confidence::SingleSource,
        notes: "snickerbockers/dc-arm7wrestler (local staging only)",
    },
    ExternalSuiteSpec {
        suite: SuiteId::Arm7diTestsDreamcast,
        case_id: "arm7di-snippets",
        staging_subdir: "arm7di-tests-dreamcast",
        probe_file: "bins",
        confidence: Confidence::SingleSource,
        notes: "emudev-org/arm7di-tests-dreamcast CPU harness snippets",
    },
    ExternalSuiteSpec {
        suite: SuiteId::DcStickTester,
        case_id: "dc-stick-tester-kos",
        staging_subdir: "dc-stick-tester",
        probe_file: "dc-stick-tester.elf",
        confidence: Confidence::SingleSource,
        notes: "Dreamcast-Controller-Tester (MIT); clean build without screenshot mode",
    },
    ExternalSuiteSpec {
        suite: SuiteId::Suite240pTestSuite,
        case_id: "240p-test-suite-pvr",
        staging_subdir: "240psuite",
        probe_file: "main.bin",
        confidence: Confidence::SingleSource,
        notes: "240p Test Suite Dreamcast PVR (GPL-2.0-or-later); per-cable video/audio checks",
    },
    ExternalSuiteSpec {
        suite: SuiteId::LxdreamConsoleTests,
        case_id: "lxdream-console-targets",
        staging_subdir: "lxdream",
        probe_file: "testsh4",
        confidence: Confidence::SingleSource,
        notes: "lxdream console tests (GPL-2.0-or-later where declared)",
    },
    ExternalSuiteSpec {
        suite: SuiteId::KallistiOsExamples,
        case_id: "kallistios-examples",
        staging_subdir: "kos",
        probe_file: "maple.elf",
        confidence: Confidence::SingleSource,
        notes: "KallistiOS examples (BSD-3-Clause); FPU, MMU ASID, DMA, PVR, stereo, Maple, CD",
    },
];

fn resolve_external_root() -> Option<PathBuf> {
    if let Ok(dir) = env::var("TOP_DC_TEST_PROGRAMS_DIR") {
        let path = PathBuf::from(dir);
        if path.is_dir() {
            return Some(path);
        }
    }
    if let Ok(corpus) = env::var("TOP_CORPUS_DIR") {
        let path = Path::new(&corpus).join("testroms").join("dc");
        if path.is_dir() {
            return Some(path);
        }
    }
    None
}

fn probe_external_suite(root: Option<&Path>, spec: &ExternalSuiteSpec) -> CaseRecord {
    // `SingleStepTests/sh4` lives under `$TOP_CORPUS_DIR/singlestep/sh4` per R-08 §2.
    let singlestep_direct = (spec.suite == SuiteId::SingleStepSh4)
        .then(|| {
            env::var("TOP_CORPUS_DIR")
                .ok()
                .map(|dir| Path::new(&dir).join("singlestep").join("sh4"))
                .filter(|path| path.is_dir())
        })
        .flatten();

    let artifact = if let Some(dir) = singlestep_direct {
        dir.join(spec.probe_file)
    } else {
        let Some(base) = root else {
            return CaseRecord {
                suite: spec.suite,
                case_id: spec.case_id,
                program_sha256: String::from("absent"),
                confidence: spec.confidence,
                verdict: CaseVerdict::Skipped,
                stop_ticks: 0,
                observation: SubsystemObservation::ExternalStaging {
                    staging_subdir: spec.staging_subdir,
                    artifact_sha256: None,
                    detail: String::from("corpus root not configured"),
                },
                notes: spec.notes,
            };
        };
        base.join(spec.staging_subdir).join(spec.probe_file)
    };
    if !artifact.exists() {
        return CaseRecord {
            suite: spec.suite,
            case_id: spec.case_id,
            program_sha256: String::from("absent"),
            confidence: spec.confidence,
            verdict: CaseVerdict::Skipped,
            stop_ticks: 0,
            observation: SubsystemObservation::ExternalStaging {
                staging_subdir: spec.staging_subdir,
                artifact_sha256: None,
                detail: format!("missing {}", spec.probe_file),
            },
            notes: spec.notes,
        };
    }

    let (digest, detail) = if artifact.is_file() {
        match fs::read(&artifact) {
            Ok(bytes) => (
                Some(sha256_hex(&bytes)),
                format!("staged_bytes={}", bytes.len()),
            ),
            Err(err) => (None, format!("read_error={err}")),
        }
    } else {
        (None, String::from("staged_directory"))
    };

    CaseRecord {
        suite: spec.suite,
        case_id: spec.case_id,
        program_sha256: digest.clone().unwrap_or_else(|| String::from("directory")),
        confidence: spec.confidence,
        verdict: CaseVerdict::ObservationOnly,
        stop_ticks: 0,
        observation: SubsystemObservation::ExternalStaging {
            staging_subdir: spec.staging_subdir,
            artifact_sha256: digest,
            detail,
        },
        notes: spec.notes,
    }
}

#[test]
fn synthetic_test_programs_pass_and_are_deterministic() {
    let profile = ConsoleProfile::retail(ConsoleRegion::Japan);
    let first = run_synthetic_suite(profile);
    let second = run_synthetic_suite(profile);

    assert_eq!(first, second, "re-running the suite must be bit-identical");
    assert_eq!(
        first.format_deterministic(),
        second.format_deterministic(),
        "formatted text reports must be identical across runs"
    );

    let counts = first.counts();
    assert_eq!(counts.pass, 6, "report:\n{}", first.format_deterministic());
    assert_eq!(counts.fail, 0);
    assert_eq!(counts.timeout, 0);
    assert_eq!(counts.skipped, 0);
    assert_eq!(counts.observation_only, 0);

    let formatted = first.format_deterministic();
    assert!(formatted.contains("totals: pass=6 fail=0 timeout=0 skipped=0 observation_only=0"));
    assert!(formatted.contains("confidence=synthetic-self-test"));
    assert!(formatted.contains("id=sh4-alu-fpu-tmu"));
    assert!(formatted.contains("id=sh4-mmu-tlb"));
    assert!(formatted.contains("id=pvr2-vram-ta-blend"));
    assert!(formatted.contains("id=arm7-aica-stereo"));
    assert!(formatted.contains("id=maple-controller-and-timeout"));
    assert!(formatted.contains("id=gdrom-synthetic-dma-read"));
}

#[test]
fn confidence_and_verdict_formatting_cover_all_r08_categories() {
    assert_eq!(Confidence::SingleSource.to_string(), "single-source");
    assert_eq!(Confidence::HwMeasured.to_string(), "hw-measured");
    assert_eq!(
        Confidence::SyntheticSelfTest.to_string(),
        "synthetic-self-test"
    );
    assert_eq!(CaseVerdict::Pass.to_string(), "pass");
    assert_eq!(CaseVerdict::Fail.to_string(), "fail");
    assert_eq!(CaseVerdict::Timeout.to_string(), "timeout");
    assert_eq!(CaseVerdict::Skipped.to_string(), "skipped");
    assert_eq!(CaseVerdict::ObservationOnly.to_string(), "observation-only");
}

#[test]
fn external_suite_runner_skips_cleanly_when_media_absent() {
    let root = resolve_external_root();
    let records: Vec<CaseRecord> = EXTERNAL_SUITES
        .iter()
        .map(|spec| probe_external_suite(root.as_deref(), spec))
        .collect();
    let report = SuiteReport {
        metadata: RunMetadata {
            profile_name: "Exact",
            region: ConsoleRegion::NorthAmerica,
            broadcast: Broadcast::Ntsc,
            cable: Cable::Vga,
            rtc_seed_seconds: 1_000_000_000,
            baseline: "external R-08 corpus ($TOP_CORPUS_DIR/testroms/dc/)",
        },
        records,
    };

    let counts = report.counts();
    if counts.skipped > 0 {
        eprintln!(
            "dc test_programs: skipped {}/{} external R-08 suites \
             (set TOP_CORPUS_DIR or TOP_DC_TEST_PROGRAMS_DIR to stage external images)",
            counts.skipped,
            EXTERNAL_SUITES.len()
        );
    }
    assert_eq!(counts.fail, 0);
    assert_eq!(counts.timeout, 0);
    assert_eq!(
        counts.pass + counts.skipped + counts.observation_only,
        EXTERNAL_SUITES.len()
    );
    if root.is_none() && env::var_os("TOP_CORPUS_DIR").is_none() {
        assert_eq!(counts.skipped, EXTERNAL_SUITES.len());
    }
    let formatted = report.format_deterministic();
    assert!(formatted.contains("suite=S:singlestep-sh4"));
    assert!(formatted.contains("suite=P:240p-test-suite"));
    assert!(formatted.contains("suite=K:kallistios-examples"));
}
