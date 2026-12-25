// SPDX-License-Identifier: MPL-2.0
//! The change of the frame buffers and the erase of the displayed one.
//!
//! Page numbers are the printed ones of the VDP1 User's Manual, reference 1
//! of the crate header.
//!
//! ## Rules
//!
//! 1. **Change.** FCM and FCT take effect once per field, at the end of the
//!    V-blank (p. 38). With FCM 0 the buffers change in every field and the
//!    new displayed buffer is erased. With FCM 1 something happens only when
//!    FBCR was written with FCM 1 since the last field: an erase with FCT 0,
//!    a change with FCT 1. Several writes count as one and the last FCT holds.
//!    Reading of \[3] and \[4].
//! 2. **Erase settings.** TVM, EWDR, EWLR and EWRR go to the erase unit when
//!    the buffers change, and a later erase uses those values (table 4.1,
//!    pp. 34 and 35).
//! 3. **Erase during display.** Each line is erased after VDP2 has read it.
//!    The rotation shapes wait for the next V-blank instead (p. 49).
//! 4. **Erase in V-blank.** VBE is looked at in the first H-blank of the
//!    V-blank (p. 35). The erase ends with the V-blank, finished or not, and
//!    before the change (p. 40).
//! 5. **Erase area.** One step fills eight 16-bit words. At least one step is
//!    done per line, and in V-blank at least one line, when the corners are in
//!    the wrong order (p. 49 gives one pixel for the normal shapes; \[3] always
//!    does a step). The area wraps inside the buffer. Reading of \[3].
//! 6. **Erase time.** A step takes 8 clocks and a line 8 more. Reading of \[3];
//!    \[4] has the 8 clocks per step too, and p. 49 gives 8 clocks per pixel:
//!    U-4811.

use crate::{FRAME_BUFFER_BYTES, FrameShape, Vdp1, Vdp1State, tvmr};

/// 16-bit words in one step of the erase unit.
const STEP: u32 = 8;
/// Clocks of a step, and of the start of a line.
const STEP_CLOCKS: u32 = 8;
/// Bytes of a frame buffer line, or of two lines of the rotated 8-bit shape.
const LINE_BYTES: u32 = 0x400;

/// The settings of the erase unit in frame buffer words.
struct EraseArea {
    left: u32,
    /// The word after the last one.
    right: u32,
    top: u32,
    bottom: u32,
    shape: FrameShape,
    fill: [u8; 2 * STEP as usize],
}

impl EraseArea {
    fn new(state: &Vdp1State) -> Self {
        let [high, low] = state.erase_data.to_be_bytes();
        Self {
            left: u32::from(state.erase_from >> 9 & 0x3F) * STEP,
            right: u32::from(state.erase_to >> 9) * STEP,
            top: u32::from(state.erase_from & 0x1FF),
            bottom: u32::from(state.erase_to & 0x1FF),
            shape: FrameShape::from_tvmr(state.erase_shape),
            fill: core::array::from_fn(|at| if at % 2 == 0 { high } else { low }),
        }
    }
}

impl Vdp1 {
    /// The first H-blank of the V-blank: start the erase in V-blank when it
    /// is asked for.
    pub fn start_blank(&mut self) {
        let s = &mut self.state;
        if s.tvmr & tvmr::VBE != 0 || s.blank_erase_pending {
            s.blank_erase_pending = false;
            s.blank_erase = true;
        }
    }

    /// The end of the V-blank: finish its erase, which had `clocks` system
    /// clocks, and carry out the frame buffer change mode. Returns whether
    /// the buffers changed.
    pub fn end_blank(&mut self, clocks: u32) -> bool {
        if self.state.blank_erase {
            self.state.blank_erase = false;
            self.erase_in_blank(clocks);
        }
        let s = &mut self.state;
        let one_cycle = s.fbcr & 2 == 0;
        let manual = core::mem::take(&mut s.manual_pending);
        let trigger = s.fbcr & 1 != 0;
        let change = one_cycle || (manual && trigger);
        s.field_erase = false;
        if change {
            self.change_frame();
        }
        if one_cycle || (manual && !trigger) {
            let s = &mut self.state;
            if s.tvmr & tvmr::ROTATION != 0 {
                s.blank_erase_pending = true;
            } else {
                s.erase_line = s.erase_from & 0x1FF;
                s.field_erase = s.erase_line <= s.erase_to & 0x1FF;
            }
        }
        change
    }

    /// VDP2 has read a line of the displayed buffer: erase the next line of
    /// the area.
    pub fn end_line(&mut self) {
        if !self.state.field_erase {
            return;
        }
        let area = EraseArea::new(&self.state);
        let line = u32::from(self.state.erase_line);
        self.erase_words(&area, line, u32::MAX);
        if line < area.bottom {
            self.state.erase_line += 1;
        } else {
            self.state.field_erase = false;
        }
    }

    /// The 1024 bytes that VDP2 reads for line `line` when the frame buffer
    /// is not rotated.
    #[must_use]
    pub fn display_line(&self, line: u32) -> &[u8] {
        let start = (line & 0xFF) * LINE_BYTES;
        &self.display_buffer()[start as usize..][..LINE_BYTES as usize]
    }

    fn erase_in_blank(&mut self, mut clocks: u32) {
        let area = EraseArea::new(&self.state);
        for line in area.top..=area.bottom.max(area.top) {
            clocks = clocks.saturating_sub(STEP_CLOCKS);
            let steps = clocks.div_ceil(STEP_CLOCKS).max(1);
            let done = self.erase_words(&area, line, steps);
            clocks = clocks.saturating_sub(done * STEP_CLOCKS);
            if clocks == 0 {
                break;
            }
        }
    }

    /// Fill line `line` of the area with at most `steps` steps. Returns the
    /// steps done.
    fn erase_words(&mut self, area: &EraseArea, line: u32, steps: u32) -> u32 {
        let wanted = (area.right.saturating_sub(area.left) / STEP).max(1);
        let steps = wanted.min(steps);
        let buffer = if self.state.draw_buffer & 1 == 0 {
            &mut self.frame_buffer_1
        } else {
            &mut self.frame_buffer_0
        };
        let units = 2 / area.shape.pixel_bytes();
        for step in 0..steps {
            let x = (area.left + step * STEP) * units;
            let stored = buffer.write(area.shape.offset(x, line), &area.fill);
            debug_assert!(stored, "a step does not cross the end of a line");
        }
        steps
    }
}

impl FrameShape {
    pub(crate) const fn pixel_bytes(self) -> u32 {
        self.geometry().2
    }

    /// Byte offset of a pixel in the frame buffer, coordinates wrapped. The
    /// rotated 8-bit shape has its lower 256 lines beside the upper ones and
    /// not after them. Reading of \[3].
    #[must_use]
    pub const fn offset(self, x: u32, y: u32) -> usize {
        let (width, _, pixel_bytes) = self.geometry();
        let line = (y & 0xFF) * LINE_BYTES + (x % width) * pixel_bytes;
        let half = if matches!(self, Self::Rotation8) {
            (y & 0x100) * 2
        } else {
            0
        };
        (line + half) as usize & (FRAME_BUFFER_BYTES - 1)
    }
}
