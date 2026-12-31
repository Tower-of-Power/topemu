// SPDX-License-Identifier: MPL-2.0
//! More detail for the picture on the screen (ADR-0096 §3.3).
//!
//! A scale of `n` draws each frame `n * n` more times, once for each part of a
//! pixel, and shows the parts beside each other. The machine never sees them:
//! its memory gets the bytes of the native frame, and digests, films and states
//! are those of a session without a scale. The parts are an informed
//! presentation (ADR-0005), so [`DcSession::integrity`] reports them.
//!
//! # Rules
//!
//! 1. A native frame is also kept as a copy, apart from texture memory. The
//!    display then says which address each pixel came from. The parts show only
//!    where the copy still has the colour that the display read. Where the
//!    program drew by itself, the native pixel is shown larger.
//! 2. A frame that has no parts makes all of them unknown: one that the software
//!    drew, one for a field that nobody sees, and one that rule 3 leaves out. So
//!    does a jump to another timeline. A render to a texture does not, and it has
//!    no parts, so its texels stay native.
//! 3. The parts need a pixel of the frame buffer for each pixel drawn. A frame
//!    that the scaler makes narrower or lower is shown in its native size. The
//!    vertical filter for interlaced screens (a step of `0x401`) is off in the
//!    parts, since it mixes lines that are no longer next to each other.
//! 4. The size of the picture does not depend on what has parts. It is `n` times
//!    the native one until the renderer is lost.
//! 5. Run-ahead jumps back after each field, so parts would be gone before the
//!    display reads them. The field after one that nobody saw is taken for a
//!    part of run-ahead, and its frames have no parts. When run-ahead ends, the
//!    parts come back with the first frame of the second field.
//! 6. The memories stay allocated while they are unknown. The next frame with
//!    parts then clears the pieces that have been written.
//!
//! [`DcSession::integrity`]: super::DcSession

use alloc::{string::String, vec, vec::Vec};
use core::mem;

use top_core::{
    dc::{
        Declined, Drawn, FrameRenderer, MAX_SCALE, ShownLine,
        graphics::{Registers, Snapshot, readout},
    },
    work::Workers,
};

/// Bits of `SCALER_CTL` that change the size: the step and the two modes.
const SCALER: u32 = 0x0003_FFFF;
/// One line for each line, with 10 fractional bits.
const ONE: u32 = 0x400;
/// The step that turns on the vertical filter and leaves the size alone.
const FILTERED: u32 = 0x401;
/// Every other line, with the interlaced mode B.
const FIELD: u32 = 0x2_0800;
/// Bytes of a memory that are cleared together.
const PIECE: usize = 1 << 16;

pub(super) struct Detail {
    scale: u32,
    workers: &'static dyn Workers,
    /// Somebody sees the present field.
    seen: bool,
    /// The present field drew a frame or showed a line with this renderer.
    used: bool,
    /// Nobody saw the last field.
    guessed: bool,
    memories: Memories,
    /// Lines of the present field, in the order of the raster.
    lines: Vec<ShownLine>,
}

/// Texture memories that got only what the renderer drew.
#[derive(Default)]
struct Memories {
    /// The copy of the native frames, then each part. Empty before the first
    /// frame.
    all: Vec<Vec<u8>>,
    /// They have the frames of the present timeline, and zeros elsewhere.
    known: bool,
    /// How many of `all` were written since they had only zeros.
    written: usize,
    /// The pieces that can have been written since then.
    pieces: Vec<bool>,
}

impl Memories {
    /// Makes `count` memories of `len` bytes known. They have only zeros if
    /// they were not.
    fn begin(&mut self, count: usize, len: usize) {
        if mem::replace(&mut self.known, true) {
            return;
        }
        if self.all.is_empty() {
            // One by one: the system then gives the pages when they are written.
            self.all = (0..count).map(|_| vec![0; len]).collect();
            self.pieces = vec![false; len.div_ceil(PIECE)];
        }
        for memory in &mut self.all[..self.written] {
            for (bytes, _) in memory
                .chunks_mut(PIECE)
                .zip(&self.pieces)
                .filter(|(_, written)| **written)
            {
                bytes.fill(0);
            }
        }
        self.pieces.fill(false);
        self.written = 0;
    }
}

/// The colours of one line of the frame buffer: native, then each part.
pub(super) struct Line<'a> {
    shown: &'a ShownLine,
    scale: usize,
    colours: Vec<readout::Output>,
}

impl Line<'_> {
    /// The colours for each row and column of the pixel at the tick `middle` of
    /// the raster line, when its parts belong to `native`, which the display
    /// read.
    pub(super) fn parts(
        &self,
        middle: u64,
        native: [u8; 3],
    ) -> Option<impl Fn(usize, usize) -> [u8; 3]> {
        let into = middle.checked_sub(self.shown.start)?;
        let dot = usize::try_from(into.checked_div(self.shown.period)?).ok()?;
        let pixels = self.shown.pixels as usize;
        let known = dot < pixels && self.colours[dot].colour == native;
        // The parts of a line that is shown twice cover both raster lines.
        let first = self.shown.turn as usize * self.scale;
        let repeat = self.shown.repeat.max(1) as usize;
        known.then_some(move |row: usize, column: usize| {
            let part = (first + row) / repeat * self.scale + column;
            self.colours[(1 + part) * pixels + dot].colour
        })
    }
}

/// The value of `SCALER_CTL` for the parts, when they can have the size of the
/// native frame.
const fn scaler(registers: &Registers) -> Option<u32> {
    match registers.scaler & SCALER {
        0 | ONE | FILTERED => Some(ONE),
        FIELD => Some(registers.scaler),
        _ => None,
    }
}

impl Detail {
    /// A scale above [`MAX_SCALE`] is lowered to it, so that the memories have a
    /// limit.
    pub(super) fn new(scale: u32, workers: &'static dyn Workers) -> Self {
        Self {
            scale: scale.clamp(1, MAX_SCALE),
            workers,
            seen: true,
            used: true,
            guessed: false,
            memories: Memories::default(),
            lines: Vec::new(),
        }
    }

    pub(super) const fn scale(&self) -> u32 {
        self.scale
    }

    pub(super) const fn workers(&self) -> &'static dyn Workers {
        self.workers
    }

    /// All parts are unknown.
    pub(super) fn forget(&mut self) {
        self.memories.known = false;
        self.lines.clear();
    }

    /// All parts are unknown, and none will come soon.
    pub(super) fn free(&mut self) {
        self.memories = Memories::default();
        self.lines.clear();
    }

    /// A field begins. If the last one did not use the renderer, the software
    /// can have drawn in it.
    pub(super) fn begin_field(&mut self, seen: bool) {
        if !self.used {
            self.forget();
        }
        let ahead = mem::replace(&mut self.guessed, !seen);
        self.seen = seen && !ahead;
        self.used = false;
        self.lines.clear();
    }

    pub(super) fn shown(&mut self, lines: &[ShownLine]) {
        self.used = true;
        if self.seen {
            self.lines.extend_from_slice(lines);
        }
    }

    /// Draws the frame for the machine, and its parts. Also returns why the
    /// renderer was lost after it had stored the frame.
    pub(super) fn render(
        &mut self,
        device: &dyn FrameRenderer,
        snapshot: &Snapshot<'_>,
        store: &mut dyn FnMut(usize, &[u8]),
    ) -> (Result<Drawn, Declined>, Option<String>) {
        self.used = true;
        if snapshot.registers.draws_texture() {
            return (device.render(snapshot, store), None);
        }
        let Some(scaler) = scaler(&snapshot.registers).filter(|_| self.seen) else {
            self.forget();
            return (device.render(snapshot, store), None);
        };
        let count = 1 + (self.scale * self.scale) as usize;
        self.memories.begin(count, snapshot.memory.len());
        let Memories {
            all,
            written,
            pieces,
            ..
        } = &mut self.memories;
        let (copy, parts) = all.split_at_mut(1);
        let copy = &mut copy[0][..];
        let result = device.render(snapshot, &mut |at, bytes| {
            let end = at + bytes.len();
            store(at, bytes);
            copy[at..end].copy_from_slice(bytes);
            pieces[at / PIECE..end.div_ceil(PIECE)].fill(true);
        });
        *written = (*written).max(1);
        let mut snapshot = *snapshot;
        let native = mem::replace(&mut snapshot.registers.scaler, scaler);
        let detail = result.is_ok().then(|| {
            let workers = self.workers;
            device.render_parts(&snapshot, self.scale, parts, &|jobs| workers.run(jobs))
        });
        let lost = match detail {
            Some(Ok(())) => {
                *written = count;
                // The parts are in the places of the native pixels. But the
                // filter can leave out a line, which the parts then have.
                if native & SCALER == FILTERED {
                    pieces.fill(true);
                }
                return (result, None);
            }
            Some(Err(Declined::Lost(reason))) => Some(reason),
            Some(Err(Declined::Frame)) | None => None,
        };
        self.forget();
        (result, lost)
    }

    /// Reads the parts of a raster line of the present field.
    pub(super) fn line(&self, raster: u16) -> Option<Line<'_>> {
        if !self.memories.known {
            return None;
        }
        let memories = &self.memories.all;
        let shown = self.lines.iter().find(|line| line.raster == raster)?;
        let pixels = shown.pixels as usize;
        let mut colours = vec![readout::Output::default(); memories.len() * pixels];
        for (memory, colours) in memories.iter().zip(colours.chunks_exact_mut(pixels.max(1))) {
            readout::read_line(memory, shown.control, shown.address, colours);
        }
        Some(Line {
            shown,
            scale: self.scale as usize,
            colours,
        })
    }
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;

    use top_core::work::Serial;

    use super::*;

    /// `FB_R_CTRL`: on, RGB 565.
    const CONTROL: u32 = 5;
    /// The colour of the native frame, and one that it does not have.
    const NATIVE: [u8; 3] = [0, 0, 9 << 3];
    const OTHER: [u8; 3] = [0, 0, 10 << 3];
    /// The blue of each part.
    const PARTS: Option<[u8; 4]> = Some([1, 2, 3, 4]);
    /// A start of a render to a texture.
    const TO_TEXTURE: u32 = 1 << 24;

    /// Draws two pixels at a place in the memory. The parts have their numbers
    /// as colours.
    struct Fixed {
        place: usize,
        /// A place that only the parts write.
        extra: Option<usize>,
        parts: Result<(), Declined>,
        scaler: Cell<Option<u32>>,
    }

    impl FrameRenderer for Fixed {
        fn name(&self) -> String {
            "fixed".into()
        }

        fn render(
            &self,
            _: &Snapshot<'_>,
            store: &mut dyn FnMut(usize, &[u8]),
        ) -> Result<Drawn, Declined> {
            store(self.place, &[9, 0]);
            store(self.place + 2, &[9, 0]);
            Ok(Drawn {
                tiles: 1,
                software_tiles: 0,
            })
        }

        fn render_parts(
            &self,
            snapshot: &Snapshot<'_>,
            scale: u32,
            memories: &mut [Vec<u8>],
            _: &top_core::dc::RunJobs<'_>,
        ) -> Result<(), Declined> {
            assert_eq!(memories.len(), (scale * scale) as usize);
            self.scaler.set(Some(snapshot.registers.scaler));
            self.parts.clone()?;
            for (number, memory) in (1..).zip(memories) {
                memory[self.place..][..4].copy_from_slice(&[number, 0, number, 0]);
                if let Some(extra) = self.extra {
                    memory[extra] = number;
                }
            }
            Ok(())
        }
    }

    fn fixed(parts: Result<(), Declined>) -> Fixed {
        Fixed {
            place: 0,
            extra: None,
            parts,
            scaler: Cell::new(None),
        }
    }

    fn detail() -> Detail {
        Detail::new(2, &Serial)
    }

    /// Draws a frame. The machine gets it whatever happens to the parts.
    fn draw(detail: &mut Detail, device: &Fixed, start: u32, scaler: u32) -> Option<String> {
        draw_to(detail, device, [start; 2], scaler)
    }

    fn draw_to(
        detail: &mut Detail,
        device: &Fixed,
        write_start: [u32; 2],
        scaler: u32,
    ) -> Option<String> {
        let memory = vec![0; 8 << 20];
        let snapshot = Snapshot {
            memory: &memory,
            palette: &[0; 1024],
            fog_table: &[0; 128],
            registers: Registers {
                write_start,
                scaler,
                ..Registers::default()
            },
        };
        let mut stored = Vec::new();
        let (drawn, lost) = detail.render(device, &snapshot, &mut |at, bytes| {
            stored.push((at, bytes.to_vec()));
        });
        assert_eq!(drawn.unwrap().tiles, 1);
        let place = device.place;
        assert_eq!(stored, [(place, vec![9, 0]), (place + 2, vec![9, 0])]);
        lost
    }

    fn line(raster: u16, turn: u32, repeat: u32) -> ShownLine {
        ShownLine {
            raster,
            turn,
            repeat,
            start: 100,
            period: 10,
            pixels: 2,
            address: 0,
            control: CONTROL,
        }
    }

    /// The blue of the four parts under a tick of raster line 7.
    fn blue(detail: &Detail, middle: u64, native: [u8; 3]) -> Option<[u8; 4]> {
        let line = detail.line(7)?;
        let parts = line.parts(middle, native)?;
        Some([0, 1, 2, 3].map(|part| parts(part / 2, part % 2)[2] >> 3))
    }

    #[test]
    fn parts_show_where_the_native_frame_is_still_there() {
        let (mut detail, device) = (detail(), fixed(Ok(())));
        assert_eq!(draw(&mut detail, &device, 0, ONE), None);
        assert_eq!(blue(&detail, 105, NATIVE), None, "no line yet");
        detail.shown(&[line(6, 0, 1), line(7, 0, 1)]);
        for middle in [100, 109, 119] {
            assert_eq!(blue(&detail, middle, NATIVE), PARTS);
        }
        // Outside the line, and over something that the program drew.
        assert_eq!(blue(&detail, 99, NATIVE), None);
        assert_eq!(blue(&detail, 120, NATIVE), None);
        assert_eq!(blue(&detail, 105, OTHER), None);
        // The next field shows the same frame again.
        detail.begin_field(true);
        assert!(detail.line(7).is_none());
        detail.shown(&[line(7, 0, 1)]);
        assert_eq!(blue(&detail, 105, NATIVE), PARTS);
    }

    #[test]
    fn a_line_that_is_shown_twice_has_half_of_the_parts_each_time() {
        let (mut detail, device) = (detail(), fixed(Ok(())));
        draw(&mut detail, &device, 0, ONE);
        for (turn, expected) in [(0, [1, 2, 1, 2]), (1, [3, 4, 3, 4])] {
            detail.begin_field(true);
            detail.shown(&[line(7, turn, 2)]);
            assert_eq!(blue(&detail, 105, NATIVE), Some(expected));
        }
    }

    #[test]
    fn a_frame_without_parts_makes_them_unknown() {
        let device = fixed(Ok(()));
        let shows = |detail: &mut Detail| {
            detail.shown(&[line(7, 0, 1)]);
            blue(detail, 105, NATIVE)
        };
        let mut detail = detail();
        for (scaler, given) in [(0, ONE), (ONE, ONE), (FILTERED, ONE), (FIELD, FIELD)] {
            device.scaler.set(None);
            draw(&mut detail, &device, 0, scaler);
            assert_eq!(device.scaler.get(), Some(given), "{scaler:#x}");
            assert_eq!(shows(&mut detail), PARTS, "{scaler:#x}");
        }
        // A texture has none, and leaves those of the picture alone.
        device.scaler.set(None);
        draw(&mut detail, &device, TO_TEXTURE, ONE);
        assert_eq!((device.scaler.get(), shows(&mut detail)), (None, PARTS));
        // Half the width.
        draw(&mut detail, &device, 0, 1 << 16 | ONE);
        assert_eq!((device.scaler.get(), shows(&mut detail)), (None, None));

        draw(&mut detail, &device, 0, ONE);
        assert_eq!(shows(&mut detail), PARTS);
        detail.begin_field(false);
        draw(&mut detail, &device, 0, ONE);
        detail.begin_field(true);
        assert_eq!(shows(&mut detail), None, "nobody saw the field");

        detail.begin_field(true);
        draw(&mut detail, &device, 0, ONE);
        assert_eq!(shows(&mut detail), PARTS);
        detail.begin_field(true);
        detail.begin_field(true);
        assert_eq!(shows(&mut detail), None, "a field without the renderer");
    }

    #[test]
    fn a_renderer_that_declines_the_parts_has_drawn_the_frame() {
        let mut detail = detail();
        draw(&mut detail, &fixed(Ok(())), 0, ONE);
        let declined = fixed(Err(Declined::Frame));
        assert_eq!(draw(&mut detail, &declined, 0, ONE), None);
        assert!(!detail.memories.known);
        let lost = fixed(Err(Declined::Lost("gone".into())));
        let reason = draw(&mut detail, &lost, 0, ONE);
        assert_eq!(reason.as_deref(), Some("gone"));
    }

    #[test]
    fn the_start_in_use_tells_a_texture_from_a_picture() {
        const SECOND: u32 = FIELD | 1 << 18;
        for (starts, scaler, parts) in [
            ([0, TO_TEXTURE], FIELD, true),
            ([TO_TEXTURE, 0], FIELD, false),
            ([0, TO_TEXTURE], SECOND, false),
            ([TO_TEXTURE, 0], SECOND, true),
        ] {
            let (mut detail, device) = (detail(), fixed(Ok(())));
            draw_to(&mut detail, &device, starts, scaler);
            let asked = device.scaler.get().is_some();
            assert_eq!(asked, parts, "{starts:x?} {scaler:#x}");
        }
    }

    #[test]
    fn the_scale_has_a_limit() {
        for (asked, scale) in [(0, 1), (1, 1), (3, 3), (4, 4), (5, 4), (u32::MAX, 4)] {
            assert_eq!(Detail::new(asked, &Serial).scale(), scale);
        }
    }

    #[test]
    fn unknown_memories_are_used_again_without_their_old_frames() {
        let (mut detail, mut device) = (detail(), fixed(Ok(())));
        draw(&mut detail, &device, 0, ONE);
        let buffers = |detail: &Detail| -> Vec<_> {
            let memories = detail.memories.all.iter();
            memories.map(Vec::as_ptr).collect()
        };
        let before = buffers(&detail);
        detail.forget();
        detail.shown(&[line(7, 0, 1)]);
        assert_eq!(blue(&detail, 105, NATIVE), None);

        // The next frame is elsewhere, so nothing is known of this one.
        device.place = 5 * PIECE;
        draw(&mut detail, &device, 0, ONE);
        assert_eq!(buffers(&detail), before);
        assert_eq!(blue(&detail, 105, NATIVE), None);
        assert_eq!(blue(&detail, 105, [0; 3]), Some([0; 4]));
        for memory in &detail.memories.all {
            let written = memory.iter().filter(|&&byte| byte != 0).count();
            assert_eq!(written, 2);
        }
        detail.free();
        assert!(detail.memories.all.is_empty());
    }

    #[test]
    fn a_line_that_only_the_parts_have_is_cleared_too() {
        let (mut detail, mut device) = (detail(), fixed(Ok(())));
        device.extra = Some(5 * PIECE);
        draw(&mut detail, &device, 0, FILTERED);
        let extra = |detail: &Detail| -> Vec<_> {
            let memories = detail.memories.all.iter();
            memories.map(|memory| memory[5 * PIECE]).collect()
        };
        assert_eq!(extra(&detail), [0, 1, 2, 3, 4]);
        detail.forget();
        device.extra = None;
        draw(&mut detail, &device, 0, FILTERED);
        assert_eq!(extra(&detail), [0; 5]);
    }

    #[test]
    fn declined_parts_leave_only_the_copy_to_clear() {
        let (mut detail, declined) = (detail(), fixed(Err(Declined::Frame)));
        for _ in 0..2 {
            draw(&mut detail, &declined, 0, ONE);
            assert_eq!(detail.memories.written, 1);
        }
        draw(&mut detail, &fixed(Ok(())), 0, ONE);
        assert_eq!(detail.memories.written, 5);
        detail.shown(&[line(7, 0, 1)]);
        assert_eq!(blue(&detail, 105, NATIVE), PARTS);
    }

    #[test]
    fn run_ahead_draws_no_parts() {
        let (mut detail, device) = (detail(), fixed(Ok(())));
        let mut asks = |seen| {
            detail.begin_field(seen);
            device.scaler.set(None);
            draw(&mut detail, &device, 0, ONE);
            device.scaler.get().is_some()
        };
        assert!(asks(true));
        // One field ahead, then two.
        for seen in [false, true, false, true, false, false, true] {
            assert!(!asks(seen));
        }
        assert!(asks(true), "run-ahead is over");
    }
}
