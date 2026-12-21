// SPDX-License-Identifier: MPL-2.0
//! Bandai Pocket Sonar — DMG-P-AHWJ, cartridge PCB 020310E4-00-1.
//!
//! ## Used in
//!
//! Gyogun Tanchiki: Pocket Sonar (Japan, 1998). The cart contains the
//! handheld-side board and a separate battery-powered sonar board connected
//! to a cabled transducer. The catalogue identifies an MBC1B, a 74HC373 and
//! sonar board HD0B220002. "MBC1S" names the complete MBC1-derived wiring
//! in Baxter's research. DMG and MGB are the reported working hosts
//! (hw-measured board and field observations, \[1], and catalogue, \[2]\[3]).
//!
//! ## Overview
//!
//! The Game Boy controls the ping over the cartridge bus and polls for
//! echo data. The game interprets echo bytes and draws the depth trace and
//! fish indicators. The host bus sets the write/read timing. The
//! transducer frequency, receive conversion and sample clock are
//! unverified. The sonar board has a separate power switch and four AAA
//! cells. The cartridge has 512 KiB of ROM, zero SRAM and no battery-backed
//! storage (\[1]\[2]\[3], U-2022 and U-2023).
//!
//! ## Register / port map
//!
//! ```text
//! Address        Access  Function
//! 0000..3FFF     R       Fixed 16 KiB ROM bank 0
//! 4000..7FFF     R       Selected 16 KiB ROM bank 1..31
//! 0000..1FFF     W       No SRAM; possible latch, no known software use
//! 2000..3FFF     W       ROM bank in bits 4..0, zero selects bank 1
//! 4000..5FFF     W       Ping output in bit 0; 01 then 00 while enabled
//! 6000..7FFF     W       Sonar mode in bit 0; software enables with 01
//! A000           R       Echo sample; game mostly interprets bits 2..0
//! A001..BFFF     R       Tentative mirrors of A000 in the GBE+ profile
//! A000..BFFF     W       No documented write target
//! ```
//!
//! The documented address comes from software tracing and controlled
//! readback experiments. Range aliases, mode clear and absent-write
//! behaviour are compatibility choices pending bus measurements
//! (single-source, \[1]\[4], U-2021).
//!
//! ## Behaviour and quirks
//!
//! 1. **Board identification.** The header advertises ordinary MBC1.
//!    `$01` at `$0147` is the standard plain-MBC1 type consistent with the
//!    catalogue geometry. Neither that type nor a title match uniquely
//!    identifies the sonar wiring. In Stage 2, classify the full-image
//!    identity `788cdf148431b82b5308c68b3e45b133a7074196` and 524,288 bytes
//!    in `top-cart/src/gb/` as Pocket Sonar with DMG preference and zero
//!    save RAM. The current fact row classifies it as ordinary MBC1.
//!    Keep the resolver's explicit board override ahead of the SHA-1 fact
//!    table, then GBX, then header fallback. Enable synthetic media through
//!    an explicit board override. The scanner can keep the Game Boy
//!    catalogue platform identity. MAME supplies board and media facts
//!    and assigns the generic MBC1 slot (single-source geometry and
//!    inferred `TopEmu` routing, \[1]\[2]\[3]\[5]\[6]).
//!
//! 2. **ROM banking and RAM aperture.** Use a fixed bank 0 and a five-bit
//!    switchable bank, with bank 1 selected at reset and also selected by
//!    a write whose low five bits are zero. Upper bits of writes to the
//!    bank register alias the same 32 selections. Sonar mode and ping
//!    writes leave both ROM windows on the same banks. There is no SRAM to
//!    enable, bank, mirror or persist. Dan Docs records no use of
//!    `$0000..$1FFF` by the game. GBE+ updates an enable latch there but its
//!    sonar data reads ignore that latch. Treat those writes as having no
//!    observable effect. Ignore writes in the sample aperture. GBE+ maps
//!    its whole aperture to the same data stream, which is the fallback
//!    for real bus reads until aliasing is measured. A debugger snapshot
//!    or peek must leave the sample cursor intact (single-source and
//!    inferred scoping to this 32-bank board, \[2]\[3]\[4], U-2021).
//!
//! 3. **Pulse and sample ordering.** A write of `$01` in
//!    `$6000..$7FFF` enables sonar mode. The game writes `$01` then
//!    `$00` in `$4000..$5FFF` for one ping. Follow the GBE+ fallback for
//!    the unobserved values. Mode and output retain bit 0, and a write
//!    of the full byte `$00` after a high output starts a new sample
//!    sequence if mode is enabled. Repeated `$00` writes with the output
//!    already low do nothing. Clearing mode prevents new pings. In this
//!    profile a real read from the sample aperture still returns and
//!    advances the active sample sequence, even with mode cleared. The
//!    next accepted ping replaces that sequence. Use an eight-bit
//!    readback latch. No input and no previous samples yield the reset
//!    latch value `$00`. Once a sequence is exhausted, hold its last
//!    byte. This is a read-paced model, with the first sample available
//!    on the first read after a ping. Exact physical echo latency, sample
//!    readiness, upper-bit drive and ADC resolution remain unresolved.
//!    The traced path uses polling. No separate IRQ, status, gain,
//!    sensitivity or range register is established
//!    (single-source GBE+ and inferred host mapping, \[1]\[3]\[4], U-2021
//!    and U-2022).
//!
//! 4. **Software controls and echo interpretation.** Range and zoom affect
//!    the game's bus-read cadence. Baxter reports approximate mean read
//!    counts per vertical 96-pixel strip. Reads for a single strip can span
//!    several LCD refreshes. The counts give synthetic tests a representative
//!    polling workload. No sample frequency or minimum
//!    hardware turnaround follows from them (single-source, \[1]\[3]).
//!
//!    ```text
//!    Range setting (m)         2    5   10     15   20   30
//!    Mean reads, zoom off    188  196  198  199.4  199  200
//!    Mean reads, zoom on     176  192  196    198  198  199
//!    ```
//!
//!    Controlled samples show the guest treating a `$00` sample as a
//!    bottom marker. Before it, low-three-bit values 4–7 render as open
//!    water, 1 as a strong isolated return and 2–3 as intermediate
//!    returns. After it, low values 0–3 shade the near bottom and values
//!    4–7 shade the material farther below. Fish indicators and auto
//!    ranging are guest software. The manual is reported to rate the
//!    unit for 20 m. The 30 m menu option does not establish accuracy at
//!    that depth (single-source, \[1]\[3], U-2022).
//!
//! 5. **Recorded host input.** Use a timestamped water-column profile:
//!    one target cartridge/seat and zero to 256 owned sample bytes in
//!    port-read order, including high bits verbatim. Each nonempty
//!    payload replaces the current profile for subsequent pings until
//!    another event arrives. An empty payload clears it. An accepted
//!    ping takes a snapshot of the current profile and starts at sample
//!    zero. Mid-ping input leaves that in-flight snapshot intact. An empty
//!    snapshot leaves the sample latch at its previous value. A synthetic
//!    open-water profile can use one `$07` byte and hold it. An isolated
//!    `$01` and a later `$00` within a sequence of `$07` bytes exercise
//!    distinct returns and bottom shading. The bytes are the input
//!    contract. Host tools may derive them from a fixture, water depth,
//!    or a captured echo outside the core. There is no metres-to-ticks or
//!    waveform-to-ADC conversion in this model.
//!
//!    Use the GB time domain and order same-tick updates by acceptance,
//!    before that tick's cartridge strobe, so the last update due at the
//!    ping is the one latched. Preserve the resolved tick, target, length
//!    and bytes in movies, with a stable event tag. Reject invalid
//!    destination, length, time or full queue without partial admission.
//!    Apply the same contract to a standalone GB and each eligible paired
//!    seat. The core needs no host I/O, ambient data, random samples or
//!    wall-clock calls. GBE+'s image loader is evidence for playback
//!    from synthetic samples (`TopEmu` contract, inferred, \[4]\[7]).
//!
//! 6. **Reset, unsupported hosts and future state.** Start in bank 1,
//!    mode disabled, output low, no active sample sequence, cursor zero
//!    and sample latch `$00`. A cold start has no host profile. Console
//!    reset clears the mapper and in-flight echo state, preserving the
//!    current environmental profile and future accepted events. The
//!    default resolution prefers DMG. Real-hardware reports describe a
//!    black sonar display with sonar power on and a white one with
//!    power off on tested CGB and AGB units. The cause and exact bytes
//!    were not captured, so the initial profile does not invent a
//!    console-specific data register rule. If a distinct power-switch input
//!    is later supported, its timing and state need a separate contract
//!    (single-source field observation and inferred reset policy,
//!    \[1]\[3]\[4]\[7], U-2023).
//!
//!    Future append-only cart state must store board identity, ROM bank,
//!    sonar mode, ping-line latch, current and active sample payloads and
//!    lengths, active cursor, last returned byte and queued host profile
//!    changes with their timestamps and acceptance order. The read-paced
//!    profile needs no sample deadline. An eventual time-paced profile
//!    must also retain ping phase/origin and pending conversion deadlines.
//!    Keep the sonar state volatile. A state load between reads must resume
//!    with the same next sample and apply later host events exactly once
//!    (`TopEmu` contract, inferred, \[4]\[7]).
//!
//! ### Reference differences
//!
//! ```text
//! Source             Mapper / detection              Sample path
//! Baxter [1,3]       MBC1 header; separate board     Reads observed at A000
//!                    and pulse/mode control           after pulse; ADC timing open
//! GBE+ [4]           Configured MBC1S; RAM-enable     All A000..BFFF addresses
//!                    latch has no read gating         stream bytes from a static
//!                                                     image, holding the last
//! MAME [2]           PCB and ROM catalogue entry     Plain MBC1 slot designation
//! SameBoy [8]        Standard header MBC1 path       No sonar in this path
//! mGBA / ares [9,10] Standard header MBC1 paths      No sonar in these paths
//! TopEmu [6]         Exact SHA-1 points to MBC1      No sonar in the base revision
//! ```
//!
//! Baxter's documents and GBE+ share an author. The static BMP, fixed
//! column count and read advancement are emulator choices. Catalogue
//! agreement on the ROM geometry is independent of those choices.
//!
//! ## Known unknowns
//!
//! - U-2021 — Aperture aliases, mode and pulse decoding, and RAM-enable wiring.
//! - U-2022 — Transducer and ADC timing, data bits, gain, range and readiness.
//! - U-2023 — Power transitions and the console-model incompatibility.
//!
//! ## References
//!
//! 1. D. S. Baxter, [Edge of Emulation: Pocket Sonar](https://shonumi.github.io/articles/art13.html),
//!    `shonumi.github.io@490595c3b8506d3f155aa6be9d7a5cd7d0fa9a5b:articles/art13.html:68–129`.
//! 2. MAME contributors, [Game Boy software list](https://github.com/mamedev/mame/blob/fae79e2a5c8b99e325f00e515c2610e094773276/hash/gameboy.xml#L28181-L28205),
//!    `hash/gameboy.xml:28181–28205`.
//! 3. D. S. Baxter, [Pocket Sonar Technical Documentation 0.2](https://github.com/shonumi/gbe-plus/blob/4db249feade51e827d9690b28106b1273f2feebe/src/docs/technical/Pocket_Sonar.txt#L14-L206),
//!    `src/docs/technical/Pocket_Sonar.txt:14–206`.
//! 4. D. S. Baxter and contributors, [GBE+](https://github.com/shonumi/gbe-plus/tree/4db249feade51e827d9690b28106b1273f2feebe),
//!    `src/dmg/mbc1.cpp:173–259,261–379`, `src/dmg/mmu.cpp:60–78,113–117,1482–1489,1541–1548,2048–2049`,
//!    `src/data/ini/DMG_POCKETSONAR_____.ini:1–3`.
//! 5. gbdev contributors, [Pan Docs: The Cartridge Header](https://github.com/gbdev/pandocs/blob/728441ad545534989550d3f6c39782af43800b3b/src/The_Cartridge_Header.md#L130-L218),
//!    `src/The_Cartridge_Header.md:130–218`.
//! 6. `TopEmu` at `160d404e`, `crates/top-cart/src/gb/fact_table.tsv:1674`,
//!    `crates/top-cart/src/gb/header.rs:220–278`, and
//!    `crates/top-cart/src/gb/mod.rs:754–806,845–866`.
//! 7. `TopEmu` at `160d404e`, `crates/top-host-api/src/lib.rs:222–227,306–311`,
//!    `crates/top-core/src/gb/mod.rs:704–732,1853–1906`, and
//!    `crates/top-core/src/gb/pair.rs:1699–1755,1989–2023`.
//! 8. Lior Halphon and contributors, [SameBoy](https://github.com/LIJI32/SameBoy/blob/ea667ad79aa28409f034b1fd6da7304e1844750d/Core/mbc.c),
//!    `Core/mbc.c:8–12,49–72,158–198,254–262`.
//! 9. Jeffrey Pfau and contributors, [mGBA](https://github.com/mgba-emu/mgba/blob/d1ffd5840ab672d51bdbb772d28f761222cfead9/src/gb/mbc.c),
//!    `src/gb/mbc.c:355–370,424–454`.
//! 10. ares contributors, [ares](https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/mia/medium/game-boy.cpp#L107-L120),
//!     `mia/medium/game-boy.cpp:107–120`.

use top_state::Pod;
use top_time::{GbTimebase, Time};

use crate::SubmitError;

/// Maximum owned sample bytes in one water-column profile event.
pub const SONAR_MAX_PROFILE_BYTES: usize = 256;

/// Fixed capacity of the deterministic pending water-column profile queue.
pub const SONAR_EVENT_SLOTS: usize = 8;

/// One timestamped Pocket Sonar water-column profile event on `DomainId::Gb`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct SonarProfileEvent {
    /// Scheduled delivery tick on `DomainId::Gb`, or `None` when the slot is vacant.
    #[id(1)]
    pub at: Option<u64>,
    /// Monotonic admission sequence number for same-tick tie-breaking.
    #[id(2)]
    pub order: u64,
    /// Number of valid sample bytes (`0..=SONAR_MAX_PROFILE_BYTES`); `0` clears the profile.
    #[id(3)]
    pub len: u16,
    /// Owned echo sample bytes in port-read order, preserving high bits verbatim.
    #[id(4)]
    pub samples: [u8; SONAR_MAX_PROFILE_BYTES],
}

impl SonarProfileEvent {
    /// Empty queue slot marker.
    pub const VACANT: Self = Self {
        at: None,
        order: 0,
        len: 0,
        samples: [0; SONAR_MAX_PROFILE_BYTES],
    };
}

/// Deterministic volatile state of the Bandai Pocket Sonar cartridge mapper.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct SonarRegs {
    /// `ROMB` (`$2000–$3FFF`): 5-bit switchable ROM bank (`1..=31`; zero maps to 1).
    #[id(1)]
    pub rom_bank: u8,
    /// `$6000–$7FFF` bit 0: sonar mode enable latch.
    #[id(2)]
    pub sonar_mode: bool,
    /// `$4000–$5FFF` bit 0: ping output line latch.
    #[id(3)]
    pub ping_high: bool,
    /// Eight-bit readback latch holding the last returned echo sample (`$00` at reset).
    #[id(4)]
    pub sample_latch: u8,
    /// Length of the current environmental water-column profile (`0..=256`).
    #[id(5)]
    pub current_len: u16,
    /// Current environmental water-column profile (`[current_len..]` zeroed).
    #[id(6)]
    pub current_profile: [u8; SONAR_MAX_PROFILE_BYTES],
    /// Length of the immutable snapshot captured on the last accepted ping (`0..=256`).
    #[id(7)]
    pub active_len: u16,
    /// Read cursor into `active_profile` (`0..=active_len`).
    #[id(8)]
    pub active_cursor: u16,
    /// Immutable snapshot of the water-column profile for the in-flight ping.
    #[id(9)]
    pub active_profile: [u8; SONAR_MAX_PROFILE_BYTES],
    /// Next monotonic admission order for queued profile updates.
    #[id(10)]
    pub next_order: u64,
    /// Number of occupied slots at the front of `events` (`0..=SONAR_EVENT_SLOTS`).
    #[id(11)]
    pub event_len: u8,
    /// Queued host profile updates ordered by `(at, order)`.
    #[id(12)]
    pub events: [SonarProfileEvent; SONAR_EVENT_SLOTS],
}

impl SonarRegs {
    /// Cold power-on defaults: bank 1, mode disabled, output low, no profile, latch `$00`.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            rom_bank: 1,
            sonar_mode: false,
            ping_high: false,
            sample_latch: 0x00,
            current_len: 0,
            current_profile: [0; SONAR_MAX_PROFILE_BYTES],
            active_len: 0,
            active_cursor: 0,
            active_profile: [0; SONAR_MAX_PROFILE_BYTES],
            next_order: 0,
            event_len: 0,
            events: [SonarProfileEvent::VACANT; SONAR_EVENT_SLOTS],
        }
    }

    /// Validate register domains, slice lengths, padding zeros and event-queue ordering.
    #[must_use]
    pub fn valid(&self) -> bool {
        let current_len = usize::from(self.current_len);
        let active_len = usize::from(self.active_len);
        let event_len = usize::from(self.event_len);
        if !(1..=31).contains(&self.rom_bank)
            || current_len > SONAR_MAX_PROFILE_BYTES
            || active_len > SONAR_MAX_PROFILE_BYTES
            || self.active_cursor > self.active_len
            || event_len > SONAR_EVENT_SLOTS
        {
            return false;
        }
        if !self.current_profile[current_len..].iter().all(|&b| b == 0)
            || !self.active_profile[active_len..].iter().all(|&b| b == 0)
        {
            return false;
        }
        let mut prev: Option<(u64, u64)> = None;
        for (idx, ev) in self.events.iter().enumerate() {
            if idx < event_len {
                let Some(at) = ev.at else {
                    return false;
                };
                let len = usize::from(ev.len);
                if at == GbTimebase::HORIZON
                    || ev.order >= self.next_order
                    || len > SONAR_MAX_PROFILE_BYTES
                    || !ev.samples[len..].iter().all(|&b| b == 0)
                {
                    return false;
                }
                if prev.is_some_and(|p| p >= (at, ev.order)) {
                    return false;
                }
                prev = Some((at, ev.order));
            } else if *ev != SonarProfileEvent::VACANT {
                return false;
            }
        }
        true
    }

    /// Console reset policy: clear mapper and in-flight echo state while preserving
    /// the current environmental water-column profile and future accepted events.
    pub const fn reset(&mut self) {
        self.rom_bank = 1;
        self.sonar_mode = false;
        self.ping_high = false;
        self.sample_latch = 0x00;
        self.active_len = 0;
        self.active_cursor = 0;
        self.active_profile = [0; SONAR_MAX_PROFILE_BYTES];
    }

    /// Decode and latch a ROM-window control write (`$0000–$7FFF`).
    pub const fn write_rom(&mut self, addr: u16, value: u8) {
        match addr {
            0x2000..=0x3fff => {
                let bank = value & 0x1f;
                self.rom_bank = if bank == 0 { 1 } else { bank };
            }
            0x4000..=0x5fff => {
                let was_high = self.ping_high;
                self.ping_high = (value & 0x01) != 0;
                if was_high && value == 0x00 && self.sonar_mode {
                    self.active_profile = self.current_profile;
                    self.active_len = self.current_len;
                    self.active_cursor = 0;
                }
            }
            0x6000..=0x7fff => {
                self.sonar_mode = (value & 0x01) != 0;
            }
            _ => {}
        }
    }

    /// Perform a real bus read from the `$A000–$BFFF` sample aperture, advancing
    /// the active sample cursor and holding the last returned byte once exhausted.
    pub fn read_sample(&mut self) -> u8 {
        if self.active_cursor < self.active_len
            && let Some(&byte) = self
                .active_profile
                .as_slice()
                .get(usize::from(self.active_cursor))
        {
            self.sample_latch = byte;
            self.active_cursor += 1;
        }
        self.sample_latch
    }

    /// Side-effect-free peek of the `$A000–$BFFF` sample aperture leaving cursor and latch intact.
    #[must_use]
    pub fn peek_sample(&self) -> u8 {
        if self.active_cursor < self.active_len {
            self.active_profile
                .as_slice()
                .get(usize::from(self.active_cursor))
                .copied()
                .unwrap_or(self.sample_latch)
        } else {
            self.sample_latch
        }
    }

    /// Current environmental water-column profile slice.
    #[must_use]
    pub fn current_profile_slice(&self) -> &[u8] {
        let len = usize::from(self.current_len).min(SONAR_MAX_PROFILE_BYTES);
        &self.current_profile[..len]
    }

    /// In-flight ping snapshot slice.
    #[must_use]
    pub fn active_profile_slice(&self) -> &[u8] {
        let len = usize::from(self.active_len).min(SONAR_MAX_PROFILE_BYTES);
        &self.active_profile[..len]
    }

    /// Earliest scheduled `DomainId::Gb` tick in the pending profile queue.
    #[must_use]
    pub const fn next_event_at(&self) -> Option<u64> {
        if self.event_len > 0 {
            self.events[0].at
        } else {
            None
        }
    }

    /// Admit a timestamped `0..=256`-byte water-column profile event atomically.
    ///
    /// Rejects foreign domains, terminal horizon timestamps, past timestamps,
    /// lengths above 256 bytes, and full queues without mutating state.
    ///
    /// # Errors
    /// Returns [`SubmitError::Invalid`], [`SubmitError::Past`], or [`SubmitError::Full`].
    pub fn submit_profile(
        &mut self,
        at: Time,
        cut: Time,
        samples: &[u8],
    ) -> Result<(), SubmitError> {
        if !GbTimebase.is_live(at) || samples.len() > SONAR_MAX_PROFILE_BYTES {
            return Err(SubmitError::Invalid);
        }
        if at.edge < cut.edge {
            return Err(SubmitError::Past);
        }
        let used = usize::from(self.event_len);
        if used >= SONAR_EVENT_SLOTS {
            return Err(SubmitError::Full);
        }
        let order = self.next_order;
        let next_order = order.checked_add(1).ok_or(SubmitError::Full)?;
        let len = u16::try_from(samples.len()).map_err(|_| SubmitError::Invalid)?;
        let mut payload = [0u8; SONAR_MAX_PROFILE_BYTES];
        payload[..samples.len()].copy_from_slice(samples);

        let pos = self.events[..used]
            .partition_point(|event| event.at.is_some_and(|tick| tick <= at.edge));
        self.events[pos..=used].rotate_right(1);
        self.events[pos] = SonarProfileEvent {
            at: Some(at.edge),
            order,
            len,
            samples: payload,
        };
        self.next_order = next_order;
        self.event_len += 1;
        Ok(())
    }

    /// Apply all profile updates due at or before `at` in `(at, order)` sequence.
    ///
    /// Each update replaces the current environmental profile (an empty payload
    /// clears it) while leaving any in-flight ping snapshot intact.
    pub fn apply_due_events(&mut self, at: u64) {
        while self.event_len > 0 && self.events[0].at.is_some_and(|tick| tick <= at) {
            let used = usize::from(self.event_len);
            let event = core::mem::replace(&mut self.events[0], SonarProfileEvent::VACANT);
            self.events[..used].rotate_left(1);
            self.events[used - 1] = SonarProfileEvent::VACANT;
            self.event_len -= 1;

            self.current_profile = event.samples;
            self.current_len = event.len;
        }
    }
}
