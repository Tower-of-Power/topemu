// SPDX-License-Identifier: MPL-2.0
//! Synthetic SH-4 programs exercise DBG-01: register banks, dual FPU banks,
//! ITLB/UTLB views, execution breakpoints, stepping and strict passivity.

use top_core::dc::{sh4_ccn, sh4_fpscr, sh4_sr};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, DC_ARM, DC_ITLB_ENTRIES, DC_MAIN_RAM, DC_SH4, DC_SH4_BUS,
    DC_UTLB_ENTRIES, DcPageSize, DebugError, Rule, RuleAction, RuleOptions, RuleSelector,
    RuleTrigger, SourceId, StepUnit, StopDetail,
};

use super::*;

const START: u32 = 0xA000_0000;
const STEP_SH4: StepUnit = StepUnit::Instruction { master: DC_SH4 };

/// Minimal SH-4 little-endian synthetic ROM builder with a fixed literal pool.
struct Sh4Asm {
    code: Vec<u16>,
    pool: Vec<u32>,
    pool_base: usize,
}

impl Sh4Asm {
    fn new(pool_base: usize) -> Self {
        assert_eq!(pool_base & 3, 0);
        Self {
            code: Vec::new(),
            pool: Vec::new(),
            pool_base,
        }
    }

    fn pc(&self) -> u32 {
        START + u32::try_from(self.code.len() * 2).unwrap()
    }

    fn emit(&mut self, word: u16) -> u32 {
        let at = self.pc();
        self.code.push(word);
        at
    }

    /// `MOV.L @(disp, PC), Rn` from the literal pool.
    fn load32(&mut self, reg: u8, value: u32) -> u32 {
        assert!(reg < 16);
        let at = self.pc();
        let base = ((2 * self.code.len()) & !3) + 4;
        let place = self.pool_base + 4 * self.pool.len();
        assert!(place >= base && (place - base) % 4 == 0);
        let disp = u8::try_from((place - base) / 4).unwrap();
        self.pool.push(value);
        self.code
            .push(0xD000 | (u16::from(reg) << 8) | u16::from(disp));
        at
    }

    /// `MOV.L Rm, @Rn`.
    fn store32(&mut self, addr_reg: u8, val_reg: u8) -> u32 {
        self.emit(0x2002 | (u16::from(addr_reg) << 8) | (u16::from(val_reg) << 4))
    }

    /// Store a 32-bit constant at `address`, clobbering `r0` and `r1`.
    fn poke32(&mut self, address: u32, value: u32) {
        self.load32(0, value);
        self.load32(1, address);
        self.store32(1, 0);
    }

    fn mov_imm(&mut self, reg: u8, imm: i8) -> u32 {
        self.emit(0xE000 | (u16::from(reg) << 8) | u16::from(imm.to_le_bytes()[0]))
    }

    fn add_imm(&mut self, reg: u8, imm: i8) -> u32 {
        self.emit(0x7000 | (u16::from(reg) << 8) | u16::from(imm.to_le_bytes()[0]))
    }

    fn finish(self) -> Box<[u8]> {
        assert!(2 * self.code.len() <= self.pool_base);
        let mut rom = vec![0; 0x20_0000];
        for (slot, word) in rom.chunks_exact_mut(2).zip(self.code) {
            slot.copy_from_slice(&word.to_le_bytes());
        }
        for (index, word) in self.pool.into_iter().enumerate() {
            let offset = self.pool_base + 4 * index;
            rom[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
        }
        rom.into()
    }
}

fn boot_rom(rom: Box<[u8]>) -> DcSession {
    let profile = ConsoleProfile {
        cable: Cable::Vga,
        ..ConsoleProfile::default()
    };
    DcSession::boot(setup(profile, rom), NonZeroU64::MIN, &Serial).unwrap()
}

fn pc_rule(pc: u32) -> Rule {
    Rule {
        source: DC_SH4,
        selector: RuleSelector::Instruction { pc },
    }
}

fn once_pc_rule(pc: u32) -> Rule {
    Rule {
        source: DC_SH4,
        selector: RuleSelector::Conditional {
            trigger: RuleTrigger::Pc(pc),
            options: RuleOptions {
                once: true,
                ..RuleOptions::default()
            },
        },
    }
}

fn exec_access_rule(space: top_host_api::AddressSpace, start: u64, end: u64) -> Rule {
    Rule {
        source: DC_SH4,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(space),
            addresses: start..=end,
            kind: AccessKind::Execute,
            lanes: 0,
            phase: AccessPhase::Pre,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

fn run_to_stop(session: &mut DcSession) -> StopReason {
    let mut heard = Heard(0, 0);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut heard,
        effects: &mut NoEffects,
    };
    let RunOutcome::Stopped(reason) = session.run_frame(RETAIN, &mut out) else {
        panic!("expected a debugger stop");
    };
    assert!(matches!(out.video, VideoOut::None));
    assert_eq!(heard.1, 0);
    assert_eq!(session.cut(), reason.cut);
    assert!(!reason.field_finalized);
    assert!(session.digests().is_none());
    reason
}

struct RegRom {
    rom: Box<[u8]>,
    trapa_pc: u32,
    handler: u32,
    fpu_bank0: [u32; 16],
    fpu_bank1: [u32; 16],
    bank0: [u32; 8],
    bank1: [u32; 8],
    sr_bank0: u32,
    fpscr: u32,
}

const REG_VBR: u32 = 0xAC00_1000;
const REG_GBR: u32 = 0x8C00_2220;
const REG_DBR: u32 = 0x8C00_3330;
const REG_MACH: u32 = 0x1234_5678;
const REG_MACL: u32 = 0x9ABC_DEF0;
const REG_PR: u32 = 0xA000_00F4;
const REG_SP: u32 = 0x8CFF_1234;
const REG_FPUL: u32 = 0x4228_0000;

fn register_bank_rom() -> RegRom {
    let handler = REG_VBR + 0x100;
    let fpscr = sh4_fpscr::FR | sh4_fpscr::SZ | sh4_fpscr::PR | sh4_fpscr::DN | 1;
    let sr_bank0 = sh4_sr::MD | sh4_sr::IMASK | sh4_sr::T;
    let mut asm = Sh4Asm::new(0x1C0);
    // Install `sleep; bra sleep; nop` at VBR + 0x100 in main RAM.
    asm.poke32(handler, 0xAFFD_001B);
    asm.poke32(handler + 4, 0x0000_0009);
    for reg in 8_u8..15 {
        asm.load32(reg, 0x8800_0000 | u32::from(reg));
    }
    asm.load32(15, REG_SP);
    for (value, op) in [
        (REG_GBR, 0x401E),
        (REG_VBR, 0x402E),
        (REG_DBR, 0x40FA),
        (REG_MACH, 0x400A),
        (REG_MACL, 0x401A),
        (REG_PR, 0x402A),
    ] {
        asm.load32(0, value);
        asm.emit(op);
    }
    let bank0: [u32; 8] = core::array::from_fn(|i| 0x00B0_0000 | u32::try_from(i).unwrap());
    let mut bank1: [u32; 8] = core::array::from_fn(|i| 0x00B1_0000 | u32::try_from(i).unwrap());
    bank1[0] = sr_bank0;
    for (i, &val) in bank0.iter().enumerate() {
        asm.load32(0, val);
        asm.emit(0x408E | (u16::try_from(i).unwrap() << 4)); // ldc r0, r{i}_bank
    }
    let fpu_bank0: [u32; 16] = core::array::from_fn(|i| 0x3F80_0000 + u32::try_from(i).unwrap());
    let fpu_bank1: [u32; 16] = core::array::from_fn(|i| 0x4000_0000 + u32::try_from(i).unwrap());
    for (n, &bits) in fpu_bank0.iter().enumerate() {
        asm.load32(0, bits);
        asm.emit(0x405A); // lds r0, fpul
        asm.emit(0xF00D | (u16::try_from(n).unwrap() << 8)); // fsts fpul, fr{n}
    }
    asm.emit(0xFBFD); // frchg -> FPSCR.FR = 1
    for (n, &bits) in fpu_bank1.iter().enumerate() {
        asm.load32(0, bits);
        asm.emit(0x405A);
        asm.emit(0xF00D | (u16::try_from(n).unwrap() << 8));
    }
    asm.load32(0, REG_FPUL);
    asm.emit(0x405A);
    asm.load32(0, fpscr);
    asm.emit(0x406A);
    for reg in 1_u8..8 {
        asm.load32(reg, bank1[usize::from(reg)]);
    }
    asm.load32(0, sr_bank0);
    asm.emit(0x400E); // ldc r0, sr -> bank 0 active, BL cleared
    let trapa_pc = asm.emit(0xC32A); // trapa #0x2a
    asm.emit(0x001B); // sleep
    RegRom {
        rom: asm.finish(),
        trapa_pc,
        handler,
        fpu_bank0,
        fpu_bank1,
        bank0,
        bank1,
        sr_bank0,
        fpscr,
    }
}

fn assert_shared_registers(probe: &dyn Probe, expected: &RegRom, sr: u32) {
    let regs = probe.registers(DC_SH4).unwrap();
    assert_eq!(regs.len(), 77);
    let reg = |name: &str| {
        let entry = regs.iter().find(|r| r.name == name).unwrap();
        assert_eq!(entry.bits, 32);
        entry.value
    };
    for (name, val) in [
        ("r0", expected.bank1[0]),
        ("r7", expected.bank1[7]),
        ("r15", REG_SP),
        ("r0_bank0", expected.bank0[0]),
        ("r7_bank1", expected.bank1[7]),
        ("pc", expected.handler),
        ("sr", sr),
        ("ssr", expected.sr_bank0),
        ("spc", expected.trapa_pc + 2),
        ("sgr", REG_SP),
        ("dbr", REG_DBR),
        ("gbr", REG_GBR),
        ("vbr", REG_VBR),
        ("mach", REG_MACH),
        ("macl", REG_MACL),
        ("pr", REG_PR),
        ("fpul", REG_FPUL),
        ("fpscr", expected.fpscr),
        ("fr0", expected.fpu_bank1[0]),
        ("fr15", expected.fpu_bank1[15]),
        ("xf0", expected.fpu_bank0[0]),
        ("xf15", expected.fpu_bank0[15]),
    ] {
        assert_eq!(reg(name), u64::from(val), "{name}");
    }
    assert!(
        probe
            .register_flags(DC_SH4, "sr")
            .iter()
            .any(|f| f.name == "MD" && f.bit == 30)
    );
    assert!(
        probe
            .register_flags(DC_SH4, "fpscr")
            .iter()
            .any(|f| f.name == "FR" && f.bit == 21)
    );
    assert!(probe.register_flags(DC_SH4, "r0").is_empty());
    assert!(probe.register_flags(DC_ARM, "sr").is_empty());
}

#[test]
fn sh4_view_and_registers_expose_both_banks_control_system_and_fpu_banks() {
    let expected = register_bank_rom();
    let mut session = boot_rom(expected.rom.clone());
    let bp_trapa = session.set_rule(pc_rule(expected.trapa_pc)).unwrap();
    let bp_handler = session.set_rule(pc_rule(expected.handler)).unwrap();

    // First stop: right before TRAPA, while bank 0 is active.
    let stop1 = run_to_stop(&mut session);
    assert_eq!(stop1.stops[0].rule_id, bp_trapa);
    let hash1 = session.state_hash().unwrap();
    let cut1 = session.cut();
    let before = session.probe().unwrap().dc_ext().unwrap().dc_sh4();
    assert!(before.privileged() && !before.bank1_active());
    assert_eq!(
        (before.pc, before.sr),
        (expected.trapa_pc, expected.sr_bank0)
    );
    assert!(!before.asleep && !before.mid_step);
    assert_eq!(before.r[..8], expected.bank0);
    assert_eq!(before.r_bank, [expected.bank0, expected.bank1]);
    assert_eq!(before.r[15], REG_SP);
    assert_eq!(
        (before.gbr, before.vbr, before.dbr),
        (REG_GBR, REG_VBR, REG_DBR)
    );
    assert_eq!(
        (before.mach, before.macl, before.pr),
        (REG_MACH, REG_MACL, REG_PR)
    );
    assert_eq!((before.fpul, before.fpscr), (REG_FPUL, expected.fpscr));
    assert!(before.fpu_bank1_active() && before.fpu_double() && before.fpu_pair_transfer());
    assert_eq!(
        (before.fr, before.xf),
        (expected.fpu_bank1, expected.fpu_bank0)
    );
    assert_eq!(before.fpr_bank(), [expected.fpu_bank0, expected.fpu_bank1]);
    assert_eq!(
        before.dr()[0],
        (u64::from(expected.fpu_bank1[0]) << 32) | u64::from(expected.fpu_bank1[1])
    );
    assert_eq!(
        before.xd()[7],
        (u64::from(expected.fpu_bank0[14]) << 32) | u64::from(expected.fpu_bank0[15])
    );
    assert_eq!(session.cut(), cut1);
    assert_eq!(session.state_hash().unwrap(), hash1);

    // Second stop: inside TRAPA handler at VBR + 0x100, bank 1 active again.
    let stop2 = run_to_stop(&mut session);
    assert_eq!(stop2.stops[0].rule_id, bp_handler);
    let hash2 = session.state_hash().unwrap();
    let probe = session.probe().unwrap();
    let after_trap = probe.dc_ext().unwrap().dc_sh4();
    assert!(after_trap.bank1_active());
    assert_eq!(after_trap.pc, expected.handler);
    assert_eq!(after_trap.r[..8], expected.bank1);
    assert_eq!(after_trap.r_bank, [expected.bank0, expected.bank1]);
    assert_eq!(
        (after_trap.ssr, after_trap.spc, after_trap.sgr),
        (expected.sr_bank0, expected.trapa_pc + 2, REG_SP)
    );
    assert_eq!((after_trap.tra, after_trap.expevt), (0x2A << 2, 0x160));
    assert_shared_registers(probe, &expected, after_trap.sr);
    assert_eq!(session.state_hash().unwrap(), hash2);

    // Stepping over SLEEP stops immediately with asleep == true and pc == handler + 2.
    let step_id = session.step(STEP_SH4).unwrap();
    let stop3 = run_to_stop(&mut session);
    assert_eq!(stop3.stops[0].rule_id, step_id);
    let sleeping = session.probe().unwrap().dc_ext().unwrap().dc_sh4();
    assert!(sleeping.asleep);
    assert_eq!(sleeping.pc, expected.handler + 2);
}

#[test]
fn mmu_view_exposes_control_registers_utlb_and_itlb_without_side_effects() {
    const VIRT_PAGE: u32 = 0x0001_0000;
    const PHYS_PAGE: u32 = 0x0C00_4000;
    const RAM_CODE: u32 = 0xAC00_4000;
    const ASID: u32 = 0x23;
    const TTB_VAL: u32 = 0x8C01_0000;
    const SZ_4K: u32 = 1 << 4;
    const SZ_64K: u32 = 1 << 7;
    const PTEL_4K: u32 = PHYS_PAGE
        | sh4_ccn::PTEL_V
        | SZ_4K
        | sh4_ccn::PTEL_PR
        | sh4_ccn::PTEL_C
        | sh4_ccn::PTEL_D
        | sh4_ccn::PTEL_SH
        | sh4_ccn::PTEL_WT;
    const PTEL_64K: u32 = 0x0C02_0000 | sh4_ccn::PTEL_V | SZ_64K | (2 << 5);

    let mut asm = Sh4Asm::new(0x100);
    // Write `mov #0x5a, r2; sleep` into physical main RAM 0x0C00_4000.
    asm.poke32(RAM_CODE, 0x001B_E25A);
    // Program MMU registers and load UTLB entry 3 via LDTLB.
    asm.poke32(sh4_ccn::TTB, TTB_VAL);
    asm.poke32(sh4_ccn::PTEA, 0xA);
    // Include low unaligned VPN bits (0x400) inside the 4 KiB page to test alignment.
    asm.poke32(sh4_ccn::PTEH, (VIRT_PAGE | 0x400) | ASID);
    asm.poke32(sh4_ccn::PTEL, PTEL_4K);
    asm.poke32(
        sh4_ccn::MMUCR,
        (12 << sh4_ccn::MMUCR_URB_SHIFT) | (3 << sh4_ccn::MMUCR_URC_SHIFT) | sh4_ccn::MMUCR_SQMD,
    );
    asm.emit(0x0038); // ldtlb -> UTLB[3]
    // Populate UTLB entry 7 directly via memory-mapped arrays with a 64 KiB page.
    asm.poke32(0xF600_0700, 0x0008_0000 | sh4_ccn::PTEL_V | ASID);
    asm.poke32(0xF700_0700, PTEL_64K);
    asm.poke32(0xF780_0700, 0x5);
    // Enable MMU (AT | SV | SQMD | URB=12) and jump into virtual address 0x0001_0000.
    asm.poke32(
        sh4_ccn::MMUCR,
        (12 << sh4_ccn::MMUCR_URB_SHIFT)
            | sh4_ccn::MMUCR_SQMD
            | sh4_ccn::MMUCR_SV
            | sh4_ccn::MMUCR_AT,
    );
    asm.load32(4, VIRT_PAGE);
    asm.emit(0x442B); // jmp @r4
    asm.emit(0x0009); // nop

    let mut session = boot_rom(asm.finish());
    // Stop on the virtual instruction right after `mov #0x5a, r2` so ITLB is filled.
    let bp = session.set_rule(pc_rule(VIRT_PAGE + 2)).unwrap();
    let stop = run_to_stop(&mut session);
    assert_eq!(stop.stops[0].rule_id, bp);

    let hash = session.state_hash().unwrap();
    let cut = session.cut();
    let probe = session.probe().unwrap();
    let dc = probe.dc_ext().unwrap();
    assert_eq!(dc.dc_sh4().r[2], 0x5A);
    let mmu = dc.dc_mmu();
    assert_eq!(mmu.itlb.len(), DC_ITLB_ENTRIES);
    assert_eq!(mmu.utlb.len(), DC_UTLB_ENTRIES);
    assert!(mmu.enabled);
    assert!(mmu.single_virtual);
    assert!(mmu.store_queues_privileged);
    assert_eq!(mmu.asid, u8::try_from(ASID).unwrap());
    assert_eq!(mmu.ttb, TTB_VAL);
    assert_eq!(mmu.urb, 12);
    assert_eq!(mmu.urc, 1);
    assert_eq!(mmu.lrui, 0b00_1011);

    let u3 = mmu.utlb[3];
    assert!(u3.valid);
    assert_eq!(u3.pteh, (VIRT_PAGE | 0x400) | ASID);
    assert_eq!(u3.ptel, PTEL_4K);
    assert_eq!(u3.ptea, 0xA);
    assert_eq!(u3.vpn, VIRT_PAGE);
    assert_eq!(u3.ppn, PHYS_PAGE);
    assert_eq!(u3.asid, u8::try_from(ASID).unwrap());
    assert_eq!(u3.size, DcPageSize::Size4K);
    assert_eq!(u3.size.bytes(), 4096);
    assert_eq!(u3.protection, 3);
    assert!(u3.dirty && u3.shared && u3.cacheable() && u3.write_through());
    assert!(u3.user_accessible() && u3.writable());

    let u7 = mmu.utlb[7];
    assert!(u7.valid);
    assert_eq!(u7.vpn, 0x0008_0000);
    assert_eq!(u7.ppn, 0x0C02_0000);
    assert_eq!(u7.size, DcPageSize::Size64K);
    assert_eq!(u7.size.bytes(), 65_536);
    assert_eq!(u7.ptea, 0x5);
    assert!(u7.user_accessible() && !u7.writable());

    let itlb_entry = mmu.itlb[3];
    assert!(itlb_entry.valid);
    assert_eq!(itlb_entry.vpn, VIRT_PAGE);
    assert_eq!(itlb_entry.ppn, PHYS_PAGE);
    assert_eq!(itlb_entry.ptea, 0xA);
    assert_eq!(itlb_entry.size, DcPageSize::Size4K);
    // Hardware quirk: ITLB drops D, WT and PR[0].
    assert!(!itlb_entry.dirty);
    assert!(!itlb_entry.write_through());
    assert!(!itlb_entry.writable());
    assert!(itlb_entry.user_accessible());

    // Repeated inspections are strictly passive.
    assert_eq!(dc.dc_mmu(), mmu);
    assert_eq!(session.cut(), cut);
    assert_eq!(session.state_hash().unwrap(), hash);
}

struct BreakRom {
    rom: Box<[u8]>,
    init_pc: u32,
    loop_pc: u32,
    branch_pc: u32,
    after_skip: u32,
    virt_page: u32,
    phys_offset: u32,
}

fn breakpoint_rom() -> BreakRom {
    const VIRT_PAGE: u32 = 0x0002_0000;
    const PHYS_OFFSET: u32 = 0x0000_5000;
    const PHYS_PAGE: u32 = 0x0C00_0000 + PHYS_OFFSET;
    const RAM_CODE: u32 = 0xAC00_0000 + PHYS_OFFSET;
    const PTEL_4K: u32 =
        PHYS_PAGE | sh4_ccn::PTEL_V | (1 << 4) | sh4_ccn::PTEL_PR | sh4_ccn::PTEL_D;

    let mut asm = Sh4Asm::new(0x100);
    let init_pc = asm.mov_imm(3, 3);
    let loop_pc = asm.add_imm(4, 1);
    asm.emit(0x4310); // dt r3
    asm.emit(0x8BFC); // bf loop_pc
    let branch_pc = asm.emit(0xA001); // bra after_skip
    asm.add_imm(6, 7); // delay slot: r6 += 7
    asm.mov_imm(5, 99); // skipped
    let after_skip = asm.mov_imm(7, 1);

    asm.poke32(RAM_CODE, 0x001B_E233); // mov #0x33, r2; sleep
    asm.poke32(sh4_ccn::PTEH, VIRT_PAGE);
    asm.poke32(sh4_ccn::PTEL, PTEL_4K);
    asm.poke32(sh4_ccn::MMUCR, 0);
    asm.emit(0x0038); // ldtlb -> UTLB[0]
    asm.poke32(sh4_ccn::MMUCR, sh4_ccn::MMUCR_AT);
    asm.load32(1, VIRT_PAGE);
    asm.emit(0x412B); // jmp @r1
    asm.emit(0x0009); // nop
    BreakRom {
        rom: asm.finish(),
        init_pc,
        loop_pc,
        branch_pc,
        after_skip,
        virt_page: VIRT_PAGE,
        phys_offset: PHYS_OFFSET,
    }
}

fn assert_invalid_rules_leave_state(session: &mut DcSession, id: top_host_api::RuleId, pc: u32) {
    let snapshot = session.rules();
    for bad in [
        pc_rule(pc + 1),
        Rule {
            source: DC_ARM,
            selector: RuleSelector::Instruction { pc: 0 },
        },
        Rule {
            source: SourceId(0),
            selector: RuleSelector::Instruction { pc: 0 },
        },
        Rule {
            source: DC_SH4,
            selector: RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(0),
                options: RuleOptions {
                    condition: Some("r0 == 1".into()),
                    ..RuleOptions::default()
                },
            },
        },
        exec_access_rule(DC_MAIN_RAM, 1 << 24, 1 << 24),
        exec_access_rule(DC_SH4_BUS, 1, 1),
    ] {
        assert!(session.replace_rule(id, bad).is_err());
    }
    assert_eq!(
        session.step(StepUnit::Instruction {
            master: SourceId(0)
        }),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.step(StepUnit::Line), Err(DebugError::Unsupported));
    assert_eq!(session.rules(), snapshot);
}

#[test]
fn breakpoints_hit_once_replace_clear_step_and_match_physical_main_ram_execute() {
    let rom = breakpoint_rom();
    let mut session = boot_rom(rom.rom);
    let initial_hash = session.state_hash().unwrap();

    // 1. Breakpoint at reset PC stops at tick 0 before executing anything.
    let first = session.set_rule(pc_rule(rom.init_pc)).unwrap();
    assert!(session.armed());
    let stop0 = run_to_stop(&mut session);
    assert_eq!(stop0.cut, Time::dc(0));
    assert_eq!(
        (stop0.stops[0].rule_id, stop0.stops[0].occurrence),
        (first, 1)
    );
    assert!(stop0.stops[0].pending);
    assert_eq!(
        stop0.stops[0].detail,
        StopDetail::Instruction { pc: rom.init_pc }
    );
    assert_eq!(session.state_hash().unwrap(), initial_hash);

    // 2. Replace with a loop breakpoint, plus a one-shot breakpoint on the same PC.
    let loop_bp = session.replace_rule(first, pc_rule(rom.loop_pc)).unwrap();
    let once_bp = session.set_rule(once_pc_rule(rom.loop_pc)).unwrap();
    assert_invalid_rules_leave_state(&mut session, loop_bp, rom.init_pc);

    let hit1 = run_to_stop(&mut session);
    assert_eq!(hit1.stops.len(), 2);
    assert_eq!(
        (hit1.stops[0].rule_id, hit1.stops[1].rule_id),
        (loop_bp, once_bp)
    );
    assert!(session.rule_status(once_bp).unwrap().disabled);
    assert_eq!(session.rule_hits().len(), 2);

    let hit2 = run_to_stop(&mut session);
    assert_eq!(hit2.stops.len(), 1);
    assert_eq!(
        (hit2.stops[0].rule_id, hit2.stops[0].occurrence),
        (loop_bp, 2)
    );
    assert_eq!(session.dc_ext().unwrap().dc_sh4().r[4], 1);

    // 3. Clear breakpoints, RunTo branch_pc, then step delayed branch + slot atomically.
    session.clear_rule(loop_bp).unwrap();
    session.clear_rule(once_bp).unwrap();
    assert!(!session.armed());
    let run_to = session
        .step(StepUnit::RunTo {
            master: DC_SH4,
            pc: rom.branch_pc,
        })
        .unwrap();
    let at_branch = run_to_stop(&mut session);
    assert_eq!(at_branch.stops[0].rule_id, run_to);
    assert!(!at_branch.step_pending);
    assert_eq!(session.dc_ext().unwrap().dc_sh4().r[4], 3);

    let step_branch = session.step(STEP_SH4).unwrap();
    let after_branch = run_to_stop(&mut session);
    assert_eq!(after_branch.stops[0].rule_id, step_branch);
    let sh4 = session.dc_ext().unwrap().dc_sh4();
    assert_eq!((sh4.pc, sh4.r[6], sh4.r[5]), (rom.after_skip, 7, 0));

    // Pause cancels a pending step without advancing time.
    let cancelled = session.step(STEP_SH4).unwrap();
    let before_pause = session.cut();
    assert_eq!(session.pause(), Ok(before_pause));
    assert!(!session.armed());
    assert_eq!(session.clear_rule(cancelled), Err(DebugError::UnknownRule));

    // 4. Physical DC_MAIN_RAM execute breakpoint catches MMU-translated fetch at virt_page.
    let offset = u64::from(rom.phys_offset);
    let ram_bp = session
        .set_rule(exec_access_rule(DC_MAIN_RAM, offset, offset))
        .unwrap();
    let ram_stop = run_to_stop(&mut session);
    assert_eq!(ram_stop.stops[0].rule_id, ram_bp);
    assert_eq!(
        ram_stop.stops[0].detail,
        StopDetail::Access {
            space: AccessSpace::Architectural(DC_MAIN_RAM),
            address: offset,
            kind: AccessKind::Execute,
            lanes: 0,
            phase: AccessPhase::Pre,
            value: None,
            status: None,
        }
    );
    assert_eq!(session.dc_ext().unwrap().dc_sh4().pc, rom.virt_page);
    // Passivity check: ITLB is still empty because we stopped before fetching virt_page.
    assert!(
        session
            .dc_ext()
            .unwrap()
            .dc_mmu()
            .itlb
            .iter()
            .all(|e| !e.valid)
    );
}

#[test]
fn mid_field_breakpoints_restore_and_speculation_preserve_exact_output_and_state() {
    // Build a VGA striped program that spins for ~12,000 iterations after setup
    // so the breakpoint fires well inside the field after lines and PCM have run.
    let mut stores = vec![
        (0xA500_0000, 0xF800_F800),
        (0xA500_0500, 0x07E0_07E0),
        (REGS + 0x050, 0),
        (REGS + 0x054, 0x500),
        (REGS + 0x040, BORDER),
    ];
    stores.extend(OFFSETS.map(|offset| REGS + offset).into_iter().zip(VGA));

    let mut asm = Sh4Asm::new(0x180);
    for (address, value) in stores {
        asm.poke32(address, value);
    }
    asm.load32(2, 12_000);
    asm.emit(0x4210); // dt r2
    asm.emit(0x8BFD); // bf spin
    let done_pc = asm.emit(0x001B); // sleep
    asm.emit(0xAFFD); // bra done_pc
    asm.emit(0x0009); // nop
    let rom = asm.finish();

    let mut straight = boot_rom(rom.clone());
    let mut resumed = boot_rom(rom);

    let (straight_pic, straight_pcm) = run(&mut straight);
    let straight_digests = straight.digests().unwrap();
    let straight_cut = straight.cut();
    let straight_hash = straight.state_hash().unwrap();

    // Stop mid-field on done_pc, inspect, clear, and continue the same field.
    let bp = resumed.set_rule(pc_rule(done_pc)).unwrap();
    let stop = run_to_stop(&mut resumed);
    assert_eq!(stop.stops[0].rule_id, bp);
    assert!(stop.cut.edge > 0);
    assert!(resumed.partial.is_some());
    assert!(!resumed.pcm.frames.is_empty());
    assert!(resumed.retained_picture().is_none());
    let stop_state = resumed.save_bytes(StateContext::File).unwrap();
    let stop_hash = resumed.state_hash().unwrap();

    // Speculative and Replay phases must not trigger host breakpoints.
    for phase in [ExecutionPhase::Speculative, ExecutionPhase::Replay] {
        resumed.reset(ResetKind::PowerOn).unwrap();
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Heard(0, 0),
            effects: &mut NoEffects,
        };
        assert_eq!(
            resumed.run_frame(RunControl { phase, ..RETAIN }, &mut out),
            RunOutcome::FrameDone
        );
        assert_eq!(resumed.rule_status(bp).unwrap().matches, 0);
    }

    // Restoring the saved breakpoint cut re-arms rules and replays identically.
    resumed.load_bytes(StateContext::File, &stop_state).unwrap();
    assert_eq!(resumed.state_hash().unwrap(), stop_hash);
    assert_eq!(resumed.rule_status(bp).unwrap().matches, 0);
    assert_eq!(run_to_stop(&mut resumed).stops[0].rule_id, bp);

    // Reload clean start, hit breakpoint mid-field, inspect passively, clear and finish field.
    resumed.reset(ResetKind::PowerOn).unwrap();
    let _ = run_to_stop(&mut resumed);
    let _ = resumed.dc_ext().unwrap().dc_sh4();
    let _ = resumed.dc_ext().unwrap().dc_mmu();
    let _ = resumed.registers(DC_SH4).unwrap();
    resumed.clear_rule(bp).unwrap();
    let (resumed_pic, resumed_pcm) = run(&mut resumed);

    assert_eq!(resumed_pic, straight_pic);
    assert_eq!(
        (resumed_pcm.0, resumed_pcm.1),
        (straight_pcm.0, straight_pcm.1)
    );
    assert_eq!(resumed.digests(), Some(straight_digests));
    assert_eq!(resumed.cut(), straight_cut);
    assert_eq!(resumed.state_hash().unwrap(), straight_hash);
}

#[test]
fn stop_after_shortened_field_finalizes_picture_and_audio() {
    // At reset, field_candidate predicts 263 lines at 13.5 MHz (~16.71 ms).
    // Shorten SPG_LOAD to 16 lines at 27 MHz (~0.508 ms) and hit a breakpoint
    // just after line 15 ends (~0.519 ms), before line 0 of the next field.
    let mut mode = VGA;
    mode[0] = pair(15, 857); // SPG_LOAD: 16 lines x 858 clocks
    let mut asm = Sh4Asm::new(0x180);
    for (offset, value) in OFFSETS.into_iter().zip(mode) {
        asm.poke32(REGS + offset, value);
    }
    asm.load32(2, 34_500);
    asm.emit(0x4210); // dt r2
    asm.emit(0x8BFD); // bf .-2
    let done_pc = asm.emit(0x001B); // sleep
    asm.emit(0xAFFD); // bra done_pc
    asm.emit(0x0009); // nop

    let mut session = boot_rom(asm.finish());
    let bp = session.set_rule(pc_rule(done_pc)).unwrap();
    let mut heard = Heard(0, 0);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut heard,
        effects: &mut NoEffects,
    };
    let RunOutcome::Stopped(reason) = session.run_frame(RETAIN, &mut out) else {
        panic!("expected a debugger stop after the shortened field ended");
    };
    assert!(reason.field_finalized);
    assert_eq!(reason.stops.len(), 1);
    assert_eq!(reason.stops[0].rule_id, bp);
    assert!(matches!(out.video, VideoOut::Software(_)));
    assert!(heard.1 > 0);
    assert!(session.digests().is_some());
    assert!(session.partial.is_none());
}
