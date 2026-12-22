// SPDX-License-Identifier: MPL-2.0
//! Host-only compatibility evidence at committed GBA bus effects.
//!
//! The board samples the existing decode and delivery path. Video byte
//! duplication uses the PPU's live bank mapping, BIOS reports use the same
//! protection predicate as the data path, and EEPROM framing uses the
//! active Game Pak latch and DMA burst. No diagnostic changes a bus result,
//! grant, scheduler cut or state chunk.
//!
//! Prefetch evidence is limited to immutable ARM Game Pak loops polling
//! a directly clocked timer. EEPROM diagnostics inspect DMA3 command
//! bursts. SRAM's byte lanes and open-bus accesses have separate rules
//! from the alignment of memory-mapped word transfers.
//!
//! References: board.rs, memory map and video contention quirks 1–2 and
//! Game Pak routing note. cart/eeprom.rs, command framing and geometry.
//! top-arm/src/gba/memory.rs, address alignment and load rotation.

use top_agb_ppu::ports::VideoSpace;
use top_bus::{
    CycleKind,
    av::FrameSink,
    guest::{
        GbaGuestFact, GuestAccess, GuestCpu, GuestDetail, GuestDiagnostic,
        GuestDiagnosticKind as Kind,
    },
};

use super::super::GbaCut;
use super::{Machine, Region, SaveHardware, Size, Transfer, WAIT_PREFETCH, aligned, video};

impl Machine {
    pub(super) fn observe_guest_access(
        &self,
        at: u64,
        tx: Transfer,
        read: u32,
        out: &mut dyn FrameSink,
    ) {
        let region = tx.region();
        let write = tx.req.kind.is_write();
        let address = tx.req.addr;
        let size = tx.req.size;
        let pc = tx.dma_channel.is_none().then_some(tx.context.execute);
        let at = self.firmware.power.edge(at);
        let fact = |kind, value, width| GuestDiagnostic {
            kind,
            cpu: GuestCpu::Arm7Tdmi,
            access: if write {
                GuestAccess::Write
            } else if tx.req.kind == CycleKind::Fetch {
                GuestAccess::Fetch
            } else {
                GuestAccess::Read
            },
            address,
            at,
            cause: None,
            detail: GuestDetail::Gba {
                pc,
                value,
                width,
                dma: tx.dma_channel,
            },
        };
        let report = |out: &mut dyn FrameSink, kind| {
            out.gba_guest_fact(GbaGuestFact::Diagnostic(fact(
                kind,
                if write { tx.req.data } else { read },
                size as u8,
            )));
        };

        if let Some(offset) = match region {
            Region::Ewram => Some((aligned(tx.beat_addr(), tx.beat_size()) & 0x3ffff) as usize),
            Region::Iwram => {
                Some(0x40000 + (aligned(tx.beat_addr(), tx.beat_size()) & 0x7fff) as usize)
            }
            _ => None,
        } {
            out.gba_guest_fact(GbaGuestFact::Wram {
                offset,
                diagnostic: fact(
                    Kind::GbaUninitialisedRam,
                    if write {
                        tx.req.data >> (16 * tx.index)
                    } else {
                        read
                    },
                    tx.beat_size() as u8,
                ),
            });
        }
        if tx.index != 0 {
            return;
        }
        if pc.is_some()
            && size == Size::Long
            && address & 3 != 0
            && matches!(tx.req.kind, CycleKind::Read | CycleKind::Write)
            && !matches!(region, Region::Backup | Region::Open)
        {
            report(out, Kind::GbaMisalignedWord);
        }
        if let Some((kind, value)) = self.guest_region_fault(tx) {
            if let Some(value) = value {
                out.gba_guest_fact(GbaGuestFact::Diagnostic(fact(kind, value, size as u8)));
            } else {
                report(out, kind);
            }
        }
        if region == Region::Io
            && tx.req.kind == CycleKind::Read
            && size == Size::Word
            && let Some((target, control)) = self.timer_poll(tx, at)
        {
            out.gba_guest_fact(GbaGuestFact::TimerPoll {
                diagnostic: fact(Kind::GbaPrefetchSensitiveWait, read, size as u8),
                target,
                control,
                prefetch: self.board.waitcnt & WAIT_PREFETCH != 0,
            });
        }
    }

    fn guest_region_fault(&self, tx: Transfer) -> Option<(Kind, Option<u32>)> {
        let size = tx.req.size;
        let write = tx.req.kind.is_write();
        let kind = match tx.region() {
            Region::Video(space) if size == Size::Byte && write => {
                let beat = video(tx.beat_addr(), size, space);
                match (space, self.devices.ppu.byte_write_duplicates(beat)) {
                    (VideoSpace::Oam, _) => Kind::GbaOamByteWrite,
                    (VideoSpace::Palette, Some(true)) => Kind::GbaPaletteByteWrite,
                    (VideoSpace::Vram, Some(true)) => Kind::GbaBgVramByteWrite,
                    (VideoSpace::Vram, Some(false)) => Kind::GbaObjVramByteWrite,
                    _ => return None,
                }
            }
            Region::Open
                if tx.dma_residue_channel().is_some()
                    && tx.req.addr < super::firmware::BIOS_LEN as u32 =>
            {
                Kind::GbaDmaBiosRead
            }
            Region::Bios if !write && Region::at(tx.context.pc, tx.wram) != Region::Bios => {
                Kind::GbaProtectedBiosRead
            }
            Region::Backup
                if size != Size::Byte
                    && self
                        .devices
                        .cart
                        .0
                        .as_ref()
                        .is_some_and(|cart| cart.wiring().save == SaveHardware::Sram32K) =>
            {
                Kind::GbaWideSram
            }
            Region::Rom(_) if write && tx.dma_channel == Some(3) => {
                return Some((
                    Kind::GbaEepromDmaLength,
                    Some(self.invalid_eeprom_length()?),
                ));
            }
            _ => return None,
        };
        Some((kind, None))
    }

    // Recognize an ARM equality loop (LDRH / CMP immediate / BNE back).
    // Only immutable Game Pak code and a directly clocked timer qualify.
    fn timer_poll(&self, tx: Transfer, at: u64) -> Option<(u16, u16)> {
        if tx.context.thumb
            || tx.dma_channel.is_some()
            || !matches!(
                tx.req.addr,
                0x0400_0100 | 0x0400_0104 | 0x0400_0108 | 0x0400_010c
            )
        {
            return None;
        }
        let pc = tx.context.execute;
        if !(0x0800_00c0..=0x0dff_fff4).contains(&pc) {
            return None;
        }
        let cut = GbaCut::new(at);
        let load = self.peek(cut, pc, Size::Long);
        let compare = self.peek(cut, pc + 4, Size::Long);
        let branch = self.peek(cut, pc + 8, Size::Long);
        if load & 0xfff0_00f0 != 0xe1d0_00b0
            || compare & 0xfff0_f000 != 0xe350_0000
            || (load >> 12) & 15 != (compare >> 16) & 15
            || branch != 0x1aff_fffc
        {
            return None;
        }
        let immediate = (compare & 0xff).rotate_right(((compare >> 8) & 15) * 2);
        let control = self.peek(cut, tx.req.addr + 2, Size::Word) & 0xc7;
        (control & 0xc4 == 0x80)
            .then_some((u16::try_from(immediate).ok()?, u16::try_from(control).ok()?))
    }

    fn invalid_eeprom_length(&self) -> Option<u32> {
        let dma = self.dma.channels[3].framing();
        if !dma.first_unit {
            return None;
        }
        let cart = self.devices.cart.0.as_ref()?;
        let offset = (self.board.pak_latch.wrapping_sub(1) & 0xff_ffff) << 1;
        if !cart.eeprom_selected(offset) {
            return None;
        }
        let valid = match cart.wiring().save {
            SaveHardware::Eeprom512B => matches!(dma.burst_count, 9 | 73),
            SaveHardware::Eeprom8K => matches!(dma.burst_count, 17 | 81),
            _ => return None,
        };
        (!valid).then_some(dma.burst_count)
    }
}
