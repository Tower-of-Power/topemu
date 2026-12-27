// SPDX-License-Identifier: MPL-2.0
//! PC-FX gate array — two serial controller ports (K-port).
//!
//! # Used in
//! The PC-FX and PC-FXGA share the two controller ports.
//!
//! # Overview
//! Each port samples its device after 1536 master clocks. The ports keep
//! independent data and END latches and share interrupt source 4. \[1]\[2]
//!
//! # Register / port map
//! Within 000–0FF, bit 7 selects the port. Bits 6 and 1 select the read
//! register. Writes ignore bit 1. \[1]
//! ```text
//! A & 42   Read                       Write
//! 00       END (bit 3)                IOS, MOD, TRG (bits 2..0)
//! 02       Data high                  IOS, MOD, TRG
//! 40       Data low, acknowledge      Ignored
//! 42       Data high                  Ignored
//! ```
//!
//! # Behaviour and quirks
//! 1. A rising TRG starts or restarts the countdown. Clearing TRG leaves
//!    the deadline intact. At completion a CPU read sees the new word,
//!    and either byte of the low half clears END (single-source, Mednafen
//!    for the trigger and acknowledge rules, board ordering per \[2]). \[1]
//! 2. A completed word survives acknowledgment and device changes. Its
//!    signature identifies the device at sampling time. An empty port
//!    returns zero, a pad reports only the defined switches and a mouse
//!    reports two buttons and two axes in -127..=127 (consensus). \[1]
//! 3. Reset drops the IRQ without clearing END, data or a running transfer
//!    (single-source, Mednafen). Only cold power starts both latches empty. \[1]
//!
//! # Known unknowns
//! - U-1715: transfer timing, END acknowledgment and mouse button order.
//! - U-1719: reset scope on hardware.
//!
//! # References
//! 1. [Board specification](super::board), K-port map and notes 13–16, 21.
//!    Mednafen 1.32.1 (archive pinned there), `src/pcfx/input.cpp:221-367`,
//!    `src/pcfx/input/gamepad.cpp:52-55,103-126`, `src/pcfx/input/mouse.cpp:54-93`.
//! 2. ADR-0037 §§4.2–4.3, 8 (exclusive cuts and the saved controller state).

use top_state::{Pod, pod_enum};
use top_time::PcfxTimebase;

use super::board::{PCFX_KPORT_TRANSFER_CLOCKS, PCFX_MOUSE_SIGNATURE, PCFX_PAD_SIGNATURE};

#[cfg(test)]
mod tests;

const TRIGGER: u8 = 1;
const END: u16 = 8;
const TRANSFER: u64 = PCFX_KPORT_TRANSFER_CLOCKS as u64 * PcfxTimebase::CLOCK;
pub(super) const PAD_MASK: u16 = 0x5fff;
const PAD_TAG: u32 = (PCFX_PAD_SIGNATURE as u32) << 28;
const MOUSE_TAG: u8 = PCFX_MOUSE_SIGNATURE << 4;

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
            PcfxPortDevice::Pad => PAD_TAG | u32::from(self.buttons),
            PcfxPortDevice::Mouse => {
                let x = self.x.clamp(-127, 127);
                let y = self.y.clamp(-127, 127);
                self.x -= x;
                self.y -= y;
                u32::from_le_bytes([
                    y.to_le_bytes()[0],
                    x.to_le_bytes()[0],
                    self.buttons.to_le_bytes()[0],
                    MOUSE_TAG,
                ])
            }
        }
    }

    fn valid_latch(&self) -> bool {
        // A device swap changes the live inputs but leaves the old word readable.
        let [y, x, buttons, tag] = self.data.to_le_bytes();
        if tag == MOUSE_TAG {
            buttons <= 3 && x != 0x80 && y != 0x80
        } else {
            self.data == 0 || self.data & !u32::from(PAD_MASK) == PAD_TAG
        }
    }

    fn valid(&self, cut: u64) -> bool {
        let input_valid = match self.device {
            PcfxPortDevice::None => self.buttons == 0 && self.x == 0 && self.y == 0,
            PcfxPortDevice::Pad => self.buttons & !PAD_MASK == 0 && self.x == 0 && self.y == 0,
            PcfxPortDevice::Mouse => self.buttons <= 3,
        };
        if !input_valid || self.control > 7 || !self.valid_latch() {
            return false;
        }

        // A completion at the cut has not run yet. A new trigger can be
        // written on the previous completion's clock, after device service.
        let completed = self.end || self.data != 0;
        if completed && cut <= TRANSFER {
            return false;
        }
        match self.deadline {
            None => self.control & TRIGGER == 0,
            Some(edge) => {
                let earliest = if completed { 2 * TRANSFER } else { TRANSFER };
                // The triggering write must already be behind the exclusive cut.
                edge >= earliest && super::valid_clock_deadline(edge, cut, TRANSFER - 1)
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
            && self.ports.iter().all(|port| port.valid(cut))
    }
}
