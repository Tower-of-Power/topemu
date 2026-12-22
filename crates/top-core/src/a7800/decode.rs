// SPDX-License-Identifier: MPL-2.0
//! Address priority and INPTCTRL routing for the map specified in `board.rs`.

use top_6502::Direction;
use top_state::Pod;
use top_time::A7800Timebase;

use super::{BusMaster, Machine, video::FrameEnd};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(super) struct Control {
    #[id(1)]
    pub(super) bits: u8,
    #[id(2)]
    pub(super) writes: u8,
}

impl Control {
    pub(super) const fn locked(self) -> bool {
        self.bits & 1 != 0
    }

    pub(super) const fn maria(self) -> bool {
        self.bits & 2 != 0
    }

    const fn bios(self) -> bool {
        self.bits & 4 == 0
    }

    pub(super) const fn tia_video(self) -> bool {
        self.bits & 8 != 0
    }

    pub(super) const fn fallback(self) -> bool {
        self.locked() && !self.maria()
    }

    fn write(&mut self, data: u8) {
        self.bits = data & 15;
        self.writes = (self.writes + 1).min(2);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub(super) enum Target {
    Tia = 0,
    Maria = 1,
    Sram = 2,
    Riot = 3,
    Bios = 4,
    Cart = 5,
    #[default]
    Open = 6,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(super) struct Decode {
    #[id(1)]
    pub(super) target: Target,
    #[id(2)]
    pub(super) address: u16,
    #[id(3)]
    pub(super) inptctrl: bool,
}

impl Decode {
    pub(super) const fn new(control: Control, address: u16, master: BusMaster, read: bool) -> Self {
        let pins = address & 0x1fff;
        let (target, selected) = if control.maria() {
            match address {
                0..=0x31f if address & 0xe0 == 0 => (Target::Tia, address & 31),
                0x20..=0x33f if address & 0xe0 == 0x20 => (Target::Maria, address & 31),
                0x0040..=0x00ff | 0x0140..=0x01ff => (Target::Sram, address + 0x800),
                0x1800..=0x27ff => (Target::Sram, address - 0x1800),
                0x0280..=0x02ff | 0x0380..=0x03ff => (Target::Riot, 0x200 | (address & 0x7f)),
                0x0480..=0x04ff | 0x0580..=0x05ff => (Target::Riot, address & 0x7f),
                0xc000..=0xffff if read && control.bios() => (Target::Bios, address),
                _ => (Target::Cart, address),
            }
        } else if read && control.bios() && address >= 0xc000 {
            (Target::Bios, address)
        } else if pins & 0x1000 != 0 {
            if control.bios() {
                (Target::Open, pins)
            } else {
                (Target::Cart, pins)
            }
        } else if pins & 0x80 == 0 {
            (Target::Tia, pins & 0x3f)
        } else {
            (Target::Riot, pins)
        };
        let latch_window = if control.maria() {
            address & 0xfce0 == 0
        } else {
            pins & 0x1ce0 == 0
        };
        Self {
            target,
            address: selected,
            inptctrl: !read
                && matches!(master, BusMaster::Sally)
                && !control.locked()
                && latch_window,
        }
    }

    pub(super) const fn period(self, control: Control) -> u64 {
        if !control.maria() || matches!(self.target, Target::Riot | Target::Tia) {
            A7800Timebase::CPU_SLOW
        } else {
            A7800Timebase::CPU_FAST
        }
    }
}

impl Machine {
    pub(super) fn peek(&self, decode: Decode, address: u16, master: BusMaster) -> u8 {
        if matches!(master, BusMaster::Maria) && address < 0x20 {
            return 0;
        }
        let bus = &self.bus;
        match decode.target {
            Target::Sram => bus.ram.bytes()[usize::from(decode.address)],
            Target::Bios => bus.bios.read(decode.address),
            Target::Tia => bus.tia_read(decode.address),
            Target::Maria => self.maria.read_register(decode.address),
            Target::Riot => bus
                .riot
                .peek(decode.address, bus.ports.swcha(), bus.ports.switches),
            Target::Cart => self
                .bus
                .sound
                .read(decode.address)
                .or_else(|| bus.cart.read(master, decode.address))
                .unwrap_or(bus.residue),
            Target::Open => bus.residue,
        }
    }

    pub(super) fn transfer(
        &mut self,
        decoded: Decode,
        address: u16,
        direction: Direction,
        at: u64,
    ) -> u8 {
        let data = match direction {
            Direction::Read if decoded.target == Target::Riot => {
                let bus = &mut self.bus;
                bus.riot
                    .read(decoded.address, bus.ports.swcha(), bus.ports.switches)
            }
            Direction::Read => self.peek(decoded, address, BusMaster::Sally),
            Direction::Write(data) => {
                self.write(decoded, data, at);
                data
            }
        };
        self.bus.residue = data;
        data
    }

    fn write(&mut self, decoded: Decode, data: u8, at: u64) {
        let control = self.bus.control;
        if decoded.inptctrl {
            self.bus.control.write(data);
            self.maria.set_board_enabled(self.bus.control.maria());
            if self.bus.control.fallback() {
                self.board.end_frame(at + 1, FrameEnd::Atari2600HandOff);
            }
            if self.bus.control.tia_video() {
                self.board.tia_selected = true;
            }
        }
        match decoded.target {
            Target::Sram => {
                assert!(self.bus.ram.set(usize::from(decoded.address), data));
            }
            Target::Maria => self.maria.write_register(decoded.address, data),
            Target::Riot => self.bus.riot.write(decoded.address, data),
            Target::Tia => {
                let register = u8::try_from(decoded.address).expect("decoded TIA register");
                if register == 1
                    || (control.locked()
                        && control.maria()
                        && top_tia::audio::Audio::decodes(register))
                {
                    self.bus.tia.pending = Some([register, data]);
                }
            }
            Target::Cart => {
                if !self.bus.sound.write(decoded.address, data) {
                    self.bus.cart.write(decoded.address, data);
                }
            }
            Target::Bios | Target::Open => {}
        }
        self.bus.publish_triggers();
    }
}
