// SPDX-License-Identifier: MPL-2.0
//! Game Boy boot ROM overlay — Sharp DMG/MGB/SGB/SGB2 and CGB, AGB in GB mode.
//!
//! ## Used in
//!
//! DMG0, DMG, MGB, SGB, SGB2, CGB0, CGB and the later AGB GB-mode boot
//! profile. Firmware revision and CPU revision are separate identities.
//! The SNES-side firmware on SGB/SGB2 has its own identity. \[1]\[2]
//!
//! ## Overview
//!
//! Reset starts the SM83 at $0000 with the internal ROM visible. Firmware
//! initializes the board, can draw a splash and play an APU chime, and
//! hands control to the cartridge with a one-way overlay latch. The DMG,
//! SGB and colour families have different startup sequences. Count time in
//! normal-speed SM83 T-cycles, four per M-cycle, and count LCD `VBlank` edges
//! separately. The [firmware contract](https://github.com/Tower-of-Power/topemu/tree/main/firmware/gb-boot)
//! gives per-role timing, handover values, official SHA-1s and the full
//! compatibility palette fact tables. R-SYS (#761) owns the board reset and
//! handover state. \[1]\[2]\[5]\[6]
//!
//! ## Register / port map
//!
//! ```text
//! Address     | Access | Boot role
//! ------------+--------+--------------------------------------------------
//! $0000-$00FF | R      | Overlay on all profiles until BANK bit 0 is set
//! $0100-$01FF | cart   | Cartridge window, including header, at all times
//! $0200-$08FF | R      | Second overlay range on colour profiles until BANK
//! $FF00       | R/W    | JOYP, palette buttons or SGB header packet output
//! $FF4C       | W boot | KEY0/SYS, colour CPU compatibility mode selection
//! $FF50       | R/W    | BANK, bit 0 sticky BOOT_OFF, bits 7-1 read as ones
//! $FF68-$FF6B | R/W    | BG/OBJ colour palette index and data ports
//! $FF6C       | R/W    | OPRI bit 0, 0 = OAM order, 1 = DMG X order
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Firmware identity.** Select the SHA-1 for the requested role:
//!    `gb-dmg0`, `gb-dmg`, `gb-mgb`, `gb-sgb`, `gb-sgb2`, `gb-cgb0`,
//!    `gb-cgb` or `gb-agb`. Validate official, user-supplied media before
//!    mapping. Open firmware is project-authored per role with a distinct
//!    SHA-1. The conventional colour dump has offsets through $08FF but
//!    only 2,048 mapped bytes. The monochrome file maps all 256 bytes.
//!    The overlay is board state, independent of which class of firmware
//!    is loaded. Cold reset remaps it. \[1]\[2]\[3]\[4]
//! 2. **Disable and handover.** Set BANK only with a write carrying bit 0
//!    high. Later writes cannot clear it. On DMG, active overlay accesses
//!    leave the external cartridge bus idle (hw-measured, GB-CTR).
//!    The final instruction starts at $00FE and finishes with PC=$0100,
//!    before the first cartridge fetch. A and the write value are $01 for
//!    DMG0/DMG/SGB, $FF for MGB/SGB2 and $11 on colour. Compare SP=$FFFE,
//!    CPU flags and register pairs, full DIV phase, LCD dot/mode, APU state,
//!    RAM masks, palettes, KEY0 and OPRI at that cut. \[1]\[2]\[3]\[5]
//! 3. **DMG family.** Clear VRAM, expand the 48-byte header logo, build its
//!    tilemap and scroll 100 steps followed by a 32-step hold. CH1 triggers
//!    twice near the scroll end. DMG0 checks the full logo, then the
//!    header checksum before displaying the logo, omits the mark tile
//!    and blinks on failure. DMG/MGB check after animation and leave the
//!    splash displayed on failure. The checksum is the low byte of
//!    $19 + sum($0134–$014C) + [$014D], which must be zero. DMG/MGB leave
//!    F=$80 for checksum byte zero and F=$B0 otherwise on success.
//!    (Public analysis and hardware register probes.) \[1]\[2]\[5]\[6]
//! 4. **SGB family.** Clear VRAM and set up a static cartridge logo. Send
//!    $0104–$014F via six JOYP packets with four `VBlank` waits after each.
//!    Zero bits take one extra M-cycle, so elapsed time depends on the
//!    header. The hardware bootstrap sets the sound period without
//!    triggering the channel. The SNES host checks the logo and checksum
//!    and can reset the GB CPU on failure. The GB-side boot ROM hands over
//!    without either check. (Single-source analysis with Pan Docs.) \[1]\[6]
//! 5. **Colour family.** Clear both VRAM banks, WRAM bank 2 and OAM, expand
//!    the logo and retain the header copy in HRAM. CGB0/CGB reread the
//!    cartridge for the small splash logo, while the scoped AGB revision
//!    draws it from the copy. Animate for 68 two-VBlank iterations before
//!    any input extension and play the two-note CH1 chime. Before fading,
//!    compare only $0104–$011B from the HRAM copy, then check the header
//!    checksum. Failure leaves BANK clear. Success progresses through a
//!    38-step fade, GDMA cleanup and one last wait for `VBlank` before mode
//!    selection. CGB0 leaves wave RAM as powered on and writes extra
//!    WRAM workspace. CGB and AGB write alternating $00/$FF wave RAM.
//!    (Independent official ROM analysis.) \[1]\[6]
//! 6. **Compatibility.** Late in boot, write raw $0143 to KEY0 when bit 7
//!    is set. Otherwise write KEY0=$04, then OPRI=$01, then BG0/OBJ0/OBJ1.
//!    KEY0 is write-locked at BANK. Use `SameBoy`'s boot-time availability
//!    of palette ports even after switching KEY0 (single-source `SameBoy`).
//!    AGB leaves B=$01 in native mode and the gated title sum plus one in
//!    DMG mode. The corresponding increment determines flags. \[1]\[3]\[6]
//! 7. **DMG colourisation.** For old licensee $01 or old $33 plus ASCII
//!    `"01"` at $0144–$0145, sum $0134–$0143 modulo 256. Select by sum
//!    and for collisions by the literal fourth title byte ($0137).
//!    Other carts and misses use the default. Sums $43 and $58 restore
//!    the DMG logo map. During DMG-mode animation a sampled direction
//!    alone or with A or B can override all three output palettes. The
//!    README specifies the 94 slots, twelve combinations and the
//!    resolved RGB555 data. \[1]\[6]\[7]
//! 8. **Open firmware.** Draw from cartridge logo reads and accept malformed
//!    logos and checksums. Target official per-role successful handover
//!    through executed firmware, including the register and timing cut,
//!    and record all measured differences when #793 and #804 land.
//!    The author of this research may also implement #793 or #804.
//!    Claims require the gate to qualify the open SHA-1 and policy.
//!    Fast boot is separate and refused under claims. \[8]
//!
//! ## Known unknowns
//!
//! - U-2046 — DMG0/DMG/MGB absolute cut and colour overlay write strobes.
//! - U-2047 — SGB/SGB2 header-dependent cut and SNES host timing.
//! - U-2048 — Colour cut, late palette input timing and native AGB flags.
//! - U-2049 — Internal APU/PPU phase and exact written-memory footprint.
//!
//! ## References
//!
//! 1. [Pan Docs, Power-Up Sequence and CGB Registers](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b/src),
//!    `Power_Up_Sequence.md:3–145,209–345`, `CGB_Registers.md:138–182`.
//! 2. [Gekkio, GB: Complete Technical Reference](https://github.com/Gekkio/gb-ctr/blob/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21/chapter/peripherals/boot-rom.typ),
//!    `chapter/peripherals/boot-rom.typ:3–84`.
//! 3. [SameBoy v1.0.5](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/gb.c:255–274,1644–1683`, `Core/memory.c:271–285,695–720,1448–1457,1629–1637`.
//! 4. [GBDev public boot ROM hash catalogue](https://gbdev.gg8.se/files/roms/bootroms/?S=A),
//!    SHA-1 catalogue entries.
//! 5. [nitro2k01, Whichboot hardware results](https://github.com/nitro2k01/whichboot.gb/blob/137c95da733c68f3aa4f835446f5ef658fe6117c/README.md#reference-values-for-hardware),
//!    `README.md:64–72,114–256`, `src/whichboot.asm:644–655`.
//! 6. [ISSOtm, annotated official boot behaviour](https://codeberg.org/ISSOtm/gb-bootroms/src/commit/e10154ee7962873d9fa7ec02be6a6d4299bad208/src),
//!    `dmg.asm:34–192,220–230,263–301`, `sgb.asm:34–172,211–217`,
//!    `cgb.asm:73–171,205–239,289–453,610–646,726–819,960–1072,1097–1278`.
//! 7. [File Formats, palette observations](https://fileformats.org/code/firmware/gb/palettes/)
//!    and [The Cutting Room Floor, palette configurations](https://tcrf.net/Notes:Game_Boy_Color_Bootstrap_ROM),
//!    colour triplets and manual selection.
//! 8. [TopEmu ADR-0005, integrity gate](https://github.com/Tower-of-Power/topemu/blob/main/docs/adr/0005-presentation-enhancement-integrity.md#10-integrity),
//!    sections 10.2–10.3, and [issue #766](https://github.com/Tower-of-Power/topemu/issues/766).

use alloc::boxed::Box;
use sha1::{Digest, Sha1};
use sha2::Sha256;
use top_sm83::Registers;
use top_state::Pod;

use crate::board::GbProfile;

/// Stored byte length of a monochrome boot ROM (`$0000–$00FF`).
pub const MONO_BOOT_LEN: usize = 256;
/// Stored byte length of a conventional colour boot ROM (`$0000–$00FF`,
/// unused `$0100–$01FF` hole, `$0200–$08FF`).
pub const COLOR_BOOT_LEN: usize = 2304;

/// The eight boot-ROM firmware roles frozen by ADR-0025 §1.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum BootRole {
    Dmg0 = 0,
    Dmg = 1,
    Mgb = 2,
    Sgb = 3,
    Sgb2 = 4,
    Cgb0 = 5,
    Cgb = 6,
    Agb = 7,
}

impl BootRole {
    /// Stable role name from ADR-0025 §1.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Dmg0 => "gb-dmg0",
            Self::Dmg => "gb-dmg",
            Self::Mgb => "gb-mgb",
            Self::Sgb => "gb-sgb",
            Self::Sgb2 => "gb-sgb2",
            Self::Cgb0 => "gb-cgb0",
            Self::Cgb => "gb-cgb",
            Self::Agb => "gb-agb",
        }
    }

    /// Whether this role uses the split 2,304-byte colour boot ROM layout.
    #[must_use]
    pub const fn is_color(self) -> bool {
        matches!(self, Self::Cgb0 | Self::Cgb | Self::Agb)
    }

    /// Exact stored image length required for this role.
    #[must_use]
    pub const fn expected_len(self) -> usize {
        if self.is_color() {
            COLOR_BOOT_LEN
        } else {
            MONO_BOOT_LEN
        }
    }
}

/// Firmware provenance class bound into machine identity (ADR-0025 §§5, 6.1).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum BootClass {
    /// User-supplied official boot ROM verified by SHA-1.
    Official = 0,
    /// Project-authored test-only boot stub executed from `$0000`.
    TestStub = 1,
    /// Fast deterministic handover at PC `$0100` without executing a boot ROM.
    DeterministicHandover = 2,
    /// Project-authored reproducible RGBDS open boot ROM (`firmware/gb-boot`),
    /// ineligible for ADR-0005 claims until separately qualified by the gate.
    Open = 3,
}

impl BootClass {
    /// Whether this firmware provenance class is eligible for ADR-0005
    /// Hardcore, Ranked and Verify claims without separate gate qualification.
    #[must_use]
    pub const fn claim_eligible(self) -> bool {
        matches!(self, Self::Official)
    }
}

/// One official boot ROM identity entry (`firmware/gb-boot/README.md`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OfficialBootEntry {
    pub role: BootRole,
    pub len: usize,
    pub sha1: [u8; 20],
}

/// Official boot ROM SHA-1 catalogue (zero vendor bytes; digests only).
pub const OFFICIAL_CATALOG: [OfficialBootEntry; 8] = [
    OfficialBootEntry {
        role: BootRole::Dmg0,
        len: MONO_BOOT_LEN,
        sha1: [
            0x8b, 0xd5, 0x01, 0xe3, 0x19, 0x21, 0xe9, 0x60, 0x17, 0x88, 0x31, 0x6d, 0xbd, 0x3c,
            0xe9, 0x83, 0x3a, 0x97, 0xbc, 0xbc,
        ],
    },
    OfficialBootEntry {
        role: BootRole::Dmg,
        len: MONO_BOOT_LEN,
        sha1: [
            0x4e, 0xd3, 0x1e, 0xc6, 0xb0, 0xb1, 0x75, 0xbb, 0x10, 0x9c, 0x0e, 0xb5, 0xfd, 0x3d,
            0x19, 0x3d, 0xa8, 0x23, 0x33, 0x9f,
        ],
    },
    OfficialBootEntry {
        role: BootRole::Mgb,
        len: MONO_BOOT_LEN,
        sha1: [
            0x4e, 0x68, 0xf9, 0xda, 0x03, 0xc3, 0x10, 0xe8, 0x4c, 0x52, 0x36, 0x54, 0xb9, 0x02,
            0x6e, 0x51, 0xf2, 0x6c, 0xe7, 0xf0,
        ],
    },
    OfficialBootEntry {
        role: BootRole::Sgb,
        len: MONO_BOOT_LEN,
        sha1: [
            0xaa, 0x2f, 0x50, 0xa7, 0x7d, 0xfb, 0x48, 0x23, 0xda, 0x96, 0xba, 0x99, 0x30, 0x90,
            0x85, 0xa3, 0xc6, 0x27, 0x85, 0x15,
        ],
    },
    OfficialBootEntry {
        role: BootRole::Sgb2,
        len: MONO_BOOT_LEN,
        sha1: [
            0x93, 0x40, 0x7e, 0xa1, 0x0d, 0x2f, 0x30, 0xab, 0x96, 0xa3, 0x14, 0xd8, 0xec, 0xa4,
            0x4f, 0xe1, 0x60, 0xae, 0xa7, 0x34,
        ],
    },
    OfficialBootEntry {
        role: BootRole::Cgb0,
        len: COLOR_BOOT_LEN,
        sha1: [
            0xdf, 0x5a, 0x0d, 0x2d, 0x49, 0xde, 0x38, 0xfb, 0xd3, 0x1c, 0xc2, 0xaa, 0xb8, 0xe6,
            0x2c, 0x85, 0x50, 0xe6, 0x55, 0xc0,
        ],
    },
    OfficialBootEntry {
        role: BootRole::Cgb,
        len: COLOR_BOOT_LEN,
        sha1: [
            0x12, 0x93, 0xd6, 0x8b, 0xf9, 0x64, 0x3b, 0xc4, 0xf3, 0x69, 0x54, 0xc1, 0xe8, 0x0e,
            0x38, 0xf3, 0x98, 0x64, 0x52, 0x8d,
        ],
    },
    OfficialBootEntry {
        role: BootRole::Agb,
        len: COLOR_BOOT_LEN,
        sha1: [
            0xfa, 0x52, 0x87, 0xe2, 0x4b, 0x0f, 0xa5, 0x33, 0xb3, 0xb5, 0xef, 0x2b, 0x28, 0xa8,
            0x12, 0x45, 0x34, 0x6c, 0x1a, 0x0f,
        ],
    },
];

/// One project-authored open boot ROM identity entry (`firmware/gb-boot`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OpenBootEntry {
    pub role: BootRole,
    pub len: usize,
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
    /// Open boot ROMs stay ineligible for ADR-0005 claims until qualified.
    pub claim_eligible: bool,
}

/// Project-authored open boot ROM catalogue (`firmware/gb-boot`, digests only).
pub const OPEN_CATALOG: [OpenBootEntry; 4] = [
    OpenBootEntry {
        role: BootRole::Dmg,
        len: MONO_BOOT_LEN,
        sha1: [
            0xa2, 0xe1, 0xbe, 0x3a, 0xde, 0xa2, 0x45, 0xc9, 0x16, 0x4d, 0xdc, 0x60, 0xfa, 0xf2,
            0x6f, 0xa3, 0xf8, 0xf8, 0xa9, 0x7b,
        ],
        sha256: [
            0x71, 0x4a, 0x84, 0xad, 0x03, 0xbc, 0xd4, 0x7a, 0xad, 0x0a, 0x2c, 0x39, 0x2e, 0x76,
            0x97, 0xdf, 0x09, 0xad, 0x9e, 0x7c, 0x8f, 0x75, 0x26, 0x94, 0x69, 0x77, 0x44, 0xb1,
            0xcc, 0x6f, 0x59, 0xd3,
        ],
        claim_eligible: false,
    },
    OpenBootEntry {
        role: BootRole::Mgb,
        len: MONO_BOOT_LEN,
        sha1: [
            0xdf, 0x98, 0x10, 0x97, 0xb8, 0xdc, 0xbb, 0x3d, 0xed, 0x4a, 0xae, 0xde, 0xef, 0xd9,
            0x9d, 0xdb, 0xbb, 0x1e, 0x50, 0x10,
        ],
        sha256: [
            0xef, 0x45, 0x88, 0x89, 0x36, 0x5b, 0x1f, 0xd5, 0x40, 0xde, 0xbe, 0xf0, 0xc1, 0xd7,
            0xe4, 0x9c, 0x87, 0xdf, 0x9a, 0x46, 0x63, 0xc5, 0xcc, 0x96, 0xe2, 0x68, 0xe4, 0x6c,
            0x10, 0xf2, 0x42, 0x6d,
        ],
        claim_eligible: false,
    },
    OpenBootEntry {
        role: BootRole::Cgb,
        len: COLOR_BOOT_LEN,
        sha1: [
            0x89, 0xaa, 0xb3, 0xe8, 0xfc, 0x7d, 0xce, 0xd1, 0x06, 0x85, 0xe5, 0xb7, 0xcc, 0x32,
            0x97, 0x27, 0x38, 0xd8, 0x9a, 0x6d,
        ],
        sha256: [
            0x81, 0x5d, 0xbc, 0x88, 0x70, 0x97, 0x8c, 0x4f, 0x82, 0x6a, 0x98, 0x2b, 0x05, 0xe6,
            0x2c, 0x8f, 0xc1, 0x31, 0x10, 0x00, 0xcb, 0x36, 0x41, 0x82, 0x2d, 0x64, 0x83, 0x9e,
            0xf4, 0x30, 0xda, 0xc9,
        ],
        claim_eligible: false,
    },
    OpenBootEntry {
        role: BootRole::Agb,
        len: COLOR_BOOT_LEN,
        sha1: [
            0x27, 0xde, 0xab, 0xa0, 0xb1, 0x71, 0x27, 0x73, 0x1b, 0x36, 0x09, 0x0e, 0x72, 0x33,
            0xf7, 0x08, 0x25, 0x7b, 0xf3, 0x22,
        ],
        sha256: [
            0x1b, 0x9b, 0x58, 0x0f, 0x05, 0xa0, 0xda, 0x4e, 0x98, 0x31, 0x92, 0x53, 0x52, 0x6b,
            0xf6, 0x09, 0xae, 0x0e, 0x32, 0x2a, 0x12, 0x5e, 0x23, 0x9c, 0x60, 0x0b, 0xaf, 0x79,
            0x7e, 0xab, 0x6a, 0x29,
        ],
        claim_eligible: false,
    },
];

/// Boot ROM validation errors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootError {
    WrongLength { expected: usize, found: usize },
    WrongRole { expected: BootRole, found: BootRole },
    UnknownDigest([u8; 20]),
}

/// Resolve an official boot ROM strictly by byte length and SHA-1 digest.
///
/// # Errors
/// Rejects wrong lengths (including packed 2,048-byte colour dumps), unknown
/// digests, and valid images belonging to a different role.
pub fn resolve_official(role: BootRole, bytes: &[u8]) -> Result<OfficialBootEntry, BootError> {
    let expected = role.expected_len();
    if bytes.len() != expected {
        return Err(BootError::WrongLength {
            expected,
            found: bytes.len(),
        });
    }
    let digest: [u8; 20] = Sha1::digest(bytes).into();
    let Some(entry) = OFFICIAL_CATALOG
        .into_iter()
        .find(|entry| entry.len == bytes.len() && entry.sha1 == digest)
    else {
        return Err(BootError::UnknownDigest(digest));
    };
    if entry.role != role {
        return Err(BootError::WrongRole {
            expected: role,
            found: entry.role,
        });
    }
    Ok(entry)
}

/// Resolve a project-authored open boot ROM strictly by byte length, SHA-1,
/// and SHA-256 digest.
///
/// # Errors
/// Rejects wrong lengths, unrecognized digests (including official images),
/// and valid open images belonging to a different role.
pub fn resolve_open(role: BootRole, bytes: &[u8]) -> Result<OpenBootEntry, BootError> {
    let expected = role.expected_len();
    if bytes.len() != expected {
        return Err(BootError::WrongLength {
            expected,
            found: bytes.len(),
        });
    }
    let sha1: [u8; 20] = Sha1::digest(bytes).into();
    let sha256: [u8; 32] = Sha256::digest(bytes).into();
    let Some(entry) = OPEN_CATALOG
        .into_iter()
        .find(|entry| entry.len == bytes.len() && entry.sha1 == sha1 && entry.sha256 == sha256)
    else {
        return Err(BootError::UnknownDigest(sha1));
    };
    if entry.role != role {
        return Err(BootError::WrongRole {
            expected: role,
            found: entry.role,
        });
    }
    Ok(entry)
}

/// Boot configuration supplied at `System<Gb>` power-on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BootSource {
    /// Run a verified user-supplied official boot ROM from PC `$0000`.
    Official(Box<[u8]>),
    /// Run a verified project-authored open boot ROM from PC `$0000`
    /// (`firmware/gb-boot`; ineligible for ADR-0005 claims until qualified).
    Open(Box<[u8]>),
    /// Run a project-authored test-only boot stub from PC `$0000`.
    TestStub(Box<[u8]>),
    /// Start directly at the R-SYS/R-BOOT deterministic handover cut (PC `$0100`).
    DeterministicHandover,
}

/// Validated boot firmware image bound to the running machine.
#[derive(Clone, Debug)]
pub struct BootRom {
    pub role: BootRole,
    pub class: BootClass,
    pub sha1: [u8; 20],
    rom: Option<Box<[u8]>>,
}

impl BootRom {
    /// Validate and construct the boot ROM image for `profile`.
    ///
    /// # Errors
    /// Rejects malformed official images or wrong-sized test stubs.
    pub fn resolve(profile: GbProfile, source: BootSource) -> Result<Self, BootError> {
        let role = profile.default_boot_role();
        match source {
            BootSource::Official(bytes) => {
                let entry = resolve_official(role, &bytes)?;
                Ok(Self {
                    role,
                    class: BootClass::Official,
                    sha1: entry.sha1,
                    rom: Some(bytes),
                })
            }
            BootSource::Open(bytes) => {
                let entry = resolve_open(role, &bytes)?;
                Ok(Self {
                    role,
                    class: BootClass::Open,
                    sha1: entry.sha1,
                    rom: Some(bytes),
                })
            }
            BootSource::TestStub(bytes) => {
                let expected = role.expected_len();
                if bytes.len() != expected {
                    return Err(BootError::WrongLength {
                        expected,
                        found: bytes.len(),
                    });
                }
                let sha1: [u8; 20] = Sha1::digest(&bytes).into();
                Ok(Self {
                    role,
                    class: BootClass::TestStub,
                    sha1,
                    rom: Some(bytes),
                })
            }
            BootSource::DeterministicHandover => Ok(Self {
                role,
                class: BootClass::DeterministicHandover,
                sha1: [0; 20],
                rom: None,
            }),
        }
    }

    /// Whether cold boot executes from PC `$0000` with the overlay mapped.
    #[must_use]
    pub const fn has_rom(&self) -> bool {
        self.rom.is_some()
    }

    /// The bytes of the image. `None` for a deterministic handover.
    #[must_use]
    pub fn image(&self) -> Option<&[u8]> {
        self.rom.as_deref()
    }

    /// Whether this bound firmware provenance is eligible for ADR-0005 claims
    /// without separate gate qualification.
    #[must_use]
    pub const fn claim_eligible(&self) -> bool {
        self.class.claim_eligible()
    }

    /// Whether `addr` falls inside the boot ROM overlay window for `profile`.
    ///
    /// `$0100–$01FF` always remains mapped to the cartridge header window.
    #[must_use]
    pub const fn covers_addr(profile: GbProfile, addr: u16) -> bool {
        if addr <= 0x00ff {
            true
        } else {
            profile.is_color() && matches!(addr, 0x0200..=0x08ff)
        }
    }

    /// Read a byte from the boot ROM overlay when `addr` is covered.
    #[must_use]
    pub fn read(&self, profile: GbProfile, addr: u16) -> Option<u8> {
        if !Self::covers_addr(profile, addr) {
            return None;
        }
        self.rom.as_deref()?.get(usize::from(addr)).copied()
    }
}

/// Complete deterministic post-boot handover target per R-SYS §5 and `firmware/gb-boot/README.md`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HandoverState {
    pub registers: Registers,
    pub div_counter: u16,
    pub serial_clock_phase: bool,
    pub if_reg: u8,
    pub ie_reg: u8,
    pub lcdc: u8,
    pub stat_enable: u8,
    pub ly: u8,
    pub dot: u16,
    pub lyc: u8,
    pub bgp: u8,
    pub dma_latch: u8,
    /// Handover readback latches for `$FF10–$FF26` (23 bytes) until `#788` APU1 lands.
    pub apu_regs: [u8; 23],
}

/// Compute the deterministic post-boot handover state for DMG0, DMG A/B/C, or MGB.
///
/// `header_checksum` is cartridge byte `$014D`, which determines DMG/MGB flags
/// (`$80` when zero, `$B0` otherwise).
#[must_use]
pub const fn handover_state(profile: GbProfile, header_checksum: u8) -> HandoverState {
    let dmg_flags = if header_checksum == 0 { 0x80 } else { 0xb0 };
    // R-SYS §5 APU handover readbacks for $FF10–$FF26:
    // FF10-14: 80 BF F3 FF BF; FF15: FF; FF16-19: 3F 00 FF BF;
    // FF1A-1E: 7F FF 9F FF BF; FF1F: FF; FF20-25: FF 00 00 BF 77 F3; FF26: F1.
    let apu_regs = [
        0x80, 0xbf, 0xf3, 0xff, 0xbf, 0xff, 0x3f, 0x00, 0xff, 0xbf, 0x7f, 0xff, 0x9f, 0xff, 0xbf,
        0xff, 0xff, 0x00, 0x00, 0xbf, 0x77, 0xf3, 0xf1,
    ];
    match profile {
        GbProfile::Dmg0 => HandoverState {
            registers: Registers {
                a: 0x01,
                f: 0x00,
                b: 0xff,
                c: 0x13,
                d: 0x00,
                e: 0xc1,
                h: 0x84,
                l: 0x03,
                sp: 0xfffe,
                pc: 0x0100,
            },
            // Whichboot DMG0: DIV 18.0D minus 1 M-cycle for Mooneye boot_div-dmg0 alignment.
            div_counter: 0x1830,
            serial_clock_phase: false,
            if_reg: 0x01,
            ie_reg: 0x00,
            lcdc: 0x91,
            stat_enable: 0x00,
            // DMG0 hands over in VBlank line 145 ($91), STAT $81.
            ly: 145,
            dot: 0,
            lyc: 0x00,
            bgp: 0xfc,
            dma_latch: 0xff,
            apu_regs,
        },
        GbProfile::Mgb => HandoverState {
            registers: Registers {
                a: 0xff,
                f: dmg_flags,
                b: 0x00,
                c: 0x13,
                d: 0x00,
                e: 0xd8,
                h: 0x01,
                l: 0x4d,
                sp: 0xfffe,
                pc: 0x0100,
            },
            // Whichboot DMG/MGB: DIV AB.34 minus 1 M-cycle for Mooneye boot_div-dmgABCmgb alignment.
            div_counter: 0xabcc,
            serial_clock_phase: true,
            if_reg: 0x01,
            ie_reg: 0x00,
            lcdc: 0x91,
            stat_enable: 0x00,
            // Line 153 after LY wraps to 0: LY=0, STAT=$85 (mode 1 + coincidence).
            ly: 153,
            dot: 404,
            lyc: 0x00,
            bgp: 0xfc,
            dma_latch: 0xff,
            apu_regs,
        },
        _ => HandoverState {
            registers: Registers {
                a: 0x01,
                f: dmg_flags,
                b: 0x00,
                c: 0x13,
                d: 0x00,
                e: 0xd8,
                h: 0x01,
                l: 0x4d,
                sp: 0xfffe,
                pc: 0x0100,
            },
            div_counter: 0xabcc,
            serial_clock_phase: true,
            if_reg: 0x01,
            ie_reg: 0x00,
            lcdc: 0x91,
            stat_enable: 0x00,
            ly: 153,
            dot: 404,
            lyc: 0x00,
            bgp: 0xfc,
            dma_latch: 0xff,
            apu_regs,
        },
    }
}
