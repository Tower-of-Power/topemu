// SPDX-License-Identifier: MPL-2.0
//! Original Power Base Converter host decode and cartridge-entry state (ADR-0015).
//!
//! Power Base Converter — Master System software on a Mega Drive with Sega's original cartridge-and-card converter.
//!
//! # Used in
//!
//! MD1 and MD2 with the original PBC electrically connected. The shell fits MD1 and obstructs installation on MD2. Stock Genesis 3 and Nomad do not route the mode-select signal to the slot; restoration is reported on Genesis 3 VA1 and Nomad. Modified consoles, combo units and third-party adapters are outside this profile; a passive adapter need not give the original PBC cartridge-entry state (single-source).
//!
//! # Overview
//!
//! At power-on the converter grounds B30 (/M3). The arbiter gives the Z80 the bus and keeps the 68000 in reset. B27 (/VRES) was observed low throughout compatibility mode (single-source for the published pin assignments and reset routing). The converter accepts an SMS cartridge in the upper slot or Sega Card media in the card slot; the card connector also accepts the 3-D glasses adaptor alongside a cartridge game. The European Master System Converter II omits the card slot. An RC pulse at power-up arms the original 315-5342 PLA latch. Timing and the picture/sound table are in `crates/top-vdp/src/ports/pbc.rs`; the MD Mode 4 comparison is in `crates/top-vdp/src/sms/mod.rs`. Numbered citations refer to the references at the end of this header.
//!
//! # Register / port map
//!
//! ```text
//! Z80 I/O address (low byte) | Read | Write
//! $00–$3F | Unclaimed | Even addresses select memory control ($3E), odd select pin control ($3F). Memory-control bit 4 high disables work RAM. Other tested bits had no effect with the test cartridge.
//! $40–$7F | Even reads live V, odd reads latched H | All addresses write the host PSG.
//! $80–$BF | Even reads buffered VDP data, odd reads VDP status and acknowledges the interrupt sources | Even writes data, odd writes one byte of the control pair. Canonical ports are $BE and $BF.
//! $C0–$FF | Only $C0/$DC and $C1/$DD read the two pad groups respectively | Unclaimed on the stock converter.
//! ```
//!
//! # Behaviour and quirks
//!
//! ### Power-on and cartridge entry
//!
//! The project enables this profile on MD1 and MD2 with the original PBC electrically connected. Its shell fits the MD1 and obstructs installation on the MD2. Stock Genesis 3 and Nomad do not route the mode-select signal to the slot. Restoration is reported on Genesis 3 VA1 and Nomad. Modified consoles, combo units and third-party adapters are outside this profile. In particular, a passive adapter need not give the original PBC cartridge-entry state. Model and fit notes \[2], passive adapter reports \[3] (`single-source`).
//!
//! At power-on the converter grounds B30 (/M3). The arbiter gives the Z80 the bus and keeps the 68000 in reset. B27 (/VRES) was observed low throughout compatibility mode. Plutiedev connector diagram \[5], [Melair’s B30 pinout](https://mrmelair.com/2019/01/17/sega-megadrive-genesis-cartridge-pinout/), reset-line observation and schematic interpretation \[6] (`single-source` for the published pin assignments and reset routing).
//!
//! The original converter accepts an SMS cartridge in the upper slot or Sega Card media in the card slot. The card connector also accepts the 3-D glasses adaptor alongside a cartridge game. The European Master System Converter II omits the card slot. An RC pulse at power-up arms the original 315-5342 PLA latch. For cold boot, apply the cartridge-entry state in `U-0442` (`docs/unknowns/U-0442-sms-md-pbc-slot-and-port-decoding.md`) once and start fetching the selected media at $0000. Cartridge-entry register observations and the conflicting RAM observations are recorded in `system §3` (`crates/top-core/src/sms/mod.rs`). The overlay release condition, card select and priority with **two program media** remain `U-0442` (`docs/unknowns/U-0442-sms-md-pbc-slot-and-port-decoding.md`). [Accessory guide](https://www.sega-16.com/2004/08/genesis-accessory-peripheral-guide/), hardware investigation \[4] (`hw-measured` for bootstrap presence, `single-source` for handoff and accessory behavior).
//!
//! **Host Reset after handoff (project choice).** While Reset is held, hold the Z80 in reset. On release apply Z80 reset state and fetch $0000 from the currently mapped media. Leave the overlay released and preserve WRAM, mapper, VDP, sound and I/O state. Only a new power cycle repeats cold entry. The reported /VRES level and apparent Z80 restart do not establish which other devices reset. Host reset observations \[6] (`single-source`), `U-0501` (`docs/unknowns/U-0501-pbc-warm-reset.md`) (`unknown`).
//!
//! ### Z80 bus contract
//!
//! The project places compatibility-port decoding in the host bus arbiter/system ASIC model. Dispatch each Z80 I/O strobe once, as a byte, to the MD VDP data/control interface, PSG or I/O chip according to the table below. The VDP latches successive control bytes low then high. Each data access transfers one byte and advances the VDP address once. Do not duplicate it across lanes or call the native 68000 word-port handler. The word-access rule in `MD Mode 4` (`crates/top-vdp/src/mode4.rs`) applies when the 68000 selects the picture mode with the host still in native bus mode. The precise split of decode and byte steering inside each host is `U-0502` (`docs/unknowns/U-0502-pbc-byte-routing.md`). `MacDonald` §3, Genesis port map \[7], `SMS system decode` (`crates/top-core/src/sms/mod.rs`), `VDP comparison` (`crates/top-vdp/src/sms/mod.rs`) (`single-source` for observable byte operations).
//!
//! Use the SMS address windows and the fitted media's mapper from `system §§1–2` (`crates/top-core/src/sms/mod.rs`). After handoff $0000–$3FFF, $4000–$7FFF and $8000–$BFFF are the three media windows. $C000–$DFFF and $E000–$FFFF alias the same 8 KiB work RAM when enabled. On a Sega mapper, writes to $FFFC–$FFFF reach the mapper as well as enabled RAM. Writes to $DFFC–$DFFF only reach RAM. Native MD sound-CPU banking and the 68000 peripheral map have no role in these transactions. `System §§1.1–2.3` (`crates/top-core/src/sms/mod.rs`) (`consensus` for the windows, RAM mirror and Sega mapper strobes), board routing \[2] (`single-source`).
//!
//! | Z80 I/O address (low byte) | Read | Write |
//! |---|---|---|
//! | $00–$3F | Unclaimed | Even addresses select memory control ($3E), odd select pin control ($3F). Memory-control bit 4 high disables work RAM. Other tested bits had no effect with the test cartridge. |
//! | $40–$7F | Even reads live V, odd reads latched H | All addresses write the host PSG. |
//! | $80–$BF | Even reads buffered VDP data, odd reads VDP status and acknowledges the interrupt sources | Even writes data, odd writes one byte of the control pair. Canonical ports are $BE and $BF. |
//! | $C0–$FF | Only $C0/$DC and $C1/$DD read the two pad groups respectively | Unclaimed on the stock converter. |
//!
//! The table follows MacDonald’s **MD with PBC** observations. Unclaimed I/O reads return $FF there, including $F2. His bare /M3-low MD gave zero or unstable values at unclaimed ports. The $3E evidence leaves card gating untested. For per-bit pad definitions and decode evidence see `system §§1.2–1.4, 6.2` (`crates/top-core/src/sms/mod.rs`) and `U-0442` (`docs/unknowns/U-0442-sms-md-pbc-slot-and-port-decoding.md`) (`single-source` for PBC mirrors and unclaimed reads). For a discriminating test hold pad A Up: $DC.D0 should clear while $DE and $F2 still read $FF.
//!
//! ### Pads, Pause and Reset
//!
//! The two MD controller sockets serve the SMS pad groups. A passive pad grounds the direction and button pins when pressed. A three-button MD pad with TH high maps B/C to buttons 1/2. With TH driven low its multiplexer presents A/Start and pulls the two horizontal direction bits low. Thus software driving TH can read different inputs from the two pad types. $DD.D5 (CONT) is reported low on MD. Regional TR output readback remains [U-0454]. `MD I/O, passive pad` (`crates/top-io/src/lib.rs`), `system §1.3` (`crates/top-core/src/sms/mod.rs`) (`official` for SMS pad wiring, `single-source` for PBC observations).
//!
//! The MD has no console Pause button. The converter’s own switch asserts the Z80 NMI via the connector signal normally used for address bit A23. One press enters the Z80 NMI handler at $0066 on an eligible instruction boundary. Project input policy models an ideal active-low switch on VA23, one falling edge on press, no repeat while held, and re-arm on release. This follows the documented pin polarity and edge-triggered NMI. Physical contact bounce and any resulting extra edges are unmeasured. Connector pin functions \[5], `U-0505` (`docs/unknowns/U-0505-pbc-pause-bounce.md`). The game decides what that interrupt does. MD pad Start is a pad pin. The MD Reset button is a separate host reset source with unresolved warm-reset scope. [Connector observations](https://gendev.spritesmind.net/forum/viewtopic.php?t=1712), [PBC switch](https://nerdlypleasures.blogspot.com/2022/04/mastering-sega-master-system.html) (`single-source`), `Z80 interrupt behavior` (`crates/top-z80/src/engine.rs` §7.2), [Sega SMS manual, interrupts](https://www.smspower.org/Development/SMSOfficialDocs) (`official`), [U-0448] (`unknown` for reset domains).
//!
//! ### Reported software differences
//!
//! The catalogue distinguishes original MD1/PBC reports from passive-adapter failures and export-region MD-pad reports. These are observations to reproduce with synthetic probes. Each title attribution is `single-source`. Preserve region, pad type, converter and VDP revision when comparing a report.
//!
//! | Software | Behavior and source |
//! |---|---|
//! | F-16 Fighting Falcon | Gameplay selects a legacy video mode and goes black. A running CPU with a black raster is a distinct outcome from failure to fetch the card. Compatibility catalogue \[3], `MacDonald` §13 \[1] |
//! | Bart vs. the Space Mutants | Palette corruption when software expects a VRAM write with code bit 1 set. `MacDonald` §13 \[1] |
//! | Cosmic Spacehead, Micro Machines, Fantastic Dizzy | Extended-height dependence is reported for all three. Cosmic Spacehead additionally uses a first control byte to change the live address. These make separate probes. `MacDonald` §13 \[1], compatibility catalogue \[3], `U-0500` (`docs/unknowns/U-0500-pbc-extended-height.md`) |
//! | Ys (Japanese release) | Missing SMS1 name-table mirroring affects the status display. Exercise R2.D0 with distinguishable tile rows. `MacDonald` §13 \[1], board compatibility notes \[2] |
//! | Alien Syndrome, Bomber Raid, Great Volleyball, Montezuma’s Revenge, Penguin Land, Shanghai, Tennis Ace, Where in the World Is Carmen Sandiego?, Wonder Boy in Monster Land | Reported controller incompatibilities on export hardware with an MD pad. Compare both pad types before attributing input failure to the converter. Controller catalogue \[3], `MD pad behavior` (`crates/top-io/src/pad.rs`) |
//! | 4 PAK All Action, Street Fighter II, Alien 3 | Reported respectively to return to the menu on selection, enter two-player play, and have an unspecified incompatibility. The catalogue establishes no common mechanism. Compatibility catalogue \[3] |
//!
//! ### Public diagnostics and acceptance
//!
//! | Public test program | PBC observation to record |
//! |---|---|
//! | [FluBBa’s SmsVdpTest](https://github.com/FluBBaOfWard/SmsVdpTest/blob/490c00b38c83012dee5a7a582097f080c210a3e7/README.md) | Compare port mirrors and raster phases against the **MD** results. In the tester’s coordinates the MD frame IRQ is at −14 dots and the line IRQ at −13 (both H=$F6). `Timing comparison` (`crates/top-vdp/src/sms/mod.rs`) |
//! | [sverx’s SMSTestSuite](https://github.com/sverx/SMSTestSuite/blob/985bc04fef6f3dc3c3450fbc84242676f241d316/main.c#L671-L698) | Record sprite zoom detection and system information. Check undoubled MD sprites against an SMS2 positive control. |
//! | [SMSmemtest](https://github.com/sverx/SMSmemtest) | Record the RAM checks on the host. Pair this with a separate mirror/mapper-strobe probe for the two upper memory windows. |
//! | [ZEXALL-SMS](https://github.com/maxim-zhao/zexall-sms/tree/8bfcd2ca594fa95c8dd7be33da64043b706e5480) | Record Z80 instruction-group results after cartridge handoff. This exercises the executing CPU independently of the visible palette. |
//!
//! Public diagnostics here supply `single-source` expectations until the exact version, board and result are recorded together. For a PBC golden also capture one NMI per press across several fields, status-read acknowledgement with line and frame IRQ pending together, four DAC steps, and the first cartridge fetch after bootstrap handoff. No ROM was downloaded or executed in this research pass.
//!
//! # Known unknowns
//!
//! - [U-0002] — Complete VDP access-slot schedule for every mode and edge case
//! - [U-0411] — PBC data writes after a register command
//! - [U-0442] — Power Base Converter slot selection and cartridge entry
//! - [U-0448] — Warm reset domains and cartridge state
//! - [U-0454] — TH and TR output readback
//! - [U-0500] — What does an MD/PBC draw for the SMS2 extended-height selections?
//! - [U-0501] — Warm reset after cartridge entry
//! - [U-0502] — Compatibility-mode byte routing
//! - [U-0503] — PBC bus waits and regional timing
//! - [U-0504] — Readback at the FM ports
//! - [U-0505] — Pause switch bounce
//!
//! # References
//!
//! 1. cm: <https://www.smspower.org/uploads/Development/msvdp-20021112.txt>
//! 2. board: <https://consolemods.org/wiki/Genesis:Master_System_Games_Info>
//! 3. games: <https://consolemods.org/wiki/Master_System:Game_Incompatibilites>
//! 4. pla: <https://www.smspower.org/forums/14084-PowerBaseConverterInfo>
//! 5. pins: <https://www.plutiedev.com/cartridge-slot>
//! 6. signals: <https://gendev.spritesmind.net/forum/viewtopic.php?t=1712>
//! 7. ports: <https://www.smspower.org/uploads/Development/smstech-20021112.txt>
//! 8. trace: <https://www.smspower.org/forums/16485-GenesisMode4VRAMTiming#95841>
//!
//!
//! [U-0002]: archived source
//! [U-0411]: archived source
//! [U-0442]: archived source
//! [U-0448]: archived source
//! [U-0454]: archived source
//! [U-0500]: archived source
//! [U-0501]: archived source
//! [U-0502]: archived source
//! [U-0503]: archived source
//! [U-0504]: archived source
//! [U-0505]: archived source

use alloc::boxed::Box;
use sha2::{Digest, Sha256};
use top_bus::Received;
use top_cart::sms::{self, Latches};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use super::decode::{Route, Target};
use crate::sms::{bus::store_and_strobe, io::set_pause_level};

// ADR-0015 Q-2 / U-0501. A different reset scope selects a new epoch.
pub(super) const WARM_RESET_Z80_ONLY: bool = true;
// Keep the content/reset-profile fingerprint stable for File migration.
// Positional images still bind the current behaviour epoch and descriptor.
pub(super) const PROFILE_EPOCH: u32 = if WARM_RESET_Z80_ONLY { 5 } else { 6 };
pub(super) const PRIOR_EPOCH: u32 = if WARM_RESET_Z80_ONLY { 7 } else { 8 };
pub(super) const BEHAVIOUR_EPOCH: u32 = if WARM_RESET_Z80_ONLY { 9 } else { 10 };
pub const PBC_VIDEO_ACCURACY: &str = "Picture timing is approximate in this build (U-0002/U-0503)";

pub(super) const STATE: MemId = MemId {
    path: *b"PBC ",
    key: 1,
};

const SRAM: MemId = MemId {
    path: *b"PBC ",
    key: 2,
};

// Version, released overlay, memory control, SMS mapper latches and Pause.
// This stamped block participates in Slot, Positional, File and hash state.
const VERSION: u8 = 2;
const WRAM_DISABLE: u8 = 0x10;
const MEMORY_CONTROL: usize = 2;
const MAPPER: usize = 3;
const PAUSE: usize = MAPPER + Latches::WIRE_LEN;
const STATE_LEN: usize = PAUSE + Received::WIRE_LEN;

pub(super) fn describe<W: top_state::Put>(w: &mut W) {
    w.put(&STATE.path);
    VERSION.put(w);
    BEHAVIOUR_EPOCH.put(w);
    bool::describe(w); // overlay released
    u8::describe(w); // memory control
    Latches::describe(w);
    Received::describe(w);
    top_vdp::Ports::describe_pbc(w);
    Target::describe_pbc(w);
}

// Keep the native cartridge inline on the MD hot path.
#[allow(clippy::large_enum_variant)]
pub(super) enum Media {
    Native(top_cart::Cartridge),
    Pbc(Box<Pbc>),
}

impl Media {
    pub fn native(&self) -> Option<&top_cart::Cartridge> {
        match self {
            Self::Native(cart) => Some(cart),
            Self::Pbc(_) => None,
        }
    }

    pub fn native_mut(&mut self) -> Option<&mut top_cart::Cartridge> {
        match self {
            Self::Native(cart) => Some(cart),
            Self::Pbc(_) => None,
        }
    }
}

pub(super) struct Pbc {
    pub cart: sms::Cartridge,
    pub state: MemBlock,
    pub pad: top_io::Accessory,
    pub pause: Received,
}

impl Pbc {
    fn wram_enabled(&self) -> bool {
        self.state.bytes()[MEMORY_CONTROL] & WRAM_DISABLE == 0
    }

    pub fn read(&self, route: Route, wram: &MemBlock) -> u8 {
        let address = u16::try_from(route.address).expect("16-bit PBC route");
        match route.target {
            Target::PbcUpper if self.wram_enabled() => wram.bytes()[usize::from(address & 0x1fff)],
            Target::PbcMedia | Target::PbcUpper => self.cart.read(address),
            _ => 0xff,
        }
    }

    pub fn write(&mut self, route: Route, wram: &mut MemBlock, value: u8) {
        let address = u16::try_from(route.address).expect("16-bit PBC route");
        match route.target {
            Target::PbcMedia | Target::PbcUpper => {
                let ram = (route.target == Target::PbcUpper && self.wram_enabled()).then_some(wram);
                let before = self.cart.latches();
                store_and_strobe(ram, Some(&mut self.cart), address, value);
                if self.cart.latches() == before {
                    return;
                }
                let mut wire = [0; Latches::WIRE_LEN];
                self.cart.latches().put(&mut Writer(&mut wire));
                assert!(self.state.write(MAPPER, &wire));
            }
            Target::PbcMemoryControl => {
                assert!(self.state.set(MEMORY_CONTROL, value & WRAM_DISABLE));
            }
            _ => {}
        }
    }

    pub fn set_pause(&mut self, at: u64, pressed: bool) {
        set_pause_level(&mut self.pause, at, pressed);
        let mut wire = [0; Received::WIRE_LEN];
        self.pause.put(&mut Writer(&mut wire));
        assert!(self.state.write(PAUSE, &wire));
    }

    pub fn restore(&mut self) {
        self.pause = pause_latch(self.state.bytes()).expect("validated PBC Pause");
        self.cart
            .load_latches(mapper_latches(self.state.bytes()).expect("validated PBC block"));
    }
}

pub(super) fn valid_native_cart_placeholder(cart: &top_cart::CartScalars) -> bool {
    let mut expected = [0; top_cart::CartScalars::WIRE_LEN];
    let mut actual = [0; top_cart::CartScalars::WIRE_LEN];
    top_cart::CartScalars::power_on().put(&mut Writer(&mut expected));
    cart.put(&mut Writer(&mut actual));
    expected == actual
}

fn mapper_latches(wire: &[u8]) -> Result<Latches, StateError> {
    let mut latch = Latches::power_on();
    let mut reader = &wire[MAPPER..PAUSE];
    latch.get(&mut reader)?;
    Ok(latch)
}

fn pause_latch(wire: &[u8]) -> Result<Received, StateError> {
    let mut pause = Received::default();
    pause.get(&mut &wire[PAUSE..])?;
    if pause.level > 1 || pause.since == u64::MAX || (pause.edge_id == 0 && pause.level != 0) {
        return Err(StateError::InvalidScalar);
    }
    Ok(pause)
}

pub(super) fn validate_state(
    wire: &[u8],
    board: sms::Board,
    cut: u64,
    sampled: Received,
    accepted: u64,
) -> Result<(), StateError> {
    if wire.len() != STATE_LEN
        || wire[..2] != [VERSION, 1]
        || wire[MEMORY_CONTROL] & !WRAM_DISABLE != 0
        || !mapper_latches(wire)?.valid_for(board)
    {
        return Err(StateError::InvalidScalar);
    }
    let pause = pause_latch(wire)?;
    // Release preserves the edge ID, so the CPU may still hold the earlier
    // asserted sample while the latch is released.
    let stale_press = sampled.level == 1 && pause.level == 0 && sampled.since < pause.since;
    if pause.since > cut
        || sampled.since > pause.since
        || sampled.edge_id > pause.edge_id
        || sampled.level > 1
        || (sampled.edge_id == 0 && sampled.level != 0)
        || (sampled.edge_id == pause.edge_id && sampled.level != pause.level && !stale_press)
        || accepted > pause.edge_id
    {
        return Err(StateError::InvalidScalar);
    }
    Ok(())
}

struct Writer<'a>(&'a mut [u8]);

impl top_state::Put for Writer<'_> {
    fn put(&mut self, bytes: &[u8]) {
        let (head, tail) = core::mem::take(&mut self.0).split_at_mut(bytes.len());
        head.copy_from_slice(bytes);
        self.0 = tail;
    }
}

/// Host revisions supported by the original Power Base Converter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PbcHost {
    Md1,
    Md2,
}

impl PbcHost {
    #[must_use]
    pub const fn board(self, pal: bool) -> super::Board {
        let md2 = matches!(self, Self::Md2);
        super::Board {
            pal,
            version: md2 as u8,
            tmss: md2,
            ..super::Board::EARLY_NTSC
        }
    }
}

/// One resolved SMS payload in the original converter's cartridge or card slot.
pub struct PbcMedia {
    slot: PbcSlot,
    patches: Box<[[u8; 32]]>,
}

enum PbcSlot {
    Cartridge {
        payload: Box<[u8]>,
        board: sms::Board,
    },
    Card(Box<[u8]>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum PbcLoadError {
    MediaCount,
    Cartridge(sms::CartError),
    State(StateError),
}

impl core::fmt::Display for PbcLoadError {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        out.write_str(match self {
            Self::MediaCount => "Choose one cartridge or Sega Card for the Power Base Converter.",
            Self::Cartridge(sms::CartError::PayloadLength) => {
                "This file does not fit the selected Power Base Converter slot."
            }
            Self::Cartridge(_) => {
                "This cartridge board cannot be used with the Power Base Converter."
            }
            Self::State(_) => "Could not start the Power Base Converter.",
        })
    }
}

impl PbcMedia {
    #[must_use]
    pub fn cartridge(payload: Box<[u8]>, board: sms::Board) -> Self {
        Self {
            slot: PbcSlot::Cartridge { payload, board },
            patches: Box::default(),
        }
    }

    #[must_use]
    pub fn card(payload: Box<[u8]>) -> Self {
        Self {
            slot: PbcSlot::Card(payload),
            patches: Box::default(),
        }
    }

    /// Bind the SHA-256 digests of the patches in application order.
    /// The caller supplies the fully resolved payload.
    #[must_use]
    pub fn with_patches(mut self, patches: Box<[[u8; 32]]>) -> Self {
        self.patches = patches;
        self
    }

    /// Resolve separate slot inputs to a single mounted medium.
    ///
    /// # Errors
    /// Requires exactly one supplied payload.
    pub fn from_slots(
        cartridge: Option<(Box<[u8]>, sms::Board)>,
        card: Option<Box<[u8]>>,
    ) -> Result<Self, PbcLoadError> {
        match (cartridge, card) {
            (Some((payload, board)), None) => Ok(Self::cartridge(payload, board)),
            (None, Some(payload)) => Ok(Self::card(payload)),
            _ => Err(PbcLoadError::MediaCount),
        }
    }

    pub(super) fn mount(self, pad: top_io::Accessory) -> Result<Mounted, PbcLoadError> {
        let (payload, board, is_card) = match self.slot {
            PbcSlot::Cartridge { payload, board } => (payload, board, false),
            PbcSlot::Card(payload) => (payload, sms::Board::LINEAR, true),
        };
        let payload_id = sms::PayloadIdentity {
            sha256: Sha256::digest(&payload).into(),
            bytes: u64::try_from(payload.len())
                .map_err(|_| PbcLoadError::Cartridge(sms::CartError::PayloadLength))?,
        };
        let cart = sms::Cartridge::new(
            payload,
            payload_id,
            sms::System::MasterSystem,
            board,
            None,
            SRAM,
        )
        .map_err(PbcLoadError::Cartridge)?;
        let mut state = MemBlock::new(STATE, MemClass::Volatile, STATE_LEN);
        let mut wire = [0; STATE_LEN];
        wire[..2].copy_from_slice(&[VERSION, 1]);
        cart.latches().put(&mut Writer(&mut wire[MAPPER..]));
        assert!(state.write(0, &wire));

        Ok(Mounted {
            media: Pbc {
                cart,
                state,
                pad,
                pause: Received::default(),
            },
            board,
            is_card,
            patches: self.patches,
        })
    }
}

pub(super) struct Mounted {
    pub media: Pbc,
    pub board: sms::Board,
    pub is_card: bool,
    pub patches: Box<[[u8; 32]]>,
}

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, vec, vec::Vec};
    use core::{
        cell::{Cell, RefCell},
        num::NonZeroU64,
    };
    use top_bus::{Apply, CycleKind, CycleReq, CycleStatus, Event, Observer, Reservation, Size};
    use top_cart::sms::{Board, SegaWiring, SramSize};
    use top_state::{Pod, Stateful};

    use super::{Media, PbcHost as Host, PbcLoadError as LoadError, STATE, Target};
    use crate::{
        Inspect, MasterSlot, MdOptions, Play, Resource, Rewind, RunOutcome, System, TableKind,
        Time,
        md::{MAIN, Md, SOUND, chips::DMA},
    };

    const PAGE_SIZE: usize = 0x4000;

    #[derive(Clone, Default)]
    struct Trace {
        cycles: Vec<(u8, Event)>,
        reservations: Vec<(u16, Reservation)>,
        sound_changes: Vec<Apply>,
        ipl4_rise: Cell<bool>,
        int_edges: RefCell<Vec<(u64, u8, u8)>>,
        psg_writes: Cell<u32>,
        irq_samples: Vec<u64>,
        slots: Option<RefCell<Vec<top_bus::observe::ObservationFact>>>,
    }

    impl Rewind for Trace {
        type Mark = Self;

        fn mark(&mut self) -> Self {
            self.clone()
        }

        fn rewind(&mut self, mark: &Self) {
            self.clone_from(mark);
        }
    }

    impl Observer for Trace {
        type Reason = ();
        const ENABLED: bool = true;
        const MD_EVENTS: bool = true;

        fn md_fact(&self, fact: top_bus::observe::ObservationFact) {
            use top_bus::observe::{Detail, SLOT_Z80_INT};
            if matches!(fact.context.detail, Detail::PbcSlot { .. })
                && let Some(slots) = &self.slots
            {
                slots.borrow_mut().push(fact);
            }
            if fact.slot == SLOT_Z80_INT
                && let Detail::Interrupt { from, to, .. } = fact.context.detail
            {
                self.int_edges.borrow_mut().push((fact.at.edge, from, to));
            }
            if matches!(fact.context.detail, Detail::Psg { .. }) {
                self.psg_writes.set(self.psg_writes.get() + 1);
            }
            if let top_bus::observe::Detail::Ipl { before, after, .. } = fact.context.detail
                && before.ipl == 0
                && after.ipl == 4
            {
                self.ipl4_rise.set(true);
            }
        }

        fn event(&mut self, master: u8, event: &Event) {
            if matches!(event, Event::Cycle { .. }) {
                self.cycles.push((master, *event));
            }
            if let Event::Input {
                kind: top_bus::InputKind::Interrupt,
                at,
            } = event
            {
                self.irq_samples.push(*at);
            }
        }

        fn probe(&mut self, _: &top_bus::ProbeEvent, _: bool) -> top_bus::Flow<()> {
            top_bus::Flow::Continue
        }

        fn reserve(&mut self, resource: u16, reservation: &Reservation) {
            self.reservations.push((resource, *reservation));
        }

        fn apply(&mut self, resource: u16, event: &Apply) {
            if resource == Resource::Sound as u16 && event.class == top_bus::Class::Change {
                self.sound_changes.push(*event);
            }
        }
    }

    fn power_on(host: Host, program: &[u8], pcb: Board) -> System<Md> {
        System::power_on_pbc(
            host,
            matches!(host, Host::Md2),
            false,
            Some((program.into(), pcb)),
            None,
            MdOptions::default(),
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    fn run(
        md: &mut System<Md>,
        exec: &mut impl crate::Exec<Obs: Rewind + Observer<Reason: core::fmt::Debug>>,
        edge: u64,
    ) {
        let target = Time::md(edge);
        let mut slot = md.slot();
        let outcome = md.run_until(exec, target, &mut slot);
        assert!(
            matches!(outcome, RunOutcome::Reached(at) if at == target),
            "{outcome:?}"
        );
    }

    fn byte(md: &System<Md>, addr: u16) -> u8 {
        md.debug_byte(MasterSlot::Z80, u32::from(addr)).unwrap()
    }

    fn check_main_held(md: &System<Md>, exec: &Inspect<Trace>) {
        let island = &md.machine.sys.island;
        assert!(island.main.held_in_reset());
        assert_eq!(
            island.board.state.mode[usize::from(MAIN)],
            crate::md::scheduler::Mode::Dormant
        );
        assert!(island.board.state.main_wake.is_none());
        for master in [MAIN, DMA] {
            let stats = &exec.counters.masters[usize::from(master)];
            assert_eq!(stats.cycles, 0);
            assert_eq!(stats.grants, 0);
            assert_eq!(stats.scheduler_entries, 0);
        }
    }

    #[test]
    fn pbc_cold_entry_and_first_cycle_on_both_hosts() {
        for host in [Host::Md1, Host::Md2] {
            let mut md = power_on(host, &[0x76], Board::LINEAR);
            assert_eq!(md.md_board().pal, matches!(host, Host::Md2));
            assert_eq!(md.accessory(top_io::PortId::One), top_io::Accessory::SmsPad);
            let registers = md.sound_registers();
            assert_eq!(
                (registers.pc, registers.hl, registers.sp, registers.r),
                (0, 0xe001, 0xdfff, 0x04)
            );
            assert_eq!(
                (
                    byte(&md, 0xc000),
                    byte(&md, 0xdfff),
                    byte(&md, 0xe000),
                    byte(&md, 0xffff)
                ),
                (0, 6, 0, 6)
            );
            let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
            run(&mut md, &mut exec, 181);
            assert_eq!(md.sound_registers().r, 5);
            check_main_held(&md, &exec);
            assert!(matches!(exec.obs.cycles[0], (SOUND, Event::Cycle {
                target, kind: CycleKind::Fetch, addr: 0, data: 0x76, request: 0, grant: 0, end: 180, ..
            }) if target == Target::PbcMedia as u16));
        }
    }

    #[test]
    fn pbc_mode4_ipl_leaves_main_dormant_during_a_z80_reset() {
        for kind in [TableKind::Fast, TableKind::Exact] {
            let mut md = power_on(Host::Md1, &[0x76], Board::LINEAR);
            let vdp = &mut md.machine.sys.chips.vdp;
            vdp.pbc_write_control(0x14).unwrap();
            vdp.pbc_write_control(0x80).unwrap();
            // Select Mode 4 with the display blank, so only the counters run.
            vdp.pbc_write_control(0).unwrap();
            vdp.pbc_write_control(0x81).unwrap();
            assert_eq!(vdp.raster().observed_position().mode[..2], [0x14, 0]);
            assert_eq!(vdp.raster().ipl(), 0);
            md.submit_reset(Time::md(2_000), true).unwrap();
            md.submit_reset(Time::md(20_000), false).unwrap();
            md.submit_input(
                Time::md(12_000),
                top_io::PortId::One,
                top_io::Event::Pad(top_io::buttons::UP),
            )
            .unwrap();
            let mut exec = Inspect::trace(Trace::default(), kind);
            run(&mut md, &mut exec, 5_000);
            assert!(md.machine.sys.island.sound.held_in_reset());
            let sound_before = exec.counters.masters[usize::from(SOUND)].cycles;
            run(&mut md, &mut exec, 19_000);
            assert_eq!(md.machine.sys.chips.vdp.raster().ipl(), 4);
            assert!(exec.obs.ipl4_rise.get());
            assert_eq!(md.machine.sys.chips.timing.z80_int(), 1);
            assert!(matches!(&exec.obs.int_edges.borrow()[..], [(_, 0, 1)]));
            assert_eq!(
                md.pad_buttons(top_io::PortId::One),
                Some(top_io::buttons::UP)
            );
            assert!(md.machine.sys.island.sound.held_in_reset());
            assert_eq!(
                exec.counters.masters[usize::from(SOUND)].cycles,
                sound_before
            );
            check_main_held(&md, &exec);
            run(&mut md, &mut exec, 24_000);
            assert!(!md.machine.sys.island.sound.held_in_reset());
            assert!(exec.counters.masters[usize::from(SOUND)].cycles > sound_before);
            assert_eq!(md.machine.sys.chips.vdp.raster().ipl(), 4);
            check_main_held(&md, &exec);
        }
    }

    const SEGA_PROGRAM: &[u8] = &[
        0x3a, 0xff, 0x3f, // LD A,($3FFF)
        0x3a, 0x00, 0x40, // LD A,($4000)
        0x3a, 0x00, 0x80, // LD A,($8000)
        0x3e, 0x03, 0x32, 0xff, 0xdf, // RAM mirror only
        0x3a, 0xff, 0xff, 0x32, 0x10, 0xc0, // read mirrored $03
        0x3a, 0x00, 0x80, 0x32, 0x11, 0xc0, // page still $02
        0x3e, 0x03, 0x32, 0xff, 0xff, // strobe mapper and write RAM
        0x3a, 0x00, 0x80, 0x32, 0x12, 0xc0, // page now $03
        0x3e, 0x10, 0x32, 0xfc, 0xff, // select upper SRAM
        0x3e, 0x52, 0x32, 0x00, 0xc0, // both WRAM and upper SRAM store $52
        0x3e, 0x00, 0x32, 0xfc, 0xff, // store into old SRAM, then deselect it
        0x3e, 0x10, 0xd3, 0x3e, // disable WRAM
        0x3a, 0x00, 0xe0, 0x47, // B=$FF with no backing RAM
        0x3e, 0x10, 0x32, 0xfc, 0xff, // restore upper SRAM without overwriting it
        0x3a, 0xfc, 0xdf, 0x4f, // C=$00 from the old SRAM responder
        0x3a, 0x00, 0xc0, 0x57, // D=$52 from upper SRAM
        0x3e, 0x53, 0x32, 0x00, 0xe0, // write SRAM while leaving WRAM unchanged
        0x3a, 0x00, 0xc0, 0x5f, // E=$53 from the same physical KiB8 SRAM
        0x3e, 0x00, 0xd3, 0x00, // re-enable WRAM via even alias $00
        0x3a, 0x00, 0xe0, // A=$52 with WRAM again taking priority
        0x36, 0x76, // LD (HL),$76, with cold entry HL=$E001
        0xc3, 0x01, 0x80, // fetch from the mapped third window, then from WRAM
    ];

    #[test]
    fn pbc_memory_mapper_and_ram_disable_use_sound_only() {
        let pcb = Board::sega(SegaWiring::Pages3, Some(SramSize::KiB8));
        let mut rom = vec![0; 4 * PAGE_SIZE];
        for (page, bytes) in (0_u8..).zip(rom.chunks_mut(PAGE_SIZE)) {
            bytes.fill(page);
        }
        rom[..SEGA_PROGRAM.len()].copy_from_slice(SEGA_PROGRAM);
        rom[3 * PAGE_SIZE + 1..3 * PAGE_SIZE + 4].copy_from_slice(&[0xc3, 0x01, 0xe0]);
        let check = |md: &System<Md>| {
            let regs = md.sound_registers();
            assert_eq!((regs.a, regs.bc, regs.de), (0x52, 0xff00, 0x5253));
            assert_eq!(&md.sound_ram()[0x10..0x13], &[3, 2, 3]);
            assert_eq!(byte(md, 0x8000), 3);
            assert_eq!(byte(md, 0xdfff), 3);
        };

        let mut fast = power_on(Host::Md1, &rom, pcb);
        let mut exact = power_on(Host::Md1, &rom, pcb);
        let mut f = Inspect::trace(Trace::default(), TableKind::Fast);
        let mut e = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut fast, &mut f, 20_000);
        run(&mut exact, &mut e, 20_000);
        check(&fast);
        check(&exact);
        assert_eq!(f.obs.cycles, e.obs.cycles);
        assert_eq!(f.obs.reservations, e.obs.reservations);
        assert_eq!(f.obs.sound_changes, e.obs.sound_changes);
        check_zero_waits(&f.obs);
        for address in [0x8001, 0xe001] {
            assert!(f.obs.cycles.iter().any(|(_, event)| matches!(event,
                Event::Cycle { kind: CycleKind::Fetch, addr, .. } if *addr == address
            )));
        }

        // Slot restore, then warm Reset. The ROM at $0000 starts with reads, so
        // resetting does not rewrite mapper registers before this check.
        let mut slot = fast.slot();
        fast.save(&mut slot).unwrap();
        fast.submit_soft_reset(Time::md(20_000)).unwrap();
        run(&mut fast, &mut f, 24_000);
        assert_eq!(byte(&fast, 0x8000), 3);
        assert_eq!(byte(&fast, 0xc000), 0x52);
        assert!(
            f.obs
                .cycles
                .iter()
                .any(|(_, event)| matches!(event, Event::Cycle {
            kind: CycleKind::Fetch, addr: 0, grant, ..
        } if *grant >= 20_000))
        );
        check_main_held(&fast, &f);
        fast.load(&mut slot).unwrap();
        check(&fast);
    }

    fn check_zero_waits(trace: &Trace) {
        // The last granted cycle may still be pending at the exclusive cut.
        assert!((trace.cycles.len()..=trace.cycles.len() + 1).contains(&trace.reservations.len()));
        for ((master, event), (resource, res)) in trace.cycles.iter().zip(&trace.reservations) {
            let Event::Cycle {
                kind,
                target,
                seq,
                addr,
                status,
                request,
                grant,
                end,
                ..
            } = *event
            else {
                unreachable!()
            };
            assert_eq!(
                (*master, res.master, *resource, res.seq),
                (SOUND, SOUND, Resource::Sound as u16, seq)
            );
            assert_eq!(res.end, Some(Time::md(end)));
            assert_eq!(status, CycleStatus::Ok);
            assert_eq!(grant, request, "wait on {kind:?} at {addr:#06x}");
            let clocks = match kind {
                CycleKind::Read | CycleKind::Write => 3,
                CycleKind::Fetch | CycleKind::IoRead | CycleKind::IoWrite => 4,
                CycleKind::Iack => 7, // IM 1 includes one internal T-state.
                _ => panic!("unexpected PBC cycle {kind:?}"),
            };
            assert!(u8::try_from(target).unwrap() >= Target::PbcMedia as u8);
            assert_eq!(
                end - grant,
                clocks * u64::from(top_time::Z80_TICKS),
                "cycle length on {kind:?} at {addr:#06x}",
            );
        }
    }

    #[test]
    fn pbc_byte_decode_uses_low_port_and_exact_pad_mirrors_single_source() {
        use Target::*;

        let mut rom = Vec::new();
        for high in [0, 0x37, 0xff] {
            for port in 0..=u8::MAX {
                rom.extend([0x01, port, high, 0xed, 0x78]); // LD BC,port / IN A,(C)
            }
        }
        rom.extend([0x3e, 0xff]);
        for high in [0, 0x37, 0xff] {
            for port in 0..=u8::MAX {
                rom.extend([0x01, port, high, 0xed, 0x79]); // LD BC,port / OUT (C),A
            }
        }
        rom.push(0x76);
        let mut md = power_on(Host::Md1, &rom, Board::LINEAR);
        md.submit_input(Time::md(0), top_io::PortId::One, top_io::Event::Pad(1))
            .unwrap();
        let board = &md.machine.sys.island.board;
        for port in 0..=0xff_u32 {
            let expected = match port {
                0..=0x3f => (
                    PbcUnclaimed,
                    [PbcMemoryControl, PbcPinControl][port as usize & 1],
                ),
                0x40..=0x7f => ([PbcVCounter, PbcHCounter][port as usize & 1], PbcPsg),
                0x80..=0xbf => (
                    [PbcVdpData, PbcVdpStatus][port as usize & 1],
                    [PbcVdpData, PbcVdpControl][port as usize & 1],
                ),
                0xc0 | 0xdc => (PbcPadA, PbcUnclaimed),
                0xc1 | 0xdd => (PbcPadB, PbcUnclaimed),
                _ => (PbcUnclaimed, PbcUnclaimed),
            };
            for high in [0, 0x37, 0xff] {
                for (kind, target) in [
                    (CycleKind::IoRead, expected.0),
                    (CycleKind::IoWrite, expected.1),
                ] {
                    let addr = (high << 8) | port;
                    let req = CycleReq {
                        master: SOUND,
                        addr,
                        size: Size::Byte,
                        kind,
                        ..CycleReq::default()
                    };
                    let route = board.route(&req);
                    assert_eq!(
                        (route.address, route.target, route.buses),
                        (addr, target, Resource::Sound.bit())
                    );
                }
            }
        }
        let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
        run(&mut md, &mut exec, 1_600_000);
        check_zero_waits(&exec.obs);
        let io_cycles = |expected| {
            exec.obs
                .cycles
                .iter()
                .filter_map(move |(_, event)| match *event {
                    Event::Cycle {
                        kind, addr, data, ..
                    } if kind == expected => Some((addr, data)),
                    _ => None,
                })
        };
        let mut reads = io_cycles(CycleKind::IoRead);
        for high in [0, 0x37, 0xff] {
            for port in 0..=0xff {
                let (addr, data) = reads.next().unwrap();
                assert_eq!(addr, (high << 8) | port);
                match port {
                    0xc0 | 0xdc => assert_eq!(data, 0xfe),
                    0xc1 | 0xdd => assert_eq!(data, 0xdf),
                    0..=0x3f | 0xc0..=0xff => assert_eq!(data, 0xff),
                    _ => {}
                }
            }
        }
        assert!(reads.next().is_none());
        let mut writes = io_cycles(CycleKind::IoWrite);
        for high in [0, 0x37, 0xff] {
            for port in 0..=0xff {
                assert_eq!(writes.next(), Some(((high << 8) | port, 0xff)));
            }
        }
        assert!(writes.next().is_none());
        assert_eq!(exec.obs.psg_writes.get(), 3 * 64);
    }

    fn out(program: &mut Vec<u8>, port: u8, value: u8) {
        program.extend([0x3e, value, 0xd3, port]); // LD A,value / OUT (port),A
    }

    fn register(program: &mut Vec<u8>, index: u8, value: u8) {
        out(program, 0xbf, value);
        out(program, 0xbf, 0x80 | index);
    }

    #[test]
    fn pbc_socket_th_and_psg_single_strobe_single_source() {
        use top_io::{Event as Input, PortId::One, buttons};

        let mut rom = Vec::new();
        out(&mut rom, 0x6a, 0x93);
        out(&mut rom, 0xf2, 0x9e); // Unclaimed writes do not reach the PSG.
        for value in [0x0d, 0x2d, 0x1e] {
            out(&mut rom, 0x01, value);
            rom.extend([0xdb, 0xdc, 0xdb, 0xdd, 0xdb, 0x7f]);
        }
        rom.push(0x76);

        for md_pad in [false, true] {
            let mut md = System::power_on_pbc(
                Host::Md1,
                false,
                md_pad,
                Some((rom.clone().into_boxed_slice(), Board::LINEAR)),
                None,
                MdOptions::default(),
                NonZeroU64::MIN,
            )
            .unwrap();
            md.submit_input(
                Time::md(0),
                One,
                Input::Pad(buttons::UP | buttons::C | buttons::START),
            )
            .unwrap();
            let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
            run(&mut md, &mut exec, 12_000);
            check_zero_waits(&exec.obs);
            let reads: Vec<_> = exec
                .obs
                .cycles
                .iter()
                .filter_map(|(_, event)| match *event {
                    Event::Cycle {
                        kind: CycleKind::IoRead,
                        data,
                        ..
                    } => Some(data),
                    _ => None,
                })
                .collect();
            let rising = exec
                .obs
                .cycles
                .iter()
                .find_map(|(_, event)| match *event {
                    Event::Cycle {
                        kind: CycleKind::IoWrite,
                        addr: 0x2d01,
                        effect,
                        ..
                    } => Some(effect),
                    _ => None,
                })
                .unwrap();
            let h = u32::try_from(rising / 30 / 2).unwrap();
            let a_low = if md_pad { 0xd2 } else { 0xde };
            assert_eq!(reads, [a_low, 0x9f, 0, 0xde, 0xdf, h, 0xfe, 0xdf, h]);
            assert_eq!(exec.obs.psg_writes.get(), 1);
            let psg = md.machine.sys.chips.psg.view();
            assert_eq!((psg.latched, psg.atten[0]), (1, 3));
        }
    }

    #[test]
    fn pbc_byte_pair_refill_wrap_and_retained_cram_code_single_source() {
        let mut rom = Vec::new();
        out(&mut rom, 0xbf, 0xff);
        out(&mut rom, 0xbf, 0x7f); // VRAM write at $3FFF.
        out(&mut rom, 0xbf, 0x52); // An incomplete command leaves $3FFF effective.
        out(&mut rom, 0xbe, 0xa5);
        out(&mut rom, 0xbe, 0x64); // Wrap to $0000.
        out(&mut rom, 0xbf, 0xff);
        out(&mut rom, 0xbf, 0x3f); // Prefetch $3FFF and increment to $0000.
        rom.extend([0xdb, 0xbe, 0x67]); // IN A,($BE) / LD H,A
        out(&mut rom, 0xbe, 0xc9); // Write at $0001, leaving the refill buffer alone.
        rom.extend([0xdb, 0xbe, 0x6f]); // IN A,($BE) / LD L,A
        register(&mut rom, 7, 0x35); // Code 10 retained, address $0735.
        out(&mut rom, 0xbe, 0x3f); // CRAM index $15.
        out(&mut rom, 0xbf, 0x16);
        out(&mut rom, 0xbf, 0xc0);
        out(&mut rom, 0xbe, 0x15); // Code 11, CRAM index $16.
        rom.push(0x76);
        let mut md = power_on(Host::Md1, &rom, Board::LINEAR);
        let mut exec = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut md, &mut exec, 18_000);
        check_zero_waits(&exec.obs);
        assert_eq!(md.sound_registers().hl, 0xa564);
        let vdp = &md.machine.sys.chips.vdp;
        assert_eq!(vdp.mode4_fetch(0x3ffe).0.to_le_bytes()[0], 0xa5);
        assert_eq!(vdp.mode4_fetch(0).0, 0x64c9);
        assert_eq!(vdp.inspect_ports().registers[7], 0x35);
        let video = vdp.debug_view();
        assert_eq!(&video.cram[0x2a..0x2e], &[0x06, 0x66, 0x02, 0x22]);

        // Take an exclusive cut after the data strobe and before byte service.
        let first = exec
            .obs
            .cycles
            .iter()
            .find_map(|(_, event)| match *event {
                Event::Cycle {
                    kind: CycleKind::IoWrite,
                    addr: 0xa5be,
                    effect,
                    ..
                } => Some(effect),
                _ => None,
            })
            .unwrap();
        let mut split = power_on(Host::Md1, &rom, Board::LINEAR);
        run(&mut split, &mut Play, first);
        let before = split.machine.sys.chips.vdp.mode4_fetch(0x3ffe).0;
        run(&mut split, &mut Play, first + 1);
        assert_eq!(split.machine.sys.chips.vdp.mode4_fetch(0x3ffe).0, before);
        let mut slot = split.slot();
        split.save(&mut slot).unwrap();
        run(&mut split, &mut Play, first + 61);
        assert_eq!(
            split
                .machine
                .sys
                .chips
                .vdp
                .mode4_fetch(0x3ffe)
                .0
                .to_le_bytes()[0],
            0xa5
        );
        split.load(&mut slot).unwrap();
        assert_eq!(split.machine.sys.chips.vdp.mode4_fetch(0x3ffe).0, before);
        run(&mut split, &mut Play, 18_000);
        let (mut scratch, mut cache) = split.hash_tools();
        assert_eq!(
            split.state_hash(&mut scratch, &mut cache).unwrap(),
            md.state_hash(&mut scratch, &mut cache).unwrap(),
        );
    }

    #[derive(Default)]
    struct Capture(Vec<(crate::av::Span, Vec<crate::av::PixelCode>)>);

    impl crate::av::FrameSink for Capture {
        fn span(&mut self, span: crate::av::Span, codes: &[crate::av::PixelCode]) {
            self.0.push((span, codes.to_vec()));
        }
    }

    #[derive(Default)]
    struct Pcm {
        count: u64,
        audible: bool,
    }

    impl crate::av::AudioSink for Pcm {
        fn push(&mut self, batch: crate::av::PcmBatch<'_>) {
            assert_eq!(batch.rate, 48_000);
            assert_eq!(batch.first, self.count);
            self.count += batch.frames.len() as u64;
            self.audible |= batch.frames.iter().any(|sample| *sample != [0; 2]);
        }
    }

    fn display_program(mode: u8, v_scroll: u8) -> Vec<u8> {
        fn write(program: &mut Vec<u8>, address: u16, code: u8, bytes: &[u8]) {
            let [lo, hi] = address.to_le_bytes();
            out(program, 0xbf, lo);
            out(program, 0xbf, hi | code << 6);
            for &byte in bytes {
                out(program, 0xbe, byte);
            }
        }

        let mut rom = Vec::new();
        register(&mut rom, 2, 0x0c);
        register(&mut rom, 5, 0x7e);
        register(&mut rom, 9, v_scroll);
        write(&mut rom, 0x3000, 1, &[0; 0x700]);
        write(&mut rom, 0, 1, &[0; 32]);
        for tile in 1_u8..=3 {
            let mut pattern = [0; 32];
            for (colour, planes) in [tile]
                .into_iter()
                .chain(tile + 3..=tile + 9)
                .zip(pattern.chunks_exact_mut(4))
            {
                for (plane, byte) in planes.iter_mut().enumerate() {
                    *byte = if colour & (1 << plane) != 0 { 0xff } else { 0 };
                }
            }
            write(&mut rom, 32 * u16::from(tile), 1, &pattern);
        }
        // A lower-numbered sprite obscures the differently coloured sprite
        // sharing X=8. R2.D0 is clear, so row 16 detects SMS1 name folding.
        write(&mut rom, 0x3000, 1, &[1, 0x10, 1, 0, 0, 0x10]);
        write(&mut rom, 0x3008, 1, &[1, 0x04]); // Tile 1, vertically flipped.
        write(&mut rom, 0x300c, 1, &[3, 0]);
        write(&mut rom, 0x3040, 1, &[2, 0x10]); // Next name row for the R9 crossing.
        write(&mut rom, 0x3400, 1, &[2, 0]);
        write(
            &mut rom,
            0x3f00,
            1,
            &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xd0],
        );
        write(
            &mut rom,
            0x3f80,
            1,
            &[0, 3, 8, 3, 8, 1, 16, 3, 40, 3, 56, 3, 72, 3, 88, 3, 104, 3],
        );
        let colours = [0, 0x15, 0x2a, 0x3f, 1, 2, 3, 4, 5, 6, 7, 8, 9];
        write(&mut rom, 0, 3, &colours);
        write(&mut rom, 16, 3, &colours);
        for value in [0x84, 0x04, 0x90] {
            out(&mut rom, 0x7f, value);
        }
        register(&mut rom, 0, mode);
        register(&mut rom, 1, 0x41); // Display on, zoom requested.
        rom.push(0x76);
        rom
    }

    fn assert_mode4_rows(video: &Capture, active: usize, v_scroll: u8) {
        use crate::av::PixelCode;
        let pixel = |y, x: usize| {
            let (_, row) = video.0.iter().find(|(span, _)| span.raster == y).unwrap();
            row[active + x]
        };
        let rgb = |value: u32| {
            PixelCode(
                PixelCode::MD_MODE4 | (value & 0x30) << 5 | (value & 0x0c) << 3 | (value & 3) << 1,
            )
        };
        if v_scroll != 0 {
            for (y, normal, flipped) in [(0, 3, 4), (2, 5, 2), (4, 7, 0x15), (5, 0x2a, 0)] {
                assert_eq!(pixel(y, 0), rgb(normal), "R9 scroll at raster {y}");
                assert_eq!(
                    pixel(y, 32),
                    rgb(flipped),
                    "R9 scroll with vertical flip at raster {y}"
                );
            }
            return;
        }
        for (y, tile1, tile2, tile3, flipped) in [
            (0, 0x15, 0x2a, 0x3f, 7),
            (3, 3, 4, 5, 4),
            (7, 7, 8, 9, 0x15),
        ] {
            assert_eq!(
                pixel(y, 0),
                rgb(tile1),
                "opaque priority tile wins on row {y}"
            );
            assert_eq!(
                pixel(128 + y, 0),
                rgb(tile2),
                "tile 2 row {y}, with R2.D0 clear"
            );
            assert_eq!(pixel(y, 48), rgb(tile3), "tile 3 row {y}");
            assert_eq!(
                pixel(y, 32),
                rgb(flipped),
                "vertically flipped tile 1 row {y}"
            );
            assert_eq!(
                pixel(y, 8),
                rgb(tile3),
                "front sprite row {y} wins in SAT order"
            );
        }
        assert_eq!(
            pixel(0, 16),
            rgb(0x3f),
            "transparent priority tile lets sprite through"
        );
        assert_eq!(
            pixel(0, 24),
            rgb(0),
            "sprite width stays eight with R1.D0 set"
        );
        assert_eq!(pixel(0, 104), rgb(0), "ninth sprite never draws");
        assert_eq!(
            pixel(8, 8),
            rgb(0),
            "sprite height stays eight with R1.D0 set"
        );
    }

    #[test]
    fn pbc_functional_mode4_renders_shared_tiles_and_sprites_single_source() {
        use crate::av::PixelCode;
        for (mode, r1, v_scroll) in [(4, 0x41, 0), (0, 0x41, 0), (4, 0x45, 0), (4, 0x41, 3)] {
            let mut rom = display_program(mode, v_scroll);
            rom.pop();
            register(&mut rom, 1, r1);
            rom.push(0x76);
            let mut md = power_on(Host::Md1, &rom, Board::LINEAR);
            let first = md.predict_field().unwrap();
            run(&mut md, &mut Play, first.end);
            let field = md.predict_field().unwrap();
            if r1 == 0x41 {
                assert_eq!(
                    md.video_accuracy_label(),
                    Some("Picture timing is approximate in this build (U-0002/U-0503)")
                );
            }
            let mut slot = md.slot();
            let mut video = Capture::default();
            let end = Time::md(field.end);
            assert_eq!(
                md.run_with_sinks(&mut Play, end, &mut slot, &mut video, &mut ()),
                RunOutcome::Reached(end)
            );
            let status = md.debug_z80_port(0xbf).unwrap();
            if r1 == 0x45 {
                // A PBC register write can select the existing Mode 5 picture.
                assert!(
                    video
                        .0
                        .iter()
                        .flat_map(|(_, row)| row)
                        .any(|p| p.0 & (1 << 18) == 0)
                );
                assert!(
                    video
                        .0
                        .iter()
                        .flat_map(|(_, row)| row)
                        .all(|p| p.0 & PixelCode::MD_MODE4 == 0)
                );
                assert!(md.machine.sys.island.main.held_in_reset());
            } else if mode == 0 {
                assert!(!video.0.is_empty());
                assert!(
                    video
                        .0
                        .iter()
                        .flat_map(|(_, row)| row)
                        .all(|p| p.0 == 1 << 18)
                );
                assert_eq!(status & 0x60, 0);
            } else {
                let active = usize::from(md.video_active_area().0.start / 30);
                assert_mode4_rows(&video, active, v_scroll);
                assert_eq!(
                    status & 0x60,
                    0x60,
                    "ninth-sprite overflow and collision latch"
                );
            }
        }
    }

    #[test]
    fn pbc_midline_positional_restore_replays_partial_fetches() {
        let rom = display_program(4, 0);
        let mut source = power_on(Host::Md1, &rom, Board::LINEAR);
        let mut restored = power_on(Host::Md1, &rom, Board::LINEAR);
        let cut = 2_688_120 + (26 + 9) * 30 + 1;
        run(&mut source, &mut Play, cut);
        let (mut scratch, mut cache) = source.hash_tools();
        let mut image = vec![0; source.positional_len()];
        source.encode(&mut image, &mut scratch).unwrap();
        restored.decode(&image, &mut scratch).unwrap();
        let end = Time::md(cut + 2 * 10_260);
        let capture = |md: &mut System<Md>| {
            let mut slot = md.slot();
            let mut video = Capture::default();
            assert_eq!(
                md.run_with_sinks(&mut Play, end, &mut slot, &mut video, &mut ()),
                RunOutcome::Reached(end)
            );
            video.0
        };
        let expected = capture(&mut source);
        assert!(expected[0].1.contains(&crate::av::PixelCode(
            crate::av::PixelCode::MD_MODE4 | 0x666
        )));
        assert_eq!(capture(&mut restored), expected);
        assert_eq!(
            source.state_hash(&mut scratch, &mut cache).unwrap(),
            restored.state_hash(&mut scratch, &mut cache).unwrap(),
        );
    }

    #[derive(Debug, PartialEq, Eq)]
    struct Replay {
        cycles: Vec<(u8, Event)>,
        slots: Vec<top_bus::observe::ObservationFact>,
        pixels: Vec<(u16, u64, crate::av::PixelCode)>,
        pcm: Vec<(u64, [i16; 2])>,
        hash: top_state::StateHash,
    }

    fn replay(md: &mut System<Md>, table: TableKind, cuts: &[u64]) -> Replay {
        use crate::av::{AudioSink, PcmBatch};

        #[derive(Default)]
        struct Samples(Vec<(u64, [i16; 2])>);
        impl AudioSink for Samples {
            fn push(&mut self, batch: PcmBatch<'_>) {
                self.0.extend(
                    batch
                        .frames
                        .iter()
                        .enumerate()
                        .map(|(i, sample)| (batch.first + i as u64, *sample)),
                );
            }
        }

        let mut exec = Inspect::trace(
            Trace {
                slots: Some(RefCell::default()),
                ..Trace::default()
            },
            table,
        );
        let starts_at_power_on = md.cut().edge == 0;
        let mut recovery = md.slot();
        let (mut video, mut audio) = (Capture::default(), Samples::default());
        for &cut in cuts {
            let end = Time::md(cut);
            assert_eq!(
                md.run_with_sinks(&mut exec, end, &mut recovery, &mut video, &mut audio),
                RunOutcome::Reached(end)
            );
        }
        if starts_at_power_on {
            check_zero_waits(&exec.obs);
        }
        let pixels = video
            .0
            .into_iter()
            .flat_map(|(span, codes)| {
                codes.into_iter().enumerate().map(move |(i, code)| {
                    (
                        span.raster,
                        span.start + i as u64 * u64::from(span.period),
                        code,
                    )
                })
            })
            .collect();
        let (mut scratch, mut cache) = md.hash_tools();
        Replay {
            cycles: exec.obs.cycles,
            slots: exec.obs.slots.unwrap().into_inner(),
            pixels,
            pcm: audio.0,
            hash: md.state_hash(&mut scratch, &mut cache).unwrap(),
        }
    }

    fn pause_display_program() -> Vec<u8> {
        // Draw non-zero tiles and nine sprites. The NMI routine performs a
        // read command and a timed backdrop update while the active line runs.
        let mut rom = vec![0; 0x100];
        rom[..3].copy_from_slice(&[0xc3, 0x00, 0x01]);
        let mut nmi = Vec::new();
        out(&mut nmi, 0xbf, 0x20);
        out(&mut nmi, 0xbf, 0);
        out(&mut nmi, 0xbf, 0x10);
        out(&mut nmi, 0xbf, 0xc0);
        out(&mut nmi, 0xbe, 0x2a);
        nmi.extend_from_slice(&[0xed, 0x45]); // RETN.
        rom[0x66..0x66 + nmi.len()].copy_from_slice(&nmi);
        rom.extend(display_program(0x14, 0));
        rom.push(0x76); // Halt again when the Pause handler returns.
        rom
    }

    fn pause_resume_cuts(expected: &Replay, start: u64, pause: u64, stop: u64) -> [u64; 8] {
        use top_bus::observe::{Detail, PbcTransfer};
        let command = expected
            .cycles
            .iter()
            .filter_map(|(_, event)| match *event {
                Event::Cycle {
                    kind: CycleKind::IoWrite,
                    addr,
                    effect,
                    ..
                } if effect > pause && addr & 0xff == 0xbf => Some(effect),
                _ => None,
            })
            .take(2)
            .collect::<Vec<_>>();
        let mut read_commit = None;
        let mut palette_commit = None;
        for fact in &expected.slots {
            if fact.at.edge <= pause {
                continue;
            }
            match fact.context.detail {
                Detail::PbcSlot {
                    transfer: Some(PbcTransfer::Read { address: 0x20, .. }),
                    ..
                } => {
                    read_commit = Some(fact.at.edge);
                }
                Detail::PbcSlot {
                    transfer:
                        Some(PbcTransfer::Cram {
                            address: 16,
                            value: 0x2a,
                        }),
                    dot,
                    ..
                } => {
                    assert!(
                        (1..256).contains(&dot),
                        "mid-line palette commit at dot {dot}, edge {}",
                        fact.at.edge
                    );
                    palette_commit = Some(fact.at.edge);
                }
                _ => {}
            }
        }
        let refill = read_commit.unwrap();
        assert!(command[1] < refill);
        let palette = palette_commit.unwrap();
        // Pattern fetch phases of sprites 0 and 4, then a partially evaluated
        // scan for the following row. Dot positions follow the cut-3b rotation.
        let sprite0 = start + (26 + 269) * 30 + 1;
        let sprite4 = start + (26 + 303) * 30 + 1;
        let scan = start + (26 + 331) * 30 + 1;
        [
            sprite0,
            sprite4,
            scan,
            command[1],
            refill,
            palette,
            palette + 1,
            stop,
        ]
    }

    #[test]
    fn pbc_file_resumes_ports_pause_and_live_fetches_across_tables() {
        use crate::av::PixelCode;

        let rom = pause_display_program();
        let boot = |id| {
            System::load_pbc(
                Host::Md1,
                false,
                false,
                super::PbcMedia::cartridge(rom.clone().into(), Board::LINEAR),
                MdOptions::default(),
                NonZeroU64::new(id).unwrap(),
            )
            .unwrap()
        };
        let field = 2_688_120;
        let pause = field + 1;
        let start = field - 10_260;
        let stop = field + 2 * 10_260;
        let seed = |table| {
            let mut md = boot(1);
            md.submit_input(
                Time::md(pause),
                top_io::PortId::One,
                top_io::Event::ConverterPause(true),
            )
            .unwrap();
            run(&mut md, &mut Inspect::trace(Trace::default(), table), start);
            md
        };
        let expected = replay(&mut seed(TableKind::Fast), TableKind::Fast, &[stop]);
        assert!(expected.pixels.iter().any(|&(line, _, code)| line == 0 && code == PixelCode(PixelCode::MD_MODE4 | 0x666)));
        assert!(expected.pcm.iter().any(|(_, sample)| *sample != [0; 2]));
        let cuts = pause_resume_cuts(&expected, start, pause, stop);
        assert!(cuts.is_sorted());
        for table in [TableKind::Fast, TableKind::Exact] {
            assert_eq!(replay(&mut seed(table), table, &[stop]), expected);
            assert_eq!(replay(&mut seed(table), table, &cuts), expected);
        }
        for cut in &cuts[..cuts.len() - 1] {
            let mut source = seed(TableKind::Fast);
            run(&mut source, &mut Play, *cut);
            if *cut >= pause {
                let Media::Pbc(media) = &source.machine.sys.chips.cart else {
                    unreachable!()
                };
                assert_eq!((media.pause.level, media.pause.edge_id), (1, 1));
                assert_eq!(
                    source.machine.sys.island.sound.state().sampled_inputs().1,
                    1
                );
            }
            let mut loaded = boot(2);
            let mut tools = source.file_tools(0).unwrap();
            let mut file = vec![0; tools.size_bound()];
            let used = source.save_file(&mut file, &mut tools).unwrap();
            assert_eq!(
                loaded
                    .load_file(&file[..used], &mut tools)
                    .unwrap()
                    .compatibility,
                top_state::file::Compatibility::Exact,
                "load at {cut}",
            );
            let (mut scratch, mut cache) = source.hash_tools();
            assert_eq!(
                source.state_hash(&mut scratch, &mut cache).unwrap(),
                loaded.state_hash(&mut scratch, &mut cache).unwrap(),
                "cut {cut}"
            );
            assert_eq!(
                replay(&mut loaded, TableKind::Exact, &[stop]),
                replay(&mut source, TableKind::Fast, &[stop]),
                "resume at {cut}",
            );
        }
    }

    #[test]
    fn pbc_file_rejects_bad_profile_and_block_contents_before_sram_changes() {
        let pcb = Board::sega(SegaWiring::Pages3, Some(SramSize::KiB8));
        let rom = [0x76];
        let boot = |host, pal, md_pad, video_hacks| {
            System::load_pbc(
                host,
                pal,
                md_pad,
                super::PbcMedia::cartridge(Box::new(rom), pcb),
                MdOptions {
                    video_hacks,
                    ..MdOptions::default()
                },
                NonZeroU64::MIN,
            )
            .unwrap()
        };
        let mut source = boot(Host::Md1, false, false, None);
        source.import_save(&[0x52; 8192]).unwrap();
        run(&mut source, &mut Play, 1_003);
        let mut tools = source.file_tools(0).unwrap();
        let mut file = vec![0; tools.size_bound()];
        let used = source.save_file(&mut file, &mut tools).unwrap();
        let native = System::power_on(
            crate::Board::EARLY_NTSC,
            Box::new(rom),
            Box::default(),
            NonZeroU64::MIN,
        )
        .unwrap();
        let card = System::load_pbc(
            Host::Md1,
            false,
            false,
            super::PbcMedia::card(Box::new(rom)),
            MdOptions::default(),
            NonZeroU64::MIN,
        )
        .unwrap();
        let patched = System::load_pbc(
            Host::Md1,
            false,
            false,
            super::PbcMedia::cartridge(Box::new(rom), pcb).with_patches(Box::new([[0x93; 32]])),
            MdOptions::default(),
            NonZeroU64::MIN,
        )
        .unwrap();
        assert_eq!(
            patched.pbc_battery_save().unwrap().key,
            source.pbc_battery_save().unwrap().key
        );
        assert_ne!(
            patched.configuration_fingerprint(),
            source.configuration_fingerprint()
        );
        let check_profile = |mut other: System<Md>| {
            let (mut scratch, mut cache) = other.hash_tools();
            let before = other.state_hash(&mut scratch, &mut cache).unwrap();
            let battery = other.export_save().map(<[u8]>::to_vec);
            // Reserve enough directory entries to parse foreign profiles
            // while using the target's scalar scratch and layout.
            let mut other_tools = other.file_tools(32).unwrap();
            let result = other.load_file(&file[..used], &mut other_tools);
            assert!(
                matches!(result, Err(top_state::file::Error::Identity(_))),
                "{result:?}"
            );
            assert_eq!(other.state_hash(&mut scratch, &mut cache).unwrap(), before);
            assert_eq!(other.export_save().map(<[u8]>::to_vec), battery);
        };
        check_profile(native);
        check_profile(card);
        check_profile(patched);
        check_profile(boot(Host::Md2, false, false, None));
        check_profile(boot(Host::Md1, true, false, None));
        check_profile(boot(Host::Md1, false, true, None));
        check_profile(boot(
            Host::Md1,
            false,
            false,
            Some(top_vdp::VideoHacks::DEFAULT),
        ));
        reject_invalid_pbc_blocks(&mut source, &mut tools, &mut file, used, boot);
    }

    fn reject_invalid_pbc_blocks(
        source: &mut System<Md>,
        tools: &mut super::super::MdFileTools,
        file: &mut [u8],
        used: usize,
        boot: impl Fn(Host, bool, bool, Option<top_vdp::VideoHacks>) -> System<Md>,
    ) {
        let mut other = boot(
            Host::Md1,
            false,
            false,
            Some(top_vdp::VideoHacks::PBC_DEFAULT),
        );
        other.load_file(&file[..used], tools).unwrap();
        assert_eq!(other.export_save().unwrap(), [0x52; 8192]);
        other.import_save(&[0x77; 8192]).unwrap();
        let (mut scratch, mut cache) = other.hash_tools();
        let before = other.state_hash(&mut scratch, &mut cache).unwrap();
        for id in [STATE, top_vdp::Ports::PBC_STATE] {
            // Recompute the File framing and checksums around a bad block version.
            let mut version = 0;
            source.machine.sys.blocks_mut(|block| {
                if block.id() == id {
                    version = block.bytes()[0];
                    assert!(block.set(0, version + 1));
                }
            });
            let used = source.save_file(file, tools).unwrap();
            assert!(matches!(
                other.load_file(&file[..used], tools),
                Err(top_state::file::Error::Payload(
                    _,
                    top_state::StateError::InvalidScalar
                ))
            ));
            assert_eq!(other.state_hash(&mut scratch, &mut cache).unwrap(), before);
            assert_eq!(other.export_save().unwrap(), [0x77; 8192]);
            source.machine.sys.blocks_mut(|block| {
                if block.id() == id {
                    assert!(block.set(0, version));
                }
            });
        }
    }

    #[test]
    fn pbc_slot_trace_pixels_pcm_and_hashes_match_across_tables_and_cuts() {
        use top_bus::observe::{Detail, PbcTransfer};

        let mut rom = Vec::new();
        register(&mut rom, 0, 4);
        register(&mut rom, 1, 0x40);
        out(&mut rom, 0x7f, 0x90);
        out(&mut rom, 0xbf, 0);
        out(&mut rom, 0xbf, 0xc0);
        for value in 1..=8 {
            out(&mut rom, 0xbe, value);
        }
        rom.push(0x76);

        let execute = |table, cuts: &[u64]| {
            let mut md = power_on(Host::Md1, &rom, Board::LINEAR);
            let result = replay(&mut md, table, cuts);
            let hack = top_vdp::VideoHacks::STRICT.with(top_bus::HackId::PbcMode4SlotPhase, true);
            assert_ne!(md.video_observations().hacks & hack.legacy_bits(), 0);
            assert_ne!(md.take_video_hack_firings().hacks & hack.legacy_bits(), 0);
            result
        };
        let end = 20_600;
        let expected = execute(TableKind::Fast, &[end]);
        let commits = expected
            .slots
            .iter()
            .filter_map(|fact| match fact.context.detail {
                Detail::PbcSlot {
                    transfer: Some(PbcTransfer::Cram { address, value }),
                    ..
                } => Some((fact.at.edge, address, value)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(commits.len(), 8);
        let first = commits[0].0;
        let mut cuts = vec![1, first - 1, first, first + 1, 10_260, end];
        cuts.sort_unstable();
        assert!(expected.pcm.iter().any(|(_, sample)| *sample != [0; 2]));
        assert_eq!(execute(TableKind::Fast, &cuts), expected);
        assert_eq!(execute(TableKind::Exact, &[end]), expected);
        assert_eq!(execute(TableKind::Exact, &cuts), expected);
    }

    #[test]
    fn pbc_strict_stops_on_the_first_mode4_dot_while_display_is_disabled() {
        let mut rom = Vec::new();
        register(&mut rom, 0, 4);
        rom.push(0x76);
        for table in [TableKind::Fast, TableKind::Exact] {
            let mut probe = power_on(Host::Md1, &rom, Board::LINEAR);
            let mut exec = Inspect::trace(Trace::default(), table);
            run(&mut probe, &mut exec, 3_000);
            let enable = exec
                .obs
                .cycles
                .iter()
                .find_map(|(_, event)| match *event {
                    Event::Cycle {
                        kind: CycleKind::IoWrite,
                        addr: 0x80bf,
                        effect,
                        ..
                    } => Some(effect),
                    _ => None,
                })
                .unwrap();
            let due = Time::md((enable / 30 + 1) * 30);
            let mut md = System::power_on_pbc(
                Host::Md1,
                false,
                false,
                Some((rom.clone().into_boxed_slice(), Board::LINEAR)),
                None,
                MdOptions {
                    strict_video: true,
                    ..MdOptions::default()
                },
                NonZeroU64::MIN,
            )
            .unwrap();
            let mut recovery = md.slot();
            let mut video = Capture::default();
            let RunOutcome::DeviceStopped { cut, errors, .. } = md.run_with_sinks(
                &mut Inspect::trace(Trace::default(), table),
                Time::md(3_000),
                &mut recovery,
                &mut video,
                &mut (),
            ) else {
                panic!("strict PBC passed the first Mode 4 dot");
            };
            let hack = top_vdp::VideoHacks::STRICT.with(top_bus::HackId::PbcMode4SlotPhase, true);
            assert_eq!(cut, due);
            assert!(matches!(
                errors.as_slice(),
                [(_, top_vdp::RenderError::DisabledHacks(missing))] if *missing == hack
            ));
            assert!(video.0.iter().all(|(span, codes)| {
                span.start + (codes.len() as u64 - 1) * u64::from(span.period) < cut.edge
            }));
            assert_eq!(md.video_observations().hacks & hack.legacy_bits(), 0);
        }
    }

    #[test]
    fn pbc_field_duration_and_cumulative_pcm_follow_the_host_region() {
        let rom = display_program(4, 0);
        for (pal, ticks, hz) in [
            (false, 2_688_120, 53_693_175),
            (true, 3_211_380, 53_203_424),
        ] {
            let mut md = System::power_on_pbc(
                Host::Md1,
                pal,
                false,
                Some((rom.clone().into_boxed_slice(), Board::LINEAR)),
                None,
                MdOptions::default(),
                NonZeroU64::MIN,
            )
            .unwrap();
            let mut slot = md.slot();
            let mut pcm = Pcm::default();
            let mut previous_end = 0;
            for index in 0..5 {
                let field = md.predict_field().unwrap();
                assert_eq!(field.start, previous_end);
                let end = Time::md(field.end);
                if index > 0 {
                    assert!(field.starts_at_field_edge());
                    assert_eq!(field.end - field.start, ticks);
                }
                assert_eq!(
                    md.run_with_sinks(&mut Play, end, &mut slot, &mut (), &mut pcm),
                    RunOutcome::Reached(end)
                );
                let info = md.field_info(index, field);
                assert!(info.complete);
                assert_eq!(info.aligned, index > 0);
                assert_eq!(pcm.count, (field.end * 48_000).div_ceil(hz * 3));
                previous_end = field.end;
            }
            assert!(pcm.audible);
        }
    }

    #[test]
    fn pbc_status_samples_the_coincident_vdp_edge_before_acknowledgement() {
        use crate::md::scheduler::Devices;
        const EDGE: u64 = (191 * 342 + 322) * 30;
        let mut rom = Vec::new();
        register(&mut rom, 0, 0x14);
        register(&mut rom, 1, 0x20);
        rom.push(0x76);
        let mut md = power_on(Host::Md1, &rom, Board::LINEAR);
        run(&mut md, &mut Play, EDGE);
        let chips = &mut md.machine.sys.chips;
        assert_eq!(chips.vdp.inspect_ports().pending & 6, 2);
        assert!(chips.vdp.pbc_irq());
        assert_eq!(chips.peek_pbc_port(Target::PbcVdpStatus), 0);
        // Supply a coincident strobe to the MD device stages directly. The
        // cold Z80 grid does not place an instruction's I/O edge at this dot.
        Devices::<3>::before_samples(chips, (), EDGE);
        assert_eq!(chips.peek_pbc_port(Target::PbcVdpStatus), 0x80);
        assert_eq!(chips.vdp.inspect_ports().pending & 6, 6);
        chips.vdp.pbc_acknowledge_status();
        assert_eq!(chips.peek_pbc_port(Target::PbcVdpStatus), 0);
        assert!(!chips.vdp.pbc_irq());
    }

    #[test]
    fn pbc_irq_stays_asserted_across_iack_and_status_peeks_single_source() {
        const FRAME_IRQ: u64 = (191 * 342 + 322) * 30;
        let mut rom = Vec::new();
        register(&mut rom, 0, 4);
        register(&mut rom, 1, 0x20);
        out(&mut rom, 0xbf, 0x12); // Leave a low command byte pending through IACK.
        rom.extend([0xed, 0x56, 0xfb, 0x76]); // IM 1 / EI / HALT
        rom.resize(0x38, 0);
        rom.extend([0xdb, 0xbf, 0x47, 0xdb, 0xbf, 0x4f]); // Read twice, storing B/C.
        out(&mut rom, 0xbf, 0x81);
        out(&mut rom, 0xbf, 0x80); // Must write R0=$81 if status reset the phase.
        rom.push(0x76);
        let mut md = power_on(Host::Md1, &rom, Board::LINEAR);
        let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
        run(&mut md, &mut exec, FRAME_IRQ);
        assert_eq!(md.debug_z80_port(0xbf), Some(0));
        run(&mut md, &mut exec, FRAME_IRQ + 1);
        assert_eq!(md.debug_z80_port(0xbf), Some(0x80));
        assert_eq!(*exec.obs.int_edges.borrow(), [(FRAME_IRQ, 0, 1)]);

        // Nest cuts on both sides of IACK and the first status strobe.
        run(&mut md, &mut exec, FRAME_IRQ + 5_000);
        let find = |want| {
            exec.obs
                .cycles
                .iter()
                .find_map(|(_, event)| match *event {
                    Event::Cycle { kind, effect, .. } if kind == want => Some(effect),
                    _ => None,
                })
                .unwrap()
        };
        let iack = find(CycleKind::Iack);
        let status = find(CycleKind::IoRead);
        assert!(FRAME_IRQ < iack && iack < status);
        assert_eq!(
            *exec.obs.int_edges.borrow(),
            [(FRAME_IRQ, 0, 1), (status, 1, 0)]
        );
        assert_eq!(md.sound_registers().bc, 0x8000);
        assert_eq!(md.machine.sys.chips.vdp.inspect_ports().registers[0], 0x81);
        check_zero_waits(&exec.obs);

        let mut split = power_on(Host::Md1, &rom, Board::LINEAR);
        run(&mut split, &mut Play, iack + 1);
        let (mut scratch, mut cache) = split.hash_tools();
        let before = split.state_hash(&mut scratch, &mut cache).unwrap();
        for port in [0xbf, 0x81, 0x57bf, 0xffbf] {
            assert_eq!(split.debug_z80_port(port), Some(0x80));
            assert_eq!(split.machine.sys.chips.timing.z80_int(), 1);
            assert_eq!(split.machine.sys.chips.vdp.inspect_ports().pending & 6, 6);
            assert_eq!(split.state_hash(&mut scratch, &mut cache).unwrap(), before);
        }
        run(&mut split, &mut Play, status);
        assert_eq!(split.debug_z80_port(0xbf), Some(0x80));
        run(&mut split, &mut Play, status + 1);
        assert_eq!(split.debug_z80_port(0xbf), Some(0));
        assert_eq!(split.machine.sys.chips.vdp.inspect_ports().pending & 6, 0);
        assert_eq!(split.machine.sys.chips.timing.z80_int(), 0);
        run(&mut split, &mut Play, FRAME_IRQ + 5_000);
        assert_eq!(
            split.state_hash(&mut scratch, &mut cache).unwrap(),
            md.state_hash(&mut scratch, &mut cache).unwrap(),
        );
    }

    #[test]
    fn pbc_pause_edges_rearm_across_fields_and_accept_host_before_boundary() {
        const FIELD: u64 = 2_688_120;
        let mut rom = vec![0; 0x6b];
        rom[..3].copy_from_slice(&[0x76, 0x18, 0xfd]); // HALT / JR to HALT
        rom[0x66..].copy_from_slice(&[0x21, 0x00, 0xc1, 0x34, 0xed]);
        rom.push(0x45); // LD HL,$C100 / INC (HL) / RETN
        let exercise = |kind| {
            let pause = |md: &mut System<Md>, at, pressed| {
                md.submit_input(
                    Time::md(at),
                    top_io::PortId::One,
                    top_io::Event::ConverterPause(pressed),
                )
                .unwrap();
            };
            let mut md = power_on(Host::Md1, &rom, Board::LINEAR);
            // A 4T M1 samples interrupt inputs on its last T-state at t=135.
            pause(&mut md, 135, true);
            let mut exec = Inspect::trace(Trace::default(), kind);
            run(&mut md, &mut exec, 3_000);
            assert!(exec.obs.cycles.iter().any(|(_, event)| matches!(
                event,
                Event::Cycle {
                    kind: CycleKind::Fetch,
                    addr: 0x66,
                    ..
                }
            )));
            assert_eq!(exec.obs.irq_samples, [135]);
            assert_eq!(byte(&md, 0xc100), 1);
            pause(&mut md, FIELD, true);
            run(&mut md, &mut exec, 2 * FIELD);
            assert_eq!(byte(&md, 0xc100), 1);
            pause(&mut md, 2 * FIELD, false);
            run(&mut md, &mut exec, 3 * FIELD);
            assert_eq!(byte(&md, 0xc100), 1);
            pause(&mut md, 3 * FIELD, true);
            run(&mut md, &mut exec, 4 * FIELD);
            assert_eq!(byte(&md, 0xc100), 2);
            let (mut scratch, mut cache) = md.hash_tools();
            let hash = md.state_hash(&mut scratch, &mut cache).unwrap();
            (exec.obs.irq_samples, hash)
        };
        assert_eq!(exercise(TableKind::Fast), exercise(TableKind::Exact));
    }

    fn positional_block_start(md: &System<Md>, id: top_state::MemId) -> usize {
        let mut suffix = 0;
        let mut found = false;
        md.machine.sys.blocks(|block| {
            found |= block.id() == id;
            if found {
                suffix += block.len();
            }
        });
        assert!(found, "fixture block missing");
        md.positional_len() - suffix
    }

    #[test]
    fn pbc_state_rejects_inconsistent_pause_and_sampled_nmi() {
        let rom = [0x76];
        let mut md = power_on(Host::Md1, &rom, Board::LINEAR);
        md.submit_input(
            Time::md(135),
            top_io::PortId::One,
            top_io::Event::ConverterPause(true),
        )
        .unwrap();
        run(&mut md, &mut Play, 1_000);
        let (mut scratch, mut cache) = md.hash_tools();
        let hash = md.state_hash(&mut scratch, &mut cache).unwrap();
        let mut image = vec![0; md.positional_len()];
        md.encode(&mut image, &mut scratch).unwrap();
        let mut restored = power_on(Host::Md1, &rom, Board::LINEAR);
        restored.decode(&image, &mut scratch).unwrap();
        assert_eq!(restored.state_hash(&mut scratch, &mut cache).unwrap(), hash);
        let ([_, _, sampled], _) = md.machine.sys.island.sound.state().sampled_inputs();
        assert_eq!((sampled.level, sampled.edge_id), (1, 1));
        let pause = positional_block_start(&md, STATE) + super::PAUSE;
        for bad in [
            top_bus::Received {
                level: 1,
                since: 1_001,
                edge_id: 1,
            },
            top_bus::Received::default(),
            top_bus::Received {
                level: 0,
                ..sampled
            },
        ] {
            let mut forged = image.clone();
            bad.put(&mut super::Writer(&mut forged[pause..]));
            assert_eq!(
                restored.decode(&forged, &mut scratch),
                Err(top_state::StateError::InvalidScalar)
            );
            assert_eq!(restored.state_hash(&mut scratch, &mut cache).unwrap(), hash);
        }

        // A release can reach the latch before the CPU samples it.
        let release = top_bus::Received {
            level: 0,
            since: 1_000,
            ..sampled
        };
        release.put(&mut super::Writer(&mut image[pause..]));
        restored.decode(&image, &mut scratch).unwrap();
    }

    #[test]
    fn pbc_state_validates_queued_bytes_with_an_already_granted_strobe() {
        let mut rom = Vec::new();
        out(&mut rom, 0xbe, 0x52);
        rom.push(0x76);
        let mut md = power_on(Host::Md1, &rom, Board::LINEAR);
        let mut exec = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut md, &mut exec, 2_000);
        let strobe = exec
            .obs
            .cycles
            .iter()
            .find_map(|(_, event)| match *event {
                Event::Cycle {
                    kind: CycleKind::IoWrite,
                    effect,
                    ..
                } => Some(effect),
                _ => None,
            })
            .unwrap();
        let mut before = power_on(Host::Md1, &rom, Board::LINEAR);
        run(&mut before, &mut Play, strobe);
        let (mut scratch, mut cache) = before.hash_tools();
        let mut image = vec![0; before.positional_len()];
        before.encode(&mut image, &mut scratch).unwrap();
        md.decode(&image, &mut scratch).unwrap();
        let hash = md.state_hash(&mut scratch, &mut cache).unwrap();
        let vdpb = positional_block_start(
            &md,
            top_state::MemId {
                path: *b"VDPB",
                key: 1,
            },
        );
        image[vdpb + 10..vdpb + 16].copy_from_slice(&[1, 0, 4, 0, 0, 0xff]);
        assert_eq!(
            md.decode(&image, &mut scratch),
            Err(top_state::StateError::InvalidScalar)
        );
        assert_eq!(md.state_hash(&mut scratch, &mut cache).unwrap(), hash);
        image[vdpb + 1] = 1;
        image[vdpb + 12] = 2; // The older VRAM write can coexist with the granted write.
        md.decode(&image, &mut scratch).unwrap();
        run(&mut md, &mut Play, strobe + 180);
        assert_eq!(md.machine.sys.chips.vdp.mode4_fetch(0).0, 0xff52);
    }

    #[test]
    fn pbc_warm_reset_retains_media_chip_and_pause_state_on_both_tables() {
        let pcb = Board::sega(SegaWiring::Pages3, None);
        let mut rom = vec![0; 4 * PAGE_SIZE];
        rom[..4].copy_from_slice(&[0x00, 0x00, 0x00, 0x00]);
        let mut program = vec![0x3e, 3, 0x32, 0xff, 0xff]; // Select page 3.
        program.extend([0x3e, 0x63, 0x32, 0x40, 0xc0]); // WRAM seed.
        register(&mut program, 7, 0x1d);
        out(&mut program, 0x7f, 0x92);
        out(&mut program, 0x3f, 0x0d); // Drive TH A low.
        out(&mut program, 0x3e, 0xff); // Disable WRAM, ignoring all other bits.
        out(&mut program, 0xbf, 0x63); // Pending low command byte.
        program.push(0x76);
        rom[4..4 + program.len()].copy_from_slice(&program);
        rom[3 * PAGE_SIZE] = 0x6b;
        for kind in [TableKind::Fast, TableKind::Exact] {
            let mut md = power_on(Host::Md1, &rom, pcb);
            let mut exec = Inspect::trace(Trace::default(), kind);
            md.submit_reset(Time::md(20_000), true).unwrap();
            md.submit_reset(Time::md(30_000), false).unwrap();
            md.submit_input(
                Time::md(22_000),
                top_io::PortId::One,
                top_io::Event::ConverterPause(true),
            )
            .unwrap();
            run(&mut md, &mut exec, 19_000);
            let check = |md: &System<Md>| {
                assert_eq!(byte(md, 0x8000), 0x6b);
                assert_eq!(byte(md, 0xc040), 0xff);
                assert_eq!(md.sound_ram()[0x40], 0x63);
                assert_eq!(md.machine.sys.chips.vdp.inspect_ports().registers[7], 0x1d);
                assert_eq!(md.machine.sys.chips.psg.view().atten[0], 2);
                assert_eq!(md.debug_z80_port(0xdd), Some(0x9f));
            };
            check(&md);
            run(&mut md, &mut exec, 27_000);
            assert!(md.machine.sys.island.sound.held_in_reset());
            check(&md);
            run(&mut md, &mut exec, 30_550);
            assert!(!md.machine.sys.island.sound.held_in_reset());
            check(&md);
            let Media::Pbc(media) = &md.machine.sys.chips.cart else {
                unreachable!()
            };
            assert_eq!((media.pause.level, media.pause.edge_id), (1, 1));
            let mut fresh = power_on(Host::Md1, &rom, pcb);
            assert_eq!(byte(&fresh, 0x8000), 0);
            assert_eq!(byte(&fresh, 0xc040), 0);
            assert_eq!(fresh.debug_z80_port(0xdd), Some(0xdf));
            assert_eq!(fresh.machine.sys.chips.vdp.inspect_ports().registers[7], 0);
            assert_ne!(fresh.machine.sys.chips.psg.view().atten[0], 2);
            assert_eq!(
                fresh.submit_input(
                    Time::md(0),
                    top_io::PortId::Two,
                    top_io::Event::ConverterPause(true)
                ),
                Err(crate::SubmitError::Invalid)
            );
        }
    }

    #[test]
    fn pbc_card_is_linear_read_only_and_dual_media_is_refused() {
        let rom: Vec<u8> = (0..=0xc000)
            .map(|address| u8::try_from(address / PAGE_SIZE).unwrap())
            .collect();
        let cartridge = (rom.as_slice().into(), Board::LINEAR);
        let card = Some(rom.clone().into_boxed_slice());
        assert!(matches!(
            System::power_on_pbc(
                Host::Md1,
                false,
                false,
                Some(cartridge),
                card.clone(),
                MdOptions::default(),
                NonZeroU64::MIN
            ),
            Err(LoadError::MediaCount)
        ));
        let md = System::power_on_pbc(
            Host::Md1,
            false,
            true,
            None,
            card,
            MdOptions::default(),
            NonZeroU64::MIN,
        )
        .unwrap();
        assert_eq!(md.accessory(top_io::PortId::One), top_io::Accessory::Pad3);
        assert_eq!([0, 0x4000, 0x8000].map(|addr| byte(&md, addr)), [0, 1, 2]);
        let Media::Pbc(media) = &md.machine.sys.chips.cart else {
            unreachable!()
        };
        assert!(media.cart.sram().is_none());
    }

    #[test]
    fn pbc_positional_uses_versioned_separate_state_and_refuses_native_state() {
        let pcb = Board::sega(SegaWiring::Pages3, Some(SramSize::KiB8));
        let mut rom = vec![0; 4 * PAGE_SIZE];
        rom[3 * PAGE_SIZE] = 0x93;
        rom[..10].copy_from_slice(&[0x3e, 3, 0x32, 0xff, 0xff, 0x3e, 0x10, 0xd3, 0x3e, 0x76]);
        let mut source = power_on(Host::Md1, &rom, pcb);
        let mut restored = power_on(Host::Md1, &rom, pcb);
        run(&mut source, &mut Play, 1);
        let board = &source.machine.sys.island.board.state;
        assert_eq!(board.route(usize::from(SOUND)).target, Target::PbcMedia);
        assert!(board.validate_profile(false).is_err());
        run(&mut source, &mut Play, 1801);
        assert_eq!(byte(&source, 0x8000), 0x93);
        assert_eq!(byte(&source, 0xc000), 0xff);
        let (mut scratch, mut cache) = source.hash_tools();
        let expected = source.state_hash(&mut scratch, &mut cache).unwrap();
        let mut state = vec![0; source.positional_len()];
        source.encode(&mut state, &mut scratch).unwrap();
        restored.decode(&state, &mut scratch).unwrap();
        assert_eq!(
            restored.state_hash(&mut scratch, &mut cache).unwrap(),
            expected
        );
        assert_eq!(byte(&restored, 0x8000), 0x93);
        let mut tools = source.file_tools(0).unwrap();
        let mut file = vec![0; tools.size_bound()];
        let used = source.save_file(&mut file, &mut tools).unwrap();
        restored.load_file(&file[..used], &mut tools).unwrap();
        assert_eq!(
            restored.state_hash(&mut scratch, &mut cache).unwrap(),
            expected
        );

        let version = positional_block_start(&restored, STATE);
        state[version] += 1;
        assert!(restored.decode(&state, &mut scratch).is_err());
        assert_eq!(
            restored.state_hash(&mut scratch, &mut cache).unwrap(),
            expected
        );

        state[version] -= 1;
        state[version + super::MEMORY_CONTROL] |= 0x80;
        assert!(restored.decode(&state, &mut scratch).is_err());
        assert_eq!(
            restored.state_hash(&mut scratch, &mut cache).unwrap(),
            expected
        );
        state[version + super::MEMORY_CONTROL] &= super::WRAM_DISABLE;
        assert_eq!(
            restored.export_save().unwrap(),
            source.export_save().unwrap()
        );
        assert_eq!(
            restored.import_save(&[]),
            Err(top_cart::CartError::SaveLength)
        );
        assert!(matches!(
            restored.cartridge_board(),
            Err(top_cart::CartError::NoNativeInterface)
        ));
        let mut native = System::power_on(
            crate::Board::EARLY_NTSC,
            rom.into_boxed_slice(),
            Box::default(),
            NonZeroU64::MIN,
        )
        .unwrap();
        let (mut native_scratch, _) = native.hash_tools();
        let mut native_state = vec![0; native.positional_len()];
        native
            .encode(&mut native_state, &mut native_scratch)
            .unwrap();
        assert_eq!(
            restored.decode(&native_state, &mut scratch),
            Err(top_state::StateError::Identity)
        );
        assert!(native.decode(&state, &mut native_scratch).is_err());
        assert_eq!(
            restored.state_hash(&mut scratch, &mut cache).unwrap(),
            expected
        );
    }

    #[test]
    fn pbc_native_vector_boot_control() {
        let mut rom = vec![0; 0x200];
        rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 1, 0]);
        rom[0x100..0x104].copy_from_slice(&[0x70, 0x2a, 0x60, 0xfe]);
        let mut md = System::power_on(
            crate::Board::EARLY_NTSC,
            rom.into_boxed_slice(),
            Box::default(),
            NonZeroU64::MIN,
        )
        .unwrap();
        assert!(!md.is_pbc());
        assert_eq!(
            md.memory(crate::MdMemoryRegion::WorkRam).unwrap().len(),
            65536
        );
        run(&mut md, &mut Play, 4_000);
        assert_eq!(md.main_registers().d[0], 0x2a);
        assert_eq!(md.main_registers().ssp, 0xff_fff0);
        let mut exec = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut md, &mut exec, 2_400_000);
        assert_eq!(
            *exec.obs.int_edges.borrow(),
            [((224 * 342 + 1) * 30, 0, 1), ((224 * 342 + 266) * 30, 1, 0)]
        );
    }
}
