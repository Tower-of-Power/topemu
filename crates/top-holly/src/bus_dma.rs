// SPDX-License-Identifier: MPL-2.0
//! # DMA of the G1, G2 and graphics interfaces
//!
//! ## Overview
//!
//! Holly has six DMA channels that move data between memory and a device
//! without the processor: one for the GD-ROM drive (G1), four for the sound
//! chip and the expansion devices (G2), and one for the registers and the
//! memory of the graphics core. All have the same registers. [`BusDma`] holds
//! them and says which 32 bytes to move next; the owner moves them and keeps
//! the time.
//!
//! ## Register map
//!
//! Offsets from [`BASE`]. The GD-ROM channel is at `000`, the G2 channels at
//! `400`, `420`, `440` and `460` (sound chip, external 1, external 2,
//! development port), and the graphics channel at `800`.
//!
//! | Offset in a channel | Name in the sound channel | Function |
//! |---|---|---|
//! | `00` | `SB_ADSTAG` | device address; the GD-ROM channel has none |
//! | `04` | `SB_ADSTAR` | memory address |
//! | `08` | `SB_ADLEN` | bytes, 0 is the maximum; G2 bit 31: disable at the end |
//! | `0C` | `SB_ADDIR` | 0: memory to device, 1: device to memory |
//! | `10` | `SB_ADTSEL` | start by an interrupt: G2 bit 1, graphics bit 0. G2 bit 0: the request line gates the transfer, G2 bit 2: suspend works |
//! | `14` | `SB_ADEN` | enable; 0 stops a transfer |
//! | `18` | `SB_ADST` | start, busy |
//! | `1C` | `SB_ADSUSP` | G2 only. Bit 0: suspend. Reads: bit 4 stopped, bit 5 device requests |
//!
//! | Offset | Name | Function |
//! |---|---|---|
//! | `0B8`, `4BC`, `880` | `SB_GDAPRO`, `SB_G2APRO`, `SB_PDAPRO` | allowed main memory, first and last MiB; the high half is a key |
//! | `0F4`, `0F8` | `SB_GDSTARD`, `SB_GDLEND` | memory address now, bytes moved |
//! | `480` | `SB_G2ID` | version of the G2 block, read only |
//! | `490`, `494` | `SB_G2DSTO`, `SB_G2TRTO` | time-outs of the G2 bus |
//! | `498`, `49C` | `SB_G2MDMTO`, `SB_G2MDMW` | time-out and wait of the modem |
//! | `4C0`, `4C4`, `4C8` | `SB_ADSTAGD`, `SB_ADSTARD`, `SB_ADLEND` | device address, memory address and bytes left; every `10` for the next channel |
//! | `8F0`, `8F4`, `8F8` | `SB_PDSTAPD`, `SB_PDSTARD`, `SB_PDLEND` | the same for the graphics channel |
//!
//! `SB_PDTNRM`, `SB_PDTEXT`, `SB_G2DTNRM` and `SB_G2DTEXT` of the system block
//! choose the interrupts that start a transfer; see [`BusDma::read_select`].
//! (all official \[1] §8.4.1.3 to §8.4.1.5, confidence high; the names of the
//! last three graphics registers are from memory, confidence medium)
//!
//! ## Behaviour and quirks
//!
//! 1. **When the settings count.** The G2 channels take them while the channel
//!    is disabled. The other two take them at the start. (official \[1]
//!    §2.6.3, §2.6.6 and §2.6.9, confidence high)
//! 2. **Addresses.** An address outside the documented areas, or main memory
//!    outside the allowed range, raises the "illegal address" error and
//!    nothing starts. G2 checks when the channel is enabled and at the start,
//!    the other two when the address is written and at the start. (official
//!    \[1] §2.6.3 and §4.2, confidence high)
//! 3. **Overrun.** A transfer that leaves the allowed main memory stops with
//!    the "overrun" error. (official \[1], confidence high)
//! 4. **After an error** the GD-ROM and graphics channels are disabled.
//!    (official \[1] §2.6.3 for the GD-ROM, confidence high; inferred for the
//!    graphics channel)
//! 5. **Protection** changes only with the right key, and allows nothing after
//!    a reset. It covers addresses `0C000000` to `0FFFFFFF`. (official \[1],
//!    confidence high)
//! 6. **Request line.** With G2 trigger bit 0 set, a transfer waits while the
//!    device does not request. The line starts as requesting. (official \[1]
//!    for the bit, confidence high; the idle level is inferred, U-5244)
//! 7. **Suspend** pauses a transfer, which goes on when the bit is cleared.
//!    (provisional, U-5244)
//!
//! ## Known unknowns
//!
//! U-5244: the time of a transfer and the points marked above.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*, 2
//!    September 1999: §2.6 (DMA procedures), §4.2 (G2 bus), §8.4.1.3 to
//!    §8.4.1.5 (registers).

use top_state::Pod;

use crate::sb::{self, Interrupts, error, normal};

/// Physical address of the first register.
pub const BASE: u32 = 0x005F_7400;
/// Bytes that one step moves.
pub const UNIT: u32 = 32;

/// The version of the G2 block in a retail console. (official \[1])
const G2_VERSION: u32 = 0x12;
/// Channels.
const CHANNELS: usize = 6;
/// Protection that allows nothing.
const CLOSED: u32 = 0x7F00;
/// The two addresses of a protection register.
const PROTECTION_MASK: u32 = 0x7F7F;
/// G2 length bit: the channel is disabled at the end.
const DISABLE_AT_END: u32 = 1 << 31;
/// G2 trigger bits.
const BY_REQUEST: u32 = 1;
const BY_INTERRUPT: u32 = 1 << 1;
const CAN_SUSPEND: u32 = 1 << 2;

/// Registers of a channel, as offsets in its block.
const DEVICE: u32 = 0x00;
const MEMORY: u32 = 0x04;
const LENGTH: u32 = 0x08;
const DIRECTION: u32 = 0x0C;
const TRIGGER: u32 = 0x10;
const ENABLE: u32 = 0x14;
const START: u32 = 0x18;
const SUSPEND: u32 = 0x1C;

/// First and last address of some areas.
type Areas = &'static [(u32, u32)];

/// The six channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    /// The GD-ROM drive.
    Drive = 0,
    /// The sound chip.
    Sound = 1,
    /// First expansion device.
    External1 = 2,
    /// Second expansion device.
    External2 = 3,
    /// Development port.
    Debug = 4,
    /// Registers and memory of the graphics core.
    Graphics = 5,
}

impl Channel {
    /// All of them, in the order of their numbers.
    pub const ALL: [Self; CHANNELS] = [
        Self::Drive,
        Self::Sound,
        Self::External1,
        Self::External2,
        Self::Debug,
        Self::Graphics,
    ];

    /// The four channels of the G2 bus.
    const G2: [Self; 4] = [Self::Sound, Self::External1, Self::External2, Self::Debug];

    /// The channel and the register at `offset`, if a channel is there.
    const fn at(offset: u32) -> Option<(Self, u32)> {
        let channel = match offset & !0x1F {
            0x000 => Self::Drive,
            0x400 => Self::Sound,
            0x420 => Self::External1,
            0x440 => Self::External2,
            0x460 => Self::Debug,
            0x800 => Self::Graphics,
            _ => return None,
        };
        Some((channel, offset & 0x1F))
    }

    const fn on_g2(self) -> bool {
        !matches!(self, Self::Drive | Self::Graphics)
    }

    /// Which protection register covers the channel.
    const fn guard(self) -> usize {
        match self {
            Self::Drive => 0,
            Self::Graphics => 2,
            _ => 1,
        }
    }

    /// Interrupt bits: end of the transfer, illegal address, overrun.
    const fn interrupts(self) -> [u32; 3] {
        match self {
            Self::Drive => [
                normal::GD_DMA_DONE,
                error::G1_ILLEGAL_ADDRESS,
                error::G1_GD_DMA_OVERRUN,
            ],
            Self::Graphics => [
                normal::PVR_DMA_DONE,
                error::PVR_ILLEGAL_ADDRESS,
                error::PVR_DMA_OVERRUN,
            ],
            _ => {
                let number = self as u32 - Self::Sound as u32;
                [
                    normal::AICA_DMA_DONE + number,
                    error::G2_ILLEGAL_ADDRESS_FIRST + number,
                    error::G2_DMA_OVERRUN_FIRST + number,
                ]
            }
        }
    }

    /// Bits that the address registers keep.
    const fn address_mask(self) -> u32 {
        match self {
            Self::Graphics => 0x0FFF_FFE0,
            _ => 0x1FFF_FFE0,
        }
    }

    /// Bits of the length register that count bytes.
    const fn length_mask(self) -> u32 {
        match self {
            Self::Graphics => 0x00FF_FFE0,
            _ => 0x01FF_FFE0,
        }
    }

    /// The device areas that the channel reaches.
    const fn devices(self) -> Areas {
        match self {
            Self::Drive => &[(0, u32::MAX)],
            Self::Sound => &[
                (0x0070_0000, 0x0070_7FFF),
                (0x0080_0000, 0x009F_FFFF),
                (0x0270_0000, 0x02FF_FFFF),
            ],
            Self::Graphics => &[
                (0x005F_8000, 0x005F_9FFF),
                (0x025F_8000, 0x025F_9FFF),
                (0x0400_0000, 0x047F_FFFF),
                (0x0500_0000, 0x057F_FFFF),
                (0x0600_0000, 0x067F_FFFF),
                (0x0700_0000, 0x077F_FFFF),
            ],
            _ => &[
                (0x0100_0000, 0x01FF_FFFF),
                (0x0300_0000, 0x03FF_FFFF),
                (0x1400_0000, 0x17FF_FFFF),
            ],
        }
    }

    /// The memory areas that the channel reaches besides main memory.
    const fn memories(self) -> Areas {
        match self {
            Self::Graphics => &[],
            Self::Drive => &[
                (0x0070_0000, 0x0070_7FFF),
                (0x0080_0000, 0x009F_FFFF),
                (0x0100_0000, 0x01FF_FFFF),
                (0x0270_0000, 0x03FF_FFFF),
                (0x0400_0000, 0x047F_FFFF),
                (0x0500_0000, 0x057F_FFFF),
                (0x0600_0000, 0x067F_FFFF),
                (0x0700_0000, 0x077F_FFFF),
                (0x1400_0000, 0x17FF_FFFF),
            ],
            _ => &[(0x0400_0000, 0x05FF_FFFF)],
        }
    }
}

/// The 32 bytes that a channel moves next.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Move {
    /// Physical address at the device; 0 for the GD-ROM drive, which sends
    /// its data in order.
    pub device: u32,
    /// Physical address in memory.
    pub memory: u32,
    /// From the device to the memory.
    pub to_memory: bool,
}

/// The settings of a channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Settings {
    #[id(1)]
    device: u32,
    #[id(2)]
    memory: u32,
    #[id(3)]
    length: u32,
    #[id(4)]
    direction: u32,
    #[id(5)]
    trigger: u32,
}

impl Settings {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            device: 0,
            memory: 0,
            length: 0,
            direction: 0,
            trigger: 0,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self::blank()
    }
}

/// One channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct State {
    /// The registers, as written.
    #[id(1)]
    set: Settings,
    /// The settings that count (quirk 1).
    #[id(2)]
    used: Settings,
    #[id(3)]
    enabled: bool,
    #[id(4)]
    busy: bool,
    /// The device holds its request line back (quirk 6).
    #[id(5)]
    waits: bool,
    #[id(6)]
    suspend: u32,
    /// Bytes moved since the start.
    #[id(7)]
    moved: u32,
}

impl State {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            set: Settings::blank(),
            used: Settings::blank(),
            enabled: false,
            busy: false,
            waits: false,
            suspend: 0,
            moved: 0,
        }
    }
}

impl Default for State {
    fn default() -> Self {
        Self::blank()
    }
}

/// The registers and the state of all channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BusDma {
    #[id(1)]
    channels: [State; CHANNELS],
    /// Allowed main memory of G1, G2 and the graphics channel.
    #[id(2)]
    allowed: [u32; 3],
    /// Interrupts that start the graphics channel: normal, external.
    #[id(3)]
    graphics_select: [u32; 2],
    /// Interrupts that start the G2 channels: normal, external.
    #[id(4)]
    g2_select: [u32; 2],
    /// `SB_G2DSTO`, `SB_G2TRTO`, `SB_G2MDMTO`, `SB_G2MDMW`.
    #[id(5)]
    g2_waits: [u32; 4],
}

impl Default for BusDma {
    /// After a reset. The address and length registers have no documented
    /// reset value; they are clear here.
    fn default() -> Self {
        Self {
            channels: [State::default(); CHANNELS],
            allowed: [CLOSED; 3],
            graphics_select: [0; 2],
            g2_select: [0; 2],
            g2_waits: [0x3FF, 0x3FF, 0, 0],
        }
    }
}

impl BusDma {
    /// Whether every running transfer has bytes left. A saved state is
    /// checked with it.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        Channel::ALL
            .into_iter()
            .zip(&self.channels)
            .all(|(channel, state)| !state.busy || state.moved < bytes(channel, state.used.length))
    }

    /// Reads the register at `offset`. `None` when this block has none there
    /// or it is write only.
    #[must_use]
    pub fn read(&self, offset: u32) -> Option<u32> {
        if let Some((channel, register)) = Channel::at(offset) {
            return self.read_channel(channel, register);
        }
        Some(match offset {
            0x0F4 => self.memory_now(Channel::Drive),
            0x0F8 => self.channels[Channel::Drive as usize].moved & Channel::Drive.length_mask(),
            0x480 => G2_VERSION,
            0x490..=0x49F => self.g2_waits[((offset - 0x490) / 4) as usize],
            0x4C0..=0x4FF => {
                let channel = Channel::G2[((offset - 0x4C0) / 0x10) as usize];
                return self.read_counter(channel, offset & 0xF);
            }
            0x8F0..=0x8FF => return self.read_counter(Channel::Graphics, offset & 0xF),
            _ => return None,
        })
    }

    fn read_channel(&self, channel: Channel, register: u32) -> Option<u32> {
        let state = &self.channels[channel as usize];
        let known = match channel {
            Channel::Drive => !matches!(register, DEVICE | TRIGGER | SUSPEND),
            Channel::Graphics => register != SUSPEND,
            _ => true,
        };
        if !known {
            return None;
        }
        Some(match register {
            DEVICE => state.set.device,
            MEMORY => state.set.memory,
            LENGTH => state.set.length,
            DIRECTION => state.set.direction,
            TRIGGER => state.set.trigger,
            ENABLE => u32::from(state.enabled),
            START => u32::from(state.busy),
            SUSPEND if state.used.trigger & CAN_SUSPEND != 0 => {
                let stopped = !state.busy || state.suspend & 1 != 0;
                (u32::from(stopped) << 4) | (u32::from(!state.waits) << 5)
            }
            SUSPEND => 0,
            _ => return None,
        })
    }

    fn read_counter(&self, channel: Channel, register: u32) -> Option<u32> {
        let state = &self.channels[channel as usize];
        Some(match register {
            0x0 => state.used.device.wrapping_add(state.moved) & channel.address_mask(),
            0x4 => self.memory_now(channel),
            // Back to the whole length when nothing runs.
            0x8 if !state.busy => state.used.length & channel.length_mask(),
            0x8 => (bytes(channel, state.used.length) - state.moved) & channel.length_mask(),
            _ => return None,
        })
    }

    fn memory_now(&self, channel: Channel) -> u32 {
        let state = &self.channels[channel as usize];
        state.used.memory.wrapping_add(state.moved) & channel.address_mask()
    }

    /// Applies a program write. Unknown offsets ignore it.
    pub fn write(&mut self, offset: u32, value: u32, irq: &mut Interrupts) {
        if let Some((channel, register)) = Channel::at(offset) {
            self.write_channel(channel, register, value, irq);
            return;
        }
        match (offset, value >> 16) {
            (0x0B8, 0x8843) => self.allowed[0] = value & PROTECTION_MASK,
            (0x4BC, 0x4659) => self.allowed[1] = value & PROTECTION_MASK,
            (0x880, 0x6702) => self.allowed[2] = value & PROTECTION_MASK,
            (0x490, _) => self.g2_waits[0] = value & 0xFFF,
            (0x494, _) => self.g2_waits[1] = value & 0xFFF,
            (0x498, _) => self.g2_waits[2] = value & 0xFF,
            (0x49C, _) => self.g2_waits[3] = value & 0xFF,
            _ => {}
        }
    }

    fn write_channel(&mut self, channel: Channel, register: u32, value: u32, irq: &mut Interrupts) {
        let bit = value & 1 != 0;
        let state = &mut self.channels[channel as usize];
        match register {
            DEVICE if channel != Channel::Drive => {
                let address = value & channel.address_mask();
                state.set.device = address;
                let legal = channel.on_g2() || inside(channel.devices(), address);
                Self::check(channel, legal, irq);
            }
            MEMORY => {
                let address = value & channel.address_mask();
                state.set.memory = address;
                let legal = channel.on_g2() || self.memory_legal(channel, address);
                Self::check(channel, legal, irq);
            }
            LENGTH if channel.on_g2() => {
                state.set.length = value & (channel.length_mask() | DISABLE_AT_END);
            }
            LENGTH => state.set.length = value & channel.length_mask(),
            DIRECTION => state.set.direction = value & 1,
            TRIGGER if channel.on_g2() => state.set.trigger = value & 7,
            TRIGGER if channel == Channel::Graphics => state.set.trigger = value & 1,
            ENABLE => {
                let starts = bit && !state.enabled;
                state.enabled = bit;
                state.busy &= bit;
                if channel.on_g2() && starts {
                    state.used = state.set;
                    self.legal(channel, irq);
                }
            }
            START if bit && state.enabled && !state.busy && state.by_processor(channel) => {
                self.start(channel, irq);
            }
            SUSPEND if channel.on_g2() => state.suspend = value & 3,
            _ => {}
        }
    }

    /// Raises the error of an illegal address when `legal` is false.
    fn check(channel: Channel, legal: bool, irq: &mut Interrupts) {
        let [_, illegal, _] = channel.interrupts();
        if !legal {
            irq.raise_error(illegal);
        }
    }

    /// Whether the memory address is allowed (quirk 2).
    fn memory_legal(&self, channel: Channel, address: u32) -> bool {
        if is_main(address) {
            self.allows(channel, address)
        } else {
            inside(channel.memories(), address)
        }
    }

    /// Whether the protection allows an address of main memory (quirk 5).
    fn allows(&self, channel: Channel, address: u32) -> bool {
        let range = self.allowed[channel.guard()];
        ((range >> 8)..=(range & 0x7F)).contains(&((address >> 20) & 0x7F))
    }

    /// Looks at both addresses that count. True when they are allowed.
    fn legal(&self, channel: Channel, irq: &mut Interrupts) -> bool {
        let used = self.channels[channel as usize].used;
        let legal =
            inside(channel.devices(), used.device) && self.memory_legal(channel, used.memory);
        Self::check(channel, legal, irq);
        legal
    }

    fn start(&mut self, channel: Channel, irq: &mut Interrupts) {
        let state = &mut self.channels[channel as usize];
        if !channel.on_g2() {
            state.used = state.set;
        }
        state.moved = 0;
        state.busy = true;
        if !self.legal(channel, irq) {
            self.fail(channel);
        }
    }

    /// Stops a channel after an error (quirk 4).
    fn fail(&mut self, channel: Channel) {
        let state = &mut self.channels[channel as usize];
        state.busy = false;
        state.enabled &= channel.on_g2();
    }

    /// Whether a transfer of `channel` runs or waits. The boot ROM and the
    /// flash ROM cannot be read while the GD-ROM channel is busy.
    #[must_use]
    pub const fn busy(&self, channel: Channel) -> bool {
        self.channels[channel as usize].busy
    }

    /// A device of the G2 bus drives its request line (quirk 6).
    pub const fn set_request(&mut self, channel: Channel, requests: bool) {
        self.channels[channel as usize].waits = !requests;
    }

    /// What `channel` moves next. `None` while it does nothing or waits.
    #[must_use]
    pub fn next(&self, channel: Channel) -> Option<Move> {
        let state = &self.channels[channel as usize];
        let trigger = if channel.on_g2() {
            state.used.trigger
        } else {
            0
        };
        let held = (trigger & BY_REQUEST != 0 && state.waits)
            || (trigger & CAN_SUSPEND != 0 && state.suspend & 1 != 0);
        if !state.busy || held {
            return None;
        }
        Some(Move {
            device: match channel {
                Channel::Drive => 0,
                _ => state.used.device.wrapping_add(state.moved) & channel.address_mask(),
            },
            memory: self.memory_now(channel),
            to_memory: state.used.direction != 0,
        })
    }

    /// The owner has moved the 32 bytes of [`BusDma::next`].
    pub fn moved(&mut self, channel: Channel, irq: &mut Interrupts) {
        let [done, _, overrun] = channel.interrupts();
        let state = &mut self.channels[channel as usize];
        if !state.busy {
            return;
        }
        let main = is_main(state.used.memory);
        state.moved += UNIT;
        if state.moved >= bytes(channel, state.used.length) {
            state.busy = false;
            if state.used.length & DISABLE_AT_END != 0 {
                state.enabled = false;
            }
            irq.raise_normal(done);
            return;
        }
        let next = self.memory_now(channel);
        if main && !(is_main(next) && self.allows(channel, next)) {
            irq.raise_error(overrun);
            self.fail(channel);
        }
    }

    /// Interrupts were just raised, as bits of `SB_ISTNRM` and `SB_ISTEXT`.
    /// Starts the channels that wait for one of them.
    pub fn interrupted(&mut self, raised: [u32; 2], irq: &mut Interrupts) {
        for channel in Channel::ALL {
            let (select, by_interrupt) = match channel {
                Channel::Drive => continue,
                Channel::Graphics => (self.graphics_select, 1),
                _ => (self.g2_select, BY_INTERRUPT),
            };
            let state = &self.channels[channel as usize];
            let trigger = if channel.on_g2() {
                state.used.trigger
            } else {
                state.set.trigger
            };
            let chosen = raised[0] & select[0] != 0 || raised[1] & select[1] != 0;
            if chosen && trigger & by_interrupt != 0 && state.enabled && !state.busy {
                self.start(channel, irq);
            }
        }
    }

    /// Reads one of the four registers of the system block that choose the
    /// interrupts for [`BusDma::interrupted`]. `offset` counts from
    /// [`sb::BASE`].
    #[must_use]
    pub const fn read_select(&self, offset: u32) -> Option<u32> {
        match offset {
            sb::SB_PDTNRM => Some(self.graphics_select[0]),
            sb::SB_PDTEXT => Some(self.graphics_select[1]),
            sb::SB_G2DTNRM => Some(self.g2_select[0]),
            sb::SB_G2DTEXT => Some(self.g2_select[1]),
            _ => None,
        }
    }

    /// As [`BusDma::read_select`], for a write. False for other offsets.
    pub const fn write_select(&mut self, offset: u32, value: u32) -> bool {
        let normal = value & normal::SOURCE_MASK;
        let external = value & sb::external::SOURCE_MASK;
        match offset {
            sb::SB_PDTNRM => self.graphics_select[0] = normal,
            sb::SB_PDTEXT => self.graphics_select[1] = external,
            sb::SB_G2DTNRM => self.g2_select[0] = normal,
            sb::SB_G2DTEXT => self.g2_select[1] = external,
            _ => return false,
        }
        true
    }
}

impl State {
    /// Whether the start register works with the chosen trigger. On G2 an
    /// interrupt trigger shuts it out, unless the channel is disabled at the
    /// end. (official \[1], table of the DMA modes)
    const fn by_processor(&self, channel: Channel) -> bool {
        match channel {
            Channel::Drive => true,
            Channel::Graphics => self.set.trigger == 0,
            _ => self.used.trigger & BY_INTERRUPT == 0 || self.used.length & DISABLE_AT_END != 0,
        }
    }
}

/// Whether one of `areas` contains `address`.
fn inside(areas: Areas, address: u32) -> bool {
    areas
        .iter()
        .any(|&(first, last)| (first..=last).contains(&address))
}

/// Whether an address is in the area of main memory.
const fn is_main(address: u32) -> bool {
    address >> 26 == 3
}

/// Bytes of a transfer: a length of zero is the maximum.
const fn bytes(channel: Channel, length: u32) -> u32 {
    let length = length & channel.length_mask();
    if length == 0 {
        channel.length_mask() + UNIT
    } else {
        length
    }
}
