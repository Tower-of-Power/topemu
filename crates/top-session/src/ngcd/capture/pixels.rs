// SPDX-License-Identifier: MPL-2.0
//! Resolve each sampled byte against the retained suffix in application
//! order. A transfer carries its original generation even after replacement.
//! An independent physical receipt may outlive its transfer record.

use super::{Capture, Journal, MAIN};
use crate::evidence::Boundary;
use alloc::vec::Vec;
use top_core::{Time, ngcd::NgcdDebugMemory};
use top_host_api::{
    LspcCdByte, LspcCdHistory, LspcLayer, LspcPublication,
    evidence::{InstructionMapping, PhysicalSpan},
    provenance::{ProvenanceView, TransferProvenance, TransferRecord},
};

impl Journal {
    fn transfer_opcode(&self, transfer: &TransferRecord) -> Option<InstructionMapping> {
        let event = transfer.context.event?;
        let pc = transfer.context.pc?;
        // Never walk backwards by PC alone. The transfer must still be in
        // the bounded prefix, with its own initiating instruction.
        if !self
            .stage
            .staged()
            .iter()
            .any(|row| row.part.event == event)
        {
            return None;
        }
        let (start, logical) =
            self.stage
                .boundaries()
                .iter()
                .rev()
                .find_map(|boundary| match *boundary {
                    Boundary::Start { key, pc }
                        if key.producer == MAIN && key.at.edge < event.at.edge =>
                    {
                        Some((key.at.edge, pc))
                    }
                    _ => None,
                })?;
        if u64::from(logical) != pc {
            return None;
        }
        self.images.mapping(&self.stage, 0, start)
    }

    fn video_byte(
        &self,
        view: Option<&ProvenanceView<'_>>,
        memory: NgcdDebugMemory,
        offset: usize,
        before: Time,
    ) -> LspcCdByte {
        let store = memory.cycle_store();
        let offset = offset as u64;
        let transfer = view
            .and_then(|v| {
                v.records().iter().rev().find(|r| {
                    r.at.edge < before.edge && r.destination.contains_offset(store, offset)
                })
            })
            .copied();
        let generation = match &transfer {
            Some(row) => row.destination.generation,
            None => self.images.video_generation(
                &self.stage,
                PhysicalSpan {
                    store,
                    start: offset,
                    end: offset + 1,
                },
                before,
            ),
        };
        let opcode = transfer.as_ref().and_then(|row| self.transfer_opcode(row));
        LspcCdByte {
            store,
            offset,
            generation,
            transfer,
            opcode,
        }
    }
}

impl Capture {
    pub(crate) fn pixel_history(
        &self,
        pixel: &mut LspcPublication,
        cut: Time,
    ) -> Option<LspcCdHistory> {
        let journal = self.journal.as_ref()?;
        if self.slot.cut() != cut {
            return None;
        }
        let view = self.view().ok();
        for word in pixel
            .vram
            .iter_mut()
            .chain(core::iter::once(&mut pixel.palette))
        {
            for writer in &mut word.writers {
                writer.opcode = writer
                    .write
                    .instruction_edge
                    .and_then(|edge| journal.images.mapping(&journal.stage, 0, edge));
            }
        }
        let byte =
            |memory, offset, before| journal.video_byte(view.as_ref(), memory, offset, before);
        let mut graphics = Vec::new();
        match &pixel.layer {
            LspcLayer::Sprite(sprite) => {
                let at = pixel.preparation?;
                graphics.extend(
                    sprite
                        .planes
                        .map(|offset| byte(NgcdDebugMemory::Sprite, offset, at)),
                );
            }
            LspcLayer::Fix(_, fix) => {
                let (_, offset, _) = fix.physical?;
                graphics.push(byte(NgcdDebugMemory::Fix, offset, pixel.published));
            }
            LspcLayer::Backdrop | LspcLayer::Unknown => {}
        }
        let base = usize::from(pixel.palette.bank?) * 8192 + usize::from(pixel.palette.index) * 2;
        let palette = (base..base + 2)
            .map(|offset| byte(NgcdDebugMemory::Palette, offset, pixel.published))
            .collect();
        let (overlay_evicted, lost_continuity) = journal.images.video_counters();
        Some(LspcCdHistory {
            provenance: view.as_ref().map(ProvenanceView::counters),
            overlay_evicted,
            overlay_dropped: journal.stage.view().ok()?.dropped,
            lost_continuity,
            graphics,
            palette,
        })
    }
}
