// SPDX-License-Identifier: MPL-2.0
//! NEC `uPD71071` DMA controller.
//!
//! ## Used in
//!
//! Fujitsu FM Towns Marty (integration pending).
//!
//! ## Overview
//!
//! Four DMA channels share a programmable arbiter and an 8- or 16-bit bus.
//! The caller supplies bus access and advances service by one DMA unit at a time.
//!
//! ## Register map
//!
//! ```text
//! Hex   Register               Access          Packed fields
//! 0     Initialize             W byte          1 bus width, 0 reset
//! 1     Channel                RW byte         W: 2 base, 1:0 channel
//!                                              R: 4 base, 3:0 one-hot channel
//! 2-3   Count                  RW byte/word    16-bit, little endian
//! 4-5   Address low            RW byte/word    bits 15:0
//! 6     Address upper          RW byte         bits 23:16
//! 7     Reserved
//! 8-9   Device control         RW byte/word    9 verify wait, 8 hold,
//!                                              7 ACK polarity, 6 REQ polarity,
//!                                              5 extended write, 4 rotate,
//!                                              3 compress, 2 disable,
//!                                              1 source hold, 0 memory copy
//! A     Channel mode           RW byte         7:6 mode, 5 decrement,
//!                                              4 auto-init, 3:2 direction,
//!                                              0 word transfer
//! B     Status                 R byte          7:4 external requests,
//!                                              3:0 TC or END
//! C     Temporary low          R byte/word     last copy data, bits 7:0
//! D     Temporary high         R byte          last copy data, bits 15:8
//! E     Software requests      RW byte         3:0 channel bits
//! F     Mask                   RW byte         3:0 channel bits
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. Base-only selection isolates writes from the current registers. Otherwise
//!    each write updates both banks and reads return the current bank. Initialize
//!    clears control state and masks all channels, preserving address and count.
//!    Hardware reset selects the 8-bit bus. [1] tables 7–8, figures 12–16.
//! 2. A byte advances the address by one and a word by two in the selected
//!    direction. Word transfers on a 16-bit bus start on an even address.
//!    Verify advances address and count without accessing the bus. The
//!    24-bit address wraps at either end (inferred). [1] tables 2, 4–5,
//!    figure 17.
//! 3. Count borrows on unit N+1. TC or active-low END latches a status bit
//!    and reloads the current registers with auto-initialize, or masks the
//!    external request otherwise. Status reads clear the termination bits.
//!    Request status shows the physical inputs after polarity decoding even
//!    when masked. [1] figure 2, Autoinitialize, figures 18 and 31.
//! 4. Fixed arbitration starts at channel 0. Rotation gives the channel after
//!    the last serviced one first priority. Release mode yields the bus at
//!    service end. Hold mode can switch to another channel at service end
//!    and can preempt demand between units. Demand in release mode keeps
//!    the same channel until it drops its request or terminates. Single
//!    ends service every unit. Block retains its grant until END or TC.
//!    [1] Bus Modes, Channel Priority, figures 24–26.
//! 5. Software requests bypass masks. Single and demand software service lasts
//!    one unit. At service end, release clears all software requests and hold
//!    clears the outgoing channel's bit. Cascade forces release behavior
//!    and relays the grant without transferring data. [1] Software DMA
//!    Requests, Cascade Connection, figure 23.
//! 6. Normal transfers use four clocks. Compressed block or demand-release
//!    units use three clocks only with the upper address bytes already
//!    latched by that service. [1] Compressed Timing, figures 25–26, 28–29.
//! 7. Memory-to-memory service reads channel 0 into the temporary register
//!    and writes channel 1, two four-clock cycles per unit. It updates both
//!    counts and addresses, except source address hold. Channel 1 determines
//!    termination for configured pairs with matching counts, widths and
//!    auto-initialize settings. There is no DMA acknowledge or source TC
//!    pulse. Copy termination clears only software request 0 and applies
//!    the termination update to both channels. [1] Memory-to-Memory
//!    Transfer Enable, figures 17, 20–21, 27 and 30.
//!
//! ## Known unknowns
//!
//! - Address rollover and updating the stored odd word address are inferred
//!   from the 24-bit register and the even bus address rule. Word updates
//!   start from the aligned address.
//! - Reserved reads and cold-start address/count use zero as a deterministic
//!   default. Unspecified transfer encodings and invalid copy lane pairings
//!   return an outcome without moving data (inferred fallbacks). A byte copy preserves the unused
//!   temporary lane, and a software-only cascade request grants one step
//!   unless the corresponding physical request takes over (inferred).
//!   In bus release mode, a software request alone cannot start cascade
//!   service and its bit remains set until cleared by a write or the usual
//!   service completion rules (inferred from [1] Software DMA Requests).
//! - The unit-level API requires one explicit idle boundary when the bus is
//!   released. It samples END on the unit being stepped and does not model
//!   individual pin edges, bus wait, READY or extended-write strobes.
//! - A combined reset and bus-width write preserves the previous width
//!   (inferred from [1] Initialize). If bit 1 is latched before reset instead,
//!   writing 3 after hardware reset would immediately enable the 16-bit bus.
//!   For matched memory copies, both termination status bits are set
//!   (inferred). Only channel 1 drives TC.
//!
//! ## References
//!
//! - [1] NEC, *1990 16-bit V-Series Microprocessor Data Book*, `uPD71071`
//!   DMA Controller, pp. 1–37. OCR: `upd71071.txt:599`, `:664`, `:683`,
//!   `:785`, `:903`, `:932`, `:1010`, `:1047`, `:1083`, `:1140`,
//!   `:1223`–`:1478` and `necdb.txt:114268`–`:114900`.
//! - [2] Same book, `uPD70236` (V53), DMAU in `uPD71071` mode, table 7,
//!   figures 93, 98 and 99. OCR: `necdb.txt:44790`–`:45270` (register
//!   cross-check for the shared subset).
//! - Data book scan: <https://bitsavers.trailing-edge.com/components/nec/_dataBooks/1990_NEC_16-bit_V-Series_Microprocessor_Data_Book.pdf#page=962>.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::pod_struct;

const ADDRESS_SPACE: u32 = 1 << 24;
const CHANNELS: u8 = 0x0F;
const NO_CHANNEL: u8 = 4;
const NO_ADDRESS_PAGE: u32 = ADDRESS_SPACE >> 8;
const INIT_RESET: u8 = 1;
const INIT_WORD: u8 = 2;
const SELECT_BASE: u8 = 4;
const COPY: u16 = 1;
const SOURCE_HOLD: u16 = 2;
const DISABLE: u16 = 4;
const COMPRESS: u16 = 8;
const ROTATE: u16 = 0x10;
const REQUEST_LOW: u16 = 0x40;
const ACK_HIGH: u16 = 0x80;
const BUS_HOLD: u16 = 0x100;
const MODE_WORD: u8 = 1;
const MODE_AUTO: u8 = 0x10;
const MODE_DOWN: u8 = 0x20;
const MODE_BITS: u8 = 0xFD;

#[derive(Clone, Copy)]
enum Register {
    Initialize,
    Channel,
    CountLow,
    CountHigh,
    AddressLow,
    AddressMiddle,
    AddressHigh,
    Reserved,
    ControlLow,
    ControlHigh,
    Mode,
    Status,
    Request,
    TemporaryHigh,
    TemporaryLow,
    Mask,
}

impl Register {
    const fn decode(address: u8) -> Self {
        const MAP: [Register; 16] = [
            Register::Initialize,
            Register::Channel,
            Register::CountLow,
            Register::CountHigh,
            Register::AddressLow,
            Register::AddressMiddle,
            Register::AddressHigh,
            Register::Reserved,
            Register::ControlLow,
            Register::ControlHigh,
            Register::Mode,
            Register::Status,
            Register::TemporaryLow,
            Register::TemporaryHigh,
            Register::Request,
            Register::Mask,
        ];
        MAP[(address & 15) as usize]
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Demand,
    Single,
    Block,
    Cascade,
}

impl Mode {
    const fn decode(value: u8) -> Self {
        [Self::Demand, Self::Single, Self::Block, Self::Cascade][(value >> 6) as usize]
    }
}

/// Direction of the data movement for a DMA unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Output the address without reading or writing.
    Verify,
    /// Read the peripheral and write memory.
    IoToMemory,
    /// Read memory and write the peripheral.
    MemoryToIo,
    /// Read source memory and write destination memory.
    MemoryToMemory,
}

/// Size of one DMA unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    /// One byte.
    Byte,
    /// One word.
    Word,
}

/// Board bus operations using the unmodified DMA address.
pub trait DmaBus {
    /// Read one byte from memory.
    fn read_mem8(&mut self, address: u32) -> u8;
    /// Read one word from memory.
    fn read_mem16(&mut self, address: u32) -> u16;
    /// Write one byte to memory.
    fn write_mem8(&mut self, address: u32, value: u8);
    /// Write one word to memory.
    fn write_mem16(&mut self, address: u32, value: u16);
    /// Read one byte from the selected peripheral.
    fn read_io8(&mut self, channel: u8) -> u8;
    /// Read one word from the selected peripheral.
    fn read_io16(&mut self, channel: u8) -> u16;
    /// Write one byte to the selected peripheral.
    fn write_io8(&mut self, channel: u8, value: u8);
    /// Write one word to the selected peripheral.
    fn write_io16(&mut self, channel: u8, value: u16);
}

/// Result of a completed transfer or verify unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transfer {
    /// Channel granted service (the source channel for a copy).
    pub channel: u8,
    /// Memory address output (the source address for a copy).
    pub address: u32,
    /// Second memory address for a copy.
    pub destination: Option<u32>,
    /// Transfer direction.
    pub direction: Direction,
    /// Number of bytes per unit.
    pub width: Width,
    /// A count borrow generated the TC output.
    pub terminal_count: bool,
    /// The external active-low END input was sampled.
    pub external_end: bool,
    /// DMAAK electrical level during this unit, absent for a memory copy.
    pub acknowledge_level: Option<bool>,
    /// Transfer clocks, assuming READY and an available bus.
    pub clocks: u8,
}

/// Outcome of advancing the controller by one service boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The controller yielded the bus or had no eligible request.
    Idle,
    /// A cascade request has the grant and can drive the bus.
    Cascade {
        /// Channel granted service.
        channel: u8,
        /// Asserted DMAAK electrical level.
        acknowledge_level: bool,
    },
    /// The granted channel was programmed with an unsupported combination.
    Unsupported {
        /// Channel granted service.
        channel: u8,
    },
    /// One data transfer or verify unit completed.
    Transfer(Transfer),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Channel {
    base_address: u32,
    current_address: u32,
    base_count: u16,
    current_count: u16,
    mode: u8,
}

pod_struct!(Channel {
    1 => base_address: u32 => 0..ADDRESS_SPACE,
    2 => current_address: u32 => 0..ADDRESS_SPACE,
    3 => base_count: u16,
    4 => current_count: u16,
    5 => mode: u8,
});

impl Channel {
    const COLD: Self = Self {
        base_address: 0,
        current_address: 0,
        base_count: 0,
        current_count: 0,
        mode: 0,
    };

    const fn width(self, word_bus: bool) -> Width {
        if word_bus && self.mode & MODE_WORD != 0 {
            Width::Word
        } else {
            Width::Byte
        }
    }

    const fn address(self, width: Width) -> u32 {
        match width {
            Width::Byte => self.current_address,
            Width::Word => self.current_address & !1,
        }
    }

    fn advance(&mut self, address: u32, width: Width, hold_address: bool) -> bool {
        if !hold_address {
            let stride = match width {
                Width::Byte => 1,
                Width::Word => 2,
            };
            let next = if self.mode & MODE_DOWN != 0 {
                address.wrapping_sub(stride)
            } else {
                address.wrapping_add(stride)
            };
            self.current_address = next & (ADDRESS_SPACE - 1);
        }
        let (count, borrow) = self.current_count.overflowing_sub(1);
        self.current_count = count;
        borrow
    }
}

/// Both register banks of a channel, before any board address extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelSnapshot {
    pub base_address: u32,
    pub current_address: u32,
    pub base_count: u16,
    pub current_count: u16,
    pub mode: u8,
    /// Address after the controller's word alignment.
    pub bus_address: u32,
}

/// Complete serializable controller state, including in-progress DMA service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaState {
    channels: [Channel; 4],
    selection: u8,
    word_bus: bool,
    control: u16,
    requests: u8,
    request_pins: u8,
    mask: u8,
    ended: u8,
    temporary: u16,
    end_low: bool,
    priority: u8,
    active: u8,
    excluded: u8,
    release: bool,
    address_page: u32,
}

pod_struct!(DmaState {
    1 => channels: [Channel; 4],
    2 => selection: u8 => 0..8,
    3 => word_bus: bool,
    4 => control: u16 => 0..1024,
    5 => requests: u8 => 0..16,
    6 => request_pins: u8 => 0..16,
    7 => mask: u8 => 0..16,
    8 => ended: u8 => 0..16,
    9 => temporary: u16,
    10 => end_low: bool,
    11 => priority: u8 => 0..4,
    12 => active: u8 => 0..5,
    13 => excluded: u8 => 0..5,
    14 => release: bool,
    15 => address_page: u32 => 0..65537,
});

impl Default for DmaState {
    fn default() -> Self {
        Self::new()
    }
}

impl DmaState {
    /// Create a controller in its cold-start state.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            channels: [Channel::COLD; 4],
            selection: 0,
            word_bus: false,
            control: 0,
            requests: 0,
            request_pins: 0,
            mask: CHANNELS,
            ended: 0,
            temporary: 0,
            end_low: false,
            priority: 0,
            active: NO_CHANNEL,
            excluded: NO_CHANNEL,
            release: false,
            address_page: NO_ADDRESS_PAGE,
        }
    }

    /// Validate mode bits and service state after decoding a snapshot with `top_state::Pod`.
    #[must_use]
    pub fn valid(&self) -> bool {
        // Only a completed service can exclude a channel or force a release.
        let service_valid = if self.excluded == NO_CHANNEL {
            !self.release
        } else {
            self.active == NO_CHANNEL
        };
        service_valid
            && self
                .channels
                .iter()
                .all(|channel| channel.mode & !MODE_BITS == 0)
    }

    /// Apply hardware reset, retaining programmed address and count and the input levels.
    pub fn reset(&mut self) {
        self.initialize(false);
    }

    fn initialize(&mut self, word_bus: bool) {
        let mut channels = self.channels;
        for channel in &mut channels {
            channel.mode = 0;
        }
        *self = Self {
            channels,
            word_bus,
            request_pins: self.request_pins,
            end_low: self.end_low,
            ..Self::new()
        };
    }

    /// Bus width set by the write-only initialization register.
    #[must_use]
    pub const fn word_bus(&self) -> bool {
        self.word_bus
    }

    /// Inspect every channel without changing the register window.
    #[must_use]
    pub fn channels(&self) -> [ChannelSnapshot; 4] {
        self.channels.map(|c| ChannelSnapshot {
            base_address: c.base_address,
            current_address: c.current_address,
            base_count: c.base_count,
            current_count: c.current_count,
            mode: c.mode,
            bus_address: c.address(c.width(self.word_bus)),
        })
    }

    /// Read a register byte. Reading status clears the TC and END flags.
    pub fn read(&mut self, address: u8) -> u8 {
        let value = self.peek(address);
        if matches!(Register::decode(address), Register::Status) {
            self.ended = 0;
        }
        value
    }

    /// Inspect a register byte without clearing any flags.
    #[must_use]
    pub fn peek(&self, address: u8) -> u8 {
        let selected = self.selection & 3;
        let channel = self.channels[usize::from(selected)];
        let base = self.selection & SELECT_BASE != 0;
        let count = if base {
            channel.base_count
        } else {
            channel.current_count
        }
        .to_le_bytes();
        let pointer = if base {
            channel.base_address
        } else {
            channel.current_address
        }
        .to_le_bytes();
        match Register::decode(address) {
            Register::Initialize | Register::Reserved => 0,
            Register::Channel => (u8::from(base) << 4) | (1 << selected),
            Register::CountLow => count[0],
            Register::CountHigh => count[1],
            Register::AddressLow => pointer[0],
            Register::AddressMiddle => pointer[1],
            Register::AddressHigh => pointer[2],
            Register::ControlLow => self.control.to_le_bytes()[0],
            Register::ControlHigh => self.control.to_le_bytes()[1],
            Register::Mode => channel.mode,
            Register::Status => (self.hardware_requests() << 4) | self.ended,
            Register::Request => self.requests,
            Register::TemporaryHigh => self.temporary.to_le_bytes()[1],
            Register::TemporaryLow => self.temporary.to_le_bytes()[0],
            Register::Mask => self.mask,
        }
    }

    /// Write a register byte. Read-only and reserved registers ignore writes.
    pub fn write(&mut self, address: u8, value: u8) {
        let selected = usize::from(self.selection & 3);
        let channel = &mut self.channels[selected];
        let base_only = self.selection & SELECT_BASE != 0;
        let register = Register::decode(address);
        match register {
            Register::Initialize => {
                if value & INIT_RESET != 0 {
                    self.initialize(self.word_bus);
                } else {
                    self.word_bus = value & INIT_WORD != 0;
                }
            }
            Register::Channel => self.selection = value & 7,
            Register::CountLow | Register::CountHigh => {
                let byte = usize::from(matches!(register, Register::CountHigh));
                let mut count = channel.base_count.to_le_bytes();
                count[byte] = value;
                channel.base_count = u16::from_le_bytes(count);
                if !base_only {
                    let mut count = channel.current_count.to_le_bytes();
                    count[byte] = value;
                    channel.current_count = u16::from_le_bytes(count);
                }
            }
            Register::AddressLow | Register::AddressMiddle | Register::AddressHigh => {
                let byte = usize::from((address & 15) - 4);
                let mut pointer = channel.base_address.to_le_bytes();
                pointer[byte] = value;
                channel.base_address = u32::from_le_bytes(pointer);
                if !base_only {
                    let mut pointer = channel.current_address.to_le_bytes();
                    pointer[byte] = value;
                    channel.current_address = u32::from_le_bytes(pointer);
                }
            }
            Register::ControlLow => {
                self.control = u16::from_le_bytes([value, self.control.to_le_bytes()[1]]);
            }
            Register::ControlHigh => {
                self.control = u16::from_le_bytes([self.control.to_le_bytes()[0], value & 3]);
            }
            Register::Mode => channel.mode = value & MODE_BITS,
            Register::Request => self.requests = value & CHANNELS,
            Register::Mask => self.mask = value & CHANNELS,
            Register::Reserved
            | Register::Status
            | Register::TemporaryHigh
            | Register::TemporaryLow => {}
        }
    }

    /// Read a word if both the bus width and register allow it.
    pub fn read16(&mut self, address: u8) -> Option<u16> {
        self.peek16(address)
    }

    /// Inspect a word at the count, low address, control, or temporary register.
    #[must_use]
    pub fn peek16(&self, address: u8) -> Option<u16> {
        if !self.word_bus {
            return None;
        }
        match Register::decode(address) {
            Register::CountLow | Register::AddressLow | Register::ControlLow => {
                Some(u16::from_le_bytes([
                    self.peek(address),
                    self.peek(address + 1),
                ]))
            }
            Register::TemporaryLow => Some(self.temporary),
            Register::Initialize
            | Register::Channel
            | Register::CountHigh
            | Register::AddressMiddle
            | Register::AddressHigh
            | Register::Reserved
            | Register::ControlHigh
            | Register::Mode
            | Register::Status
            | Register::Request
            | Register::TemporaryHigh
            | Register::Mask => None,
        }
    }

    /// Write a word to the count, low address, or device control register.
    /// Returns whether the access was accepted.
    pub fn write16(&mut self, address: u8, value: u16) -> bool {
        if !self.word_bus {
            return false;
        }
        match Register::decode(address) {
            Register::CountLow | Register::AddressLow | Register::ControlLow => {
                let [low, high] = value.to_le_bytes();
                self.write(address, low);
                self.write(address + 1, high);
                true
            }
            Register::Initialize
            | Register::Channel
            | Register::CountHigh
            | Register::AddressMiddle
            | Register::AddressHigh
            | Register::Reserved
            | Register::ControlHigh
            | Register::Mode
            | Register::Status
            | Register::Request
            | Register::TemporaryHigh
            | Register::TemporaryLow
            | Register::Mask => false,
        }
    }

    /// Set the electrical level of a DMARQ pin. Invalid channel numbers are ignored.
    pub fn set_request(&mut self, channel: u8, level: bool) {
        if channel < NO_CHANNEL {
            let bit = 1 << channel;
            self.request_pins = (self.request_pins & !bit) | (u8::from(level) << channel);
        }
    }

    /// Set the electrical level of the shared active-low END input.
    pub const fn set_end(&mut self, level: bool) {
        self.end_low = !level;
    }

    /// Return the programmed electrical level for an asserted DMA acknowledge.
    #[must_use]
    pub const fn acknowledge_level(&self) -> bool {
        self.control & ACK_HIGH != 0
    }

    fn hardware_requests(&self) -> u8 {
        if self.control & REQUEST_LOW == 0 {
            self.request_pins
        } else {
            self.request_pins ^ CHANNELS
        }
    }

    fn eligible(&self) -> u8 {
        let hardware = self.hardware_requests() & !self.mask;
        let software = if self.control & BUS_HOLD == 0 {
            self.requests & !self.cascade_channels()
        } else {
            self.requests
        };
        hardware | software
    }

    fn cascade_channels(&self) -> u8 {
        let mut bits = 0;
        for (index, channel) in (0_u8..).zip(self.channels) {
            if Mode::decode(channel.mode) == Mode::Cascade && !self.is_copy(index) {
                bits |= 1 << index;
            }
        }
        bits
    }

    const fn is_copy(&self, channel: u8) -> bool {
        channel == 0 && self.control & COPY != 0
    }

    fn winner(&self, requests: u8, excluded: u8) -> u8 {
        let first = if self.control & ROTATE == 0 {
            0
        } else {
            self.priority
        };
        (0..4)
            .map(|offset| (first + offset) & 3)
            .find(|&channel| channel != excluded && requests & (1 << channel) != 0)
            .unwrap_or(NO_CHANNEL)
    }

    fn winner_or_active(&self) -> u8 {
        if self.control & DISABLE != 0 || self.release {
            return NO_CHANNEL;
        }
        let eligible = self.eligible();
        if self.active == NO_CHANNEL {
            return self.winner(eligible, self.excluded);
        }
        if self.is_copy(self.active) {
            return self.active;
        }
        let requested = eligible & (1 << self.active) != 0;
        match Mode::decode(self.channels[usize::from(self.active)].mode) {
            Mode::Block => self.active,
            Mode::Demand if self.control & BUS_HOLD != 0 => self.winner(eligible, NO_CHANNEL),
            Mode::Demand if requested => self.active,
            Mode::Cascade if self.hardware_requests() & (1 << self.active) != 0 => self.active,
            Mode::Demand | Mode::Cascade | Mode::Single => NO_CHANNEL,
        }
    }

    /// Channel that the next [`Self::step`] serves, the source for a copy. A
    /// board that extends the address by channel reads it before the step.
    #[must_use]
    pub fn next_channel(&self) -> Option<u8> {
        Some(self.winner_or_active()).filter(|&channel| channel != NO_CHANNEL)
    }

    /// Report whether the controller requests or retains the bus at this boundary.
    /// After a release, advance through the idle boundary with `step` before
    /// checking for a fresh request.
    #[must_use]
    pub fn bus_request(&self) -> bool {
        self.winner_or_active() != NO_CHANNEL
    }

    fn finish_service(&mut self, channel: u8, copy: bool, cascade: bool) {
        let hold = self.control & BUS_HOLD != 0 && !cascade;
        if copy || hold {
            self.requests &= !(1 << channel);
        } else {
            self.requests = 0;
        }
        self.active = NO_CHANNEL;
        self.release = !hold;
        self.excluded = channel;
    }

    fn terminate(&mut self, channel: u8) {
        let bit = 1 << channel;
        self.ended |= bit;
        let registers = &mut self.channels[usize::from(channel)];
        if registers.mode & MODE_AUTO == 0 {
            self.mask |= bit;
        } else {
            registers.current_count = registers.base_count;
            registers.current_address = registers.base_address;
        }
    }

    /// Advance one transfer or verify unit, cascade grant, or idle boundary.
    /// Call on a requested boundary after granting the bus. Call on an idle
    /// boundary to let the controller resample requests after yielding the bus.
    pub fn step(&mut self, bus: &mut impl DmaBus) -> Step {
        if self.control & DISABLE != 0 {
            if self.active == NO_CHANNEL {
                self.release = false;
                self.excluded = NO_CHANNEL;
            }
            return Step::Idle;
        }

        let channel = self.winner_or_active();
        if channel == NO_CHANNEL {
            if self.active != NO_CHANNEL {
                let cascade =
                    Mode::decode(self.channels[usize::from(self.active)].mode) == Mode::Cascade;
                self.finish_service(self.active, false, cascade);
            }
            self.release = false;
            self.excluded = NO_CHANNEL;
            return Step::Idle;
        }

        if channel != self.active {
            if self.active != NO_CHANNEL {
                self.finish_service(self.active, false, false);
            }
            self.address_page = NO_ADDRESS_PAGE;
            self.active = channel;
            self.excluded = NO_CHANNEL;
        }
        if self.control & ROTATE != 0 {
            self.priority = (channel + 1) & 3;
        }

        if self.is_copy(channel) {
            return self.copy_unit(bus);
        }

        let registers = self.channels[usize::from(channel)];
        let mode = Mode::decode(registers.mode);
        let acknowledge_level = self.acknowledge_level();
        if mode == Mode::Cascade {
            return Step::Cascade {
                channel,
                acknowledge_level,
            };
        }

        let Some(direction) = [
            Some(Direction::Verify),
            Some(Direction::IoToMemory),
            Some(Direction::MemoryToIo),
            None,
        ][usize::from((registers.mode >> 2) & 3)] else {
            self.finish_service(channel, false, false);
            return Step::Unsupported { channel };
        };

        let width = registers.width(self.word_bus);
        let address = registers.address(width);
        match (direction, width) {
            (Direction::Verify | Direction::MemoryToMemory, _) => {}
            (Direction::IoToMemory, Width::Byte) => {
                let value = bus.read_io8(channel);
                bus.write_mem8(address, value);
            }
            (Direction::IoToMemory, Width::Word) => {
                let value = bus.read_io16(channel);
                bus.write_mem16(address, value);
            }
            (Direction::MemoryToIo, Width::Byte) => {
                let value = bus.read_mem8(address);
                bus.write_io8(channel, value);
            }
            (Direction::MemoryToIo, Width::Word) => {
                let value = bus.read_mem16(address);
                bus.write_io16(channel, value);
            }
        }
        let terminal_count = self.channels[usize::from(channel)].advance(address, width, false);
        let external_end = self.end_low;
        let terminated = terminal_count || external_end;
        let software_demand = mode == Mode::Demand && self.requests & (1 << channel) != 0;
        let compress = self.control & COMPRESS != 0
            && (mode == Mode::Block || (mode == Mode::Demand && self.control & BUS_HOLD == 0));
        let clocks = if compress && self.address_page == address >> 8 {
            3
        } else {
            4
        };
        self.address_page = address >> 8;
        if terminated {
            self.terminate(channel);
        }
        if terminated || mode == Mode::Single || software_demand {
            self.finish_service(channel, false, false);
        }

        Step::Transfer(Transfer {
            channel,
            address,
            destination: None,
            direction,
            width,
            terminal_count,
            external_end,
            acknowledge_level: Some(acknowledge_level),
            clocks,
        })
    }

    fn copy_unit(&mut self, bus: &mut impl DmaBus) -> Step {
        let source = self.channels[0];
        let target = self.channels[1];
        let width = source.width(self.word_bus);
        let address = source.address(width);
        let destination = target.address(width);
        if width != target.width(self.word_bus)
            || (self.word_bus && (address ^ destination) & 1 != 0)
        {
            self.finish_service(0, true, false);
            return Step::Unsupported { channel: 0 };
        }

        match width {
            Width::Byte => {
                let value = bus.read_mem8(address);
                let lane = usize::from(self.word_bus && address & 1 != 0);
                let mut temporary = self.temporary.to_le_bytes();
                temporary[lane] = value;
                self.temporary = u16::from_le_bytes(temporary);
                bus.write_mem8(destination, value);
            }
            Width::Word => {
                self.temporary = bus.read_mem16(address);
                bus.write_mem16(destination, self.temporary);
            }
        }

        self.channels[0].advance(address, width, self.control & SOURCE_HOLD != 0);
        let terminal_count = self.channels[1].advance(destination, width, false);
        let external_end = self.end_low;
        if terminal_count || external_end {
            self.terminate(0);
            self.terminate(1);
            self.finish_service(0, true, false);
        }

        Step::Transfer(Transfer {
            channel: 0,
            address,
            destination: Some(destination),
            direction: Direction::MemoryToMemory,
            width,
            terminal_count,
            external_end,
            acknowledge_level: None,
            clocks: 8,
        })
    }
}

#[cfg(test)]
mod tests;
