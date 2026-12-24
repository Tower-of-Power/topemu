// SPDX-License-Identifier: MPL-2.0
//! The 68EC000 on the bus of the sound chip.
//!
//! The processor is `top_m68000` as it is. Its clock is the grid of the Saturn
//! domain that has [`SaturnTimebase::sound_cpu_clock`] ticks to a clock, so its
//! time needs no conversion.
//!
//! # Rules
//!
//! 1. **Memory.** Sound RAM from 0, the registers of the SCSP from `10_0000h`.
//!    The rest of the first MiB reads 0 and takes no write. Nothing answers
//!    from `20_0000h` up: the access never ends, and only a reset helps.
//! 2. **Time.** An access takes six clocks, which is two waits, and carries out
//!    its effect at its start. What the other owners of the sound RAM take away
//!    is not counted (U-4844).
//! 3. **Interrupts** have automatic vectors (official \[1] table 2.1). The level
//!    follows the SCSP after each sample and after each write to a register.
//! 4. **Order.** The processor runs before the sample that ends at the same
//!    tick, so the SCSP has seen each write that began before the sample ended.
//!    A request to the SCU reaches it with the next device event, which is at
//!    most one sample later.
//! 5. **Reset.** The line follows `SNDON` and `SNDOFF` of the SMPC, and each of
//!    them starts a reset, also if the processor is already on or off. The
//!    `RESET` instruction resets the processor itself and not the SCSP.
//!
//! # References
//!
//! 1. SCSP User's Manual, ST-077-R2-052594.
//! 2. Mednafen, `ss/sound.cpp` and `ss/smpc.cpp`: rules 1, 2 and 5 are readings
//!    of it.

use core::num::NonZeroU64;

use top_bus::{Access, AsyncIn, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit};
use top_bus::{Master, MasterId, Received, SampleAt, Size, Stop};
use top_m68000::{Config, Inputs, M68000, Registers, Scalars};
use top_scsp::Scsp;
use top_state::Pod;
use top_time::{ClockDef, DomainId, Ratio, SaturnTimebase};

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

/// The input pins of the processor, and whether it waits for an answer that
/// never comes.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct SoundPins {
    /// The interrupt level.
    #[id(1)]
    ipl: Received,
    #[id(2)]
    reset: AsyncIn,
    #[id(3)]
    hung: bool,
}

impl SoundPins {
    /// Held in reset since power on.
    pub const HELD: Self = Self {
        ipl: Received {
            level: 0,
            since: 0,
            edge_id: 0,
        },
        reset: AsyncIn {
            level: 1,
            edge_id: 0,
            since: 0,
            released: None,
        },
        hung: false,
    };

    const fn inputs(&self) -> Inputs {
        Inputs {
            ipl: self.ipl,
            reset: self.reset,
        }
    }

    #[must_use]
    pub const fn is_held(&self) -> bool {
        self.reset.level != 0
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

    fn set_level(&mut self, level: u8, at: u64) {
        let ipl = &mut self.ipl;
        if ipl.level != level {
            // Level 7 is taken on its edge.
            ipl.edge_id = ipl.edge_id.wrapping_add(u64::from(level == 7));
            ipl.level = level;
            ipl.since = at;
        }
    }

    /// Whether a saved form is one of these pins and of a processor at `now`,
    /// on a board that has reached `tick`.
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
        line && edge(reset.since)
            && self.ipl.level <= 7
            && edge(self.ipl.since)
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

/// The processor at power on, held in reset.
#[must_use]
pub fn processor(time: SaturnTimebase) -> M68000 {
    let period = NonZeroU64::new(time.sound_cpu_clock()).unwrap_or(NonZeroU64::MIN);
    let clock = ClockDef {
        domain: DomainId::Saturn,
        period,
        phase: 0,
        cost: Ratio::IDENTITY,
    };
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
    while !pins.hung && cpu.now() < until {
        let level = u8::try_from(scsp.sound_interrupt()).unwrap_or(7);
        pins.set_level(level, cpu.now());
        let mut bus = SoundBus {
            scsp,
            period: time.sound_cpu_clock(),
            leave: false,
            restart: None,
            seen,
        };
        let steps = u32::MAX;
        let stop = cpu.run(&mut bus, &pins.inputs(), Limit { until, steps });
        if let Some(at) = bus.restart {
            pins.reset(time, true, at);
        }
        match stop {
            Stop::Bound => {}
            Stop::Blocked => {
                // A reset at `until` or later has not been taken yet.
                pins.hung = pins.reset.since < until;
                return;
            }
            Stop::Dormant => {
                cpu.skip_to(until);
                return;
            }
        }
    }
}

struct SoundBus<'a, F> {
    scsp: &'a mut Scsp,
    period: u64,
    /// The pins may have changed, so the processor has to stop.
    leave: bool,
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
            self.leave = true;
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
                (ACCESS_CLOCKS, request.data)
            }
            _ => (ACCESS_CLOCKS, self.read(address, request.size)),
        };
        let start = request.request.edge;
        let end = start.saturating_add(clocks * self.period);
        if request.kind == CycleKind::Pin && request.data == 0 {
            self.restart = Some(end);
            self.leave = true;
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
        if self.leave { 0 } else { u64::MAX }
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        nominal.into()
    }
}
