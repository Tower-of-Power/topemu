// SPDX-License-Identifier: MPL-2.0
//! Mega `EverDrive` PRO on 32X and 32X CD (emulator-only profiles).
//!
//! # Used in
//!
//! 32X and 32X CD compositions with an explicit Mega `EverDrive` PRO board,
//! alongside the ordinary empty cartridge slot. These profiles are
//! **emulator-only**: they model the pinned fork's behaviour (single-source
//! F \[1] unless marked otherwise); a pass means “the code is right” against
//! that model and gives no assurance on physical hardware \[2]
//! (`README-CD32X.md:275–288`). The mapper and the two independent
//! cartridge peripherals (MD+ music in [`music`], SD files in [`edio`])
//! share a mount. Bus delivery, ADEN/RV gating and SH-2 RV reading are in
//! `crate::x32cd::ram_cart`; the general composition is in
//! `crate::x32cd`. This profile does not inherit the `SsfWide8` SRAM exception
//! (`crates/top-core/src/x32/map.rs:175–194` in the cited revision).
//!
//! # Overview
//!
//! Eight consecutive 512 KiB windows address 32 physical banks (16 MiB);
//! keep the low 19 bits of the cart offset within the selected bank.
//! Initially window `n` selects bank `n`. A remap affects both SH views and
//! Main. The controls are write-only; apply the bus-delivery rules of
//! `crate::x32cd::ram_cart` first \[1]
//! (`everdrive-pro.cpp:69–79,1351–1357,1615–1667,1684–1694`,
//! `mega-32x.cpp:95–112`).
//!
//! # Register / port map
//!
//! ```text
//! CTRL0  $A130F0   window 0, cart $000000-$07FFFF
//! CTRL1-7 $A130F2/F4/F6/F8/FA/FC/FE  windows 1-7, covering $080000-$3FFFFF
//! CTRL0 bits: P D15 (any-change permit), X D14 (32X flag), W D13 (storage
//!             write enable), L D12 (LED), C D11 (release CART_IN),
//!             bank D4-D0. X and L have no observed mapping effect
//! MD+ key    $03F7FA (cart offset), RATE $03F7F6/F8, busy $03F7FE
//! EDIO      word ports $A130D0-$A130DF (see edio module)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Extended SSF registers.** CTRL0 requires P (D15) for **any** change;
//!    it latches X, W, L, C and bank D4–D0 \[1][2]
//!    (`everdrive-pro.cpp:69–79,1621–1651,1684–1709`, `README-CD32X.md:47–50`).
//!    CTRL1–7: window `n` begins at `n × $80000`; a word or odd byte sets
//!    D4–D0, an even byte alone does nothing; W and P do not gate these
//!    registers \[1] (`everdrive-pro.cpp:1621–1646`). CTRL0 byte edge: no
//!    lane test in this handler and Main duplicates byte data on both
//!    halves, so either byte address with bit 7 set can program control and
//!    bank together, while an ordinary byte 1 at F1 has no effect \[1]
//!    (`m68000/memory.cpp:33–45`, `cpu/bus.cpp:7–10`,
//!    `everdrive-pro.cpp:52–53,1621–1639`). Tower already had five-bit PRO
//!    banks, W, a 512 KiB bank 31 and swapped aperture, but its low-byte
//!    write could remap window 0 without P and its high-only write could
//!    not set CTRL0; the Mode 1 conflict check refuses this mapper outside
//!    the explicit profile (single-source Tower, cited revision).
//! 2. **Write gating and C.** W=1 and an unlocked slot are both required
//!    for ordinary data writes; each strobe updates its byte. C=1
//!    immediately removes bootability; clearing C reasserts `CART_IN` only if
//!    the mounted image was bootable \[1][2]
//!    (`everdrive-pro.cpp:1572–1581,1648–1651`, `cartridge.hpp:10–12`,
//!    `bus/inline.hpp:3–29,73–94`, `README-CD32X.md:60–61`). The README
//!    reports no C effect on the console, whereas the fork changes the
//!    live bus select (U-0821).
//! 3. **Boot, reset and persistence.** All rows reset X and L to zero and
//!    restore the identity map \[1][2]
//!    (`everdrive-pro.cpp:1285–1329,1339–1349,1669–1695`,
//!    `mega-cd-32x.cpp:45–84`, `README-CD32X.md:42–45,62–65,74–77`):
//!
//!    ```text
//!    Attachment                    Power/reset                     Storage
//!    Disc first, no launcher       W=1, C=1, non-bootable          load and save
//!                                  (shared slot); reset keeps      whole shared slot
//!                                  contents
//!    Bootable slot + launcher/ROM  W=0, C=0, cart low; a launcher  load slot, refill
//!                                  may start the attached CD by    banks 0-29 with the
//!                                  software                        test pattern, place
//!                                  program from offset zero;
//!                                  repeat on reset; save whole slot
//!    Standalone PRO image          W=0, C=0; load program at zero; start with pattern,
//!                                  no menu refill on reset         then program, then
//!                                  per-game save in bank 31; only
//!                                  this 512 KiB bank is exported
//!    ```
//!
//!    The initial fill pattern starts at word `$5A5A` and advances by
//!    `$9E37` modulo 65,536 per physical word. The refill skips banks 30
//!    and 31; program placement still covers complete big-endian words up
//!    to 16 MiB, so an overlapping program can overwrite them. Guest write
//!    protection does not prevent this staging. The README's report of a
//!    256 KiB OS save file is distinct from both emulator file sizes \[1]
//!    (`everdrive-pro.cpp:1285–1329,1339–1349`,
//!    `README-CD32X.md:62–65`).
//! 4. **Fork loader identification.** The fork's ordinary 32X loader infers
//!    PRO for a `SEGA SSF` prefix at `$100` without detected SRAM or EEPROM.
//!    The desktop can instead put an SSF image in the shared PRO slot even
//!    with a save declaration. For a CD attachment it requires the selected
//!    PRO; without CD, a sibling `mega-pro.rbf` also triggers that path.
//!    The CD hint is device `C` in the header at `$190` \[1]
//!    (`mia/medium/mega-32x.cpp:45–62,98–123`, `mega-32x.cpp:66–121,154–168`).
//!    A shared launcher needs at least `$200` bytes; the frontend looks for
//!    the FPGA file and a same-stem `.cue` beside it; the fork identifies
//!    configurations by digest, allows a model override file and falls back
//!    to SSF for unknown configurations; it does not execute a bitstream
//!    \[1][2] (`mega-cd-32x.cpp:62–79`, `everdrive-pro.cpp:191–218,1250–1252`,
//!    `README-CD32X.md:90–107`).
//! 5. **Concurrent accesses (destructive overlap).** With ADEN=1, RV=0, W=1
//!    and protection off, a Main write elsewhere can overwrite the last
//!    SH-read cart word with the Main data if the accesses are within 1 µs
//!    (work RAM, CD and VDP writes are examples; /TIME writes are excluded).
//!    Writes at most 1 µs apart form a burst; an ordinary SH cart read
//!    within the burst or its 1 µs margins returns zero and replaces the
//!    addressed word with the last write data. The read checks the recorded
//!    interval even if W has since changed. This interval is a software
//!    approximation, separate from the RV=1 response in
//!    `crate::x32cd::ram_cart` \[1] (`bus/inline.hpp:73–135`,
//!    `cartridge.hpp:29`, `everdrive-pro.cpp:10–20,81–87,1509–1518,1596–1612`).
//! 6. **Snapshots.** The fork saves RAM, banks, X/W/L/C and the recent read
//!    and disturbance history, restoring the live C selection; that list
//!    omits the MD+ player and EDIO file transactions — Tower also needs
//!    deterministic restore for those (bind media identity and save the
//!    queue, playback cursor and fraction, paused selection, mapper and
//!    contention state, FIFO bytes, partial transfers, file position and
//!    mutable card data). No hardware state format is implied \[1]
//!    (`everdrive-pro.cpp:1697–1710`).
//! 7. **Targeted feature check O** (single-source, 2026-12-12). One
//!    owner-supplied R-Type Leo 32X MD+FX V27 set is a **32X cartridge with
//!    PRO MD+ audio and a separate M92 FPGA dependency**; it supplies no
//!    bootable CD32X data track. Only SHA-1 identifies the material
//!    (SHA-1s: cartridge `40be0f7e04bb26dcaa7551f3df7e68fd7ac8b3f2`, CUE
//!    `f3e6ba467577c35759a81532f5b6ee38f82f3f06`, data track
//!    `cbe29e0bd725ef1194f8c47619dd42078e841de2`, first audio member
//!    `9b47a56485f14bdc3600294faf1181e26ec75170`, FPGA configuration
//!    `b97c69dda97fd905129e92978daa588e20feca56`; no media in the repo): the
//!    cartridge is 12,058,624 bytes (exactly 23 half-MiB banks) with SSF
//!    header at `$100`, save declaration at `$1B0`, no C in the device
//!    field, and a 32X module with both SH entry addresses in SDRAM; its
//!    CUE is MODE1/2352 track 1 then WAVE audio 2–19 with an explicit
//!    two-second pregap before 2; the data track is 150 identical-fill
//!    sectors with no Sega disc signature or boot program; all 18 WAVs are
//!    44.1 kHz 16-bit stereo PCM totalling 391,318,416 audio bytes; and a
//!    local digest comparison matched the R-Type Leo M92 configuration
//!    `$0209` \[1][2] (`everdrive-pro.cpp:183`, `README-CD32X.md:107–124`).
//!    The static check found MD+/EverDrive/missing-M92 diagnostics and two
//!    MD+ key occurrences paired with its port, but cannot establish which
//!    instructions execute. The matching model provides a bank-26 picture,
//!    input and sound interface; the fork uses a separate host board model
//!    for live play, and plain SSF plus music cannot supply that device
//!    \[1] (`everdrive-pro.cpp:174–183,191–218,1264–1265,1458,1543`,
//!    `m92fx_board.h:28–43,67,111–136`). Tower result: no partial launch
//!    with MD+ — the only exposed MD+ device refused the 32X family before
//!    pack import or emulation (“MD+ music requires a Mega Drive
//!    cartridge”), no frame ran, and cartridge-only progress was not tested
//!    (single-source Tower `apps/top-app/src/main.rs:95–115`,
//!    `headless.rs:365–395,578–610,1435–1462`,
//!    `crates/top-cart/src/identify.rs:425–433,529–540` in the cited
//!    revision). Further limits there: the SSF header rule at that size
//!    selects standard SSF; the 32X session had no MD+ pack argument; the
//!    `MegaSD` importer rejected mixed BIN sets, data tracks and explicit
//!    gaps, and the audio alone exceeded its 256 MiB resident cap
//!    (`board.rs:371–400`, `settings.rs:1053–1094`, `disc/import.rs:319–326`,
//!    `disc/mdplus.rs:253–286`, `disc/budget.rs:11–20`). No M92 or FPGA
//!    configuration loader existed in Tower's application or crate sources
//!    (search terms `M92`, `m92`, `mega-pro.rbf`). Never use O as a
//!    regression fixture.
//! 8. **Reuse and divergences.** Krikzz's **official** five-bit PRO,
//!    word writes, P/W/C, bank-31 backup and separate guest SSF-FS caching
//!    are recorded in `crates/top-cart/src/mapper.rs` §3; its emulator-only
//!    precedent (fixed slot 0, eight-bit banks, special native SRAM window)
//!    is not inherited by this profile. Tower's PRO transport already had
//!    RATE, key, busy, command/acknowledge and a writable buffer, with an
//!    additional command replacing the pending one as in the PRO reference
//!    design K9 (**official**, `crates/top-cart/src/lib.rs`); the fork keeps
//!    the first pending command, reads zero data and permits write-through
//!    (see [`music`]). Tower's FIFO had different empty/status bits and an
//!    emulated-time timer; those ports alone provide neither the EDIO file
//!    service nor the PRO music player. The `MegaSD` player
//!    (`crates/top-cart/src/megasd.rs`) and pack importer
//!    (`crates/top-content/src/disc/mdplus.rs`) supply track metadata,
//!    resident PCM and clocked playback, but `MegaSD` has BATE,
//!    firmware-specific fades and CUE loop directives with provisional
//!    timing in HACK-0020; it requires a linear MD board without the PRO
//!    transport or save device, and desktop pairing skips 32X. Keep the
//!    [`music`] semantics separate when reusing PCM facilities.
//! 9. **Tests.** Cross P, W, C, byte lanes, protection and RV; verify bank
//!    31, remapping bank 0 elsewhere, direct window-0 suppression,
//!    port write-through, invalid SH responses, the overlap interval and
//!    both launch/reset paths. Check mirrored addresses, both byte lanes
//!    and RV changes during each kind of read; restore during the two-clock
//!    delay and verify both the pending word and the next clock sample.
//!    Present each profile choice as a visible emulator-only **board** in
//!    per-game settings and running status; keep the ordinary empty slot
//!    available; no title-specific switch or hack. Write synthetic tests
//!    first, tagged single-source (F).
//!
//! # Known unknowns
//!
//! - [U-0821] — PRO byte lanes, C, window 0 and contention.
//! - [U-0822] — Firmware-specific MD+, SD and backup behaviour.
//! - [U-0823] — EDIO full-card replies, position and partial writes
//!   (see [`edio`]).
//! - [U-0820] — Physical PCB behaviour (see `crate::x32cd::ram_cart`).
//! - [U-0967] — ORFX and CartFX-HUR bus arbitration and timing (see
//!   [`orfx`] and [`cartfx`]).
//! - [U-0966] — EDCD launcher red screen after startup in 32X CD Mode 1.
//!
//! # References
//!
//! 1. `MicroNut99`, [ares_android at 9a7010074fad](https://github.com/MicroNut99/ares_android/tree/9a7010074fadf85f4297e5fb06b016402beb278e)
//!    (F). `everdrive-pro.cpp` (E), `mdp.hpp` (M), `edio.hpp` (I) and
//!    `mega-32x.cpp` (X) are under `cartridge/board/`; paths start at
//!    `ares/md/` unless prefixed `/`.
//! 2. `MicroNut99`, [`README-CD32X.md` at 9a7010074fad](https://github.com/MicroNut99/ares_android/blob/9a7010074fadf85f4297e5fb06b016402beb278e/README-CD32X.md)
//!    (R), line numbers.
//! 3. Tower of Power, cited revision `e93a1ff85a6e910c04ff0369644759b294ee16ff`
//!    (see `crate::x32cd::ram_cart` references for Tower paths).
//! 4. Krikzz, [Extended-SSF v2](https://krikzz.com/pub/support/mega-everdrive/x3x5x7/dev/extended_ssf-v2.txt)
//!    and the PRO reference design (`crates/top-cart/src/lib.rs`, K9)
//!    (**official** for those designs).
//!
//! [U-0820]: archived source
//! [U-0821]: archived source
//! [U-0822]: archived source
//! [U-0823]: archived source
//! [U-0967]: archived source
//! [U-0966]: archived source

mod cartfx;
mod edio;
mod m92;
mod music;
mod orfx;

use alloc::{boxed::Box, collections::BTreeSet, sync::Arc, vec::Vec};
use sha2::{Digest, Sha256};
use top_bus::{CycleReq, Size};
use top_state::{MemBlock, MemClass, MemId, pod_struct};

pub use edio::{SdFile, VirtualSd};
pub use m92::{Host as M92Host, PICTURE_PIXELS as M92_PICTURE_PIXELS};
pub use music::{MusicPack, Track};

/// Creates the live board interface used by one cartridge mount.
pub type M92HostFactory = Arc<dyn Fn() -> Box<dyn M92Host> + Send + Sync>;

const BANK_BYTES: usize = 0x8_0000;
const CAPACITY: usize = 32 * BANK_BYTES;
const M92_BANK: usize = 26;
const IDENTITY_MAP: [u8; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
const X: u8 = 8;
const W: u8 = 4;
const L: u8 = 2;
const C: u8 = 1;

/// An FPGA model identified by the mounted configuration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FpgaModel {
    #[default]
    Ssf,
    IremM92,
    Orfx,
    CartFxHur,
}

impl FpgaModel {
    /// Identify the board bitstream without loading it as an executable.
    #[must_use]
    pub fn from_sha1(sha1: [u8; 20]) -> Self {
        // crates/top-core/src/x32/pro.rs note 7, observation O.
        const M92: [u8; 20] = [
            0xb9, 0x7c, 0x69, 0xdd, 0xa9, 0x7f, 0xd9, 0x05, 0x12, 0x9e, 0x92, 0x97, 0x8d, 0xaa,
            0x58, 0x8e, 0x20, 0xfe, 0xca, 0x56,
        ];
        // Board images only, never ROM identities. See the `orfx` and `cartfx` headers.
        const ORFX: [u8; 20] = [
            0xa5, 0x20, 0xef, 0x38, 0x14, 0x5f, 0xfb, 0xc5, 0x2, 0x7c, 0x66, 0x11, 0x69, 0xaa, 0x9,
            0x7b, 0x62, 0x19, 0x41, 0xb5,
        ];
        const HUR: [u8; 20] = [
            0x33, 0x86, 0x5b, 0xa2, 0x3e, 0x4f, 0x9e, 0xe6, 0x6b, 0x41, 0xff, 0xd5, 0xc9, 0xbe,
            0xdf, 0x74, 0x32, 0xda, 0xce, 0x65,
        ];
        match sha1 {
            M92 => Self::IremM92,
            ORFX => Self::Orfx,
            HUR => Self::CartFxHur,
            _ => Self::Ssf,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProLoadError {
    UnsupportedFpga(FpgaModel),
    LiveM92PlayOnly,
    RendererPlayOnly,
    ProgramTooLarge,
    InvalidSdCard,
    InvalidMusicPack,
}

impl core::fmt::Display for ProLoadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::UnsupportedFpga(FpgaModel::IremM92) =>
                "The live Irem M92 board requires a standalone 32X cartridge.",
            Self::RendererPlayOnly => "The PRO graphics accelerator requires Play with Strict video off.",
            Self::UnsupportedFpga(_) => "Unsupported Mega EverDrive PRO FPGA model.",
            Self::LiveM92PlayOnly =>
                "Live Irem M92 requires the 32X Play profile with Strict video off.",
            Self::ProgramTooLarge => "The program exceeds the 16 MiB Mega EverDrive PRO capacity.",
            Self::InvalidSdCard => "The Mega EverDrive PRO virtual SD card exceeds its limits or contains invalid paths.",
            Self::InvalidMusicPack => "The Mega EverDrive PRO MD+ pack has invalid tracks or exceeds its size limit.",
        })
    }
}

impl core::error::Error for ProLoadError {}

pub(crate) const PATH: [u8; 4] = *b"XPRO";
pub(crate) const VERSION: u16 = 1;
pub const SD_IDENTITY_FIELD: &str = "Mega EverDrive PRO virtual SD card";

pub(crate) fn cartridge_image(image: &crate::cartridge::Image) -> crate::cartridge::Image {
    crate::cartridge::Image::from_raw(image.bytes()[..image.bytes().len().min(0x80000)].into())
}

pub(crate) fn cart_options(mut options: crate::MdOptions, pal: bool) -> crate::MdOptions {
    options.cartridge_board = Some(top_cart::Board::linear(crate::md::cartridge_ticks_per_ms(
        pal,
    )));
    options
}

/// Battery layout for a prepared PRO board.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Battery {
    #[default]
    PerGame,
    Shared(crate::x32cd::ram_cart::PcbSlot),
}

/// Host-prepared board options. Audio and SD files are independent attachments.
#[derive(Clone, Default)]
pub struct Mount {
    pub fpga: FpgaModel,
    pub battery: Battery,
    pub write_protected: bool,
    pub music: Option<MusicPack>,
    pub sd: Option<VirtualSd>,
    /// Optional embedder override. The default uses the built-in board.
    pub m92_host: Option<M92HostFactory>,
}

#[derive(Clone, Copy, Default)]
struct Overlap {
    read: Option<Read>,
    burst: Option<Burst>,
}
pod_struct!(Overlap {
    1 => read: Option<Read>, 2 => burst: Option<Burst>,
});

#[derive(Clone, Copy, Default)]
struct Read {
    at: u64,
    physical: u32,
}
pod_struct!(Read { 1 => at: u64, 2 => physical: u32 });

#[derive(Clone, Copy, Default)]
struct Burst {
    start: u64,
    end: u64,
    data: u16,
}
pod_struct!(Burst { 1 => start: u64, 2 => end: u64, 3 => data: u16 });

#[derive(Clone, Copy, Default)]
pub(crate) struct State {
    banks: [u8; 8],
    controls: u8,
    overlap: Overlap,
    music: music::State,
    edio: edio::State,
}
pod_struct!(State {
    1 => banks: [u8; 8], 2 => controls: u8, 3 => overlap: Overlap,
    4 => music: music::State, 5 => edio: edio::State,
});

#[derive(Clone)]
pub(crate) struct Config {
    pub(crate) identity: [u8; 32],
    pub(crate) sd_identity: [u8; 32],
    music: Option<MusicPack>,
    edio: edio::Config,
}

impl State {
    pub(crate) fn valid(&self, config: &Config) -> bool {
        self.banks.iter().all(|&b| b < 32)
            && self.controls < 16
            && self
                .overlap
                .read
                .is_none_or(|r| (r.physical as usize) < CAPACITY && r.physical & 1 == 0)
            && self.overlap.burst.is_none_or(|b| b.start <= b.end)
            && self.music.valid(config.music.as_ref())
            && self.edio.valid(&config.edio)
    }
}

enum Graphics {
    Orfx(Box<orfx::Board>),
    Hur(Box<cartfx::Board>),
}

impl Graphics {
    fn mount(model: FpgaModel, identity: &mut Sha256) -> Option<Self> {
        match model {
            FpgaModel::Orfx => {
                identity.update(b"ORFX");
                Some(Graphics::Orfx(Box::default()))
            }
            FpgaModel::CartFxHur => {
                identity.update(b"CartFX-HUR");
                Some(Graphics::Hur(Box::default()))
            }
            _ => None,
        }
    }
}

pub(crate) struct Cart {
    graphics: Option<Graphics>,
    recovery: Option<Box<cartfx::Board>>,
    pub(crate) state: State,
    pub(crate) config: Config,
    pub(crate) ram: MemBlock,
    pub(crate) sd: MemBlock,
    program: Option<Arc<[u8]>>,
    battery: Battery,
    protected: bool,
    written: BTreeSet<usize>,
    pal: bool,
    m92: Option<Box<m92::Window>>,
}

impl Cart {
    pub(crate) fn new(
        mount: Mount,
        program: Option<Arc<[u8]>>,
        battery: &[u8],
        pal: bool,
    ) -> Result<Self, ProLoadError> {
        let m92 = match mount.fpga {
            FpgaModel::Ssf | FpgaModel::Orfx | FpgaModel::CartFxHur => None,
            FpgaModel::IremM92 => {
                if program.is_none() || mount.battery != Battery::PerGame {
                    return Err(ProLoadError::UnsupportedFpga(mount.fpga));
                }
                let window = mount
                    .m92_host
                    .map_or_else(m92::Window::onboard, |factory| m92::Window::new(factory()));
                Some(Box::new(window))
            }
        };
        if program.as_ref().is_some_and(|p| p.len() > CAPACITY) {
            return Err(ProLoadError::ProgramTooLarge);
        }
        let (edio, sd, edio_state) = edio::prepare(mount.sd)?;
        let mut identity = Sha256::new();
        identity.update(b"32X Mega EverDrive PRO v1");
        identity.update([
            match mount.battery {
                Battery::PerGame => 0,
                Battery::Shared(slot) => slot.number(),
            },
            u8::from(mount.write_protected),
            u8::from(program.is_some()),
        ]);
        if let Some(program) = &program {
            identity.update((program.len() as u64).to_le_bytes());
            identity.update(program);
        }
        if let Some(pack) = &mount.music {
            identity.update([1]);
            identity.update(pack.identity());
        } else {
            identity.update([0]);
        }
        let mut sd_hash = Sha256::new();
        edio.identity(&sd, &mut sd_hash);
        edio_state.identity(&sd, &mut sd_hash);
        let sd_identity: [u8; 32] = sd_hash.finalize().into();
        identity.update(sd_identity);
        if m92.is_some() {
            identity.update(b"live Irem M92");
        }

        let graphics = Graphics::mount(mount.fpga, &mut identity);
        let mut cart = Self {
            graphics,
            recovery: None,
            state: State {
                edio: edio_state,
                ..State::default()
            },
            config: Config {
                identity: identity.finalize().into(),
                sd_identity,
                music: mount.music,
                edio,
            },
            ram: MemBlock::new(
                MemId {
                    path: *b"xpro",
                    key: 1,
                },
                MemClass::Durable,
                CAPACITY,
            ),
            sd,
            program,
            battery: mount.battery,
            protected: mount.write_protected,
            written: BTreeSet::new(),
            pal,
            m92,
        };
        match cart.battery {
            Battery::PerGame => {
                cart.fill_pattern(CAPACITY);
                cart.stage_program();
                let base = CAPACITY - BANK_BYTES;
                assert!(
                    cart.ram
                        .write(base, &battery[..battery.len().min(BANK_BYTES)])
                );
            }
            Battery::Shared(_) => {
                let prefix = battery.len().min(CAPACITY);
                assert!(cart.ram.write(0, &battery[..prefix]));
                assert!(cart.ram.fill(prefix, CAPACITY - prefix, 0xff));
            }
        }
        cart.reset();
        Ok(cart)
    }

    fn fill_pattern(&mut self, len: usize) {
        let data: Vec<_> = (0..len / 2)
            .flat_map(|i| {
                let index = u16::try_from(i & 0xffff).unwrap();
                0x5a5a_u16
                    .wrapping_add(index.wrapping_mul(0x9e37))
                    .to_be_bytes()
            })
            .collect();
        assert!(self.ram.write(0, &data));
    }

    fn stage_program(&mut self) {
        if let Some(program) = &self.program {
            assert!(self.ram.write(0, &program[..program.len() & !1]));
        }
    }

    // CD reads may fault after the accelerator has consumed commands.
    // Keep this private mark paired with the current run's recovery slot.
    pub(crate) fn mark_graphics(&mut self) -> bool {
        let Some(Graphics::Hur(board)) = &self.graphics else {
            return false;
        };
        match &mut self.recovery {
            Some(saved) => saved.clone_from(board),
            None => self.recovery = Some(board.clone()),
        }
        true
    }

    pub(crate) fn restore(&mut self, state: &State) {
        if let (Some(Graphics::Hur(board)), Some(saved)) = (&mut self.graphics, &self.recovery) {
            board.clone_from(saved);
        }
        self.state = *state;
        self.written.clear();
    }

    pub(crate) fn reset(&mut self) {
        self.state.banks = IDENTITY_MAP;
        self.state.controls = if self.program.is_none() { W | C } else { 0 };
        self.state.overlap = Overlap::default();
        self.state.music.reset();
        match &mut self.graphics {
            Some(Graphics::Orfx(board)) => board.reset(),
            Some(Graphics::Hur(board)) => board.reset(),
            None => (),
        }
        if let Some(window) = &mut self.m92 {
            window.power_reset();
        }
        if self.program.is_some() && matches!(self.battery, Battery::Shared(_)) {
            self.fill_pattern(30 * BANK_BYTES);
            self.stage_program();
        }
    }

    pub(crate) fn bootable(&self) -> bool {
        self.program.is_some() && self.state.controls & C == 0
    }

    pub(crate) fn battery(&self) -> &[u8] {
        let first = if self.battery == Battery::PerGame {
            CAPACITY - BANK_BYTES
        } else {
            0
        };
        &self.ram.bytes()[first..]
    }

    pub(crate) fn import_battery(&mut self, bytes: &[u8]) -> Result<(), top_cart::CartError> {
        let start = CAPACITY - self.battery().len();
        if bytes.len() != CAPACITY - start {
            return Err(top_cart::CartError::SaveLength);
        }
        assert!(self.ram.write(start, bytes));
        Ok(())
    }

    pub(crate) fn take_written(&mut self) -> BTreeSet<usize> {
        core::mem::take(&mut self.written)
    }

    fn writable(&self) -> bool {
        self.state.controls & W != 0 && !self.protected
    }

    fn index(&self, offset: u32) -> usize {
        let offset = offset as usize & 0x3f_ffff;
        usize::from(self.state.banks[offset / BANK_BYTES]) * BANK_BYTES + offset % BANK_BYTES
    }

    fn write_word(&mut self, index: usize, word: u16) {
        let bytes = word.to_be_bytes();
        if self.ram.bytes()[index..index + 2] != bytes {
            assert!(self.ram.write(index, &bytes));
            let base = CAPACITY - self.battery().len();
            if index >= base {
                self.written.insert((index - base) / top_state::PAGE);
            }
        }
    }

    pub(crate) fn time_write(&mut self, req: &CycleReq) {
        let lo = req.data.to_le_bytes()[0];
        let word = if req.size == Size::Byte {
            u16::from_be_bytes([lo; 2])
        } else {
            u16::try_from(req.data & 0xffff).unwrap()
        };
        if let Some(Graphics::Orfx(board)) = &mut self.graphics {
            board.write(req.addr, word, 0, self.state.banks);
        }
        match req.addr & !1 {
            0xa1_30d0 => self.state.edio.send(lo, &mut self.sd, &self.config.edio),
            0xa1_30f0 if word & 0x8000 != 0 => {
                self.state.controls = (word >> 11).to_le_bytes()[0] & (X | W | L | C);
                self.state.banks[0] = lo & 31;
            }
            addr @ 0xa1_30f2..=0xa1_30fe if req.strobes().1 => {
                self.state.banks[((addr - 0xa1_30f0) / 2) as usize] = lo & 31;
            }
            _ => {}
        }
    }

    pub(crate) fn time_read(&mut self, addr: u32) -> Option<u16> {
        self.state.edio.read(addr, &self.sd, &self.config.edio)
    }

    pub(crate) fn accelerator(&self) -> Option<&'static str> {
        match self.graphics {
            Some(Graphics::Orfx(_)) => Some("orfx"),
            Some(Graphics::Hur(_)) => Some("cartfx-hur"),
            None => self.live_m92().then_some("live-m92"),
        }
    }

    fn graphics_word(&mut self, offset: u32, at: u64, sh: bool) -> Option<u16> {
        let local = offset & 0x3f_fffe;
        if let Some(word) = self.state.music.read(local) {
            return Some(word);
        }
        let ram = self.ram.bytes();
        match self.graphics.as_mut()? {
            Graphics::Orfx(board) => board.read(
                local,
                ram,
                emulated_us(at, self.pal),
                self.state.banks,
                self.state.controls,
            ),
            Graphics::Hur(board) if sh => board.read(local, ram, at, master_hz(self.pal)),
            Graphics::Hur(_) => None,
        }
    }

    // Command addresses are logical. Drive each bus word once even for a
    // partial read, and handle a long straddling a decode boundary in order.
    fn graphics_read(&mut self, offset: u32, size: Size, at: u64, sh: bool) -> Option<u32> {
        self.graphics.as_ref()?;
        let first = self.graphics_word(offset, at, sh);
        match size {
            Size::Byte => first.map(|v| u32::from(v.to_be_bytes()[(offset & 1) as usize])),
            Size::Word => first.map(u32::from),
            Size::Long => {
                let hi = first.map_or_else(|| self.read(offset, Size::Word), u32::from);
                let next = offset.wrapping_add(2);
                let last = self.graphics_word(next, at, sh);
                if first.is_none() && last.is_none() {
                    return None;
                }
                let lo = last.map_or_else(|| self.read(next, Size::Word), u32::from);
                Some(hi << 16 | lo)
            }
        }
    }

    pub(crate) fn peek_sh(&self, offset: u32, size: Size) -> u32 {
        if self.graphics.is_none() {
            return self.read(offset, size);
        }
        (0..size as u32).fold(0, |result, i| {
            let at = offset.wrapping_add(i);
            let local = at & 0x3f_fffe;
            let word = match &self.graphics {
                Some(Graphics::Hur(board)) => board.peek(local),
                Some(Graphics::Orfx(board)) => board.peek(local),
                None => None,
            };
            let byte = word.map_or_else(
                || self.read(at, Size::Byte),
                |w| u32::from(w.to_be_bytes()[(at & 1) as usize]),
            );
            result << 8 | byte
        })
    }

    pub(crate) fn read(&self, offset: u32, size: Size) -> u32 {
        (0..size as u32).fold(0, |result, byte| {
            let at = offset.wrapping_add(byte);
            let value = self.state.music.read(at & !1).map_or_else(
                || {
                    let index = self.index(at);
                    self.m92
                        .as_ref()
                        .filter(|_| index / BANK_BYTES == M92_BANK)
                        .and_then(|window| window.peek(m92_offset(index)))
                        .map_or_else(
                            || self.ram.bytes()[index],
                            |word| word.to_be_bytes()[index & 1],
                        )
                },
                |word| word.to_be_bytes()[(at & 1) as usize],
            );
            (result << 8) | u32::from(value)
        })
    }

    pub(crate) fn read_at(&mut self, offset: u32, size: Size, at: u64) -> u32 {
        self.graphics_read(offset, size, at, false)
            .or_else(|| self.m92_read(offset, size, at))
            .unwrap_or_else(|| self.read(offset, size))
    }

    fn m92_read(&mut self, offset: u32, size: Size, at: u64) -> Option<u32> {
        if !self.m92_mapped(offset) {
            return None;
        }
        let index = self.index(offset);
        let next = self.index(offset.wrapping_add(2));
        let window = self.m92.as_mut().unwrap();
        let now = emulated_us(at, self.pal);
        window.advance(now);
        let high = window.read(m92_offset(index), self.ram.bytes());
        match size {
            Size::Byte => high.map(|word| u32::from(word.to_be_bytes()[index & 1])),
            Size::Word => high.map(u32::from),
            Size::Long => {
                let low = (next / BANK_BYTES == M92_BANK)
                    .then(|| window.read(m92_offset(next), self.ram.bytes()))
                    .flatten();
                if high.is_none() && low.is_none() {
                    return None;
                }
                let high = high.map_or_else(|| self.read(offset, Size::Word), u32::from);
                let low =
                    low.map_or_else(|| self.read(offset.wrapping_add(2), Size::Word), u32::from);
                Some((high << 16) | low)
            }
        }
    }

    pub(crate) fn m92_mapped(&self, offset: u32) -> bool {
        self.live_m92() && self.index(offset) / BANK_BYTES == M92_BANK
    }

    pub(crate) fn live_m92(&self) -> bool {
        self.m92.is_some()
    }

    pub(crate) fn m92_failure(&self) -> Option<&str> {
        self.m92.as_ref().and_then(|window| window.failure())
    }

    pub(crate) fn write(&mut self, req: &CycleReq, offset: u32, direct_low: bool, at: u64) {
        let index = self.index(offset);
        if let Some(Graphics::Hur(board)) = &mut self.graphics {
            board.advance(self.ram.bytes(), at, master_hz(self.pal));
        }
        if let Some(Graphics::Orfx(board)) = &mut self.graphics {
            board.write(
                offset,
                u16::try_from(req.data & 0xffff).unwrap(),
                emulated_us(at, self.pal),
                self.state.banks,
            );
        }
        if let Some(window) = self.m92.as_mut().filter(|_| index / BANK_BYTES == M92_BANK) {
            window.advance(emulated_us(at, self.pal));
            if req.size == Size::Word {
                window.write(
                    m92_offset(index),
                    u16::try_from(req.data & 0xffff).unwrap(),
                    self.ram.bytes(),
                );
            }
        }
        if direct_low && offset < 0x8_0000 && !(0x03_f7f6..=0x03_f7ff).contains(&offset) {
            return;
        }
        if self.config.music.is_some() && req.size == Size::Word {
            self.state
                .music
                .write(offset, u16::try_from(req.data & 0xffff).unwrap());
        }
        if self.writable() {
            if req.size == Size::Byte {
                let old = self.ram.bytes()[index & !1..][..2].try_into().unwrap();
                let mut bytes: [u8; 2] = old;
                bytes[index & 1] = req.data.to_le_bytes()[0];
                self.write_word(index & !1, u16::from_be_bytes(bytes));
            } else {
                self.write_word(index, u16::try_from(req.data & 0xffff).unwrap());
            }
        }
    }

    fn overlap_ticks(&self) -> u64 {
        master_hz(self.pal) / 1_000_000
    }

    pub(crate) fn main_write(&mut self, req: &CycleReq, at: u64) {
        if !self.writable() || (0xa1_3000..=0xa1_30ff).contains(&req.addr) {
            return;
        }
        let interval = self.overlap_ticks();
        let data = if req.size == Size::Byte {
            u16::from_be_bytes([req.data.to_le_bytes()[0]; 2])
        } else {
            u16::try_from(req.data & 0xffff).unwrap()
        };
        let start = self
            .state
            .overlap
            .burst
            .filter(|b| at.abs_diff(b.end) <= interval)
            .map_or(at, |b| b.start.min(at));
        self.state.overlap.burst = Some(Burst {
            start,
            end: at,
            data,
        });
        if let Some(read) = self.state.overlap.read
            && at.abs_diff(read.at) <= interval
        {
            self.write_word(read.physical as usize, data);
        }
    }

    #[cfg(test)]
    pub(crate) fn last_main_write(&self) -> Option<(u64, u16)> {
        self.state.overlap.burst.map(|b| (b.end, b.data))
    }

    pub(crate) fn sh_access(&mut self, req: &CycleReq, offset: u32, at: u64) -> u32 {
        if !req.kind.is_write()
            && let Some(value) = self
                .graphics_read(offset, req.size, at, true)
                .or_else(|| self.m92_read(offset, req.size, at))
        {
            return value;
        }
        let index = self.index(offset) & !1;
        self.state.overlap.read = Some(Read {
            at,
            physical: u32::try_from(index).unwrap(),
        });
        let margin = self.overlap_ticks();
        if let Some(b) = self.state.overlap.burst
            && at >= b.start.saturating_sub(margin)
            && at <= b.end.saturating_add(margin)
        {
            self.write_word(index, b.data);
            return 0;
        }
        self.read(offset, req.size)
    }

    pub(crate) fn vblank(&mut self, at: u64) {
        if let Some(pack) = &self.config.music {
            self.state.music.vblank(pack, self.pal, at);
        }
    }

    pub(crate) fn pcm(&self, tick: u64) -> [i16; 2] {
        self.config
            .music
            .as_ref()
            .map_or([0; 2], |pack| self.state.music.sample(pack, self.pal, tick))
    }
}

fn m92_offset(index: usize) -> u32 {
    u32::try_from((index % BANK_BYTES) & !1).unwrap()
}

fn emulated_us(tick: u64, pal: bool) -> u64 {
    let hz = master_hz(pal);
    tick / hz * 1_000_000 + tick % hz * 1_000_000 / hz
}

fn master_hz(pal: bool) -> u64 {
    crate::md::ticks_per_second(pal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Board, MdLoadError, MdOptions, S32x, S32xFirmware, System};
    use alloc::{boxed::Box, string::String, vec};
    use core::num::NonZeroU64;
    use top_bus::CycleKind;

    fn write(addr: u32, size: Size, data: u32) -> CycleReq {
        CycleReq {
            addr,
            size,
            data,
            kind: CycleKind::Write,
            ..CycleReq::default()
        }
    }

    // Single-source protocol examples from the `orfx` and `cartfx` headers.
    #[test]
    fn graphics_use_logical_word_reads_and_leave_the_mapper_intact() {
        let make = |fpga| {
            Cart::new(
                Mount {
                    fpga,
                    ..Mount::default()
                },
                Some(program().bytes().into()),
                &[],
                false,
            )
            .unwrap()
        };
        let mut cart = make(FpgaModel::CartFxHur);
        cart.state.banks[7] = 19;
        let key = [0x3f_868c, 0x3f_b090, 0x3f_1802];
        for addr in key {
            assert_eq!(
                cart.read_at(addr, Size::Word, 0),
                cart.read(addr, Size::Word)
            );
            assert_eq!(cart.peek_sh(addr, Size::Word), cart.read(addr, Size::Word));
        }
        let read = CycleReq {
            size: Size::Word,
            kind: CycleKind::Read,
            ..CycleReq::default()
        };
        assert_eq!(
            cart.sh_access(&read, key[2], 0),
            cart.read(key[2], Size::Word)
        );
        for addr in key {
            cart.sh_access(&read, addr, 0);
        }
        let long = CycleReq {
            size: Size::Long,
            ..read
        };
        assert_eq!(cart.sh_access(&long, 0x3f_0010, 0), 0x0c01_0005);
        assert_eq!(cart.state.banks[7], 19);
        // A retry must recover the private key latch as well as the mapper.
        let saved = cart.state;
        assert!(cart.mark_graphics());
        cart.reset();
        assert_eq!(
            cart.sh_access(&read, key[2], 0),
            cart.read(key[2], Size::Word)
        );
        cart.restore(&saved);
        assert_eq!(cart.sh_access(&long, 0x3f_0010, 0), 0x0c01_0005);
        assert_eq!(cart.state.banks[7], 19);
        let mut cart = make(FpgaModel::Orfx);
        assert!(!cart.mark_graphics());
        for addr in [0x3d_3e1e, 0x3d_3eb0, 0x3d_3fc2] {
            cart.sh_access(&read, addr, 0);
        }
        assert_eq!(cart.sh_access(&long, 0x3d_3000, 0), 0x4f52_4658);
        assert_eq!(cart.read_at(0x3d_3001, Size::Byte, 0), 0x52);
        cart.reset();
        assert_eq!(
            cart.sh_access(&read, 0x3d_3000, 0),
            cart.read(0x3d_3000, Size::Word)
        );
    }

    fn program() -> crate::cartridge::Image {
        let mut bytes = vec![0; 0x400];
        bytes[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
        bytes[0x100..0x110].copy_from_slice(b"SEGA SSF        ");
        bytes[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
        crate::cartridge::Image::from_raw(bytes.into())
    }

    fn firmware() -> S32xFirmware {
        S32xFirmware {
            overlay: Box::new([0; 256]),
            master: Box::new([0; 2048]),
            slave: Box::new([0; 1024]),
        }
    }

    #[derive(Default)]
    struct SyntheticM92 {
        ram: [u8; 2],
        pads: [u16; 2],
        dip: u32,
        command: Option<u8>,
        endless_sound: bool,
        reject: bool,
    }

    impl M92Host for SyntheticM92 {
        fn init(&mut self, psram: &[u8], board: u8) -> Result<(), String> {
            assert_eq!(psram.len(), 0xb8_0000);
            assert_eq!(&psram[..4], &[0, 0xff, 0xff, 0xf0]);
            assert_eq!(&psram[0x400..0x402], &0x1234_u16.to_be_bytes());
            assert!(matches!(board, 0 | 6));
            if self.reject {
                Err("Synthetic init rejection".into())
            } else {
                Ok(())
            }
        }

        fn reset(&mut self) {
            self.ram = [0; 2];
        }

        fn inputs(&mut self, p1: u16, p2: u16, dip: u32) {
            self.pads = [p1, p2];
            self.dip = dip;
        }

        fn frame(&mut self) {
            self.command =
                Some((self.pads[0] ^ self.pads[1]).to_le_bytes()[0] ^ self.dip.to_le_bytes()[0]);
        }

        fn poke(&mut self, address: u32, byte: u8) {
            assert_eq!(address & !1, 0xe_0020);
            self.ram[(address & 1) as usize] = byte;
        }

        fn peek(&mut self, address: u32) -> u8 {
            assert_eq!(address & !1, 0xe_0020);
            self.ram[(address & 1) as usize]
        }

        fn sound_command(&mut self) -> Option<u8> {
            if self.endless_sound {
                return Some(1);
            }
            self.command.take()
        }

        fn picture(&mut self, output: &mut [u16]) -> Result<(), String> {
            output.fill(0x001f);
            output[8 * 320..].fill(0x7c00);
            Ok(())
        }
    }

    #[test]
    fn m92_unterminated_sound_queue_disarms_the_window() {
        let mut window = m92::Window::new(Box::new(SyntheticM92 {
            endless_sound: true,
            ..SyntheticM92::default()
        }));
        let mut staged = vec![0; 0xb8_0000];
        staged[..4].copy_from_slice(&[0, 0xff, 0xff, 0xf0]);
        staged[0x400..0x402].copy_from_slice(&0x1234_u16.to_be_bytes());
        window.write(0x4_13fc, 0x4d39, &staged);
        window.write(0x4_13fe, 0x324b, &staged);
        window.read(0x4_0080, &staged);
        window.advance(1);
        assert_eq!(window.failure(), Some("m92 sound queue did not terminate."));
        assert_eq!(window.read(0x4_0008, &staged), None);
    }

    fn m92_mount(reject: bool) -> Mount {
        Mount {
            fpga: FpgaModel::IremM92,
            m92_host: Some(Arc::new(move || {
                Box::new(SyntheticM92 {
                    reject,
                    ..SyntheticM92::default()
                })
            })),
            ..Mount::default()
        }
    }

    // Single-source W, docs/specs/m92-live.md.
    #[test]
    fn m92_bank_window_only_decodes_after_mapping_and_successful_arm() {
        const BASE: u32 = 0x08_0000;
        let program = program();
        let mut cart =
            Cart::new(m92_mount(false), Some(program.bytes().into()), &[], false).unwrap();
        let write_word = |cart: &mut Cart, address, data| {
            cart.write(&write(address, Size::Word, data), address, false, 0);
        };
        let read = |cart: &mut Cart, offset, at| cart.read_at(BASE + offset, Size::Word, at);
        cart.time_write(&write(0xa1_30f0, Size::Word, 0xa000));
        write_word(&mut cart, 0x400, 0x1234);
        let signature = read(&mut cart, 0x4_0008, 0);
        write_word(&mut cart, BASE + 0x4_13fc, 0x4d39);
        write_word(&mut cart, BASE + 0x4_13fe, 0x324b);
        assert_eq!(read(&mut cart, 0x4_0008, 0), signature);

        cart.time_write(&write(0xa1_30f2, Size::Word, 26));
        let configure = |cart: &mut Cart, offset, high, low| {
            write_word(cart, BASE + offset, high);
            write_word(cart, BASE + offset + 2, low);
        };
        // The register holds nine bits, but the spec selects by board byte.
        configure(&mut cart, 0x4_1000, 0, 0x106);
        configure(&mut cart, 0x4_1004, 0xaffe, 0x0003);
        // A high word written to a different aligned long feeds the arm latch.
        write_word(&mut cart, BASE + 0x4_1020, 0x4d39);
        write_word(&mut cart, BASE + 0x4_13fe, 0x324b);
        assert_eq!(read(&mut cart, 0x4_0008, 0), 0x4d39);
        assert_eq!(read(&mut cart, 0x4_004c, 0), 0x0219);
        assert_eq!(read(&mut cart, 0x4_000e, 0), 2);

        read(&mut cart, 0x5_0020, 0);
        read(&mut cart, 0x4_c0aa, 0); // even = $55
        read(&mut cart, 0x4_c4cc, 0); // odd = $66
        assert_eq!(read(&mut cart, 0x4_0010, 0), 0x6655);
        read(&mut cart, 0x4_c6ee, 0); // both = $77
        assert_eq!(read(&mut cart, 0x4_0010, 0), 0x7777);

        read(&mut cart, 0x4_4400, 0); // Fetch PSRAM word $200 onwards.
        read(&mut cart, 0x4_6000, 0);
        assert_eq!(read(&mut cart, 0x4_8000, 0), 0x1234);
        assert_eq!(read(&mut cart, 0x4_8400, 0), 0x1234);
        assert_eq!(read(&mut cart, 0x4_0020, 0), 1);
        assert_eq!(read(&mut cart, 0x4_0060, 0), 1);
        assert_eq!(read(&mut cart, 0x4_0020, 0), 0);

        read(&mut cart, 0x6_0002, 0); // P1=1
        read(&mut cart, 0x7_0004, 0); // P2=2
        assert_eq!(read(&mut cart, 0x4_0080, 0), 0);
        assert_eq!(read(&mut cart, 0x4_0000, 0), 1);
        assert_eq!(read(&mut cart, 0x4_0002, 0), 0);
        let sound_read = CycleReq {
            size: Size::Word,
            kind: CycleKind::Read,
            ..CycleReq::default()
        };
        assert_eq!(cart.sh_access(&sound_read, BASE + 0x4_e000, 0), 0x0100);
        assert_eq!(read(&mut cart, 0x2, 0), 0); // Unlocked reads slot 2.
        read(&mut cart, 0x4_0100, 0);
        assert_eq!(read(&mut cart, 0x2, 0), 0x7c00);
        assert_eq!(read(&mut cart, 0x204, 0), 1);
        let second = master_hz(false);
        assert_eq!(read(&mut cart, 0x4_0000, second), 5); // Limit the backlog.
        assert_eq!(read(&mut cart, 0x4_0004, second), 5);
        assert_ne!(read(&mut cart, 0x4_0002, second), 0);
        assert_eq!(read(&mut cart, 0x204, second), 1); // Locked data is stable.
        read(&mut cart, 0x4_0180, second);
        assert_eq!(read(&mut cart, 0x4_000e, 2 * second), 7);
        assert_eq!(read(&mut cart, 0x4_0000, 2 * second), 5);
        read(&mut cart, 0x4_0182, 2 * second);
        assert_eq!(read(&mut cart, 0x4_0000, 2 * second), 6);
        read(&mut cart, 0x4_0184, 2 * second);
        assert_eq!(read(&mut cart, 0x4_0002, 2 * second), 3);
        assert_eq!(read(&mut cart, 0x4_0006, 2 * second), 0);
        assert_eq!(read(&mut cart, 0x4_0010, 2 * second), 0);

        configure(&mut cart, 0x4_13fc, 0, 0);
        assert_ne!(read(&mut cart, 0x4_0008, 0), 0x4d39);
        cart.time_write(&write(0xa1_30f2, Size::Word, 31));
        write_word(&mut cart, BASE + 0x4_1000, 0xbeef);
        assert_eq!(&cart.battery()[0x4_1000..0x4_1002], &[0xbe, 0xef]);
    }

    #[test]
    fn m92_guest_bus_runs_in_play_and_refuses_incomplete_state_operations() {
        let mut bytes = program().bytes().to_vec();
        let code = [
            0x33fc_u16, 0xa000, 0x00a1, 0x30f0, // PRO write enable
            0x33fc, 0x1234, 0x0000, 0x0400, // Live data written into the host staging area
            0x33fc, 26, 0x00a1, 0x30f2, // Map physical bank 26 to $080000
            0x23fc, 0x4d39, 0x324b, 0x000c, 0x13fc, // Arm with a long write
            0x3039, 0x000c, 0x0080, // Start by reading the status mirror
            0x3039, 0x000c, 0x0008, // Read and save the live signature
            0x33c0, 0x00ff, 0x0100, 0x3039, 0x000c, 0x0000, // Read and save the frame counter
            0x33c0, 0x00ff, 0x0102, 0x3039, 0x000c, 0x0100, // Lock slot 0
            0x3039, 0x0008, 0x0002, // Read and save the first non-black palette entry
            0x33c0, 0x00ff, 0x0104, 0x3039, 0x000c,
            0xe000, // Read and save the first sound command
            0x33c0, 0x00ff, 0x0106, 0x60fe,
        ];
        for (destination, word) in bytes[0x200..].chunks_exact_mut(2).zip(code) {
            destination.copy_from_slice(&word.to_be_bytes());
        }
        let image = crate::cartridge::Image::from_raw(bytes.into());
        let launch = |mount, options| {
            System::<S32x>::load_pro_cartridge(
                Board::EARLY_NTSC,
                &image,
                Box::default(),
                options,
                firmware(),
                NonZeroU64::MIN,
                mount,
                &[],
            )
        };
        let mut system = launch(m92_mount(false), MdOptions::default()).unwrap();
        let mut recovery = system.slot();
        assert!(system.save(&mut recovery).is_err());
        assert!(system.load(&mut recovery).is_err());
        assert!(system.file_tools(0).is_err());
        assert!(system.encode(&mut [], &mut system.state_scratch()).is_err());
        assert!(matches!(
            launch(
                m92_mount(false),
                MdOptions {
                    strict_video: true,
                    ..MdOptions::default()
                }
            ),
            Err(MdLoadError::MegaEverDrivePro(ProLoadError::LiveM92PlayOnly))
        ));
        let target = crate::Time::md(20_000);
        let mut exact = crate::Inspect::trace(crate::Silent, crate::TableKind::Exact);
        assert_eq!(
            system.run_until(&mut exact, target, &mut recovery),
            crate::RunOutcome::InvalidPolicy
        );
        assert_eq!(
            system.run_until(&mut crate::Play, target, &mut recovery),
            crate::RunOutcome::Reached(target)
        );
        assert_eq!(
            &system.machine.sys.m.board.work_ram()[0x100..0x108],
            &[0x4d, 0x39, 0, 1, 0x7c, 0, 1, 0]
        );
        assert_eq!(system.live_m92_failure(), None);

        let mut failed = launch(m92_mount(true), MdOptions::default()).unwrap();
        let mut recovery = failed.slot();
        assert_eq!(
            failed.run_until(&mut crate::Play, target, &mut recovery),
            crate::RunOutcome::Reached(target)
        );
        assert_eq!(failed.live_m92_failure(), Some("Synthetic init rejection"));
        assert_ne!(
            &failed.machine.sys.m.board.work_ram()[0x100..0x102],
            &[0x4d, 0x39]
        );
    }

    // Single-source F, crates/top-core/src/x32cd/ram_cart.rs §§2, 4.
    #[test]
    fn pro_ctrl0_protection_and_all_windows_reset() {
        let program = program();
        let mut cart =
            Cart::new(Mount::default(), Some(program.bytes().into()), &[], false).unwrap();
        assert_eq!(cart.state.banks, IDENTITY_MAP);
        let datum = write(0x20, Size::Word, 0x1234);
        cart.write(&datum, datum.addr, false, 0);
        assert_eq!(cart.read(0x20, Size::Word), 0);
        cart.time_write(&write(0xa1_30f0, Size::Word, 0x201f));
        assert_eq!(cart.state.banks, IDENTITY_MAP);
        cart.time_write(&write(0xa1_30f0, Size::Word, 0xa000));
        cart.write(&datum, datum.addr, true, 0);
        assert_eq!(cart.read(0x20, Size::Word), 0);
        cart.write(&datum, datum.addr, false, 0);
        assert_eq!(cart.read(0x20, Size::Word), 0x1234);
        for window in 1..8_u32 {
            let port = 0xa1_30f0 + 2 * window;
            cart.time_write(&write(port, Size::Byte, 31));
            assert_eq!(
                cart.state.banks[window as usize],
                u8::try_from(window).unwrap()
            );
            cart.time_write(&write(port + 1, Size::Byte, 0));
            assert_eq!(cart.read(window * 0x8_0000 + 0x20, Size::Word), 0x1234);
        }
        cart.time_write(&write(0xa1_30f1, Size::Byte, 0x88));
        assert!(!cart.bootable());
        assert_eq!(cart.state.banks[0], 8);
        cart.reset();
        assert!(cart.bootable());
        assert_eq!(cart.state.banks, IDENTITY_MAP);
        assert_eq!(cart.read(0x20, Size::Word), 0x1234);
        assert!(!cart.writable());
    }

    // Single-source F with the reference 798 open-command decision.
    #[test]
    fn pro_music_accepts_words_only_while_open_and_retains_the_waiter() {
        let pack = MusicPack::new(vec![
            Track {
                number: 1,
                samples: Box::default(),
            },
            Track {
                number: 2,
                samples: vec![[111, -111]; 1000].into(),
            },
            Track {
                number: 3,
                samples: vec![[222, -222]; 1000].into(),
            },
        ])
        .unwrap();
        let mut cart = Cart::new(
            Mount {
                music: Some(pack),
                ..Mount::default()
            },
            None,
            &[],
            false,
        )
        .unwrap();
        for (addr, size, value) in [
            (0x03_f7fe, Size::Word, 0x1103),
            (0x03_f7fa, Size::Byte, 0xcd),
            (0x03_f7fe, Size::Word, 0x1103),
            (0x03_f7fa, Size::Word, 0xcd54),
            (0x03_f7fe, Size::Word, 0x1102),
            (0x03_f7fe, Size::Word, 0x1300),
            (0x03_f7fe, Size::Word, 0x1103),
            (0x03_f7fa, Size::Word, 0),
            (0x03_f7fe, Size::Word, 0x1103),
            (0x03_f7fa, Size::Word, 0xcd54),
        ] {
            cart.write(&write(addr, size, value), addr, false, 0);
        }
        assert_eq!(cart.read(0x03_f7fe, Size::Word), 0xffff);
        cart.vblank(0);
        assert_eq!(cart.pcm(0), [111, -111]);
        assert_eq!(cart.read(0x03_f7fe, Size::Word), 0xffff);
        cart.vblank(10_000_000);
        assert_eq!(cart.pcm(10_000_000), [0; 2]);
        assert_eq!(cart.read(0x03_f7fe, Size::Word), 0);
        cart.write(&write(0x03_f7fe, Size::Word, 0x1400), 0x03_f7fe, false, 0);
        cart.vblank(20_000_000);
        assert_eq!(cart.pcm(20_000_000), [111, -111]);
    }

    #[test]
    fn pro_m92_mount_defaults_to_builtin_board() {
        let model = FpgaModel::from_sha1([
            0xb9, 0x7c, 0x69, 0xdd, 0xa9, 0x7f, 0xd9, 0x05, 0x12, 0x9e, 0x92, 0x97, 0x8d, 0xaa,
            0x58, 0x8e, 0x20, 0xfe, 0xca, 0x56,
        ]);
        let result = System::<S32x>::load_pro_cartridge(
            Board::EARLY_NTSC,
            &program(),
            Box::default(),
            MdOptions::default(),
            firmware(),
            NonZeroU64::MIN,
            Mount {
                fpga: model,
                ..Mount::default()
            },
            &[],
        );
        assert!(result.unwrap().live_m92());
    }

    fn edio_send(cart: &mut Cart, bytes: &[u8]) {
        for &byte in bytes {
            cart.time_write(&write(0xa1_30d1, Size::Byte, u32::from(byte)));
        }
    }

    fn finish_edio_test_write(cart: &mut Cart) {
        assert_eq!(cart.time_read(0xa1_30d2), Some(1));
        assert_eq!(cart.time_read(0xa1_30d0), Some(0));
        edio_send(cart, &[0x33]);
        edio_send(cart, &[0x2b, 0xd4, 0xcf, !0xcf, 0, 0, 3, 0xff]);
        edio_send(cart, &[0x2b, 0xd4, 0xca, !0xca, 0, 0, 0, 2]);
        assert_eq!(cart.time_read(0xa1_30d0), Some(0));
        assert_eq!(cart.time_read(0xa1_30d0), Some(0x2222));
        assert_eq!(cart.time_read(0xa1_30d0), Some(0x3333));
    }

    #[test]
    fn pro_timer_and_mapper_survive_positional_slot_and_file() {
        let build = || {
            System::<S32x>::load_pro_cartridge(
                Board::EARLY_NTSC,
                &program(),
                Box::default(),
                MdOptions::default(),
                firmware(),
                NonZeroU64::MIN,
                Mount {
                    sd: Some(VirtualSd {
                        capacity: 1025,
                        rom_path: "/SHFX.32X".into(),
                        files: Vec::new(),
                    }),
                    ..Mount::default()
                },
                &[],
            )
            .unwrap()
        };
        let mut system = build();
        let cart = system.machine.sys.m.board.pro_mut().unwrap();
        assert_eq!(cart.time_read(0xa1_30d6), Some(0));
        assert_eq!(cart.time_read(0xa1_30d7), Some(1));
        cart.time_write(&write(0xa1_30f2, Size::Word, 31));
        edio_send(cart, b"\x2b\xd4\xc9\x36\x06\x00\x04save");
        edio_send(cart, &[0x2b, 0xd4, 0xcc, !0xcc, 0, 0, 4, 1]);
        assert_eq!(cart.time_read(0xa1_30d0), Some(0));
        edio_send(cart, &[0x22; 1024]);

        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        let mut positional = vec![0; system.positional_len()];
        let mut scratch = system.state_scratch();
        system.encode(&mut positional, &mut scratch).unwrap();
        let mut tools = system.file_tools(0).unwrap();
        let mut bytes = vec![0; tools.size_bound()];
        let len = system.save_file(&mut bytes, &mut tools).unwrap();
        let cart = system.machine.sys.m.board.pro_mut().unwrap();
        assert_eq!(cart.time_read(0xa1_30d6), Some(2));
        cart.time_write(&write(0xa1_30f2, Size::Word, 1));
        system.load(&mut slot).unwrap();
        let cart = system.machine.sys.m.board.pro_mut().unwrap();
        assert_eq!(cart.time_read(0xa1_30d6), Some(2));
        assert_eq!(cart.state.banks[1], 31);
        finish_edio_test_write(cart);

        let mut other = build();
        let mut tools = other.file_tools(0).unwrap();
        other.load_file(&bytes[..len], &mut tools).unwrap();
        let cart = other.machine.sys.m.board.pro_mut().unwrap();
        assert_eq!(cart.time_read(0xa1_30d6), Some(2));
        assert_eq!(cart.state.banks[1], 31);
        finish_edio_test_write(cart);
        other.decode(&positional, &mut scratch).unwrap();
        let cart = other.machine.sys.m.board.pro_mut().unwrap();
        assert_eq!(cart.time_read(0xa1_30d6), Some(2));
        assert_eq!(cart.state.banks[1], 31);
        finish_edio_test_write(cart);
    }
    #[test]
    #[ignore = "build the authored PRO fixture first"]
    fn pro_authored_ssf_and_mdplus_fixture() {
        extern crate std;
        let path = std::env::var_os("TOP_PRO_FIXTURE").expect("path to the authored pro.32x");
        let bytes = std::fs::read(path).unwrap();
        let music = MusicPack::new(vec![
            Track {
                number: 2,
                samples: vec![[111, -111]; 1000].into(),
            },
            Track {
                number: 3,
                samples: vec![[222, -222]; 1000].into(),
            },
        ])
        .unwrap();
        let mut system = System::<S32x>::load_pro_cartridge(
            Board::EARLY_NTSC,
            &crate::cartridge::Image::from_raw(bytes.into()),
            Box::default(),
            MdOptions::default(),
            firmware(),
            NonZeroU64::MIN,
            Mount {
                music: Some(music),
                ..Mount::default()
            },
            &[],
        )
        .unwrap();
        let mut slot = system.slot();
        let end = crate::Time::md(12_000_000);
        assert_eq!(
            system.run_until(&mut crate::Play, end, &mut slot),
            crate::RunOutcome::Reached(end)
        );
        assert_eq!(
            &system.machine.sys.m.board.work_ram()[0x100..0x104],
            b"PASS"
        );
    }
}
