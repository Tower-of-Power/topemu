// SPDX-License-Identifier: MPL-2.0
//! Canonical MD debugger names. Display metadata only.
//!
//! 1. Names of vector addresses refer to slots, never the handler or a
//!    relocated SH vector table. Reserved 68000 slots have no architectural function.
//! 2. Register names describe the aperture, independent of bus ownership,
//!    read/write legality, mapper population or adapter enable. Undocumented
//!    mirrors are omitted. The SH cache-through alias retains its logical PC.
//! 3. Only decoded static addresses are candidates. No register values are
//!    inferred from a later stop or used to manufacture execution evidence.
//! 4. An SH-2 takes its reset entries from address 0 and every handler from
//!    `VBR + 4 * vector`. Reset clears VBR. Boot software usually moves it to
//!    SDRAM, so only the live value locates the table. [`sh2_roots`] reads the
//!    slots the board can raise: exceptions 4, 6, 9 and 10, NMI 11, the user
//!    break 12, and auto-vectors 67 to 71 for interrupt levels 6 to 14.
//! 5. `TRAPA` and on-chip peripherals select their vectors at run time and
//!    are not read. Odd interrupt levels are unknown U-0029. A slot is data
//!    that may be stale or not a table at all, so a root is a candidate: it
//!    must be even, mapped, outside every slot read so far and start with a
//!    legal opcode. Slots are compared by stored byte as well as by address,
//!    because a mirror names the same table. Slots the board never raises may
//!    hold code.
//!
//! References and confidence (official unless marked):
//! - Motorola `M68000` User's Manual, exception vector assignment table.
//! - MD bus: `crates/top-md/src/decode.rs:36-112` (consensus for aliases,
//!   single-source for debug ports and TMSS decode).
//! - Standard SSF: `crates/top-cart/src/mapper.rs:19-26`.
//! - CD: `crates/top-mcd/src/gate.rs:1069-1191`, `crates/top-mcd/src/cdc.rs:305-362`,
//!   `crates/top-mcd/src/cdd.rs:480-526`, `crates/top-mcd/src/graphics.rs:562-594`,
//!   `crates/top-core/src/mcd/pcm.rs:48-65`.
//! - 32X: `crates/top-core/src/x32/map.rs:20-40,132-182`,
//!   `crates/top-core/src/x32/video.rs:569-578`. `SH7604` peripheral map:
//!   `crates/top-sh7604/src/peripherals.rs:1050-1114`,
//!   `crates/top-sh7604/src/dma.rs:196-230`.
//! - SH-2 vectors: `crates/top-sh7604/src/lib.rs:54-73`. Reset VBR:
//!   `crates/top-core/src/x32/pair.rs:567`. Fetch: `crates/top-sh7604/src/master.rs:4311`.

use crate::{
    flow::{AccessRole, EffectiveAddress, Width},
    listing::{self, Cpu},
};
use alloc::{format, string::String, vec::Vec};
use top_core::sh2_decode::{Instruction, decode};
use top_host_api::evidence::StoreId;

/// Debugger namespace for named ports without a backing memory plane.
pub const PORTS: StoreId = StoreId(64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Board {
    pub cd: bool,
    pub mars: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Processor {
    Main,
    Sound,
    Sub,
    Master,
    Slave,
    Svp,
}

impl Board {
    /// Resolve a decoded bus access. A word strobes both lanes, and so
    /// does each half of a long, but only the low lane selects the PSG or
    /// PCM chip. Keep the operand address unchanged for display and user
    /// symbol lookup.
    #[must_use]
    pub fn access_name(self, cpu: Processor, address: u32, width: Option<Width>) -> Option<String> {
        let low_port = matches!(
            (cpu, address),
            (Processor::Main, 0xc0_0010..=0xc0_0017) | (Processor::Sub, 0xff_0000..=0xff_3fff)
        );
        let lane = if low_port && matches!(width, Some(Width::Word | Width::Long)) {
            address | 1
        } else {
            address
        };
        self.name(cpu, lane)
    }

    #[must_use]
    pub fn name(self, cpu: Processor, address: u32) -> Option<String> {
        match cpu {
            Processor::Main => match address {
                0..=0xff => vector(address, "MAIN"),
                0xa1_2000..=0xa1_202f if self.cd => gate(address & 0xff, false),
                0xa1_30ec..=0xa1_30ef if self.mars => Some("MARS_ID".into()),
                0xa1_5100..=0xa1_5139 if self.mars => system(address & 0xff, false),
                0xa1_5180..=0xa1_518b if self.mars => video(address & 15),
                0xa1_5200..=0xa1_53ff if self.mars => Some(cram(address)),
                0xa1_30f1 => Some("SRAM_CONTROL".into()),
                0xa1_30f3..=0xa1_30ff if address & 1 != 0 => {
                    Some(format!("SSF2_BANK_{}", (address & 15) / 2))
                }
                _ => main_port(address).map(String::from),
            },
            Processor::Sound => sound(address).map(String::from),
            Processor::Sub if self.cd => match address {
                0..=0xff => vector(address, "SUB"),
                0xff_8000..=0xff_8067 => gate(address & 0xff, true),
                0xff_0000..=0xff_3fff => pcm(address & 0x3fff),
                _ => None,
            },
            Processor::Master | Processor::Slave if self.mars => sh(address),
            _ => None,
        }
    }
}

fn vector(address: u32, prefix: &str) -> Option<String> {
    if address & 3 != 0 {
        return None;
    }
    let slot = address / 4;
    let suffix = match slot {
        0 => "INITIAL_SSP",
        1 => "RESET_PC",
        2 => "BUS_ERROR",
        3 => "ADDRESS_ERROR",
        4 => "ILLEGAL_INSTRUCTION",
        5 => "DIVIDE_BY_ZERO",
        6 => "CHK",
        7 => "TRAPV",
        8 => "PRIVILEGE_VIOLATION",
        9 => "TRACE",
        10 => "LINE_A",
        11 => "LINE_F",
        15 => "UNINITIALIZED_INTERRUPT",
        24 => "SPURIOUS_INTERRUPT",
        25..=31 => return Some(format!("{prefix}_VECTOR_IRQ{}", slot - 24)),
        32..=47 => return Some(format!("{prefix}_VECTOR_TRAP{}", slot - 32)),
        _ => return None,
    };
    Some(format!("{prefix}_VECTOR_{suffix}"))
}

fn sound(address: u32) -> Option<&'static str> {
    Some(match address {
        0x4000 => "YM2612_ADDRESS_0",
        0x4001 => "YM2612_DATA_0",
        0x4002 => "YM2612_ADDRESS_1",
        0x4003 => "YM2612_DATA_1",
        0x6000 => "Z80_BANK",
        0x7f00..=0x7f1f => return vdp(address & 31),
        _ => return None,
    })
}

fn vdp(port: u32) -> Option<&'static str> {
    Some(match port {
        0..=3 => "VDP_DATA",
        4..=7 => "VDP_CONTROL_STATUS",
        8..=15 => "VDP_HV_COUNTER",
        0x11 | 0x13 | 0x15 | 0x17 => "PSG",
        0x18..=0x1f => "VDP_DEBUG",
        _ => return None,
    })
}

fn main_port(address: u32) -> Option<&'static str> {
    const IO: [&str; 16] = [
        "IO_VERSION",
        "IO_DATA_1",
        "IO_DATA_2",
        "IO_DATA_EXT",
        "IO_CONTROL_1",
        "IO_CONTROL_2",
        "IO_CONTROL_EXT",
        "IO_TX_1",
        "IO_RX_1",
        "IO_SERIAL_1",
        "IO_TX_2",
        "IO_RX_2",
        "IO_SERIAL_2",
        "IO_TX_EXT",
        "IO_RX_EXT",
        "IO_SERIAL_EXT",
    ];
    Some(match address {
        0xa0_4000..=0xa0_4003 | 0xa0_6000 => return sound(address & 0xffff),
        0xa1_0000..=0xa1_001f => IO[(address as usize & 31) / 2],
        0xa1_1100 => "Z80_BUSREQ",
        0xa1_1200 => "Z80_RESET",
        0xa1_4000 | 0xa1_4002 => "TMSS_SIGNATURE",
        0xa1_4101 => "TMSS_BOOT",
        0xc0_0000..=0xc0_001f => return vdp(address & 31),
        _ => return None,
    })
}

fn gate(port: u32, sub: bool) -> Option<String> {
    let name = match port & !1 {
        0 if sub => "LED_RESET",
        0 => "SUB_CONTROL",
        2 => "MEMORY_MODE",
        4 => "CDC_MODE",
        6 if sub => "CDC_DATA",
        6 => "H_VECTOR",
        8 => "CDC_HOST",
        10 if sub => "CDC_DMA_ADDRESS",
        12 => "STOPWATCH",
        14 => "COMM_FLAGS",
        0x10..=0x1e => return Some(format!("MCD_COMM_COMMAND_{}", (port & 15) / 2)),
        0x20..=0x2e => return Some(format!("MCD_COMM_STATUS_{}", (port & 15) / 2)),
        _ if !sub => return None,
        0x30 => "TIMER",
        0x32 => "IRQ_MASK",
        0x34 => "CDDA_FADER",
        0x36 => "CDD_CONTROL",
        0x38..=0x40 => return Some(format!("MCD_CDD_STATUS_{}", port - 0x38)),
        0x42..=0x4a => return Some(format!("MCD_CDD_COMMAND_{}", port - 0x42)),
        0x4c => "FONT_COLORS",
        0x4e => "FONT_PATTERN",
        0x50..=0x56 => "FONT_DATA",
        0x58 => "STAMP_SIZE",
        0x5a => "STAMP_MAP_BASE",
        0x5c => "IMAGE_CELLS",
        0x5e => "IMAGE_BASE",
        0x60 => "IMAGE_OFFSET",
        0x62 => "IMAGE_WIDTH",
        0x64 => "IMAGE_HEIGHT",
        0x66 => "TRACE_VECTOR",
        _ => return None,
    };
    Some(format!("MCD_{name}"))
}

fn pcm(port: u32) -> Option<String> {
    const PCM: [&str; 9] = [
        "ENV",
        "PAN",
        "FDL",
        "FDH",
        "LSL",
        "LSH",
        "START",
        "CONTROL",
        "CHANNEL_OFF",
    ];
    // RF5C164 uses the low byte of each word on the Sub CPU bus.
    if port & 1 == 0 {
        return None;
    }
    match port {
        0..=0x11 => Some(format!("PCM_{}", PCM[port as usize / 2])),
        0x20..=0x3f => Some(format!("PCM_CURRENT_{}", (port - 32) / 4)),
        0x2000..=0x3fff => Some("PCM_WAVE_RAM".into()),
        _ => None,
    }
}

fn system(port: u32, sh: bool) -> Option<String> {
    let name = match port & !1 {
        0 if sh => "IRQ_MASK",
        0 => "ADAPTER_CONTROL",
        2 if sh => "STANDBY",
        2 => "COMMAND_INTERRUPT",
        4 if sh => "H_COUNT",
        4 => "ROM_BANK",
        6 => "DREQ_CONTROL",
        8 => "DREQ_SOURCE_H",
        10 => "DREQ_SOURCE_L",
        12 => "DREQ_DEST_H",
        14 => "DREQ_DEST_L",
        0x10 => "DREQ_LENGTH",
        0x12 => "DREQ_FIFO",
        0x14 if sh => "CLEAR_VRES",
        0x16 if sh => "CLEAR_VINT",
        0x18 if sh => "CLEAR_HINT",
        0x1a if sh => "CLEAR_CMD",
        0x1a => "TV",
        0x1c if sh => "CLEAR_PWM",
        0x20..=0x2e => return Some(format!("MARS_COMM_{}", (port & 15) / 2)),
        0x30 => "PWM_CONTROL",
        0x32 => "PWM_CYCLE",
        0x34 => "PWM_LEFT",
        0x36 => "PWM_RIGHT",
        0x38 => "PWM_MONO",
        _ => return None,
    };
    Some(format!("MARS_{name}"))
}

fn video(port: u32) -> Option<String> {
    [
        "MODE",
        "SHIFT",
        "FILL_LENGTH",
        "FILL_START",
        "FILL_DATA",
        "FRAMEBUFFER",
    ]
    .get(port as usize / 2)
    .map(|name| format!("MARS_VDP_{name}"))
}

fn cram(address: u32) -> String {
    format!("MARS_CRAM_{}", (address & 0x1ff) / 2)
}

fn sh(address: u32) -> Option<String> {
    match address & !0x2000_0000 {
        0 => return Some("SH_POWER_PC".into()),
        4 => return Some("SH_POWER_SP".into()),
        8 => return Some("SH_RESET_PC".into()),
        12 => return Some("SH_RESET_SP".into()),
        0x4000..=0x4039 => return system(address & 0xff, true),
        0x4100..=0x410b => return video(address & 15),
        0x4200..=0x43ff => return Some(cram(address)),
        _ => {}
    }
    let name = match address {
        0xffff_fe00 => "SCI_SMR",
        0xffff_fe01 => "SCI_BRR",
        0xffff_fe02 => "SCI_SCR",
        0xffff_fe03 => "SCI_TDR",
        0xffff_fe04 => "SCI_SSR",
        0xffff_fe05 => "SCI_RDR",
        0xffff_fe10 => "FRT_TIER",
        0xffff_fe11 => "FRT_FTCSR",
        0xffff_fe12..=0xffff_fe13 => "FRT_FRC",
        0xffff_fe14..=0xffff_fe15 => "FRT_OCR",
        0xffff_fe16 => "FRT_TCR",
        0xffff_fe17 => "FRT_TOCR",
        0xffff_fe18..=0xffff_fe19 => "FRT_ICR",
        0xffff_fe60..=0xffff_fe61 => "INTC_IPRB",
        0xffff_fe62..=0xffff_fe63 => "INTC_VCRA",
        0xffff_fe64..=0xffff_fe65 => "INTC_VCRB",
        0xffff_fe66..=0xffff_fe67 => "INTC_VCRC",
        0xffff_fe68..=0xffff_fe69 => "INTC_VCRD",
        0xffff_fe71 => "DMAC_DRCR0",
        0xffff_fe72 => "DMAC_DRCR1",
        0xffff_fe92 => "CACHE_CCR",
        0xffff_fee0..=0xffff_fee1 => "INTC_ICR",
        0xffff_fee2..=0xffff_fee3 => "INTC_IPRA",
        0xffff_fee4..=0xffff_fee5 => "INTC_VCRWDT",
        0xffff_ff80 => "DMAC_SAR0",
        0xffff_ff84 => "DMAC_DAR0",
        0xffff_ff88 => "DMAC_TCR0",
        0xffff_ff8c => "DMAC_CHCR0",
        0xffff_ff90 => "DMAC_SAR1",
        0xffff_ff94 => "DMAC_DAR1",
        0xffff_ff98 => "DMAC_TCR1",
        0xffff_ff9c => "DMAC_CHCR1",
        0xffff_ffa0 => "DMAC_VCRDMA0",
        0xffff_ffa8 => "DMAC_VCRDMA1",
        0xffff_ffb0 => "DMAC_DMAOR",
        _ => return None,
    };
    Some(name.into())
}

/// Statically addressed operands of a complete instruction. The caller
/// handles SH literals separately with the listing's delay-slot context.
/// Each address retains its bus width, or `None` for a non-access target.
#[must_use]
pub fn operands(cpu: Processor, pc: u32, bytes: &[u8]) -> Vec<(u32, Option<Width>)> {
    let decoder = match cpu {
        Processor::Main | Processor::Sub => Cpu::M68k,
        Processor::Sound => Cpu::Z80,
        _ => return Vec::new(),
    };
    let Ok(facts) = listing::decode_facts(decoder, pc, bytes) else {
        return Vec::new();
    };
    facts
        .operands
        .into_iter()
        .filter_map(|operand| {
            let address = match operand.ea {
                EffectiveAddress::Absolute { address, .. } => address,
                EffectiveAddress::Relative {
                    base, index: None, ..
                } => base,
                _ => return None,
            };
            let width = match operand.role {
                AccessRole::AddressAnchor | AccessRole::ControlTarget => None,
                _ => Some(operand.width),
            };
            Some((address, width))
        })
        .collect()
}

/// Vector number and name of each slot the 32X can raise.
const SH_VECTORS: [(u32, &str); 11] = [
    (4, "SH_VECTOR_ILLEGAL"),
    (6, "SH_VECTOR_ILLEGAL_SLOT"),
    (9, "SH_VECTOR_CPU_ADDRESS_ERROR"),
    (10, "SH_VECTOR_DMA_ADDRESS_ERROR"),
    (11, "SH_VECTOR_NMI"),
    (12, "SH_VECTOR_USER_BREAK"),
    (67, "SH_VECTOR_PWM"),
    (68, "SH_VECTOR_CMD"),
    (69, "SH_VECTOR_HINT"),
    (70, "SH_VECTOR_VINT"),
    (71, "SH_VECTOR_VRES"),
];

/// A handler that a vector slot points to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sh2Root {
    pub name: &'static str,
    /// Logical address of the slot.
    pub slot: u32,
    pub entry: u32,
}

/// Stored bytes from one mapped address up to the end of their window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mapped<'a> {
    pub store: StoreId,
    pub generation: u64,
    pub offset: u64,
    pub bytes: &'a [u8],
}

/// Whether an opcode at `entry` lies in the vector at `slot`, by address or
/// by stored byte. An SDRAM mirror has other addresses for the same bytes.
fn in_slot((entry, code): (u32, Mapped<'_>), (slot, vector): (u32, Option<Mapped<'_>>)) -> bool {
    let physical = |address: u32| address & !0x2000_0000;
    physical(entry).wrapping_sub(physical(slot)) < 4
        || vector.is_some_and(|vector| {
            (code.store, code.generation) == (vector.store, vector.generation)
                && code.offset < vector.offset + 4
                && vector.offset < code.offset + 2
        })
}

/// Reset and exception entries of one SH-2. `read` lends the bytes mapped at
/// an address. Slots are read in order, resets first: a slot that overlaps an
/// earlier entry is code, and an entry inside a slot already read is not a
/// handler.
#[must_use]
pub fn sh2_roots<'a>(vbr: u32, read: impl Fn(u32) -> Option<Mapped<'a>>) -> Vec<Sh2Root> {
    let slots: Vec<_> = [(0, "SH_POWER_PC"), (8, "SH_RESET_PC")]
        .into_iter()
        .chain(SH_VECTORS.map(|(vector, name)| (vbr.wrapping_add(4 * vector), name)))
        .map(|(slot, name)| (name, (slot, read(slot))))
        .collect();
    let mut roots = Vec::new();
    let mut entries = Vec::new();
    for (index, &(name, vector)) in slots.iter().enumerate() {
        let (slot, Some(Mapped { bytes, .. })) = vector else {
            continue;
        };
        let &[a, b, c, d, ..] = bytes else {
            continue;
        };
        if slot & 3 != 0 || entries.iter().any(|&entry| in_slot(entry, vector)) {
            continue;
        }
        let entry = u32::from_be_bytes([a, b, c, d]);
        let Some(code) = read(entry).filter(|_| entry & 1 == 0) else {
            continue;
        };
        let &[hi, lo, ..] = code.bytes else {
            continue;
        };
        let target = (entry, code);
        if slots[..=index].iter().any(|&(_, at)| in_slot(target, at)) {
            continue;
        }
        if !matches!(decode(u16::from_be_bytes([hi, lo])), Instruction::Illegal) {
            entries.push(target);
            roots.push(Sh2Root { name, slot, entry });
        }
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::{
        Board, Mapped,
        Processor::{Main, Master, Slave, Sound, Sub, Svp},
        Sh2Root, StoreId, Width, operands, sh2_roots,
    };

    #[test]
    fn sh2_roots_follow_vbr_and_reject_slots_that_are_not_vectors() {
        const BASE: u32 = 0x0600_0000;
        const MIRROR: u32 = BASE + 0x4_0000;
        fn read<'a>(boot: &'a [u8], ram: &'a [u8], address: u32) -> Option<Mapped<'a>> {
            let physical = address & !0x2000_0000;
            let (store, image, at) = match physical.checked_sub(BASE) {
                Some(at) => (StoreId(9), ram, at % 0x4_0000),
                None => (StoreId(14), boot, physical),
            };
            Some(Mapped {
                store,
                generation: 0,
                offset: u64::from(at),
                bytes: image.get(at as usize..)?,
            })
        }
        let mut boot = [0; 0x20];
        boot[3] = 8; // Power-on code starts in the manual reset slot.
        boot[8..12].copy_from_slice(&[0xaf, 0xfe, 0, 9]);
        let mut ram = [0; 0x200];
        for (vector, entry) in [
            (4, BASE + 0x180_u32),
            (6, BASE + 0x181),         // odd
            (9, 0x0500_0000),          // unmapped
            (10, BASE + 0x1a0),        // illegal opcode
            (11, BASE + 0x10),         // inside the table
            (12, 0x2600_0010),         // inside the table through the alias
            (67, MIRROR + 0x10),       // inside the table through a mirror
            (68, MIRROR + 0x180),      // mirrored entry
            (70, 0x2600_0000 + 0x180), // cache-through entry
        ] {
            ram[vector * 4..][..4].copy_from_slice(&entry.to_be_bytes());
        }
        ram[0x180..0x184].copy_from_slice(&[0, 0x2b, 0, 9]);
        let root = |name, slot, entry| Sh2Root { name, slot, entry };
        let power = root("SH_POWER_PC", 0, 8);
        let illegal = root("SH_VECTOR_ILLEGAL", BASE + 0x10, BASE + 0x180);
        let command = root("SH_VECTOR_CMD", BASE + 0x110, MIRROR + 0x180);
        let vint = root("SH_VECTOR_VINT", BASE + 0x118, 0x2600_0180);
        assert_eq!(
            sh2_roots(BASE, |at| read(&boot, &ram, at)),
            [power, illegal, command, vint]
        );
        // Before software installs a table, VBR still points at boot ROM.
        for vbr in [0, u32::MAX - 8] {
            assert_eq!(sh2_roots(vbr, |at| read(&boot, &ram, at)), [power]);
        }
        assert!(sh2_roots(0, |_| None).is_empty());

        // Code that starts in the V slot through a mirror leaves no vector.
        boot[..4].copy_from_slice(&(MIRROR + 0x118).to_be_bytes());
        let power = root("SH_POWER_PC", 0, MIRROR + 0x118);
        assert_eq!(
            sh2_roots(BASE, |at| read(&boot, &ram, at)),
            [power, illegal, command]
        );
    }

    #[test]
    fn board_and_processor_select_the_register_file() {
        for cd in [false, true] {
            for mars in [false, true] {
                let board = Board { cd, mars };
                for (pc, name) in [
                    (4, "MAIN_VECTOR_RESET_PC"),
                    (0x78, "MAIN_VECTOR_IRQ6"),
                    (0xa0_4003, "YM2612_DATA_1"),
                    (0xa1_0003, "IO_DATA_1"),
                    (0xa1_1100, "Z80_BUSREQ"),
                    (0xa1_1200, "Z80_RESET"),
                    (0xa1_30f1, "SRAM_CONTROL"),
                    (0xa1_30f3, "SSF2_BANK_1"),
                    (0xa1_30ff, "SSF2_BANK_7"),
                    (0xa1_4000, "TMSS_SIGNATURE"),
                    (0xc0_0004, "VDP_CONTROL_STATUS"),
                    (0xc0_0011, "PSG"),
                ] {
                    assert_eq!(board.name(Main, pc).as_deref(), Some(name));
                }
                for pc in [1, 0x30, 0xc0, 0xff, 0xff_8000, 0xff_8066, 0x4000] {
                    assert_eq!(board.name(Main, pc), None);
                }
                for (pc, name) in [
                    (0x4001, "YM2612_DATA_0"),
                    (0x6000, "Z80_BANK"),
                    (0x7f11, "PSG"),
                ] {
                    assert_eq!(board.name(Sound, pc).as_deref(), Some(name));
                }
                assert_eq!(board.name(Sound, 4), None);
                assert_eq!(
                    board.name(Main, 0xa1_2002).as_deref(),
                    cd.then_some("MCD_MEMORY_MODE")
                );
                assert_eq!(
                    board.name(Sub, 4).as_deref(),
                    cd.then_some("SUB_VECTOR_RESET_PC")
                );
                assert_eq!(
                    board.name(Sub, 0xff_8006).as_deref(),
                    cd.then_some("MCD_CDC_DATA")
                );
                assert_eq!(
                    board.name(Sub, 0xff_0001).as_deref(),
                    cd.then_some("PCM_ENV")
                );
                assert_eq!(board.name(Sub, 0xa1_2002), None);
                assert_eq!(
                    board.name(Main, 0xa1_30ec).as_deref(),
                    mars.then_some("MARS_ID")
                );
                assert_eq!(
                    board.name(Main, 0xa1_512e).as_deref(),
                    mars.then_some("MARS_COMM_7")
                );
                for cpu in [Master, Slave] {
                    for (pc, name) in [
                        (0x4000, "MARS_IRQ_MASK"),
                        (0x4032, "MARS_PWM_CYCLE"),
                        (0x410a, "MARS_VDP_FRAMEBUFFER"),
                        (0x43fe, "MARS_CRAM_255"),
                    ] {
                        for alias in [pc, pc | 0x2000_0000] {
                            assert_eq!(board.name(cpu, alias).as_deref(), mars.then_some(name));
                        }
                    }
                    for pc in [0xffff_fe00, 0xffff_fe12, 0xffff_fee0, 0xffff_ff90] {
                        assert_eq!(board.name(cpu, pc).is_some(), mars);
                    }
                    assert_eq!(board.name(cpu, 0xa1_5100), None);
                }
                assert_eq!(board.name(Svp, 4), None);
            }
        }
    }

    #[test]
    fn wide_accesses_reach_low_byte_ports_at_even_addresses() {
        let board = Board {
            cd: true,
            mars: false,
        };
        for (cpu, address, name) in [(Main, 0xc0_0010_u32, "PSG"), (Sub, 0xff_0000, "PCM_ENV")] {
            for (opcode, width, expected) in
                [(0x33, Width::Word, Some(name)), (0x13, Width::Byte, None)]
            {
                let mut bytes = [opcode, 0xfc, 0, 1, 0, 0, 0, 0]; // MOVE #1,(xxx).L
                bytes[4..].copy_from_slice(&address.to_be_bytes());
                let decoded = operands(cpu, 0x100, &bytes);
                assert_eq!(decoded, [(address, Some(width))]);
                let (at, access) = decoded[0];
                assert_eq!(board.access_name(cpu, at, access).as_deref(), expected);
            }
            let mut bytes = [0x23, 0xfc, 0, 0x80, 0, 0x80, 0, 0, 0, 0]; // MOVE.L #$00800080,(xxx).L
            bytes[6..].copy_from_slice(&address.to_be_bytes());
            let decoded = operands(cpu, 0x100, &bytes);
            assert_eq!(decoded, [(address, Some(Width::Long))]);
            assert_eq!(
                board
                    .access_name(cpu, address, Some(Width::Long))
                    .as_deref(),
                Some(name)
            );
            assert_eq!(board.name(cpu, address), None);
            assert_eq!(board.name(cpu, address + 1).as_deref(), Some(name));
        }
    }

    #[test]
    fn only_complete_address_operands_are_named() {
        let store = [0x33, 0xfc, 0, 1, 0, 0xc0, 0, 4];
        assert_eq!(
            operands(Main, 0x100, &store),
            [(0xc0_0004, Some(Width::Word))]
        );
        assert!(operands(Main, 0x100, &store[..7]).is_empty());
        assert_eq!(
            operands(Sound, 0, &[0x32, 1, 0x40]),
            [(0x4001, Some(Width::Byte))]
        );
        assert!(operands(Sound, 0, &[0x21, 1, 0x40]).is_empty());
    }
}
