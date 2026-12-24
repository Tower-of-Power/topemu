// SPDX-License-Identifier: MPL-2.0
//! Transactions between the host and the devices.

use crate::{Command, Data, Link, REGISTER_IDENTITY};

/// A device on the bus. The bus handles register 3, addresses, collisions
/// and service requests; the device supplies its own registers.
pub trait Device {
    /// The common part.
    fn link(&self) -> &Link;

    /// The common part, for changes by the bus.
    fn link_mut(&mut self) -> &mut Link;

    /// The device-specific part of a reset. The link is already reset.
    fn reset(&mut self);

    /// Drops pending data.
    fn flush(&mut self);

    /// The answer to a Talk to register 0, 1 or 2, or nothing to let the
    /// host time out (quirk 1). This changes nothing: the answer may be lost
    /// in a collision.
    fn talk(&self, register: u8) -> Option<Data>;

    /// The answer that [`Device::talk`] gave has arrived.
    fn sent(&mut self, register: u8);

    /// Data for register 0, 1 or 2.
    fn listen(&mut self, register: u8, data: &Data);

    /// New data waits in register 0.
    fn wants_service(&self) -> bool;

    /// The device can work with this handler ID (quirk 6). The link still
    /// holds the old one.
    fn knows_handler(&self, handler: u8) -> bool;

    /// The key or button that singles out one of several equal devices is
    /// pressed.
    fn activator_pressed(&self) -> bool {
        false
    }

    /// The host asked for a self-test.
    fn self_test(&mut self) {}
}

/// A borrowed device, for owners that keep their devices apart.
impl<D: Device> Device for &mut D {
    fn link(&self) -> &Link {
        (**self).link()
    }

    fn link_mut(&mut self) -> &mut Link {
        (**self).link_mut()
    }

    fn reset(&mut self) {
        (**self).reset();
    }

    fn flush(&mut self) {
        (**self).flush();
    }

    fn talk(&self, register: u8) -> Option<Data> {
        (**self).talk(register)
    }

    fn sent(&mut self, register: u8) {
        (**self).sent(register);
    }

    fn listen(&mut self, register: u8, data: &Data) {
        (**self).listen(register, data);
    }

    fn wants_service(&self) -> bool {
        (**self).wants_service()
    }

    fn knows_handler(&self, handler: u8) -> bool {
        (**self).knows_handler(handler)
    }

    fn activator_pressed(&self) -> bool {
        (**self).activator_pressed()
    }

    fn self_test(&mut self) {
        (**self).self_test();
    }
}

/// What the host saw.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Outcome {
    /// The command that was sent.
    pub command: Command,
    /// The data that crossed the bus: the answer to a Talk, or what the host
    /// sent for a Listen.
    pub data: Option<Data>,
    /// A device asked for service.
    pub service_request: bool,
}

impl Outcome {
    /// Nominal length of the transaction in microseconds.
    #[must_use]
    pub fn duration_us(&self) -> u32 {
        const ATTENTION: u32 = 800;
        const SYNC: u32 = 65;
        const BIT: u32 = 100;
        const STOP: u32 = 65;
        const STOP_WITH_SERVICE: u32 = 300;
        const WAIT: u32 = 200;
        const LONGEST_WAIT: u32 = 260;

        let stop = if self.service_request {
            STOP_WITH_SERVICE
        } else {
            STOP
        };
        let data = match (self.command, &self.data) {
            (_, Some(data)) => {
                let bits = data.as_slice().iter().map(|_| 8).sum::<u32>();
                WAIT + BIT + bits * BIT + STOP
            }
            (Command::Talk { .. }, None) => LONGEST_WAIT,
            _ => 0,
        };
        ATTENTION + SYNC + 8 * BIT + stop + data
    }
}

/// Runs one transaction. `data` is what the host sends for a Listen; other
/// commands ignore it. A machine with devices of several kinds puts them in an
/// enum that implements [`Device`].
pub fn transact<D: Device>(devices: &mut [D], command: u8, data: Option<Data>) -> Outcome {
    let command = Command::from_byte(command);
    // Quirk 5. The request comes in the stop bit of the command, before the
    // command has any effect.
    let service_request = command.address().is_some_and(|address| {
        devices.iter().any(|device| {
            let link = device.link();
            link.address != address && link.service_enabled && device.wants_service()
        })
    });
    let data = match command {
        Command::SendReset => {
            for device in devices {
                device.link_mut().reset();
                device.reset();
            }
            None
        }
        Command::Flush { address } => {
            for device in at(devices, address) {
                device.flush();
            }
            None
        }
        Command::Talk { address, register } => talk(devices, address, register),
        Command::Listen { address, register } => {
            if let Some(data) = &data {
                for device in at(devices, address) {
                    if register == REGISTER_IDENTITY {
                        listen_identity(device, data);
                    } else {
                        device.listen(register, data);
                    }
                }
            }
            data
        }
        Command::Reserved => None,
    };
    Outcome {
        command,
        data,
        service_request,
    }
}

fn at<D: Device>(devices: &mut [D], address: u8) -> impl Iterator<Item = &mut D> {
    devices
        .iter_mut()
        .filter(move |device| device.link().address == address)
}

fn answer(device: &impl Device, register: u8) -> Option<Data> {
    if register == REGISTER_IDENTITY {
        Some(device.link().identity())
    } else {
        device.talk(register)
    }
}

/// Quirks 2 to 4.
fn talk<D: Device>(devices: &mut [D], address: u8, register: u8) -> Option<Data> {
    if register == REGISTER_IDENTITY {
        for device in at(devices, address) {
            device.link_mut().stir();
        }
    }
    let winner = at(devices, address)
        .filter_map(|device| answer(device, register))
        .min_by(|left, right| left.as_slice().cmp(right.as_slice()))?;
    for device in at(devices, address) {
        let Some(own) = answer(device, register) else {
            continue;
        };
        let whole = own == winner;
        device.link_mut().collided = !whole;
        if whole && register != REGISTER_IDENTITY {
            device.sent(register);
        }
    }
    Some(winner)
}

/// A Listen to register 3.
fn listen_identity(device: &mut impl Device, data: &Data) {
    let [high, handler] = data.first_word().to_be_bytes();
    let address = high & 0x0F;
    let free = !device.link().collided;
    match handler {
        0x00 => {
            let link = device.link_mut();
            link.address = address;
            link.service_enabled = high & 0x20 != 0;
        }
        0xFD if free && device.activator_pressed() => device.link_mut().address = address,
        0xFE if free => device.link_mut().address = address,
        0xFD | 0xFE => {}
        0xFF => device.self_test(),
        _ => {
            if device.knows_handler(handler) {
                device.link_mut().handler = handler;
            }
        }
    }
}
