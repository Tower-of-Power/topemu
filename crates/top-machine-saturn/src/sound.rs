// SPDX-License-Identifier: MPL-2.0
//! The 68EC000 on the bus of the sound chip.
//!
//! # Overview
//!
//! The Saturn uses the shared `top_m68000` core at 11.2896 MHz. Each
//! clock spans [`SaturnTimebase::sound_cpu_clock`] board ticks. The SCSP
//! supplies the memory, interrupt level and automatic vector response.
//!
//! # Address map
//!
//! The CPU drives 24 address bits and two byte strobes on a 16-bit bus.
//! The high byte is even. Each half of a long access decodes separately.
//! The installed RAM and the interrupt wiring are official \[1, 2].
//! The window limits and the register mirrors follow \[3] (single-source).
//!
//! ```text
//! 000000–07FFFF  Shared sound RAM, including initial SSP and PC at 0 and 4
//! 080000–0FFFFF  Unpopulated, reads zero and discards writes
//! 100000–1FFFFF  SCSP ports, repeated every 1000h, holes read zero
//! 200000–FFFFFF  No response to memory accesses, wait for reset
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Memory.** The SH-2s can load the RAM and program the SCSP while
//!    the sound CPU is in reset. The upper half of the SH-2 RAM window
//!    mirrors the chip on that bus only (board map, U-4801).
//! 2. **Time.** An access takes six clocks, which is two waits, and carries out
//!    its effect at its start. What the other owners of the sound RAM take away
//!    is not counted (U-4844).
//! 3. **Interrupts.** The highest enabled pending level drives the three
//!    IPL pins together after an SCSP sample or register write. Zero is
//!    inactive. The acknowledge uses the accepted level, even if the
//!    source changes. The SCSP supplies /AVEC, selecting vector 24 plus
//!    the level, without clearing SCIPD (official \[1, 2], priority \[3]).
//!    The ten acknowledge clocks are a model choice (U-4844).
//! 4. **Order.** The processor runs before the sample that ends at the same
//!    tick, so the SCSP has seen each write that began before the sample ended.
//!    A request to the SCU reaches it with the next device event, which is at
//!    most one sample later.
//! 5. **Reset.** The line follows `SNDON` and `SNDOFF` of the SMPC, and each of
//!    them starts a reset, also if the processor is already on or off. The
//!    `RESET` instruction restarts the processor alone. A held SMPC
//!    reset still holds it when that pulse ends. Neither resets the SCSP or
//!    clears sound RAM; `SYSRES` and clock changes reset the SCSP while
//!    retaining sound RAM (see `top-scsp` rule 19, U-4871). Official \[4] for
//!    the commands, single-source \[3] for restarts, overlap a choice (U-4847).
//! 6. **Reception.** Two matching samples on consecutive CPU clocks qualify a level.
//!    A coincident drive or qualification is too late for that edge's
//!    sample. Count entries into level seven at the receiver, even during
//!    a bus cycle. STOP polls on every clock. Reset consumes the count
//!    already received when it releases. This applies the shared CPU
//!    contract \[5] to the EC part (choice, U-4847).
//!
//! # Known unknowns
//!
//! - U-4844 covers bus waits, gaps in the map and the RESET output.
//! - U-4847 covers the IPL sampling phase and overlapping resets.
//!
//! # References
//!
//! 1. Sega, SCSP User's Manual, ST-077-R2-052594, pp. 11, 95–100.
//! 2. Saturn PAL service manual, pp. 17–18, Motorola MC68000 User's
//!    Manual, pp. 3-2, 5-1, 5-10, 10-26 (docs/research/saturn/README.md §13).
//! 3. Mednafen at `f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc`,
//!    `src/ss/scsp.inc:64–90,353–372,694–735`, `src/ss/sound.cpp:421–586`
//!    and `src/ss/smpc.cpp:452–468,1153–1163`.
//! 4. Sega, SMPC User's Manual, ST-169-R1-072694, table 1.1 and pp. 25–26.
//! 5. ADR-0002 §6, ADR-0004 §3.4 and §7, `crates/top-m68000/src/lib.rs:131–135,189`
//!    (consensus on the two samples), `crates/top-m68000/src/engine.rs:922–940,1653–1685`.

use core::num::NonZeroU64;

use top_bus::{Access, AsyncIn, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit};
use top_bus::{
    EdgeRule, Filter, Master, MasterId, Received, Receiver, Receiving, SampleAt, Size, Stop,
};
use top_m68000::{Config, Inputs, M68000, Registers, Scalars};
use top_scsp::Scsp;
use top_state::Pod;
use top_time::{ClockDef, DomainId, Ratio, SaturnTimebase, Time};

/// The number of the processor on its own bus.
const MASTER: MasterId = 0;
const RAM_BYTES: u32 = 0x8_0000;
const _: () = assert!(RAM_BYTES as usize == top_scsp::SOUND_RAM_BYTES);
const REGISTERS: u32 = 0x10_0000;
/// The first address that nothing answers.
const SILENCE: u32 = 0x20_0000;

const ACCESS_CLOCKS: u64 = 6;
/// The write half of a `TAS` starts sooner than another access would.
const LOCKED_READ_CLOCKS: u64 = 4;
const ACKNOWLEDGE_CLOCKS: u64 = 10;
/// The first automatic vector, less its level.
const AUTOVECTORS: u32 = 24;
/// More clocks than the longest step of the processor.
const STEP_CLOCKS: u64 = 512;

/// SABD v5 and v6 recorded only the last level presented to the CPU.
#[derive(Clone, Copy, Pod)]
pub(crate) struct OldSoundPins {
    #[id(1)]
    ipl: Received,
    #[id(2)]
    reset: AsyncIn,
    #[id(3)]
    hung: bool,
}

impl OldSoundPins {
    pub(crate) fn upgrade(self) -> SoundPins {
        // The old level was already visible. Seed a settled receiver with
        // the same history so a held seven does not create another edge.
        let Received {
            level,
            since,
            edge_id,
        } = self.ipl;
        let mut ipl = Receiving::new(level, Time::saturn(since), Filter::EqualSamples);
        ipl.tap_edge = since;
        ipl.seen_at = since;
        ipl.was_at = since;
        ipl.edge_id = edge_id;
        SoundPins {
            reset: self.reset,
            hung: self.hung,
            ipl,
        }
    }
}

/// The input pins of the processor, and whether it waits for an answer that
/// never comes.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[retired(1)]
pub struct SoundPins {
    #[id(2)]
    reset: AsyncIn,
    #[id(3)]
    hung: bool,
    #[id(4)]
    #[since(7)]
    ipl: Receiving<1>,
}

impl SoundPins {
    /// Held in reset since power on.
    pub const HELD: Self = Self {
        ipl: Receiving::new(0, Time::saturn(0), Filter::EqualSamples),
        reset: AsyncIn {
            level: 1,
            edge_id: 0,
            since: 0,
            released: None,
        },
        hung: false,
    };

    pub(crate) const fn legacy(&self) -> OldSoundPins {
        OldSoundPins {
            ipl: self.received(),
            reset: self.reset,
            hung: self.hung,
        }
    }

    pub(crate) const fn received(&self) -> Received {
        Received {
            level: self.ipl.seen,
            since: self.ipl.seen_at,
            edge_id: self.ipl.edge_id,
        }
    }

    #[must_use]
    pub const fn is_held(&self) -> bool {
        self.reset.level != 0
    }

    #[must_use]
    pub const fn is_hung(&self) -> bool {
        self.hung
    }

    /// Start a reset at the first clock edge from `tick` on, and let the
    /// processor go again at once if `on`.
    pub fn reset(&mut self, time: SaturnTimebase, on: bool, tick: u64) {
        let period = time.sound_cpu_clock();
        let edge = tick.div_ceil(period).saturating_mul(period);
        self.reset = AsyncIn {
            level: u8::from(!on),
            edge_id: self.reset.edge_id.wrapping_add(1),
            since: edge,
            released: on.then_some(edge),
        };
        self.hung = false;
    }

    /// Drive the source at the effect of a write or the end of a sample.
    pub(crate) fn drive(&mut self, time: SaturnTimebase, scsp: &Scsp, at: u64) {
        let level = u8::try_from(scsp.sound_interrupt()).unwrap_or(7);
        if self.ipl.level != level {
            self.ipl
                .drive(&time, &receiver(time), level, Time::saturn(at));
        }
    }

    // Stop at the first settled edge so that splitting a run cannot
    // change the saved position. Returning to the received level after
    // a one-clock glitch needs only one more sample to flush the tap.
    fn advance(&mut self, time: SaturnTimebase, at: u64) {
        let line = &mut self.ipl;
        let unseen = line.seen != line.level;
        let untapped = line.taps != [line.level];
        if unseen || untapped {
            let clocks = 1 + u64::from(unseen && untapped);
            let settled = line.tap_edge + clocks * time.sound_cpu_clock();
            line.advance(&time, &receiver(time), Time::saturn(at.min(settled)));
        }
    }

    /// A CPU run takes constant inputs. Stop before the first poll that
    /// could see another code, including a STOP poll after qualification.
    fn inputs(&mut self, time: SaturnTimebase, at: u64, until: u64) -> (Inputs, u64) {
        self.advance(time, at);
        let receiver = receiver(time);
        let ipl = self.ipl.sample(&time, &receiver, at);
        let transition = if ipl.level != self.ipl.seen {
            Some(at)
        } else if self.ipl.level != self.ipl.seen {
            self.ipl.next_transition(&time, &receiver)
        } else {
            None
        };
        let end = transition.map_or(until, |edge| until.min(edge + time.sound_cpu_clock()));
        (
            Inputs {
                ipl,
                reset: self.reset,
            },
            end,
        )
    }

    /// A stalled access is released by a new reset capture. The CPU may
    /// resume ahead of its own clock only if it will take that capture
    /// before executing another instruction or driving a bus request.
    pub(crate) fn reset_matches(&self, cpu: &Scalars, now: u64) -> bool {
        let pending = cpu.reset_seen() < self.reset.edge_id;
        cpu.reset_seen() <= self.reset.edge_id
            && (!self.hung || (!pending && !cpu.reset_output()))
            && (now >= self.reset.since || (pending && !cpu.reset_output()))
    }

    /// Check the pin history against the processor and board clocks.
    /// The board also checks the CPU's reset latches with `reset_matches`.
    #[must_use]
    pub fn fits(&self, time: SaturnTimebase, now: u64, tick: u64) -> bool {
        let period = time.sound_cpu_clock();
        let edge = |at: u64| at % period == 0 && at < time.horizon();
        let reset = &self.reset;
        let line = match reset.level {
            0 => reset.released == Some(reset.since),
            1 => reset.released.is_none(),
            _ => false,
        };
        // A step ends a little ahead of the board. Only a hung processor stays
        // behind, until a reset: another one would have to run for the whole
        // difference.
        let ahead = now.saturating_sub(tick) <= STEP_CLOCKS * period;
        let behind = tick.saturating_sub(now) <= time.sound_sample();
        let ipl = &self.ipl;
        // A running CPU must not be able to issue a write before the
        // last drive or sample. A posted wait resumes at reset.
        let resume = now.max(reset.since);
        let ordered = resume >= ipl.changed_at.edge && resume >= ipl.tap_edge;
        let levels = [ipl.level, ipl.prev, ipl.taps[0], ipl.seen, ipl.was];
        let driven = ipl.changed_at.edge / period;
        let sampled = ipl.tap_edge / period;
        let history = match sampled.checked_sub(driven) {
            Some(0) => true,
            Some(1) => ipl.taps == [ipl.level],
            Some(2) => ipl.taps == [ipl.level] && ipl.seen == ipl.level,
            _ => false,
        };
        line && edge(reset.since)
            && (reset.since <= now || reset.since == tick.div_ceil(period).saturating_mul(period))
            && history
            && (self.hung || ordered)
            && levels.into_iter().all(|level| level <= 7)
            && time.is_live(ipl.changed_at)
            && ipl.changed_at.edge <= tick
            && [ipl.was_at, ipl.seen_at, ipl.tap_edge]
                .into_iter()
                .all(edge)
            && ipl.was_at <= ipl.seen_at
            && ipl.seen_at <= ipl.tap_edge
            && ipl.tap_edge <= tick
            && ipl.edge_id <= ipl.seen_at / period + 1
            && (ipl.edge_id != 0 || (ipl.seen != 7 && ipl.was != 7))
            && now < time.horizon()
            && ahead
            && (behind || self.hung || reset.since >= tick)
    }
}

/// No manual gives the registers at power on.
const ZERO: Registers = Registers {
    d: [0; 8],
    a: [0; 7],
    usp: 0,
    ssp: 0,
    sr: 0x2700,
    au: 0,
    ird: 0,
    irc: 0,
};

/// A value for the saved form to be written over.
pub(crate) fn seed() -> Scalars {
    M68000::scalar_seed(ZERO, 0)
}

fn receiver(time: SaturnTimebase) -> Receiver {
    let period = NonZeroU64::new(time.sound_cpu_clock()).unwrap_or(NonZeroU64::MIN);
    let clock = ClockDef {
        domain: DomainId::Saturn,
        period,
        phase: 0,
        cost: Ratio::IDENTITY,
    };
    Receiver {
        clock,
        filter: Filter::EqualSamples,
        edge_rule: EdgeRule::Into(7),
    }
}

/// The processor at power on, held in reset.
#[must_use]
pub fn processor(time: SaturnTimebase) -> M68000 {
    let clock = receiver(time).clock;
    let master = MASTER;
    M68000::power_on_held(Config { master, clock }, ZERO, 0)
}

/// Run the processor up to `until`, an instant of the board. The last access
/// can end after it.
pub fn run(
    cpu: &mut M68000,
    pins: &mut SoundPins,
    scsp: &mut Scsp,
    time: SaturnTimebase,
    until: u64,
) {
    run_seen(cpu, pins, scsp, time, until, &mut |_| {});
}

/// [`run`], with a look at each request of the processor.
pub(crate) fn run_seen(
    cpu: &mut M68000,
    pins: &mut SoundPins,
    scsp: &mut Scsp,
    time: SaturnTimebase,
    until: u64,
    seen: &mut impl FnMut(&CycleReq),
) {
    let period = time.sound_cpu_clock();
    while !pins.hung {
        // A posted access can leave the core far behind the board. Its
        // first new input is the reset that cancels the outstanding wait.
        let at = cpu.now().max(pins.reset.since);
        if at >= until {
            break;
        }
        // The audio pair can run alone with SCSP changes between runs.
        // Observe them at the first eligible poll, never at a stale wait.
        // Board and CPU writes already drive the pins at their effects.
        pins.drive(time, scsp, at);
        let (inputs, end) = pins.inputs(time, at, until);
        let mut bus = SoundBus {
            scsp,
            period,
            written: None,
            restart: None,
            seen,
        };
        let limit = Limit {
            until: end,
            steps: u32::MAX,
        };
        let stop = cpu.run(&mut bus, &inputs, limit);
        if let Some(at) = bus.written {
            pins.drive(time, bus.scsp, at);
        }
        if let Some(at) = bus.restart
            && !pins.is_held()
        {
            pins.reset(time, true, at);
        }
        match stop {
            Stop::Bound => {}
            Stop::Blocked => {
                pins.hung = true;
            }
            Stop::Dormant => {
                // Every poll before the exclusive limit saw these inputs.
                // The next one must not move back to before a board write.
                cpu.skip_to(end.div_ceil(period) * period);
            }
        }
    }
    pins.advance(time, until);
}

struct SoundBus<'a, F> {
    scsp: &'a mut Scsp,
    period: u64,
    /// The instant of a register write that may change the pins.
    written: Option<u64>,
    /// The end of a pulse of the `RESET` instruction.
    restart: Option<u64>,
    seen: &'a mut F,
}

impl<F> SoundBus<'_, F> {
    fn word(&self, address: u32) -> u16 {
        if address < RAM_BYTES {
            let at = address as usize & !1;
            let bytes = self.scsp.sound_ram();
            u16::from_be_bytes([bytes[at], bytes[at + 1]])
        } else if address < REGISTERS {
            0
        } else {
            self.scsp.read(address & 0xFFE).unwrap_or(0)
        }
    }

    fn read(&self, address: u32, size: Size) -> u32 {
        let word = self.word(address);
        let [high, low] = word.to_be_bytes();
        match (size, address & 1) {
            (Size::Byte, 0) => high.into(),
            (Size::Byte, _) => low.into(),
            _ => word.into(),
        }
    }

    fn write(&mut self, address: u32, size: Size, data: u32) {
        let [_, _, high, low] = data.to_be_bytes();
        if address < RAM_BYTES {
            let bytes = [high, low];
            let lanes = if size == Size::Byte { 1.. } else { 0.. };
            let done = self.scsp.write_sound_ram(address, &bytes[lanes]);
            debug_assert!(done, "an aligned access inside the memory");
        } else if address >= REGISTERS {
            let (value, lanes) = match (size, address & 1) {
                (Size::Byte, 0) => ([low, low], 0xFF00),
                (Size::Byte, _) => ([low, low], 0x00FF),
                _ => ([high, low], 0xFFFF),
            };
            let value = u16::from_be_bytes(value);
            self.scsp.write_lanes(address & 0xFFE, value, lanes);
        }
    }
}

impl<F: FnMut(&CycleReq)> Bus for SoundBus<'_, F> {
    fn cycle(&mut self, request: &CycleReq) -> Access {
        debug_assert_eq!(request.request.domain, DomainId::Saturn);
        (self.seen)(request);
        let address = request.addr;
        let (clocks, data) = match request.kind {
            CycleKind::Pin => (u64::from(request.extra_clocks), request.data),
            CycleKind::Iack => (ACKNOWLEDGE_CLOCKS, AUTOVECTORS + (address >> 1 & 7)),
            _ if address >= SILENCE => return Access::Posted,
            CycleKind::RmwRead => (LOCKED_READ_CLOCKS, self.read(address, request.size)),
            kind if kind.is_write() => {
                self.write(address, request.size, request.data);
                if address >= REGISTERS {
                    self.written = Some(request.request.edge);
                }
                (ACCESS_CLOCKS, request.data)
            }
            _ => (ACCESS_CLOCKS, self.read(address, request.size)),
        };
        let start = request.request.edge;
        let end = start.saturating_add(clocks * self.period);
        if request.kind == CycleKind::Pin && request.data == 0 {
            self.restart = Some(end);
        }
        Access::Done(Cycle {
            grant: start,
            sample: SampleAt::None,
            effect: start,
            end,
            data,
            status: CycleStatus::Ok,
        })
    }

    fn finish(&mut self, _: MasterId, _: u32) -> Finish {
        // Each access is over when it is answered.
        Finish::Pending
    }

    fn abandon(&mut self, _: MasterId, at: u64) -> u64 {
        at
    }

    fn dismiss(&mut self, _: MasterId, _: u64) {}

    fn granted(&self, _: MasterId, _: u32) -> bool {
        false
    }

    fn until(&self) -> u64 {
        if self.written.is_some() || self.restart.is_some() {
            0
        } else {
            u64::MAX
        }
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        nominal.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_time::SaturnStandard;

    #[test]
    fn coincident_polls_see_the_old_code_on_both_clock_grids() {
        for standard in [SaturnStandard::Ntsc, SaturnStandard::Pal] {
            let time = SaturnTimebase::new(standard);
            let clock = time.sound_cpu_clock();
            let mut pins = SoundPins::HELD;
            let mut chip = Scsp::new(top_scsp::Config);
            for offset in [0x424, 0x426, 0x428, 0x41E, 0x420] {
                chip.write(offset, 0x20);
            }
            pins.drive(time, &chip, clock);
            for edge in 1..=4 {
                let (inputs, limit) = pins.inputs(time, edge * clock, 10 * clock);
                let level = inputs.ipl;
                if edge == 4 {
                    assert_eq!((level.level, level.since, level.edge_id), (7, 3 * clock, 1));
                    assert_eq!(limit, 10 * clock);
                } else {
                    assert_eq!(level, Received::default());
                    assert_eq!(limit, 4 * clock);
                }
            }
            // A one-clock drop cannot re-arm seven. Vary the cut after
            // the return edge and compare the entire receiving record.
            chip.write(0x422, 0x20);
            pins.drive(time, &chip, 5 * clock);
            chip.write(0x420, 0x20);
            pins.drive(time, &chip, 6 * clock);
            let mut split = pins;
            split.advance(time, 7 * clock);
            for path in [&mut pins, &mut split] {
                path.advance(time, 10 * clock);
                assert_eq!(path.received().edge_id, 1);
            }
            assert_eq!(pins, split);
        }
    }

    #[test]
    fn a_cpu_can_only_resume_at_or_after_the_last_drive_and_sample() {
        let time = SaturnTimebase::new(SaturnStandard::Ntsc);
        let period = time.sound_cpu_clock();
        let mut pins = SoundPins::HELD;
        let drive = 2 * period + 1;
        pins.ipl
            .drive(&time, &receiver(time), 7, Time::saturn(drive));
        // The drive is newer than the last tap, even within one clock.
        assert!(!pins.fits(time, 2 * period, drive));
        assert!(pins.fits(time, 3 * period, drive));
        let tick = 4 * period;
        pins.advance(time, tick);
        // Now the tap is newer than the drive.
        assert!(!pins.fits(time, 3 * period, tick));
        assert!(pins.fits(time, tick, tick));
        pins.hung = true;
        assert!(pins.fits(time, period, tick));
        pins.reset(time, true, tick);
        assert!(pins.fits(time, period, tick));
    }

    #[test]
    fn invalid_sound_receiver_history_is_rejected_before_sampling() {
        let time = SaturnTimebase::new(SaturnStandard::Ntsc);
        let period = time.sound_cpu_clock();
        let tick = 4 * period;
        let mut pins = SoundPins::HELD;
        pins.ipl.drive(&time, &receiver(time), 7, Time::saturn(1));
        pins.advance(time, tick);
        assert!(pins.fits(time, tick, tick));
        let reject = |forge: fn(&mut Receiving<1>)| {
            let mut bad = pins;
            forge(&mut bad.ipl);
            assert!(!bad.fits(time, tick, tick));
        };
        reject(|line| line.taps = [8]);
        reject(|line| line.taps = [0]);
        reject(|line| line.was_at = line.seen_at + 1);
        reject(|line| line.seen_at -= 1);
        reject(|line| line.changed_at.edge = u64::MAX);
        reject(|line| line.edge_id = 0);
        reject(|line| line.edge_id = u64::MAX);
    }
}
