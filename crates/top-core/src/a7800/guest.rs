// SPDX-License-Identifier: MPL-2.0
//! Optional facts sampled at the board's existing strobe and completion edges.
//! Address resolution follows the board map and INPTCTRL routing in
//! [`super::board`] and [`super::decode`], including fitted overlays and aliases.
//! This module observes their existing hardware behavior.

use top_6502::{AccessKind, Direction, Proposal};
use top_maria::FetchKind;
use top_time::A7800TimingProfile;

use super::{
    BusMaster, Machine,
    board::Bus,
    decode::{Decode, Target},
};

/// Physical volatile byte after mirrors and cartridge page selection.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum GuestRam {
    Board(u16),
    Riot(u16),
    Cartridge(usize),
}

/// Additional evidence collected only under a guest-page subscription.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GuestBoardEvent {
    Cpu(GuestStrobe),
    Dma {
        address: u16,
        value: u8,
        ram: Option<GuestRam>,
        mapped_storage: bool,
        kind: FetchKind,
    },
    InterruptEntered {
        nmi: bool,
    },
    InterruptReturned,
    Dli {
        prior_pending: bool,
    },
    Jam {
        pc: u16,
        opcode: u8,
    },
}

/// Evidence at a committed Sally strobe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GuestStrobe {
    pub proposal: Proposal,
    pub value: u8,
    pub ram: Option<GuestRam>,
    /// Opcode strobe read from the mapped BIOS image.
    pub bios_opcode: bool,
    /// An INPTCTRL write committed the NTSC board to its 2600 fallback.
    pub ntsc_fallback: bool,
    /// Retained latch value for a conventional locked latch attempt.
    pub locked_inptctrl: Option<u8>,
    /// Old CTRL and whether the write changed effective display DMA enable.
    pub active_ctrl: Option<(u8, bool)>,
    /// Old and new cartridge ROM bank numbers, plus indexed-cycle evidence.
    pub bank: Option<(u8, u8, bool)>,
    /// Fitted POKEY index and evidence of a clocked output configured in INIT.
    pub pokey: Option<(usize, Option<u8>)>,
}

#[derive(Clone, Copy)]
pub(super) struct CpuEvidence {
    ram: Option<GuestRam>,
    bios_opcode: bool,
    inptctrl: u8,
    locked_inptctrl: bool,
    ctrl: Option<(u8, bool)>,
    bank: Option<u8>,
    pokey: bool,
}

impl Bus {
    fn guest_cart_overlay(&self, address: u16, read: bool) -> (bool, bool) {
        let hsc = self.control.maria()
            && self.hsc.is_some()
            && matches!(address, 0x1000..=0x17ff | 0x3000..=0x3fff);
        let pokey = if read {
            self.sound.read(address).is_some()
        } else {
            self.sound.selects_write(address)
        };
        (hsc, pokey)
    }

    pub(super) fn guest_storage(
        &self,
        decode: Decode,
        master: BusMaster,
        read: bool,
    ) -> (Option<GuestRam>, bool) {
        match decode.target {
            Target::Sram => (Some(GuestRam::Board(decode.address)), true),
            Target::Riot if decode.address & 0x200 == 0 => {
                (Some(GuestRam::Riot(decode.address & 0x7f)), true)
            }
            Target::Bios => (None, self.guest_bios_contains(decode.address)),
            Target::Cart => {
                let (hsc, pokey) = self.guest_cart_overlay(decode.address, read);
                if hsc || pokey {
                    return (None, hsc);
                }
                if let Some((offset, volatile)) =
                    self.cart.debug_ram_offset(master, decode.address, read)
                {
                    return (volatile.then_some(GuestRam::Cartridge(offset)), true);
                }
                (
                    None,
                    read && self
                        .cart
                        .mapped_rom_offset(master, decode.address)
                        .is_some(),
                )
            }
            _ => (None, false),
        }
    }

    fn guest_bios_contains(&self, address: u16) -> bool {
        usize::from(address) >= 0x1_0000 - self.bios.bytes().len()
    }
}

impl Machine {
    pub(super) fn guest_cpu_before(&self, decode: Decode, proposal: Proposal) -> CpuEvidence {
        let read = proposal.direction == Direction::Read;
        let control = self.bus.control;
        let (ram, storage) = self.bus.guest_storage(decode, BusMaster::Sally, read);
        let (hsc, pokey) = if !read && decode.target == Target::Cart {
            self.bus.guest_cart_overlay(decode.address, false)
        } else {
            (false, false)
        };
        let ctrl = (!read
            && decode.target == Target::Maria
            && decode.address == 28
            && self.maria.read_register(8) & 0x80 == 0)
            .then(|| {
                (
                    self.maria.inspect_register(28).unwrap_or_default(),
                    self.maria.display_dma(),
                )
            });
        // $0001 is also TIA VBLANK. Look only at conventional low-nibble
        // writes that try to change a BIOS or video select bit, neither of
        // which has meaning to the TIA. The notice describes this as an attempt.
        let locked_inptctrl = control.locked()
            && control.maria()
            && proposal.pin_address == 1
            && matches!(proposal.direction, Direction::Write(value)
                if value < 0x10 && value & 0x0c != 0 && (control.bits ^ value) & 0x0d != 0);
        CpuEvidence {
            ram,
            bios_opcode: decode.target == Target::Bios
                && storage
                && proposal.kind == AccessKind::Opcode,
            inptctrl: control.bits,
            locked_inptctrl,
            ctrl,
            bank: (!read && decode.target == Target::Cart && !hsc && !pokey)
                .then(|| self.bus.cart.latches()[0]),
            pokey: pokey && !hsc,
        }
    }

    pub(super) fn guest_cpu_after(
        &self,
        evidence: CpuEvidence,
        proposal: Proposal,
        value: u8,
        device_address: u16,
    ) -> GuestBoardEvent {
        let control = self.bus.control;
        let ntsc_fallback = evidence.inptctrl & 1 == 0
            && control.fallback()
            && self.parameters.timebase.profile() == A7800TimingProfile::Ntsc;
        GuestBoardEvent::Cpu(GuestStrobe {
            proposal,
            value,
            ram: evidence.ram,
            bios_opcode: evidence.bios_opcode,
            ntsc_fallback,
            locked_inptctrl: evidence.locked_inptctrl.then_some(evidence.inptctrl),
            active_ctrl: evidence
                .ctrl
                .map(|(old, enabled)| (old, enabled != self.maria.display_dma())),
            bank: evidence.bank.and_then(|old| {
                let bank = self.bus.cart.latches()[0];
                (old != bank).then(|| (old, bank, self.cpu.debug_indexed_data()))
            }),
            pokey: evidence
                .pokey
                .then(|| self.bus.sound.debug_init_audio(device_address))
                .flatten(),
        })
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;
    use core::ops::ControlFlow;

    use top_time::Time;

    use super::*;
    use crate::a7800::{BoardEvent, RunError, Stop, tests::fixture};

    #[test]
    fn guest_subscription_observes_committed_fallback_without_changing_the_cut() {
        let target = Time::a7800(20_000);
        let mut play = fixture(A7800TimingProfile::Ntsc, &[0xa9, 0xfd, 0x85, 8, 0xea]);
        let mut debug = fixture(A7800TimingProfile::Ntsc, &[0xa9, 0xfd, 0x85, 8, 0xea]);
        let mut facts = Vec::new();
        let result = debug.a7800_run_observed_with_guest(target, None, true, &mut |event| {
            if let BoardEvent::Guest { at, event } = event {
                facts.push((at, event));
            }
            ControlFlow::Continue(())
        });
        let Err(RunError::Stopped {
            cut,
            reason: Stop::Atari2600Mode,
        }) = result
        else {
            panic!("synthetic BIOS must fall back: {result:?}");
        };
        assert_eq!(play.a7800_run_until(target), result);
        assert!(facts.iter().any(|&(at, event)| matches!(
            event, GuestBoardEvent::Cpu(strobe)
                if strobe.ntsc_fallback && strobe.value == 0xfd && at + 1 == cut.edge
        )));
        assert_eq!(debug.a7800_registers(), play.a7800_registers());
        assert_eq!(debug.a7800_boundary(), play.a7800_boundary());
    }

    #[test]
    fn guest_ram_resolves_board_and_riot_aliases_but_excludes_device_registers() {
        let mut system = fixture(A7800TimingProfile::Ntsc, &[0xa9, 2, 0x85, 1, 0xea]);
        system.a7800_run_until(Time::a7800(2_000)).unwrap();
        let bus = &system.machine.sys.bus;
        let storage = |address| {
            let decode = Decode::new(bus.control, address, BusMaster::Sally, true);
            bus.guest_storage(decode, BusMaster::Sally, true)
        };
        assert_eq!(storage(0x0040), storage(0x2040));
        assert_eq!(storage(0x0489), storage(0x0589));
        assert_eq!(storage(0x0489), (Some(GuestRam::Riot(9)), true));
        assert_eq!(storage(0x0289), (None, false));
        assert_eq!(storage(0x003c), (None, false));
    }
}
