// SPDX-License-Identifier: MPL-2.0
//! Timed reset, controller and debug ingress for the board (ADR-0037 §§3, 5, 10).

use top_state::{Pod, pod_enum};
use top_time::{PcfxTimebase, Time};
use top_v810::{Space, Width};

use super::{
    Pcfx,
    input::{PAD_MASK, PcfxPortDevice},
};
use crate::{SubmitError, System};

pub(super) const HOST_SLOTS: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxHostEvent {
    Reset,
    /// Eject the disc or mount a member of the configured disc set.
    Disc(Option<u8>),
    Device {
        port: u8,
        device: PcfxPortDevice,
    },
    Pad {
        port: u8,
        buttons: u16,
    },
    /// Add this frame's motion once. Unreported motion persists in the port.
    Mouse {
        port: u8,
        buttons: u8,
        dx: i32,
        dy: i32,
    },
    /// A gated debugger can submit this to the board at a whole clock.
    Write {
        space: Space,
        address: u32,
        width: Width,
        data: u32,
    },
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Reset = 0,
    None = 1,
    PadDevice = 2,
    MouseDevice = 3,
    Pad = 4,
    Mouse = 5,
    MemByte = 6,
    MemHalf = 7,
    MemWord = 8,
    IoByte = 9,
    IoHalf = 10,
    IoWord = 11,
    Disc = 12,
}

pod_enum!(Kind: u8 {
    Reset = 0, None = 1, PadDevice = 2, MouseDevice = 3, Pad = 4, Mouse = 5,
    MemByte = 6, MemHalf = 7, MemWord = 8, IoByte = 9, IoHalf = 10, IoWord = 11, Disc = 12,
});

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct Event {
    #[id(1)]
    pub at: u64,
    #[id(2)]
    pub ordinal: u64,
    #[id(3)]
    kind: Kind,
    #[id(4)]
    address: u32,
    #[id(5)]
    data: u32,
    #[id(6)]
    motion: [i32; 2],
}

impl Event {
    fn new(event: PcfxHostEvent, at: u64, ordinal: u64) -> Result<Self, SubmitError> {
        let (kind, address, data, motion) = match event {
            PcfxHostEvent::Reset => (Kind::Reset, 0, 0, [0; 2]),
            PcfxHostEvent::Disc(disc) => (Kind::Disc, 0, disc.map_or(256, u32::from), [0; 2]),
            PcfxHostEvent::Device { port, device } => {
                let kind = match device {
                    PcfxPortDevice::None => Kind::None,
                    PcfxPortDevice::Pad => Kind::PadDevice,
                    PcfxPortDevice::Mouse => Kind::MouseDevice,
                };
                (kind, u32::from(port), 0, [0; 2])
            }
            PcfxHostEvent::Pad { port, buttons } => {
                (Kind::Pad, u32::from(port), u32::from(buttons), [0; 2])
            }
            PcfxHostEvent::Mouse {
                port,
                buttons,
                dx,
                dy,
            } => (Kind::Mouse, u32::from(port), u32::from(buttons), [dx, dy]),
            PcfxHostEvent::Write {
                space,
                address,
                width,
                data,
            } => {
                let kind = match (space, width) {
                    (Space::Memory, Width::Byte) => Kind::MemByte,
                    (Space::Memory, Width::Half) => Kind::MemHalf,
                    (Space::Memory, Width::Word) => Kind::MemWord,
                    (Space::Io, Width::Byte) => Kind::IoByte,
                    (Space::Io, Width::Half) => Kind::IoHalf,
                    (Space::Io, Width::Word) => Kind::IoWord,
                    (Space::Fetch, _) => return Err(SubmitError::Invalid),
                };
                (kind, address, data, [0; 2])
            }
        };
        let at = if matches!(
            event,
            PcfxHostEvent::Reset | PcfxHostEvent::Disc(_) | PcfxHostEvent::Write { .. }
        ) {
            let rem = at % PcfxTimebase::CLOCK;
            if rem == 0 {
                at
            } else {
                at + PcfxTimebase::CLOCK - rem
            }
        } else {
            at
        };
        let result = Self {
            at,
            ordinal,
            kind,
            address,
            data,
            motion,
        };
        if at >= super::RUN_HORIZON || !result.valid(256) {
            return Err(SubmitError::Invalid);
        }
        Ok(result)
    }

    pub fn high_half(&mut self, space: Space) {
        self.kind = if space == Space::Io {
            Kind::IoHalf
        } else {
            Kind::MemHalf
        };
        self.address = self.address.wrapping_add(2);
        self.data >>= 16;
    }

    pub fn valid(self, disc_count: usize) -> bool {
        let limit = if matches!(self.decode(), PcfxHostEvent::Write { .. }) {
            // A stalled debugger write can advance one retry beyond ingress.
            super::RUN_HORIZON + PcfxTimebase::CLOCK
        } else {
            super::RUN_HORIZON
        };
        if self.at >= limit || (self.kind != Kind::Mouse && self.motion != [0; 2]) {
            return false;
        }
        match self.kind {
            Kind::Reset => {
                self.address == 0 && self.data == 0 && self.at % PcfxTimebase::CLOCK == 0
            }
            Kind::None | Kind::PadDevice | Kind::MouseDevice => self.address < 2 && self.data == 0,
            Kind::Pad => self.address < 2 && self.data & !u32::from(PAD_MASK) == 0,
            Kind::Mouse => self.address < 2 && self.data <= 3,
            Kind::Disc => {
                self.address == 0
                    && self.at % PcfxTimebase::CLOCK == 0
                    && (self.data == 256 || (self.data as usize) < disc_count)
            }
            _ => {
                let PcfxHostEvent::Write { width, .. } = self.decode() else {
                    unreachable!()
                };
                self.at % PcfxTimebase::CLOCK == 0
                    && self.address % width.bytes() == 0
                    && match width {
                        Width::Byte => self.data <= 0xff,
                        Width::Half => self.data <= 0xffff,
                        Width::Word => true,
                    }
            }
        }
    }

    pub const fn decode(self) -> PcfxHostEvent {
        let port = self.address.to_le_bytes()[0];
        let [lo, hi, ..] = self.data.to_le_bytes();
        match self.kind {
            Kind::Reset => PcfxHostEvent::Reset,
            Kind::Disc => PcfxHostEvent::Disc(if self.data < 256 { Some(lo) } else { None }),
            Kind::None => PcfxHostEvent::Device {
                port,
                device: PcfxPortDevice::None,
            },
            Kind::PadDevice => PcfxHostEvent::Device {
                port,
                device: PcfxPortDevice::Pad,
            },
            Kind::MouseDevice => PcfxHostEvent::Device {
                port,
                device: PcfxPortDevice::Mouse,
            },
            Kind::Pad => PcfxHostEvent::Pad {
                port,
                buttons: u16::from_le_bytes([lo, hi]),
            },
            Kind::Mouse => PcfxHostEvent::Mouse {
                port,
                buttons: lo,
                dx: self.motion[0],
                dy: self.motion[1],
            },
            kind => {
                let space = match kind {
                    Kind::IoByte | Kind::IoHalf | Kind::IoWord => Space::Io,
                    _ => Space::Memory,
                };
                let width = match kind {
                    Kind::MemByte | Kind::IoByte => Width::Byte,
                    Kind::MemHalf | Kind::IoHalf => Width::Half,
                    _ => Width::Word,
                };
                PcfxHostEvent::Write {
                    space,
                    address: self.address,
                    width,
                    data: self.data,
                }
            }
        }
    }
}

impl System<Pcfx> {
    /// The device `port` holds at `at`: the mounted one, then every queued swap
    /// stamped no later than `at`. `None` for a port the console does not have.
    #[must_use]
    pub fn pcfx_port_device(&self, port: u8, at: Time) -> Option<PcfxPortDevice> {
        let ports = &self.machine.sys.bus.kport.ports;
        let mounted = ports.as_slice().get(usize::from(port))?.device;
        Some(
            self.machine
                .sys
                .clock
                .host
                .iter()
                .flatten()
                .take_while(|event| event.at <= at.edge)
                .fold(mounted, |held, event| match event.decode() {
                    PcfxHostEvent::Device { port: to, device } if to == port => device,
                    _ => held,
                }),
        )
    }

    /// The mounted disc and whether the tray is open at `at`: the drive now,
    /// then every queued disc change admitted by the next whole clock.
    #[must_use]
    pub fn pcfx_disc(&self, at: Time) -> (Option<u8>, bool) {
        let drive = &self.machine.sys.bus.drive;
        let by = at.edge.next_multiple_of(PcfxTimebase::CLOCK);
        self.machine
            .sys
            .clock
            .host
            .iter()
            .flatten()
            .take_while(|event| event.at <= by)
            .fold(
                (drive.mounted, drive.chip.state().tray_open()),
                |held, event| match event.decode() {
                    PcfxHostEvent::Disc(disc) => (disc, disc.is_none()),
                    _ => held,
                },
            )
    }

    /// Queue for admission at the given stamp (reset and debug writes round up to a clock).
    ///
    /// # Errors
    /// Refuses foreign, old or unsupported stamps and invalid inputs without changing the queue.
    pub fn submit_pcfx(&mut self, time: Time, input: PcfxHostEvent) -> Result<(), SubmitError> {
        if !PcfxTimebase.is_live(time) {
            return Err(SubmitError::Invalid);
        }
        if time.edge < self.cut().edge {
            return Err(SubmitError::Past);
        }
        if let PcfxHostEvent::Disc(Some(disc)) = input
            && usize::from(disc) >= self.machine.sys.bus.drive.discs.len()
        {
            return Err(SubmitError::Invalid);
        }
        let state = &mut self.machine.sys.clock;
        let ordinal = state.host_ordinal;
        let event = Event::new(input, time.edge, ordinal)?;
        let next = ordinal.checked_add(1).ok_or(SubmitError::Full)?;
        let len = state
            .host
            .iter()
            .position(Option::is_none)
            .ok_or(SubmitError::Full)?;
        let i = state.host[..len]
            .partition_point(|item| item.is_some_and(|prior| prior.at <= event.at));
        state.host.copy_within(i..len, i + 1);
        state.host[i] = Some(event);
        state.host_ordinal = next;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }
}
