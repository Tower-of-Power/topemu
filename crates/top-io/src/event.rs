// SPDX-License-Identifier: MPL-2.0
//! Fixed-width host input records for the composition event queue.
use top_state::{Get, Pod, Put, StateError, pod_struct};

use crate::{Accessory, Attachment, Event, GunInput, Socket};

pod_struct!(Attachment {
    1 => kind: Accessory, 2 => held: u16, 3 => sockets: [Socket; 4], 4 => socket_held: [u16; 4],
});
pod_struct!(GunInput { 1 => x: u16, 2 => y: u16, 3 => offscreen: bool, 4 => buttons: u8 });

/// An event's canonical representation, independent of Rust enum layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputRecord([u8; 16]);

struct Bytes<'a>(&'a mut [u8], usize);

impl Put for Bytes<'_> {
    fn put(&mut self, source: &[u8]) {
        self.0[self.1..self.1 + source.len()].copy_from_slice(source);
        self.1 += source.len();
    }
}

const CONVERTER_PAUSE: u8 = 14;
const XBAND_KEY: u8 = 15;
const ACTIVATOR: u8 = 16;

impl InputRecord {
    #[must_use]
    pub fn new(event: Event) -> Self {
        let mut record = Self::default();
        let mut w = Bytes(&mut record.0, 1);
        record.0[0] = match event {
            Event::Attach(a) => {
                a.put(&mut w);
                0
            }
            Event::ExternalLines { mask, high } => {
                [mask, high].put(&mut w);
                1
            }
            Event::Receive { data, error } => {
                data.put(&mut w);
                error.put(&mut w);
                2
            }
            Event::Pad(buttons) => {
                buttons.put(&mut w);
                3
            }
            Event::TapPad { socket, pressed } => {
                socket.put(&mut w);
                pressed.put(&mut w);
                4
            }
            Event::Mouse {
                socket,
                dx,
                dy,
                buttons,
            } => {
                socket.put(&mut w);
                dx.put(&mut w);
                dy.put(&mut w);
                buttons.put(&mut w);
                5
            }
            Event::SaturnKey { code, down } => {
                code.put(&mut w);
                down.put(&mut w);
                6
            }
            Event::SaturnLeds(value) => {
                value.put(&mut w);
                7
            }
            Event::XbandKey(scan) => {
                scan.put(&mut w);
                XBAND_KEY
            }
            Event::Activator(sensors) => {
                sensors.put(&mut w);
                ACTIVATOR
            }
            Event::Ps2Byte(value) => {
                value.put(&mut w);
                8
            }
            Event::TenKey(value) => {
                value.put(&mut w);
                9
            }
            Event::Gun { secondary, input } => {
                secondary.put(&mut w);
                input.put(&mut w);
                10
            }
            Event::EaAttach { sockets, held } => {
                sockets.is_some().put(&mut w);
                sockets.unwrap_or([Socket::Empty; 4]).put(&mut w);
                held.put(&mut w);
                11
            }
            Event::EaPad { socket, pressed } => {
                socket.put(&mut w);
                pressed.put(&mut w);
                12
            }
            Event::DiskDetect(present) => {
                present.put(&mut w);
                13
            }
            Event::ConverterPause(pressed) => {
                pressed.put(&mut w);
                CONVERTER_PAUSE
            }
        };
        record
    }

    #[must_use]
    pub const fn bytes(self) -> [u8; 16] {
        self.0
    }

    #[must_use]
    pub const fn is_converter_pause(self) -> bool {
        self.0[0] == CONVERTER_PAUSE
    }

    /// # Errors
    /// Returns an error for unknown tags, invalid fields or nonzero padding.
    pub fn event(self) -> Result<Event, StateError> {
        fn read<T: Pod>(r: &mut &[u8], mut seed: T) -> Result<T, StateError> {
            seed.get(r)?;
            Ok(seed)
        }
        let mut r = &self.0[1..];
        let event = match self.0[0] {
            0 => Event::Attach(read(&mut r, Attachment::single(Accessory::Empty, 0))?),
            1 => Event::ExternalLines {
                mask: read(&mut r, 0)?,
                high: read(&mut r, 0)?,
            },
            2 => Event::Receive {
                data: read(&mut r, 0)?,
                error: read(&mut r, false)?,
            },
            3 => Event::Pad(read(&mut r, 0)?),
            4 => Event::TapPad {
                socket: read(&mut r, 0)?,
                pressed: read(&mut r, 0)?,
            },
            5 => Event::Mouse {
                socket: read(&mut r, 0)?,
                dx: read(&mut r, 0)?,
                dy: read(&mut r, 0)?,
                buttons: read(&mut r, 0)?,
            },
            6 => Event::SaturnKey {
                code: read(&mut r, 0)?,
                down: read(&mut r, false)?,
            },
            7 => Event::SaturnLeds(read(&mut r, 0)?),
            8 => Event::Ps2Byte(read(&mut r, 0)?),
            9 => Event::TenKey(read(&mut r, [0; 10])?),
            10 => Event::Gun {
                secondary: read(&mut r, false)?,
                input: read(
                    &mut r,
                    GunInput {
                        x: 0,
                        y: 0,
                        offscreen: false,
                        buttons: 0,
                    },
                )?,
            },
            11 => {
                let present = read(&mut r, false)?;
                let sockets = read(&mut r, [Socket::Empty; 4])?;
                if !present && sockets != [Socket::Empty; 4] {
                    return Err(StateError::InvalidScalar);
                }
                Event::EaAttach {
                    sockets: present.then_some(sockets),
                    held: read(&mut r, [0; 4])?,
                }
            }
            12 => Event::EaPad {
                socket: read(&mut r, 0)?,
                pressed: read(&mut r, 0)?,
            },
            13 => Event::DiskDetect(read(&mut r, false)?),
            CONVERTER_PAUSE => Event::ConverterPause(read(&mut r, false)?),
            XBAND_KEY => {
                let scan = read(&mut r, [0; 8])?;
                if scan[0] == 0 || !crate::xband::valid_scan(scan) {
                    return Err(StateError::InvalidScalar);
                }
                Event::XbandKey(scan)
            }
            ACTIVATOR => Event::Activator(read(&mut r, 0)?),
            _ => return Err(StateError::InvalidScalar),
        };
        if r.iter().any(|&b| b != 0) {
            return Err(StateError::InvalidScalar);
        }
        Ok(event)
    }
}

impl Pod for InputRecord {
    const WIRE_LEN: usize = 16;

    fn put<W: Put>(&self, w: &mut W) {
        self.0.put(w);
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.0.get(r)?;
        self.event().map(|_| ())
    }

    fn describe<W: Put>(w: &mut W) {
        w.put(b"MDIO:host:v1;");
    }
}
