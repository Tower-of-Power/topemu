// SPDX-License-Identifier: MPL-2.0
//! Logical word transfers and physical strobes, SPRU031F ch. 10.
use top_state::Pod;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootSource {
    Memory { address: u32, handshake: bool },
    Serial,
}

/// Asserted levels are true, including active-low RESET and INT pins.
/// Events use IF positions 4,5,8..11. Serial clocks are sampled edges.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Pins {
    pub reset: bool,
    pub mcbl: bool,
    pub prgw: bool,
    pub int: u8,
    pub events: u16,
    pub tclk: u8,
    pub tx_clock: bool,
    pub rx_clock: bool,
    pub rx_data: bool,
    pub frame: u8,
    /// Electrical levels, XF0 in bit 0 and XF1 in bit 1.
    pub xf: u8,
}

impl Pins {
    /// Legacy C31/VC33 selection, for boards using the earlier pin map.
    #[must_use]
    pub fn c31_boot_source(self) -> Option<BootSource> {
        if !self.mcbl {
            return None;
        }
        let address = match self.int & 15 {
            1 => 0x1000,
            2 => 0x40_0000,
            4 => 0xff_f000,
            8 => return Some(BootSource::Serial),
            _ => return None,
        };
        Some(BootSource::Memory {
            address,
            handshake: false,
        })
    }

    /// Source selected by the C32 loader. C31/VC33 use different apertures.
    #[must_use]
    pub fn boot_source(self) -> Option<BootSource> {
        if !self.mcbl {
            return None;
        }
        let address = match self.int & 7 {
            1 => 0x1000,
            2 => 0x81_0000,
            4 => 0x90_0000,
            0 if self.int & 8 != 0 => return Some(BootSource::Serial),
            _ => return None,
        };
        Some(BootSource::Memory {
            address,
            handshake: self.int & 8 != 0,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Requester {
    Cpu = 0,
    Fetch = 1,
    Dma0 = 2,
    Dma1 = 3,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Access {
    Integer = 0,
    Floating = 1,
    Program = 2,
    Vector = 3,
    Iack = 4,
    Interlock = 5,
    InterlockFloat = 6,
    Signal = 7,
}

impl Access {
    pub(crate) fn floating(self) -> bool {
        matches!(self, Self::Floating | Self::InterlockFloat)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Strobe {
    Strb0,
    Strb1,
    IoStrb,
}

impl Strobe {
    pub(crate) fn at(address: u32) -> Self {
        match address {
            0x81_0000..=0x82_ffff => Self::IoStrb,
            0x90_0000.. => Self::Strb1,
            _ => Self::Strb0,
        }
    }
    pub(crate) fn index(self) -> usize {
        match self {
            Self::IoStrb => 0,
            Self::Strb0 => 1,
            Self::Strb1 => 2,
        }
    }
}

/// Data and enables are in physical lane positions, lane zero is D7..0.
/// Widths are bytes. The subaddress selects a bank within a packed word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Beat {
    pub requester: Requester,
    pub access: Access,
    pub strobe: Strobe,
    pub address: u32,
    pub physical_word: u32,
    pub subaddress: u8,
    pub width: u8,
    pub data_width: u8,
    pub lanes: u8,
    pub phase: u8,
    pub write: Option<u32>,
}

pub trait Tms320c3xBus {
    /// Sample external ready without accepting a transfer.
    fn ready(&mut self, _beat: Beat) -> bool {
        true
    }
    /// Called once per accepted beat. Return data in the selected lanes.
    fn transfer(&mut self, beat: Beat) -> u32;
    /// Read the immutable on-chip loader supplied with the machine.
    fn boot_word(&self, _offset: u16) -> Option<u32> {
        None
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Request {
    #[id(1)]
    pub address: u32,
    #[id(2)]
    pub access: Access,
    #[id(3)]
    pub write: Option<u32>,
}

impl Request {
    pub(crate) fn read(address: u32, access: Access) -> Self {
        Self {
            address: address & 0xff_ffff,
            access,
            write: None,
        }
    }
    pub(crate) fn store(address: u32, access: Access, data: u32) -> Self {
        Self {
            write: Some(data),
            ..Self::read(address, access)
        }
    }
    pub(crate) fn resource(self, mcbl: bool) -> u8 {
        match self.address {
            0..=0xfff if mcbl => 1,
            0x87_fe00..=0x87_feff => 2,
            0x87_ff00..=0x87_ffff => 4,
            0x80_8000..=0x80_97ff => 8,
            0x80_0000..=0x80_7fff | 0x80_9800..=0x80_ffff | 0x83_0000..=0x87_fdff => 16,
            _ => 32,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Transfer {
    #[id(1)]
    pub owner: Requester,
    #[id(2)]
    pub request: Request,
    #[id(3)]
    control: u32,
    #[id(4)]
    phase: u8,
    #[id(5)]
    remaining: u8,
    #[id(6)]
    setup: bool,
    #[id(7)]
    assembled: u32,
}

impl Transfer {
    pub(crate) fn new(
        owner: Requester,
        request: Request,
        mut control: u32,
        prgw: bool,
        turn: bool,
    ) -> Self {
        let io = Strobe::at(request.address) == Strobe::IoStrb;
        if io || matches!(request.access, Access::Program | Access::Vector) {
            let width = if prgw && !io { 1 } else { 3 };
            control = (control & !0x000f_0000) | ((3 | width << 2) << 16);
        }
        Self {
            owner,
            request,
            control,
            phase: 0,
            remaining: ((control >> 5) & 7) as u8,
            setup: turn || request.write.is_some() || io,
            assembled: 0,
        }
    }
    fn sizes(self) -> (u8, u8) {
        let bytes = |shift: u32| match (self.control >> shift) & 3 {
            0 => 1,
            1 => 2,
            _ => 4,
        };
        (bytes(16), bytes(18))
    }
    pub(crate) fn valid(self) -> bool {
        let (size, width) = self.sizes();
        self.request.address <= 0xff_ffff
            && self.phase < size.div_ceil(width)
            && self.remaining <= 7
    }
    pub(crate) fn beat(self) -> Beat {
        let (data_width, width) = self.sizes();
        let address = self.request.address;
        let byte = address * u32::from(data_width) + u32::from(width * self.phase);
        let lane = byte as u8 % width;
        let len = data_width.min(width);
        let shift = if self.request.access.floating() {
            (4 - data_width) * 8
        } else {
            0
        };
        let write = self
            .request
            .write
            .map(|word| ((word >> shift) >> (self.phase * width * 8)) << (lane * 8));
        Beat {
            requester: self.owner,
            access: self.request.access,
            strobe: Strobe::at(address),
            address,
            physical_word: byte >> 2,
            subaddress: (byte as u8 & 3) / width,
            width,
            data_width,
            lanes: ((1 << len) - 1) << lane,
            phase: self.phase,
            write,
        }
    }
    pub(crate) fn clock(&mut self, bus: &mut impl Tms320c3xBus) -> Option<u32> {
        if self.setup {
            self.setup = false;
            return None;
        }
        let beat = self.beat();
        let internal = self.remaining == 0;
        self.remaining = self.remaining.saturating_sub(1);
        let ready = match (self.control >> 3) & 3 {
            0 => bus.ready(beat),
            1 => internal,
            2 => bus.ready(beat) || internal,
            _ => bus.ready(beat) && internal,
        };
        if !ready {
            return None;
        }
        let data = bus.transfer(beat) >> (beat.lanes.trailing_zeros() * 8);
        let mask = u32::MAX >> (32 - 8 * beat.width.min(beat.data_width));
        self.assembled |= (data & mask) << (8 * self.phase * beat.width);
        self.phase += 1;
        if self.phase * beat.width < beat.data_width {
            self.remaining = ((self.control >> 5) & 7) as u8;
            self.setup = self.request.write.is_some();
            return None;
        }
        let shift = (4 - beat.data_width) * 8;
        Some(if self.request.access.floating() {
            self.assembled << shift
        } else if self.control & (1 << 20) == 0 {
            (((self.assembled << shift) as i32) >> shift) as u32
        } else {
            self.assembled
        })
    }
}

// Empty values used only by the optional-field codec.
impl Default for Request {
    fn default() -> Self {
        Self::read(0, Access::Integer)
    }
}
impl Default for Transfer {
    fn default() -> Self {
        Self::new(Requester::Cpu, Request::default(), 0, false, false)
    }
}
