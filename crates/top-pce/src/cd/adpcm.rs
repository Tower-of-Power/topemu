// SPDX-License-Identifier: MPL-2.0
//! MSM5205 playback and 64 KiB sample RAM. See the register map in `cd.rs`
//! and the slot, decoder and DMA contracts in `audio.rs` (§8–9, U-1668–1669).

use top_state::{MemBlock, MemClass, MemId, Pod};
use top_time::PceTimebase as Grid;

use super::Drive;

pub const PATH: [u8; 4] = *b"ADPC";
pub const CHUNK: [u8; 4] = *b"PCAD";
pub const RAM: MemId = MemId { path: PATH, key: 1 };
const LEN: usize = 0x1_0000;
const LENGTH_MASK: u32 = 0x1_ffff;
const RESET: u8 = 0x80;
const STOP_AT_END: u8 = 0x40;
const PLAY: u8 = 0x20;
const LOAD_LENGTH: u8 = 0x10;
const HALF: u8 = 4;
const END: u8 = 8;
const MIDPOINT: u16 = 2048;
const BASE_PERIOD: u64 = Grid::ADPCM_UNIT;
const SERVICE: u64 = Grid::CD_SERVICE;
const RAM_CYCLE: u64 = 72 * Grid::MASTER;
const STEPS: [i16; 49] = [
    16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130,
    143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796,
    876, 963, 1060, 1166, 1282, 1411, 1552,
];
const INDEX_DELTA: [i8; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

/// Live ADPCM registers, decoder and pending transfers. Deadlines are on the
/// PCE reference grid. A set `phase_at` marks an active playback clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct AdpcmView {
    #[id(1)]
    pub address: u16,
    #[id(2)]
    pub read_pointer: u16,
    #[id(3)]
    pub write_pointer: u16,
    #[id(4)]
    pub length: u32,
    #[id(5)]
    pub control: u8,
    #[id(6)]
    pub rate: u8,
    /// Effective divider minus one. Its power-on value is zero.
    #[id(7)]
    pub divider_minus_one: u8,
    #[id(8)]
    pub flags: u8,
    #[id(9)]
    pub playing: bool,
    #[id(10)]
    pub low_nibble: bool,
    /// Signed predictor relative to the 12-bit midpoint.
    #[id(11)]
    pub predictor: i16,
    #[id(12)]
    pub step_index: u8,
    #[id(13)]
    pub read_buffer: u8,
    #[id(14)]
    pub write_buffer: u8,
    #[id(15)]
    pub read_at: Option<u64>,
    #[id(16)]
    pub write_at: Option<u64>,
    #[id(17)]
    pub dma_control: u8,
    #[id(18)]
    pub dma_at: Option<u64>,
    #[id(19)]
    pub phase_at: Option<u64>,
    #[id(20)]
    pub phase: u64,
}

impl Default for AdpcmView {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl AdpcmView {
    /// ADPCM stopped (board note 16). The `$180D` reset bit gives the same
    /// values for the state it clears (`audio.rs` section 8).
    const POWER_ON: Self = Self {
        // Address, pointers, length and the half and end flags are clear.
        address: 0,
        read_pointer: 0,
        write_pointer: 0,
        length: 0,
        flags: 0,
        // No control bit is set and nothing plays. The first nibble is high.
        control: 0,
        playing: false,
        low_nibble: false,
        phase_at: None,
        phase: 0,
        // Rate reads back zero, but the period is 32 kHz until the first rate
        // write (U-1668).
        rate: 0,
        divider_minus_one: 0,
        // The decoder starts at the midpoint with the smallest step.
        predictor: 0,
        step_index: 0,
        // The buffers' cold contents are not known. Zero is the deterministic
        // board baseline (U-1650).
        read_buffer: 0,
        write_buffer: 0,
        // No CPU access or DMA is pending.
        read_at: None,
        write_at: None,
        dma_control: 0,
        dma_at: None,
    };

    pub fn valid(&self, cut: u64) -> bool {
        self.length <= LENGTH_MASK
            && self.flags & !(HALF | END) == 0
            && self.divider_minus_one < 16
            && (self.divider_minus_one == 15 - (self.rate & 15)
                || self.divider_minus_one == 0 && self.rate == 0)
            && self.step_index <= 48
            && (-2048..=2047).contains(&self.predictor)
            && self.phase < 16 * BASE_PERIOD
            && self
                .phase_at
                .is_none_or(|at| at <= cut && at % SERVICE == 0)
            && (!self.playing || self.phase_at.is_some())
            && self.dma_at.is_none_or(|at| {
                self.dma_control & 3 != 0
                    && at >= cut
                    && at % SERVICE == 0
                    && at - cut <= 21 * SERVICE
            })
            && [self.next_sample(), self.read_at, self.write_at]
                .into_iter()
                .flatten()
                .all(|at| at >= cut)
            && self
                .read_at
                .is_none_or(|at| at % RAM_CYCLE == 54 * Grid::MASTER)
            && self.write_at.is_none_or(|at| {
                matches!(at % RAM_CYCLE / Grid::MASTER, 18 | 36) && at % Grid::MASTER == 0
            })
    }

    const fn period(&self) -> u64 {
        BASE_PERIOD * (self.divider_minus_one as u64 + 1)
    }

    // Between nibble edges the service ticks only add credit. Catch that
    // credit up before changing the divider, even if the old edge was far away.
    fn next_sample(&self) -> Option<u64> {
        self.phase_at.map(|at| {
            at + self
                .period()
                .saturating_sub(self.phase)
                .max(1)
                .div_ceil(SERVICE)
                * SERVICE
        })
    }

    fn rephase(&mut self, at: u64) {
        if let Some(start) = self.phase_at {
            let edge = at / SERVICE * SERVICE;
            self.phase += edge - start;
            self.phase_at = Some(edge);
        }
    }

    fn length_latch(&mut self) {
        if self.control & LOAD_LENGTH != 0 {
            self.length = u32::from(self.address);
            self.flags &= !END;
        }
    }

    fn flag(&mut self, bit: u8, high: bool) {
        self.flags = (self.flags & !bit) | if high { bit } else { 0 };
    }

    fn reset_decoder(&mut self) {
        self.predictor = 0;
        self.step_index = 0;
    }

    fn control(&mut self, value: u8, at: u64) {
        let rising = value & !self.control;
        self.control = value;
        if value & RESET != 0 {
            self.address = 0;
            self.read_pointer = 0;
            self.write_pointer = 0;
            self.length = 0;
            self.read_at = None;
            self.write_at = None;
            self.low_nibble = false;
            self.flags = 0;
            self.reset_decoder();
        } else {
            if rising & 2 != 0 {
                self.write_pointer = self.address.wrapping_sub(u16::from(value & 1 == 0));
            }
            if rising & 8 != 0 {
                self.read_pointer = self.address.wrapping_sub(u16::from(value & 4 == 0));
            }
            self.length_latch();
        }
        if value & PLAY != 0 && self.phase_at.is_none() {
            self.phase_at = Some(at / SERVICE * SERVICE);
        }
    }

    fn decode(&mut self, nibble: u8) -> u16 {
        let magnitude = nibble & 7;
        let step = STEPS[usize::from(self.step_index)];
        let delta = step / 8
            + step * i16::from(magnitude >> 2)
            + (step / 2) * i16::from((magnitude >> 1) & 1)
            + (step / 4) * i16::from(magnitude & 1);
        let signed = if nibble & 8 == 0 { delta } else { -delta };
        self.predictor = ((self.predictor + signed + 2048) & 0x0fff) - 2048;
        self.step_index = self
            .step_index
            .saturating_add_signed(INDEX_DELTA[usize::from(magnitude)])
            .min(48);
        (self.predictor + 2048).unsigned_abs()
    }
}

pub struct Adpcm {
    pub state: AdpcmView,
    pub ram: MemBlock,
    /// Address and nibble the last service decoded, for passive capture.
    /// Derived, not state.
    pub consumed: Option<(u16, u8)>,
}

impl Adpcm {
    pub fn new() -> Self {
        Self {
            state: AdpcmView::default(),
            ram: MemBlock::new(RAM, MemClass::Volatile, LEN),
            consumed: None,
        }
    }

    pub const fn peek(&self, port: u8) -> u8 {
        let s = &self.state;
        match port {
            10 => s.read_buffer,
            11 => s.dma_control,
            12 => {
                (s.read_at.is_some() as u8) << 7
                    | (s.playing as u8) << 3
                    | (s.write_at.is_some() as u8) << 2
                    | (s.flags & END) >> 3
            }
            13 => s.control,
            14 => s.rate,
            _ => 0,
        }
    }

    pub fn read(&mut self, at: u64) -> u8 {
        self.state.read_at = Some(slot(at, 54));
        self.state.read_buffer
    }

    pub fn write(&mut self, port: u8, value: u8, at: u64, drive: &Drive) {
        let s = &mut self.state;
        match port {
            8 | 9 => {
                let mut bytes = s.address.to_le_bytes();
                bytes[usize::from(port - 8)] = value;
                s.address = u16::from_le_bytes(bytes);
                s.length_latch();
            }
            10 => self.queue_write(at, value),
            11 => {
                s.dma_control = if drive.pending_data().is_empty() {
                    value & !1
                } else {
                    value
                }
            }
            13 => s.control(value, at),
            14 => {
                s.rephase(at);
                s.rate = value;
                s.divider_minus_one = 15 - (value & 15);
            }
            _ => {}
        }
    }

    fn queue_write(&mut self, at: u64, value: u8) {
        self.state.write_buffer = value;
        self.state.write_at = Some(slot(at, 18).min(slot(at, 36)));
    }

    pub fn next_edge(&self) -> Option<u64> {
        [
            self.state.next_sample(),
            self.state.read_at,
            self.state.write_at,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn service(&mut self, at: u64) -> Option<u16> {
        self.consumed = None;
        let sample = (self.state.next_sample() == Some(at)).then(|| self.sample(at));
        let s = &mut self.state;
        if s.read_at == Some(at) {
            s.read_at = None;
            s.read_buffer = self.ram.bytes()[usize::from(s.read_pointer)];
            s.read_pointer = s.read_pointer.wrapping_add(1);
            if s.control & LOAD_LENGTH == 0 {
                if s.length == 0 {
                    s.flag(END, true);
                    s.flag(HALF, false);
                } else {
                    s.length -= 1;
                    s.flag(HALF, s.length < 0x8000);
                }
            }
        }
        if s.write_at == Some(at) {
            s.write_at = None;
            assert!(
                self.ram
                    .write(usize::from(s.write_pointer), &[s.write_buffer])
            );
            s.write_pointer = s.write_pointer.wrapping_add(1);
            s.flag(HALF, s.length < 0x8000);
            if s.length == 0 {
                s.flag(END, true);
            }
            if s.control & LOAD_LENGTH == 0 {
                s.length = (s.length + 1) & LENGTH_MASK;
            }
        }
        sample
    }

    fn sample(&mut self, at: u64) -> u16 {
        let s = &mut self.state;
        s.rephase(at);
        s.phase -= s.period();
        let requested = s.control & PLAY != 0;
        if s.control & RESET != 0 {
            s.playing = requested;
            if !requested {
                s.phase_at = None;
            }
            return MIDPOINT;
        }
        if !requested || (s.control & STOP_AT_END != 0 && s.length == 0) {
            s.playing = false;
            s.phase_at = None;
            return MIDPOINT;
        }
        if !s.playing {
            s.reset_decoder();
            s.playing = true;
        }
        let byte = self.ram.bytes()[usize::from(s.read_pointer)];
        let nibble = if s.low_nibble { byte & 15 } else { byte >> 4 };
        self.consumed = Some((s.read_pointer, nibble));
        let sample = s.decode(nibble);
        if s.low_nibble {
            s.read_pointer = s.read_pointer.wrapping_add(1);
            s.length = s.length.wrapping_sub(1) & LENGTH_MASK;
        }
        s.low_nibble = !s.low_nibble;
        s.flag(HALF, s.length <= 0x8000);
        if s.length == 0 {
            s.flag(END, true);
        }
        if s.control & LOAD_LENGTH != 0 {
            s.length = u32::from(s.address);
        }
        sample
    }

    pub fn sync_dma(&mut self, drive: &Drive, at: u64) {
        let s = &mut self.state;
        let requested = drive.data_requested();
        if !requested && drive.pending_data().is_empty() {
            s.dma_control &= !1;
        }
        if requested && s.dma_control & 3 != 0 {
            s.dma_at
                .get_or_insert_with(|| at.div_ceil(SERVICE) * SERVICE + 20 * SERVICE);
        } else {
            s.dma_at = None;
        }
    }

    pub fn service_dma(&mut self, drive: &mut Drive, at: u64) {
        self.sync_dma(drive, at);
        if self.state.dma_at != Some(at) {
            return;
        }
        if self.state.write_at.is_some() {
            self.state.dma_at = Some(at + SERVICE);
            return;
        }
        self.queue_write(at, drive.read(8, at));
        self.state.dma_at = None;
        if drive.pending_data().is_empty() {
            self.state.dma_control &= !1;
        }
    }
}

fn slot(at: u64, phase: u64) -> u64 {
    let candidate = at / RAM_CYCLE * RAM_CYCLE + phase * Grid::MASTER;
    if candidate > at {
        candidate
    } else {
        candidate + RAM_CYCLE
    }
}
