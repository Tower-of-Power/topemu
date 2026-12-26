// SPDX-License-Identifier: MPL-2.0
//! Capcom DL-1425, WE DSP16A and Z80 on the CPS-2 A-board.
//!
//! ## Overview and register map
//! A 60 MHz input clocks the DSP every eight board ticks. The Z80 runs
//! at 8 MHz with a held 250 Hz INT. All ports are memory mapped.
//!
//! ```text
//! 0000..7fff R  program       8000..bfff R   bank at 10000 + n * 4000
//! c000..cfff RW shared A      f000..ffff RW  private B
//! d000/1 W      stage hi/lo   d002 W         submit address
//! d003 W        bank D3..0    d007 R         ready D7
//! ```
//!
//! ## Behaviour and quirks
//! 1. Only a DSP input strobe accepts the request. Publish ready after
//!    that machine cycle, before coincident host writes. Single-source \[1].
//! 2. External reads fetch the old bank, returning the sample in D15..8.
//!    Program bank selection is independent. Undriven pins read high.
//!    Single-source \[1,2].
//! 3. Capture actual serial edges before gain. The 48 kHz output observes
//!    the DAC holds directly. There is no timer for the nominal 1248-cycle
//!    stereo period. Model \[1,3].
//!
//! ## Known unknowns
//! U-5641 empty banks, U-5660 command and sample pins, U-5661 serial
//! framing and physical attenuation. D3 on the main port resets the Z80
//! alone. A cabinet reset resets the entire sound chain.
//!
//! ## References
//! - \[1] docs/research/cps2/README.md:363-390, MAME
//!   ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/devices/sound/qsound.cpp:10-54,147-213,247-253,278-395.
//! - \[2] Same revision, src/mame/capcom/cps2.cpp:641-642,1134-1202,
//!   1809-1855,8650-8652,9272-9275.
//! - \[3] docs/research/cps2/plan.md:109-148, crates/top-qsound/src/lib.rs:1-45.

use crate::{Board, Event};
use top_dsp16::Bus;
use top_qsound::{Port, QSound};

struct Pins<'a, F> {
    chip: &'a mut QSound,
    samples: &'a [u8],
    emit: F,
}

impl<F: FnMut(Event)> Bus for Pins<'_, F> {
    fn interrupt(&self) -> bool {
        self.chip.interrupt()
    }

    fn parallel_read(&mut self, _: bool) -> u16 {
        self.chip.parallel_read()
    }

    fn parallel_write(&mut self, psel: bool, data: u16, drive_mask: u16) {
        self.chip.parallel_write(psel, data | !drive_mask);
    }

    fn external_read(&mut self, address: u16) -> u16 {
        self.chip.sample_read(address, |at| {
            let value = self.samples.get(at as usize).copied().unwrap_or(0xff);
            (self.emit)(Event::Sample { address: at, value });
            value
        })
    }

    fn serial_rising(&mut self, old_high: bool, data: Option<bool>, psel: bool) {
        if let Some(pair) = self.chip.serial_rising(old_high, data, psel) {
            (self.emit)(Event::Dac(pair));
        }
    }
}

impl Board {
    pub(super) fn clock_dsp(&mut self, emit: &mut impl FnMut(u64, Event)) {
        if self.regs.dsp_stopped {
            return;
        }
        let tick = self.tick();
        let pending = self.qsound.interrupt();
        let mut pins = Pins {
            chip: &mut self.qsound,
            samples: &self.media.samples,
            emit: |event| emit(tick, event),
        };
        if let Err(fault) = self.dsp.cycle(&self.media.dsp, &mut pins) {
            self.regs.dsp_stopped = true;
            emit(tick, Event::DspFault(fault));
        }
        self.qsound.synchronize();
        if pending && !self.qsound.interrupt() {
            emit(tick, Event::Ready);
        }
    }

    pub(super) fn sound_read(&self, addr: usize) -> u8 {
        match addr {
            0..=0x7fff => self.media.audio[addr],
            0x8000..=0xbfff => {
                let base = 0x1_0000 + usize::from(self.regs.bank) * 0x4000;
                self.media.audio[base + (addr & 0x3fff)]
            }
            0xc000..=0xcfff => self.shared.bytes()[addr & 0xfff],
            0xd007 => self.qsound.status(),
            0xf000..=0xffff => self.private.bytes()[addr & 0xfff],
            _ => 0xff,
        }
    }

    pub(super) fn sound_write(&mut self, addr: usize, value: u8) {
        match addr {
            0xc000..=0xcfff => assert!(self.shared.set(addr & 0xfff, value)),
            0xd000 => self.qsound.write(Port::High, value),
            0xd001 => self.qsound.write(Port::Low, value),
            0xd002 => self.qsound.write(Port::Address, value),
            0xd003 => self.regs.bank = value & 15,
            0xf000..=0xffff => assert!(self.private.set(addr & 0xfff, value)),
            _ => {}
        }
    }
}
