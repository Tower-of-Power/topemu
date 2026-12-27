// SPDX-License-Identifier: MPL-2.0
//! Synthetic tests for the Saturn DBG-01 passive debugger extension and session probe.

use super::*;
use top_core::saturn::{Area, Launch, Profile};
use top_host_api::{
    AddressSpace, CoreSession, DebugError, SATURN_BACKUP_RAM, SATURN_BOOT_ROM, SATURN_M68K,
    SATURN_M68K_BUS, SATURN_MASTER_CACHE_RAM, SATURN_SH2_MASTER, SATURN_SH2_MASTER_BUS,
    SATURN_SH2_SLAVE, SATURN_SH2_SLAVE_BUS, SATURN_SLAVE_CACHE_RAM, SATURN_SOUND_RAM,
    SATURN_VDP1_DISPLAY_FB, SATURN_VDP1_DRAW_FB, SATURN_VDP1_VRAM, SATURN_VDP2_CRAM,
    SATURN_VDP2_VRAM, SATURN_WORK_RAM_HIGH, SATURN_WORK_RAM_LOW, SaturnClockMode, SaturnSh2Role,
    SourceId, StepUnit,
};
use top_time::civil::CivilTime;

const START: Start = Start {
    now: CivilTime::Y2000,
    away: None,
    kept: None,
};

const NOP: u16 = 0x0009;
const ENTRY: u32 = 0x400;
const SLAVE_ENTRY: u32 = 0x600;
/// Sentinel placed in work RAM high once the master begins initialising, so
/// when the slave releases from reset at `ENTRY` it branches to `SLAVE_ENTRY`.
const SLAVE_MAGIC: u32 = 0x534C_4156;

/// Minimal big-endian SH-2 assembler for self-contained boot ROM fixtures.
struct Sh2Asm {
    origin: u32,
    code: Vec<u16>,
    pool: Vec<u32>,
    fixups: Vec<(usize, usize)>,
}

impl Sh2Asm {
    fn at(origin: u32) -> Self {
        Self {
            origin,
            code: Vec::new(),
            pool: Vec::new(),
            fixups: Vec::new(),
        }
    }

    fn op(&mut self, word: u16) -> &mut Self {
        self.code.push(word);
        self
    }

    fn load_u32(&mut self, reg: u16, value: u32) -> &mut Self {
        let index = self
            .pool
            .iter()
            .position(|&existing| existing == value)
            .unwrap_or_else(|| {
                let next = self.pool.len();
                self.pool.push(value);
                next
            });
        self.fixups.push((self.code.len(), index));
        self.op(0xD000 | (reg << 8))
    }

    fn mov_imm(&mut self, reg: u16, imm: u8) -> &mut Self {
        self.op(0xE000 | (reg << 8) | u16::from(imm))
    }

    fn store_b(&mut self, src: u16, dst: u16) -> &mut Self {
        self.op(0x2000 | (dst << 8) | (src << 4))
    }

    fn store_w(&mut self, src: u16, dst: u16) -> &mut Self {
        self.op(0x2001 | (dst << 8) | (src << 4))
    }

    fn store_l(&mut self, src: u16, dst: u16) -> &mut Self {
        self.op(0x2002 | (dst << 8) | (src << 4))
    }

    fn write_u32(&mut self, address: u32, value: u32) -> &mut Self {
        self.load_u32(1, address).load_u32(2, value).store_l(2, 1)
    }

    fn write_u16(&mut self, address: u32, value: u16) -> &mut Self {
        self.load_u32(1, address)
            .load_u32(2, u32::from(value))
            .store_w(2, 1)
    }

    fn write_u8(&mut self, address: u32, value: u8) -> &mut Self {
        self.load_u32(1, address).mov_imm(2, value).store_b(2, 1)
    }

    fn smpc_cmd(&mut self, cmd: u8) -> &mut Self {
        // SF = 1, COMREG = cmd, poll SF bit 0 until clear.
        self.load_u32(1, 0x2010_0063) // SF
            .load_u32(2, 0x2010_001F) // COMREG
            .mov_imm(0, 1)
            .store_b(0, 1)
            .mov_imm(0, cmd)
            .store_b(0, 2)
            .op(0x6010) // mov.b @r1,r0
            .op(0xC801) // tst #1,r0 (T=1 when SF&1 == 0)
            .op(0x8BFC) // bf -4 (back to mov.b @r1,r0)
    }

    fn emit(mut self, rom: &mut [u8]) {
        let end = self.origin + u32::try_from(self.code.len() * 2).unwrap();
        let pool_base = (end + 3) & !3;
        for (slot, pool_index) in self.fixups {
            let pc = self.origin + u32::try_from(slot * 2).unwrap();
            let base = (pc + 4) & !3;
            let target = pool_base + u32::try_from(pool_index * 4).unwrap();
            let disp = (target - base) / 4;
            assert!(disp <= 0xFF, "literal pool out of range");
            self.code[slot] |= u16::try_from(disp).unwrap();
        }
        let code_at = self.origin as usize;
        for (bytes, &word) in rom[code_at..].chunks_exact_mut(2).zip(&self.code) {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
        let pool_at = pool_base as usize;
        for (bytes, &word) in rom[pool_at..].chunks_exact_mut(4).zip(&self.pool) {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
    }
}

/// Boot ROM that:
/// - Writes distinct patterns into Work RAM Low/High, Backup RAM, VDP1 VRAM/FB,
///   VDP2 VRAM/CRAM, and Sound RAM (including a 68EC000 program at `0x000100`).
/// - Enables Master SH-2 cache and writes `0xA5` to Master cache RAM `C000_0020`.
/// - Starts both the Slave SH-2 (`SSHON`, which branches to `SLAVE_ENTRY`, sets
///   `R7 = 0x5A`, writes `0x5C` to Slave cache RAM `C000_0030`, and loops) and
///   the 68EC000 sound CPU (`SNDON`, which sets `D0 = 0x2A`, runs `NOP`, and
///   loops at `0x000104`).
fn full_boot_rom() -> Vec<u8> {
    let mut rom = vec![0_u8; 512 * 1024];
    rom[0..4].copy_from_slice(&ENTRY.to_be_bytes());
    rom[4..8].copy_from_slice(&0x0600_2000_u32.to_be_bytes());

    let mut master = Sh2Asm::at(ENTRY);
    // Distinguish slave from master via work RAM high magic word.
    master
        .load_u32(1, 0x2600_0000)
        .load_u32(2, SLAVE_MAGIC)
        .op(0x6012) // mov.l @r1,r0
        .op(0x3020) // cmp/eq r2,r0
        .op(0x8B02) // bf +2 instructions (skip jump if master)
        .load_u32(0, SLAVE_ENTRY)
        .op(0x402B) // jmp @r0
        .op(NOP)
        // Master path: claim sentinel and seed every memory region.
        .store_l(2, 1)
        .write_u32(0x2020_0000, 0x1122_3344) // Work RAM Low
        .write_u32(0x2600_0100, 0x5566_7788) // Work RAM High
        .write_u8(0x2018_0001, 0xC3) // Backup RAM cell 0
        .write_u32(0x25C0_0000, 0xDEAD_BEEF) // VDP1 VRAM
        .write_u16(0x25D0_0002, 0x0002) // VDP1 FBCR: manual mode (no auto swap/erase)
        .write_u32(0x25C8_0000, 0xCAFE_BABE) // VDP1 Draw FB
        .write_u32(0x25E0_0000, 0x0123_4567) // VDP2 VRAM
        .write_u16(0x25F0_0000, 0x7C1F) // VDP2 CRAM entry 0
        // 68EC000 vectors & program in Sound RAM:
        // 0x000000: SSP = 0x0000_1000, PC = 0x0000_0100
        // 0x000100: MOVEQ #$2A, D0 (0x702A); NOP (0x4E71); BRA.S -2 (0x60FE)
        .write_u32(0x25A0_0000, 0x0000_1000)
        .write_u32(0x25A0_0004, 0x0000_0100)
        .write_u16(0x25A0_0100, 0x702A)
        .write_u16(0x25A0_0102, 0x4E71)
        .write_u16(0x25A0_0104, 0x60FE)
        // Write Master cache RAM directly and enable Master cache (CP | CE).
        .write_u8(0xFFFF_FE92, 0x11)
        .write_u8(0xC000_0020, 0xA5)
        // Start Slave SH-2 (SSHON = 0x02) and Sound 68EC000 (SNDON = 0x06).
        .smpc_cmd(0x02)
        .smpc_cmd(0x06)
        .mov_imm(6, 0x33)
        .op(0xAFFE) // bra self
        .op(NOP);
    master.emit(&mut rom);

    let mut slave = Sh2Asm::at(SLAVE_ENTRY);
    slave
        .load_u32(15, 0x0600_3000)
        .write_u8(0xC000_0030, 0x5C)
        .mov_imm(7, 0x5A)
        .op(0xAFFE) // bra self
        .op(NOP);
    slave.emit(&mut rom);

    rom
}

fn new_session(rom: &[u8]) -> SaturnSession {
    let launch = Launch {
        profile: Profile { area: Area::Japan },
        boot_rom: rom,
        start: START,
        backup: None,
    };
    SaturnSession::new(Saturn::power_on(launch, NonZeroU64::MIN).unwrap())
}

fn hash(session: &mut SaturnSession) -> top_state::StateHash {
    session.state_hash().unwrap()
}

#[test]
fn power_on_probe_exposes_three_cpus_fifteen_spaces_and_reset_states() {
    let rom = full_boot_rom();
    let mut session = new_session(&rom);
    assert!(session.caps().probe);

    let probe = session.probe().expect("SaturnSession exposes a probe");
    assert_eq!(probe.cpus().len(), 3);
    assert_eq!(probe.sources().len(), 3);
    assert_eq!(probe.address_spaces().len(), 15);
    assert!(probe.editable_spaces().is_empty());
    assert_eq!(probe.searchable_spaces().len(), 12);
    assert!(!probe.steps_fields());
    assert_eq!(probe.pause(), Ok(Time::saturn(0)));
    assert_eq!(
        probe.step(StepUnit::Instruction {
            master: SATURN_SH2_MASTER,
        }),
        Err(DebugError::Unsupported)
    );
    assert_eq!(probe.clear_rule(1), Err(DebugError::UnknownRule));
    assert_eq!(
        probe.last_writer(SATURN_WORK_RAM_HIGH, 0),
        Err(DebugError::Unsupported)
    );
    assert_eq!(
        probe.write(SATURN_WORK_RAM_HIGH, 0, 1, 0, Time::saturn(0)),
        Err(DebugError::Unsupported)
    );

    let ext = probe.saturn_ext().expect("SaturnProbeExt implemented");
    let view = ext.saturn_view();
    assert_eq!(view.at, Time::saturn(0));
    assert_eq!(view.bus.clock_mode, SaturnClockMode::Dots320);
    assert!(view.bus.cd_on);
    assert!(!view.master.reset_held);
    assert!(view.slave.reset_held);
    assert!(view.sound_cpu.reset_held);
    assert_eq!(view.sound_cpu.pc, None);
    assert_eq!(view.master, ext.saturn_sh2(SaturnSh2Role::Master));
    assert_eq!(view.slave, ext.saturn_sh2(SaturnSh2Role::Slave));
    assert_eq!(view.sound_cpu, ext.saturn_m68k());

    // Slave SH-2 and 68EC000 are in reset at power-on: location is Unavailable.
    assert!(probe.location(SATURN_SH2_MASTER).is_ok());
    assert_eq!(
        probe.location(SATURN_SH2_SLAVE),
        Err(DebugError::Unavailable)
    );
    assert_eq!(probe.location(SATURN_M68K), Err(DebugError::Unavailable));
    assert_eq!(probe.location(SourceId(99)), Err(DebugError::InvalidTarget));

    // Memory regions catalogue matches every physical memory_len.
    let regions = ext.saturn_memory_regions();
    assert_eq!(regions.len(), 12);
    for region in regions {
        assert_eq!(probe.memory_len(region.space), Some(region.size));
    }
    assert_eq!(probe.memory_len(SATURN_SH2_MASTER_BUS), Some(1 << 32));
    assert_eq!(probe.memory_len(SATURN_SH2_SLAVE_BUS), Some(1 << 32));
    assert_eq!(probe.memory_len(SATURN_M68K_BUS), Some(1 << 24));
    assert_eq!(probe.memory_len(AddressSpace(0xDEAD)), None);
}

#[test]
fn register_flags_match_sh2_and_68000_manuals() {
    let rom = full_boot_rom();
    let mut session = new_session(&rom);
    let probe = session.probe().unwrap();
    let pairs = |flags: &[top_host_api::RegisterFlag]| -> Vec<(&'static str, u8)> {
        flags.iter().map(|f| (f.name, f.bit)).collect()
    };
    assert_eq!(
        pairs(probe.register_flags(SATURN_SH2_MASTER, "SR")),
        vec![
            ("M", 9),
            ("Q", 8),
            ("I3", 7),
            ("I2", 6),
            ("I1", 5),
            ("I0", 4),
            ("S", 1),
            ("T", 0),
        ]
    );
    assert_eq!(
        pairs(probe.register_flags(SATURN_SH2_SLAVE, "CCR")),
        vec![
            ("W1", 7),
            ("W0", 6),
            ("CP", 4),
            ("TW", 3),
            ("OD", 2),
            ("ID", 1),
            ("CE", 0),
        ]
    );
    assert_eq!(
        pairs(probe.register_flags(SATURN_M68K, "SR")),
        vec![
            ("T", 15),
            ("S", 13),
            ("I2", 10),
            ("I1", 9),
            ("I0", 8),
            ("X", 4),
            ("N", 3),
            ("Z", 2),
            ("V", 1),
            ("C", 0),
        ]
    );
    assert!(probe.register_flags(SATURN_SH2_MASTER, "R0").is_empty());
    assert!(probe.register_flags(SourceId(99), "SR").is_empty());
}

#[test]
fn running_all_three_processors_populates_views_registers_and_listings() {
    let rom = full_boot_rom();
    let mut session = new_session(&rom);
    // Run two fields so SMPC SSHON + SNDON complete and all three CPUs settle in loops.
    session.run_field(0).unwrap();
    session.run_field(1).unwrap();

    let probe = session.probe().unwrap();
    let ext = probe.saturn_ext().unwrap();
    let view = ext.saturn_view();

    // Master SH-2: running, cache enabled, R6 == 0x33, looping past ENTRY.
    assert!(!view.master.reset_held);
    assert!(!view.master.halted);
    assert!(view.master.cache_enabled());
    assert_eq!(view.master.r[6], 0x33);
    assert!(view.master.pc > ENTRY && view.master.pc < SLAVE_ENTRY);
    assert!(view.master.retired > 0);

    // Slave SH-2: released by SSHON, R7 == 0x5A, looping in SLAVE_ENTRY.
    assert!(!view.slave.reset_held);
    assert!(!view.slave.halted);
    assert_eq!(view.slave.r[7], 0x5A);
    assert!(view.slave.pc >= SLAVE_ENTRY);
    assert!(view.slave.retired > 0);

    // Sound 68EC000: released by SNDON, D0 == 0x2A, looping at 0x0000_0104.
    assert!(!view.sound_cpu.reset_held);
    assert!(!view.sound_cpu.hung);
    assert!(view.sound_cpu.supervisor());
    assert_eq!(view.sound_cpu.d[0], 0x2A);
    assert_eq!(view.sound_cpu.pc, Some(0x0000_0104));

    // Probe::registers agrees with SaturnView for all three CPUs.
    let master_regs = probe.registers(SATURN_SH2_MASTER).unwrap();
    assert!(
        master_regs
            .iter()
            .any(|r| r.name == "R6" && r.value == 0x33)
    );
    assert!(
        master_regs
            .iter()
            .any(|r| r.name == "CCR" && r.bits == 8 && r.value == u64::from(view.master.ccr))
    );
    let slave_regs = probe.registers(SATURN_SH2_SLAVE).unwrap();
    assert!(slave_regs.iter().any(|r| r.name == "R7" && r.value == 0x5A));
    let m68k_regs = probe.registers(SATURN_M68K).unwrap();
    assert!(m68k_regs.iter().any(|r| r.name == "D0" && r.value == 0x2A));
    assert!(
        m68k_regs
            .iter()
            .any(|r| r.name == "PC" && r.value == 0x0000_0104)
    );
    assert_eq!(
        probe.registers(SourceId(99)),
        Err(DebugError::InvalidTarget)
    );

    // Disassembly and listings work for both SH-2s and the 68EC000.
    assert_eq!(
        probe.disassemble(SATURN_SH2_MASTER, 0x400, &0x0009_u16.to_be_bytes()),
        Some("nop".into())
    );
    assert_eq!(
        probe.disassemble(SATURN_M68K, 0x102, &0x4E71_u16.to_be_bytes()),
        Some("NOP".into())
    );
    assert_eq!(probe.disassemble(SourceId(99), 0, &[0, 0]), None);

    let master_loc = probe.location(SATURN_SH2_MASTER).unwrap();
    assert!(master_loc.complete && master_loc.bytes.len() == 2);
    let slave_loc = probe.location(SATURN_SH2_SLAVE).unwrap();
    assert!(slave_loc.complete && slave_loc.bytes.len() == 2);
    let m68k_loc = probe.location(SATURN_M68K).unwrap();
    assert_eq!(m68k_loc.pc, 0x0000_0104);
    assert_eq!(m68k_loc.bytes, [0x60, 0xFE]);

    let sh_lines = probe.listing(SATURN_SH2_SLAVE, SLAVE_ENTRY, 4).unwrap();
    assert_eq!(sh_lines.len(), 4);
    assert_eq!(sh_lines[0].pc, SLAVE_ENTRY);
    let m68k_lines = probe.listing(SATURN_M68K, 0x0000_0100, 3).unwrap();
    assert_eq!(m68k_lines.len(), 3);
    assert_eq!(m68k_lines[0].pc, 0x0000_0100);
    assert_eq!(m68k_lines[1].pc, 0x0000_0102);
    assert_eq!(m68k_lines[1].text, "NOP");
    assert_eq!(m68k_lines[2].pc, 0x0000_0104);
    assert_eq!(m68k_lines[2].bytes, [0x60, 0xFE]);
    assert_eq!(m68k_lines[2].target, None);
    assert_eq!(
        probe.listing(SATURN_M68K, 0x0100_0000, 1),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn peek_covers_all_physical_and_logical_spaces_and_rejects_out_of_bounds() {
    let rom = full_boot_rom();
    let mut session = new_session(&rom);
    session.run_field(0).unwrap();
    session.run_field(1).unwrap();

    let probe = session.probe().unwrap();
    let mut b4 = [0_u8; 4];
    let mut b2 = [0_u8; 2];
    let mut b1 = [0_u8; 1];

    probe.peek(SATURN_BOOT_ROM, 0, &mut b4).unwrap();
    assert_eq!(b4, ENTRY.to_be_bytes());
    probe.peek(SATURN_WORK_RAM_LOW, 0, &mut b4).unwrap();
    assert_eq!(b4, 0x1122_3344_u32.to_be_bytes());
    probe.peek(SATURN_WORK_RAM_HIGH, 0x100, &mut b4).unwrap();
    assert_eq!(b4, 0x5566_7788_u32.to_be_bytes());
    probe.peek(SATURN_BACKUP_RAM, 0, &mut b1).unwrap();
    assert_eq!(b1, [0xC3]);
    probe.peek(SATURN_SOUND_RAM, 0x100, &mut b2).unwrap();
    assert_eq!(b2, [0x70, 0x2A]);
    probe.peek(SATURN_VDP1_VRAM, 0, &mut b4).unwrap();
    assert_eq!(b4, 0xDEAD_BEEF_u32.to_be_bytes());
    probe.peek(SATURN_VDP1_DRAW_FB, 0, &mut b4).unwrap();
    assert_eq!(b4, 0xCAFE_BABE_u32.to_be_bytes());
    probe.peek(SATURN_VDP1_DISPLAY_FB, 0, &mut b4).unwrap();
    assert_ne!(b4, 0xCAFE_BABE_u32.to_be_bytes());
    probe.peek(SATURN_VDP2_VRAM, 0, &mut b4).unwrap();
    assert_eq!(b4, 0x0123_4567_u32.to_be_bytes());
    probe.peek(SATURN_VDP2_CRAM, 0, &mut b2).unwrap();
    assert_eq!(b2, [0x7C, 0x1F]);
    probe.peek(SATURN_MASTER_CACHE_RAM, 0x20, &mut b1).unwrap();
    assert_eq!(b1, [0xA5]);
    probe.peek(SATURN_SLAVE_CACHE_RAM, 0x30, &mut b1).unwrap();
    assert_eq!(b1, [0x5C]);

    // Logical bus peeks agree across all three processors.
    probe
        .peek(SATURN_SH2_MASTER_BUS, 0xC000_0020, &mut b1)
        .unwrap();
    assert_eq!(b1, [0xA5]);
    probe
        .peek(SATURN_SH2_SLAVE_BUS, 0xC000_0030, &mut b1)
        .unwrap();
    assert_eq!(b1, [0x5C]);
    probe.peek(SATURN_M68K_BUS, 0x00_0100, &mut b2).unwrap();
    assert_eq!(b2, [0x70, 0x2A]);

    // Out-of-bounds peeks are refused with InvalidTarget; empty peeks at end succeed.
    probe.peek(SATURN_SH2_MASTER_BUS, 1 << 32, &mut []).unwrap();
    probe.peek(SATURN_M68K_BUS, 1 << 24, &mut []).unwrap();
    probe.peek(SATURN_BACKUP_RAM, 0x8000, &mut []).unwrap();
    assert_eq!(
        probe.peek(SATURN_BACKUP_RAM, 0x8000, &mut b1),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        probe.peek(SATURN_SH2_MASTER_BUS, 0xFFFF_FFFF, &mut b2),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        probe.peek(SATURN_M68K_BUS, 0x0100_0000, &mut b1),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        probe.peek(AddressSpace(0xDEAD), 0, &mut b1),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn passive_inspection_preserves_state_hash_and_determinism_across_cuts() {
    let rom = full_boot_rom();
    let mut inspected = new_session(&rom);
    let mut untouched = new_session(&rom);

    for field in 0..3 {
        inspected.run_field(field).unwrap();
        untouched.run_field(field).unwrap();
        let before = hash(&mut inspected);
        assert_eq!(
            before,
            hash(&mut untouched),
            "before inspection at field {field}"
        );

        // Exercise every single view, register set, location, listing, and address space,
        // including side-effecting chip registers on the logical bus.
        {
            let probe = inspected.probe().unwrap();
            let ext = probe.saturn_ext().unwrap();
            let _ = ext.saturn_view();
            let _ = ext.saturn_sh2(SaturnSh2Role::Master);
            let _ = ext.saturn_sh2(SaturnSh2Role::Slave);
            let _ = ext.saturn_m68k();
            let _ = probe.beam();
            for cpu in probe.cpus() {
                let _ = probe.registers(cpu.source).unwrap();
                let _ = probe.location(cpu.source);
                let _ = probe.listing(cpu.source, 0x0000_0100, 4).unwrap();
            }
            let mut buf = [0_u8; 16];
            for &(space, _) in probe.address_spaces() {
                probe.peek(space, 0, &mut buf).unwrap();
            }
            // Side-effecting registers on the SH-2 logical bus:
            // SCU PPAF/PDD, VDP2 EXTEN/TVSTAT, CD CR4, SMPC, SCSP.
            for address in [
                0x25FE_0080_u64,
                0x25FE_008C,
                0x25F8_0002,
                0x25F8_0004,
                0x2589_0024,
                0x2010_0063,
                0x25B0_0400,
            ] {
                let mut reg = [0_u8; 4];
                probe
                    .peek(SATURN_SH2_MASTER_BUS, address, &mut reg)
                    .unwrap();
            }
        }

        let after = hash(&mut inspected);
        assert_eq!(after, before, "inspection mutated state at field {field}");
    }
}
