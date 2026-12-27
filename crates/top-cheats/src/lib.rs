// SPDX-License-Identifier: MPL-2.0
//! Cheat code decoding and the deterministic patch engine.
//!
//! # Overview
//! A cheat device of the period does one of two things. A Game Genie sits
//! between the console and the cartridge and substitutes bytes on ROM
//! reads that match an address (and, on the 8-bit device, an expected
//! "compare" byte). A Pro Action Replay (PAR) writes chosen RAM bytes again
//! on every field, so a game cannot overwrite them for long. This crate
//! decodes the public code formats for the Mega Drive family, the
//! Master System family, the Atari 2600, the Neo Geo Pocket family and the
//! Neo Geo AES/MVS cartridge family into
//! plain patches, and applies those patches at
//! two fixed points chosen by the session layer:
//!
//! * ROM patches are consulted on the cartridge read path
//!   (`Patches::rom_word` / `Patches::rom_byte`), at the ROM-byte stage
//!   after device, overlay and save selection. The linear ROM sampler
//!   checks the same logical address. The Play kernel leaves cartridge
//!   reads to that sampler while ROM patches are active.
//!   Sessions with an empty patch set skip the lookup.
//! * RAM patches are written once per field, at the start of the field,
//!   before the guest runs (`Patches::ram_writes`). The session applies
//!   them through the same page-import barrier it uses for host memory
//!   mirrors, so state hashing, rewind and run-ahead see ordinary RAM.
//!
//! # State, rewind, run-ahead and replays
//! Cheats are session state, never savestate state. Nothing in this crate
//! is serialized into a state image, so no savestate identity changes. A
//! loaded state restores guest RAM and the session then reapplies the
//! currently enabled RAM patches on the next field; ROM patches are a
//! read overlay and are unaffected by loads. Rewind restores earlier RAM
//! and the next retained field reapplies the current list, which is the
//! same behaviour as the physical PAR hardware. Run-ahead fields are
//! speculative: RAM patches apply inside them exactly as in retained
//! fields, and the discarded speculation discards the writes with it.
//! A replay or movie recorded with cheats enabled only reproduces with
//! the same cheat list enabled. The session keeps the enabled patch
//! set as its own state (the games index asks for enabled codes to be
//! "record[ed] in session state") and counts installing any non-empty
//! set, ROM-only included, as an outside write in its integrity gate,
//! so a cheated run never claims stock integrity.
//!
//! # Code formats
//! * Mega Drive Game Genie: eight symbols `XXXX-XXXX` over the alphabet
//!   `ABCDEFGHJKLMNPRSTVWXYZ0123456789`, five bits each. The forty bits
//!   are a fixed permutation of a 24-bit address and a 16-bit replacement
//!   word. There is no compare byte.
//! * Master System / Game Gear Game Genie: six or nine hex digits
//!   `ABC-DEF` / `ABC-DEF-GHI`. `AB` is the replacement byte, `CDE` the
//!   low twelve address bits, `F` the high address nibble exclusive-ored
//!   with `0xF`. The optional `G..I` group carries the compare byte in
//!   digits `G` and `I`: the byte `(G << 4) | I` rotated right by two and
//!   exclusive-ored
//!   with `0xBA`. Digit `H` is a check ("cloak") nibble; it is parsed
//!   but not enforced (see unknowns).
//! * Master System / Game Gear PAR: eight hex digits `00AAAAVV`. The
//!   first byte is ignored, `AAAA` is a Z80 address, `VV` the byte
//!   written there every field.
//! * Atari 2600: a RAM code is `ADDRESS:VALUE` with a one- or two-digit
//!   value and a CPU address in `$0080..=$00FF` (canonical cells only,
//!   no mirrors, no words). A ROM code (`Kind::Rom`, key `rom`) is
//!   `OFFSET:VALUE`, an offset into the cartridge image: bank number
//!   times bank size plus the in-bank offset. The console has no code
//!   device, so Game Genie and PAR forms are refused, and a ROM patch
//!   changes the cartridge image the session powers on with.
//! * PC Engine / TurboGrafx-16: a RAM code is `ADDRESS:VALUE` with up to six
//!   hex digits, at the work RAM's usual logical window `$2000..=$3FFF` or its
//!   physical address `$1F0000..=$1F1FFF`, a byte or a little-endian word. The
//!   logical window names work RAM whatever the MPRs hold at the moment.
//!   `HuCards` are ROM and the console has no code device, so Game Genie, PAR
//!   and ROM forms are refused.
//! * Atari 5200: byte codes use `ADDRESS:VALUE` for DRAM ($0000–$3FFF)
//!   and `BANK:ADDRESS:VALUE` for cartridge ROM ($4000–$BFFF). The
//!   hexadecimal bank is relative to the addressed mapper window.
//! * Atari 7800: byte-wide console SRAM uses `ADDRESS:BYTE` ($1800–$27FF).
//!   ROM uses `BANK:OFFSET:BYTE` in hex, with physical 16 KiB banks
//!   numbered from the start of the stripped payload.
//! * Odyssey² / Videopac: a RAM code is `ADDRESS:VALUE` with a one- or
//!   two-digit value. The console has two RAMs that no address bus joins, so
//!   the codes use the flat map that `RetroAchievements` publishes for them:
//!   `$00..=$3F` is the RAM inside the 8048 and `$40..=$BF` the 128 bytes
//!   outside it. A ROM code is `OFFSET:VALUE`, an offset into the cartridge
//!   image of at most 16 KiB. The console has no code device, so Game Genie
//!   and PAR forms are refused.
//! * Atari Lynx: raw RAM codes use `ADDRESS:VALUE` over physical DRAM and
//!   write words little-endian. ROM codes use `BANK:PAGE:OFFSET:VALUE` in
//!   hex, where banks 0 through 3 are RCART0, RCART0 AUDIN, RCART1 and
//!   RCART1 AUDIN. The session validates the locations against the resolved
//!   ROM banks before installing the replacements. Game Genie and PAR
//!   forms are refused.
//! * Neo Geo Pocket / Pocket Color: a RAM code (`Kind::Ram`, key `ram`) is
//!   `ADDRESS:VALUE` (an `=` separator is also accepted) with a CPU logical
//!   address of at most six hex digits and a one- or two-digit byte, or a
//!   four-digit word written little-endian (the CPU's byte order). Only the
//!   console's own RAM is addressable: work RAM `$4000..=$6FFF` and the
//!   4 KiB RAM shared with the sound CPU `$7000..=$7FFF`. A word must lie
//!   whole inside one of the two views. The cartridge is flash and the
//!   console has no code device, so ROM, Game Genie and PAR forms are
//!   refused.
//! * Neo Geo AES/MVS cartridges: a RAM code (`Kind::Ram`, key `ram`) is
//!   `ADDRESS:VALUE` (an `=` separator is also accepted) with a 68000 logical
//!   address of at most six hex digits and a one- or two-digit byte, or a
//!   four-digit word written big-endian (the 68000's byte order). Only
//!   canonical 64 KiB work RAM `$100000..=$10FFFF` is addressable; mirrors
//!   (`$110000..=$1FFFFF`), MVS backup RAM, cartridge RAM and the separate
//!   Z80 address space (`$F800..=$FFFF`) are refused. A word must lie whole
//!   inside `$100000..=$10FFFF`. The console has no Game Genie or PAR device,
//!   so those forms and `Kind::Rom` are refused; static ROM hacks use
//!   IPS/BPS/UPS region patches in `top-content::neogeo::patches`, and hacks
//!   distributed as full romsets are catalogue rows.
//! * Super Nintendo / Super Famicom (SNES):
//!   - Game Genie (`Kind::GameGenie`, key `game-genie`): eight characters
//!     `XXXX-XXXX` over the substitution alphabet `DF4709156BC8A23E` (4 bits
//!     per character). The first two decoded nibbles form the replacement byte;
//!     the remaining 24 bits are transposed into the 24-bit S-CPU logical
//!     cartridge address (`Patch::RomByte { address, value, compare: None }`).
//!   - Pro Action Replay (`Kind::Par`, key `par`): eight hex digits
//!     `AAAAAAVV` (ignoring `-` and whitespace), giving a 24-bit logical
//!     address and an 8-bit value written every field on the declared writable
//!     subset (WRAM `$7E:0000..=$7F:FFFF` and its low-bank mirrors
//!     `$00..=$3F/$80..=$BF:$0000..=$1FFF`; SRAM if the resolved board has it).
//!     Other targets (ROM, PPU/CPU I/O ports, unmapped space, or SRAM on an
//!     SRAM-less board) are reported as unsupported.
//!   - Raw RAM (`Kind::Ram`, key `ram`): `ADDRESS:VALUE` (or `=`) with up to
//!     six hex digits and a byte or little-endian 16-bit word on the same
//!     declared writable subset.
//! * Nintendo Entertainment System / Famicom (NES):
//!   - Game Genie (`Kind::GameGenie`, key `game-genie`): six or eight letters
//!     over the substitution alphabet `APZLGITYEOXUKSVN` (4 bits per letter,
//!     case-insensitive, ignoring `-` and whitespace). Both lengths decode a
//!     15-bit cartridge ROM offset with bit 15 fixed high (`$8000..=$FFFF`) and
//!     an 8-bit replacement byte into `Patch::RomByte`; eight-letter codes also
//!     decode an 8-bit compare byte matched against the bank-selected byte the
//!     cartridge drives on a CPU read. Bit 3 of the third letter is the
//!     hardware length/compare flag (`0` for 6-letter, `1` for 8-letter) and is
//!     ignored on decode so published 6-letter codes with bit 3 set (such as
//!     `GOSSIP`) decode cleanly.
//!   - Pro Action Replay (`Kind::Par`, key `par`): eight hex digits `00AAAAVV`
//!     (ignoring `-` and whitespace), with a zero high byte, a 16-bit CPU
//!     address `AAAA`, and an 8-bit byte `VV` written once per field before the
//!     guest runs. Non-zero high bytes fail [`validate`] rather than aliasing
//!     silently into the 16-bit map.
//!   - Raw RAM (`Kind::Ram`, key `ram`): `ADDRESS:VALUE` (or `=`) with one to
//!     four hex address digits and a byte or little-endian 16-bit word.
//!   - NES RAM mirror and aperture policy: canonical internal 2 KiB WRAM
//!     (`$0000..=$07FF`) and its hardware mirrors (`$0800..=$1FFF`, normalized
//!     via `address & 0x07FF`) are writable, provided a 16-bit word does not
//!     cross a 2 KiB mirror boundary (`$07FF`, `$0FFF`, `$17FF`, `$1FFF`).
//!     Cartridge PRG-RAM (`$6000..=$7FFF`) passes generic [`validate`] and is
//!     further gated by the mounted board's actual PRG-RAM presence and
//!     aperture (for example `$7000..=$7FFF` on MMC6, or refused on boards
//!     without PRG-RAM or with banked/switchable PRG-RAM such as SOROM, SXROM,
//!     and FME-7). PPU/APU/controller registers (`$2000..=$5FFF`) and cartridge
//!     ROM (`$8000..=$FFFF`) are refused for PAR and RAM codes.
//!   - `Patch::RomWord` parity with SNES: NES Game Genie is byte-wide, so
//!     `Patch::RomWord` is unreachable via [`decode`] and refused by
//!     [`validate`]; if constructed directly inside a [`Patches`] set,
//!     [`Patches::is_empty`] still counts it as non-empty so sessions taint the
//!     integrity gate identically to SNES.
//! * 3DO Interactive Multiplayer: raw RAM only, with up to eight hex
//!   address digits and a byte or aligned big-endian 16-bit halfword.
//!   The entire write must fit in canonical DRAM (`$00000000..=$001FFFFF`)
//!   or VRAM (`$00200000..=$002FFFFF`).
//! * Mega Drive PAR and raw codes on any system: `ADDRESS:VALUE` in hex
//!   (an `=` separator is also accepted). A two-digit value writes one
//!   RAM byte; a four-digit value writes one RAM word (big-endian on the
//!   Mega Drive, little-endian on the Master System).
//!
//! # Quirks
//! 1. Mega Drive Game Genie patches a whole aligned 16-bit word. The
//!    code address is a cartridge address; a patch outside the mapped
//!    ROM window simply never matches a read.
//! 2. Master System Game Genie addresses are Z80 logical addresses. A
//!    patch matches a ROM read only when the compare byte, if the code
//!    carries one, equals the byte the cartridge would have driven.
//!    This is how the hardware avoids patching the wrong ROM bank.
//! 3. Decoding accepts any well-formed address; [`validate`] is the
//!    range gate. The panel runs it before a code can be enabled and
//!    the patch assembly runs it again, so an out-of-range patch
//!    never applies. A word patch whose second byte would leave its
//!    RAM region is refused whole, at validation and again at apply.
//! 4. On an SVP cartridge (*Virtua Racing*) the SVP chip drives the
//!    ROM window `0x000000..=0x1FFFFF` from its own copy of the ROM. A
//!    Game Genie sits on the cartridge connector, so a patch replaces
//!    what the SVP drives there on a 68000 read or a VDP DMA source
//!    beat, matched by the bus address of that beat. Behind the SVP's
//!    one-word DMA latch this means the patch replaces the word
//!    released on the beat at the patched address, not the ROM word
//!    stored there. The SSP1601's own ROM reads (program fetch,
//!    programmable-port reads) stay on the cartridge's internal bus
//!    and are never patched. This follows from the device's position
//!    on the connector (inference from the topology, medium; no
//!    period document describes a Game Genie on an SVP cartridge;
//!    `docs/unknowns/U-0965-svp-game-genie-edge.md`).
//! 5. Games-index entries are bound to a ROM image by hash (the Neo Geo
//!    Pocket path uses this first). The games
//!    index serves a code set under the SHA-1 of the ROM it was written
//!    for, and each cheat records the `validated_sha1` it was checked
//!    against (`cheats/README.md`: it must equal `rom.sha1`).
//!    [`admit_index_entry`] refuses a set whose serving hash, or whose
//!    validated hash, differs from the running ROM, and refuses the all-zero
//!    placeholder hash the schema example uses. An index that carries no
//!    `validated_sha1` is bound by its serving key alone. An entry is
//!    admitted whole or not at all.
//!
//! # Known unknowns
//! * The exact cloak-nibble rule for the 8-bit Game Genie check digit
//!   `H` is described inconsistently in public notes, so this crate does
//!   not reject a code whose check digit does not match any published
//!   rule. The compare byte itself is unaffected. Recorded as
//!   `docs/unknowns/U-0963-sms-game-genie-cloak.md`.
//! * Whether a Game Genie on an SVP cartridge reaches only the
//!   connector (quirk 4) or also the SSP1601's internal ROM reads is
//!   inferred from the topology, not measured. Recorded as
//!   `docs/unknowns/U-0965-svp-game-genie-edge.md`.
//! * Encrypted Mega Drive PAR codes (a later Datel variant) are not
//!   decoded; only the raw address:value form is. The games index stores
//!   codes as opaque strings, so such a code fails validation with a
//!   clear message instead of applying wrongly.
//!
//! # References
//! Confidence levels follow `docs/process/CLEAN-ROOM.md`.
//! * B. Westley, "lamp.c" header (1993), westley.org/hqx/lamp.c: the
//!   Mega Drive Game Genie bit permutation and the worked example
//!   `SCRA-BJX0` = address `0x009C76`, value `0x5478` (high: primary
//!   period document, and the permutation reproduces the example).
//! * "How the Game Genie Worked", cheatarcade.com: independent statement
//!   of the same Mega Drive example and alphabet (medium: secondary
//!   summary, agrees with the primary source).
//! * SMS Power development wiki, "Game Genie" and "Pro Action Replay"
//!   pages: the 8-bit code layout, address formula and PAR layout
//!   (medium: retrieved as indexed text, truncated mid-formula for the
//!   cloak digit; the address and PAR parts are complete and agree
//!   with Pan Docs).
//! * Pan Docs (gbdev), "Gamegenie/Shark Cheats": the shared 8-bit
//!   Game Genie digit layout and compare-byte rotation and XOR mask
//!   (high for the Game Boy device; the Master System device sharing
//!   the layout is corroborated by SMS Power).
//! * ADR-0019 "Options and integrity" and the module header of
//!   `top-session::ngp`: the Neo Geo Pocket cheat cut (RAM writes at the
//!   start of each field through the admitted debugger write path, words
//!   little-endian and whole, no ROM patches, none under a claim) and the
//!   work/shared RAM extents (high: this project's own specs).
//! * ADR-0021 "Content, catalogue and transforms" / "Integrity and claims"
//!   and the module header of `top-session::neogeo`: the Neo Geo AES/MVS
//!   cheat cut (big-endian work RAM writes at the start of each field
//!   through `neogeo_debug_write_memory`, canonical `$100000..=$10FFFF`,
//!   no Game Genie/PAR/ROM code forms, refused under any integrity claim)
//!   (high: this project's own specs).
//! * Galoob NES Game Genie patent (US 5,112,051) and `NESdev` wiki "Game Genie":
//!   the 16-letter alphabet `APZLGITYEOXUKSVN`, 6- and 8-letter bit
//!   permutations, `/ROMSEL` (`$8000..=$FFFF`) bus interception, and worked
//!   examples `SXIOPO` (`$91D9` = `$AD`) and `SLXPLOVS` (`$9123` = `$BD`,
//!   compare `$DE`) (high: primary patent and `NESdev` consensus, verified
//!   bit-for-bit).
//! * Tower-of-Power/games, `cheats/README.md` and
//!   `schema/cheats-v1.schema.json`: the index code kinds
//!   (`game-genie`, `par`, `ram`) and the `ADDRESS:VALUE` raw example
//!   (high: this project's own schema).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod gba;

use alloc::{string::ToString as _, vec::Vec};
use core::{fmt, str::FromStr};

/// The console family a code was written for. The 32X and Mega CD use
/// [`System::MegaDrive`] for codes that address Mega Drive memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum System {
    MegaDrive,
    MasterSystem,
    /// Atari Lynx physical DRAM and banked cartridge ROM.
    Lynx,
    /// Atari 2600. RAM codes are `ADDRESS:VALUE` in CPU address space
    /// (`$0080..=$00FF`, RIOT RAM). ROM codes are `OFFSET:VALUE` into the
    /// cartridge image, so a bank number and an in-bank offset fold into
    /// one `bank * size + offset` image address. The console has no code
    /// device and no compare byte, so no Game Genie or PAR form exists.
    Atari2600,
    /// Atari 5200 physical DRAM and bank-selected cartridge ROM.
    Atari5200,
    /// Atari XEGS physical RAM and cartridge ROM.
    AtariXegs,
    /// Odyssey² and Videopac: the RAM of the processor, then the RAM outside
    /// it, and cartridge ROM by image offset.
    Odyssey2,
    /// Neo Geo AES and MVS cartridges. RAM codes are `ADDRESS:VALUE` in the
    /// 68000 map; only canonical 64 KiB work RAM (`$100000..=$10FFFF`) is
    /// writable, and a word is big-endian. Game Genie, PAR and ROM code
    /// forms are refused (ROM hacks use IPS/BPS/UPS region patches in
    /// `top-content::neogeo::patches`, and full romsets are catalogue rows).
    NeoGeo,
    /// Neo Geo Pocket and Pocket Color. RAM codes are `ADDRESS:VALUE` over
    /// the CPU's logical addresses; only work RAM (`$4000..=$6FFF`) and the
    /// RAM shared with the sound CPU (`$7000..=$7FFF`) are writable, and a
    /// word is little-endian. The cartridge is flash, so no ROM, Game Genie
    /// or PAR form exists.
    NeoGeoPocket,
    /// Game Boy and Game Boy Color. `GameShark` uses the RAM code path.
    GameBoy,
    /// Super Nintendo / Super Famicom. Game Genie codes (`XXXX-XXXX`) patch
    /// 24-bit logical cartridge ROM reads (including mirrors and DMA). PAR
    /// (`AAAAAAVV`) and raw RAM (`ADDRESS:VALUE`) codes write once per field
    /// on the declared writable subset: WRAM (`$7E:0000..=$7F:FFFF` and
    /// low-bank mirrors `$00..=$3F/$80..=$BF:$0000..=$1FFF`), plus cartridge
    /// SRAM when the resolved board has it. Words are little-endian.
    Snes,
    /// Nintendo Entertainment System / Famicom. Game Genie 6- and 8-letter
    /// codes (`APZLGITYEOXUKSVN`) intercept cartridge ROM reads on
    /// `$8000..=$FFFF` after board bank selection, with an optional compare
    /// byte. PAR (`00AAAAVV`) and raw RAM (`ADDRESS:VALUE`) codes write once
    /// per field to canonical WRAM (`$0000..=$07FF` and mirrors
    /// `$0800..=$1FFF`) or cartridge PRG-RAM (`$6000..=$7FFF` when present).
    /// Words are little-endian.
    Nes,
    /// 3DO Interactive Multiplayer. Raw byte and big-endian halfword RAM cheats.
    Tdo,
    /// `PlayStation`. Raw `ADDRESS:VALUE` bytes and little-endian halfwords in
    /// physical main RAM or scratchpad. No bus mirrors or segment aliases.
    Psx,
    /// PC Engine and TurboGrafx-16. RAM codes are `ADDRESS:VALUE` over the
    /// 8 KiB work RAM, at its usual logical window (`$2000..=$3FFF`, MPR1 =
    /// `$F8`) or its physical address (`$1F0000..=$1F1FFF`); words are
    /// little-endian. `HuCards` are ROM and the console has no code device, so
    /// ROM, Game Genie and PAR forms are refused (ROM hacks use IPS/BPS).
    PcEngine,
    /// Atari 7800 physical console SRAM and cartridge ROM banks.
    Atari7800,
    /// Game Boy Advance. A code is a list of lines in a device format or
    /// raw `ADDRESS:VALUE` patches, decoded as a whole by
    /// [`gba::decode_list`]; [`decode`] refuses it.
    GameBoyAdvance,
    /// Nintendo Virtual Boy. Raw RAM codes (`ADDRESS:VALUE`, up to eight hex
    /// digits, byte or little-endian 16-bit word) targeting canonical 64 KiB
    /// work RAM (`$05000000..=$0500FFFF`) or game pak battery RAM
    /// (`$06000000..=$0600FFFF`, bounded by the mounted pak RAM length in the
    /// session). The console has no code device, so Game Genie, PAR and ROM
    /// forms are refused.
    VirtualBoy,
    /// Channel F. Byte codes use the flattened achievement addresses.
    /// The mounted board decides which bus addresses actually have RAM.
    ChannelF,
    /// Mattel Intellivision. Raw `ADDRESS:VALUE` RAM codes using 16-bit CP1610
    /// word addresses: 8-bit scratch RAM (`$0100..=$01EF`, byte values only),
    /// 16-bit system RAM (`$0200..=$035F`, byte or word values), and candidate
    /// ECS/cartridge/JLP RAM (`$0400..=$0FFF`, `$2000..=$2FFF`, `$4000..=$FFFF`,
    /// validated against the mounted board and cell width in the session).
    /// STIC registers, PSG, Executive ROM, GROM/GRAM and unmapped space are
    /// refused, as are Game Genie, PAR and ROM code forms.
    Intv,
}

impl System {
    /// The games-index system key for this console family.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::MegaDrive => "md",
            Self::MasterSystem => "sms",
            Self::Lynx => "lynx",
            Self::Atari2600 => "a2600",
            Self::Atari5200 => "a5200",
            Self::AtariXegs => "a8",
            Self::Odyssey2 => "odyssey2",
            Self::Atari7800 => "a7800",
            Self::NeoGeo => "neogeo",
            Self::NeoGeoPocket => "ngp",
            Self::GameBoy => "gb",
            Self::Snes => "snes",
            Self::Nes => "nes",
            Self::Tdo => "tdo",
            Self::Psx => "psx",
            Self::PcEngine => "pce",
            Self::GameBoyAdvance => "gba",
            Self::VirtualBoy => "vb",
            Self::ChannelF => "channelf",
            Self::Intv => "intv",
        }
    }

    /// Parse a games-index system key.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "md" => Some(Self::MegaDrive),
            "sms" => Some(Self::MasterSystem),
            "lynx" => Some(Self::Lynx),
            "a2600" => Some(Self::Atari2600),
            "a5200" => Some(Self::Atari5200),
            "a8" => Some(Self::AtariXegs),
            "odyssey2" => Some(Self::Odyssey2),
            "a7800" => Some(Self::Atari7800),
            "neogeo" => Some(Self::NeoGeo),
            "ngp" => Some(Self::NeoGeoPocket),
            "gb" => Some(Self::GameBoy),
            "snes" => Some(Self::Snes),
            "nes" => Some(Self::Nes),
            "tdo" => Some(Self::Tdo),
            "psx" => Some(Self::Psx),
            "pce" => Some(Self::PcEngine),
            "gba" => Some(Self::GameBoyAdvance),
            "vb" => Some(Self::VirtualBoy),
            "channelf" => Some(Self::ChannelF),
            "intv" => Some(Self::Intv),
            _ => None,
        }
    }
}

/// A code kind, named as the games index names it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    GameGenie,
    Par,
    Ram,
    /// A raw cartridge-image byte patch (`OFFSET:VALUE`), for systems
    /// whose cartridge is a flat image.
    Rom,
    /// A Game Boy Advance cheat device list in a named format. `Par` is
    /// the same list with the format detected.
    Device(gba::DeviceFormat),
}

impl Kind {
    /// The games-index string for this kind.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::GameGenie => "game-genie",
            Self::Par => "par",
            Self::Ram => "ram",
            Self::Rom => "rom",
            Self::Device(format) => format.key(),
        }
    }

    /// Parse a games-index kind string.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "game-genie" => Some(Self::GameGenie),
            "par" | "game-shark" => Some(Self::Par),
            "ram" => Some(Self::Ram),
            "rom" => Some(Self::Rom),
            _ => gba::DeviceFormat::from_key(key).map(Self::Device),
        }
    }

    /// Parse the kind of a games-index entry for `system`. A Game Boy Advance
    /// entry may also say `auto`, which detects the device format as `par` does.
    #[must_use]
    pub fn from_index_key(system: System, key: &str) -> Option<Self> {
        if system == System::GameBoyAdvance && key == "auto" {
            Some(Self::Par)
        } else {
            Self::from_key(key)
        }
    }
}

/// One decoded patch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Patch {
    /// Replace the 16-bit word read from ROM `address` (Mega Drive).
    RomWord { address: u32, value: u16 },
    /// Replace the byte read from ROM `address` (Master System). The
    /// patch applies only when `compare` is `None` or equals the byte
    /// the cartridge would have driven.
    RomByte {
        address: u32,
        value: u8,
        compare: Option<u8>,
    },
    /// Write one byte to RAM `address` every field.
    RamByte { address: u32, value: u8 },
    /// Write one 16-bit word to RAM `address` every field, in the
    /// system's native byte order.
    RamWord { address: u32, value: u16 },
}

/// The notation of the active-entry list (ADR-0042 §2.4): `rom:` or `ram:`,
/// the address, and the value in as many digits as it has. A byte the
/// cartridge must drive first stands before the value and a `?`. Movies keep
/// this text, so it never changes.
impl fmt::Display for Patch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::RomWord { address, value } => write!(f, "rom:{address:06X}:{value:04X}"),
            Self::RomByte {
                address,
                value,
                compare: None,
            } => write!(f, "rom:{address:06X}:{value:02X}"),
            Self::RomByte {
                address,
                value,
                compare: Some(compare),
            } => write!(f, "rom:{address:06X}:{compare:02X}?{value:02X}"),
            Self::RamByte { address, value } => write!(f, "ram:{address:06X}:{value:02X}"),
            Self::RamWord { address, value } => write!(f, "ram:{address:06X}:{value:04X}"),
        }
    }
}

/// Reads the notation back. Only the text that [`fmt::Display`] writes passes.
impl FromStr for Patch {
    type Err = DecodeError;

    fn from_str(text: &str) -> Result<Self, DecodeError> {
        let (space, rest) = text.split_once(':').ok_or(DecodeError::MissingSeparator)?;
        let (address, value) = rest.split_once(':').ok_or(DecodeError::MissingSeparator)?;
        let address = parse_hex(address, DecodeError::AddressTooWide)?;
        let word = |digits: &str| {
            u16::try_from(parse_hex(digits, DecodeError::ValueTooWide)?)
                .map_err(|_| DecodeError::ValueTooWide)
        };
        let byte =
            |digits: &str| u8::try_from(word(digits)?).map_err(|_| DecodeError::ValueTooWide);
        let patch = match (space, value.split_once('?'), value.len()) {
            ("rom", Some((compare, value)), _) => Self::RomByte {
                address,
                value: byte(value)?,
                compare: Some(byte(compare)?),
            },
            ("rom", None, 2) => Self::RomByte {
                address,
                value: byte(value)?,
                compare: None,
            },
            ("rom", None, 4) => Self::RomWord {
                address,
                value: word(value)?,
            },
            ("ram", None, 2) => Self::RamByte {
                address,
                value: byte(value)?,
            },
            ("ram", None, 4) => Self::RamWord {
                address,
                value: word(value)?,
            },
            _ => return Err(DecodeError::WrongLength),
        };
        if patch.to_string() == text {
            Ok(patch)
        } else {
            Err(DecodeError::WrongLength)
        }
    }
}

/// Why a code could not be decoded. Messages are written for display
/// beside the code entry field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecodeError {
    Empty,
    WrongLength,
    BadCharacter(char),
    BadHexDigit(char),
    MissingSeparator,
    AddressTooWide,
    ValueTooWide,
    OddAddress,
    OutOfRange(&'static str),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("Enter a code."),
            Self::WrongLength => f.write_str("The code has the wrong number of characters."),
            Self::BadCharacter(c) => {
                write!(f, "The character '{c}' is not used by this code format.")
            }
            Self::BadHexDigit(c) => write!(f, "The character '{c}' is not a hex digit."),
            Self::MissingSeparator => {
                f.write_str("Write the code as ADDRESS:VALUE, for example FF0000:00FF.")
            }
            Self::AddressTooWide => f.write_str("The address has too many digits."),
            Self::ValueTooWide => {
                f.write_str("The value must be one or two hex digits (byte), or four (word).")
            }
            Self::OddAddress => f.write_str("A word code needs an even address."),
            Self::OutOfRange(range) => write!(f, "The address is outside {range}."),
        }
    }
}

/// Which patch kinds a session can apply. A session without a
/// cartridge (a disc-only Mega CD boot) can still support RAM patches.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Support {
    pub rom: bool,
    pub ram: bool,
}

impl Support {
    pub const FULL: Self = Self {
        rom: true,
        ram: true,
    };
    pub const NONE: Self = Self {
        rom: false,
        ram: false,
    };

    #[must_use]
    pub const fn is_none(self) -> bool {
        !self.rom && !self.ram
    }
}

/// The alphabet of Mega Drive Game Genie codes, in value order.
const MD_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPRSTVWXYZ0123456789";

/// Names of the forty code bits in code order (most significant bit of
/// each symbol first). Uppercase names are address bits, in the order
/// `A` (most significant) to `X`; lowercase names are data bits, `a` to
/// `p`. This is the published permutation; see the module references.
const MD_BIT_NAMES: &[u8; 40] = b"ijklmnopIJKLMNOPABCDEFGHdefghabcQRSTUVWX";

/// Nibble substitution table of SNES Game Genie codes (`0..=F`).
const SNES_GG_ALPHABET: &[u8; 16] = b"DF4709156BC8A23E";

/// Nibble substitution table of NES Game Genie codes (`0..=F`).
const NES_GG_ALPHABET: &[u8; 16] = b"APZLGITYEOXUKSVN";

/// Decode one code for `system` written in the `kind` format.
///
/// # Errors
/// Returns a displayable error for any malformed code.
pub fn decode(system: System, kind: Kind, code: &str) -> Result<Patch, DecodeError> {
    let code = code.trim();
    if code.is_empty() {
        return Err(DecodeError::Empty);
    }
    match (system, kind) {
        (System::GameBoyAdvance, _) => Err(DecodeError::OutOfRange(
            "a single code; Game Boy Advance codes are lists",
        )),
        (
            System::Atari2600
            | System::Atari5200
            | System::AtariXegs
            | System::Atari7800
            | System::Odyssey2
            | System::ChannelF,
            Kind::Ram,
        ) => match decode_raw(system, code)? {
            patch @ Patch::RamByte { .. } => Ok(patch),
            _ => Err(DecodeError::ValueTooWide),
        },
        (System::Atari2600 | System::AtariXegs | System::Odyssey2, Kind::Rom) => {
            decode_image_byte(code)
        }
        (System::Atari5200, Kind::Rom) => decode_a5200_rom(code),
        (System::Atari7800, Kind::Rom) => decode_a7800_rom(code),
        (System::Lynx, Kind::Rom) => decode_lynx_rom(code),
        (
            System::Atari2600
            | System::Atari5200
            | System::AtariXegs
            | System::Atari7800
            | System::Odyssey2
            | System::NeoGeo
            | System::NeoGeoPocket
            | System::Lynx
            | System::Tdo
            | System::Psx
            | System::PcEngine
            | System::VirtualBoy
            | System::ChannelF
            | System::Intv,
            Kind::GameGenie | Kind::Par,
        )
        | (_, Kind::Rom | Kind::Device(_)) => {
            Err(DecodeError::OutOfRange("the codes this system uses"))
        }
        (System::MegaDrive, Kind::GameGenie) => decode_md_game_genie(code),
        (System::MasterSystem | System::GameBoy, Kind::GameGenie) => decode_8bit_game_genie(code),
        (System::GameBoy, Kind::Par) => decode_gb_game_shark(code),
        (System::MasterSystem, Kind::Par) => decode_sms_par(code),
        (System::Snes, Kind::GameGenie) => decode_snes_game_genie(code),
        (System::Nes, Kind::GameGenie) => decode_nes_game_genie(code),
        (System::Snes | System::Nes, Kind::Par) => decode_24bit_par(code),
        // Mega Drive PAR codes are published in the raw
        // address:value form, so both kinds share the raw decoder.
        (System::MegaDrive, Kind::Par) | (_, Kind::Ram) => decode_raw(system, code),
    }
}

/// Whether `address` is a NES internal 2 KiB WRAM address (`$0000..=$07FF` or
/// one of its hardware mirrors `$0800..=$1FFF`).
#[must_use]
pub const fn nes_is_wram(address: u32) -> bool {
    address <= 0x1FFF
}

/// Normalize a NES WRAM address (`$0000..=$1FFF`) to its canonical 2 KiB
/// offset (`$0000..=$07FF`). Returns `None` outside `$0000..=$1FFF`.
#[must_use]
pub const fn nes_canonical_wram(address: u32) -> Option<u32> {
    if address <= 0x1FFF {
        Some(address & 0x07FF)
    } else {
        None
    }
}

/// Whether `address` falls in the NES cartridge PRG-RAM aperture
/// (`$6000..=$7FFF`). Board-specific validation in the session further checks
/// whether the mounted cartridge actually maps PRG-RAM at `address`.
#[must_use]
pub const fn nes_is_candidate_prg_ram(address: u32) -> bool {
    matches!(address, 0x6000..=0x7FFF)
}

/// Whether `address` lies in the NES cartridge ROM window (`/ROMSEL`,
/// `$8000..=$FFFF`).
#[must_use]
pub const fn nes_is_rom(address: u32) -> bool {
    matches!(address, 0x8000..=0xFFFF)
}

const fn nes_same_ram_window(address: u32, last: u32) -> bool {
    if address > last || last > 0xFFFF {
        return false;
    }
    if address <= 0x1FFF && last <= 0x1FFF {
        return (address & !0x07FF) == (last & !0x07FF);
    }
    matches!(address, 0x6000..=0x7FFF) && matches!(last, 0x6000..=0x7FFF)
}

/// Whether `address` is a 24-bit SNES WRAM address (`$7E:0000..=$7F:FFFF` or
/// a low-bank mirror `$00..=$3F/$80..=$BF:$0000..=$1FFF`).
#[must_use]
pub const fn snes_is_wram(address: u32) -> bool {
    if address > 0x00FF_FFFF {
        return false;
    }
    let bank = (address >> 16) & 0xFF;
    let offset = address & 0xFFFF;
    matches!(bank, 0x7E | 0x7F) || ((bank & 0x40) == 0 && offset < 0x2000)
}

/// Whether `address` falls in a standard SNES plain-board SRAM aperture
/// (`LoROM` `$70..=$7D/$F0..=$FF`, `HiROM` `$20..=$3F/$A0..=$BF:$6000..=$7FFF`,
/// or `ExHiROM` `$80..=$BF:$6000..=$7FFF`). Board-specific validation in the
/// session further checks whether the resolved board actually has SRAM mapped
/// at that address.
#[must_use]
pub const fn snes_is_candidate_sram(address: u32) -> bool {
    if address > 0x00FF_FFFF {
        return false;
    }
    let bank = (address >> 16) & 0xFF;
    let offset = address & 0xFFFF;
    let lorom_sram = (bank & 0x7F) >= 0x70 && !matches!(bank, 0x7E | 0x7F);
    let hirom_sram = (bank & 0x60) == 0x20 && matches!(offset, 0x6000..=0x7FFF);
    let exhirom_sram = matches!(bank, 0x80..=0xBF) && matches!(offset, 0x6000..=0x7FFF);
    lorom_sram || hirom_sram || exhirom_sram
}

const fn snes_is_io(address: u32) -> bool {
    if address > 0x00FF_FFFF {
        return false;
    }
    let bank = (address >> 16) & 0xFF;
    let offset = address & 0xFFFF;
    (bank & 0x40) == 0 && matches!(offset, 0x2000..=0x5FFF)
}

const fn snes_same_ram_window(address: u32, last: u32) -> bool {
    if last > 0x00FF_FFFF || address > last {
        return false;
    }
    // Canonical 128 KiB WRAM ($7E:0000..=$7F:FFFF).
    if address >= 0x7E_0000 && last <= 0x7F_FFFF {
        return true;
    }
    // Low-bank 8 KiB WRAM mirror within one bank.
    let bank_a = (address >> 16) & 0xFF;
    let bank_b = (last >> 16) & 0xFF;
    if bank_a == bank_b
        && (bank_a & 0x40) == 0
        && (address & 0xFFFF) < 0x2000
        && (last & 0xFFFF) < 0x2000
    {
        return true;
    }
    // Candidate SRAM aperture within one bank (session checks board SRAM).
    bank_a == bank_b && snes_is_candidate_sram(address) && snes_is_candidate_sram(last)
}

/// The offset into PC Engine work RAM of a cheat address, in either form
/// [`System::PcEngine`] accepts.
#[must_use]
pub const fn pce_wram_offset(address: u32) -> Option<u32> {
    match address {
        0x2000..=0x3FFF => Some(address - 0x2000),
        0x1F_0000..=0x1F_1FFF => Some(address - 0x1F_0000),
        _ => None,
    }
}

/// Check a decoded patch against the address map it will run on.
/// Decoding accepts any well-formed code; this is the range gate the
/// panel applies before a code can be enabled.
///
/// # Errors
/// Returns the range the address falls outside of.
pub fn validate(system: System, patch: Patch) -> Result<(), DecodeError> {
    if system == System::Atari5200 {
        return validate_a5200(patch);
    }
    if system == System::Intv {
        return validate_intv(patch);
    }
    match (system, patch) {
        (System::MegaDrive, Patch::RomWord { address, .. }) => {
            if address % 2 != 0 {
                return Err(DecodeError::OddAddress);
            }
            if address >= 0x0040_0000 {
                return Err(DecodeError::OutOfRange("the cartridge window"));
            }
            Ok(())
        }
        (System::MasterSystem, Patch::RomByte { address, .. }) => {
            if address >= 0xC000 {
                return Err(DecodeError::OutOfRange("the ROM window"));
            }
            Ok(())
        }
        (System::GameBoy, Patch::RomByte { address, .. }) => {
            if address >= 0x8000 {
                return Err(DecodeError::OutOfRange("the Game Boy cartridge ROM window"));
            }
            Ok(())
        }
        (System::Snes, Patch::RomByte { address, .. }) => {
            if address > 0x00FF_FFFF || snes_is_wram(address) || snes_is_io(address) {
                return Err(DecodeError::OutOfRange("the cartridge ROM window"));
            }
            Ok(())
        }
        (System::Nes, Patch::RomByte { address, .. }) => {
            if !nes_is_rom(address) {
                return Err(DecodeError::OutOfRange("the NES cartridge ROM window"));
            }
            Ok(())
        }
        (
            System::Atari2600 | System::Atari7800 | System::AtariXegs,
            Patch::RomByte {
                address, compare, ..
            },
        ) => validate_atari_rom(system, address, compare),
        (
            System::Odyssey2,
            Patch::RomByte {
                address,
                compare: None,
                ..
            },
        ) if address < ODYSSEY2_MAX_IMAGE => Ok(()),
        (
            System::Lynx,
            Patch::RomByte {
                address,
                compare: None,
                ..
            },
        ) if address < 4 << 19 => Ok(()),
        (
            System::Atari2600 | System::Atari7800 | System::AtariXegs | System::Odyssey2,
            Patch::RamWord { .. },
        ) => Err(DecodeError::OutOfRange("the byte-wide RAM")),
        (System::ChannelF, Patch::RamByte { address, value })
            if address >= 0x01_0840 && value > 1 =>
        {
            Err(DecodeError::OutOfRange("one-bit RAM"))
        }
        (_, Patch::RamByte { address, .. }) => {
            if in_ram(system, address, address) {
                Ok(())
            } else {
                Err(DecodeError::OutOfRange("RAM"))
            }
        }
        (_, Patch::RamWord { address, .. }) => {
            if system == System::Tdo && address % 2 != 0 {
                return Err(DecodeError::OddAddress);
            }
            // Both bytes must land in one RAM region: a word at a
            // region's last byte would otherwise half-apply.
            let last = address
                .checked_add(1)
                .ok_or(DecodeError::OutOfRange("RAM"))?;
            if in_ram(system, address, last) {
                Ok(())
            } else {
                Err(DecodeError::OutOfRange("RAM"))
            }
        }
        // A patch kind decoded for the other family.
        _ => Err(DecodeError::OutOfRange("this system's memory")),
    }
}

fn in_ram(system: System, address: u32, last: u32) -> bool {
    match system {
        System::MegaDrive => {
            (0x00FF_0000..=last).contains(&address) && last <= 0x00FF_FFFF
                || (0x00A0_0000..=last).contains(&address) && last <= 0x00A0_1FFF
        }
        System::MasterSystem => (0xC000..=last).contains(&address) && last <= 0xFFFF,
        System::Lynx | System::AtariXegs => u16::try_from(last).is_ok(),
        System::ChannelF => address == last && matches!(address, 0..=0x3f | 0x1040..=0x01_0c3f),
        System::Odyssey2 => last == address && last < 0xc0,
        System::GameBoy => last == address && gb_ram_address(address),
        // Atari 5200 and Intellivision have dedicated validators; GBA codes are
        // lists, never single patches.
        System::Atari5200 | System::GameBoyAdvance | System::Intv => false,
        System::Atari7800 => (0x1800..=last).contains(&address) && last <= 0x27ff,
        System::Atari2600 => (0x80..=last).contains(&address) && last <= 0xFF,
        // Canonical 68000 work RAM (64 KiB). Mirrors at $110000..=$1FFFFF,
        // MVS backup RAM, cartridge RAM and the separate Z80 space are refused.
        System::NeoGeo => (0x10_0000..=last).contains(&address) && last <= 0x10_FFFF,
        // Work RAM and the shared RAM are separate views: a word may
        // not straddle them.
        System::NeoGeoPocket => {
            (0x4000..=last).contains(&address) && last <= 0x6FFF
                || (0x7000..=last).contains(&address) && last <= 0x7FFF
        }
        System::Snes => snes_same_ram_window(address, last),
        System::Nes => nes_same_ram_window(address, last),
        System::PcEngine => pce_wram_offset(address).is_some_and(|first| {
            pce_wram_offset(last).is_some_and(|end| end == first + (last - address))
        }),
        System::Tdo => {
            address <= last && last <= 0x001F_FFFF
                || (0x0020_0000..=last).contains(&address) && last <= 0x002F_FFFF
        }
        System::Psx => {
            address <= last && last <= 0x001F_FFFF
                || (0x1F80_0000..=last).contains(&address) && last <= 0x1F80_03FF
        }
        System::VirtualBoy => {
            (0x0500_0000..=last).contains(&address) && last <= 0x0500_FFFF
                || (0x0600_0000..=last).contains(&address) && last <= 0x0600_FFFF
        }
    }
}

fn decode_md_game_genie(code: &str) -> Result<Patch, DecodeError> {
    let mut named = [(0u8, 0u8); 40];
    let mut count = 0usize;
    for c in code.chars() {
        if c == '-' || c.is_whitespace() {
            continue;
        }
        let upper = c.to_ascii_uppercase();
        let Some(value) = MD_ALPHABET
            .iter()
            .position(|&symbol| char::from(symbol) == upper)
        else {
            return Err(DecodeError::BadCharacter(c));
        };
        if count >= 8 {
            return Err(DecodeError::WrongLength);
        }
        let value = u8::try_from(value).unwrap_or(0);
        for step in 0..5 {
            named[count * 5 + step] = (MD_BIT_NAMES[count * 5 + step], value >> (4 - step) & 1);
        }
        count += 1;
    }
    if count != 8 {
        return Err(DecodeError::WrongLength);
    }
    let bit = |name: u8| -> u32 {
        u32::from(
            named
                .iter()
                .find(|(n, _)| *n == name)
                .map_or(0, |(_, b)| *b),
        )
    };
    let mut address = 0u32;
    for name in b"ABCDEFGHIJKLMNOPQRSTUVWX" {
        address = address << 1 | bit(*name);
    }
    let mut value = 0u32;
    for name in b"abcdefghijklmnop" {
        value = value << 1 | bit(*name);
    }
    if address % 2 != 0 {
        return Err(DecodeError::OddAddress);
    }
    Ok(Patch::RomWord {
        address,
        value: u16::try_from(value).unwrap_or(0),
    })
}

fn hex_digits(code: &str) -> Result<[u8; 9], DecodeError> {
    let mut digits = [0u8; 9];
    let mut count = 0usize;
    for c in code.chars() {
        if c == '-' || c.is_whitespace() {
            continue;
        }
        if count >= 9 {
            return Err(DecodeError::WrongLength);
        }
        digits[count] = c.to_digit(16).map_or_else(
            || Err(DecodeError::BadHexDigit(c)),
            |v| Ok(u8::try_from(v).unwrap_or(0)),
        )?;
        count += 1;
    }
    if count != 6 && count != 9 {
        return Err(DecodeError::WrongLength);
    }
    // Short codes carry no compare. The caller checks the length.
    Ok(digits)
}

fn decode_8bit_game_genie(code: &str) -> Result<Patch, DecodeError> {
    let digit_count = code
        .chars()
        .filter(|c| *c != '-' && !c.is_whitespace())
        .count();
    let digits = hex_digits(code)?;
    let value = digits[0] << 4 | digits[1];
    let low = u32::from(digits[2]) << 8 | u32::from(digits[3]) << 4 | u32::from(digits[4]);
    let address = low | u32::from(digits[5] ^ 0xF) << 12;
    let compare = if digit_count == 9 {
        let packed = digits[6] << 4 | digits[8];
        Some(packed.rotate_right(2) ^ 0xBA)
    } else {
        None
    };
    Ok(Patch::RomByte {
        address,
        value,
        compare,
    })
}

// GameShark SS VV LL HH carries a selector, a value and a little-endian address.
// Keep the selector in the high byte of the RAM patch address for the GB writer.
fn decode_gb_game_shark(code: &str) -> Result<Patch, DecodeError> {
    let mut bytes = [0; 8];
    let mut count = 0;
    for c in code.chars().filter(|c| *c != '-' && !c.is_whitespace()) {
        let digit = bytes.get_mut(count).ok_or(DecodeError::WrongLength)?;
        *digit = u8::try_from(c.to_digit(16).ok_or(DecodeError::BadHexDigit(c))?)
            .map_err(|_| DecodeError::BadHexDigit(c))?;
        count += 1;
    }
    if count != bytes.len() {
        return Err(DecodeError::WrongLength);
    }
    let [sel_hi, sel_lo, val_hi, val_lo, lo_hi, lo_lo, hi_hi, hi_lo] = bytes;
    let [selector, value, low, high] = [
        sel_hi << 4 | sel_lo,
        val_hi << 4 | val_lo,
        lo_hi << 4 | lo_lo,
        hi_hi << 4 | hi_lo,
    ];
    let patch = Patch::RamByte {
        address: u32::from_le_bytes([low, high, selector, 0]),
        value,
    };
    validate(System::GameBoy, patch)?;
    Ok(patch)
}

fn gb_ram_address(address: u32) -> bool {
    let [low, high, selector, reserved] = address.to_le_bytes();
    if reserved != 0 {
        return false;
    }
    match u16::from_le_bytes([low, high]) {
        0xa000..=0xbfff => matches!(selector, 0..=0xf | 0x80..=0x8f),
        0xc000..=0xcfff | 0xff80..=0xfffe => matches!(selector, 0 | 1),
        0xd000..=0xdfff => matches!(selector, 0 | 1 | 0x90..=0x97),
        _ => false,
    }
}

fn decode_sms_par(code: &str) -> Result<Patch, DecodeError> {
    let mut digits = [0u8; 8];
    let mut count = 0usize;
    for c in code.chars() {
        if c == '-' || c.is_whitespace() {
            continue;
        }
        if count >= 8 {
            return Err(DecodeError::WrongLength);
        }
        digits[count] = c.to_digit(16).map_or_else(
            || Err(DecodeError::BadHexDigit(c)),
            |v| Ok(u8::try_from(v).unwrap_or(0)),
        )?;
        count += 1;
    }
    if count != 8 {
        return Err(DecodeError::WrongLength);
    }
    let address = u32::from(digits[2]) << 12
        | u32::from(digits[3]) << 8
        | u32::from(digits[4]) << 4
        | u32::from(digits[5]);
    Ok(Patch::RamByte {
        address,
        value: digits[6] << 4 | digits[7],
    })
}

fn decode_snes_game_genie(code: &str) -> Result<Patch, DecodeError> {
    let mut nibbles = [0u8; 8];
    let mut count = 0usize;
    for c in code.chars() {
        if c == '-' || c.is_whitespace() {
            continue;
        }
        let upper = c.to_ascii_uppercase();
        let Some(pos) = SNES_GG_ALPHABET
            .iter()
            .position(|&symbol| char::from(symbol) == upper)
        else {
            return Err(DecodeError::BadCharacter(c));
        };
        if count >= 8 {
            return Err(DecodeError::WrongLength);
        }
        nibbles[count] = u8::try_from(pos).unwrap_or(0);
        count += 1;
    }
    if count != 8 {
        return Err(DecodeError::WrongLength);
    }
    let value = (nibbles[0] << 4) | nibbles[1];
    let raw = (u32::from(nibbles[2]) << 20)
        | (u32::from(nibbles[3]) << 16)
        | (u32::from(nibbles[4]) << 12)
        | (u32::from(nibbles[5]) << 8)
        | (u32::from(nibbles[6]) << 4)
        | u32::from(nibbles[7]);
    // Public Galoob SNES Game Genie 24-bit address transposition:
    // scrambled nibbles `ijkl qrst opab cduv wxef ghmn` -> clear `a..x`.
    let address = ((raw & 0x00_3C00) << 10)
        | ((raw & 0x00_003C) << 14)
        | ((raw & 0xF0_0000) >> 8)
        | ((raw & 0x00_0003) << 10)
        | ((raw & 0x00_C000) >> 6)
        | ((raw & 0x0F_0000) >> 12)
        | ((raw & 0x00_03C0) >> 6);
    Ok(Patch::RomByte {
        address,
        value,
        compare: None,
    })
}

/// Encode a 24-bit SNES logical address and replacement byte into an 8-symbol
/// Game Genie code (`XXXX-XXXX`). Returns `None` if `address > 0xFF_FFFF`.
#[must_use]
pub fn snes_encode_game_genie(address: u32, value: u8) -> Option<[u8; 9]> {
    if address > 0x00FF_FFFF {
        return None;
    }
    let raw = ((address & 0x00_F000) << 8)
        | ((address & 0x00_00F0) << 12)
        | ((address & 0x00_0300) << 6)
        | ((address & 0xF0_0000) >> 10)
        | ((address & 0x00_000F) << 6)
        | ((address & 0x0F_0000) >> 14)
        | ((address & 0x00_0C00) >> 10);
    let [b0, b1, b2, _] = raw.to_le_bytes();
    let nibbles = [
        usize::from(value >> 4),
        usize::from(value & 0xF),
        usize::from(b2 >> 4),
        usize::from(b2 & 0xF),
        usize::from(b1 >> 4),
        usize::from(b1 & 0xF),
        usize::from(b0 >> 4),
        usize::from(b0 & 0xF),
    ];
    Some([
        SNES_GG_ALPHABET[nibbles[0]],
        SNES_GG_ALPHABET[nibbles[1]],
        SNES_GG_ALPHABET[nibbles[2]],
        SNES_GG_ALPHABET[nibbles[3]],
        b'-',
        SNES_GG_ALPHABET[nibbles[4]],
        SNES_GG_ALPHABET[nibbles[5]],
        SNES_GG_ALPHABET[nibbles[6]],
        SNES_GG_ALPHABET[nibbles[7]],
    ])
}

fn decode_nes_game_genie(code: &str) -> Result<Patch, DecodeError> {
    let mut nibbles = [0u8; 8];
    let mut count = 0usize;
    for c in code.chars() {
        if c == '-' || c.is_whitespace() {
            continue;
        }
        let upper = c.to_ascii_uppercase();
        let Some(pos) = NES_GG_ALPHABET
            .iter()
            .position(|&symbol| char::from(symbol) == upper)
        else {
            return Err(DecodeError::BadCharacter(c));
        };
        if count >= 8 {
            return Err(DecodeError::WrongLength);
        }
        nibbles[count] = u8::try_from(pos).unwrap_or(0);
        count += 1;
    }
    if count != 6 && count != 8 {
        return Err(DecodeError::WrongLength);
    }
    let address = 0x8000
        | (u32::from(nibbles[3] & 7) << 12)
        | (u32::from(nibbles[4] & 8) << 8)
        | (u32::from(nibbles[5] & 7) << 8)
        | (u32::from(nibbles[1] & 8) << 4)
        | (u32::from(nibbles[2] & 7) << 4)
        | u32::from(nibbles[3] & 8)
        | u32::from(nibbles[4] & 7);
    let (value, compare) = if count == 6 {
        let value =
            ((nibbles[0] & 8) << 4) | ((nibbles[1] & 7) << 4) | (nibbles[5] & 8) | (nibbles[0] & 7);
        (value, None)
    } else {
        let value =
            ((nibbles[0] & 8) << 4) | ((nibbles[1] & 7) << 4) | (nibbles[7] & 8) | (nibbles[0] & 7);
        let compare =
            ((nibbles[6] & 8) << 4) | ((nibbles[7] & 7) << 4) | (nibbles[5] & 8) | (nibbles[6] & 7);
        (value, Some(compare))
    };
    Ok(Patch::RomByte {
        address,
        value,
        compare,
    })
}

/// Encode a NES cartridge ROM address (`$8000..=$FFFF`) and replacement byte
/// into a 6-letter NES Game Genie code (`APZLGITYEOXUKSVN`). Returns `None` if
/// `address` lies outside `$8000..=$FFFF`.
#[must_use]
pub fn nes_encode_game_genie_6(address: u32, value: u8) -> Option<[u8; 6]> {
    if !nes_is_rom(address) {
        return None;
    }
    let [lo, hi, _, _] = address.to_le_bytes();
    let nibbles = [
        usize::from(((value >> 4) & 8) | (value & 7)),
        usize::from(((lo >> 4) & 8) | ((value >> 4) & 7)),
        usize::from((lo >> 4) & 7),
        usize::from((lo & 8) | ((hi >> 4) & 7)),
        usize::from((hi & 8) | (lo & 7)),
        usize::from((value & 8) | (hi & 7)),
    ];
    Some([
        NES_GG_ALPHABET[nibbles[0]],
        NES_GG_ALPHABET[nibbles[1]],
        NES_GG_ALPHABET[nibbles[2]],
        NES_GG_ALPHABET[nibbles[3]],
        NES_GG_ALPHABET[nibbles[4]],
        NES_GG_ALPHABET[nibbles[5]],
    ])
}

/// Encode a NES cartridge ROM address (`$8000..=$FFFF`), replacement byte, and
/// compare byte into an 8-letter NES Game Genie code (`APZLGITYEOXUKSVN`).
/// Returns `None` if `address` lies outside `$8000..=$FFFF`.
#[must_use]
pub fn nes_encode_game_genie_8(address: u32, value: u8, compare: u8) -> Option<[u8; 8]> {
    if !nes_is_rom(address) {
        return None;
    }
    let [lo, hi, _, _] = address.to_le_bytes();
    let nibbles = [
        usize::from(((value >> 4) & 8) | (value & 7)),
        usize::from(((lo >> 4) & 8) | ((value >> 4) & 7)),
        usize::from(8 | ((lo >> 4) & 7)),
        usize::from((lo & 8) | ((hi >> 4) & 7)),
        usize::from((hi & 8) | (lo & 7)),
        usize::from((compare & 8) | (hi & 7)),
        usize::from(((compare >> 4) & 8) | (compare & 7)),
        usize::from((value & 8) | ((compare >> 4) & 7)),
    ];
    Some([
        NES_GG_ALPHABET[nibbles[0]],
        NES_GG_ALPHABET[nibbles[1]],
        NES_GG_ALPHABET[nibbles[2]],
        NES_GG_ALPHABET[nibbles[3]],
        NES_GG_ALPHABET[nibbles[4]],
        NES_GG_ALPHABET[nibbles[5]],
        NES_GG_ALPHABET[nibbles[6]],
        NES_GG_ALPHABET[nibbles[7]],
    ])
}

fn decode_24bit_par(code: &str) -> Result<Patch, DecodeError> {
    let mut digits = [0u8; 8];
    let mut count = 0usize;
    for c in code.chars() {
        if c == '-' || c.is_whitespace() {
            continue;
        }
        if count >= 8 {
            return Err(DecodeError::WrongLength);
        }
        digits[count] = c.to_digit(16).map_or_else(
            || Err(DecodeError::BadHexDigit(c)),
            |v| Ok(u8::try_from(v).unwrap_or(0)),
        )?;
        count += 1;
    }
    if count != 8 {
        return Err(DecodeError::WrongLength);
    }
    let address = (u32::from(digits[0]) << 20)
        | (u32::from(digits[1]) << 16)
        | (u32::from(digits[2]) << 12)
        | (u32::from(digits[3]) << 8)
        | (u32::from(digits[4]) << 4)
        | u32::from(digits[5]);
    let value = (digits[6] << 4) | digits[7];
    Ok(Patch::RamByte { address, value })
}

fn hex_text(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text)
}

fn parse_hex(text: &str, too_wide: DecodeError) -> Result<u32, DecodeError> {
    if text.is_empty() {
        return Err(DecodeError::WrongLength);
    }
    let mut value: u32 = 0;
    for c in text.chars() {
        let digit = c.to_digit(16).ok_or(DecodeError::BadHexDigit(c))?;
        value = value
            .checked_mul(16)
            .and_then(|v| v.checked_add(digit))
            .ok_or(too_wide)?;
    }
    Ok(value)
}

/// The largest cartridge image an Atari 2600 patch can address.
const ATARI_MAX_IMAGE: u32 = 0x0020_0000;
/// Longest Odyssey² cartridge image (16 KiB, eight banks).
const ODYSSEY2_MAX_IMAGE: u32 = 0x4000;

fn decode_image_byte(code: &str) -> Result<Patch, DecodeError> {
    let (address, value) = code
        .split_once([':', '='])
        .ok_or(DecodeError::MissingSeparator)?;
    let (address, value) = (hex_text(address), hex_text(value));
    if address.is_empty() || address.len() > 6 {
        return Err(DecodeError::AddressTooWide);
    }
    if !(1..=2).contains(&value.len()) {
        return Err(DecodeError::ValueTooWide);
    }
    Ok(Patch::RomByte {
        address: parse_hex(address, DecodeError::AddressTooWide)?,
        value: u8::try_from(parse_hex(value, DecodeError::ValueTooWide)?)
            .map_err(|_| DecodeError::ValueTooWide)?,
        compare: None,
    })
}

fn validate_a5200(patch: Patch) -> Result<(), DecodeError> {
    match patch {
        Patch::RamByte { address, .. } if address < 0x4000 => Ok(()),
        Patch::RomByte {
            address,
            compare: None,
            ..
        } if address >> 16 < 16 && (0x4000..=0xbfff).contains(&(address & 0xffff)) => Ok(()),
        _ => Err(DecodeError::OutOfRange("Atari 5200 DRAM or banked ROM")),
    }
}

/// CP1610 word-addressed RAM gate: a 16-bit word patch targets one word
/// address rather than two consecutive bytes. Scratch RAM (`$0100..=$01EF`) is
/// strictly 8 bits wide; candidate expansion/cartridge RAM ranges are further
/// checked against the mounted board and cell width in the session.
fn validate_intv(patch: Patch) -> Result<(), DecodeError> {
    match patch {
        Patch::RamByte { address, .. }
            if matches!(
                address,
                0x0100..=0x01EF
                    | 0x0200..=0x035F
                    | 0x0400..=0x0FFF
                    | 0x2000..=0x2FFF
                    | 0x4000..=0xFFFF
            ) =>
        {
            Ok(())
        }
        Patch::RamWord { address, .. }
            if matches!(
                address,
                0x0200..=0x035F | 0x0400..=0x0FFF | 0x2000..=0x2FFF | 0x4000..=0xFFFF
            ) =>
        {
            Ok(())
        }
        Patch::RamWord { address, .. } if matches!(address, 0x0100..=0x01EF) => {
            Err(DecodeError::OutOfRange("the 8-bit scratch RAM"))
        }
        Patch::RamByte { .. } | Patch::RamWord { .. } => {
            Err(DecodeError::OutOfRange("Intellivision RAM"))
        }
        _ => Err(DecodeError::OutOfRange("this system's memory")),
    }
}

fn decode_a5200_rom(code: &str) -> Result<Patch, DecodeError> {
    let (bank, write) = code.split_once(':').ok_or(DecodeError::MissingSeparator)?;
    let bank = parse_hex(hex_text(bank), DecodeError::AddressTooWide)?;
    let Patch::RamByte { address, value } = decode_raw(System::Atari5200, write)? else {
        return Err(DecodeError::ValueTooWide);
    };
    if bank >= 16 {
        return Err(DecodeError::OutOfRange("Atari 5200 ROM bank"));
    }
    let patch = Patch::RomByte {
        address: (bank << 16) | address,
        value,
        compare: None,
    };
    validate(System::Atari5200, patch)?;
    Ok(patch)
}

fn validate_atari_rom(
    system: System,
    address: u32,
    compare: Option<u8>,
) -> Result<(), DecodeError> {
    let fits = if system == System::Atari7800 {
        address < 0x0040_0000 && compare.is_none()
    } else {
        address < ATARI_MAX_IMAGE && (system != System::AtariXegs || compare.is_none())
    };
    fits.then_some(())
        .ok_or(DecodeError::OutOfRange("the cartridge image"))
}

// A physical, zero-based 16 KiB bank, offset within that bank, and byte.
fn decode_a7800_rom(code: &str) -> Result<Patch, DecodeError> {
    let (bank, rest) = code.split_once(':').ok_or(DecodeError::MissingSeparator)?;
    let (offset, value) = rest.split_once(':').ok_or(DecodeError::MissingSeparator)?;
    let bank = parse_hex(hex_text(bank), DecodeError::AddressTooWide)?;
    let offset = parse_hex(hex_text(offset), DecodeError::AddressTooWide)?;
    if bank > 255 || offset >= 0x4000 {
        return Err(DecodeError::OutOfRange("Atari 7800 ROM bank/offset"));
    }
    let value = u8::try_from(parse_hex(hex_text(value), DecodeError::ValueTooWide)?)
        .map_err(|_| DecodeError::ValueTooWide)?;
    Ok(Patch::RomByte {
        address: bank * 0x4000 + offset,
        value,
        compare: None,
    })
}

// The address uses a constant stride, independent of the installed bank geometry.
// Bank order is RCART0, RCART0 AUDIN, RCART1, RCART1 AUDIN.
fn decode_lynx_rom(code: &str) -> Result<Patch, DecodeError> {
    let (location, value) = code.rsplit_once(':').ok_or(DecodeError::MissingSeparator)?;
    let (bank, rest) = location
        .split_once(':')
        .ok_or(DecodeError::MissingSeparator)?;
    let (page, offset) = rest.split_once(':').ok_or(DecodeError::MissingSeparator)?;
    let bank = parse_hex(hex_text(bank), DecodeError::AddressTooWide)?;
    let page = parse_hex(hex_text(page), DecodeError::AddressTooWide)?;
    let offset = parse_hex(hex_text(offset), DecodeError::AddressTooWide)?;
    if bank >= 4 || page >= 256 || offset >= 2048 {
        return Err(DecodeError::OutOfRange("Lynx ROM bank/page/offset"));
    }
    let value = hex_text(value);
    if !(1..=2).contains(&value.len()) {
        return Err(DecodeError::ValueTooWide);
    }
    Ok(Patch::RomByte {
        address: (bank << 19) | (page << 11) | offset,
        value: u8::try_from(parse_hex(value, DecodeError::ValueTooWide)?)
            .map_err(|_| DecodeError::ValueTooWide)?,
        compare: None,
    })
}

fn decode_raw(system: System, code: &str) -> Result<Patch, DecodeError> {
    let (address, value) = code
        .split_once([':', '='])
        .ok_or(DecodeError::MissingSeparator)?;
    let address_text = hex_text(address);
    let value_text = hex_text(value);
    // A Master System address is exactly four digits: `1C000` must
    // not silently alias into the 16-bit map. A Mega Drive address
    // is at most six.
    let address_ok = match system {
        System::MegaDrive
        | System::NeoGeo
        | System::NeoGeoPocket
        | System::Snes
        | System::PcEngine => !address_text.is_empty() && address_text.len() <= 6,
        System::MasterSystem | System::GameBoy => address_text.len() == 4,
        System::Atari2600
        | System::Atari5200
        | System::AtariXegs
        | System::Atari7800
        | System::Odyssey2
        | System::Lynx
        | System::Nes
        | System::Intv => !address_text.is_empty() && address_text.len() <= 4,
        System::Tdo | System::Psx | System::VirtualBoy | System::ChannelF => {
            !address_text.is_empty() && address_text.len() <= 8
        }
        System::GameBoyAdvance => false,
    };
    if !address_ok {
        return Err(
            if system == System::MasterSystem && address_text.len() < 4 {
                DecodeError::WrongLength
            } else {
                DecodeError::AddressTooWide
            },
        );
    }
    let address = parse_hex(address_text, DecodeError::AddressTooWide)?;
    let value = parse_hex(value_text, DecodeError::ValueTooWide)?;
    match value_text.len() {
        1..=2 => Ok(Patch::RamByte {
            address,
            value: u8::try_from(value).map_err(|_| DecodeError::ValueTooWide)?,
        }),
        4 => Ok(Patch::RamWord {
            address,
            value: u16::try_from(value).map_err(|_| DecodeError::ValueTooWide)?,
        }),
        _ => Err(DecodeError::ValueTooWide),
    }
}

/// A named code as the user keeps it: the original text plus its enable
/// flag. The patch is decoded from the text on demand, so the stored
/// form stays exactly what the user typed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserCheat {
    pub name: alloc::string::String,
    pub kind: Kind,
    pub code: alloc::string::String,
    pub enabled: bool,
}

/// The enabled patches of one session, split by application point.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Patches {
    rom_words: Vec<(u32, u16)>,
    rom_bytes: Vec<(u32, u8, Option<u8>)>,
    ram: Vec<Patch>,
}

impl Patches {
    /// An empty set. Sessions start here and pay nothing for it.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Build the enabled set from decoded patches in list order. Later
    /// patches win over earlier ones at the same ROM address.
    #[must_use]
    pub fn from_patches(patches: impl IntoIterator<Item = Patch>) -> Self {
        let mut set = Self::new();
        for patch in patches {
            match patch {
                Patch::RomWord { address, value } => set.rom_words.push((address, value)),
                Patch::RomByte {
                    address,
                    value,
                    compare,
                } => set.rom_bytes.push((address, value, compare)),
                ram @ (Patch::RamByte { .. } | Patch::RamWord { .. }) => set.ram.push(ram),
            }
        }
        set
    }

    /// Every patch: ROM words, ROM bytes, then RAM, each kind in list order.
    /// [`Self::from_patches`] builds the same set from it.
    pub fn patches(&self) -> impl Iterator<Item = Patch> + '_ {
        let words = self
            .rom_words
            .iter()
            .map(|&(address, value)| Patch::RomWord { address, value });
        let bytes = self
            .rom_bytes
            .iter()
            .map(|&(address, value, compare)| Patch::RomByte {
                address,
                value,
                compare,
            });
        words.chain(bytes).chain(self.ram.iter().copied())
    }

    /// True when nothing is enabled. The hot paths test this first and
    /// skip every lookup when it is true.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rom_words.is_empty() && self.rom_bytes.is_empty() && self.ram.is_empty()
    }

    /// True when no ROM patch can match a cartridge read.
    #[must_use]
    pub fn rom_is_empty(&self) -> bool {
        self.rom_words.is_empty() && self.rom_bytes.is_empty()
    }

    /// True when no RAM patch applies on a field. Callers skip the
    /// per-field RAM work entirely then.
    #[must_use]
    pub fn ram_is_empty(&self) -> bool {
        self.ram.is_empty()
    }

    /// Check the entire enabled set against one console's address map.
    ///
    /// # Errors
    /// Returns the first patch outside the console's supported regions.
    pub fn validate_for(&self, system: System) -> Result<(), DecodeError> {
        for &(address, value) in &self.rom_words {
            validate(system, Patch::RomWord { address, value })?;
        }
        for &(address, value, compare) in &self.rom_bytes {
            validate(
                system,
                Patch::RomByte {
                    address,
                    value,
                    compare,
                },
            )?;
        }
        for &patch in &self.ram {
            validate(system, patch)?;
        }
        Ok(())
    }

    /// Discard kinds the running composition cannot apply.
    pub fn retain_supported(&mut self, support: Support) {
        if !support.rom {
            self.rom_words.clear();
            self.rom_bytes.clear();
        }
        if !support.ram {
            self.ram.clear();
        }
    }

    /// The replacement word for a ROM read at `address`, if a patch
    /// targets it. Call only when [`Self::rom_is_empty`] is false.
    #[must_use]
    pub fn rom_word(&self, address: u32) -> Option<u16> {
        self.rom_words
            .iter()
            .rev()
            .find(|(target, _)| *target == address)
            .map(|(_, value)| *value)
    }

    /// The replacement byte for a ROM read at `address`, if a patch
    /// targets it and its compare byte matches `current`.
    #[must_use]
    pub fn rom_byte(&self, address: u32, current: u8) -> Option<u8> {
        self.rom_bytes
            .iter()
            .rev()
            .find(|(target, _, compare)| {
                *target == address && compare.is_none_or(|expected| expected == current)
            })
            .map(|(_, value, _)| *value)
    }

    /// Iterate over the physical ROM locations of a set validated for Lynx.
    /// Each item carries bank, page, in-page offset and byte, in code order.
    pub fn lynx_rom_writes(&self) -> impl Iterator<Item = (u8, u8, u16, u8)> + '_ {
        self.rom_bytes.iter().map(|&(address, value, _)| {
            let bank = u8::try_from((address >> 19) & 3).unwrap_or(0);
            let page = u8::try_from((address >> 11) & 255).unwrap_or(0);
            let offset = u16::try_from(address & 2047).unwrap_or(0);
            (bank, page, offset, value)
        })
    }

    /// The RAM writes for one field, in list order.
    #[must_use]
    pub fn ram_writes(&self) -> &[Patch] {
        &self.ram
    }

    /// Byte-wide ROM read patches `(address, value, compare)` in list order.
    #[must_use]
    pub fn rom_bytes(&self) -> &[(u32, u8, Option<u8>)] {
        &self.rom_bytes
    }
}

/// A guest memory the engine can write, in the system's own addressing.
pub trait Memory {
    /// Write one byte at a system address. Addresses outside RAM are
    /// ignored by the implementation.
    fn write_byte(&mut self, address: u32, value: u8);

    /// Write a whole word's bytes, or none of them. The default
    /// writes byte by byte; a bounded region overrides it so a word
    /// at the region's last byte is skipped whole instead of
    /// half-applying or wrapping to offset zero.
    fn write_word(&mut self, address: u32, bytes: [u8; 2]) {
        self.write_byte(address, bytes[0]);
        self.write_byte(address.wrapping_add(1), bytes[1]);
    }
}

/// Apply one field of RAM patches to `memory`. Word writes use the
/// system's native byte order.
pub fn apply_ram(system: System, patches: &Patches, memory: &mut impl Memory) {
    for patch in patches.ram_writes() {
        match *patch {
            Patch::RamByte { address, value } => memory.write_byte(address, value),
            Patch::RamWord { address, value } => {
                let bytes = match system {
                    System::MegaDrive | System::NeoGeo | System::Tdo | System::Intv => {
                        value.to_be_bytes()
                    }
                    System::Lynx
                    | System::MasterSystem
                    | System::Atari2600
                    | System::Atari5200
                    | System::AtariXegs
                    | System::Atari7800
                    | System::Odyssey2
                    | System::NeoGeoPocket
                    | System::GameBoy
                    | System::Snes
                    | System::Nes
                    | System::PcEngine
                    | System::GameBoyAdvance
                    | System::Psx
                    | System::VirtualBoy
                    | System::ChannelF => value.to_le_bytes(),
                };
                memory.write_word(address, bytes);
            }
            Patch::RomWord { .. } | Patch::RomByte { .. } => {}
        }
    }
}

/// One games-index cheat entry as a host reads it, with the hashes that bind
/// it to a ROM image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IndexEntry<'a> {
    /// The ROM SHA-1 the index served this entry under (the index key).
    pub served_for: [u8; 20],
    /// The `validated_sha1` the entry records, when the index carries it.
    /// When present it must equal the running ROM as well.
    pub validated: Option<[u8; 20]>,
    /// The games-index kind string (`ram`, ...).
    pub kind: &'a str,
    /// The code strings of the entry, applied together.
    pub codes: &'a [&'a str],
}

/// Why [`admit_index_entry`] refused an entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmitError {
    /// The entry was served for, or validated against, a different ROM.
    HashMismatch,
    /// The hash is all zero: the schematic example, never a real ROM.
    PlaceholderHash,
    /// The kind string is not one this crate knows.
    UnknownKind,
    /// The entry carries no codes.
    NoCodes,
    /// A code did not decode, or lies outside the system's RAM.
    Code(DecodeError),
    GbaList(gba::ListError),
}

impl fmt::Display for AdmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HashMismatch => f.write_str("These codes were written for a different ROM."),
            Self::PlaceholderHash => f.write_str("The ROM hash is a placeholder."),
            Self::UnknownKind => f.write_str("Unknown code type."),
            Self::NoCodes => f.write_str("This entry has no codes."),
            Self::Code(error) => error.fmt(f),
            Self::GbaList(error) => error.fmt(f),
        }
    }
}

/// Admit one games-index entry for the ROM that is running: every hash the
/// entry carries must equal `rom_sha1`, the kind must be known, and every
/// code must decode and pass [`validate`] for `system`. The whole entry is
/// refused when any check fails, so a half-valid set never applies.
///
/// # Errors
/// Returns the first reason the entry cannot run on this ROM.
pub fn admit_index_entry(
    system: System,
    rom_sha1: &[u8; 20],
    entry: &IndexEntry<'_>,
) -> Result<Vec<Patch>, AdmitError> {
    check_index_hash(rom_sha1, entry)?;
    let kind = Kind::from_key(entry.kind).ok_or(AdmitError::UnknownKind)?;
    if entry.codes.is_empty() {
        return Err(AdmitError::NoCodes);
    }
    entry
        .codes
        .iter()
        .map(|code| {
            let patch = decode(system, kind, code).map_err(AdmitError::Code)?;
            validate(system, patch).map_err(AdmitError::Code)?;
            Ok(patch)
        })
        .collect()
}

fn check_index_hash(rom_sha1: &[u8; 20], entry: &IndexEntry<'_>) -> Result<(), AdmitError> {
    if rom_sha1 == &[0u8; 20] || entry.served_for == [0u8; 20] || entry.validated == Some([0u8; 20])
    {
        return Err(AdmitError::PlaceholderHash);
    }
    if &entry.served_for != rom_sha1 || entry.validated.is_some_and(|hash| &hash != rom_sha1) {
        return Err(AdmitError::HashMismatch);
    }
    Ok(())
}

/// Admit one complete GBA games-index entry using the shared ROM hash gate.
/// A generic `par` or `game-shark` label uses safe device-format detection.
/// Explicit Action Replay format keys can also select unmarked or raw lists.
///
/// # Errors
/// Returns the hash, kind or first source-line error.
pub fn admit_gba_index_entry(
    rom_sha1: &[u8; 20],
    entry: &IndexEntry<'_>,
) -> Result<gba::Program, AdmitError> {
    check_index_hash(rom_sha1, entry)?;
    if entry.codes.is_empty() {
        return Err(AdmitError::NoCodes);
    }
    let kind = match Kind::from_index_key(System::GameBoyAdvance, entry.kind) {
        Some(Kind::GameGenie) | None => return Err(AdmitError::UnknownKind),
        Some(kind) => kind,
    };
    gba::decode_list(kind, &entry.codes.join("\n")).map_err(AdmitError::GbaList)
}
