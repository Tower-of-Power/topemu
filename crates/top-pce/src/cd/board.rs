// SPDX-License-Identifier: MPL-2.0
//! # CD board memory, Arcade Card ports and disc identification
//!
//! The numbered notes and citations continue the CD-ROM²
//! specification in the parent module.
//!
//! ### 10. CD RAM, backup RAM and Super providers
//!
//! | Provider / combination | Firmware and RAM ownership |
//! |---|---|
//! | Original IFU or TurboGrafx-CD with System Card 1.x/2.x | Card boots the drive. Interface supplies 64 KiB at banks `$80..$87`. |
//! | Original interface with Super System Card | Card supplies v3 firmware and 192 KiB at `$68..$7F`, in addition to the interface's 64 KiB. |
//! | Super CD-ROM² add-on | Integrated System 3 and both RAM windows, 256 KiB total. |
//! | Duo / Duo-R / Duo-RX / `TurboDuo` | Integrated System 3 and both RAM windows, 256 KiB total. |
//! | Arcade Card Pro on original interface | Pro supplies JP System 3 firmware, the 192 KiB bank window and a distinct 2 MiB Arcade store. |
//! | Arcade Card Duo on Super or Duo hardware | Hardware supplies System 3 and the 192 KiB window. The card adds the 2 MiB Arcade store. |
//! | Games Express blue or green on Japanese IFU-30, Super CD-ROM² or Duo | Slot card boots the drive. The unit supplies 64 KiB of CD work RAM and, on Super CD or Duo, the onboard 192 KiB aperture. |
//!
//! The 64 KiB work area is contiguous and distinct from the 64 KiB of
//! ADPCM DRAM. The 192 KiB window is also contiguous: bank `$68` starts
//! at byte 0, `$7F:$1FFF` ends it at byte `$2FFFF`. These windows and the
//! internal CPU work RAM are independent. Treat the Super memory provider
//! as an explicit board property, with one active 192 KiB provider per
//! supported combination. An absent provider leaves the normal card or
//! open-bus mapping in effect. \[1]\[8]\[12]\[13]\[16]
//!
//! | Super RAM provider | Signature and enable |
//! |---|---|
//! | Onboard Super CD-ROM² or Duo | `$18C0..$18C3` = `00 AA 55 03`; last byte counts 64 KiB banks of the 192 KiB extension. For onboard RAM, treat writes `AA`, then `55` to `$18C0` as enabling the window until power reset (ares Duo). |
//! | Super System Card or Arcade Card Pro | `$18C4..$18C7` = `00 AA 55 03` JP, `00 55 AA 03` US Super System Card. Card RAM is directly accessible. |
//! | No Super provider | No Super signature. Unclaimed signature reads return `$FF` in the primary decode. |
//!
//! Confidence is consensus for the RAM windows, and for the card
//! signature bytes across ares and MAME. Mesen2 and Mednafen expose a
//! flattened onboard signature and always map the selected RAM. Ares
//! distinguishes the onboard and card probes and power-on gating; MAME
//! also reports the first signature prefix with size zero on a Super
//! System Card alone. The add-on variant's gate and combined-device
//! probe priority need measurement (U-1670). \[1]\[5]\[12]\[13]\[16]
//!
//! BRAM is 2 KiB of persistent memory at `$F7:$0000..$07FF`. The top
//! 6 KiB of the bank returns `$FF`, including when unlocked, and ignores
//! writes. While locked the whole bank returns `$FF` and ignores writes.
//! `$1807.D7` controls access as in the map. `$1803` read locks it without
//! altering its contents. Power-on startup for the primary profile is
//! unlocked (Mednafen and MAME start locked). On a new blank persistent
//! store, seed zeroes with bytes `48 55 42 4D 00 88 10 80` at offsets
//! 0..7. The first four spell `HUBM`; the two following little-endian
//! words are the format end pointer and first free entry pointer.
//! Mesen2 and Geargrafx seed `A0` at offset 5; Mednafen, ares and MAME
//! seed `88`, which MAME attributes to a BIOS format. Preserve any
//! loaded BRAM payload byte for byte, including unusual headers.
//! Confidence: consensus for mapping/lock-on-read and `HUBM` prefix,
//! single-source (Mesen2) for primary lock defaults and `$1807` D7=0.
//! See U-1671. \[1]\[5]\[12]\[13]\[14]
//!
//! ### 11. Arcade Card RAM ports and ALU
//!
//! Four independent sets of registers address the same 2 MiB DRAM.
//! For port `p` (0..3), its base register address is `$1A00 + 16p`,
//! repeated at address + `$40` in the same bank. Every byte address in
//! CPU bank `$40+p` aliases that port's data register with identical
//! access and post-increment. A ROM byte or RAM alias needs mapper
//! decoding before a generic program ROM fallback. \[1]\[5]\[12]\[17]
//!
//! | Port register | Read / write |
//! |---|---|
//! | +0, +1 | Identical read/write data ports. |
//! | +2..+4 | 24-bit base, least-significant byte first. |
//! | +5..+6 | 16-bit offset, least-significant byte first. |
//! | +7..+8 | 16-bit increment, least-significant byte first. |
//! | +9 | Control, D6:D0 read/write, D7 reads zero. |
//! | +A | Reads zero in Mesen2. Any write triggers the explicit offset add if selected. |
//! | +B..+F | Reads `$FF`, writes ignored. |
//!
//! Use the base alone for a data access with control D1 clear. With D1
//! set, add the offset. With D3 set and an offset being added, subtract
//! 65,536 regardless of the offset's top bit. That maps offsets to
//! -65,536..-1, including zero becoming -65,536. The DRAM address wraps
//! to 21 bits. After either kind of data transfer, D0 set enables adding
//! the 16-bit increment. D4 chooses base (1, modulo 2²⁴) or offset
//! (0, modulo 2¹⁶). D2 is retained in the latch with no arithmetic
//! effect in the primary/secondary models. In particular `$FFFF` acts
//! as -1 for a 16-bit offset, and adds 65,535 to a 24-bit base.
//!
//! Independently, D6:D5 chooses when to add offset into base: 00 never,
//! 01 after offset-low write, 10 after offset-high write, 11 after +A
//! write. Use the newly written value for the selected byte. This operation
//! ignores D1, applies D3's subtract-65,536 rule and wraps the base to
//! 24 bits. Offset stays fixed and the operation addresses no DRAM. Pro and Duo use
//! the same port arithmetic. See U-1672 for the reserved bit and an ares
//! Duo-only divergence on +A. \[1]\[5]\[12]\[17]
//!
//! | Miscellaneous offsets | Read / write |
//! |---|---|
//! | `$1AE0..$1AE3` | Read or replace the four little-endian bytes of the 32-bit ALU latch. |
//! | `$1AE4` | Read back shift command. Write with signed low nibble s: s=1..7 logically shifts left, s=-8..-1 logically shifts right by -s, s=0 is identity. Shifted-in bits are zero. |
//! | `$1AE5` | Read back rotate command. Same signed nibble with rotate left/right, wrapping bit 31 to 0 or vice versa. |
//! | `$1AFC` | Reserved, `$00` in Mednafen. |
//! | `$1AFD` | Version low `$00` in Mednafen and ares. |
//! | `$1AFE` | Version high `$10`. |
//! | `$1AFF` | Identifier `$51`. |
//!
//! ID/reserved writes are ignored. Shift/rotate latches read back the
//! whole written byte in Mesen2; Mednafen and ares mask to low nibble.
//! Use the defined identity when just the upper nibble is set. Other
//! Arcade offsets leave the underlying CD or open-bus handling in charge.
//! With no Arcade Card present the ports, ALU and IDs are unavailable.
//! Confidence: consensus for common arithmetic and version high/ID.
//! The `HuC` notes also attribute zero readbacks to `$1AEC/$1AED` and
//! describe an ALU commit on access to `$1AE3`. Both are unverified and
//! absent in the primary ALU model. The same notes claim two’s-complement
//! extension for D2/D3. Keep the primary arithmetic and immediate ALU
//! byte updates. Low version, reserved and readback differences are in
//! U-1672. \[1]\[5]\[12]\[17]
//!
//! `TopEmu` follows Mesen2 for those differences: `$1AFC` and `$1AFD` stay
//! undecoded and the command registers read back whole. The ports are
//! implemented in `top_cart::pce::card::arcade`. A Pro card is selected with
//! [`FirmwareRole::ArcadePro`] on any unit, a Duo card with
//! [`FirmwareRole::ArcadeDuo`] on Super or Duo hardware. Both need the
//! linear mapper, since the card is the slot occupant.
//!
//! ### 12. Disc and firmware evidence
//!
//! Licensed PC Engine CD media have a 128-byte boot record at sector 1
//! relative to a data track's INDEX 01 (the second user-data sector).
//! The exact 23-byte ASCII marker at payload offset 32 is
//! `PC Engine CD-ROM SYSTEM`. The first three bytes carry a little-endian
//! boot sector index, byte 3 gives its sector count, and offsets 106..127
//! hold a 22-byte title field. A common layout has audio track 1 and data
//! track 2. Probe every candidate data track using bounded, normalized
//! payload reads. Require at least 128 readable bytes for a licensed
//! boot record. Treat out-of-range or unreadable sectors as absent probe
//! evidence. Recognition uses the marker and valid track geometry;
//! validate the complete boot extent before firmware-driven loading.
//! Preserve colliding family evidence in the shared resolver. The licensed
//! marker identifies the family and is independent of the RAM provider.
//! Confidence: published resolver identification, matching issue #551.
//! \[18]
//!
//! Games Express uses an independent Japanese HuCard firmware and the
//! CD bus above. Its firmware selection confers no Super or Arcade
//! memory on its own. The ares Games Express card maps ROM to banks
//! `$00..$67`, mirrored by ROM size, with no RAM or I/O on the card.
//! The system still owns the CD/backup RAM and any onboard Super RAM.
//! The admitted profile uses a Japanese PC Engine base, Japanese region
//! strap and linear slot mapper with IFU-30, Super CD-ROM² or Duo. Its
//! Super aperture follows the installed unit's enable gate. Japanese
//! hardware admission is a TopEmu policy pending real boot results
//! (U-1673). TurboGrafx-CD, US profiles, and a slot shared with another
//! card are outside this profile.
//! In Mesen2, a data-first disc with bytes `01 43 44 30 30 31 01 00`
//! at absolute LBA `$10` selects that firmware. This is a generic ISO
//! 9660 primary volume descriptor prefix. ares also uses a generic ISO
//! check in the absence of its NEC marker. For a family resolver,
//! require Games Express-specific evidence (Mednafen `pce` secondary):
//!
//! - Require track 1 to exist and be data, and a readable 2,048-byte
//!   sector at disc LBA `$10`.
//! - Match the exact 20 bytes `HACKER CD ROM SYSTEM` at payload offset 8,
//!   or pair `CD001` at offset 1 with a corroborating Games Express
//!   sector fingerprint. Mednafen's four corroborating CRC-32 values over
//!   the 2,048 bytes of LBA `$14` are `D7B47C06`, `86AEC522`,
//!   `C8D1B5EF`, `0BDBDE64` (standard reflected ISO-HDLC CRC-32).
//!   These are fingerprints of evidence sectors. Firmware and full-disc
//!   media identities use SHA-1. Generic ISO alone contributes no positive
//!   evidence for Games Express. Preserve the Games Express and licensed
//!   signatures independently. Firmware selection reports a conflict when
//!   both are present. Either positive Games Express signal selects the
//!   Games Express firmware family. The normalized card digest selects the
//!   revision because the two signals carry no card revision information.
//!
//! | Games Express BIOS | Normalized size in bytes | SHA-1 |
//! |---|---:|---|
//! | Blue | 32768 | `014881a959e045e00f4db8f52955200865d40280` |
//! | Green | 16384 | `2deab749901d41072fb8bd7380c61a161aaf8ec0` |
//!
//! Hashes are computed from the owner-supplied catalogued firmware and
//! cross-identified by SHA-256 against ares. Mesen2 accepts both lengths.
//! `gecard.pce` and `gexpress.pce` are aliases in reference loaders, so
//! resolve by normalized digest. Confidence: local byte-count/digest
//! verification for firmware, single-source (Mednafen) for the strong
//! disc signals. Unknown pressing coverage and hardware boot witnesses
//! are in U-1673. \[7]\[8]\[12]\[18]

use alloc::boxed::Box;
use core::fmt;

use sha2::{Digest, Sha256};
use top_audio::pce::OutputPath;
use top_bus::pce_observe::StorageByte;
use top_disc::CdMedia;
use top_state::{MemBlock, MemClass, MemId, Pod, file::Medium};

use crate::{
    PceError,
    port::{PortRead, PortWrite},
    profile::{PceBase, PceMapper, PceProfile, PceRegion},
};

pub const WORK: MemId = MemId {
    path: super::transport::PATH,
    key: 1,
};
pub const STAGED: MemId = MemId {
    path: super::transport::PATH,
    key: 2,
};

pub const BRAM_PATH: [u8; 4] = *b"BRAM";
pub const BRAM_CHUNK: [u8; 4] = *b"PCBR";
pub const BRAM: MemId = MemId {
    path: BRAM_PATH,
    key: 1,
};
pub const BRAM_LEN: usize = 0x800;
/// Physical address of the first backup RAM byte.
pub const BRAM_START: u32 = 0x1e_e000;
/// Physical address of interface register 0.
pub const PORT_START: u32 = 0x1f_f800;
/// Boot ROM length of every `LaserActive` NEC PAC row.
pub const NEC_PAC_BIOS_LEN: usize = 0x8_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum CdUnit {
    Ifu30 = 1,
    TurboGrafxCd = 2,
    SuperCd = 3,
    Duo = 4,
}

impl CdUnit {
    pub const fn output(self) -> OutputPath {
        match self {
            Self::Ifu30 => OutputPath::Ifu30,
            Self::TurboGrafxCd => OutputPath::TurboGrafxCd,
            Self::SuperCd => OutputPath::SuperCd,
            Self::Duo => OutputPath::Duo,
        }
    }

    /// Validate the installed hardware for either Games Express card revision.
    ///
    /// # Errors
    /// Requires a Japanese PC Engine with IFU-30, Super CD-ROM² or Duo and a
    /// linear slot mapper.
    pub const fn validate_games_express(
        self,
        profile: PceProfile,
    ) -> Result<(), GamesExpressHardwareError> {
        match self {
            Self::Ifu30 | Self::SuperCd | Self::Duo => {}
            Self::TurboGrafxCd => return Err(GamesExpressHardwareError::TurboGrafxCd),
        }
        if !matches!(
            (profile.base, profile.region),
            (PceBase::PcEngine, PceRegion::Japan)
        ) {
            return Err(GamesExpressHardwareError::JapanesePcEngineRequired);
        }
        if !matches!(profile.mapper, PceMapper::Linear) {
            return Err(GamesExpressHardwareError::LinearMapperRequired);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GamesExpressHardwareError {
    TurboGrafxCd,
    JapanesePcEngineRequired,
    LinearMapperRequired,
}

impl fmt::Display for GamesExpressHardwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TurboGrafxCd => "Games Express is unsupported on TurboGrafx-CD. Choose IFU-30, Super CD-ROM² or a Japanese Duo.",
            Self::JapanesePcEngineRequired => "Games Express requires a Japanese PC Engine base and region strap.",
            Self::LinearMapperRequired => "Games Express requires the linear HuCard mapper.",
        })
    }
}

impl core::error::Error for GamesExpressHardwareError {}

/// Role resolved by the host from the board and normalized boot image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum FirmwareRole {
    HuCard = 1,
    System10Jp = 2,
    System20Jp = 3,
    System21Jp = 4,
    System20Us = 5,
    System30Jp = 6,
    System30Us = 7,
    IntegratedSystem3 = 8,
    ArcadePro = 9,
    GamesExpressBlue = 10,
    GamesExpressGreen = 11,
    /// Integrated System 3 with an Arcade Card Duo in the slot.
    ArcadeDuo = 12,
    NecPac = 13,
}

/// SHA-1 of the Japanese Super System Card 3.0 image. A host fits
/// [`FirmwareRole::ArcadePro`] with it: the Pro card's own ROM has no
/// identified dump (U-1676).
pub const ARCADE_PRO_FIRMWARE_SHA1: [u8; 20] = [
    0x79, 0xf5, 0xff, 0x55, 0xdd, 0x10, 0x18, 0x7c, 0x7f, 0xd7, 0xb8, 0xda, 0xab, 0x0b, 0x3f, 0xfb,
    0xd1, 0xf5, 0x6a, 0x2c,
];

impl FirmwareRole {
    #[must_use]
    pub const fn is_games_express(self) -> bool {
        matches!(self, Self::GamesExpressBlue | Self::GamesExpressGreen)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SuperProvider {
    Onboard,
    SystemCard,
    ArcadePro,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CdBoard {
    pub unit: CdUnit,
    pub firmware: FirmwareRole,
}

impl CdBoard {
    /// Whether an Arcade Card Pro or Duo is in the slot.
    #[must_use]
    pub const fn has_arcade_card(self) -> bool {
        matches!(
            self.firmware,
            FirmwareRole::ArcadePro | FirmwareRole::ArcadeDuo
        )
    }

    /// Refuse part combinations that no hardware can form.
    pub fn admit(self, mapper: PceMapper) -> Result<(), PceError> {
        if self.firmware == FirmwareRole::ArcadeDuo
            && !matches!(self.unit, CdUnit::SuperCd | CdUnit::Duo)
        {
            return Err(PceError::ArcadeDuoNeedsSuperCd);
        }
        if self.has_arcade_card() && mapper != PceMapper::Linear {
            return Err(PceError::ArcadeSlotOccupied);
        }
        Ok(())
    }

    #[must_use]
    pub const fn super_provider(self) -> Option<SuperProvider> {
        match (self.firmware, self.unit) {
            (FirmwareRole::ArcadePro, _) => Some(SuperProvider::ArcadePro),
            (FirmwareRole::System30Jp | FirmwareRole::System30Us, _) => {
                Some(SuperProvider::SystemCard)
            }
            (_, CdUnit::SuperCd | CdUnit::Duo) => Some(SuperProvider::Onboard),
            _ => None,
        }
    }

    pub const fn accepts_firmware(self, len: usize) -> bool {
        match self.firmware {
            FirmwareRole::HuCard => true,
            FirmwareRole::NecPac => len == NEC_PAC_BIOS_LEN,
            FirmwareRole::GamesExpressBlue => len == 0x8000,
            FirmwareRole::GamesExpressGreen => len == 0x4000,
            FirmwareRole::IntegratedSystem3 | FirmwareRole::ArcadeDuo => {
                matches!(self.unit, CdUnit::SuperCd | CdUnit::Duo) && len == 0x4_0000
            }
            _ => len == 0x4_0000,
        }
    }

    pub const fn claims_slot_page(self, address: u32) -> bool {
        // Games Express ROM ends before the Super aperture.
        self.firmware.is_games_express() && matches!(address, 0x0d_0000..=0x0f_ffff)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct BramState {
    #[id(1)]
    pub locked: bool,
}

pub fn new_bram(image: Option<&[u8; BRAM_LEN]>) -> MemBlock {
    let mut ram = MemBlock::new(BRAM, MemClass::Durable, BRAM_LEN);
    let initial: &[u8] = match image {
        Some(bytes) => bytes,
        None => &[0x48, 0x55, 0x42, 0x4d, 0, 0x88, 0x10, 0x80],
    };
    assert!(ram.write(0, initial));
    ram
}

pub fn peek_ram(ram: &MemBlock, offset: u32) -> PortRead {
    PortRead::stored(ram.bytes()[offset as usize], storage(ram, offset))
}

pub fn write_ram(ram: &mut MemBlock, offset: u32, data: u8) -> PortWrite {
    assert!(ram.write(offset as usize, &[data]));
    PortWrite {
        storage: Some(storage(ram, offset)),
        pins: None,
    }
}

fn storage(ram: &MemBlock, offset: u32) -> StorageByte {
    StorageByte {
        id: ram.id(),
        offset,
        lane: 0,
    }
}

pub const SUPER_PATH: [u8; 4] = *b"SUPR";
pub const SUPER_CHUNK: [u8; 4] = *b"PCSR";
pub const SUPER_RAM: MemId = MemId {
    path: SUPER_PATH,
    key: 1,
};
pub const SUPER_START: u32 = 0x0d_0000;
pub const SUPER_END: u32 = 0x0f_ffff;
pub const SUPER_SIG: u32 = 0x1f_f8c0;
const SUPER_LEN: usize = 0x3_0000;

#[derive(Clone, Copy, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum SuperGate {
    #[default]
    Locked = 0,
    Key = 1,
    Enabled = 2,
}

#[derive(Clone, Copy, Pod)]
pub struct SuperState {
    #[id(1)]
    provider: u8,
    #[id(2)]
    gate: SuperGate,
}

impl Default for SuperState {
    fn default() -> Self {
        Self::ABSENT
    }
}

impl SuperState {
    /// A board without the extension RAM. [`SuperRam::new`] states the
    /// power-on gate of each fitted provider.
    const ABSENT: Self = Self {
        provider: 0,
        gate: SuperGate::Locked,
    };

    pub const fn present(self) -> bool {
        self.provider != 0
    }

    pub fn valid(self, board: Option<CdBoard>) -> bool {
        match board.and_then(CdBoard::super_provider) {
            None => !self.present() && self.gate == SuperGate::Locked,
            Some(provider) => {
                self.provider == provider_code(provider)
                    && (provider == SuperProvider::Onboard || self.enabled())
            }
        }
    }

    pub fn enabled(self) -> bool {
        self.gate == SuperGate::Enabled
    }

    pub fn write_key(&mut self, data: u8) {
        if self.provider == provider_code(SuperProvider::Onboard) && !self.enabled() {
            self.gate = match (self.gate, data) {
                (SuperGate::Key, 0x55) => SuperGate::Enabled,
                (_, 0xaa) => SuperGate::Key,
                _ => SuperGate::Locked,
            };
        }
    }
}

pub struct SuperRam {
    pub state: SuperState,
    pub ram: MemBlock,
}

impl SuperRam {
    pub fn new(board: CdBoard) -> Option<Self> {
        let provider = board.super_provider()?;
        let gate = if provider == SuperProvider::Onboard {
            SuperGate::Locked
        } else {
            SuperGate::Enabled
        };
        Some(Self {
            state: SuperState {
                provider: provider_code(provider),
                gate,
            },
            ram: MemBlock::new(SUPER_RAM, MemClass::Volatile, SUPER_LEN),
        })
    }

    pub fn signature(board: CdBoard, offset: u32) -> PortRead {
        let (base, signature) = match board.super_provider() {
            Some(SuperProvider::Onboard) => (0, [0, 0xaa, 0x55, 3]),
            Some(SuperProvider::SystemCard) if board.firmware == FirmwareRole::System30Us => {
                (4, [0, 0x55, 0xaa, 3])
            }
            // Arcade Card Pro shares the System 3 RAM/signature path. Its
            // 2 MiB store and ports are `top_cart::pce::card::arcade`.
            Some(SuperProvider::SystemCard | SuperProvider::ArcadePro) => (4, [0, 0xaa, 0x55, 3]),
            None => return PortRead::OPEN,
        };
        if (base..base + 4).contains(&offset) {
            PortRead::driven(signature[(offset - base) as usize])
        } else {
            PortRead::OPEN
        }
    }
}

const fn provider_code(provider: SuperProvider) -> u8 {
    match provider {
        SuperProvider::Onboard => 1,
        SuperProvider::SystemCard => 2,
        SuperProvider::ArcadePro => 3,
    }
}

/// Boot inputs for an installed CD unit. The immutable disc manifest is in
/// tray-slot order. Slot zero is initially inserted when the list is nonempty.
pub struct CdBoot<'a> {
    pub board: CdBoard,
    pub firmware: &'a [u8],
    pub discs: Box<[CdMedia]>,
    pub bram: Option<&'a [u8; BRAM_LEN]>,
}

pub fn medium(media: &CdMedia) -> Option<Medium> {
    let lead_out = media.lead_out();
    if media.tracks().is_empty()
        || lead_out <= super::playback::BIAS
        || !media.contains_frame(super::playback::BIAS)
    {
        return None;
    }
    let hash = media.fingerprint().unwrap_or_else(|| {
        // Unfingerprinted resident fixtures still bind the track geometry
        // as well as the raw and subcode digest.
        let mut h = Sha256::new();
        h.update(b"PCE CD resident v1");
        h.update(media.media_digest());
        h.update(lead_out.to_be_bytes());
        for track in media.tracks() {
            h.update(track.start.to_be_bytes());
            h.update(track.index_one.to_be_bytes());
            h.update([u8::from(track.data)]);
        }
        if let Some(layout) = media.layout() {
            for session in layout.sessions() {
                h.update([session.first_track, session.last_track]);
                h.update(session.start.to_be_bytes());
                h.update(session.lead_out.to_be_bytes());
            }
        }
        h.finalize().into()
    });
    Some(Medium {
        hash,
        len: u64::from(lead_out) * (2352 + 96),
    })
}
