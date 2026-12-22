// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 cartridge images (S-A78-CART)
//!
//! **Used in** Atari 7800 NTSC and PAL loaders. The A78 envelope is used by
//! emulators, development tools and flash cartridges. A raw dump has no envelope.
//!
//! ## Overview
//!
//! The fixed-size A78 envelope describes a ROM's intended cartridge, peripherals
//! and TV profile. Decode it into claims and resolve those claims to the board
//! configuration used by `top-core/src/a7800/cart`. The loader also accepts raw ROMs
//! whose identity or explicit configuration supplies the required board facts.
//! Confidence below distinguishes format documentation, emulator behavior,
//! measurements on media and TopEmu policy. \[1\]\[2\]\[3\]
//!
//! ## Header map
//!
//! Offsets are zero-based, inclusive and hexadecimal. Multi-byte integers are
//! unsigned big-endian. Bit 0 is the least significant bit. Format documentation
//! (single-source, pinned producer and published format). \[1\]\[2\]
//!
//! | Offset | Field | Meaning |
//! |---|---|---|
//! | `00` | Version | Major version 1, 2, 3 or 4 |
//! | `01–10` | Magic and padding | Nine ASCII bytes `ATARI7800` at `01–09`. Pad the remainder with spaces or NULs |
//! | `11–30` | Title | 32 display bytes, space- or NUL-padded. Title decoding has no effect on identity or board selection |
//! | `31–34` | Length | Count of payload bytes, excluding the 128-byte envelope |
//! | `35–36` | Legacy hardware | Cartridge bitmask, v1–v3 selection and optional v4 compatibility data |
//! | `37`, `38` | Controllers | Separate codes for ports 1 and 2, listed below |
//! | `39` | TV | Bit 0 PAL (clear NTSC), bit 1 composite presentation hint, bit 2 image supports multiple regions |
//! | `3a` | Save support | Bit 0 HSC, bit 1 SaveKey/AtariVox. These are independent capabilities |
//! | `3b–3d` | Reserved | No assigned behavior |
//! | `3e` | Legacy IRQ | v3 extension. Bits 0–4 route `$4000` POKEY, `$0450` POKEY, `$0440` POKEY, YM2151 and `$0800` POKEY, respectively |
//! | `3f` | Pass-through | Bit 0 requests XM |
//! | `40` | v4 mapper | 0 linear, 1 SuperGame, 2 Activision, 3 Absolute, 4 Souper |
//! | `41` | v4 mapper options | Below |
//! | `42–43` | v4 audio | Bits 0–2 POKEY selection (0 absent, 1 `$0440`, 2 `$0450`, 3 both, 4 `$0800`, 5 `$4000`). Bits 3, 4 and 5 request YM2151 at `$0460`, COVOX at `$0430` and ADPCM at `$0420` |
//! | `44–45` | v4 IRQ | Bit 0 POKEY 1 (`$0450`, `$0800` or `$4000`), bit 1 POKEY 2 (`$0440`, including a lone device), bit 2 YM2151 |
//! | `46–63` | Reserved | No assigned behavior |
//! | `64–7f` | End marker | ASCII `ACTUAL CART DATA STARTS HERE`. Advisory on read |
//! | `80` onward | Payload | Exactly the declared byte count |
//!
//! **Controller codes.** `0` none, `1` 7800 two-button controller, `2` light gun,
//! `3` paddles, `4` trackball, `5` 2600 joystick, `6` driving controller,
//! `7` 2600 keypad, `8` ST mouse, `9` Amiga mouse, `10` AtariVox/SaveKey,
//! `11` SNES2Atari, `12` Mega7800. \[1\]\[2\]
//!
//! **Legacy hardware word.** Bits `0–7`, in order, describe POKEY at `$4000`,
//! SuperGame, ordinary RAM at `$4000`, an extra ROM bank there (EXROM), the
//! penultimate ROM bank there (EXFIX), latch-banked RAM (EXRAM/X2), POKEY at
//! `$0450`, and A8-mirrored RAM. Bits `8–15` describe Activision, Absolute,
//! POKEY at `$0440`, YM2151 at `$0460–$0461`, Souper, BankSet, HALT-selected
//! RAM (EXRAM/M2), and POKEY at `$0800`. Treat EXRAM/X2 as the full RAM
//! option whether or not legacy bit 2 duplicates it. \[1\]\[2\]
//!
//! **v4 mapper options.** Linear uses bits 0–1 for the `$4000` window:
//! 0 empty, 1 ordinary 16 KiB RAM, 2 8 KiB EXRAM/A8, 3 32 KiB EXRAM/M2.
//! SuperGame uses bits 0–2 and adds 4 EXROM, 5 EXFIX and 6 32 KiB EXRAM/X2.
//! Bit 7 means BankSet on linear and SuperGame. Other mapper/option encodings,
//! including option 7 on SuperGame, have no assignment in this revision.
//! The documented v3/v4 fields have no defined battery flag or 8 KiB high-half RAM selector.
//! Battery backing, physical capacity and wiring must remain separate board
//! facts (U-1828, U-1832). The save-support byte describes external devices.
//! \[1\]\[2\]
//!
//! ## Behavior and quirks
//!
//! 1. **Recognition and bounds.** Match exactly the nine ASCII magic bytes
//!    at offset 1. Treat the rest of the magic field, title and end marker
//!    as advisory on input. Once recognized, require a full 128-byte header
//!    and positive declared length no greater than the available bytes,
//!    before allocating or decoding the board. A recognized short image,
//!    zero length or overdeclared length is malformed. A7800 clamps an
//!    overdeclared length. TopEmu rejects it to avoid assigning a truncated
//!    image a new payload identity. A valid shorter declaration leaves
//!    trailing data out of both mapping and hashes. For a known format with
//!    separately described trailer data, retain it as separate media
//!    metadata. An unidentified trailer is ignored with a diagnostic.
//!    Magic and bounded reads have single-source evidence (A7800).
//!    Truncation and trailers follow TopEmu policy. \[2\]\[3\]\[4\]
//! 2. **Version precedence.** v1, v2 and v3 share the legacy layout above.
//!    Decode extensions in the legacy mapper word as present, even on early
//!    version stamps (the sampled Bentley Bear v1 file sets POKEY at `$0450`).
//!    Ignore bytes `40–63` in v1–v3 and do not infer IRQ from the reserved
//!    byte `3e` of v1/v2. In v4 take mapper, options, audio and IRQ solely from
//!    `40–45`, including zeros. The legacy fields can disagree or read
//!    `$ffff` for the older mapper bits when a producer emits v4-only
//!    metadata. The title, controllers, TV, external save and XM fields
//!    remain common. An unknown major version is recognized A78 with an
//!    unsupported format. Evidence comes from the format documentation,
//!    the pinned writer and measured corpus headers. A7800 v5.2 uses legacy mapper
//!    bytes even for v4. The v4 producer contract takes precedence here.
//!    \[1\]\[2\]\[3\]\[6\]
//! 3. **Validate the effective fields.** Preserve reserved data for diagnostics
//!    without assigning behavior. Conflicting active legacy mappers or two
//!    devices driving the same window, IRQ from an absent device, and a ROM
//!    shape impossible for the declared board are malformed metadata. A
//!    recognized feature with no implementation (for example COVOX or
//!    ADPCM), or an unknown value in an active selector, yields an
//!    unsupported-hardware result preserving the original values. An expansion
//!    request remains explicit. Legacy YM2151 requests the modeled XM audio
//!    path, as in js7800. Preserve the requested mapper and devices even
//!    when they cannot be emulated. This is TopEmu policy informed by
//!    A7800's legacy repair heuristics and js7800's XM inference. \[1\]\[2\]\[3\]\[5\]
//! 4. **Known payloads.** The versioned [cart facts table](https://github.com/Tower-of-Power/topemu/blob/main/crates/top-cart/src/a7800/facts-v1.tsv) matches
//!    SHA-1 of the declared payload for A78 or the whole raw dump, and
//!    checks byte length before consuming a row. Its facts supplement absent
//!    metadata and resolve properties the format cannot express, such as a
//!    demonstrated RAM decode or a physical IRQ connection. Surface conflicts
//!    between explicit header claims and evidenced board facts. Require
//!    an explicit choice when they disagree on modeled hardware.
//!    TopEmu content identity is SHA-256 plus byte length as `u64` after
//!    stripping the envelope, per the contract in #612. The resolved board,
//!    controllers, timing and expansion also enter state/replay compatibility.
//!    This is the TopEmu contract. The table identifies the provenance
//!    and authority of each observation. \[6\]\[8\]
//! 5. **Ambiguous raw BIN.** A known family hash or valid format marker beats
//!    size and suffix. Keep a strong Mega Drive header probe and the 2600
//!    catalogue ahead of a weak 7800 guess. A plausible 7800 footer may
//!    corroborate a compatible size and a reset vector pointing into mapped
//!    ROM in a candidate layout. It cannot establish the mapper, region,
//!    or even the family alone. Missing NTSC signature evidence is
//!    inconclusive (PAL, development images and some prototypes exist).
//!    In a .bin tie or when no candidate has strong evidence, report
//!    ambiguity and accept an explicit family/board choice. Do not select
//!    7800 simply because a 2600 dump is large or a Mega Drive dump lacks
//!    its usual header. A uniquely identified development or HSC image
//!    retains its specific media role. TopEmu's probing policy draws on
//!    the period footer layout, sampled media and the 2600 and MD probes. \[6\]\[7\]\[8\]
//!
//! ## Known unknowns
//!
//! - U-1832 — no standard legacy or v4 inline battery-backed RAM encoding found.
//! - U-1834 — provenance and physical wiring for the raw monitor image.
//! - U-1835 — weak-footer collision rate, and the board evidence still missing
//!   behind some catalogue rows.
//!
//! ## References
//!
//! 1. 7800 development community, [A78 Header Specification](https://7800.8bitdev.org/index.php/A78_Header_Specification).
//!    See also [a78header.asm](https://github.com/7800-devtools/a78_asm_header/blob/abc32926402ee8d82f67aa4a67fe9e37a94e18b1/a78header.asm#L35-L194),
//!    v4.2, `abc32926402ee8d82f67aa4a67fe9e37a94e18b1:a78header.asm:35–194`.
//! 2. 7800basic, [7800header 0.21](https://github.com/7800-devtools/7800basic/blob/e7c18d2ecdc6c208974048299597e8be2c7dd3ff/7800header.c),
//!    `e7c18d2ecdc6c208974048299597e8be2c7dd3ff:7800header.c:32–74,110–124,381–438,844–964`.
//! 3. [A7800 v5.2](https://github.com/7800-devtools/a7800/blob/4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2/src/devices/bus/a7800/a78_slot.cpp#L388-L564),
//!    `4dbf85ea90fb79dbf76cb1e8184f2ac8cd205dd2:src/devices/bus/a7800/a78_slot.cpp:388–564`.
//! 4. [ProSystem libretro](https://github.com/libretro/prosystem-libretro/blob/8a88014287c7a01cd568067e5a557d0a2b2a051f/core/Cartridge.c),
//!    `8a88014287c7a01cd568067e5a557d0a2b2a051f:core/Cartridge.c:179–238`.
//!    Its legacy parser swaps Absolute and Activision relative to the format
//!    and A7800. This spec takes the documented assignments.
//! 5. [js7800](https://github.com/raz0red/js7800/blob/2c1b91468a63dc56b6a2350c5dd3e585ed10dffe/src/js/prosystem/Cartridge.js#L269-L343),
//!    `2c1b91468a63dc56b6a2350c5dd3e585ed10dffe:src/js/prosystem/Cartridge.js:269–343`.
//! 6. Local corpus, selected No-Intro archive members read on 2026-12-21.
//!    The companion [facts table](https://github.com/Tower-of-Power/topemu/blob/main/crates/top-cart/src/a7800/facts-v1.tsv) records measurements and sources.
//! 7. Atari, [7800 Software Guide](https://atarihq.com/danb/files/7800%20Software%20Guide.pdf),
//!    Appendix 1 memory map and end of cartridge address space.
//! 8. TopEmu [Atari 7800 ADR issue #612](https://github.com/Tower-of-Power/topemu/issues/612),
//!    the [2600 cartridge specification](https://github.com/Tower-of-Power/topemu/blob/main/crates/top-a2600/src/cart/mod.rs),
//!    and the Mega Drive header parser in `top-cart`.

mod header;

#[cfg(any(feature = "identify", feature = "board-exceptions"))]
mod resolver;
#[cfg(feature = "identify")]
pub(crate) use resolver::hints;

pub use header::{Header, Image, Malformed, RawHardware, Unsupported};
#[cfg(any(feature = "identify", feature = "board-exceptions"))]
pub use resolver::{
    BoardChoice, Conflict, Conflicts, Firmware, Identity, MediaRole, Resolution, ResolveError,
    probe_length, resolve,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Mapper {
    #[default]
    Linear,
    SuperGame,
    Absolute,
    Activision,
    Souper,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Window {
    #[default]
    Unclaimed,
    ExRom,
    ExFix,
    Ram(Ram),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ram {
    pub capacity: u32,
    pub decode: RamDecode,
    pub battery: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RamDecode {
    Full,
    HighHalf,
    MirrorA8,
    MirrorA8Low4K,
    MasterSelected,
    LatchSelected,
    SouperPaged,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Pokey {
    #[default]
    None,
    At0440,
    At0450,
    Dual0440And0450,
    At0800,
    At4000,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Irq {
    pub pokey_1: bool,
    pub pokey_2: bool,
    pub ym2151: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Expansion {
    #[default]
    None,
    HighScore,
    Xm,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Controller {
    None,
    #[default]
    ProLine,
    LightGun,
    Paddles,
    Trackball,
    Joystick,
    Driving,
    Keypad,
    StMouse,
    AmigaMouse,
    AtariVox,
    Snes2Atari,
    Mega7800,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Region {
    #[default]
    Ntsc,
    Pal,
}

/// Board selection supplied by the caller or decoded from image metadata.
/// The resolver validates it against the payload before returning it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BoardConfig {
    pub mapper: Mapper,
    pub window: Window,
    pub bankset: bool,
    pub pokey: Pokey,
    pub ym2151: bool,
    pub irq: Irq,
    pub expansion: Expansion,
    pub controllers: [Controller; 2],
    pub region: Region,
}

impl BoardConfig {
    #[must_use]
    pub const fn pokey_4000_write_only(self, bytes: usize) -> bool {
        matches!(self.pokey, Pokey::At4000)
            && match self.mapper {
                Mapper::Linear => self.bankset && bytes / 2 >= 48 * 1024,
                Mapper::SuperGame => {
                    matches!(self.window, Window::ExRom)
                        || (self.bankset && matches!(self.window, Window::ExFix))
                }
                _ => false,
            }
    }

    /// Validate the resolved hardware against the stripped payload length.
    ///
    /// # Errors
    /// Refuses incompatible ROM geometry, conflicting decodes or IRQ without
    /// its corresponding device.
    pub fn validate(self, bytes: usize) -> Result<(), Malformed> {
        let half = if self.bankset { bytes / 2 } else { bytes };
        let kib = 1024_usize;
        let linear_start = (64 * kib).saturating_sub(half);
        let geometry = match self.mapper {
            Mapper::Linear if self.bankset => matches!(bytes, 65_536 | 98_304 | 106_496),
            Mapper::Linear => (8 * kib..=48 * kib).contains(&bytes),
            Mapper::SuperGame => {
                let main = half.saturating_sub(if self.window == Window::ExRom {
                    16 * kib
                } else {
                    0
                });
                if self.bankset {
                    bytes % 2 == 0 && matches!(main, 131_072 | 262_144)
                } else {
                    matches!(main, 65_536 | 131_072 | 262_144 | 524_288)
                }
            }
            Mapper::Absolute => !self.bankset && bytes == 65_536,
            Mapper::Activision => !self.bankset && bytes == 131_072,
            Mapper::Souper => !self.bankset && bytes == 524_288,
        };
        if !geometry {
            return Err(Malformed::RomGeometry);
        }
        let window_end = match self.window {
            Window::Unclaimed => 0,
            Window::ExRom | Window::ExFix if self.mapper == Mapper::SuperGame => 0x8000,
            Window::Ram(ram) if ram.valid_for(self.mapper) => match ram.decode {
                RamDecode::MirrorA8Low4K => 0x5000,
                _ => 0x8000,
            },
            _ => return Err(Malformed::WindowConflict),
        };
        let intrinsic_window = matches!(self.mapper, Mapper::Absolute | Mapper::Activision);
        let souper = self.mapper == Mapper::Souper;
        if (intrinsic_window && window_end != 0)
            || (souper
                && !matches!(
                    self.window,
                    Window::Ram(Ram {
                        decode: RamDecode::SouperPaged,
                        ..
                    })
                ))
            || (self.mapper == Mapper::Linear && window_end > linear_start)
            || (self.pokey == Pokey::At4000
                && !self.pokey_4000_write_only(bytes)
                && (intrinsic_window
                    || window_end != 0
                    || (self.mapper == Mapper::Linear && linear_start <= 0x4000)))
            || (self.expansion == Expansion::HighScore
                && self.mapper == Mapper::Linear
                && linear_start == 0x3000)
        {
            return Err(Malformed::WindowConflict);
        }
        if (self.irq.pokey_1
            && !matches!(
                self.pokey,
                Pokey::At0450 | Pokey::Dual0440And0450 | Pokey::At0800 | Pokey::At4000
            ))
            || (self.irq.pokey_2 && !matches!(self.pokey, Pokey::At0440 | Pokey::Dual0440And0450))
            || (self.irq.ym2151 && !self.ym2151)
        {
            return Err(Malformed::IrqWithoutDevice);
        }
        Ok(())
    }
}

impl Ram {
    const fn new(capacity: u32, decode: RamDecode) -> Self {
        Self {
            capacity,
            decode,
            battery: false,
        }
    }

    fn valid_for(self, mapper: Mapper) -> bool {
        match (self.decode, self.capacity) {
            (RamDecode::SouperPaged, 32_768) => mapper == Mapper::Souper,
            (RamDecode::LatchSelected, 32_768) => mapper == Mapper::SuperGame,
            (RamDecode::Full, 16_384 | 32_768)
            | (RamDecode::HighHalf | RamDecode::MirrorA8, 8192)
            | (RamDecode::MirrorA8Low4K, 2048)
            | (RamDecode::MasterSelected, 32_768) => {
                matches!(mapper, Mapper::Linear | Mapper::SuperGame)
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeaderError {
    Malformed(Malformed),
    Unsupported(Unsupported),
}

impl From<Malformed> for HeaderError {
    fn from(error: Malformed) -> Self {
        Self::Malformed(error)
    }
}
