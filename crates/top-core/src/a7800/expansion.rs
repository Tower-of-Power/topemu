// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 High Score Cartridge (HSC, CX78HSC) and XM expansion module
//! (S-A78-XM, issue #594).
//!
//! # Overview
//!
//! Both devices sit in the cartridge slot and carry a second slot for a game
//! cartridge; neither uses the side expansion connector \[1]\[5] (XM `plan` in
//! [`Confidence`](#confidence-and-evidence)). Only one of them is in the console
//! slot at a time in the implemented profile; the XM embeds its own HSC.
//!
//! - **HSC:** 4 KiB ROM and 2 KiB battery-backed SRAM in front of a
//!   pass-through slot.
//! - **XM:** 128 KiB banked RAM, one POKEY, one YM2151, an embedded HSC and
//!   five control registers, in front of a pass-through slot. It never shipped
//!   as a mass product and the references disagree about its registers.
//!
//! The POKEY is specified in `top-pokey` (issue #457) and the YM2151 in
//! `top-ym2151` (issue #598). This header covers only their wiring.
//!
//! ## Confidence and evidence
//!
//! Every claim carries a confidence level and an evidence grade.
//!
//! - **Confidence:** `high`, `medium`, `low`.
//! - **Evidence:** `consensus` (independent references agree), `A7800`
//!   (single-source A7800 \[1]\[2]\[3]), `MAME` \[5]\[6], `js7800` \[7]\[8],
//!   `plan` (the issue's research requirement), `inference` (our reading of how
//!   the bus must behave; no source states it). No claim here has a period
//!   document or a hardware measurement behind it: the public 7800 Software
//!   Guide page \[9] contains no HSC or XM text.
//!
//! js7800's XM file repeats A7800's register comment \[7], so agreement between
//! those two is **not** independent consensus and is graded `A7800`.
//! `ProSystem` \[10] implements neither device.
//!
//! ## Revisions
//!
//! | Model | Registers | RAM window | Sound | HSC | Status here |
//! |---|---|---|---|---|---|
//! | `XBoarD` \[5] | one at `$0470–$047F` | 16 KiB at `$4000` | POKEY | no | not implemented |
//! | XM, older model (MAME) \[5] | same register, `$84` latches FM | 16 KiB at `$4000` | POKEY, YM2151 | ROM + SRAM | divergence only |
//! | XM (A7800) \[1] | five: `$0470/1/2/8/C` | two 8 KiB or 48 KiB flat | POKEY, YM2151 | gated ROM, ungated SRAM | **implemented profile** |
//!
//! `XBoarD` is a board fitted in place of MARIA, which MAME models as a
//! pass-through cartridge \[5] (`xboard.cpp:7–13`). js7800 also ships an
//! older one-register file (`ExpansionModule.js`) whose RAM size is the only
//! thing its machine loop still takes from it \[8]; it is ignored here.
//!
//! # Register and bus map
//!
//! ## HSC
//!
//! ```text
//! Range         R/W  Target                      Conf/evidence
//! $1000–$17FF   RW   2 KiB SRAM (battery)        high consensus
//! $3000–$3FFF   R    4 KiB HSC ROM               high consensus
//! $3000–$3FFF   W    ignored                     medium A7800
//! elsewhere     RW   passed to the game cart     high consensus
//! ```
//!
//! `$1800–$1FFF` is console RAM, so neither window is mirrored \[6].
//!
//! ## XM, implemented profile
//!
//! ```text
//! Range         R/W  Target                                     Gate
//! $0450–$045F   RW   POKEY, register = address bits 3–0         CNTRL1 d4
//! $0460         W    YM2151 address port (A0 = 0)               CNTRL1 d7
//! $0461         W    YM2151 data port (A0 = 1)                  CNTRL1 d7
//! $0461         R    YM2151 status                              CNTRL1 d7
//! $0470         W    CNTRL1                                     always
//! $0471         W    CNTRL4                                     always
//! $0472         W    CNTRL5                                     always
//! $0478         W    CNTRL2 (CPU RAM pages)                     always
//! $047C         W    CNTRL3 (MARIA RAM pages)                   always
//! $1000–$17FF   RW   embedded HSC SRAM                          always
//! $3000–$3FFF   R    embedded HSC ROM, else $FF                 CNTRL1 d3
//! $3000–$3FFF   W    ignored                                    -
//! $4000–$5FFF   RW   RAM page window 0, else game cart          CNTRL1 d5
//! $6000–$7FFF   RW   RAM page window 1, else game cart          CNTRL1 d6
//! $4000–$FFFF   RW   48 KiB flat RAM                            CNTRL5 d0
//! $8000–$FFFF   RW   game cart (when not in flat mode)          -
//! ```
//!
//! All rows are `medium A7800` \[1]\[2] unless a quirk below says otherwise.
//! Reads of any other address in `$0400–$047F`, of a disabled chip, of any
//! `$047x` register and of `$0460` return `$FF`; writes there other than the
//! five registers are ignored (`A7800`; `$0460` reading `$FF` matches the
//! A7800 YM2151 core \[11]).
//!
//! ### CNTRL1 (`$0470`)
//!
//! | Bit | Meaning in the source comment | Effect in the profile |
//! |---|---|---|
//! | 0 | "ROF lo" | ORs address bit 8 into window 0 **reads** (quirk 9) |
//! | 1 | "ROF hi" | ORs address bit 8 into window 1 **reads** (quirk 9) |
//! | 2 | 0 = BIOS, 1 = top slot | stored, no effect (U-1850) |
//! | 3 | HSC ROM on | gates `$3000–$3FFF` |
//! | 4 | POKEY on | gates `$0450–$045F` |
//! | 5 | window 0 on | gates `$4000–$5FFF` RAM |
//! | 6 | window 1 on | gates `$6000–$7FFF` RAM |
//! | 7 | YM2151 on | gates `$0460–$0461` |
//!
//! ### CNTRL2 (`$0478`) and CNTRL3 (`$047C`)
//!
//! Low nibble: 8 KiB page (0–15) for window 0. High nibble: page for window 1.
//! A RAM byte is `page * $2000 + (address & $1FFF)`, which reaches all 128 KiB.
//! CNTRL2 serves CPU accesses; CNTRL3 serves MARIA DMA reads.
//!
//! ### CNTRL4 (`$0471`)
//!
//! d0 "PIA on", d1–d3 "flash bank lo", d4–d6 "flash bank hi", d7 "top slot
//! lock". Stored, no effect (U-1850).
//!
//! ### CNTRL5 (`$0472`)
//!
//! | Bit | Source comment | Effect in the profile |
//! |---|---|---|
//! | 0 | 48 KiB RAM enable | flat RAM at `$4000–$FFFF` |
//! | 1 | RAM `WE#` disabled | drops **all** `$4000–$FFFF` writes (quirk 11) |
//! | 2 | BIOS enabled (test mode) | stored, no effect |
//! | 3 | lock POKEY enable | stored, no effect |
//! | 4 | lock HSC enable | stored, no effect |
//! | 5 | PAL (1) / NTSC (0) HSC | stored, no effect |
//!
//! Bits 2–5 exist only as comments; no reference acts on them (U-1850).
//!
//! # Behaviour and quirks
//!
//! 1. **HSC SRAM is one shared store.** All games use the same 2 KiB, the way
//!    Mega CD BRAM and the NGCD memory card work. It is kept per profile, not
//!    per title (`high plan`). The XM's embedded HSC uses the **same** store as
//!    the stand-alone HSC (`medium inference`: the XM stands in for the HSC).
//!    A never-written store reads `$FF` in every byte
//!    (`medium A7800` \[3] `a78_slot.cpp:526–529`). A store that was never
//!    loaded must not be written back over an existing one (`high inference`;
//!    A7800 carries a note about that hazard, \[1] `xm.cpp:163–165`).
//! 2. **HSC ROM is user media.** It is 4 KiB, SHA-1
//!    `a3af676991391a6dd716c79022d4947206b78164`
//!    (`high consensus` \[3]\[6] software lists). It is never bundled. Without
//!    it the HSC cannot be attached; the XM still works with `$3000–$3FFF`
//!    reading `$FF` (`medium inference`).
//! 3. **HSC pass-through.** Every range the HSC does not decode, including
//!    `$0400–$047F` and `$4000–$FFFF`, reaches the game cartridge unchanged
//!    (`high consensus` \[1]\[5] `hiscore.cpp`), `$4000+` writes included. The
//!    profile also passes `$0800–$0FFF` (`medium inference`: A7800 installs
//!    that handler by the outer cartridge type only \[2], so it loses it).
//! 4. **HSC and PAL.** js7800 loads the HSC for NTSC only \[12]; A7800 and MAME
//!    attach it in either region. The profile allows it in either region and
//!    keeps one store (`low A7800`, U-1851).
//! 5. **HSC against `BankSet` 52 KiB.** Those carts put ROM, with a separate
//!    MARIA view, at `$3000–$3FFF` \[13]. With a HSC in front, the HSC ROM wins
//!    for CPU and MARIA alike and the cart's `$3000` page is hidden
//!    (`low A7800`: its outer HSC type has no `$3000` forwarding, \[1]\[4]).
//!    Real hardware may instead contend on the bus (U-1849).
//! 6. **XM shadows `$0400–$047F`.** The game cart sees nothing there, so a cart
//!    POKEY at `$0450` is hidden even while the XM POKEY is off
//!    (`low A7800` \[1] `xm.cpp:185–212`). MAME forwards `$0460–$046F` to the
//!    cart's `$0450` POKEY as a second chip \[5], and js7800 lets a cart
//!    POKEY answer while the XM POKEY is off \[7]; see U-1848.
//! 7. **XM and `$3000–$3FFF`.** The XM owns the range whether or not its HSC
//!    ROM is on: with CNTRL1 d3 clear it reads `$FF`, not the game cart. So a
//!    52 KiB `BankSet` cart does not work under an XM (`low A7800`, U-1849).
//!    The SRAM stays readable and writable with d3 clear
//!    (`low A7800`, `xm.cpp:167–175`; MAME agrees it is ungated \[5]).
//! 8. **Window priority.** For `$4000–$FFFF` the order is: BIOS at
//!    `$C000–$FFFF` while the console has it mapped (reads only) \[14]; then
//!    the XM `WE#` bit (writes only); then 48 KiB flat mode; then an enabled
//!    8 KiB window; then the game cart. Disabled windows pass through
//!    (`medium A7800` \[1] `xm.cpp:119–160`).
//! 9. **"ROF" bits.** With d0 (d1) set, a window 0 (window 1) read uses
//!    `offset | $100`, so reads where address bit 8 is clear return the byte
//!    256 above. Writes are unaffected (`low A7800` \[1] `xm.cpp:123–135`;
//!    js7800 repeats it \[7]). The purpose is unknown (U-1850).
//! 10. **MARIA uses CNTRL3.** DMA reads of a window take the CNTRL3 page; CPU
//!     reads and **all** writes take CNTRL2 (`medium A7800` \[1]\[2]
//!     `a7800.cpp:481–486`). Flat mode has no paging. MAME's older model has
//!     one bank for both \[5].
//! 11. **Write protect.** CNTRL5 d1 drops every write to `$4000–$FFFF`,
//!     including game-cart bankswitch and cart RAM writes, even in windows the
//!     XM has not enabled (`low A7800` \[1] `xm.cpp:144–160`). js7800 instead
//!     stops **reading** XM RAM when the bit is set (those reads return 0) and ignores it for writes
//!     \[7]. The profile follows A7800 (U-1851).
//! 12. **Flat mode.** RAM offset is `address - $4000` (0–`$BFFF`), so it
//!     aliases pages 0–5 and the game cart is invisible at `$4000–$FFFF`
//!     except for the BIOS overlay case above (`medium A7800`). js7800 limits
//!     it to `$4000–$7FFF` \[7]\[8].
//! 13. **Reset.** All five registers are 0 after power-on: every chip, window
//!     and the HSC ROM are off (`medium consensus` \[1]\[5]). Software must
//!     write CNTRL1 before it finds the HSC (`medium A7800`). The cartridge
//!     slot has no reset line that the console's Reset switch drives, so the
//!     switch changes nothing in the XM (`medium inference`).
//! 14. **Durability.** Only the 2 KiB HSC SRAM survives power-off. The 128 KiB
//!     XM RAM is volatile: A7800 and MAME battery-save only the 2 KiB region
//!     (`medium consensus` \[3]\[6]; `plan`). Registers, RAM and chip state are
//!     savestate state only. RAM is all zero after power-on in the profile
//!     (`low A7800`, U-1852).
//! 15. **Clocks.** The YM2151 has its own crystal, nominal 3,579,545 Hz
//!     (`315/88 MHz`) on **both** NTSC and PAL consoles
//!     (`medium plan`; A7800 uses 2 × 1,789,772 Hz regardless of region \[1]
//!     `xm.cpp:110`). On NTSC that equals master/4 nominally; on PAL (master/4
//!     would be 3,546,894 Hz) it does not, so it needs its own rational time
//!     accumulator. The XM POKEY is also fixed, at half the crystal,
//!     1,789,772.7 Hz, on both (`low A7800` `xm.cpp:107`). MAME derives both
//!     from the console clock \[5] (U-1848).
//! 16. **Audio.** Both chips feed one mono output at unit gain each, the YM2151
//!     left and right summed (`low A7800` \[1] `xm.cpp:105–111`). Level against
//!     TIA is unknown (U-1853). The mixing stage belongs to issue #585.
//! 17. **Interrupts.** No reference connects the YM2151 or POKEY IRQ, nor the
//!     YM2151 CT outputs, to the console; software polls `$0461`
//!     (`low consensus` by omission \[1]\[5], U-1853). FM detection code relies
//!     on a YM2151 timer flag appearing in that status after the programmed
//!     period \[7]; a correct chip timer (#598) provides it and no hack is
//!     needed (`medium inference`).
//!
//! # Selecting the devices
//!
//! The `.a78` header hints at them: byte 58 bit 0 asks for the HSC
//! (`high consensus` \[3]\[12]); XM is asked for by a non-zero byte 63
//! \[3] or, in js7800, by byte 63 bit 0 or byte 53 bit 3 (YM2151) \[12]. The
//! header parser is the cartridge specification's; these are hints, and the
//! user's choice of device overrides them.
//!
//! # Known unknowns
//!
//! - [U-1848](../../../../docs/unknowns/U-1848-a78-xm-revision-and-clocks.md):
//!   which register map and clocks a real XM has.
//! - [U-1849](../../../../docs/unknowns/U-1849-a78-hsc-bankset-conflict.md):
//!   `$3000` bus behaviour with `BankSet` carts.
//! - [U-1850](../../../../docs/unknowns/U-1850-a78-xm-undocumented-bits.md):
//!   inert control bits and "ROF".
//! - [U-1851](../../../../docs/unknowns/U-1851-a78-xm-write-protect-and-pal-hsc.md):
//!   write protect, and the HSC on PAL consoles.
//! - [U-1852](../../../../docs/unknowns/U-1852-a78-xm-ram-power-on.md):
//!   XM RAM contents at power-on and retention.
//! - [U-1853](../../../../docs/unknowns/U-1853-a78-xm-audio-and-irq.md):
//!   audio levels and interrupt wiring.
//!
//! # Tests the implementation needs
//!
//! Synthetic ROMs only: register decode and `$FF` reads; each enable bit; CPU
//! page against MARIA page; the read-only ROF offset; write protect; flat mode;
//! HSC SRAM shared across two titles and across HSC and XM; SRAM surviving a
//! power cycle while XM RAM does not; YM2151 rate on a PAL composition.
//!
//! # References
//!
//! Paths are relative to each repository at the pinned commit.
//!
//! - A7800: `github.com/7800-devtools/a7800` at
//!   `4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2`, directory `src/`.
//!   - \[1] `devices/bus/a7800/xm.cpp:4–212`, `hiscore.cpp:30–72`.
//!   - \[2] `mame/drivers/a7800.cpp:481–486` (DMA flag), `1143–1146`,
//!     `1178–1184` (handlers).
//!   - \[3] `devices/bus/a7800/a78_slot.cpp:498–546`;
//!     `hash/a7800.xml` (`hiscore` entry).
//!   - \[4] `devices/bus/a7800/a78_slot.cpp:708–760` (slot dispatch).
//!   - \[11] `devices/sound/ym2151.cpp:1676–1685`.
//!   - \[13] `devices/bus/a7800/bankset.cpp:548–594`.
//!   - \[14] `mame/drivers/a7800.cpp:491–520`.
//! - MAME: `github.com/mamedev/mame` at
//!   `492ba87b59b1c76884736f05c209c36cf4d59270`.
//!   - \[5] `src/devices/bus/a7800/xboard.cpp:5–231`, `hiscore.cpp:40–73`.
//!   - \[6] `src/mame/atari/a7800.cpp:338`, `1367–1390`;
//!     `src/devices/bus/a7800/a78_slot.cpp:458–462`;
//!     `hash/a7800.xml:2879–2925`.
//! - js7800: `github.com/raz0red/js7800` at
//!   `2c1b91468a63dc56b6a2350c5dd3e585ed10dffe`, directory
//!   `src/js/prosystem/`.
//!   - \[7] `Xm.js:2–225`; `Memory.js:217–222`, `355–362`.
//!   - \[8] `ExpansionModule.js`; `ProSystem.js:39`, `571`.
//!   - \[12] `Cartridge.js:333–334`, `921–970`.
//! - \[9] `7800.8bitdev.org/index.php/7800_Software_Guide`, wiki revision 1355.
//! - \[10] `ProSystem` (`github.com/libretro/prosystem-libretro`) at
//!   `8a88014287c7a01cd568067e5a557d0a2b2a051f`: no HSC or XM code in `core/`.

use alloc::boxed::Box;
use top_cart::a7800::Firmware;
use top_pokey::{AudioOutput, Pokey, PokeyState};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful};
use top_ym2151::Ym2151;

use super::{A7800, BusMaster, PowerOnError, System};

pub(super) const HSC_PATH: [u8; 4] = [7, 0, 0, 0];
const SRAM_LEN: usize = 2048;

/// Launch media for the High Score Cartridge.
#[derive(Clone, Copy, Debug, Default)]
pub struct HscMedia<'a> {
    pub rom: Option<&'a [u8]>,
    pub sram: Option<&'a [u8]>,
}

pub(super) struct HighScore {
    rom: Option<Box<[u8]>>,
    pub(super) sram: MemBlock,
}

impl HighScore {
    pub(super) fn new(media: HscMedia<'_>, required: bool) -> Result<Self, PowerOnError> {
        if let Some(rom) = media.rom {
            if !Firmware::HighScore.matches(rom) {
                return Err(PowerOnError::HscRomWrong);
            }
        } else if required {
            return Err(PowerOnError::HscRomMissing);
        }
        Self::with_sram(media)
    }

    // The production path validates firmware in new(); synthetic fixtures
    // use this constructor with their own ROM.
    pub(super) fn with_sram(media: HscMedia<'_>) -> Result<Self, PowerOnError> {
        let bytes = media.sram.unwrap_or(&[0xff; SRAM_LEN]);
        if bytes.len() != SRAM_LEN {
            return Err(PowerOnError::HscSramSize(bytes.len()));
        }
        let mut sram = MemBlock::new(
            MemId {
                path: HSC_PATH,
                key: 1,
            },
            MemClass::Durable,
            SRAM_LEN,
        );
        assert!(sram.write(0, bytes));
        Ok(Self {
            rom: media.rom.map(Box::from),
            sram,
        })
    }

    pub(super) fn rom(&self) -> Option<&[u8]> {
        self.rom.as_deref()
    }

    pub(super) fn read_sram(&self, address: u16) -> u8 {
        self.sram.bytes()[usize::from(address & 0x07ff)]
    }

    pub(super) fn read_rom(&self, address: u16) -> u8 {
        self.rom()
            .map_or(0xff, |rom| rom[usize::from(address & 0x0fff)])
    }

    pub(super) fn write_sram(&mut self, address: u16, data: u8) {
        assert!(self.sram.set(usize::from(address & 0x07ff), data));
    }

    pub(super) fn read(&self, address: u16) -> Option<u8> {
        match address {
            0x1000..=0x17ff => Some(self.read_sram(address)),
            0x3000..=0x3fff => Some(self.read_rom(address)),
            _ => None,
        }
    }

    pub(super) fn write(&mut self, address: u16, data: u8) -> bool {
        match address {
            0x1000..=0x17ff => self.write_sram(address, data),
            0x3000..=0x3fff => {}
            _ => return false,
        }
        true
    }
}

pub(super) const XM_PATH: [u8; 4] = [7, 2, 0, 0];
const PAGE: usize = 0x2000;
const CRYSTAL_NUMERATOR: u128 = 315_000_000;
const CRYSTAL_DENOMINATOR: u128 = 88;

pub(super) struct Xm {
    controls: [u8; 5],
    pub(super) ram: MemBlock,
    pokey: Pokey,
    ym: Ym2151,
    stereo: [i16; 2],
}

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct XmState {
    #[id(1)]
    controls: [u8; 5],
    #[id(2)]
    pokey: PokeyState,
    #[id(3)]
    ym: Ym2151,
    #[id(4)]
    stereo: [i16; 2],
}

impl Xm {
    pub(super) fn new() -> Self {
        Self {
            controls: [0; 5],
            ram: MemBlock::new(
                MemId {
                    path: XM_PATH,
                    key: 1,
                },
                MemClass::Volatile,
                PAGE * 16,
            ),
            pokey: Pokey::new(),
            ym: Ym2151::default(),
            stereo: [0; 2],
        }
    }

    fn ram_offset(&self, address: u16, master: BusMaster, read: bool) -> Option<usize> {
        let [enable, cpu, maria, _, mode] = self.controls;
        if address < 0x4000 {
            return None;
        }
        if mode & 1 != 0 {
            return Some(usize::from(address - 0x4000));
        }
        let window = match address {
            0x4000..=0x5fff if enable & 0x20 != 0 => 0,
            0x6000..=0x7fff if enable & 0x40 != 0 => 1,
            _ => return None,
        };
        let pages = if read && matches!(master, BusMaster::Maria) {
            maria
        } else {
            cpu
        };
        let page = usize::from((pages >> (window * 4)) & 15);
        let rof = if read && enable & (1 << window) != 0 {
            0x100
        } else {
            0
        };
        Some(page * PAGE + (usize::from(address & 0x1fff) | rof))
    }

    pub(super) fn read(&self, hsc: &HighScore, address: u16, master: BusMaster) -> Option<u8> {
        let enable = self.controls[0];
        Some(match address {
            0x0450..=0x045f if enable & 0x10 != 0 => self.pokey.read(address.to_le_bytes()[0] & 15),
            0x0461 if enable & 0x80 != 0 => self.ym.read(1),
            0x1000..=0x17ff => hsc.read_sram(address),
            0x3000..=0x3fff if enable & 8 != 0 => hsc.read_rom(address),
            0x0400..=0x047f | 0x3000..=0x3fff => 0xff,
            _ => self.ram.bytes()[self.ram_offset(address, master, true)?],
        })
    }

    pub(super) fn write(&mut self, hsc: &mut HighScore, address: u16, data: u8) -> bool {
        let enable = self.controls[0];
        match address {
            0x0450..=0x045f if enable & 0x10 != 0 => {
                self.pokey.write(address.to_le_bytes()[0] & 15, data);
            }
            0x0460..=0x0461 if enable & 0x80 != 0 => {
                self.ym.write(address.to_le_bytes()[0] & 1, data);
            }
            0x0470 => self.controls[0] = data,
            0x0478 => self.controls[1] = data,
            0x047c => self.controls[2] = data,
            0x0471 => self.controls[3] = data,
            0x0472 => self.controls[4] = data,
            0x1000..=0x17ff => hsc.write_sram(address, data),
            0x0400..=0x047f | 0x3000..=0x3fff => {}
            0x4000..=0xffff if self.controls[4] & 2 != 0 => {}
            _ => {
                let Some(offset) = self.ram_offset(address, BusMaster::Sally, false) else {
                    return false;
                };
                assert!(self.ram.set(offset, data));
            }
        }
        true
    }

    pub(super) fn next_edge(&self, hz: u64) -> u64 {
        // Each crystal edge advances one POKEY half-clock. Its saved edge
        // count retains the exact oscillator phase on both timebases.
        let edge = (u128::from(self.pokey.half_clock()) + 1) * u128::from(hz) * CRYSTAL_DENOMINATOR;
        u64::try_from(edge.div_ceil(CRYSTAL_NUMERATOR)).unwrap_or(u64::MAX)
    }

    pub(super) fn clock(
        &mut self,
        mask: Option<u8>,
        output: &mut Option<&mut dyn top_bus::av::FrameSink>,
    ) {
        self.pokey.clock_half(|_| (false, false));
        if let (Some(mask @ 1..=254), Some(output)) = (mask, output.as_deref_mut()) {
            self.ym
                .advance_with_listening(1, mask, |sample, listening| {
                    self.stereo = sample;
                    output.a7800_hold_listening_ym(listening);
                });
        } else {
            self.ym.advance(1, |sample| self.stereo = sample);
        }
    }

    pub(super) fn listening_level(&self, pokey: u16, ym: u8, held: Option<[i16; 2]>) -> i32 {
        let [left, right] = match ym {
            0 => [0; 2],
            u8::MAX => self.stereo,
            _ => held.unwrap_or_default(),
        };
        i32::from(left) + i32::from(right) - i32::from(self.pokey.audio().mixed_with_mask(pokey))
    }

    pub(super) fn level(&self) -> i32 {
        i32::from(self.stereo[0]) + i32::from(self.stereo[1]) - i32::from(self.pokey.audio().mixed)
    }

    pub(super) fn snapshot(&self) -> XmState {
        let mut pokey = PokeyState::default();
        self.pokey.save_scalars(&mut pokey);
        XmState {
            controls: self.controls,
            pokey,
            ym: self.ym,
            stereo: self.stereo,
        }
    }

    pub(super) fn restore(&mut self, state: &XmState) {
        self.controls = state.controls;
        self.pokey.load_scalars(&state.pokey);
        self.ym = state.ym;
        self.stereo = state.stereo;
    }
}

impl XmState {
    pub(super) fn validate(&self) -> Result<(), StateError> {
        Pokey::validate(&self.pokey, &())?;
        if !self.ym.valid() {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    pub(super) fn valid_clock(&self, hz: u64, consumed_through: u64) -> bool {
        let mut pokey = Pokey::new();
        pokey.load_scalars(&self.pokey);
        let expected = u128::from(consumed_through.saturating_sub(1)) * CRYSTAL_NUMERATOR
            / (u128::from(hz) * CRYSTAL_DENOMINATOR);
        u128::from(pokey.half_clock()) == expected
            && u64::from(self.ym.frame_phase())
                == pokey.half_clock() % u64::from(top_ym2151::CLOCKS_PER_FRAME)
    }
}

impl System<A7800> {
    /// Inspect one physical 8 KiB XM RAM page, independent of window decode.
    #[must_use]
    pub fn a7800_xm_ram_page(&self, page: u8) -> Option<&[u8]> {
        let start = usize::from(page) * PAGE;
        self.machine
            .sys
            .bus
            .xm
            .as_ref()?
            .ram
            .bytes()
            .get(start..start + PAGE)
    }

    /// Inspect both XM RAM page selectors in low-window, high-window order.
    #[must_use]
    pub fn a7800_xm_ram_pages(&self, master: BusMaster) -> Option<[u8; 2]> {
        let controls = &self.machine.sys.bus.xm.as_ref()?.controls;
        let pages = controls[if matches!(master, BusMaster::Maria) {
            2
        } else {
            1
        }];
        Some([pages & 15, pages >> 4])
    }

    /// Inspect the installed XM's YM2151 without performing a bus access.
    #[must_use]
    pub fn a7800_xm_ym2151(&self) -> Option<&Ym2151> {
        self.machine.sys.bus.xm.as_ref().map(|xm| &xm.ym)
    }

    /// Inspect the held YM2151 stereo frame, before the board sums its lanes.
    #[must_use]
    pub fn a7800_xm_ym2151_audio(&self) -> Option<[i16; 2]> {
        self.machine.sys.bus.xm.as_ref().map(|xm| xm.stereo)
    }

    /// Inspect the fitted XM POKEY and its fixed input clock in millihertz.
    #[must_use]
    pub fn a7800_xm_pokey_debug(&self) -> Option<(top_pokey::DebugView, u64)> {
        let xm = self.machine.sys.bus.xm.as_ref()?;
        // Each crystal edge advances half a POKEY input clock.
        let rate = CRYSTAL_NUMERATOR * 1000 / (2 * CRYSTAL_DENOMINATOR);
        Some((xm.pokey.debug_view(), u64::try_from(rate).ok()?))
    }

    /// Inspect the XM POKEY's channel and pin levels.
    #[must_use]
    pub fn a7800_xm_pokey_audio(&self) -> Option<AudioOutput> {
        self.machine.sys.bus.xm.as_ref().map(|xm| xm.pokey.audio())
    }
}
