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

use crate::{
    board::Board,
    decode::{Route, Target},
};

// ADR-0015 Q-2 / U-0501. A different reset scope selects a new epoch.
pub const WARM_RESET_Z80_ONLY: bool = true;
// Keep the content/reset-profile fingerprint stable for File migration.
// Positional images still bind the current behaviour epoch and descriptor.
pub const PROFILE_EPOCH: u32 = if WARM_RESET_Z80_ONLY { 5 } else { 6 };
// The second prior epoch precedes the die-model Mode 4 slot phase and blank
// refreshes. The third precedes the V increment, line event and frame flag at
// d=318; the VDP converts its images by their block version. The layouts match.
pub const PRIOR_EPOCHS: [u32; 3] = if WARM_RESET_Z80_ONLY {
    [7, 9, 11]
} else {
    [8, 10, 12]
};
pub const BEHAVIOUR_EPOCH: u32 = if WARM_RESET_Z80_ONLY { 13 } else { 14 };
pub const PBC_VIDEO_ACCURACY: &str = "Picture timing is approximate in this build (U-0002/U-0503)";

pub const STATE: MemId = MemId {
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
pub const WRAM_DISABLE: u8 = 0x10;
pub const MEMORY_CONTROL: usize = 2;
const MAPPER: usize = 3;
pub const PAUSE: usize = MAPPER + Latches::WIRE_LEN;
const STATE_LEN: usize = PAUSE + Received::WIRE_LEN;

/// Describe the converter state for the layout fingerprint.
pub fn describe<W: top_state::Put>(w: &mut W) {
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

/// Host-side converter state and the medium in its slot.
pub struct Pbc {
    pub cart: sms::Cartridge,
    pub state: MemBlock,
    /// The pad in both sockets at power-on. A later swap is an attachment
    /// event and lives in the I/O chip's state, never here.
    pub pad: top_io::Accessory,
    pub pause: Received,
}

impl Pbc {
    fn wram_enabled(&self) -> bool {
        self.state.bytes()[MEMORY_CONTROL] & WRAM_DISABLE == 0
    }

    /// # Panics
    /// Refuses a route outside the 16-bit converter map.
    #[must_use]
    #[inline]
    pub fn read(&self, route: Route, wram: &MemBlock) -> u8 {
        let address = u16::try_from(route.address).expect("16-bit PBC route");
        match route.target {
            Target::PbcUpper if self.wram_enabled() => wram.bytes()[usize::from(address & 0x1fff)],
            Target::PbcMedia | Target::PbcUpper => self.cart.read(address),
            _ => 0xff,
        }
    }

    /// # Panics
    /// Refuses a route outside the 16-bit converter map.
    #[inline]
    pub fn write(&mut self, route: Route, wram: &mut MemBlock, value: u8) {
        let address = u16::try_from(route.address).expect("16-bit PBC route");
        match route.target {
            Target::PbcMedia | Target::PbcUpper => {
                let before = self.cart.latches();
                if route.target == Target::PbcUpper && self.wram_enabled() {
                    assert!(wram.set(usize::from(address) & (wram.len() - 1), value));
                }
                self.cart.store(address, value);
                self.cart.strobe(address, value);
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

    /// Drive the converter's Pause switch.
    ///
    /// # Panics
    /// Requires the state block built by [`PbcMedia::mount`].
    pub fn set_pause(&mut self, at: u64, pressed: bool) {
        top_sms::io::set_pause_level(&mut self.pause, at, pressed);
        let mut wire = [0; Received::WIRE_LEN];
        self.pause.put(&mut Writer(&mut wire));
        assert!(self.state.write(PAUSE, &wire));
    }

    /// Reload the latches from the state block.
    ///
    /// # Panics
    /// Requires a block accepted by [`validate_state`].
    pub fn restore(&mut self) {
        self.pause = pause_latch(self.state.bytes()).expect("validated PBC Pause");
        self.cart
            .load_latches(mapper_latches(self.state.bytes()).expect("validated PBC block"));
    }
}

/// Whether the unused native cartridge latches still hold their power-on state.
#[must_use]
pub fn valid_native_cart_placeholder(cart: &top_cart::CartScalars) -> bool {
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

/// Check a converter state block against its board and the Z80's sampled Pause.
///
/// # Errors
/// Refuses a block that this converter cannot have produced.
pub fn validate_state(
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

/// Writes wire fields into a caller's block image.
pub struct Writer<'a>(pub &'a mut [u8]);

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
    /// The console board this host uses in the given video region.
    #[must_use]
    pub const fn board(self, pal: bool) -> Board {
        let md2 = matches!(self, Self::Md2);
        Board {
            pal,
            version: md2 as u8,
            tmss: md2,
            ..Board::EARLY_NTSC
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

    /// Build the converter with this medium in its slot.
    ///
    /// # Errors
    /// Refuses a payload that does not fit the slot's board.
    ///
    /// # Panics
    /// The state block always holds its own power-on image.
    pub fn mount(self, pad: top_io::Accessory) -> Result<Mounted, PbcLoadError> {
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

/// A mounted converter with the identity inputs of its medium.
pub struct Mounted {
    pub media: Pbc,
    pub board: sms::Board,
    pub is_card: bool,
    pub patches: Box<[[u8; 32]]>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::Bus;

    fn route(target: Target, address: u32) -> Route {
        Route {
            target,
            address,
            buses: Bus::Sound.bit(),
        }
    }

    #[test]
    fn upper_writes_reach_enabled_ram_and_the_mapper() {
        let media = PbcMedia::cartridge(
            alloc::vec![0; 0x10000].into(),
            sms::Board::sega(sms::SegaWiring::Pages3, None),
        );
        let mut pbc = media.mount(top_io::Accessory::SmsPad).ok().unwrap().media;
        let id = MemId {
            path: [0; 4],
            key: 1,
        };
        let mut wram = MemBlock::new(id, MemClass::Volatile, 0x2000);
        pbc.write(route(Target::PbcUpper, 0xffff), &mut wram, 3);
        assert_eq!(pbc.read(route(Target::PbcUpper, 0xdfff), &wram), 3);
        let selected = pbc.cart.latches();
        pbc.write(route(Target::PbcMemoryControl, 0x3e), &mut wram, 0x10);
        pbc.write(route(Target::PbcUpper, 0xffff), &mut wram, 1);
        assert_eq!(wram.bytes()[0x1fff], 3);
        assert_ne!(pbc.cart.latches(), selected);
        assert_eq!(pbc.read(route(Target::PbcUpper, 0xc000), &wram), 0xff);
    }

    #[test]
    fn pause_counts_presses_and_survives_a_restore() {
        let media = PbcMedia::card(alloc::vec![0; 0x4000].into());
        let mut pbc = media.mount(top_io::Accessory::SmsPad).ok().unwrap().media;
        pbc.set_pause(5, true);
        pbc.set_pause(6, true);
        pbc.set_pause(9, false);
        let latch = (pbc.pause.level, pbc.pause.since, pbc.pause.edge_id);
        assert_eq!(latch, (0, 9, 1));
        pbc.pause = Received::default();
        pbc.restore();
        assert_eq!((pbc.pause.level, pbc.pause.since, pbc.pause.edge_id), latch);
    }
}
