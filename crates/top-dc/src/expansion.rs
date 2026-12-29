// SPDX-License-Identifier: MPL-2.0
//! # Sega Dreamcast G2 expansion connection point (`BRD-10`)
//!
//! **Used in:** Sega Dreamcast retail consoles (`HKT-3000`, `HKT-3020`,
//! `HKT-3030`; removable expansion bay on the G2 bus).
//!
//! ## Overview
//!
//! The Dreamcast exposes its external G2 bus through the removable expansion
//! bay. Retail attachments are:
//!
//! - empty bay ([`EmptyExpansion`], default — matches unpopulated open bus);
//! - 33.6 kbit/s (`HKT-7110`, Japan/PAL) or 56 kbit/s (`HKT-7100`, North
//!   America) Rockwell/Conexant dial-up modem ([`ModemSlot`]);
//! - 10/100 Mbit/s Broadband Adapter (`HIT-0400` / `HIT-0401`), a Realtek
//!   `RTL8139C` Ethernet controller behind Sega's `GAPS PCI` bridge
//!   ([`BroadbandAdapter`]);
//! - 10 Mbit/s Japanese LAN Adapter (`HIT-0300`, Fujitsu `MB86967`; represented
//!   in [`ExpansionKind::LanAdapter`], register model deferred).
//!
//! Leaving the board on its default methods (or passing [`EmptyExpansion`] to
//! the `*_with_expansion` helpers on [`crate::Board`]) preserves existing
//! open-bus and G2 time-out behaviour byte-for-byte with zero change to
//! `Board`'s state layout or `schemas/dc.lock`.
//!
//! ## Address and register map
//!
//! Physical addresses are decoded by [`crate::map::decode`]. All multi-byte
//! reads and writes are little-endian on the SH-4 bus. Official \[1] table
//! 2-1, consensus \[2]\[3]\[4]\[5].
//!
//! | Physical range | Window | Attachment |
//! |---|---|---|
//! | `0060_0000..=0060_07FF` | Modem / LAN adapter (`Target::Modem`) | [`ModemSlot`], `HIT-0300` |
//! | `0100_0000..=01FF_FFFF` | G2 external device space (`Target::Expansion`) | [`BroadbandAdapter`] |
//! | `1400_0000..=17FF_FFFF` | G2 external area 5 (`Target::Expansion`) | Expansion devices |
//!
//! ### Modem slot skeleton (`0060_0000..=0060_07FF`)
//!
//! | Offset from `0060_0000` | Width | Meaning |
//! |---|---|---|
//! | `000` | 8-bit | Board enable / ID latch (exact ID bits unverified, `U-5290`) |
//! | `004..=083` | 8-bit, stride 4 | 32-byte Rockwell/Conexant register window skeleton |
//! | other offsets in `000..=7FF` | 8-bit | Returns `0` until modem internals are specified |
//!
//! ### Broadband Adapter `GAPS PCI` bridge (`HIT-0400`)
//!
//! Consensus across `docs/research/dc/README.md` \[2], Linux `pci-dreamcast`
//! \[3], and NetBSD `g2bus` \[4] places the `GAPS` bridge registers at
//! `0100_1400` (not `0140_0000`; see quirk 4).
//!
//! | Physical address | Access | Register |
//! |---|---|---|
//! | `0100_1400..=0100_140F` | R | Bridge ID ASCII string `"GAPSPCI_BRIDGE_2"` |
//! | `0100_1410` | R | Bridge revision (`0x0000_0001`, placeholder pending silicon check) |
//! | `0100_1414` | R/W | Bridge DMA base / window register |
//! | `0100_1418` | R/W | Bridge enable (`0x5A14_A501` marks bridge initialized) |
//! | `0100_141C` | R/W | Bridge IRQ mask / routing register |
//! | `0100_1420` | R/W | Bridge DMA offset / control register |
//! | `0100_1428` | R/W | Bridge general control register |
//! | `0100_1600..=0100_16FF` | R/W | `RTL8139C` PCI configuration header (`10EC:8139`) |
//! | `0100_1700..=0100_17FF` | R/W | `RTL8139C` 256-byte register window (`IDR0..5` = MAC) |
//! | `0184_0000..=0184_7FFF` | R/W | 32 KiB `GAPS` packet DMA buffer |
//!
//! ## Behaviour and quirks
//!
//! 1. **Unpopulated slot.** When no device claims an address, [`G2Expansion::read`]
//!    returns `None` and [`G2Expansion::write`] returns `false`. The board then
//!    raises `G2_CPU_ACCESS_TIME_OUT` and returns all ones on reads, matching
//!    `crates/top-dc/src/board/access.rs` quirk 6 (`U-5283`).
//! 2. **External interrupts.** Modem asserts `SB_ISTEXT` bit 2
//!    (`external::MODEM`); expansion adapters (such as the Broadband Adapter)
//!    assert `SB_ISTEXT` bit 3 (`external::EXPANSION`). Official \[1] §8.5.2.
//! 3. **Modem access width and DSP.** The modem window is natively 8-bit on
//!    the G2 bus. DSP registers, AT command state machine, line echo, and
//!    board ID byte values are intentionally unmodelled skeletons rather than
//!    guesses (`U-5290`, `U-5286`).
//! 4. **GAPS base address.** `0100_1400` is the hardware address cited by
//!    \[2]\[3]\[4]. Although `0140_0000..=0140_1FFF` lies inside the broader
//!    `Target::Expansion` range, no alias is fabricated there without
//!    hardware evidence.
//! 5. **RTL8139C skeleton.** Only bridge identification, the `0x5A14_A501`
//!    enable handshake, basic PCI header fields (`10EC:8139`, class
//!    `0200_0010`), the 256-byte register store seeded with the station MAC at
//!    `0x00..0x06`, the 32 KiB DMA buffer, and IRQ line signalling are
//!    modelled. PHY auto-negotiation, EEPROM bit-bang timing, TX/RX ring DMA,
//!    and host Ethernet bridging are deferred to the `NET` ticket group.
//! 6. **Savestate encoding.** [`ExpansionKind`], [`ModemKind`], [`ModemState`],
//!    and [`BroadbandState`] derive `top_state::Pod`, which encodes multi-byte
//!    integers in **big-endian** wire order. `Board`'s own state and
//!    `schemas/dc.lock` are unchanged.
//!
//! ## Known unknowns
//!
//! - `U-5244`: G2 DMA step timing, suspend/abort edges, and transfer errors.
//! - `U-5283`: open-bus return values and unmapped area mirroring.
//! - `U-5286`: behaviour of unsupported access widths on G2 devices.
//! - `U-5290`: modem data-pump registers, ID byte, AT/line peer model, and
//!   regional 33.6k/56k differences; exact `GAPS PCI` revision and auxiliary
//!   control registers (`0100_1410..=0100_14FF`); `RTL8139C` PHY/ring/EEPROM
//!   behaviour; and `HIT-0300` (`MB86967`) register timing.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    2 September 1999, §§2.1 (table 2-1), 4.2, 8.5.2.
//! 2. `docs/research/dc/README.md` (lines 125–145, 224–230): system bus table
//!    and modem/BBA/LAN overview.
//! 3. Linux kernel `sh` architecture, `arch/sh/drivers/pci/pci-dreamcast.c`
//!    (`GAPSPCI_REGS` `0x01001400`, `GAPSPCI_BBA_CONFIG` `0x01001600`,
//!    `GAPSPCI_DMA_BASE` `0x01840000`, `"GAPSPCI_BRIDGE_2"`, `0x5a14a501`).
//! 4. NetBSD `dreamcast` port, `sys/arch/dreamcast/dev/g2/` (`gapspci` and
//!    `if_mbe_g2` notes).
//! 5. `dreamcast.wiki`, "Broadband Adapter" (`HIT-0400` / `HIT-0401`,
//!    `RTL8139C`) and "Dreamcast Modem" (`0x00600000..=0x006007FF`).
//! 6. `crates/top-dc/src/map.rs` (lines 45–55, 115–119) and
//!    `crates/top-dc/src/board/access.rs` (lines 210–213, 248, 287–289).

use alloc::vec;
use alloc::vec::Vec;
use top_state::Pod;

/// Start of the modem / LAN-adapter window on the G2 bus.
pub const MODEM_BASE: u32 = 0x0060_0000;
/// Inclusive end of the modem / LAN-adapter window on the G2 bus.
pub const MODEM_END: u32 = 0x0060_07FF;
/// Offset inside the modem window where the 32-register DSP window starts.
pub const MODEM_REGS_OFFSET: u32 = 0x004;
/// Stride in bytes between consecutive modem DSP registers.
pub const MODEM_REG_STRIDE: u32 = 4;
/// Number of byte-wide modem data-pump registers in the skeleton window.
pub const MODEM_REG_COUNT: usize = 32;

/// Start of the `GAPS PCI` bridge register block on the Broadband Adapter.
pub const GAPS_REGS_BASE: u32 = 0x0100_1400;
/// Inclusive end of the `GAPS PCI` bridge register block.
pub const GAPS_REGS_END: u32 = 0x0100_14FF;
/// 16-byte ASCII bridge identification string at `0x0100_1400..=0x0100_140F`.
pub const GAPS_BRIDGE_ID: [u8; 16] = *b"GAPSPCI_BRIDGE_2";
/// Placeholder bridge revision word read at `0x0100_1410`.
pub const GAPS_BRIDGE_REV: u32 = 0x0000_0001;
/// Magic handshake word written to `0x0100_1418` to enable the bridge.
pub const GAPS_ENABLE_MAGIC: u32 = 0x5A14_A501;

/// Offset of the `GAPS` bridge revision register from [`GAPS_REGS_BASE`].
pub const GAPS_OFF_REV: u32 = 0x10;
/// Offset of the `GAPS` DMA base register from [`GAPS_REGS_BASE`].
pub const GAPS_OFF_DMA_BASE: u32 = 0x14;
/// Offset of the `GAPS` enable handshake register from [`GAPS_REGS_BASE`].
pub const GAPS_OFF_ENABLE: u32 = 0x18;
/// Offset of the `GAPS` IRQ mask register from [`GAPS_REGS_BASE`].
pub const GAPS_OFF_IRQ_MASK: u32 = 0x1C;
/// Offset of the `GAPS` DMA offset register from [`GAPS_REGS_BASE`].
pub const GAPS_OFF_DMA_OFFSET: u32 = 0x20;
/// Offset of the `GAPS` control register from [`GAPS_REGS_BASE`].
pub const GAPS_OFF_CONTROL: u32 = 0x28;

/// Start of the `GAPS PCI` configuration header window for the `RTL8139C`.
pub const GAPS_PCI_CONFIG_BASE: u32 = 0x0100_1600;
/// Inclusive end of the `GAPS PCI` configuration header window.
pub const GAPS_PCI_CONFIG_END: u32 = 0x0100_16FF;
/// Start of the `RTL8139C` 256-byte register window.
pub const GAPS_RTL_REGS_BASE: u32 = 0x0100_1700;
/// Inclusive end of the `RTL8139C` 256-byte register window.
pub const GAPS_RTL_REGS_END: u32 = 0x0100_17FF;
/// Size of the `RTL8139C` register window in bytes.
pub const GAPS_RTL_REGS_LEN: usize = 256;
/// Start of the 32 KiB `GAPS` packet DMA buffer.
pub const GAPS_DMA_BASE: u32 = 0x0184_0000;
/// Size of the `GAPS` packet DMA buffer in bytes (32 KiB).
pub const GAPS_DMA_LEN: usize = 0x0000_8000;
/// Inclusive end of the 32 KiB `GAPS` packet DMA buffer.
pub const GAPS_DMA_END: u32 = GAPS_DMA_BASE + 0x0000_7FFF;

/// PCI vendor ID for Realtek Semiconductor Corp.
pub const RTL8139_VENDOR_ID: u16 = 0x10EC;
/// PCI device ID for `RTL8139C`.
pub const RTL8139_DEVICE_ID: u16 = 0x8139;
/// Combined PCI class (`0x020000` Ethernet controller) and revision (`0x10`).
pub const RTL8139_CLASS_REV: u32 = 0x0200_0010;
/// Deterministic locally-administered default MAC for the BBA skeleton.
pub const DEFAULT_BBA_MAC: [u8; 6] = [0x02, 0x00, 0xDC, 0x04, 0x00, 0x00];

/// Hardware attached to the Dreamcast's G2 expansion bay.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum ExpansionKind {
    /// No expansion device installed (default open-bus behaviour).
    #[default]
    Empty = 0,
    /// Dial-up modem (`HKT-7100` 56k / `HKT-7110` 33.6k).
    Modem = 1,
    /// Broadband Adapter (`HIT-0400` / `HIT-0401`, `GAPS PCI` + `RTL8139C`).
    BroadbandAdapter = 2,
    /// Japanese 10 Mbit LAN Adapter (`HIT-0300`, Fujitsu `MB86967`).
    LanAdapter = 3,
}

/// Deterministic G2 expansion attachment interface.
///
/// Addresses passed to `read`, `peek`, and `write` are 29-bit physical
/// addresses already decoded into `Target::Modem` or `Target::Expansion`.
/// `width` is the access size in bytes (`1`, `2`, or `4`).
pub trait G2Expansion {
    /// Identifies the attached expansion hardware.
    fn kind(&self) -> ExpansionKind;

    /// Handles a CPU read. Returning `None` signals no device answered, so
    /// the board raises `G2_CPU_ACCESS_TIME_OUT` and returns all ones.
    fn read(&mut self, physical: u32, width: u8) -> Option<u32>;

    /// Side-effect-free inspection matching [`G2Expansion::read`].
    fn peek(&self, physical: u32, width: u8) -> Option<u32>;

    /// Handles a CPU write. Returning `false` signals no device answered, so
    /// the board raises `G2_CPU_ACCESS_TIME_OUT`.
    fn write(&mut self, physical: u32, width: u8, value: u32) -> bool;

    /// Optional G2 DMA read (device to main memory). Returns `false` when
    /// unsupported so the board raises the DMA time-out error and fills `FF`.
    fn dma_read(&mut self, _device: u32, _dst: &mut [u8]) -> bool {
        false
    }

    /// Whether this device accepts a G2 DMA write of `len` bytes starting at
    /// `device`. Checked before source memory is read so declined transfers
    /// trigger no source-read side effects.
    fn accepts_dma_write(&self, _device: u32, _len: usize) -> bool {
        false
    }

    /// Optional G2 DMA write (main memory to device). Returns `false` when
    /// unsupported so the board raises the DMA time-out error.
    fn dma_write(&mut self, _device: u32, _src: &[u8]) -> bool {
        false
    }

    /// Level of the external modem interrupt line (`SB_ISTEXT` bit 2).
    fn modem_irq(&self) -> bool {
        false
    }

    /// Level of the external expansion interrupt line (`SB_ISTEXT` bit 3).
    fn expansion_irq(&self) -> bool {
        false
    }

    /// Advances attachment state by `clocks` deterministic bus clocks.
    fn step(&mut self, _clocks: u32) {}

    /// Resets transient attachment state on system reset.
    fn reset(&mut self) {}
}

/// Unpopulated expansion bay (default).
///
/// Rejects every access so [`crate::Board`] raises `G2_CPU_ACCESS_TIME_OUT`
/// and returns all ones, matching the baseline unattached board identically.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EmptyExpansion;

impl G2Expansion for EmptyExpansion {
    fn kind(&self) -> ExpansionKind {
        ExpansionKind::Empty
    }

    fn read(&mut self, _physical: u32, _width: u8) -> Option<u32> {
        None
    }

    fn peek(&self, _physical: u32, _width: u8) -> Option<u32> {
        None
    }

    fn write(&mut self, _physical: u32, _width: u8, _value: u32) -> bool {
        false
    }
}

/// Regional dial-up modem variant.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum ModemKind {
    /// 33.6 kbit/s modem (`HKT-7110`, Japan / PAL).
    Modem33k6 = 0,
    /// 56 kbit/s modem (`HKT-7100`, North America).
    #[default]
    Modem56k = 1,
}

/// Deterministic `Pod` state for [`ModemSlot`].
///
/// Multi-byte integers are encoded in big-endian wire order by `top_state::Pod`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct ModemState {
    /// 33.6k vs 56k variant.
    #[id(1)]
    pub kind: ModemKind,
    /// Board-level control/ID latch at `0x0060_0000`.
    #[id(2)]
    pub control: u8,
    /// Asserted `external::MODEM` interrupt line level.
    #[id(3)]
    pub irq_pending: bool,
    /// 32-byte Rockwell/Conexant register window skeleton (`U-5290`).
    #[id(4)]
    pub registers: [u8; MODEM_REG_COUNT],
}

impl ModemState {
    /// Creates a power-on modem state for the given variant.
    #[must_use]
    pub const fn new(kind: ModemKind) -> Self {
        Self {
            kind,
            control: 0,
            irq_pending: false,
            registers: [0; MODEM_REG_COUNT],
        }
    }

    /// Validates invariants on deserialized state.
    ///
    /// `ModemKind` discriminants and `bool` bytes are already validated by
    /// `Pod::get`. No further register bits are constrained while the modem
    /// DSP specification remains open (`U-5290`).
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        matches!(self.kind, ModemKind::Modem33k6 | ModemKind::Modem56k)
    }
}

/// Dial-up modem slot skeleton mapped at `0x0060_0000..=0x0060_07FF`.
///
/// Exposes the board-level latch at `0x0060_0000`, a 32-register byte window
/// at `0x0060_0004..=0x0060_0083` (stride 4), and the `external::MODEM` IRQ
/// line contract. DSP/AT command internals remain open (`U-5290`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ModemSlot {
    state: ModemState,
}

impl ModemSlot {
    /// Constructs a new modem slot for the requested regional variant.
    #[must_use]
    pub const fn new(kind: ModemKind) -> Self {
        Self {
            state: ModemState::new(kind),
        }
    }

    /// Constructs a modem slot from a validated [`ModemState`].
    #[must_use]
    pub const fn from_state(state: ModemState) -> Self {
        Self { state }
    }

    /// Borrows the current deterministic [`ModemState`].
    #[must_use]
    pub const fn state(&self) -> &ModemState {
        &self.state
    }

    /// Replaces internal state after validation; returns `false` if invalid.
    pub const fn load_state(&mut self, state: ModemState) -> bool {
        if !state.is_valid() {
            return false;
        }
        self.state = state;
        true
    }

    /// Drives the modem's `SB_ISTEXT` bit 2 (`external::MODEM`) line.
    pub const fn set_irq(&mut self, asserted: bool) {
        self.state.irq_pending = asserted;
    }

    const fn register_index(offset: u32) -> Option<usize> {
        if offset < MODEM_REGS_OFFSET {
            return None;
        }
        let rel = offset - MODEM_REGS_OFFSET;
        let idx = (rel / MODEM_REG_STRIDE) as usize;
        if idx < MODEM_REG_COUNT && rel % MODEM_REG_STRIDE == 0 {
            Some(idx)
        } else {
            None
        }
    }
}

impl G2Expansion for ModemSlot {
    fn kind(&self) -> ExpansionKind {
        ExpansionKind::Modem
    }

    fn read(&mut self, physical: u32, width: u8) -> Option<u32> {
        self.peek(physical, width)
    }

    fn peek(&self, physical: u32, width: u8) -> Option<u32> {
        if !(MODEM_BASE..=MODEM_END).contains(&physical) {
            return None;
        }
        let offset = physical - MODEM_BASE;
        let byte = if offset == 0 {
            self.state.control
        } else if let Some(idx) = Self::register_index(offset) {
            self.state.registers[idx]
        } else {
            0
        };
        let mask = width_mask(width);
        Some(u32::from(byte) & mask)
    }

    fn write(&mut self, physical: u32, _width: u8, value: u32) -> bool {
        if !(MODEM_BASE..=MODEM_END).contains(&physical) {
            return false;
        }
        let offset = physical - MODEM_BASE;
        let [byte, ..] = value.to_le_bytes();
        if offset == 0 {
            self.state.control = byte;
        } else if let Some(idx) = Self::register_index(offset) {
            self.state.registers[idx] = byte;
        }
        true
    }

    fn modem_irq(&self) -> bool {
        self.state.irq_pending
    }

    fn reset(&mut self) {
        self.state = ModemState::new(self.state.kind);
    }
}

/// Deterministic `Pod` scalar state for [`BroadbandAdapter`].
///
/// Multi-byte integers are encoded in big-endian wire order by `top_state::Pod`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BroadbandState {
    /// Set once [`GAPS_ENABLE_MAGIC`] is written to `0x0100_1418`.
    #[id(1)]
    pub initialized: bool,
    /// Asserted `external::EXPANSION` interrupt line level.
    #[id(2)]
    pub irq_pending: bool,
    /// `GAPS` bridge enable register (`0x0100_1418`).
    #[id(3)]
    pub bridge_enable: u32,
    /// `GAPS` DMA base register (`0x0100_1414`).
    #[id(4)]
    pub dma_base: u32,
    /// `GAPS` DMA offset register (`0x0100_1420`).
    #[id(5)]
    pub dma_offset: u32,
    /// `GAPS` IRQ mask register (`0x0100_141C`).
    #[id(6)]
    pub irq_mask: u32,
    /// `GAPS` control register (`0x0100_1428`).
    #[id(7)]
    pub control: u32,
    /// PCI configuration command register (offset `0x04`).
    #[id(8)]
    pub pci_command: u16,
    /// PCI configuration status register (offset `0x06`).
    #[id(9)]
    pub pci_status: u16,
    /// PCI BAR0 (`RTL8139C` I/O window).
    #[id(10)]
    pub bar0: u32,
    /// PCI BAR1 (`RTL8139C` memory window).
    #[id(11)]
    pub bar1: u32,
    /// PCI interrupt line register (offset `0x3C`).
    #[id(12)]
    pub irq_line: u8,
    /// Station MAC address reflected at `RTL8139C` offsets `0x00..0x06`.
    #[id(13)]
    pub mac: [u8; 6],
    /// `RTL8139C` 256-byte register window skeleton (`0x0100_1700..=0x0100_17FF`).
    #[id(14)]
    pub rtl_regs: [u8; GAPS_RTL_REGS_LEN],
}

impl Default for BroadbandState {
    fn default() -> Self {
        Self::with_mac(DEFAULT_BBA_MAC)
    }
}

impl BroadbandState {
    /// Creates a power-on Broadband Adapter state seeded with `mac`.
    #[must_use]
    pub const fn with_mac(mac: [u8; 6]) -> Self {
        let mut rtl_regs = [0u8; GAPS_RTL_REGS_LEN];
        rtl_regs[0] = mac[0];
        rtl_regs[1] = mac[1];
        rtl_regs[2] = mac[2];
        rtl_regs[3] = mac[3];
        rtl_regs[4] = mac[4];
        rtl_regs[5] = mac[5];
        Self {
            initialized: false,
            irq_pending: false,
            bridge_enable: 0,
            dma_base: 0,
            dma_offset: 0,
            irq_mask: 0,
            control: 0,
            pci_command: 0,
            pci_status: 0,
            bar0: 0,
            bar1: 0,
            irq_line: 0,
            mac,
            rtl_regs,
        }
    }

    /// Validates invariants on deserialized state.
    ///
    /// Rejects multicast station MAC addresses, misaligned DMA base/offset
    /// registers, and an uninitialized bridge claiming [`GAPS_ENABLE_MAGIC`].
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        let unicast_mac = self.mac[0] & 1 == 0;
        let dma_aligned =
            self.dma_base.trailing_zeros() >= 2 && self.dma_offset.trailing_zeros() >= 2;
        let init_consistent = self.initialized || self.bridge_enable != GAPS_ENABLE_MAGIC;
        unicast_mac && dma_aligned && init_consistent
    }
}

/// Broadband Adapter (`HIT-0400` / `RTL8139C` behind `GAPS PCI`) skeleton.
///
/// Implements the `GAPS PCI` bridge identification (`"GAPSPCI_BRIDGE_2"`),
/// `0x5A14_A501` enable handshake, minimal PCI configuration header, 256-byte
/// `RTL8139C` register window, 32 KiB packet DMA buffer, and
/// `external::EXPANSION` IRQ line contract. PHY, EEPROM, and Ethernet ring
/// behaviour remain deferred to the `NET` ticket group.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BroadbandAdapter {
    state: BroadbandState,
    dma_buf: Vec<u8>,
}

impl Default for BroadbandAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl BroadbandAdapter {
    /// Creates a Broadband Adapter with [`DEFAULT_BBA_MAC`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_mac(DEFAULT_BBA_MAC)
    }

    /// Creates a Broadband Adapter with a caller-supplied station MAC address.
    #[must_use]
    pub fn with_mac(mac: [u8; 6]) -> Self {
        Self {
            state: BroadbandState::with_mac(mac),
            dma_buf: vec![0; GAPS_DMA_LEN],
        }
    }

    /// Creates an adapter from a validated [`BroadbandState`] and blank DMA buffer.
    #[must_use]
    pub fn from_state(state: &BroadbandState) -> Self {
        Self {
            state: *state,
            dma_buf: vec![0; GAPS_DMA_LEN],
        }
    }

    /// Borrows the deterministic scalar state for inspection or `Pod` encoding.
    #[must_use]
    pub const fn state(&self) -> &BroadbandState {
        &self.state
    }

    /// Validates and installs a deserialized [`BroadbandState`].
    /// Returns `false` without modifying state if validation fails.
    pub fn load_state(&mut self, state: &BroadbandState) -> bool {
        if !state.is_valid() {
            return false;
        }
        self.state = *state;
        true
    }

    /// Whether the bridge enable handshake (`0x5A14_A501`) has completed.
    #[must_use]
    pub const fn is_initialized(&self) -> bool {
        self.state.initialized
    }

    /// Drives the adapter's `SB_ISTEXT` bit 3 (`external::EXPANSION`) line.
    pub const fn set_irq(&mut self, asserted: bool) {
        self.state.irq_pending = asserted;
    }

    /// Borrows the 32 KiB packet DMA buffer.
    #[must_use]
    pub fn dma_buffer(&self) -> &[u8] {
        &self.dma_buf
    }

    /// Mutably borrows the 32 KiB packet DMA buffer.
    pub fn dma_buffer_mut(&mut self) -> &mut [u8] {
        &mut self.dma_buf
    }

    fn read_bridge(&self, offset: u32, width: u8) -> u32 {
        if offset < 16 {
            return read_bytes_le(&GAPS_BRIDGE_ID, offset as usize, width);
        }
        let aligned = offset & !3;
        let word = match aligned {
            GAPS_OFF_REV => GAPS_BRIDGE_REV,
            GAPS_OFF_DMA_BASE => self.state.dma_base,
            GAPS_OFF_ENABLE => self.state.bridge_enable,
            GAPS_OFF_IRQ_MASK => self.state.irq_mask,
            GAPS_OFF_DMA_OFFSET => self.state.dma_offset,
            GAPS_OFF_CONTROL => self.state.control,
            _ => 0,
        };
        extract_lane(word, offset, width)
    }

    fn write_bridge(&mut self, offset: u32, value: u32, width: u8) {
        match offset & !3 {
            GAPS_OFF_DMA_BASE => {
                self.state.dma_base = merge_lane(self.state.dma_base, value, offset, width) & !3;
            }
            GAPS_OFF_ENABLE => {
                let next = merge_lane(self.state.bridge_enable, value, offset, width);
                self.state.bridge_enable = next;
                self.state.initialized = next == GAPS_ENABLE_MAGIC;
            }
            GAPS_OFF_IRQ_MASK => {
                self.state.irq_mask = merge_lane(self.state.irq_mask, value, offset, width);
            }
            GAPS_OFF_DMA_OFFSET => {
                self.state.dma_offset =
                    merge_lane(self.state.dma_offset, value, offset, width) & !3;
            }
            GAPS_OFF_CONTROL => {
                self.state.control = merge_lane(self.state.control, value, offset, width);
            }
            _ => {}
        }
    }

    fn read_pci_config(&self, offset: u32, width: u8) -> u32 {
        let word = match offset & !3 {
            0x00 => u32::from(RTL8139_VENDOR_ID) | (u32::from(RTL8139_DEVICE_ID) << 16),
            0x04 => u32::from(self.state.pci_command) | (u32::from(self.state.pci_status) << 16),
            0x08 => RTL8139_CLASS_REV,
            0x10 => self.state.bar0,
            0x14 => self.state.bar1,
            0x3C => u32::from(self.state.irq_line),
            _ => 0,
        };
        extract_lane(word, offset, width)
    }

    fn write_pci_config(&mut self, offset: u32, value: u32, width: u8) {
        match offset & !3 {
            0x04 => {
                let current =
                    u32::from(self.state.pci_command) | (u32::from(self.state.pci_status) << 16);
                let [c0, c1, s0, s1] = merge_lane(current, value, offset, width).to_le_bytes();
                self.state.pci_command = u16::from_le_bytes([c0, c1]);
                self.state.pci_status = u16::from_le_bytes([s0, s1]);
            }
            0x10 => self.state.bar0 = merge_lane(self.state.bar0, value, offset, width),
            0x14 => self.state.bar1 = merge_lane(self.state.bar1, value, offset, width),
            0x3C => {
                let [line, ..] =
                    merge_lane(u32::from(self.state.irq_line), value, offset, width).to_le_bytes();
                self.state.irq_line = line;
            }
            _ => {}
        }
    }
}

impl G2Expansion for BroadbandAdapter {
    fn kind(&self) -> ExpansionKind {
        ExpansionKind::BroadbandAdapter
    }

    fn read(&mut self, physical: u32, width: u8) -> Option<u32> {
        self.peek(physical, width)
    }

    fn peek(&self, physical: u32, width: u8) -> Option<u32> {
        match physical {
            GAPS_REGS_BASE..=GAPS_REGS_END => {
                Some(self.read_bridge(physical - GAPS_REGS_BASE, width))
            }
            GAPS_PCI_CONFIG_BASE..=GAPS_PCI_CONFIG_END => {
                Some(self.read_pci_config(physical - GAPS_PCI_CONFIG_BASE, width))
            }
            GAPS_RTL_REGS_BASE..=GAPS_RTL_REGS_END => Some(read_bytes_le(
                &self.state.rtl_regs,
                (physical - GAPS_RTL_REGS_BASE) as usize,
                width,
            )),
            GAPS_DMA_BASE..=GAPS_DMA_END => Some(read_bytes_le(
                &self.dma_buf,
                (physical - GAPS_DMA_BASE) as usize,
                width,
            )),
            _ => None,
        }
    }

    fn write(&mut self, physical: u32, width: u8, value: u32) -> bool {
        match physical {
            GAPS_REGS_BASE..=GAPS_REGS_END => {
                self.write_bridge(physical - GAPS_REGS_BASE, value, width);
                true
            }
            GAPS_PCI_CONFIG_BASE..=GAPS_PCI_CONFIG_END => {
                self.write_pci_config(physical - GAPS_PCI_CONFIG_BASE, value, width);
                true
            }
            GAPS_RTL_REGS_BASE..=GAPS_RTL_REGS_END => {
                write_bytes_le(
                    &mut self.state.rtl_regs,
                    (physical - GAPS_RTL_REGS_BASE) as usize,
                    width,
                    value,
                );
                true
            }
            GAPS_DMA_BASE..=GAPS_DMA_END => {
                write_bytes_le(
                    &mut self.dma_buf,
                    (physical - GAPS_DMA_BASE) as usize,
                    width,
                    value,
                );
                true
            }
            _ => false,
        }
    }

    fn dma_read(&mut self, device: u32, dst: &mut [u8]) -> bool {
        let Some((start, end)) = dma_range(device, dst.len()) else {
            return false;
        };
        let Some(src) = self.dma_buf.get(start..end) else {
            return false;
        };
        dst.copy_from_slice(src);
        true
    }

    fn accepts_dma_write(&self, device: u32, len: usize) -> bool {
        dma_range(device, len).is_some()
    }

    fn dma_write(&mut self, device: u32, src: &[u8]) -> bool {
        let Some((start, end)) = dma_range(device, src.len()) else {
            return false;
        };
        let Some(dst) = self.dma_buf.get_mut(start..end) else {
            return false;
        };
        dst.copy_from_slice(src);
        true
    }

    fn expansion_irq(&self) -> bool {
        self.state.irq_pending
    }

    fn reset(&mut self) {
        self.state = BroadbandState::with_mac(self.state.mac);
        self.dma_buf.fill(0);
    }
}

const fn width_mask(width: u8) -> u32 {
    match width {
        1 => 0xFF,
        2 => 0xFFFF,
        _ => u32::MAX,
    }
}

fn dma_range(device: u32, len: usize) -> Option<(usize, usize)> {
    if !(GAPS_DMA_BASE..=GAPS_DMA_END).contains(&device) {
        return None;
    }
    let start = (device - GAPS_DMA_BASE) as usize;
    let end = start.checked_add(len)?;
    (end <= GAPS_DMA_LEN).then_some((start, end))
}

fn read_bytes_le(buf: &[u8], offset: usize, width: u8) -> u32 {
    let mut out = [0u8; 4];
    let len = usize::from(width.min(4));
    for (i, slot) in out.iter_mut().take(len).enumerate() {
        *slot = buf.get(offset + i).copied().unwrap_or(0);
    }
    u32::from_le_bytes(out)
}

fn write_bytes_le(buf: &mut [u8], offset: usize, width: u8, value: u32) {
    let bytes = value.to_le_bytes();
    let len = usize::from(width.min(4));
    for (i, &byte) in bytes.iter().take(len).enumerate() {
        if let Some(slot) = buf.get_mut(offset + i) {
            *slot = byte;
        }
    }
}

fn extract_lane(word: u32, offset: u32, width: u8) -> u32 {
    let shift = (offset & 3) * 8;
    (word >> shift) & width_mask(width)
}

fn merge_lane(current: u32, value: u32, offset: u32, width: u8) -> u32 {
    let shift = (offset & 3) * 8;
    let mask = width_mask(width) << shift;
    (current & !mask) | ((value << shift) & mask)
}
