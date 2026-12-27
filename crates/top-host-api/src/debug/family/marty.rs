// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Fujitsu FM Towns Marty family.
//!
//! Covers DBG1 (processor view, operating mode, hidden segment caches, debug
//! registers, side-effect-free linear-to-physical translation, segmented/linear/
//! physical breakpoints and memory/port watchpoints), DBG2 (descriptor
//! tables, interrupt vectors, saved task state and page tables), DBG3
//! (display controller, layers, palettes and sprites), DBG4 (sound) and
//! DBG5 (drives, timers, DMA and interrupts).
//!
//! All snapshot views and address translations are pure reads at the current
//! cut: they never advance time, modify the TLB, update page-table accessed or
//! dirty bits, clear interrupt/status latches, or touch guest RAM.

use alloc::vec::Vec;

use crate::{AddressSpace, DebugError, MdOpn2Debug, Probe, RuleId, SourceId};

/// Processor source identifier of the Intel 80386SX.
pub const MARTY_CPU: SourceId = SourceId(0);

/// 24-bit physical address bus (`0x00_0000..=0xFF_FFFF`, 16 MiB).
pub const MARTY_BUS: AddressSpace = AddressSpace(0);
/// Fitted main RAM (2 MiB or 4 MiB).
pub const MARTY_MAIN_RAM: AddressSpace = AddressSpace(1);
/// Video memory (512 KiB).
pub const MARTY_VRAM: AddressSpace = AddressSpace(2);
/// Sprite RAM (128 KiB).
pub const MARTY_SPRITE_RAM: AddressSpace = AddressSpace(3);
/// Battery-backed settings RAM (8 KiB).
pub const MARTY_SETTINGS_RAM: AddressSpace = AddressSpace(4);
/// Battery-backed backup RAM (24 KiB).
pub const MARTY_BACKUP_RAM: AddressSpace = AddressSpace(5);
/// All 64 KiB of PCM wave RAM in byte order, even during playback.
/// Use [`MARTY_BUS`] at `F80000h` for the CPU's banked 4 KiB window.
pub const MARTY_WAVE_RAM: AddressSpace = AddressSpace(6);
/// Side-effect-free 16-bit I/O port space (`0x0000..=0xFFFF`).
pub const MARTY_PORTS: AddressSpace = AddressSpace(7);
/// 32-bit linear address space resolved without mutating the TLB or page tables.
pub const MARTY_LINEAR: AddressSpace = AddressSpace(8);

/// 24-bit physical address mask of the 80386SX bus.
pub const MARTY_PHYSICAL_MASK: u32 = 0x00FF_FFFF;
/// Bytes in the 24-bit physical address space.
pub const MARTY_BUS_BYTES: u64 = 0x0100_0000;
/// Number of 16-bit I/O ports (`0x0000..=0xFFFF`).
pub const MARTY_PORT_COUNT: u64 = 0x1_0000;

/// Compute a 32-bit linear address from a segment base and offset.
#[must_use]
pub const fn marty_linear_address(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// Mask a physical address to the 24-bit 80386SX bus.
#[must_use]
pub const fn marty_physical_mask(address: u32) -> u32 {
    address & MARTY_PHYSICAL_MASK
}

/// Operating mode of the 80386SX processor.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MartyCpuMode {
    /// Real address mode (`CR0.PE == 0`).
    #[default]
    Real,
    /// Protected mode (`CR0.PE == 1`, `EFLAGS.VM == 0`).
    Protected,
    /// Virtual 8086 mode (`CR0.PE == 1`, `EFLAGS.VM == 1`).
    Virtual8086,
}

impl MartyCpuMode {
    /// Short lowercase display name for debugger readouts.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Real => "real",
            Self::Protected => "protected",
            Self::Virtual8086 => "v8086",
        }
    }
}

/// Visible selector and hidden descriptor cache of one 80386SX segment register.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MartySegmentView {
    pub selector: u16,
    pub base: u32,
    pub limit: u32,
    pub access: u8,
    /// D/B bit: 32-bit default operand/address size for code, `ESP` for stack.
    pub big: bool,
}

impl MartySegmentView {
    /// Present bit (access bit 7).
    #[must_use]
    pub const fn present(self) -> bool {
        self.access & 0x80 != 0
    }

    /// Descriptor privilege level (access bits 6..=5).
    #[must_use]
    pub const fn dpl(self) -> u8 {
        (self.access >> 5) & 3
    }

    /// Non-system descriptor bit (access bit 4).
    #[must_use]
    pub const fn is_code_or_data(self) -> bool {
        self.access & 0x10 != 0
    }

    /// Code segment bit (access bit 3) for non-system descriptors.
    #[must_use]
    pub const fn is_code(self) -> bool {
        self.is_code_or_data() && (self.access & 0x08 != 0)
    }

    /// Conforming bit (code) or expand-down bit (data), access bit 2.
    #[must_use]
    pub const fn is_conforming_or_expand_down(self) -> bool {
        self.is_code_or_data() && (self.access & 0x04 != 0)
    }

    /// Readable (code) or writable (data) bit, access bit 1.
    #[must_use]
    pub const fn is_readable_or_writable(self) -> bool {
        self.is_code_or_data() && (self.access & 0x02 != 0)
    }

    /// Accessed bit (access bit 0) for non-system descriptors.
    #[must_use]
    pub const fn is_accessed(self) -> bool {
        self.is_code_or_data() && (self.access & 0x01 != 0)
    }

    /// Table indicator in the visible selector (bit 2: 0 = GDT, 1 = LDT).
    #[must_use]
    pub const fn selector_is_ldt(self) -> bool {
        self.selector & 0x04 != 0
    }

    /// Requested privilege level in the visible selector (bits 1..=0).
    #[must_use]
    pub const fn selector_rpl(self) -> u8 {
        (self.selector & 3) as u8
    }

    /// Linear address of `offset` relative to this segment's cached base.
    #[must_use]
    pub const fn linear(self, offset: u32) -> u32 {
        marty_linear_address(self.base, offset)
    }
}

/// Linear base and byte limit of `GDTR` or `IDTR`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MartyTableRegisterView {
    pub base: u32,
    pub limit: u16,
}

/// Hardware debug breakpoint condition encoded in `DR7` (`R/W0..R/W3`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MartyHwBreakpointKind {
    /// Instruction execution only (`00b`).
    #[default]
    Execute,
    /// Data write only (`01b`).
    Write,
    /// Reserved / never matches (`10b`).
    Reserved,
    /// Data read or write (`11b`).
    ReadWrite,
}

/// Decoded view of one hardware breakpoint slot (`DR0..DR3` + `DR7` fields).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MartyHwBreakpointView {
    pub slot: u8,
    pub address: u32,
    pub local_enable: bool,
    pub global_enable: bool,
    pub kind: MartyHwBreakpointKind,
    /// Match width in bytes: `1`, `2`, or `4`.
    pub length_bytes: u8,
}

impl MartyHwBreakpointView {
    /// Whether either the local (`L`) or global (`G`) enable bit is set.
    #[must_use]
    pub const fn enabled(self) -> bool {
        self.local_enable || self.global_enable
    }
}

/// Hardware debug registers (`DR0..DR3`, `DR6`, `DR7`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MartyDebugRegsView {
    pub dr: [u32; 4],
    pub dr6: u32,
    pub dr7: u32,
}

impl MartyDebugRegsView {
    /// Decode one hardware breakpoint slot (`0..4`).
    #[must_use]
    pub const fn breakpoint(self, slot: usize) -> Option<MartyHwBreakpointView> {
        if slot >= 4 {
            return None;
        }
        let enable_bits = (self.dr7 >> (2 * slot)) & 3;
        let control = (self.dr7 >> (16 + 4 * slot)) & 0x0F;
        let kind = match control & 3 {
            0 => MartyHwBreakpointKind::Execute,
            1 => MartyHwBreakpointKind::Write,
            2 => MartyHwBreakpointKind::Reserved,
            _ => MartyHwBreakpointKind::ReadWrite,
        };
        let length_bytes = match (control >> 2) & 3 {
            1 => 2,
            0 | 2 => 1, // 2 is reserved on 386; treated as 1 byte (U-4736).
            _ => 4,
        };
        let slot_index = match slot {
            0 => 0,
            1 => 1,
            2 => 2,
            3 => 3,
            _ => return None,
        };
        Some(MartyHwBreakpointView {
            slot: slot_index,
            address: self.dr[slot],
            local_enable: enable_bits & 1 != 0,
            global_enable: enable_bits & 2 != 0,
            kind,
            length_bytes,
        })
    }

    /// Local exact data breakpoint enable (`DR7.LE`, bit 8).
    #[must_use]
    pub const fn local_exact(self) -> bool {
        self.dr7 & (1 << 8) != 0
    }

    /// Global exact data breakpoint enable (`DR7.GE`, bit 9).
    #[must_use]
    pub const fn global_exact(self) -> bool {
        self.dr7 & (1 << 9) != 0
    }

    /// General detect (`DR7.GD`, bit 13).
    #[must_use]
    pub const fn general_detect(self) -> bool {
        self.dr7 & (1 << 13) != 0
    }
}

/// Complete 80386SX processor snapshot at the current cut.
#[allow(clippy::struct_excessive_bools)] // Independent 80386SX status flags.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MartyCpuView {
    pub eax: u32,
    pub ecx: u32,
    pub edx: u32,
    pub ebx: u32,
    pub esp: u32,
    pub ebp: u32,
    pub esi: u32,
    pub edi: u32,
    pub eip: u32,
    pub eflags: u32,
    pub mode: MartyCpuMode,
    pub cpl: u8,
    pub iopl: u8,
    pub paging: bool,
    pub es: MartySegmentView,
    pub cs: MartySegmentView,
    pub ss: MartySegmentView,
    pub ds: MartySegmentView,
    pub fs: MartySegmentView,
    pub gs: MartySegmentView,
    pub ldtr: MartySegmentView,
    pub tr: MartySegmentView,
    pub gdtr: MartyTableRegisterView,
    pub idtr: MartyTableRegisterView,
    pub cr0: u32,
    pub cr2: u32,
    pub cr3: u32,
    pub debug: MartyDebugRegsView,
    pub tr6: u32,
    pub tr7: u32,
    /// Linear address of `CS:EIP` (`cs.base + eip`).
    pub linear_pc: u32,
    /// 24-bit physical address of `CS:EIP`, or `None` when paging is enabled
    /// and the page is not present.
    pub physical_pc: Option<u32>,
    pub halted: bool,
    pub shutdown: bool,
    pub nmi_pending: bool,
    pub in_nmi: bool,
    /// True when the cut sits inside an open (partially executed) instruction.
    pub open_step: bool,
    /// Pending `DR6` bits of a debug trap queued for the next boundary.
    pub trap_pending: u32,
    /// Machine grid tick at this cut.
    pub tick: u64,
}

impl MartyCpuView {
    /// Visible `(CS, EIP)` program counter pair.
    #[must_use]
    pub const fn cs_eip(&self) -> (u16, u32) {
        (self.cs.selector, self.eip)
    }

    /// True when the code segment uses 32-bit default operand and address size.
    #[must_use]
    pub const fn code_is_32bit(&self) -> bool {
        self.cs.big
    }
}

/// Side-effect-free translation of one linear address at the current cut.
#[allow(clippy::struct_excessive_bools)] // Independent page-table attribute flags.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MartyTranslationView {
    pub linear: u32,
    /// 24-bit physical address on the SX bus, or `None` if unmapped.
    pub physical: Option<u32>,
    pub paging_enabled: bool,
    /// True when resolved from the processor's TLB without walking tables.
    pub from_tlb: bool,
    pub user_allowed: bool,
    pub writable: bool,
    pub dirty: bool,
}

/// Decoded fields of an eight-byte descriptor. Limits are scaled to bytes.
/// A wide gate uses a 32-bit offset. A wide TSS uses the 386 layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MartyDescriptorKind {
    Data {
        base: u32,
        limit: u32,
        big: bool,
        expand_down: bool,
        writable: bool,
    },
    Code {
        base: u32,
        limit: u32,
        big: bool,
        conforming: bool,
        readable: bool,
    },
    Ldt {
        base: u32,
        limit: u32,
    },
    Tss {
        base: u32,
        limit: u32,
        wide: bool,
        busy: bool,
    },
    CallGate {
        selector: u16,
        offset: u32,
        wide: bool,
        parameters: u8,
    },
    TaskGate {
        selector: u16,
    },
    InterruptGate {
        selector: u16,
        offset: u32,
        wide: bool,
    },
    TrapGate {
        selector: u16,
        offset: u32,
        wide: bool,
    },
    Reserved,
}

/// One GDT, LDT or IDT slot as stored, including invalid encodings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyDescriptorView {
    /// Linear address of the slot.
    pub linear: u32,
    pub raw: u64,
    pub kind: MartyDescriptorKind,
}

impl MartyDescriptorView {
    #[must_use]
    pub const fn access(self) -> u8 {
        self.raw.to_le_bytes()[5]
    }

    #[must_use]
    pub const fn present(self) -> bool {
        self.access() & 0x80 != 0
    }

    #[must_use]
    pub const fn dpl(self) -> u8 {
        (self.access() >> 5) & 3
    }
}

/// One vector at the current IDTR base, decoded according to the CPU mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MartyInterruptView {
    Real {
        linear: u32,
        cs: u16,
        ip: u16,
    },
    /// Also used in virtual 8086 mode.
    Protected(MartyDescriptorView),
}

/// Stack for a privilege change, stored in the TSS.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyTaskStack {
    pub ss: u16,
    pub esp: u32,
}

/// Fixed part of the TSS named by the cached task register. The saved
/// registers may differ from the live CPU. In a 286 TSS, words are
/// zero-extended and the fields found only in the 386 layout are absent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyTaskStateView {
    pub tr: MartySegmentView,
    pub backlink: u16,
    /// In order of privilege levels 0, 1, 2.
    pub stacks: [MartyTaskStack; 3],
    pub cr3: Option<u32>,
    pub eip: u32,
    pub eflags: u32,
    /// EAX, ECX, EDX, EBX, ESP, EBP, ESI, EDI.
    pub gpr: [u32; 8],
    pub es: u16,
    pub cs: u16,
    pub ss: u16,
    pub ds: u16,
    pub fs: Option<u16>,
    pub gs: Option<u16>,
    pub ldtr: u16,
    pub trap: Option<bool>,
    pub io_map_base: Option<u16>,
}

/// One physical page directory or page table entry. When P is clear, the
/// remaining bits are available to software and have no translation meaning.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyPageEntryView {
    /// 24-bit address of the entry itself.
    pub physical: u32,
    pub raw: u32,
}

impl MartyPageEntryView {
    #[must_use]
    pub const fn present(self) -> bool {
        self.raw & 1 != 0
    }

    #[must_use]
    pub const fn writable(self) -> bool {
        self.raw & 2 != 0
    }

    #[must_use]
    pub const fn user(self) -> bool {
        self.raw & 4 != 0
    }

    #[must_use]
    pub const fn accessed(self) -> bool {
        self.raw & 0x20 != 0
    }

    /// Bit 6 has this meaning only on the leaf page table entry.
    #[must_use]
    pub const fn dirty(self) -> bool {
        self.raw & 0x40 != 0
    }
}

/// A fresh walk of both levels in memory, independent of cached translations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyPageWalkView {
    pub linear: u32,
    pub directory: MartyPageEntryView,
    /// Absent only when the directory entry has P clear.
    pub table: Option<MartyPageEntryView>,
    /// Final 24-bit bus address if both entries have P set.
    pub physical: Option<u32>,
    /// Effective permissions for privilege level 3.
    pub user_readable: bool,
    pub user_writable: bool,
}

/// Timing latched for the running field, including after a display stop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyFieldTiming {
    pub clocks_per_line: u32,
    /// Two-bit dot clock selector from CR1.
    pub dot_clock: u8,
    /// The programmed field length has an odd number of half lines.
    pub odd: bool,
}

/// Controller counters, independent of the fixed television field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyPosition {
    pub half_line: u32,
    pub clock: u32,
}

/// Window after clipping to the line and horizontal sync. Ends are exclusive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyWindow {
    /// Dot clocks.
    pub left: u32,
    pub right: u32,
    /// Half lines.
    pub top: u32,
    pub bottom: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MartyPixelFormat {
    Indexed4,
    Indexed8,
    /// Transparency bit followed by green, red and blue, five bits each.
    Direct16,
}

/// One layer's fetch configuration. In two-layer mode each layer reads its
/// own page in four-byte units. A single layer interleaves both in eight-byte units.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyLayerView {
    /// Output format before the layer enable mask. None for an unused layer.
    pub format: Option<MartyPixelFormat>,
    /// Format selected and enabled at `FDA0h`, independent of CRTC blanking.
    pub enabled: bool,
    pub window: Option<MartyWindow>,
    /// Latched start in address units and first fetch in dot clocks.
    pub start_address: u16,
    pub fetch_clock: u16,
    /// Field and line increments in address units.
    pub field_offset: u16,
    pub line_offset: u16,
    /// Horizontal and vertical factors, both in 1..=16.
    pub zoom: [u8; 2],
    /// False wraps a row within its block of 256 address units.
    pub carry: bool,
    /// FM-R selection for page 0, sprite display selection for page 1.
    pub second_half: bool,
}

/// Controller, output and sprite registers at a single machine cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyVideoView {
    /// Last board tick, one before the exclusive cut except at power-on.
    pub board_tick: u64,
    pub field: u64,
    /// Television clocks since the start of this field.
    pub field_clock: u32,
    /// `FDA0h` read value (bit 0 vertical sync, bit 1 outside horizontal sync).
    pub sync_status: u8,
    pub crtc_index: u8,
    /// Written words, including FR at `1Eh`.
    pub crtc: [u16; 32],
    /// Live high byte of FR, regardless of the current selector.
    pub fr_status: u8,
    pub started: bool,
    pub interlaced: bool,
    pub timing: Option<MartyFieldTiming>,
    /// Absent before the first start or during the lead-in of a high-rate mode.
    pub position: Option<MartyPosition>,
    pub output_index: u8,
    pub output: [u8; 4],
    /// Byte written to `FDA0h`, even when guest readback is off.
    pub layer_enable: u8,
    /// None in one-layer mode, where layer 0 is opaque.
    pub front_layer: Option<u8>,
    pub layers: [MartyLayerView; 2],
    /// Four FM-R display bits for indexed layer 0.
    pub plane_mask: u8,
    pub mask_index: u8,
    /// All four bytes in VRAM order.
    pub write_mask: [u8; 4],
    /// Port `044Ch`, including the digital palette flag without consuming it.
    pub status: u8,
    pub sprites: MartySpriteEngineView,
}

/// Analogue colours as `00RRGGBB`, with narrow components expanded as on
/// display. The FM-R digital entries retain their four-bit values.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MartyPalettesView {
    /// Output register 1 bits 5–4. Selectors 0 and 2 address layers 0
    /// and 1 respectively. Both odd selectors address the full palette.
    pub selector: u8,
    pub index: u8,
    pub layers: [[u32; 16]; 2],
    pub whole: [u32; 256],
    pub digital: [u8; 8],
    pub digital_written: bool,
}

/// Sprite control and work in progress. Disabling the engine does not
/// cancel the current transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartySpriteEngineView {
    pub index: u8,
    /// Port read values. Register 6 returns the display half in bit 4.
    pub registers: [u8; 8],
    /// Second half of page 1 selected for drawing, or last drawn.
    pub work_half: bool,
    pub transfer: Option<MartySpriteTransferView>,
}

impl MartySpriteEngineView {
    /// First sprite programmed for the next transfer.
    #[must_use]
    pub const fn first(self) -> u16 {
        u16::from_le_bytes([self.registers[0], self.registers[1] & 3])
    }

    #[must_use]
    pub const fn enabled(self) -> bool {
        self.registers[1] & 0x80 != 0
    }

    /// X and Y offsets, each modulo 512.
    #[must_use]
    pub const fn offsets(self) -> [u16; 2] {
        let r = self.registers;
        [
            u16::from_le_bytes([r[2], r[3] & 1]),
            u16::from_le_bytes([r[4], r[5] & 1]),
        ]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartySpriteTransferView {
    pub first: u16,
    /// Work completed and contention still pending, in grid ticks.
    pub elapsed: u64,
    pub held: u64,
    /// Latched sprite, absent during the clear and between entries.
    pub entry: Option<MartySpriteView>,
}

/// Effective nine-bit coordinates after offsets, and both control words.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartySpriteView {
    pub index: u16,
    pub x: u16,
    pub y: u16,
    pub attributes: u16,
    pub colour: u16,
}

impl MartySpriteView {
    /// Programmed pattern number in 128-byte units, before direct-colour alignment.
    #[must_use]
    pub const fn pattern(self) -> u16 {
        self.attributes & 0x03ff
    }

    /// Colour table number in 32-byte units, or None for direct colour.
    #[must_use]
    pub const fn colour_table(self) -> Option<u16> {
        if self.colour & 0x8000 != 0 {
            Some(self.colour & 0x0fff)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn hidden(self) -> bool {
        self.colour & 0x2000 != 0
    }

    #[must_use]
    pub const fn semi_transparent(self) -> bool {
        self.colour & 0x4000 != 0
    }

    #[must_use]
    pub const fn uses_offsets(self) -> bool {
        self.attributes & 0x8000 != 0
    }

    /// In application order, exchange axes, mirror X and mirror Y.
    #[must_use]
    pub const fn transform(self) -> [bool; 3] {
        let a = self.attributes;
        [a & 0x4000 != 0, a & 0x2000 != 0, a & 0x1000 != 0]
    }

    /// Width and height after scaling, before clipping.
    #[must_use]
    pub const fn size(self) -> [u8; 2] {
        [
            16 >> (self.attributes >> 10 & 1),
            16 >> (self.attributes >> 11 & 1),
        ]
    }
}

/// Sound chips and mixer at one cut. The FM and PCM channels continue
/// running with the mixer gates closed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartySoundView {
    /// Last board tick, one before the exclusive cut except at power-on.
    pub board_tick: u64,
    /// YM3438 channels, operators, timers and DAC in chip units.
    pub fm: MdOpn2Debug,
    /// Last sampled register address, including bank in bit 8.
    pub fm_address: u16,
    /// Register `22h`, LFO enable and rate.
    pub fm_lfo: u8,
    /// Live readback at `04D8h`, including diagnostic mode.
    pub fm_status: u8,
    /// Retained readback at `04DAh`, `04DCh` and `04DEh`, zero after expiry.
    pub fm_latched_status: u8,
    pub pcm: MartyPcmView,
    /// IRQ 13 sources at `04E9h`. Bit 0 is FM and bit 3 is PCM.
    pub irq_cause: u8,
    /// Port `04D5h`. Bit 0 passes PCM and bit 1 passes FM.
    pub source_gates: u8,
    /// Port `04ECh`. Bit 6 opens the final output.
    pub output_control: u8,
    /// Oldest unread converter byte at `04E7h`, absent when the queue is empty.
    pub converter_sample: Option<u8>,
    /// Line input (unconnected), then CD left, CD right, microphone and modem.
    pub volumes: [MartyVolumeView; 2],
}

/// PCM register file, including the independent selectors at `04F7h`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyPcmView {
    pub running: bool,
    /// Destination of writes to `04F0h` through `04F6h`.
    pub selected_channel: u8,
    /// Bank 0 to 15. Its first byte in [`MARTY_WAVE_RAM`] is `wave_bank << 12`
    /// after widening to 16 bits.
    pub wave_bank: u8,
    /// Ports `04EAh` and `04EBh`, one bit per 8 KiB region.
    pub interrupt_mask: u8,
    pub interrupt_flags: u8,
    pub channels: [MartyPcmChannelView; 8],
}

/// One PCM voice. The cursor addresses [`MARTY_WAVE_RAM`] directly.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyPcmChannelView {
    /// Its bit in `04F8h` is clear, regardless of the global run bit.
    pub enabled: bool,
    pub envelope: u8,
    /// Left and right four-bit gains.
    pub pan: [u8; 2],
    /// Increment per sample, with 11 fractional bits.
    pub step: u16,
    pub loop_address: u16,
    /// High byte of the start address.
    pub start_page: u8,
    /// Live 16.11 fixed-point address, including the fractional position.
    pub cursor: u32,
    /// Byte at `cursor >> 11` before following any `FFh` loop marker.
    pub wave_byte: u8,
}

/// One MB87078 in channel order, including unselected channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyVolumeView {
    pub selected_channel: u8,
    /// Six-bit attenuation codes. 63 gives 0 dB and each step down costs 0.5 dB.
    pub codes: [u8; 4],
    /// Control bits 2 (enable), 3 (force 0 dB) and 4 (force −32 dB).
    pub switches: [u8; 4],
    /// Effective linear gains after the switches, with 32768 at unity.
    pub gains: [u16; 4],
}

/// Board I/O at one cut. All times are absolute grid ticks unless noted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MartyIoView {
    /// Last tick included in the cut, zero at power-on.
    pub board_tick: u64,
    pub cd: MartyCdView,
    /// Absent on the Car Marty. An empty console drive still has registers.
    pub floppy: Option<MartyFloppyView>,
    pub timers: MartyTimersView,
    pub dma: MartyDmaView,
    /// IRQ 0–7. Input 7 carries the slave. A request here drives CPU INTR.
    pub master: MartyPicView,
    /// IRQ 8–15. Inputs 1, 3 and 5 carry CD, vertical sync and sound.
    pub slave: MartyPicView,
    pub nmi_masked: bool,
}

/// CD controller, including the write side of the command and data ports.
/// Frame numbers are absolute (150 is 00:02:00).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MartyCdView {
    /// Port `04C0h`, including answer request and DMA end in bits 7 and 6.
    pub status: u8,
    /// Enables for answer and DMA end interrupts in bits 1 and 0.
    pub enables: u8,
    pub irq: bool,
    /// A command byte still waiting for parameters.
    pub pending_command: Option<u8>,
    /// Pending parameter window, oldest first, even before the command byte.
    pub parameters: Vec<u8>,
    /// Last accepted command and its parameter latches. Reset clears both.
    /// The table-of-contents command ignores the parameter latches.
    pub active_command: u8,
    pub active_parameters: [u8; 8],
    pub answer_at: Option<u64>,
    /// Unread bytes in FIFO order, including a partial first packet.
    pub answers: Vec<u8>,
    /// Last read, seek or table-of-contents command. A status query can
    /// replace the active command while this operation continues.
    pub drive_command: u8,
    /// Retained transfer cursor and inclusive end of the read.
    pub frame: u32,
    pub last_frame: u32,
    pub sector: Option<MartyCdSectorView>,
    /// Controller's read-ahead reference frame and its completion tick.
    /// The model updates this pair when a buffer slot is released.
    pub pickup: u32,
    pub pickup_at: u64,
    /// Origin for the next seek. During a seek this is already its target.
    pub place: u32,
    pub seek_arrival: Option<u64>,
    pub audio: Option<MartyCdAudioView>,
    /// Status and symbol at `04CCh` and `04CDh`.
    pub subcode: [u8; 2],
    pub next_event: Option<u64>,
}

/// Currently offered sector. Status bit 4 selects DMA, bit 5 the processor.
/// With both clear the sector is ready and the transfer has yet to start.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MartyCdSectorView {
    /// Offset from the start of the header, excluding sync.
    pub offset: u16,
    /// Only the bytes still available to the guest, in transfer order.
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyCdAudioView {
    /// Playback range, end exclusive.
    pub first: u32,
    pub end: u32,
    /// Current frame, or the target while the pickup is moving.
    pub frame: u32,
    pub loaded: bool,
    pub paused: bool,
    pub repeat: bool,
}

/// MB8877 registers and requests. The controller buffers one byte at a time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyFloppyView {
    pub command: u8,
    pub status: u8,
    /// Controller track register. A step can move the head without updating it.
    pub track: u8,
    pub sector: u8,
    /// Data latch, also the target of a seek.
    pub data: u8,
    /// Controller interrupt pin before the board enable.
    pub intrq: bool,
    /// IRQ 6 after the board enable.
    pub irq: bool,
    /// Data request to DMA channel 0.
    pub drq: bool,
    pub drive: MartyFloppyDriveView,
    pub next_event: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MartyFloppyMedium {
    Empty,
    DoubleDensity,
    HighDensity,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyFloppyDriveView {
    pub medium: MartyFloppyMedium,
    /// Write protection of the mounted disk.
    pub protected: bool,
    /// Last writes to `0208h`, `020Ch` and the exchange bit at `020Eh`.
    pub control: u8,
    pub select: u8,
    pub exchange: u8,
    pub selected: bool,
    /// Readback at `0208h`. Bit 1 is ready and bit 0 is disk changed.
    pub status: u8,
    /// Rotational speed while turning.
    pub rpm: Option<u16>,
    pub cylinder: u8,
    pub side: u8,
    /// Tick from which the head is engaged, or None while lifted.
    pub head_at: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyTimersView {
    /// Microseconds since power-on modulo 65536.
    pub free_run: u16,
    /// Channels 0 and 1 time IRQ 0, 2 drives the buzzer, 4 runs at four
    /// times the rate of 0–2, and 3 and 5 have no clock.
    pub channels: [MartyCounterView; 6],
    /// Port `0060h`. Timeouts in bits 1–0, enables in 3–2, buzzer in 4.
    pub control: u8,
    pub buzzer_switch: bool,
    /// Second interval timer at `0068h`. Disable, request and overrun
    /// in bits 7, 6 and 5 respectively.
    pub interval_status: u8,
    /// Next period in microseconds, with zero encoding 65536.
    pub period: u16,
    /// Start and end ticks of the current interval. None while disabled.
    pub interval: Option<(u64, u64)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyCounterView {
    /// Access, normalised mode and BCD in bits 5–0. Zero before programming.
    pub control: u8,
    /// Numeric counts, with programmed zero reloads expanded to 65536 or 10000.
    pub count: u32,
    pub reload: u32,
    pub active_reload: u32,
    pub output: bool,
    /// Unread count latch in register encoding.
    pub latch: Option<u16>,
    /// Pending low byte of a two-byte write.
    pub low_byte: Option<u8>,
    /// A two-byte read is halfway through.
    pub read_high: bool,
    pub next_byte: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyDmaView {
    pub word_bus: bool,
    /// Port `00A1h`, one-hot channel in bits 3–0, base bank in bit 4.
    pub selection: u8,
    pub control: u16,
    /// External requests in bits 7–4 and latched end flags in 3–0.
    pub status: u8,
    pub temporary: u16,
    pub software_requests: u8,
    pub mask: u8,
    /// Arbitration result before the board grants the bus.
    pub next_channel: Option<u8>,
    /// Next granted unit, assuming no intervening changes.
    pub next_unit: Option<u64>,
    /// Floppy on 0, CD on 3.
    pub channels: [MartyDmaChannelView; 4],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyDmaChannelView {
    pub mode: u8,
    /// Raw 24-bit registers and their common board extension at `00A7h`.
    pub base_address: u32,
    pub current_address: u32,
    pub high: u8,
    /// Current address after word alignment and console window translation.
    pub bus_address: u32,
    /// Raw counts. Zero means one unit remains before terminal count.
    pub base_count: u16,
    pub current_count: u16,
}

/// One 8259A. Input numbers are local to the controller (0–7).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyPicView {
    pub initialized: bool,
    pub vector_base: u8,
    pub levels: u8,
    pub irr: u8,
    pub imr: u8,
    pub isr: u8,
    pub lowest_priority: u8,
    /// Input currently driving INT, after masking and priority resolution.
    pub request: Option<u8>,
    /// Next poll response, including an empty poll.
    pub poll: Option<u8>,
    /// Line frozen between acknowledge cycles. A spurious cycle gives line 7.
    pub acknowledge: Option<u8>,
    pub spurious: bool,
}

/// Memory address form accepted by Marty debugger breakpoints and watchpoints.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MartyAddress {
    /// Segmented address resolved against the active mode / selector cache.
    ///
    /// When installed while in real or virtual 8086 mode, matches linear
    /// `(selector << 4) + offset`. In protected mode, matches `CS:offset`
    /// (or the named segment register if cached in `ES..GS`) when the selector
    /// matches at the boundary/access.
    Segmented { selector: u16, offset: u32 },
    /// 32-bit linear address (before paging).
    Linear(u32),
    /// 24-bit physical address on the 80386SX bus (masked with `0x00FF_FFFF`).
    Physical(u32),
}

/// Target of an installed Marty breakpoint or port watchpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MartyWatchTarget {
    Segmented { selector: u16, offset: u32 },
    Linear(u32),
    Physical(u32),
    Port(u16),
}

/// Access kind matched by a Marty breakpoint or watchpoint.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MartyBreakpointKind {
    #[default]
    Execute,
    Read,
    Write,
    ReadWrite,
}

impl MartyBreakpointKind {
    /// Whether this kind matches read accesses.
    #[must_use]
    pub const fn matches_read(self) -> bool {
        matches!(self, Self::Read | Self::ReadWrite)
    }

    /// Whether this kind matches write accesses.
    #[must_use]
    pub const fn matches_write(self) -> bool {
        matches!(self, Self::Write | Self::ReadWrite)
    }
}

/// Description of one installed Marty host breakpoint or port watchpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyBreakpointView {
    pub id: RuleId,
    pub target: MartyWatchTarget,
    pub kind: MartyBreakpointKind,
    /// Match length in bytes (`1`, `2`, or `4` for memory; `1` or `2` for ports).
    pub len: u8,
}

/// Details captured when a Marty host breakpoint or port watchpoint stops execution.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MartyStopEvent {
    pub id: RuleId,
    pub target: MartyWatchTarget,
    pub kind: MartyBreakpointKind,
    /// Machine grid tick of the boundary (execute) or bus access (watchpoint).
    pub at: u64,
    /// Physical address or port number of the matching event. For paged execute
    /// hits whose page is absent, falls back to the linear address; inspect
    /// [`Self::physical_address`] to distinguish mapped from unmapped.
    pub address: u32,
    /// Exact 24-bit physical address of the matching memory/execute event, or
    /// `None` for port watchpoints and unmapped paged execute hits.
    pub physical_address: Option<u32>,
    /// Bus payload for memory/port reads and writes, or `None` for execute.
    pub value: Option<u16>,
    /// True when the matching bus access was 16-bit.
    pub word: bool,
}

/// Debugger extension of the FM Towns Marty family.
pub trait MartyProbeExt: Probe {
    /// Full 80386SX processor snapshot including mode, hidden segment caches,
    /// descriptor table registers, control/debug/test registers and `CS:EIP`
    /// linear/physical addresses, read without side effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session cannot be inspected.
    fn marty_cpu(&self) -> Result<MartyCpuView, DebugError>;

    /// Side-effect-free translation of a 32-bit linear address through the
    /// live TLB and page tables (if `CR0.PG` is set).
    ///
    /// # Errors
    /// Returns `Unavailable` when the session cannot be inspected.
    fn marty_translate(&self, linear: u32) -> Result<MartyTranslationView, DebugError>;

    /// Inspect a GDT or LDT slot by selector, ignoring RPL. Global slot
    /// zero can be inspected even though the CPU cannot load it as a segment.
    ///
    /// # Errors
    /// `InvalidTarget` outside the limit, `Unavailable` for an unloaded LDT
    /// or an unmapped part of the entry.
    fn marty_descriptor(&self, selector: u16) -> Result<MartyDescriptorView, DebugError>;

    /// Inspect the real-mode vector or protected-mode IDT descriptor.
    ///
    /// # Errors
    /// `InvalidTarget` outside the limit, `Unavailable` for an unmapped entry.
    fn marty_interrupt(&self, vector: u8) -> Result<MartyInterruptView, DebugError>;

    /// Read the saved image of the current task through the cached TR.
    ///
    /// # Errors
    /// `Unavailable` for an unloaded TR or unmapped fields, `InvalidTarget`
    /// for a TSS too short to hold its fixed part.
    fn marty_task_state(&self) -> Result<MartyTaskStateView, DebugError>;

    /// Inspect page tables in memory even on a TLB hit. Compare with
    /// [`Self::marty_translate`] to see the translation the CPU would use.
    ///
    /// # Errors
    /// `Unavailable` when paging is disabled. A missing page is a valid result.
    fn marty_page_walk(&self, linear: u32) -> Result<MartyPageWalkView, DebugError>;

    /// Inspect live video state without changing the guest's port selections.
    ///
    /// # Errors
    /// `Unavailable` when the session cannot be inspected.
    fn marty_video(&self) -> Result<MartyVideoView, DebugError>;

    /// Read all palette banks without clearing the digital write flag.
    ///
    /// # Errors
    /// `Unavailable` when the session cannot be inspected.
    fn marty_palettes(&self) -> Result<MartyPalettesView, DebugError>;

    /// Decode an entry from sprite RAM using the current offsets. Compare
    /// with the running transfer in [`Self::marty_video`] to see a latched copy.
    ///
    /// # Errors
    /// `InvalidTarget` for indices outside 0..1024.
    fn marty_sprite(&self, index: u16) -> Result<MartySpriteView, DebugError>;

    /// Inspect sound without latching FM status, consuming converter data or
    /// clearing PCM interrupts. Use [`Probe::peek`] on [`MARTY_WAVE_RAM`] for
    /// arbitrary wave bytes at this cut.
    ///
    /// # Errors
    /// `Unavailable` when the session cannot be inspected.
    fn marty_sound(&self) -> Result<MartySoundView, DebugError>;

    /// Inspect both drives, timers, DMA and interrupts at one cut without
    /// consuming data, acknowledging requests or changing register selections.
    ///
    /// # Errors
    /// `Unavailable` when the session cannot be inspected.
    fn marty_io(&self) -> Result<MartyIoView, DebugError>;

    /// List all installed host breakpoints and port watchpoints.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session cannot be inspected.
    fn marty_breakpoints(&self) -> Result<Vec<MartyBreakpointView>, DebugError>;

    /// Install a host breakpoint or memory watchpoint on a segmented, linear,
    /// or physical address.
    ///
    /// # Errors
    /// Returns `InvalidTarget` if `len` is not `1`, `2`, or `4` (or `0` for
    /// execute breakpoints).
    fn marty_add_breakpoint(
        &mut self,
        address: MartyAddress,
        kind: MartyBreakpointKind,
        len: u8,
    ) -> Result<RuleId, DebugError>;

    /// Install a host watchpoint on a 16-bit I/O port.
    ///
    /// # Errors
    /// Returns `InvalidTarget` if `kind` is [`MartyBreakpointKind::Execute`].
    fn marty_add_port_watch(
        &mut self,
        port: u16,
        kind: MartyBreakpointKind,
    ) -> Result<RuleId, DebugError>;

    /// Remove one installed host breakpoint or port watchpoint by ID.
    ///
    /// # Errors
    /// Returns `UnknownRule` when no rule with `id` exists.
    fn marty_remove_breakpoint(&mut self, id: RuleId) -> Result<(), DebugError>;

    /// Remove all installed host breakpoints and port watchpoints.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session cannot be inspected.
    fn marty_clear_breakpoints(&mut self) -> Result<(), DebugError>;

    /// Last breakpoint or watchpoint hit captured on stop, if any.
    fn marty_last_hit(&self) -> Option<MartyStopEvent>;
}

/// Debugger commands of the FM Towns Marty family.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MartyCommand {
    /// Install a segmented, linear, or physical breakpoint or memory watchpoint.
    AddBreakpoint {
        address: MartyAddress,
        kind: MartyBreakpointKind,
        len: u8,
    },
    /// Install an I/O port watchpoint.
    AddPortWatch {
        port: u16,
        kind: MartyBreakpointKind,
    },
    /// Remove a breakpoint or watchpoint by ID.
    RemoveBreakpoint(RuleId),
    /// Remove all breakpoints and watchpoints.
    ClearBreakpoints,
}

impl MartyCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        false
    }

    /// Apply the command to a session that implements the Marty extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, probe: &mut dyn MartyProbeExt) -> Result<(), DebugError> {
        match self {
            Self::AddBreakpoint { address, kind, len } => {
                probe.marty_add_breakpoint(address, kind, len).map(|_| ())
            }
            Self::AddPortWatch { port, kind } => probe.marty_add_port_watch(port, kind).map(|_| ()),
            Self::RemoveBreakpoint(id) => probe.marty_remove_breakpoint(id),
            Self::ClearBreakpoints => probe.marty_clear_breakpoints(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marty_address_and_segment_helpers_match_386sx_rules() {
        assert_eq!(marty_linear_address(0xFFFF_0000, 0xFFF0), 0xFFFF_FFF0);
        assert_eq!(marty_linear_address(0xFFFF_FFF0, 0x0020), 0x0000_0010);
        assert_eq!(marty_physical_mask(0xFFFF_FFF0), 0x00FF_FFF0);
        assert_eq!(marty_physical_mask(0x0123_4567), 0x0023_4567);

        let code = MartySegmentView {
            selector: 0x001B,
            base: 0x0010_0000,
            limit: 0xFFFF,
            access: 0xFA, // P=1, DPL=3, S=1, code, conforming=0, readable=1, A=0
            big: true,
        };
        assert!(code.present());
        assert_eq!(code.dpl(), 3);
        assert!(code.is_code_or_data());
        assert!(code.is_code());
        assert!(!code.is_conforming_or_expand_down());
        assert!(code.is_readable_or_writable());
        assert!(!code.is_accessed());
        assert!(!code.selector_is_ldt());
        assert_eq!(code.selector_rpl(), 3);
        assert_eq!(code.linear(0x42), 0x0010_0042);

        let data = MartySegmentView {
            selector: 0x0015,
            base: 0x0020_0000,
            limit: 0x0FFF,
            access: 0x97, // P=1, DPL=0, S=1, data, expand-down=1, writable=1, A=1
            big: false,
        };
        assert!(data.present());
        assert_eq!(data.dpl(), 0);
        assert!(!data.is_code());
        assert!(data.is_conforming_or_expand_down());
        assert!(data.is_readable_or_writable());
        assert!(data.is_accessed());
        assert!(data.selector_is_ldt());
        assert_eq!(data.selector_rpl(), 1);
    }

    #[test]
    fn marty_debug_registers_decode_enable_kind_and_length() {
        let regs = MartyDebugRegsView {
            dr: [0x1000, 0x2000, 0x3000, 0x4000],
            dr6: 0x4005,
            // Slot 0: L0=1, R/W=00 (exec), LEN=00 (1B)
            // Slot 1: G1=1, R/W=01 (write), LEN=01 (2B)
            // Slot 2: L2=0,G2=0, R/W=10 (reserved), LEN=10 (1B)
            // Slot 3: L3=1,G3=1, R/W=11 (rw), LEN=11 (4B)
            // Plus LE=1 (bit 8), GE=1 (bit 9), GD=1 (bit 13)
            dr7: 0x0001 | 0x0008 | 0x00C0 | (1 << 8) | (1 << 9) | (1 << 13) | 0xFA50_0000,
        };
        let b0 = regs.breakpoint(0).unwrap();
        assert!(b0.enabled() && b0.local_enable && !b0.global_enable);
        assert_eq!(b0.address, 0x1000);
        assert_eq!(b0.kind, MartyHwBreakpointKind::Execute);
        assert_eq!(b0.length_bytes, 1);

        let b1 = regs.breakpoint(1).unwrap();
        assert!(b1.enabled() && !b1.local_enable && b1.global_enable);
        assert_eq!(b1.kind, MartyHwBreakpointKind::Write);
        assert_eq!(b1.length_bytes, 2);

        let b2 = regs.breakpoint(2).unwrap();
        assert!(!b2.enabled());
        assert_eq!(b2.kind, MartyHwBreakpointKind::Reserved);
        assert_eq!(b2.length_bytes, 1);

        let b3 = regs.breakpoint(3).unwrap();
        assert!(b3.enabled() && b3.local_enable && b3.global_enable);
        assert_eq!(b3.kind, MartyHwBreakpointKind::ReadWrite);
        assert_eq!(b3.length_bytes, 4);

        assert_eq!(regs.breakpoint(4), None);
        assert!(regs.local_exact());
        assert!(regs.global_exact());
        assert!(regs.general_detect());
    }

    #[test]
    fn marty_mode_and_command_helpers() {
        assert_eq!(MartyCpuMode::Real.label(), "real");
        assert_eq!(MartyCpuMode::Protected.label(), "protected");
        assert_eq!(MartyCpuMode::Virtual8086.label(), "v8086");

        assert!(MartyBreakpointKind::Read.matches_read());
        assert!(!MartyBreakpointKind::Read.matches_write());
        assert!(!MartyBreakpointKind::Write.matches_read());
        assert!(MartyBreakpointKind::Write.matches_write());
        assert!(MartyBreakpointKind::ReadWrite.matches_read());
        assert!(MartyBreakpointKind::ReadWrite.matches_write());
        assert!(!MartyBreakpointKind::Execute.matches_read());
        assert!(!MartyBreakpointKind::Execute.matches_write());

        assert!(!MartyCommand::ClearBreakpoints.requires_pause());
        assert!(!MartyCommand::RemoveBreakpoint(1).requires_pause());
        assert!(
            !MartyCommand::AddPortWatch {
                port: 0x04C0,
                kind: MartyBreakpointKind::Write
            }
            .requires_pause()
        );
        assert!(
            !MartyCommand::AddBreakpoint {
                address: MartyAddress::Physical(0x0010_0000),
                kind: MartyBreakpointKind::Execute,
                len: 1,
            }
            .requires_pause()
        );
    }
}
