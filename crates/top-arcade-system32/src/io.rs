// SPDX-License-Identifier: MPL-2.0
//! Sega 315-5296, MSM6253 and serial 93C46.
//!
//! ## Used in
//! System 32 JAMMA and 837-7968 expansion, including driving controls.
//!
//! ## Overview and port map
//! Even offsets 00..0E sample ports A..H, 10..16 identify the part,
//! 18/1C read control, 1A/1E read direction. Only the upper aliases
//! program them. D5..7 drive CS, clock and DI. F7 samples DO. The ADC
//! uses 50..56 and four-player parallel inputs use 60..64 \[1]\[2].
//!
//! ## Behaviour and quirks
//! 1. Input latches preload future outputs. Count meter rising edges on
//!    the driven pins, including changes in direction \[1].
//! 2. Selecting any ADC channel captures a byte. Reads on any channel
//!    shift it MSB first. Steering rests at 80 hex \[2].
//! 3. Use the shared 64-word part. Rising clocks advance the shifter,
//!    deselect discards partial commands and programming has an
//!    independent deadline in board ticks \[3].
//!
//! ## Known unknowns
//! - U-5720 covers EEPROM part and program time.
//! - U-5722 covers pin sampling, analog limits and output clock mode.
//!
//! ## References
//! Single-source, docs/research/system32/README.md:156-254, MAME
//! ec9abd86c6c9029f67e9cf4908ef5426b78d3eab.
//! - \[1] src/mame/sega/315_5296.cpp:64-169, segas32.cpp:808-855,1294-1345.
//! - \[2] src/devices/machine/msm6253.cpp:81-132,
//!   src/mame/sega/segas32.cpp:1491-1621,2073-2152,2305-2396.
//! - \[3] src/devices/machine/eepromser.cpp:377-429,623-667,1100.
//!   See also crates/top-eeprom-93c46/src/lib.rs:4-47,244-292.

use crate::Cabinet;
use top_eeprom_93c46::{Eeprom93c46, Organization, Timing};
use top_state::{MemId, Pod, Stateful};

/// Contact closures are high. Player bits 0..2 are actions, 4..7 are
/// down, up, right and left. The driving panel uses A1 for lights, A2
/// for the wiper. ADC inputs are steering, accelerator, brake and aux.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Inputs {
    #[id(1)]
    pub players: [u8; 4],
    #[id(2)]
    pub starts: u8,
    #[id(3)]
    pub coins: u8,
    /// Service, test, board service and board test in ascending order.
    #[id(4)]
    pub switches: u8,
    #[id(5)]
    pub analog: [u8; 4],
}

impl Default for Inputs {
    fn default() -> Self {
        Self {
            players: [0; 4],
            starts: 0,
            coins: 0,
            switches: 0,
            analog: [0x80, 0, 0, 0],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Outputs {
    pub meters: [u64; 2],
    pub start_lamp: bool,
    pub port_g: u8,
}

#[derive(Clone, Copy, Pod)]
pub(super) struct Pins {
    #[id(1)]
    latch: [u8; 8],
    #[id(2)]
    directions: u8,
    #[id(3)]
    control: u8,
    #[id(4)]
    adc: u8,
    #[id(5)]
    meters: [u64; 2],
    #[id(6)]
    pub inputs: Inputs,
}

impl Pins {
    fn driven(self, port: usize) -> u8 {
        if self.directions & (1 << port) != 0 {
            self.latch[port]
        } else {
            0
        }
    }

    pub fn released(self) -> bool {
        self.control & 4 != 0
    }
}

pub(super) struct Io {
    pub memory: Eeprom93c46,
    pub pins: Pins,
}

impl Io {
    pub fn new(timing: Timing) -> Self {
        Self {
            memory: Eeprom93c46::new(
                MemId {
                    path: [3, 0, 0, 0],
                    key: 1,
                },
                Organization::X16,
                timing,
                &[0xff; 128],
            ),
            pins: Pins {
                latch: [0; 8],
                directions: 0,
                control: 0,
                adc: 0,
                meters: [0; 2],
                inputs: Inputs::default(),
            },
        }
    }

    pub fn seed(&mut self, bytes: &[u8; 128]) {
        self.memory
            .blocks_mut(|array| assert!(array.write(0, bytes)));
    }

    pub fn reset(&mut self, tick: u64) {
        self.write(Cabinet::Standard, 0x1e, 0, tick);
        self.pins.latch = [0; 8];
        self.pins.control = 0;
        self.pins.adc = 0;
    }

    pub fn outputs(&self) -> Outputs {
        Outputs {
            meters: self.pins.meters,
            start_lamp: self.pins.driven(3) & 4 != 0,
            port_g: self.pins.driven(6),
        }
    }

    pub fn display(&self) -> bool {
        self.pins.control & 2 != 0
    }

    pub fn bank(&self) -> u8 {
        self.pins.driven(7)
    }

    pub fn read(&mut self, cabinet: Cabinet, dips: u8, port: usize) -> u8 {
        let p = &mut self.pins;
        let inputs = p.inputs;
        let index = port >> 1;
        let expanded = matches!(cabinet, Cabinet::FourPlayer | Cabinet::FourCoin);
        match port {
            0..=14 if p.directions & (1 << index) != 0 => p.latch[index],
            0 if cabinet == Cabinet::Driving => !(inputs.players[0] & 6),
            2 if cabinet == Cabinet::Driving => 0xff,
            0 | 2 => !(inputs.players[index] & 0xf7),
            8 => {
                let coins = if cabinet == Cabinet::FourCoin {
                    (inputs.coins >> 1 & 4) | (inputs.coins << 1 & 8)
                } else {
                    (inputs.coins & 3) << 2
                };
                !(inputs.switches & 3 | coins | (inputs.starts & 3) << 4)
            }
            10 => {
                (dips & 15)
                    | 0x40
                    | (!inputs.switches & 0x0c) << 2
                    | u8::from(self.memory.data_out()) << 7
            }
            16..=22 => b"SEGA"[index - 8],
            24 | 28 => p.control,
            26 | 30 => p.directions,
            0x50..=0x56 if cabinet == Cabinet::Driving => {
                let bit = p.adc & 128;
                p.adc <<= 1;
                bit | 127
            }
            0x60 | 0x62 if expanded => !(inputs.players[index - 46] & 0xf7),
            0x64 if expanded => {
                let coins = if cabinet == Cabinet::FourCoin {
                    (inputs.coins << 1 & 4) | (inputs.coins << 3 & 8)
                } else {
                    0
                };
                !(inputs.starts >> 2 & 3 | coins)
            }
            _ => 0xff,
        }
    }

    pub fn write(&mut self, cabinet: Cabinet, port: usize, value: u8, tick: u64) {
        let p = &mut self.pins;
        let old = p.driven(3);
        match port {
            0..=14 => p.latch[port >> 1] = value,
            28 => p.control = value,
            30 => p.directions = value,
            0x50..=0x56 if cabinet == Cabinet::Driving => {
                p.adc = p.inputs.analog[(port - 0x50) >> 1];
            }
            _ => return,
        }
        let new = p.driven(3);
        for (i, counter) in p.meters.iter_mut().enumerate() {
            if new & !old & (1 << i) != 0 {
                *counter = counter.wrapping_add(1);
            }
        }
        if new != old {
            self.memory
                .drive(tick, new & 32 != 0, new & 64 != 0, new & 128 != 0);
        }
    }
}
