// SPDX-License-Identifier: MPL-2.0
//! Custom-chip register map as types.
//!
//! The three custom chips share one register address bus. Alice drives a
//! nine-bit address (`RGA8..RGA1`) for every colour clock; each chip
//! decodes the addresses it owns. The processor sees the same map at
//! `$DFF000..=$DFF1FF`, and a Copper `MOVE` names a register by the same
//! offset. A register is therefore identified by its even offset alone.
//! (Official \[1] appendix B; AGA additions \[2].)
//!
//! Every register is 16 bits wide and either read-only or write-only: a
//! read of a write-only address does not return the written value. What
//! such a read returns on this board is `U-4907`.
//!
//! Every row was compared with its sources: the original and enhanced
//! registers with \[1] appendix B, and all rows with the lists by address
//! and by name in \[2]. Obvious misprints in \[2] are not followed. The rows
//! where the sources disagree or say little:
//!
//! ```text
//! $02C  VHPOSW    [1] and the list by name of [2]: Alice. The list by
//!                 address of [2] adds Lisa. Alice is used.
//! $07A  BPLHDAT   not compared: [2] has the name with question marks
//! $08E  DIWSTRT   [1]: Alice. [2]: both chips, used here ($090 also)
//! $096  DMACON    all three chips in [1] and the list by name of [2]
//! $0F8-$0FE       BPL7PTx and BPL8PTx: [2] does not mark them as new, but
//!                 no earlier chip fetches those planes
//! $1C4  HBSTRT    [1]: Alice. [2]: both chips by address, Lisa alone by
//!                 name. Both are used here ($1C6 also)
//! $1D0-$1DA       reserved in [1]; the names are from [2] ($1E6-$1EE also)
//! $1FE  no-op     an address without a register in both
//! ```
//!
//! The owner, direction and first chipset revision of each register are
//! data in [`Reg::info`]. Bit fields of individual registers live with the
//! unit that implements them.

use core::fmt;

/// Chipset revision that introduced a register (decision D12 of the plan).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Revision {
    /// Original chipset.
    Ocs,
    /// Enhanced chipset.
    Ecs,
    /// Advanced graphics architecture (Alice and Lisa).
    Aga,
}

/// How a register address is used on the register bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    /// Read by the processor.
    Read,
    /// Read address that a DMA channel uses one slot before the data is
    /// transferred (`BLTDDAT`, `DSKDATR`); not readable by the processor.
    EarlyRead,
    /// Written by the processor, the Copper or a DMA channel.
    Write,
    /// The address alone triggers the function; no data is transferred.
    Strobe,
    /// No register is documented at this offset.
    Reserved,
}

/// The set of chips that decode a register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Owners(u8);

impl Owners {
    /// No chip decodes the address.
    pub const NONE: Self = Self(0);
    /// Alice (the Agnus position).
    pub const ALICE: Self = Self(1);
    /// Lisa (the Denise position).
    pub const LISA: Self = Self(2);
    /// Paula.
    pub const PAULA: Self = Self(4);
    /// Alice and Lisa.
    pub const ALICE_LISA: Self = Self(1 | 2);
    /// Alice and Paula.
    pub const ALICE_PAULA: Self = Self(1 | 4);
    /// Lisa and Paula.
    pub const LISA_PAULA: Self = Self(2 | 4);
    /// All three chips.
    pub const ALL: Self = Self(1 | 2 | 4);

    /// True when every chip in `other` is also in `self`.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// True when no chip decodes the address.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Static facts about one register offset.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Info {
    /// The manufacturer's register name, or `"-"` for a reserved offset.
    pub name: &'static str,
    /// Direction on the register bus.
    pub access: Access,
    /// The chips that decode it.
    pub owners: Owners,
    /// The first chipset revision that has it.
    pub since: Revision,
}

impl Info {
    const RESERVED: Self = Self::new("-", Access::Reserved, Owners::NONE, Revision::Ocs);

    const fn new(name: &'static str, access: Access, owners: Owners, since: Revision) -> Self {
        Self {
            name,
            access,
            owners,
            since,
        }
    }
}

/// A custom-chip register, identified by its even offset `$000..=$1FE`.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Reg(u16);

impl Reg {
    /// Mask of the offset bits a chip decodes (`RGA8..RGA1`).
    pub const OFFSET_MASK: u16 = 0x01FE;

    /// The register at `offset`. Bit 0 and the bits above `$1FF` are not
    /// decoded, so every value names a register.
    #[must_use]
    pub const fn new(offset: u16) -> Self {
        Self(offset & Self::OFFSET_MASK)
    }

    /// The even offset from `$DFF000`.
    #[must_use]
    pub const fn offset(self) -> u16 {
        self.0
    }

    /// The nine-bit value on `RGA8..RGA1`.
    #[must_use]
    pub const fn rga(self) -> u16 {
        self.0 >> 1
    }

    /// Owner, direction, name and first revision.
    #[must_use]
    pub fn info(self) -> &'static Info {
        &MAP[usize::from(self.rga())]
    }

    /// True when `revision` has this register. An absent register behaves
    /// as a reserved offset.
    #[must_use]
    pub fn exists_in(self, revision: Revision) -> bool {
        let info = self.info();
        info.access != Access::Reserved && info.since <= revision
    }

    /// The register `field` of audio channel `channel` (0 to 3; higher
    /// bits are ignored).
    #[must_use]
    pub fn audio(channel: u8, field: AudioField) -> Self {
        Self(0x0A0 + 0x10 * u16::from(channel & 3) + field.offset())
    }

    /// `BPLxPTH` of bit plane `plane` (0 to 7 for planes 1 to 8).
    #[must_use]
    pub fn bitplane_pointer_high(plane: u8) -> Self {
        Self(0x0E0 + 4 * u16::from(plane & 7))
    }

    /// `BPLxPTL` of bit plane `plane` (0 to 7).
    #[must_use]
    pub fn bitplane_pointer_low(plane: u8) -> Self {
        Self(0x0E2 + 4 * u16::from(plane & 7))
    }

    /// `BPLxDAT` of bit plane `plane` (0 to 7).
    #[must_use]
    pub fn bitplane_data(plane: u8) -> Self {
        Self(0x110 + 2 * u16::from(plane & 7))
    }

    /// `SPRxPTH` of sprite `sprite` (0 to 7).
    #[must_use]
    pub fn sprite_pointer_high(sprite: u8) -> Self {
        Self(0x120 + 4 * u16::from(sprite & 7))
    }

    /// `SPRxPTL` of sprite `sprite` (0 to 7).
    #[must_use]
    pub fn sprite_pointer_low(sprite: u8) -> Self {
        Self(0x122 + 4 * u16::from(sprite & 7))
    }

    /// One of the four position, control and data registers of sprite
    /// `sprite` (0 to 7).
    #[must_use]
    pub fn sprite(sprite: u8, field: SpriteField) -> Self {
        Self(0x140 + 8 * u16::from(sprite & 7) + field.offset())
    }

    /// `COLORxx` for table entry `index` (0 to 31) of the selected bank.
    #[must_use]
    pub fn color(index: u8) -> Self {
        Self(0x180 + 2 * u16::from(index & 31))
    }
}

impl fmt::Display for Reg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let info = self.info();
        if info.access == Access::Reserved {
            write!(f, "${:03X}", self.0)
        } else {
            f.write_str(info.name)
        }
    }
}

/// The registers of one audio channel, in address order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioField {
    /// `AUDxLCH`: location, high bits.
    LocationHigh,
    /// `AUDxLCL`: location, low 16 bits.
    LocationLow,
    /// `AUDxLEN`: length in words.
    Length,
    /// `AUDxPER`: period in colour clocks.
    Period,
    /// `AUDxVOL`: volume, 0 to 64.
    Volume,
    /// `AUDxDAT`: the two sample bytes.
    Data,
}

impl AudioField {
    const fn offset(self) -> u16 {
        match self {
            Self::LocationHigh => 0x0,
            Self::LocationLow => 0x2,
            Self::Length => 0x4,
            Self::Period => 0x6,
            Self::Volume => 0x8,
            Self::Data => 0xA,
        }
    }
}

/// The non-pointer registers of one sprite, in address order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpriteField {
    /// `SPRxPOS`: vertical and horizontal start.
    Position,
    /// `SPRxCTL`: vertical stop, attach and the high position bits.
    Control,
    /// `SPRxDATA`: image data A. A write arms the sprite.
    DataA,
    /// `SPRxDATB`: image data B.
    DataB,
}

impl SpriteField {
    const fn offset(self) -> u16 {
        match self {
            Self::Position => 0x0,
            Self::Control => 0x2,
            Self::DataA => 0x4,
            Self::DataB => 0x6,
        }
    }
}

impl Reg {
    /// `$000`: Blitter destination early read (dummy address).
    pub const BLTDDAT: Self = Self(0x000);
    /// `$002`: DMA control and Blitter status read.
    pub const DMACONR: Self = Self(0x002);
    /// `$004`: Vertical beam position high bit, long-frame bit and chip identification.
    pub const VPOSR: Self = Self(0x004);
    /// `$006`: Vertical and horizontal beam position.
    pub const VHPOSR: Self = Self(0x006);
    /// `$008`: Disk data early read (dummy address).
    pub const DSKDATR: Self = Self(0x008);
    /// `$00A`: Controller port 0 counters.
    pub const JOY0DAT: Self = Self(0x00A);
    /// `$00C`: Controller port 1 counters.
    pub const JOY1DAT: Self = Self(0x00C);
    /// `$00E`: Collision data, cleared by the read.
    pub const CLXDAT: Self = Self(0x00E);
    /// `$010`: Audio and disk control read.
    pub const ADKCONR: Self = Self(0x010);
    /// `$012`: Pot counter pair of port 0.
    pub const POT0DAT: Self = Self(0x012);
    /// `$014`: Pot counter pair of port 1.
    pub const POT1DAT: Self = Self(0x014);
    /// `$016`: Pot port data read.
    pub const POTGOR: Self = Self(0x016);
    /// `$018`: Serial data and status read.
    pub const SERDATR: Self = Self(0x018);
    /// `$01A`: Disk data byte and status read.
    pub const DSKBYTR: Self = Self(0x01A);
    /// `$01C`: Interrupt enable read.
    pub const INTENAR: Self = Self(0x01C);
    /// `$01E`: Interrupt request read.
    pub const INTREQR: Self = Self(0x01E);
    /// `$020`: Disk pointer, high bits.
    pub const DSKPTH: Self = Self(0x020);
    /// `$022`: Disk pointer, low 16 bits.
    pub const DSKPTL: Self = Self(0x022);
    /// `$024`: Disk length.
    pub const DSKLEN: Self = Self(0x024);
    /// `$026`: Disk DMA data write.
    pub const DSKDAT: Self = Self(0x026);
    /// `$028`: Refresh pointer.
    pub const REFPTR: Self = Self(0x028);
    /// `$02A`: Vertical beam position high bit and long-frame bit write.
    pub const VPOSW: Self = Self(0x02A);
    /// `$02C`: Vertical and horizontal beam position write.
    pub const VHPOSW: Self = Self(0x02C);
    /// `$02E`: Copper control (danger bit).
    pub const COPCON: Self = Self(0x02E);
    /// `$030`: Serial data and stop bits write.
    pub const SERDAT: Self = Self(0x030);
    /// `$032`: Serial period and word length.
    pub const SERPER: Self = Self(0x032);
    /// `$034`: Pot port data write and start.
    pub const POTGO: Self = Self(0x034);
    /// `$036`: Write to all four controller counters at once.
    pub const JOYTEST: Self = Self(0x036);
    /// `$038`: Strobe: horizontal sync with vertical blank and equalization.
    pub const STREQU: Self = Self(0x038);
    /// `$03A`: Strobe: horizontal sync with vertical blank.
    pub const STRVBL: Self = Self(0x03A);
    /// `$03C`: Strobe: horizontal sync.
    pub const STRHOR: Self = Self(0x03C);
    /// `$03E`: Strobe: long horizontal line.
    pub const STRLONG: Self = Self(0x03E);
    /// `$040`: Blitter control 0.
    pub const BLTCON0: Self = Self(0x040);
    /// `$042`: Blitter control 1.
    pub const BLTCON1: Self = Self(0x042);
    /// `$044`: Blitter first-word mask for source A.
    pub const BLTAFWM: Self = Self(0x044);
    /// `$046`: Blitter last-word mask for source A.
    pub const BLTALWM: Self = Self(0x046);
    /// `$048`: Blitter pointer to source C, high bits.
    pub const BLTCPTH: Self = Self(0x048);
    /// `$04A`: Blitter pointer to source C, low 16 bits.
    pub const BLTCPTL: Self = Self(0x04A);
    /// `$04C`: Blitter pointer to source B, high bits.
    pub const BLTBPTH: Self = Self(0x04C);
    /// `$04E`: Blitter pointer to source B, low 16 bits.
    pub const BLTBPTL: Self = Self(0x04E);
    /// `$050`: Blitter pointer to source A, high bits.
    pub const BLTAPTH: Self = Self(0x050);
    /// `$052`: Blitter pointer to source A, low 16 bits.
    pub const BLTAPTL: Self = Self(0x052);
    /// `$054`: Blitter pointer to destination D, high bits.
    pub const BLTDPTH: Self = Self(0x054);
    /// `$056`: Blitter pointer to destination D, low 16 bits.
    pub const BLTDPTL: Self = Self(0x056);
    /// `$058`: Blitter start and size (10-bit height, 6-bit width).
    pub const BLTSIZE: Self = Self(0x058);
    /// `$05A`: Blitter control 0, low 8 bits (minterms).
    pub const BLTCON0L: Self = Self(0x05A);
    /// `$05C`: Blitter vertical size (15-bit height).
    pub const BLTSIZV: Self = Self(0x05C);
    /// `$05E`: Blitter horizontal size (11-bit width) and start.
    pub const BLTSIZH: Self = Self(0x05E);
    /// `$060`: Blitter modulo for source C.
    pub const BLTCMOD: Self = Self(0x060);
    /// `$062`: Blitter modulo for source B.
    pub const BLTBMOD: Self = Self(0x062);
    /// `$064`: Blitter modulo for source A.
    pub const BLTAMOD: Self = Self(0x064);
    /// `$066`: Blitter modulo for destination D.
    pub const BLTDMOD: Self = Self(0x066);
    /// `$070`: Blitter source C data register.
    pub const BLTCDAT: Self = Self(0x070);
    /// `$072`: Blitter source B data register.
    pub const BLTBDAT: Self = Self(0x072);
    /// `$074`: Blitter source A data register.
    pub const BLTADAT: Self = Self(0x074);
    /// `$078`: External-logic ultra-high-resolution sprite identifier.
    pub const SPRHDAT: Self = Self(0x078);
    /// `$07A`: External-logic ultra-high-resolution bit-plane identifier.
    pub const BPLHDAT: Self = Self(0x07A);
    /// `$07C`: Video chip revision (`DENISEID` on ECS).
    pub const LISAID: Self = Self(0x07C);
    /// `$07E`: Disk sync pattern.
    pub const DSKSYNC: Self = Self(0x07E);
    /// `$080`: Copper first location, high bits.
    pub const COP1LCH: Self = Self(0x080);
    /// `$082`: Copper first location, low 16 bits.
    pub const COP1LCL: Self = Self(0x082);
    /// `$084`: Copper second location, high bits.
    pub const COP2LCH: Self = Self(0x084);
    /// `$086`: Copper second location, low 16 bits.
    pub const COP2LCL: Self = Self(0x086);
    /// `$088`: Copper restart at the first location.
    pub const COPJMP1: Self = Self(0x088);
    /// `$08A`: Copper restart at the second location.
    pub const COPJMP2: Self = Self(0x08A);
    /// `$08C`: Copper instruction fetch identifier.
    pub const COPINS: Self = Self(0x08C);
    /// `$08E`: Display window start.
    pub const DIWSTRT: Self = Self(0x08E);
    /// `$090`: Display window stop.
    pub const DIWSTOP: Self = Self(0x090);
    /// `$092`: Display bit-plane data fetch start.
    pub const DDFSTRT: Self = Self(0x092);
    /// `$094`: Display bit-plane data fetch stop.
    pub const DDFSTOP: Self = Self(0x094);
    /// `$096`: DMA control write (set / clear).
    pub const DMACON: Self = Self(0x096);
    /// `$098`: Collision control.
    pub const CLXCON: Self = Self(0x098);
    /// `$09A`: Interrupt enable write (set / clear).
    pub const INTENA: Self = Self(0x09A);
    /// `$09C`: Interrupt request write (set / clear).
    pub const INTREQ: Self = Self(0x09C);
    /// `$09E`: Audio, disk and serial control write (set / clear).
    pub const ADKCON: Self = Self(0x09E);
    /// `$0A0`: Audio channel 0 location, high bits.
    pub const AUD0LCH: Self = Self(0x0A0);
    /// `$0A2`: Audio channel 0 location, low 16 bits.
    pub const AUD0LCL: Self = Self(0x0A2);
    /// `$0A4`: Audio channel 0 length in words.
    pub const AUD0LEN: Self = Self(0x0A4);
    /// `$0A6`: Audio channel 0 period in colour clocks.
    pub const AUD0PER: Self = Self(0x0A6);
    /// `$0A8`: Audio channel 0 volume.
    pub const AUD0VOL: Self = Self(0x0A8);
    /// `$0AA`: Audio channel 0 data.
    pub const AUD0DAT: Self = Self(0x0AA);
    /// `$0B0`: Audio channel 1 location, high bits.
    pub const AUD1LCH: Self = Self(0x0B0);
    /// `$0B2`: Audio channel 1 location, low 16 bits.
    pub const AUD1LCL: Self = Self(0x0B2);
    /// `$0B4`: Audio channel 1 length in words.
    pub const AUD1LEN: Self = Self(0x0B4);
    /// `$0B6`: Audio channel 1 period in colour clocks.
    pub const AUD1PER: Self = Self(0x0B6);
    /// `$0B8`: Audio channel 1 volume.
    pub const AUD1VOL: Self = Self(0x0B8);
    /// `$0BA`: Audio channel 1 data.
    pub const AUD1DAT: Self = Self(0x0BA);
    /// `$0C0`: Audio channel 2 location, high bits.
    pub const AUD2LCH: Self = Self(0x0C0);
    /// `$0C2`: Audio channel 2 location, low 16 bits.
    pub const AUD2LCL: Self = Self(0x0C2);
    /// `$0C4`: Audio channel 2 length in words.
    pub const AUD2LEN: Self = Self(0x0C4);
    /// `$0C6`: Audio channel 2 period in colour clocks.
    pub const AUD2PER: Self = Self(0x0C6);
    /// `$0C8`: Audio channel 2 volume.
    pub const AUD2VOL: Self = Self(0x0C8);
    /// `$0CA`: Audio channel 2 data.
    pub const AUD2DAT: Self = Self(0x0CA);
    /// `$0D0`: Audio channel 3 location, high bits.
    pub const AUD3LCH: Self = Self(0x0D0);
    /// `$0D2`: Audio channel 3 location, low 16 bits.
    pub const AUD3LCL: Self = Self(0x0D2);
    /// `$0D4`: Audio channel 3 length in words.
    pub const AUD3LEN: Self = Self(0x0D4);
    /// `$0D6`: Audio channel 3 period in colour clocks.
    pub const AUD3PER: Self = Self(0x0D6);
    /// `$0D8`: Audio channel 3 volume.
    pub const AUD3VOL: Self = Self(0x0D8);
    /// `$0DA`: Audio channel 3 data.
    pub const AUD3DAT: Self = Self(0x0DA);
    /// `$0E0`: Bit plane 1 pointer, high bits.
    pub const BPL1PTH: Self = Self(0x0E0);
    /// `$0E2`: Bit plane 1 pointer, low 16 bits.
    pub const BPL1PTL: Self = Self(0x0E2);
    /// `$0E4`: Bit plane 2 pointer, high bits.
    pub const BPL2PTH: Self = Self(0x0E4);
    /// `$0E6`: Bit plane 2 pointer, low 16 bits.
    pub const BPL2PTL: Self = Self(0x0E6);
    /// `$0E8`: Bit plane 3 pointer, high bits.
    pub const BPL3PTH: Self = Self(0x0E8);
    /// `$0EA`: Bit plane 3 pointer, low 16 bits.
    pub const BPL3PTL: Self = Self(0x0EA);
    /// `$0EC`: Bit plane 4 pointer, high bits.
    pub const BPL4PTH: Self = Self(0x0EC);
    /// `$0EE`: Bit plane 4 pointer, low 16 bits.
    pub const BPL4PTL: Self = Self(0x0EE);
    /// `$0F0`: Bit plane 5 pointer, high bits.
    pub const BPL5PTH: Self = Self(0x0F0);
    /// `$0F2`: Bit plane 5 pointer, low 16 bits.
    pub const BPL5PTL: Self = Self(0x0F2);
    /// `$0F4`: Bit plane 6 pointer, high bits.
    pub const BPL6PTH: Self = Self(0x0F4);
    /// `$0F6`: Bit plane 6 pointer, low 16 bits.
    pub const BPL6PTL: Self = Self(0x0F6);
    /// `$0F8`: Bit plane 7 pointer, high bits.
    pub const BPL7PTH: Self = Self(0x0F8);
    /// `$0FA`: Bit plane 7 pointer, low 16 bits.
    pub const BPL7PTL: Self = Self(0x0FA);
    /// `$0FC`: Bit plane 8 pointer, high bits.
    pub const BPL8PTH: Self = Self(0x0FC);
    /// `$0FE`: Bit plane 8 pointer, low 16 bits.
    pub const BPL8PTL: Self = Self(0x0FE);
    /// `$100`: Bit-plane control 0 (plane count, resolution, modes).
    pub const BPLCON0: Self = Self(0x100);
    /// `$102`: Bit-plane control 1 (scroll).
    pub const BPLCON1: Self = Self(0x102);
    /// `$104`: Bit-plane control 2 (priority).
    pub const BPLCON2: Self = Self(0x104);
    /// `$106`: Bit-plane control 3 (colour bank, sprite resolution, border).
    pub const BPLCON3: Self = Self(0x106);
    /// `$108`: Bit-plane modulo for odd planes.
    pub const BPL1MOD: Self = Self(0x108);
    /// `$10A`: Bit-plane modulo for even planes.
    pub const BPL2MOD: Self = Self(0x10A);
    /// `$10C`: Bit-plane control 4 (plane XOR mask, sprite colour banks).
    pub const BPLCON4: Self = Self(0x10C);
    /// `$10E`: Collision control for planes 7 and 8.
    pub const CLXCON2: Self = Self(0x10E);
    /// `$110`: Bit plane 1 data (parallel to serial convert).
    pub const BPL1DAT: Self = Self(0x110);
    /// `$112`: Bit plane 2 data (parallel to serial convert).
    pub const BPL2DAT: Self = Self(0x112);
    /// `$114`: Bit plane 3 data (parallel to serial convert).
    pub const BPL3DAT: Self = Self(0x114);
    /// `$116`: Bit plane 4 data (parallel to serial convert).
    pub const BPL4DAT: Self = Self(0x116);
    /// `$118`: Bit plane 5 data (parallel to serial convert).
    pub const BPL5DAT: Self = Self(0x118);
    /// `$11A`: Bit plane 6 data (parallel to serial convert).
    pub const BPL6DAT: Self = Self(0x11A);
    /// `$11C`: Bit plane 7 data (parallel to serial convert).
    pub const BPL7DAT: Self = Self(0x11C);
    /// `$11E`: Bit plane 8 data (parallel to serial convert).
    pub const BPL8DAT: Self = Self(0x11E);
    /// `$120`: Sprite 0 pointer, high bits.
    pub const SPR0PTH: Self = Self(0x120);
    /// `$122`: Sprite 0 pointer, low 16 bits.
    pub const SPR0PTL: Self = Self(0x122);
    /// `$124`: Sprite 1 pointer, high bits.
    pub const SPR1PTH: Self = Self(0x124);
    /// `$126`: Sprite 1 pointer, low 16 bits.
    pub const SPR1PTL: Self = Self(0x126);
    /// `$128`: Sprite 2 pointer, high bits.
    pub const SPR2PTH: Self = Self(0x128);
    /// `$12A`: Sprite 2 pointer, low 16 bits.
    pub const SPR2PTL: Self = Self(0x12A);
    /// `$12C`: Sprite 3 pointer, high bits.
    pub const SPR3PTH: Self = Self(0x12C);
    /// `$12E`: Sprite 3 pointer, low 16 bits.
    pub const SPR3PTL: Self = Self(0x12E);
    /// `$130`: Sprite 4 pointer, high bits.
    pub const SPR4PTH: Self = Self(0x130);
    /// `$132`: Sprite 4 pointer, low 16 bits.
    pub const SPR4PTL: Self = Self(0x132);
    /// `$134`: Sprite 5 pointer, high bits.
    pub const SPR5PTH: Self = Self(0x134);
    /// `$136`: Sprite 5 pointer, low 16 bits.
    pub const SPR5PTL: Self = Self(0x136);
    /// `$138`: Sprite 6 pointer, high bits.
    pub const SPR6PTH: Self = Self(0x138);
    /// `$13A`: Sprite 6 pointer, low 16 bits.
    pub const SPR6PTL: Self = Self(0x13A);
    /// `$13C`: Sprite 7 pointer, high bits.
    pub const SPR7PTH: Self = Self(0x13C);
    /// `$13E`: Sprite 7 pointer, low 16 bits.
    pub const SPR7PTL: Self = Self(0x13E);
    /// `$140`: Sprite 0 vertical and horizontal start.
    pub const SPR0POS: Self = Self(0x140);
    /// `$142`: Sprite 0 vertical stop and control.
    pub const SPR0CTL: Self = Self(0x142);
    /// `$144`: Sprite 0 image data A.
    pub const SPR0DATA: Self = Self(0x144);
    /// `$146`: Sprite 0 image data B.
    pub const SPR0DATB: Self = Self(0x146);
    /// `$148`: Sprite 1 vertical and horizontal start.
    pub const SPR1POS: Self = Self(0x148);
    /// `$14A`: Sprite 1 vertical stop and control.
    pub const SPR1CTL: Self = Self(0x14A);
    /// `$14C`: Sprite 1 image data A.
    pub const SPR1DATA: Self = Self(0x14C);
    /// `$14E`: Sprite 1 image data B.
    pub const SPR1DATB: Self = Self(0x14E);
    /// `$150`: Sprite 2 vertical and horizontal start.
    pub const SPR2POS: Self = Self(0x150);
    /// `$152`: Sprite 2 vertical stop and control.
    pub const SPR2CTL: Self = Self(0x152);
    /// `$154`: Sprite 2 image data A.
    pub const SPR2DATA: Self = Self(0x154);
    /// `$156`: Sprite 2 image data B.
    pub const SPR2DATB: Self = Self(0x156);
    /// `$158`: Sprite 3 vertical and horizontal start.
    pub const SPR3POS: Self = Self(0x158);
    /// `$15A`: Sprite 3 vertical stop and control.
    pub const SPR3CTL: Self = Self(0x15A);
    /// `$15C`: Sprite 3 image data A.
    pub const SPR3DATA: Self = Self(0x15C);
    /// `$15E`: Sprite 3 image data B.
    pub const SPR3DATB: Self = Self(0x15E);
    /// `$160`: Sprite 4 vertical and horizontal start.
    pub const SPR4POS: Self = Self(0x160);
    /// `$162`: Sprite 4 vertical stop and control.
    pub const SPR4CTL: Self = Self(0x162);
    /// `$164`: Sprite 4 image data A.
    pub const SPR4DATA: Self = Self(0x164);
    /// `$166`: Sprite 4 image data B.
    pub const SPR4DATB: Self = Self(0x166);
    /// `$168`: Sprite 5 vertical and horizontal start.
    pub const SPR5POS: Self = Self(0x168);
    /// `$16A`: Sprite 5 vertical stop and control.
    pub const SPR5CTL: Self = Self(0x16A);
    /// `$16C`: Sprite 5 image data A.
    pub const SPR5DATA: Self = Self(0x16C);
    /// `$16E`: Sprite 5 image data B.
    pub const SPR5DATB: Self = Self(0x16E);
    /// `$170`: Sprite 6 vertical and horizontal start.
    pub const SPR6POS: Self = Self(0x170);
    /// `$172`: Sprite 6 vertical stop and control.
    pub const SPR6CTL: Self = Self(0x172);
    /// `$174`: Sprite 6 image data A.
    pub const SPR6DATA: Self = Self(0x174);
    /// `$176`: Sprite 6 image data B.
    pub const SPR6DATB: Self = Self(0x176);
    /// `$178`: Sprite 7 vertical and horizontal start.
    pub const SPR7POS: Self = Self(0x178);
    /// `$17A`: Sprite 7 vertical stop and control.
    pub const SPR7CTL: Self = Self(0x17A);
    /// `$17C`: Sprite 7 image data A.
    pub const SPR7DATA: Self = Self(0x17C);
    /// `$17E`: Sprite 7 image data B.
    pub const SPR7DATB: Self = Self(0x17E);
    /// `$180`: Colour table entry 0 of the selected bank.
    pub const COLOR00: Self = Self(0x180);
    /// `$182`: Colour table entry 1 of the selected bank.
    pub const COLOR01: Self = Self(0x182);
    /// `$184`: Colour table entry 2 of the selected bank.
    pub const COLOR02: Self = Self(0x184);
    /// `$186`: Colour table entry 3 of the selected bank.
    pub const COLOR03: Self = Self(0x186);
    /// `$188`: Colour table entry 4 of the selected bank.
    pub const COLOR04: Self = Self(0x188);
    /// `$18A`: Colour table entry 5 of the selected bank.
    pub const COLOR05: Self = Self(0x18A);
    /// `$18C`: Colour table entry 6 of the selected bank.
    pub const COLOR06: Self = Self(0x18C);
    /// `$18E`: Colour table entry 7 of the selected bank.
    pub const COLOR07: Self = Self(0x18E);
    /// `$190`: Colour table entry 8 of the selected bank.
    pub const COLOR08: Self = Self(0x190);
    /// `$192`: Colour table entry 9 of the selected bank.
    pub const COLOR09: Self = Self(0x192);
    /// `$194`: Colour table entry 10 of the selected bank.
    pub const COLOR10: Self = Self(0x194);
    /// `$196`: Colour table entry 11 of the selected bank.
    pub const COLOR11: Self = Self(0x196);
    /// `$198`: Colour table entry 12 of the selected bank.
    pub const COLOR12: Self = Self(0x198);
    /// `$19A`: Colour table entry 13 of the selected bank.
    pub const COLOR13: Self = Self(0x19A);
    /// `$19C`: Colour table entry 14 of the selected bank.
    pub const COLOR14: Self = Self(0x19C);
    /// `$19E`: Colour table entry 15 of the selected bank.
    pub const COLOR15: Self = Self(0x19E);
    /// `$1A0`: Colour table entry 16 of the selected bank.
    pub const COLOR16: Self = Self(0x1A0);
    /// `$1A2`: Colour table entry 17 of the selected bank.
    pub const COLOR17: Self = Self(0x1A2);
    /// `$1A4`: Colour table entry 18 of the selected bank.
    pub const COLOR18: Self = Self(0x1A4);
    /// `$1A6`: Colour table entry 19 of the selected bank.
    pub const COLOR19: Self = Self(0x1A6);
    /// `$1A8`: Colour table entry 20 of the selected bank.
    pub const COLOR20: Self = Self(0x1A8);
    /// `$1AA`: Colour table entry 21 of the selected bank.
    pub const COLOR21: Self = Self(0x1AA);
    /// `$1AC`: Colour table entry 22 of the selected bank.
    pub const COLOR22: Self = Self(0x1AC);
    /// `$1AE`: Colour table entry 23 of the selected bank.
    pub const COLOR23: Self = Self(0x1AE);
    /// `$1B0`: Colour table entry 24 of the selected bank.
    pub const COLOR24: Self = Self(0x1B0);
    /// `$1B2`: Colour table entry 25 of the selected bank.
    pub const COLOR25: Self = Self(0x1B2);
    /// `$1B4`: Colour table entry 26 of the selected bank.
    pub const COLOR26: Self = Self(0x1B4);
    /// `$1B6`: Colour table entry 27 of the selected bank.
    pub const COLOR27: Self = Self(0x1B6);
    /// `$1B8`: Colour table entry 28 of the selected bank.
    pub const COLOR28: Self = Self(0x1B8);
    /// `$1BA`: Colour table entry 29 of the selected bank.
    pub const COLOR29: Self = Self(0x1BA);
    /// `$1BC`: Colour table entry 30 of the selected bank.
    pub const COLOR30: Self = Self(0x1BC);
    /// `$1BE`: Colour table entry 31 of the selected bank.
    pub const COLOR31: Self = Self(0x1BE);
    /// `$1C0`: Highest colour-clock count of a line.
    pub const HTOTAL: Self = Self(0x1C0);
    /// `$1C2`: Horizontal sync stop.
    pub const HSSTOP: Self = Self(0x1C2);
    /// `$1C4`: Horizontal blank start.
    pub const HBSTRT: Self = Self(0x1C4);
    /// `$1C6`: Horizontal blank stop.
    pub const HBSTOP: Self = Self(0x1C6);
    /// `$1C8`: Highest line number of a field.
    pub const VTOTAL: Self = Self(0x1C8);
    /// `$1CA`: Vertical sync stop.
    pub const VSSTOP: Self = Self(0x1CA);
    /// `$1CC`: Vertical blank start.
    pub const VBSTRT: Self = Self(0x1CC);
    /// `$1CE`: Vertical blank stop.
    pub const VBSTOP: Self = Self(0x1CE);
    /// `$1D0`: Ultra-high-resolution sprite vertical start.
    pub const SPRHSTRT: Self = Self(0x1D0);
    /// `$1D2`: Ultra-high-resolution sprite vertical stop.
    pub const SPRHSTOP: Self = Self(0x1D2);
    /// `$1D4`: Ultra-high-resolution bit-plane vertical start.
    pub const BPLHSTRT: Self = Self(0x1D4);
    /// `$1D6`: Ultra-high-resolution bit-plane vertical stop.
    pub const BPLHSTOP: Self = Self(0x1D6);
    /// `$1D8`: Dual-mode horizontal counter write.
    pub const HHPOSW: Self = Self(0x1D8);
    /// `$1DA`: Dual-mode horizontal counter read.
    pub const HHPOSR: Self = Self(0x1DA);
    /// `$1DC`: Beam counter control.
    pub const BEAMCON0: Self = Self(0x1DC);
    /// `$1DE`: Horizontal sync start.
    pub const HSSTRT: Self = Self(0x1DE);
    /// `$1E0`: Vertical sync start.
    pub const VSSTRT: Self = Self(0x1E0);
    /// `$1E2`: Horizontal position of vertical sync on the short field.
    pub const HCENTER: Self = Self(0x1E2);
    /// `$1E4`: Display window upper bits.
    pub const DIWHIGH: Self = Self(0x1E4);
    /// `$1E6`: Ultra-high-resolution bit-plane modulo.
    pub const BPLHMOD: Self = Self(0x1E6);
    /// `$1E8`: Ultra-high-resolution sprite pointer, high bits.
    pub const SPRHPTH: Self = Self(0x1E8);
    /// `$1EA`: Ultra-high-resolution sprite pointer, low 16 bits.
    pub const SPRHPTL: Self = Self(0x1EA);
    /// `$1EC`: Ultra-high-resolution bit-plane pointer, high bits.
    pub const BPLHPTH: Self = Self(0x1EC);
    /// `$1EE`: Ultra-high-resolution bit-plane pointer, low 16 bits.
    pub const BPLHPTL: Self = Self(0x1EE);
    /// `$1FC`: Fetch mode (bit-plane and sprite fetch width, scan doubling).
    pub const FMODE: Self = Self(0x1FC);
    /// `$1FE`: No register: the address used when no chip is selected.
    pub const NOOP: Self = Self(0x1FE);
}

/// One entry per even offset `$000..=$1FE`, indexed by `offset / 2`.
static MAP: [Info; 256] = [
    Info::new("BLTDDAT", Access::EarlyRead, Owners::ALICE, Revision::Ocs),
    Info::new("DMACONR", Access::Read, Owners::ALICE_PAULA, Revision::Ocs),
    Info::new("VPOSR", Access::Read, Owners::ALICE, Revision::Ocs),
    Info::new("VHPOSR", Access::Read, Owners::ALICE, Revision::Ocs),
    Info::new("DSKDATR", Access::EarlyRead, Owners::PAULA, Revision::Ocs),
    Info::new("JOY0DAT", Access::Read, Owners::LISA, Revision::Ocs),
    Info::new("JOY1DAT", Access::Read, Owners::LISA, Revision::Ocs),
    Info::new("CLXDAT", Access::Read, Owners::LISA, Revision::Ocs),
    Info::new("ADKCONR", Access::Read, Owners::PAULA, Revision::Ocs),
    Info::new("POT0DAT", Access::Read, Owners::PAULA, Revision::Ocs),
    Info::new("POT1DAT", Access::Read, Owners::PAULA, Revision::Ocs),
    Info::new("POTGOR", Access::Read, Owners::PAULA, Revision::Ocs),
    Info::new("SERDATR", Access::Read, Owners::PAULA, Revision::Ocs),
    Info::new("DSKBYTR", Access::Read, Owners::PAULA, Revision::Ocs),
    Info::new("INTENAR", Access::Read, Owners::PAULA, Revision::Ocs),
    Info::new("INTREQR", Access::Read, Owners::PAULA, Revision::Ocs),
    Info::new("DSKPTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("DSKPTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("DSKLEN", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("DSKDAT", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("REFPTR", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("VPOSW", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("VHPOSW", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("COPCON", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SERDAT", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("SERPER", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("POTGO", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("JOYTEST", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("STREQU", Access::Strobe, Owners::LISA, Revision::Ocs),
    Info::new("STRVBL", Access::Strobe, Owners::LISA, Revision::Ocs),
    Info::new("STRHOR", Access::Strobe, Owners::LISA_PAULA, Revision::Ocs),
    Info::new("STRLONG", Access::Strobe, Owners::LISA, Revision::Ocs),
    Info::new("BLTCON0", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTCON1", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTAFWM", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTALWM", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTCPTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTCPTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTBPTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTBPTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTAPTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTAPTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTDPTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTDPTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTSIZE", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTCON0L", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("BLTSIZV", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("BLTSIZH", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("BLTCMOD", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTBMOD", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTAMOD", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTDMOD", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::RESERVED,
    Info::RESERVED,
    Info::RESERVED,
    Info::RESERVED,
    Info::new("BLTCDAT", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTBDAT", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BLTADAT", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::RESERVED,
    Info::new("SPRHDAT", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("BPLHDAT", Access::Write, Owners::NONE, Revision::Aga),
    Info::new("LISAID", Access::Read, Owners::LISA, Revision::Ecs),
    Info::new("DSKSYNC", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("COP1LCH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("COP1LCL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("COP2LCH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("COP2LCL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("COPJMP1", Access::Strobe, Owners::ALICE, Revision::Ocs),
    Info::new("COPJMP2", Access::Strobe, Owners::ALICE, Revision::Ocs),
    Info::new("COPINS", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("DIWSTRT", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("DIWSTOP", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("DDFSTRT", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("DDFSTOP", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("DMACON", Access::Write, Owners::ALL, Revision::Ocs),
    Info::new("CLXCON", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("INTENA", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("INTREQ", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("ADKCON", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("AUD0LCH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("AUD0LCL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("AUD0LEN", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("AUD0PER", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("AUD0VOL", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("AUD0DAT", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::RESERVED,
    Info::RESERVED,
    Info::new("AUD1LCH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("AUD1LCL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("AUD1LEN", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("AUD1PER", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("AUD1VOL", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("AUD1DAT", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::RESERVED,
    Info::RESERVED,
    Info::new("AUD2LCH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("AUD2LCL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("AUD2LEN", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("AUD2PER", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("AUD2VOL", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("AUD2DAT", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::RESERVED,
    Info::RESERVED,
    Info::new("AUD3LCH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("AUD3LCL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("AUD3LEN", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("AUD3PER", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("AUD3VOL", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::new("AUD3DAT", Access::Write, Owners::PAULA, Revision::Ocs),
    Info::RESERVED,
    Info::RESERVED,
    Info::new("BPL1PTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BPL1PTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BPL2PTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BPL2PTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BPL3PTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BPL3PTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BPL4PTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BPL4PTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BPL5PTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BPL5PTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BPL6PTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BPL6PTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BPL7PTH", Access::Write, Owners::ALICE, Revision::Aga),
    Info::new("BPL7PTL", Access::Write, Owners::ALICE, Revision::Aga),
    Info::new("BPL8PTH", Access::Write, Owners::ALICE, Revision::Aga),
    Info::new("BPL8PTL", Access::Write, Owners::ALICE, Revision::Aga),
    Info::new("BPLCON0", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("BPLCON1", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("BPLCON2", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("BPLCON3", Access::Write, Owners::LISA, Revision::Ecs),
    Info::new("BPL1MOD", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BPL2MOD", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("BPLCON4", Access::Write, Owners::LISA, Revision::Aga),
    Info::new("CLXCON2", Access::Write, Owners::LISA, Revision::Aga),
    Info::new("BPL1DAT", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("BPL2DAT", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("BPL3DAT", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("BPL4DAT", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("BPL5DAT", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("BPL6DAT", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("BPL7DAT", Access::Write, Owners::LISA, Revision::Aga),
    Info::new("BPL8DAT", Access::Write, Owners::LISA, Revision::Aga),
    Info::new("SPR0PTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR0PTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR1PTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR1PTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR2PTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR2PTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR3PTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR3PTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR4PTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR4PTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR5PTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR5PTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR6PTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR6PTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR7PTH", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR7PTL", Access::Write, Owners::ALICE, Revision::Ocs),
    Info::new("SPR0POS", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR0CTL", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR0DATA", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("SPR0DATB", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("SPR1POS", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR1CTL", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR1DATA", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("SPR1DATB", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("SPR2POS", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR2CTL", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR2DATA", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("SPR2DATB", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("SPR3POS", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR3CTL", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR3DATA", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("SPR3DATB", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("SPR4POS", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR4CTL", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR4DATA", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("SPR4DATB", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("SPR5POS", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR5CTL", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR5DATA", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("SPR5DATB", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("SPR6POS", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR6CTL", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR6DATA", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("SPR6DATB", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("SPR7POS", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR7CTL", Access::Write, Owners::ALICE_LISA, Revision::Ocs),
    Info::new("SPR7DATA", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("SPR7DATB", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR00", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR01", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR02", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR03", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR04", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR05", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR06", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR07", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR08", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR09", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR10", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR11", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR12", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR13", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR14", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR15", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR16", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR17", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR18", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR19", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR20", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR21", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR22", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR23", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR24", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR25", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR26", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR27", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR28", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR29", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR30", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("COLOR31", Access::Write, Owners::LISA, Revision::Ocs),
    Info::new("HTOTAL", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("HSSTOP", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("HBSTRT", Access::Write, Owners::ALICE_LISA, Revision::Ecs),
    Info::new("HBSTOP", Access::Write, Owners::ALICE_LISA, Revision::Ecs),
    Info::new("VTOTAL", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("VSSTOP", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("VBSTRT", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("VBSTOP", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("SPRHSTRT", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("SPRHSTOP", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("BPLHSTRT", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("BPLHSTOP", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("HHPOSW", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("HHPOSR", Access::Read, Owners::ALICE, Revision::Ecs),
    Info::new("BEAMCON0", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("HSSTRT", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("VSSTRT", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("HCENTER", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("DIWHIGH", Access::Write, Owners::ALICE_LISA, Revision::Ecs),
    Info::new("BPLHMOD", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("SPRHPTH", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("SPRHPTL", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("BPLHPTH", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::new("BPLHPTL", Access::Write, Owners::ALICE, Revision::Ecs),
    Info::RESERVED,
    Info::RESERVED,
    Info::RESERVED,
    Info::RESERVED,
    Info::RESERVED,
    Info::RESERVED,
    Info::new("FMODE", Access::Write, Owners::ALICE_LISA, Revision::Aga),
    Info::new("NOOP", Access::Write, Owners::NONE, Revision::Ocs),
];
