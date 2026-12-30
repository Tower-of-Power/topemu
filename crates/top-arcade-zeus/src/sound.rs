// SPDX-License-Identifier: MPL-2.0
//! DCS2 ROM population and PIC pins (references 2, 4 and 5).
//! The DCS command drives IRQ2 until DM 0400 is written. One frame
//! comprises two successive SPORT1 transfers. At divider 7 each word
//! takes 256 DSP clocks. Preserve lane order pending U-6361.
use alloc::sync::Arc;
use top_adsp21xx::{Adsp21xx, Adsp21xxBus, Cycle, Model};
use top_dcs::{DcsBoard, Variant};
use top_pic16c5x::{Pic16c5x, Pic16c5xBus, Port};
use top_state::MemId;

pub(crate) struct Sound {
    pub cpu: Adsp21xx,
    pub dcs: DcsBoard,
    pub first: Option<i16>,
}

struct Link<'a> {
    board: &'a mut DcsBoard,
    sample: Option<i16>,
}

impl Adsp21xxBus for Link<'_> {
    fn read_pm(&mut self, address: u16) -> u32 {
        self.board.read_pm(address)
    }
    fn write_pm(&mut self, address: u16, value: u32) {
        self.board.write_pm(address, value);
    }
    fn read_dm(&mut self, address: u16) -> u16 {
        self.board.read_dm(address)
    }
    fn write_dm(&mut self, address: u16, value: u16) {
        self.board.write_dm(address, value);
    }
    fn boot_rom_read(&mut self, offset: u16) -> u8 {
        self.board.boot_rom_read(offset)
    }
    fn sport_tx(&mut self, port: u8, word: u16) {
        if port == 1 {
            self.sample = Some(i16::from_le_bytes(word.to_le_bytes()));
        }
    }
    fn external_period(&self, port: u8) -> u32 {
        if port == 1 { 256 } else { 0 }
    }
}

impl Sound {
    pub fn new(rom: Arc<[u8]>) -> Self {
        let id = |number| MemId {
            path: [number, 0, 0, 0],
            key: 1,
        };
        Self {
            cpu: Adsp21xx::new(Model::Adsp2104, id(4)),
            dcs: DcsBoard::new(Variant::Dcs2Rom, id(5), rom),
            first: None,
        }
    }

    pub fn reset(&mut self, asserted: bool) {
        self.cpu.reset_line(asserted);
        self.dcs.reset_line(asserted);
        if asserted {
            self.first = None;
        }
    }

    pub fn status(&self) -> u16 {
        (self.dcs.peek_dm(0x402) & 0xff00)
            | (u16::from(self.dcs.input_empty()) << 7)
            | (u16::from(self.dcs.output_full()) << 6)
            | 0x8
    }

    pub fn clock(&mut self) -> (Cycle, Option<[i16; 2]>) {
        self.cpu.set_irq2(self.dcs.irq2());
        let mut link = Link {
            board: &mut self.dcs,
            sample: None,
        };
        let cycle = self.cpu.step(&mut link);
        let frame = link.sample.and_then(|sample| {
            if let Some(first) = self.first.take() {
                Some([first, sample])
            } else {
                self.first = Some(sample);
                None
            }
        });
        (cycle, frame)
    }
}

/// Explicit test wiring. No pin assignment or oscillator is established
/// for the physical U76 (U-6362). Unconnected pins cannot assert ready.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PicWiring {
    #[default]
    Disconnected,
    /// RA0–3 request, RC0 strobe, RB0–7 response, RC1 ready.
    Diagnostic { oscillator_hz: u32 },
}

pub(crate) struct PicPins {
    pub request: u8,
}

impl Pic16c5xBus for PicPins {
    fn read_port(&mut self, port: Port) -> u8 {
        match port {
            Port::A => self.request & 0xf,
            Port::B => 0xff,
            Port::C => 0xfe | ((self.request >> 4) & 1),
        }
    }

    fn write_port(&mut self, _port: Port, _value: u8, _tris: u8) {
        // The PIC already checkpoints both output latches and TRIS.
    }
}

pub(crate) fn response(pic: &Pic16c5x) -> u16 {
    let state = pic.state();
    let driven = |port: Port| state.port_latch[port.index()] & !state.tris[port.index()];
    u16::from(driven(Port::B)) | (u16::from(driven(Port::C) & 0x2) << 7)
}
