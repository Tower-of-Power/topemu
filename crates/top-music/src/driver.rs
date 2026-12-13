// SPDX-License-Identifier: MPL-2.0
//! Typed records for firmware/md-sound/player.s. Times use the Exact-table
//! schedule in docs/specs/music/topsound-driver.md.
//!
//! Each slot's effect offsets (Z80 T) are listed here and defined in [`timing`].
//!
//! | Mode | Length | DAC byte | YM address / data | DAC restore | PSG |
//! |---|---:|---:|---:|---:|---:|
//! | Plain | 121 | — | 60 / 87 | — | 79 |
//! | DAC | 315 | 29 | 125 / 152 | 252 | 118 |
//!
//! The cartridge packer inserts tag 5 (bank) and tag 7 (loop target)
//! in the final slot where needed. Neither changes the projected writes.
//! See firmware/md-sound/player.s for the slot paths and bank controls.
use crate::RenderProfile;
use top_sound_rig::{DuplicateEvent, EventLog, MdWrite, Opn2Part, TimedWrite};

pub mod timing;

pub use timing::DAC_SLOT as DAC_T;
use timing::{
    DAC_DATA, DAC_FM, DAC_PSG, DAC_RESELECT, DAC_SLOT, FIRST_SLOT, FM_DATA, MCLK_PER_T, PLAIN_FM,
    PLAIN_PSG, PLAIN_SLOT,
};

const REF_TICKS_PER_Z80_T: u64 = MCLK_PER_T * 3;
pub const DAC_TAIL: usize = 16;
pub const STOP: [u8; 2] = [0, 0];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Write {
    Fm { part: Opn2Part, reg: u8, value: u8 },
    Psg(u8),
    Idle,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DacSlot {
    pub pcm: u8,
    pub companion: Write,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Tick {
    Plain(Vec<Write>),
    Dac(Vec<DacSlot>),
}

impl Tick {
    /// Append the unbanked driver record. A plain empty tick takes one idle slot.
    ///
    /// # Panics
    /// Panics if a caller constructs a tick with more than 65,535 slots or zero DAC slots.
    pub fn encode(&self, out: &mut Vec<u8>) {
        let count = match self {
            Self::Plain(writes) => writes.len().max(1),
            Self::Dac(slots) => slots.len(),
        };
        assert_ne!(count, 0);
        out.extend(
            u16::try_from(count)
                .expect("16-bit slot count")
                .to_le_bytes(),
        );
        match self {
            Self::Plain(writes) if writes.is_empty() => out.push(6),
            Self::Plain(writes) => writes.iter().for_each(|write| write.encode(out)),
            Self::Dac(slots) => {
                for slot in slots {
                    out.push(slot.pcm);
                    slot.companion.encode(out);
                }
            }
        }
    }
}

impl Write {
    fn encode(self, out: &mut Vec<u8>) {
        match self {
            Self::Fm { part, reg, value } => {
                out.extend([if part == Opn2Part::A { 0 } else { 2 }, reg, value]);
            }
            Self::Psg(value) => out.extend([4, value]),
            Self::Idle => out.push(6),
        }
    }
}

#[derive(Debug)]
pub struct DriverStream {
    pub(crate) profile: RenderProfile,
    pub(crate) dac: bool,
    pub(crate) ticks: Vec<Tick>,
    pub(crate) loop_tick: Option<usize>,
}

impl DriverStream {
    #[must_use]
    pub fn ticks(&self) -> &[Tick] {
        &self.ticks
    }

    /// Nominal slots per field for the selected schedule, before host reserve.
    #[must_use]
    pub const fn slot_capacity(&self) -> usize {
        capacity(self.profile, self.dac)
    }

    /// The DAC player selects $2A in setup with DAC output disabled.
    #[must_use]
    pub const fn uses_dac(&self) -> bool {
        self.dac
    }

    #[must_use]
    pub const fn loop_tick(&self) -> Option<usize> {
        self.loop_tick
    }

    #[must_use]
    pub fn end_time(&self) -> u64 {
        self.ticks.len() as u64 * self.profile.field_mclk() * 3
    }

    /// Project the setup latch and all song-time strobes onto the rig clock.
    ///
    /// # Errors
    /// Returns an error if two projections have the same ordering key.
    pub fn event_log(&self) -> Result<EventLog, DuplicateEvent> {
        let mut events = Vec::new();
        if self.dac {
            events.push(TimedWrite {
                tick: 0,
                seq: 0,
                write: address(Opn2Part::A, 0x2a),
            });
        }
        for (index, record) in self.ticks.iter().enumerate() {
            let epoch = index as u64 * self.profile.field_mclk() * 3;
            let mut emit = |t, write| {
                events.push(TimedWrite {
                    tick: epoch + t * REF_TICKS_PER_Z80_T,
                    seq: events.len() as u64,
                    write,
                });
            };
            match record {
                Tick::Plain(writes) => {
                    for (slot, &write) in writes.iter().enumerate() {
                        project(
                            FIRST_SLOT + slot as u64 * PLAIN_SLOT,
                            write,
                            false,
                            &mut emit,
                        );
                    }
                }
                Tick::Dac(slots) => {
                    for (slot, record) in slots.iter().enumerate() {
                        let t = FIRST_SLOT + slot as u64 * DAC_SLOT;
                        emit(
                            t + DAC_DATA,
                            MdWrite::Opn2Data {
                                part: Opn2Part::A,
                                value: record.pcm,
                            },
                        );
                        project(t, record.companion, true, &mut emit);
                    }
                }
            }
        }
        EventLog::new(events)
    }
}

fn address(part: Opn2Part, reg: u8) -> MdWrite {
    MdWrite::Opn2Address { part, reg }
}

fn project(t: u64, write: Write, dac: bool, emit: &mut impl FnMut(u64, MdWrite)) {
    match write {
        Write::Fm { part, reg, value } => {
            let fm = t + if dac { DAC_FM } else { PLAIN_FM };
            emit(fm, address(part, reg));
            emit(fm + FM_DATA, MdWrite::Opn2Data { part, value });
            if dac {
                emit(t + DAC_RESELECT, address(Opn2Part::A, 0x2a));
            }
        }
        Write::Psg(value) => emit(
            t + if dac { DAC_PSG } else { PLAIN_PSG },
            MdWrite::PsgWrite { value },
        ),
        Write::Idle => {}
    }
}

pub(crate) const fn capacity(profile: RenderProfile, dac: bool) -> usize {
    match (profile, dac) {
        (RenderProfile::Ntsc, false) => 492,
        (RenderProfile::Pal, false) => 588,
        (RenderProfile::Ntsc, true) => 189,
        (RenderProfile::Pal, true) => 226,
        _ => 0,
    }
}
