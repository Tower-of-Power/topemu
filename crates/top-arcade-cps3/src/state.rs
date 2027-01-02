// SPDX-License-Identifier: MPL-2.0
//! Board continuation and memory order. Paths 1 through 5 identify the
//! board, CPU, display, mixer and installed media. Path 7 is the buffer of
//! the CD-ROM drive, whose registers are apart in `DiscScalars`. See
//! `docs/research/cps3/plan.md:102–154` and ADR-0075 §2.
//! Restore checks the mounted profile, grant ownership and device phases
//! before changing any RAM. Captured objects and scanned pixels are RAM.

use crate::{
    Board, CLOCK, CRYSTAL_HZ, GRID_HZ, HORIZON, Inputs, Timing, audio::Audio, bus::Slot,
    flash::FlashState, video::Display,
};
use top_sh7604::{
    Sh7604,
    isa::{IsaHypotheses, Registers as CpuRegisters},
};
use top_state::{
    MemBlock, Pod, Put, StateError, Stateful,
    file::{self, FileMachine, Schema, Visitor},
};
use top_time::Time;

pub(super) const CPU: top_sh7604::Config = top_sh7604::Config {
    master: 0,
    io_bus_wait: true,
    frt_access_clocks: [11; 4],
    standby_wake_clocks: [0; 8],
    stopped_mac_reads: true,
    isa: IsaHypotheses {
        reverse_mac_bus: false,
        macw_overflow_flag: false,
        untaken_slot: false,
    },
    load_source_stalls: false,
    early_mac: false,
    rte_id_stall: false,
    purge_resets_lru: false,
    purge_read: None,
    array_mirrors: false,
    prefetch: false,
    rte_overrun: false,
    no_branch_overrun: false,
    split_slot: false,
    squash_redirect_fetch: false,
    external_vectors: false,
    resample_vector: false,
    manual_reset: false,
    warm_restart_vectors: false,
    watchdog_pin: false,
    serial_link: false,
    external_break: false,
    odd_vectors: [64, 65, 66, 67, 68, 69, 70, 71],
    irl_samples: core::num::NonZeroU8::MIN,
    divide_floor: false,
    divide_partial: [0; 2],
};

pub(super) const POWER: CpuRegisters = CpuRegisters {
    r: [0; 16],
    pc: 0,
    sr: 0xf0,
    pr: 0,
    gbr: 0,
    vbr: 0,
    mach: 0,
    macl: 0,
};

#[derive(Clone, Copy)]
pub struct Config {
    pub(super) identity: u64,
    pub(super) population: u64,
    pub(super) timing: Timing,
}

impl Config {
    /// Ordered CPU revisions for the machine's save and rewind identities.
    /// Keep these separate from the base image used by persistent SIMM patches.
    #[must_use]
    pub fn cpu_revisions() -> u64 {
        top_sh7604::CONTINUATION_REVISIONS
            .into_iter()
            .fold(0, |packed, revision| (packed << 16) | u64::from(revision))
    }

    /// Includes the mounted cartridge, wiring, timing and original SIMM bytes.
    #[must_use]
    pub const fn identity(&self) -> u64 {
        self.identity
    }
}

// V1 had no external reset pin. Keep its file layout and copy every
// in-flight bus grant, interrupt and cabinet latch when adding the pin.
macro_rules! registers {
    ($($id:literal => $name:ident: $ty:ty),+ $(,)?) => {
        #[derive(Clone, Copy)]
        struct RegistersV1 {
            $($name: $ty),+
        }
        top_state::pod_struct!(RegistersV1 { $($id => $name: $ty),+ });

        #[derive(Clone, Copy)]
        pub struct Registers {
            $(pub(super) $name: $ty,)+
            /// One plus the last reset button tick. Zero means no pulse since power-on.
            pub(super) reset_edge: u64,
        }
        top_state::pod_struct!(Registers {
            $($id => $name: $ty,)+
            14 => reset_edge: u64; since(2),
        });

        fn migrate_v1(prior: file::Prior<'_>, out: &mut Registers) -> Result<(), file::Error> {
            let mut old = RegistersV1 { $($name: out.$name),+ };
            prior.decode(&Schema { tag: Board::CHUNK, version: 1, previous: None }, &mut old)?;
            *out = Registers { $($name: old.$name,)+ reset_edge: 0 };
            Ok(())
        }
    };
}

registers! {
    1 => identity: u64,
    2 => tick: u64,
    3 => phase: u32,
    4 => irqs: u8,
    5 => irl_since: u64,
    6 => irl_id: u64,
    7 => slots: [Slot; 2],
    8 => area: u8,
    9 => free: u64,
    10 => reset_words: u8,
    11 => inputs: Inputs,
    12 => outputs: u8,
    13 => meters: [u64; 2],
}

impl Registers {
    pub(super) const fn power(identity: u64) -> Self {
        Self {
            identity,
            tick: 0,
            phase: 0,
            irqs: 0,
            irl_since: 0,
            irl_id: 0,
            slots: [Slot::EMPTY; 2],
            area: 4,
            free: 0,
            reset_words: 0,
            inputs: Inputs::IDLE,
            outputs: 0,
            meters: [0; 2],
            reset_edge: 0,
        }
    }

    /// Crystal periods that pass from the current tick until `to`, and the
    /// phase there. The rest is in `1..=GRID_HZ`.
    pub(super) fn crystal(&self, to: u64) -> (u32, u32) {
        let phase = u64::from(self.phase) + (to - self.tick) * u64::from(CRYSTAL_HZ);
        let periods = phase.saturating_sub(1) / u64::from(GRID_HZ);
        (
            u32::try_from(periods).unwrap_or(0),
            u32::try_from(phase - periods * u64::from(GRID_HZ)).unwrap_or(1),
        )
    }

    pub(super) const fn level(&self) -> u8 {
        match self.irqs {
            0 => 0,
            1 => 10,
            _ => 12,
        }
    }
}

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    pub(super) board: Registers,
    #[id(2)]
    pub(super) cpu: top_sh7604::Scalars,
    #[id(3)]
    pub(super) video: Display,
    #[id(4)]
    pub(super) audio: Audio,
    #[id(5)]
    pub(super) flash: FlashState,
}

impl Board {
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let mut cpu = *self.cpu.state();
        self.cpu.save_scalars(&mut cpu);
        Scalars {
            board: self.regs,
            cpu,
            video: self.video.regs,
            audio: self.audio,
            flash: self.flash.regs,
        }
    }
}

macro_rules! instances {
    ($visit:ident) => {
        $visit!(
            board,
            Registers,
            [1, 0, 0, 0],
            Board::CHUNK,
            Board::VERSION,
            Some(migrate_v1)
        );
        $visit!(
            cpu,
            top_sh7604::Scalars,
            [2, 0, 0, 0],
            Sh7604::CHUNK,
            Sh7604::VERSION,
            None
        );
        $visit!(video, Display, [3, 0, 0, 0], *b"AC3V", 1_u16, None);
        $visit!(audio, Audio, [4, 0, 0, 0], *b"AC3A", 1_u16, None);
        $visit!(flash, FlashState, [5, 0, 0, 0], *b"AC3F", 1_u16, None);
    };
}

macro_rules! memory {
    ($board:ident,$f:ident,$blocks:ident,$buffer:ident,$($borrow:tt)*) => {
        $f($($borrow)* $board.work);
        $board.cpu.$blocks(&mut $f);
        $f($($borrow)* $board.video.sprite);
        $f($($borrow)* $board.video.captured);
        $f($($borrow)* $board.video.chars);
        $f($($borrow)* $board.video.palette);
        $f($($borrow)* $board.video.ss);
        $f($($borrow)* $board.video.frame);
        $f($($borrow)* $board.flash.cells);
        $f($($borrow)* $board.flash.eeprom);
        if let Some(mem) = $($borrow)* $board.flash.fram {
            $f(mem);
        }
        if let Some(disc) = $($borrow)* $board.disc {
            $f(disc.$buffer());
        }
    };
}

impl Stateful for Board {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"AC3B";
    const VERSION: u16 = 2;

    fn config(&self) -> &Config {
        &self.config
    }
    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }
    fn load_scalars(&mut self, s: &Scalars) {
        self.regs = s.board;
        self.cpu.load_scalars(&s.cpu);
        self.video.regs = s.video;
        self.audio = s.audio;
        self.flash.regs = s.flash;
        self.flash.revision = self.flash.revision.wrapping_add(1);
    }

    fn validate(s: &Scalars, config: &Config) -> Result<(), StateError> {
        let b = &s.board;
        if b.identity != config.identity || b.tick > HORIZON {
            return Err(StateError::Identity);
        }
        let total = u128::from(b.tick) * u128::from(CRYSTAL_HZ);
        let count = total.saturating_sub(1) / u128::from(GRID_HZ);
        let crystal = u64::try_from(count).map_err(|_| StateError::InvalidScalar)?;
        Sh7604::validate_cut(&s.cpu, &CPU, Time::arcade(b.tick))?;
        if total - count * u128::from(GRID_HZ) != u128::from(b.phase)
            || b.irqs > 3
            || b.irl_since > b.tick
            || b.reset_words > 2
            || b.reset_edge > b.tick + 1
            || b.outputs & !0x33 != 0
            || b.inputs.switches & !0x53 != 0
            || b.inputs.players.iter().any(|bits| bits & !0x7ff != 0)
            || s.cpu.nmi_seen() != 0
            || s.cpu.now % CLOCK != 0
            || s.cpu.now > b.tick + CLOCK * 1283
            || !b.valid_bus(&s.cpu, s.video.occupied(), config.timing)
            || !s.video.valid(b.tick, crystal, config.timing)
            || !s.audio.valid(b.tick, crystal)
            || !s
                .flash
                .valid(config.population, b.tick, config.timing.flash_cycles)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, config: &Config, cut: Time) -> Result<(), StateError> {
        if cut != Time::arcade(s.board.tick) {
            return Err(StateError::InvalidScalar);
        }
        Self::validate(s, config)
    }

    fn validate_attachments(&self, s: &Scalars) -> Result<(), StateError> {
        self.cpu.validate_attachments(&s.cpu)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        memory!(self,f,blocks,buffer,&);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        memory!(self,f,blocks_mut,buffer_mut,&mut);
    }

    fn describe_instances<W: Put>(w: &mut W) {
        macro_rules! describe {
            ($field:ident,$ty:ty,$path:expr,$tag:expr,$version:expr,$previous:expr) => {
                w.put(&$path);
                w.put(&$tag);
                $version.put(w);
                <$ty>::describe(w);
            };
        }
        instances!(describe);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        macro_rules! hash {
            ($field:ident,$ty:ty,$path:expr,$tag:expr,$version:expr,$previous:expr) => {
                f($path, $tag, top_state::scalar_hash($path, $tag, &s.$field));
            };
        }
        instances!(hash);
    }
}

impl FileMachine for Board {
    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        macro_rules! visit {
            ($field:ident,$ty:ty,$path:expr,$tag:expr,$version:expr,$previous:expr) => {
                visitor.instance(
                    $path,
                    &Schema::<$ty> {
                        tag: $tag,
                        version: $version,
                        previous: $previous,
                    },
                    &mut s.$field,
                )?;
            };
        }
        instances!(visit);
        Ok(())
    }
}

#[test]
fn board_layouts_are_locked() {
    file::assert_locked_layout(Board::CHUNK, 1, file::layout::<RegistersV1>());
    macro_rules! check {
        ($field:ident,$ty:ty,$path:expr,$tag:expr,$version:expr,$previous:expr) => {
            file::assert_locked_layout($tag, $version, file::layout::<$ty>());
        };
    }
    instances!(check);
}
