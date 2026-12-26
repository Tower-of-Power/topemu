// SPDX-License-Identifier: MPL-2.0
//! A mirror of the last retained cut, shared with run recovery (ADR-0071).

use super::{Box, History, N64Ext as _, N64Session, StateError, av};
use crate::{RewindCapture, RewindResult};
use top_state::{PAGE, Stateful as _};

impl N64Session {
    /// The two gameplay measurements in ADR-0071 §5.5 are still outstanding.
    #[must_use]
    pub const fn rewind_by_default(&self) -> bool {
        false
    }

    /// Leave room beyond the mirror, including the power-on fill of RDRAM,
    /// its ninth bits and any written pages of the save media.
    pub fn configure_rewind(&mut self, bytes: usize, fields: usize) -> bool {
        let mut pages = 0;
        self.system
            .machine()
            .blocks(|block| pages += block.committed_pages());
        if fields == 0 || bytes <= pages * PAGE {
            self.disable_rewind();
            return false;
        }
        if let Some(history) = &mut self.history {
            history.set_limits(bytes, fields);
            if history.usage().1 > bytes {
                self.disable_rewind();
                return false;
            }
        } else {
            self.recovery = None;
            self.history = Some(Box::new(History::new(&self.system, bytes, fields)));
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.history = None;
    }

    pub(super) fn forget_rewind(&mut self) {
        if let Some(history) = &mut self.history {
            history.forget();
        }
    }

    /// Captures strictly before the live cut.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        self.history
            .as_ref()
            .map_or(0, |history| history.available(self.cut()))
    }

    /// Captures including the newest, retained bytes and memory pressure.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.history
            .as_deref()
            .map_or((0, 0, false), History::usage)
    }

    /// Sample just after capturing and accepting the packing job, before
    /// another run or rewind. Pages compared, pages changed and bytes of
    /// the record including its page table (ADR-0071 §5.5).
    #[must_use]
    pub fn rewind_capture_cost(&self) -> Option<(usize, usize, usize)> {
        self.history.as_deref()?.capture_cost()
    }

    /// Keep a cut once. No rendered pixels enter the history.
    ///
    /// # Errors
    /// Refuses a provisional or incompatible state.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        let Some(history) = &mut self.history else {
            return Ok(None);
        };
        if self.speculative || history.ends_at(cut) {
            return Ok(None);
        }
        history.capture(&mut self.system, None)
    }

    /// Replace the raw record only while its cut is still on this timeline.
    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.history
            .as_mut()
            .is_some_and(|history| history.accept(result))
    }

    /// Restore a kept cut and confirm its save media on the same timeline.
    ///
    /// # Errors
    /// Refuses a missing cut or a damaged record.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        let history = self.history.as_mut().ok_or(StateError::Invalid)?;
        history.rewind(&mut self.system, fields)?;
        self.after_restore();
        self.confirm_saves();
        let writer = av::FieldWriter::new(
            &mut self.capture.lines,
            &mut self.capture.spans,
            &mut self.capture.codes,
        );
        if let Some(field) = self.system.n64_redraw_field(writer) {
            self.picture.render(&field);
        }
        Ok(())
    }
}
