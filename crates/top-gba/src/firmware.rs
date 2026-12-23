// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance system firmware and low-power control (S-GBA-SYS).
//!
//! ## Used in
//!
//! | Console | GBA execution | Other boot or board behavior |
//! |---------|---------------|------------------------------|
//! | AGB (original) | ARM7TDMI, 16,777,216 Hz, 16 KiB BIOS, EXT link port | DMG/CGB cartridge switch and dual-voltage slot |
//! | AGS (SP) | Same GBA firmware ABI and link protocol | DMG/CGB switch retained, front-lit AGS-001 or backlit AGS-101 panel |
//! | OXY (Micro) | GBA ABI, Micro link connector with adapter for GBA cables | No DMG/CGB slot switch, 256 KiB WRAM fails at the faster WRAM setting |
//! | GBP (DOL-017 Game Boy Player) | GBA execution and native link port | DMG/CGB compatible slot, `GameCube` startup disc and host handle presentation/control |
//!
//! ## Overview
//!
//! Power-on firmware, user-selected external firmware, the project-authored
//! open image and direct boot share one hardware bus. Direct boot initializes
//! a cartridge-entry snapshot and still needs an image for exceptions. See the
//! [open BIOS specification](https://github.com/Tower-of-Power/topemu/tree/main/firmware/gba-openbios)
//! for register contracts, IRQ dispatch, execution vectors and multiboot.
//!
//! ## Register map
//!
//! | Address | Size | Access | Fields |
//! |---------|------|--------|--------|
//! | 00000000–00003FFF | 16 KiB | R | BIOS window, with access latch |
//! | 04000200 | 16 | RW | IE, enabled interrupt sources |
//! | 04000202 | 16 | R/W1C | IF, pending interrupt sources |
//! | 04000204 | 16 | RW | WAITCNT, bit 15 read-only cartridge type |
//! | 04000208 | 16 | RW | IME bit 0 gates IRQ delivery |
//! | 04000300 | 8 | RW | POSTFLG bit 0, power-on clear, BIOS can set |
//! | 04000301 | 8 | W | HALTCNT, bit 7 selects STOP versus HALT |
//! | 04000410 | 8 | W | Stock boot writes FF, purpose unresolved |
//! | 04000800 | 32 | RW | Internal memory control; repeats every 64 KiB in I/O |
//!
//! ## Behavior and quirks
//!
//! 1. **Stock power-on** (single-source, GBATEK \[1]). CPU enters SVC in ARM
//!    state at vector 0 with IRQ/FIQ masked. POSTFLG is zero. Firmware checks
//!    the slot type early, tests for cable boot and Start+Select, displays
//!    its intro and validates the cartridge header on the cartridge path.
//!    A valid GBA cartridge starts at 08000000 in ARM/System mode. No valid
//!    cartridge leaves firmware available for a cable upload. Header
//!    validation and intro presentation belong to the stock image; the open
//!    image uses original presentation and the independent entry contract
//!    in its README. Re-executing the stock reset vector with POSTFLG set can
//!    take the debug path, so a branch to zero and power cycling differ.
//! 2. **Direct entry** (system stacks consensus, transient phase single-source,
//!    NanoBoyAdvance \[2]\[3]). Start at ARM instruction 08000000 with
//!    `SP_sys/user=03007F00`, `SP_irq=03007FA0` and `SP_svc=03007FE0`. Set POSTFLG=1
//!    as at stock handoff, and keep WAITCNT=0 (4/2 WS0 waits, no prefetch),
//!    IRQ sources and DMA/timers disabled, DISPSTAT IRQ enables clear and
//!    SOUNDBIAS=0200. Use the normal reset display/event phase until an
//!    observed stock handoff snapshot is available. mGBA's direct boot
//!    sets VCOUNT=7E and schedules a video event 117 cycles later.
//!    NanoBoyAdvance keeps reset phase and also leaves POSTFLG at reset;
//!    adopt its event phase and seed POSTFLG as an open-image choice.
//!    A cartridge entry also seeds the BIOS latch with `E129F000`, the word
//!    a full stock boot leaves there (consensus: GBATEK, the `bios` test of
//!    jsmolka's gba-tests, execution trace) \[1\]\[4\]\[6\].
//!    Disable BG/OBJ and force blank for the open handoff. Remaining CPU
//!    scratch values and video phase are U-2670. For a preloaded multiboot
//!    image use the agreed EWRAM entry and initialize its header metadata;
//!    do not infer a live transfer from a loaded buffer. `top_core::gba::multiboot`
//!    holds both multiboot paths.
//! 3. **BIOS data latch** (single-source, NanoBoyAdvance \[1]\[4]).
//!    A read in 00000000–00003FFF can see the image while executing in
//!    that window. Outside it, read the latched BIOS word with normal
//!    address lane selection. This is separate from unmapped reads at
//!    00004000–01FFFFFF, where the general bus rules include Thumb
//!    pipeline fragments. GBATEK describes the protected BIOS fallback
//!    as the most recent BIOS fetch; NanoBoyAdvance refreshes a full
//!    aligned word on permitted BIOS reads. Use that full-word baseline
//!    and track the exact Thumb fetch and latch phase under U-2670.
//!    Persist the latch across state save and restore.
//!
//! 4. **Power control** (HALT consensus \[1]\[2], STOP single-source GBATEK
//!    \[1]). A BIOS-context byte write to HALTCNT selects the power state;
//!    writes from game code are gated in the NanoBoyAdvance model \[5].
//!    HALT stops CPU execution while video, audio, DMA, timers and SIO
//!    continue. Any enabled pending source (IE & IF) wakes the CPU even
//!    with IME=0 or CPSR.I set. IRQ delivery separately requires IME=1 and
//!    CPSR.I=0. STOP freezes video, audio, DMA, timers and the shift clock
//!    with their remaining event times preserved. Enabled keypad, Game Pak
//!    and General-purpose SIO events can wake STOP through the asynchronous
//!    path. Treat wake as a separate signal from IF latching. NBA leaves
//!    STOP unimplemented. Use the documented STOP clock domains and track
//!    the precise IF and wake sequence under U-2671.
//! 5. **Compatibility switch** (single-source, GBATEK \[1]). An inserted
//!    DMG/CGB shell actuates the cartridge switch, selects the legacy slot
//!    voltage and presents WAITCNT.15=1 on AGB/AGS. Stock firmware prepares
//!    the CGB display mode using DISPCNT bit 3 and triggers the legacy
//!    handoff through HALTCNT. Model the slot switch as console/media
//!    input. A native GBA session has WAITCNT.15=0. GBP has a legacy-capable
//!    slot and its own external control path. Do not select CGB mode by
//!    examining the contents of a GBA ROM. OXY exposes only the GBA slot.
//! 6. **Board differences** (single-source, GBATEK \[1]). Internal memory
//!    control resets to 0D000020 on handhelds. Bit 5 enables EWRAM and
//!    bits 24–27 select its wait-state count as 15 minus the field.
//!    D yields 2 waits, E yields 1, F locks up. OXY also locks up with E.
//!    Legacy entry timing and GBP-specific handshakes remain U-2672.
//!
//! ## Known unknowns
//!
//! - U-2670 — stock post-intro scratch registers, initial register latches, and raster phase.
//! - U-2671 — STOP entry, wake-to-IF ordering and wake latency.
//! - U-2672 — legacy-mode transition and GBP board handoff differences.
//! - U-2673 through U-2676 — SWI edge effects, sound-driver internals, and multiboot deadlines, in the open BIOS specification.
//!
//! ## References
//!
//! 1. Martin Korth, [GBATEK](https://problemkaputt.de/gbatek.htm),
//!    pinned local `gbatek.htm:3389-3624,3710-3859,6718-6758,6791-6835`; GBA system,
//!    cartridge and backwards compatibility. GBP board identity and media
//!    compatibility also in [Nintendo's Game Boy Player manual](https://csassets.nintendo.com/noaext/image/private/t_KA_PDF/gbplayer_trilingual?_a=DATC1RAAZAA0#page=2).
//! 2. NanoBoyAdvance 55b5cf0ae3d9, `src/nba/src/core.cc:75-116` and
//!    `src/nba/src/hw/irq/irq.hh:37-40`; HALT and direct-entry model.
//! 3. mGBA c63a312f61a6, `src/gba/gba.c:308-324`; direct-entry phase divergence.
//! 4. NanoBoyAdvance 55b5cf0ae3d9, `src/nba/src/bus/bus.cc:284-296`;
//!    BIOS latch, and `src/nba/src/bus/serialization.cc:11,53` for state.
//! 5. NanoBoyAdvance 55b5cf0ae3d9, `src/nba/src/bus/io.cc:546-560`;
//!    POSTFLG/HALTCNT write gating.
//! 6. [gba-tests](https://github.com/jsmolka/gba-tests)
//!    `a7113b67e63f83a9b321696ddd7042ccfad6c881`, `bios/bios.asm:14-30`.

use alloc::boxed::Box;
use sha2::{Digest, Sha256 as Hasher};
use top_arm::{
    State,
    gba::{GbaConfig as ArmConfig, GbaCpu},
};
use top_state::Pod;

use crate::{
    identity::{BiosImage, GbaBoot, Sha256},
    openbios,
};

pub const BIOS_LEN: usize = 0x4000;
pub const OPEN_BIOS_SHA256: Sha256 = [
    0x61, 0x96, 0x00, 0x8f, 0x6d, 0x2d, 0x3c, 0x9d, 0x41, 0x0f, 0x19, 0x43, 0xee, 0xff, 0x48, 0x76,
    0x01, 0x55, 0x80, 0xea, 0xad, 0xbe, 0x41, 0x63, 0x58, 0x39, 0xbb, 0x55, 0xa8, 0xe0, 0xcd, 0xeb,
];
/// Retail world BIOS, identified by SHA-1 in docs/compatibility/gba-oracle.md.
pub const STOCK_BIOS_SHA256: Sha256 = [
    0xfd, 0x25, 0x47, 0x72, 0x4b, 0x50, 0x5f, 0x48, 0x7e, 0x6d, 0xcb, 0x29, 0xec, 0x2e, 0xcf, 0xf3,
    0xaf, 0x35, 0xa8, 0x41, 0xa7, 0x7a, 0xb2, 0xe8, 0x5f, 0xd8, 0x73, 0x50, 0xab, 0xd3, 0x65, 0x70,
];
/// 2: the BIOS latch holds [`STOCK_HANDOFF_WORD`] at a cartridge entry.
pub const DIRECT_PRESET_REV: u16 = 2;
/// The BIOS word a completed stock boot leaves in the latch: the prefetch at
/// `000000E4`, behind the jump to the cartridge.
const STOCK_HANDOFF_WORD: u32 = 0xe129_f000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GbaFirmwareSource {
    #[default]
    Auto,
    Stock,
    Open,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GbaEntry {
    #[default]
    Intro,
    DirectCart,
    DirectMultiboot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaFirmwareError {
    MissingStock,
    InvalidStock,
}

/// Select the exception image and entry preset before constructing the board.
/// The returned bytes and identity can be used as `GbaConfig::bios` and
/// `GbaIdentity::boot`.
///
/// # Errors
/// Explicit stock selection rejects a missing image or an unapproved digest.
pub fn resolve_gba_firmware(
    source: GbaFirmwareSource,
    entry: GbaEntry,
    stock: Option<&[u8]>,
) -> Result<(GbaBoot, Box<[u8]>), GbaFirmwareError> {
    let (image, bytes) = match (source, stock) {
        (GbaFirmwareSource::Stock | GbaFirmwareSource::Auto, Some(bytes))
            if verifies(bytes, STOCK_BIOS_SHA256) =>
        {
            (BiosImage::Stock(STOCK_BIOS_SHA256), bytes)
        }
        (GbaFirmwareSource::Stock, None) => return Err(GbaFirmwareError::MissingStock),
        (GbaFirmwareSource::Stock, Some(_)) => return Err(GbaFirmwareError::InvalidStock),
        _ => (
            BiosImage::Open(OPEN_BIOS_SHA256),
            open_gba_bios().as_slice(),
        ),
    };
    let boot = match (entry, image) {
        (GbaEntry::Intro, BiosImage::Stock(hash)) => GbaBoot::StockIntro(hash),
        (GbaEntry::Intro, BiosImage::Open(hash)) => GbaBoot::OpenIntro(hash),
        (GbaEntry::DirectCart, _) => GbaBoot::DirectCart {
            vectors: image,
            preset_rev: DIRECT_PRESET_REV,
        },
        (GbaEntry::DirectMultiboot, _) => GbaBoot::DirectMultiboot {
            vectors: image,
            preset_rev: DIRECT_PRESET_REV,
        },
    };
    Ok((boot, bytes.into()))
}

#[must_use]
pub const fn open_gba_bios() -> &'static [u8; BIOS_LEN] {
    &openbios::IMAGE
}

pub fn verifies(bytes: &[u8], hash: Sha256) -> bool {
    bytes.len() == BIOS_LEN && <Sha256>::from(Hasher::digest(bytes)) == hash
}

impl GbaBoot {
    /// The exception image used for this boot policy.
    #[must_use]
    pub const fn image(self) -> BiosImage {
        match self {
            Self::StockIntro(hash) => BiosImage::Stock(hash),
            Self::OpenIntro(hash) => BiosImage::Open(hash),
            Self::DirectCart { vectors, .. } | Self::DirectMultiboot { vectors, .. } => vectors,
        }
    }

    pub const fn entry(self) -> Option<(u32, u16)> {
        match self {
            Self::StockIntro(_) | Self::OpenIntro(_) => None,
            Self::DirectCart { preset_rev, .. } => Some((0x0800_0000, preset_rev)),
            Self::DirectMultiboot { preset_rev, .. } => Some((0x0200_00c0, preset_rev)),
        }
    }
}

#[derive(Clone, Copy, Pod)]
pub struct Firmware {
    #[id(1)]
    pub protected_word: u32,
    #[id(2)]
    pub post: bool,
    #[id(3)]
    pub power: crate::power::Power,
}

impl Firmware {
    /// Latches before the first BIOS fetch.
    const COLD: Self = Self {
        // Zero in the baseline (board note 5). The hardware latch before the
        // first BIOS read is U-2670.
        protected_word: 0,
        // POSTFLG is zero at power-on (note 1).
        post: false,
        power: crate::power::Power::COLD,
    };

    /// Boot latches and the CPU at its entry. `cpu` is the board's bus master.
    pub fn boot(cpu: ArmConfig, boot: GbaBoot, at: u64) -> (Self, GbaCpu) {
        let Some((entry, _)) = boot.entry() else {
            return (Self::COLD, GbaCpu::new(cpu, at));
        };
        let mut regs = State::reset();
        regs.slot = 0;
        regs.cpsr = 0x1f;
        regs.r[13] = 0x0300_7f00;
        regs.r[14] = entry;
        regs.bank = [
            [0x0300_7f00, entry],
            [0x0300_7ff0, 0],
            [0x0300_7fa0, 0],
            [0x0300_7fe0, 0],
            [0x0300_7ff0, 0],
            [0x0300_7ff0, 0],
        ];
        (
            Self {
                protected_word: match boot {
                    GbaBoot::DirectCart { .. } => STOCK_HANDOFF_WORD,
                    _ => 0,
                },
                post: true,
                ..Self::COLD
            },
            GbaCpu::boot(cpu, at, entry, regs),
        )
    }
}
