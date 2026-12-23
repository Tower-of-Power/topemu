// SPDX-License-Identifier: MPL-2.0
//! CPU transfers on the board, over the decode of `top_a7800::decode`.

use top_6502::{Direction, Proposal};
use top_a2600::cart::Cartridge;

use super::{BusMaster, Machine, video::FrameEnd};

pub(super) use top_a7800::decode::{Control, Decode};
pub use top_a7800::decode::{MemoryLocation, Target};

impl Machine {
    pub(super) fn peek(&self, decode: Decode, address: u16, master: BusMaster, at: u64) -> u8 {
        if matches!(master, BusMaster::Maria) && address < 0x20 {
            return 0;
        }
        let maria_status = if decode.target == Target::Maria && decode.address == 8 {
            self.maria.read_register(8)
        } else {
            0
        };
        self.bus.peek(decode, master, maria_status, at)
    }

    pub(super) fn transfer_cpu(&mut self, decoded: Decode, mut proposal: Proposal, at: u64) -> u8 {
        if self.bus.compat_cart.is_none() || self.bus.control.bios() {
            return self.transfer(decoded, proposal.pin_address, proposal.direction, at);
        }
        let address = proposal.pin_address;
        proposal.pin_address &= 0x1fff;
        let cart = self.bus.compat_cart.as_mut().expect("connected cartridge");
        cart.clock(at, self.parameters.timebase.ticks_per_second());
        cart.address(proposal);
        let data = if decoded.target == Target::Cart
            && proposal.pin_address & 0x1000 != 0
            && proposal.direction == Direction::Read
        {
            cart.read(proposal.pin_address, self.bus.residue)
        } else {
            self.transfer(decoded, address, proposal.direction, at)
        };
        if let Some(cart) = &mut self.bus.compat_cart {
            cart.data(proposal, data);
        }
        self.bus.residue = data;
        data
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
                    .read(decoded.address, bus.swcha(), bus.ports.switches)
            }
            Direction::Read => self.peek(decoded, address, BusMaster::Sally, at),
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
            self.maria.set_board_enabled(self.bus.control.dma_allowed());
            if !self.bus.control.dma_allowed() {
                self.board.dma_grant = None;
                self.board.nmi_edge = false;
            }
            let tia = self.bus.control.tia_video();
            self.board.tia_selected |= tia;
            self.board.maria_selected |= !tia;
            if self.bus.control.fallback() {
                self.board.handoff = Some(at + 1);
                self.bus.tia.video.timing.restart_field_detection();
                self.board
                    .end_frame(at + 1, FrameEnd::Atari2600HandOff, false, tia);
            }
        }
        match decoded.target {
            Target::Sram => {
                assert!(self.bus.ram.set(usize::from(decoded.address), data));
            }
            Target::Maria => self.maria.write_register(decoded.address, data),
            Target::Riot => {
                let before = self.bus.riot.port_a_outputs();
                self.bus.riot.write(decoded.address, data);
                self.bus
                    .port_a_changed(before, at, self.parameters.timebase);
            }
            Target::Tia => {
                let register = u8::try_from(decoded.address).expect("decoded TIA register");
                if control.fallback()
                    || register == 1
                    || (control.locked()
                        && control.maria()
                        && top_tia::audio::Audio::decodes(register))
                {
                    self.bus.tia.pending = Some([register, data]);
                }
            }
            Target::Cart if self.bus.compat_cart.is_none() && !control.fallback() => {
                let expansion_claimed = control.maria()
                    && self
                        .bus
                        .hsc
                        .as_mut()
                        .is_some_and(|hsc| match &mut self.bus.xm {
                            Some(xm) => xm.write(hsc, decoded.address, data),
                            None => hsc.write(decoded.address, data),
                        });
                if !(expansion_claimed || self.bus.sound.write(decoded.address, data)) {
                    self.bus.cart.write(decoded.address, data);
                    if let Some(chip) = &mut self.bus.bupchip {
                        chip.write(decoded.address, data);
                    }
                }
                #[cfg(test)]
                if let Some((pokey, _)) = &mut self.test_pokey
                    && decoded.address == 0x044e
                {
                    pokey.write(14, data);
                }
            }
            Target::Bios | Target::Open | Target::Cart => {}
        }
        self.bus.publish_triggers();
    }
}
