// SPDX-License-Identifier: MPL-2.0
//! PC-FX controller serial ports, ports 000–0FF, with pad and mouse latches.
//! The transfer and result format follow [board notes 13–17](super::board).
//! U-1715 tracks timing, END acknowledgment and mouse button ordering.

use top_state::{Pod, pod_enum};
use top_time::PcfxTimebase;

use super::board::{PCFX_KPORT_TRANSFER_CLOCKS, PCFX_MOUSE_SIGNATURE, PCFX_PAD_SIGNATURE};

const TRIGGER: u8 = 1;
const END: u16 = 8;
const TRANSFER: u64 = PCFX_KPORT_TRANSFER_CLOCKS as u64 * PcfxTimebase::CLOCK;
pub(super) const PAD_MASK: u16 = 0x5fff;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PcfxPortDevice {
    #[default]
    None = 0,
    Pad = 1,
    Mouse = 2,
}

pod_enum!(PcfxPortDevice: u8 { None = 0, Pad = 1, Mouse = 2 });

#[derive(Clone, Copy, Pod)]
pub(super) struct Port {
    #[id(1)]
    pub device: PcfxPortDevice,
    #[id(2)]
    pub buttons: u16,
    #[id(3)]
    pub x: i32,
    #[id(4)]
    pub y: i32,
    #[id(5)]
    control: u8,
    #[id(6)]
    end: bool,
    #[id(7)]
    data: u32,
    #[id(8)]
    deadline: Option<u64>,
}

impl Port {
    const POWER_ON: Self = Self {
        // The host plugs a device in after power-on. An empty port has no input.
        device: PcfxPortDevice::None,
        buttons: 0,
        x: 0,
        y: 0,
        // Control, END and the data latch are zero at power-on only (board
        // note 21). The manual starts IOS and MOD at 1 (U-1715).
        control: 0,
        end: false,
        data: 0,
        // No transfer has been triggered.
        deadline: None,
    };

    pub fn set_device(&mut self, device: PcfxPortDevice) {
        self.device = device;
        self.buttons = 0;
        self.x = 0;
        self.y = 0;
    }

    pub fn mouse(&mut self, buttons: u16, x: i32, y: i32) {
        if self.device == PcfxPortDevice::Mouse {
            self.buttons = buttons;
            self.x = self.x.saturating_add(x);
            self.y = self.y.saturating_add(y);
        }
    }

    fn word(&mut self) -> u32 {
        match self.device {
            PcfxPortDevice::None => 0,
            PcfxPortDevice::Pad => (u32::from(PCFX_PAD_SIGNATURE) << 28) | u32::from(self.buttons),
            PcfxPortDevice::Mouse => {
                let x = self.x.clamp(-127, 127);
                let y = self.y.clamp(-127, 127);
                self.x -= x;
                self.y -= y;
                u32::from_le_bytes([
                    y.to_le_bytes()[0],
                    x.to_le_bytes()[0],
                    self.buttons.to_le_bytes()[0],
                    PCFX_MOUSE_SIGNATURE << 4,
                ])
            }
        }
    }
}

#[derive(Clone, Copy, Pod)]
pub(super) struct KPort {
    #[id(1)]
    pub ports: [Port; 2],
    #[id(2)]
    pub irq: bool,
}

impl KPort {
    /// Cold start. A machine reset only drops the interrupt line (board note 21).
    pub const POWER_ON: Self = Self {
        ports: [Port::POWER_ON; 2],
        // The line follows END, and neither port has completed a transfer.
        irq: false,
    };

    pub fn next_edge(self) -> u64 {
        self.ports
            .iter()
            .filter_map(|p| p.deadline)
            .min()
            .unwrap_or(u64::MAX)
    }

    pub fn service(&mut self, at: u64) {
        for port in &mut self.ports {
            if port.deadline == Some(at) {
                port.data = port.word();
                port.deadline = None;
                port.control &= !TRIGGER;
                port.end = true;
                self.irq = true;
            }
        }
    }

    pub const fn peek(self, address: u32) -> u16 {
        let port = self.ports[((address >> 7) & 1) as usize];
        let [a, b, c, d] = port.data.to_le_bytes();
        match address & 0x42 {
            0 => {
                if port.end {
                    END
                } else {
                    0
                }
            }
            0x40 => u16::from_le_bytes([a, b]),
            _ => u16::from_le_bytes([c, d]),
        }
    }

    pub fn acknowledge(&mut self, address: u32) {
        if address & 0x42 == 0x40 {
            self.ports[((address >> 7) & 1) as usize].end = false;
        }
        self.irq &= self.ports.iter().any(|port| port.end);
    }

    pub fn write(&mut self, address: u32, data: u8, at: u64) {
        if address & 0x40 == 0 {
            let port = &mut self.ports[((address >> 7) & 1) as usize];
            if data & !port.control & TRIGGER != 0 {
                port.deadline = Some(at + TRANSFER);
            }
            port.control = data & 7;
        }
    }

    pub fn valid(self, cut: u64) -> bool {
        (!self.irq || self.ports.iter().any(|p| p.end))
            && self.ports.iter().all(|p| {
                let input_valid = match p.device {
                    PcfxPortDevice::None => p.buttons == 0 && p.x == 0 && p.y == 0,
                    PcfxPortDevice::Pad => p.buttons & !PAD_MASK == 0 && p.x == 0 && p.y == 0,
                    PcfxPortDevice::Mouse => p.buttons <= 3,
                };
                input_valid
                    && p.control <= 7
                    && (p.control & TRIGGER == 0 || p.deadline.is_some())
                    && p.deadline
                        .is_none_or(|edge| super::valid_clock_deadline(edge, cut, TRANSFER))
            })
    }
}
