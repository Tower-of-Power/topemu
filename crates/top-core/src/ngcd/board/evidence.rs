// SPDX-License-Identifier: MPL-2.0
//! CPU effects in the board's physical stores (ADR-0084).
//! The board spec in board.rs §§1, 5.1 owns the decode. Only storage
//! accesses use these selectors, so sampling immediately after the effect
//! sees the same mapping. DMA has its own request-independent decode.

use super::{
    BLOCKS, CARD_LEN, Controls, DmaTarget, FIX, Memory, PALETTE_BANK_BYTES, PCM, PROGRAM,
    SOUND_RAM, SPRITE, SRAM, palette, upload,
};
use crate::ngcd::{NgcdDebugMemory as Store, SOUND, SYSTEM_ROM_LEN};
use top_bus::{
    CycleKind, CycleReq, CycleRole, CycleStatus, Observer, Size,
    observe::{
        EvidenceBacking, EvidenceKey, EvidenceKind, EvidencePart, EvidenceRecord, PhysicalSpan,
        ProducerId, StoreId,
    },
};
use top_time::Time;

impl Store {
    /// Stable IDs match the board's physical debugger spaces, including
    /// the sound program shared by the upload aperture and the Z80.
    #[must_use]
    pub const fn cycle_store(self) -> StoreId {
        StoreId(match self {
            Self::Program => 2,
            Self::SystemRom => 3,
            Self::Palette => 4,
            Self::Sprite => 5,
            Self::Pcm => 6,
            Self::Fix => 7,
            Self::SoundRam => 8,
            Self::Card => 9,
            Self::Backup => 10,
        })
    }

    /// Byte extent of one physical store, independent of mirrors and banks.
    #[must_use]
    pub const fn cycle_len(self) -> usize {
        match self {
            Self::Program => BLOCKS[PROGRAM].1,
            Self::SystemRom => SYSTEM_ROM_LEN,
            Self::Palette => 2 * PALETTE_BANK_BYTES,
            Self::Sprite => BLOCKS[SPRITE].1,
            Self::Pcm => BLOCKS[PCM].1,
            Self::Fix => BLOCKS[FIX].1,
            Self::SoundRam => BLOCKS[SOUND_RAM].1,
            Self::Card => CARD_LEN,
            Self::Backup => BLOCKS[SRAM].1,
        }
    }

    fn span(self, offset: usize, size: Size) -> EvidenceBacking {
        let start = offset as u64;
        EvidenceBacking::Physical(PhysicalSpan {
            store: self.cycle_store(),
            start,
            end: start + size as u64,
        })
    }
}

enum Route {
    Wide(Store, usize),
    Low(Store, usize),
    Ignored,
    Port,
}

impl Memory {
    fn route(&self, c: &Controls, req: &CycleReq) -> Route {
        let addr = req.addr as usize & 0xff_ffff;
        let write = req.kind.is_write();
        match addr {
            0..=0x7f if !write && c.rom_vectors => Route::Wide(Store::SystemRom, addr),
            0..=0x1f_ffff => Route::Wide(Store::Program, addr),
            0x40_0000..=0x7f_ffff => Route::Wide(Store::Palette, palette(self.video.bank(), addr)),
            0x80_0000..=0xbf_ffff => Route::Low(Store::Card, (addr >> 1) & (CARD_LEN - 1)),
            0xc0_0000..=0xcf_ffff if !write => Route::Wide(Store::SystemRom, addr & 0x7_ffff),
            0xd0_0000..=0xdf_ffff if !write || c.write_sram => {
                Route::Wide(Store::Backup, addr & 0xffff)
            }
            0xc0_0000..=0xdf_ffff => Route::Ignored,
            0xe0_0000..=0xef_ffff => {
                let Some(u) = upload(c, addr).filter(|u| u.requested(c)) else {
                    return Route::Ignored;
                };
                match u.block {
                    SPRITE => Route::Wide(Store::Sprite, u.index),
                    PCM => Route::Low(Store::Pcm, u.index),
                    FIX => Route::Low(Store::Fix, u.index),
                    SOUND_RAM => Route::Low(Store::SoundRam, u.index),
                    _ => Route::Ignored,
                }
            }
            _ => Route::Port,
        }
    }

    pub(in crate::ngcd) fn capture(
        &self,
        c: &Controls,
        observer: &mut impl Observer,
        req: &CycleReq,
        at: Time,
        (data, status): (u32, CycleStatus),
    ) {
        let route = if status != CycleStatus::Ok
            || matches!(
                req.kind,
                CycleKind::Pin | CycleKind::Iack | CycleKind::IoRead | CycleKind::IoWrite
            ) {
            Route::Port
        } else if req.master == SOUND {
            Route::Wide(Store::SoundRam, req.addr as usize & 0xffff)
        } else {
            self.route(c, req)
        };
        let event = EvidenceKey {
            producer: ProducerId(u16::from(req.master)),
            at,
            ordinal: 0,
        };
        let [lo, hi, ..] = data.to_le_bytes();
        let write = req.kind.is_write();
        let ignored = if write {
            EvidenceBacking::IgnoredWrite
        } else {
            EvidenceBacking::Unbacked
        };
        let part = |byte, size, data, backing| EvidenceRecord {
            part: EvidencePart { event, byte },
            logical: u64::from(req.addr),
            kind: EvidenceKind::Cycle {
                kind: req.kind,
                status,
                role: match req.kind {
                    CycleKind::Fetch => CycleRole::Opcode,
                    CycleKind::Pin => CycleRole::Dummy,
                    _ => CycleRole::Data,
                },
            },
            size,
            data,
            backing,
        };
        let size = req.size;
        let packed = if size == Size::Word {
            u32::from(u16::from_le_bytes([hi, lo]))
        } else {
            u32::from(lo)
        };
        let row = match route {
            // The palette duplicates either byte strobe across both lanes.
            Route::Wide(Store::Palette, offset) if write && size == Size::Byte => part(
                0,
                Size::Word,
                u32::from(lo) * 0x101,
                Store::Palette.span(offset & !1, Size::Word),
            ),
            Route::Wide(store, offset) => part(0, size, packed, store.span(offset, size)),
            Route::Low(store, offset) if size == Size::Word => {
                observer.physical_cycle(
                    req.seq,
                    &[
                        part(0, Size::Byte, u32::from(hi), ignored),
                        part(1, Size::Byte, u32::from(lo), store.span(offset, Size::Byte)),
                    ],
                );
                return;
            }
            // The modeled card accepts even byte writes too (Memory::write).
            Route::Low(store, offset) if req.addr & 1 != 0 || (store == Store::Card && write) => {
                part(0, size, packed, store.span(offset, size))
            }
            Route::Low(..) | Route::Ignored => part(0, size, packed, ignored),
            Route::Port => part(0, size, packed, EvidenceBacking::Unbacked),
        };
        observer.physical_cycle(req.seq, &[row]);
    }
}

impl DmaTarget {
    /// Resolve directly from the latched DMA aperture. CPU upload grants
    /// and vector overlays do not participate in this decode.
    pub(in crate::ngcd) fn committed(self, memory: &Memory) -> (Store, usize, &[u8]) {
        let store = match self.block {
            None => Store::Palette,
            Some(PROGRAM) => Store::Program,
            Some(SPRITE) => Store::Sprite,
            Some(PCM) => Store::Pcm,
            Some(FIX) => Store::Fix,
            Some(SOUND_RAM) => Store::SoundRam,
            Some(_) => unreachable!("invalid DMA block"),
        };
        let bytes = match self.block {
            Some(block) => memory.ram[block].bytes(),
            None => memory.video.palette_bytes(),
        };
        let index = self.base + self.offset;
        (store, index, &bytes[index..index + self.stride()])
    }
}
