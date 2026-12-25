// SPDX-License-Identifier: MPL-2.0
//! Batched horizontal-band rasterisation over [`Workers`] (ADR-0068 §3, §5.2).
//!
//! Visible lines of eligible primitives are queued on the core thread while the
//! time walk and noise source advance in exact serial order (Q1). At a settle
//! point (Q3), the touched rows of the colour buffer (and depth buffer when
//! used) are copied into pre-allocated scratch buffers (W4, W7), split into
//! disjoint horizontal bands across the executor, and written back in band
//! order together with the last visible line's carried pipeline registers.
//!
//! Every guest byte and every saved byte matches [`top_bus::work::Serial`]
//! bit for bit (M3). Primitives whose combiner or first blender cycle reads a
//! carried value, 4-bit or 8-bit colour images, copy mode, lines that pass the
//! image width, overlapping colour and depth buffers, and primitives that hang
//! the chip settle the queue and draw in place (Q6).

use alloc::vec;
use alloc::vec::Vec;
use core::array;

use top_bus::work::{Job, Workers};

use crate::combine::Color;
use crate::command::{CycleType, Image, other_modes as mode};
use crate::edge::Line;
use crate::framebuffer::Dram;
use crate::load::TextureSource;
use crate::noise::Noise;
use crate::raster::{Rasterizer, Setup};
use crate::state::Tmem;

/// Maximum number of horizontal bands in one batch (covers §3.5's 16-job test).
const MAX_BANDS: usize = 16;
/// Maximum number of frozen 4 KiB texture-memory snapshots in one batch (Q2).
const MAX_TMEMS: usize = 128;
/// Maximum number of distinct primitive setups in one batch.
const MAX_PRIMS: usize = 512;
/// Maximum number of queued visible lines in one batch.
const MAX_LINES: usize = 8192;
/// Maximum surface bytes per buffer (colour or depth) in one batch.
/// 1 MiB covers 640×480×16-bit (614 KiB) and 640×400×32-bit (1 MiB).
const MAX_SURFACE_BYTES: usize = 1024 * 1024;
/// Minimum total pixels in a batch before splitting across multiple jobs
/// (ADR-0068 §7.1: small batches run in place on the caller).
const MIN_SPLIT_PIXELS: u32 = 1024;

/// Direct access to main memory for loading and storing contiguous row bands
/// (ADR-0068 §3.1 W4).
pub trait BandMemory: Dram {
    /// Whether `start..end` (even byte bounds) lies in contiguous direct
    /// memory that can be copied in and out without side effects.
    fn can_slice(&self, start: u32, end: u32) -> bool;

    /// Copies `bytes` and unpacked per-halfword hidden bits (low 2 bits of
    /// each byte) from `start`.
    fn read_band(&self, start: u32, bytes: &mut [u8], ninth: &mut [u8]);

    /// Writes `bytes` and unpacked per-halfword hidden bits back to `start`.
    fn write_band(&mut self, start: u32, bytes: &[u8], ninth: &[u8]);
}

/// How the active batch uses the depth buffer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum DepthUse {
    #[default]
    None,
    ReadOnly,
    ReadWrite,
}

impl DepthUse {
    const fn active(self) -> bool {
        !matches!(self, Self::None)
    }

    const fn writes(self) -> bool {
        matches!(self, Self::ReadWrite)
    }

    const fn from_setup(setup: &Setup) -> Self {
        if setup.writes_depth() {
            Self::ReadWrite
        } else if setup.uses_depth() {
            Self::ReadOnly
        } else {
            Self::None
        }
    }

    const fn combine(self, other: Self) -> Self {
        match (self, other) {
            (Self::ReadWrite, _) | (_, Self::ReadWrite) => Self::ReadWrite,
            (Self::ReadOnly, _) | (_, Self::ReadOnly) => Self::ReadOnly,
            (Self::None, Self::None) => Self::None,
        }
    }
}

/// One queued primitive's frozen setup and texture-memory snapshot index.
#[derive(Clone, Copy, Debug)]
struct QueuedPrim {
    setup: Setup,
    tmem: u16,
}

/// One queued visible line, with its pre-line noise and lookahead line.
#[derive(Clone, Copy, Debug)]
struct QueuedLine {
    prim: u16,
    seq: u32,
    line: Line,
    next: Option<Line>,
    noise: Noise,
}

/// Per-band carry-over registers merged in fixed order after a batch.
#[derive(Clone, Copy, Debug, Default)]
struct BandCarry {
    /// Last `seq` that wrote each of the 8 `WriteBuffer::hidden` slots.
    hidden_seq: [u32; 8],
    hidden_val: [u8; 8],
    /// Last `OneCycle`/`TwoCycle` visible line drawn in this band.
    last_pixel_seq: u32,
    combined: Color,
    memory_alpha: i32,
    past_delta: i32,
    /// Last `OneCycle`/`TwoCycle` visible line with `IMAGE_READ` enabled.
    last_mem_rgb_seq: u32,
    memory_rgb: [i32; 3],
    /// Last `OneCycle`/`TwoCycle` visible line with `leveled` enabled.
    last_level_seq: u32,
    level: i32,
}

/// Private memory slices for one horizontal band during a parallel batch.
struct BandDram<'a> {
    color_base: u32,
    color_end: u32,
    color_bytes: &'a mut [u8],
    color_ninth: &'a mut [u8],
    depth_base: u32,
    depth_end: u32,
    depth_bytes: &'a mut [u8],
    depth_ninth: &'a mut [u8],
    seq: u32,
    hidden_seq: [u32; 8],
    hidden_val: [u8; 8],
}

impl TextureSource for BandDram<'_> {
    fn read(&mut self, address: u32) -> [u8; 8] {
        let addr = address & 0xff_ffff;
        let mut out = [0u8; 8];
        if addr >= self.color_base && addr < self.color_end {
            let start = (addr - self.color_base) as usize;
            let len = (self.color_bytes.len() - start).min(8);
            out[..len].copy_from_slice(&self.color_bytes[start..start + len]);
        }
        out
    }
}

impl Dram for BandDram<'_> {
    fn read_half(&mut self, address: u32) -> (u16, u8) {
        let addr = address & 0xff_fffe;
        if addr >= self.color_base && addr < self.color_end {
            let index = (addr - self.color_base) as usize;
            let word = u16::from_be_bytes([self.color_bytes[index], self.color_bytes[index + 1]]);
            return (word, self.color_ninth[index >> 1]);
        }
        if addr >= self.depth_base && addr < self.depth_end {
            let index = (addr - self.depth_base) as usize;
            let word = u16::from_be_bytes([self.depth_bytes[index], self.depth_bytes[index + 1]]);
            return (word, self.depth_ninth[index >> 1]);
        }
        (0, 0)
    }

    fn write_half(&mut self, address: u32, value: u16, hidden: u8) {
        let addr = address & 0xff_fffe;
        let hidden = hidden & 3;
        if addr >= self.color_base && addr < self.color_end {
            let index = (addr - self.color_base) as usize;
            self.color_bytes[index..index + 2].copy_from_slice(&value.to_be_bytes());
            self.color_ninth[index >> 1] = hidden;
            // Only colour-buffer writes pass through `WriteBuffer::half`.
            let slot = (addr >> 1 & 7) as usize;
            self.hidden_seq[slot] = self.seq;
            self.hidden_val[slot] = hidden;
            return;
        }
        if addr >= self.depth_base && addr < self.depth_end {
            let index = (addr - self.depth_base) as usize;
            self.depth_bytes[index..index + 2].copy_from_slice(&value.to_be_bytes());
            self.depth_ninth[index >> 1] = hidden;
        }
    }

    fn write_byte(&mut self, _address: u32, _value: u8, _hidden: bool) {
        unreachable!("batched lines are 16-bit or 32-bit and never copy mode");
    }
}

/// Exclusive workspace handed to one band job.
struct BandSlice<'a> {
    top_y: i32,
    end_y: i32,
    dram: BandDram<'a>,
    carry: &'a mut BandCarry,
}

impl BandSlice<'_> {
    fn execute(mut self, prims: &[QueuedPrim], lines: &[QueuedLine], tmems: &[Tmem]) {
        let mut local = Rasterizer::default();
        for qline in lines {
            let y = qline.line.y;
            if y < self.top_y || y >= self.end_y {
                continue;
            }
            let prim = &prims[usize::from(qline.prim)];
            let setup = &prim.setup;
            let tmem = &tmems[usize::from(prim.tmem)];
            self.dram.seq = qline.seq;
            local.draw_band_line(
                setup,
                &qline.line,
                qline.next.as_ref(),
                qline.noise,
                tmem,
                &mut self.dram,
            );
            if matches!(setup.cycle, CycleType::OneCycle | CycleType::TwoCycle) {
                self.carry.last_pixel_seq = qline.seq;
                self.carry.combined = local.combined_color();
                self.carry.memory_alpha = local.memory_color()[3];
                self.carry.past_delta = local.past_delta();
                if setup.has(mode::IMAGE_READ) {
                    self.carry.last_mem_rgb_seq = qline.seq;
                    let mem = local.memory_color();
                    self.carry.memory_rgb = [mem[0], mem[1], mem[2]];
                }
                if setup.leveled {
                    self.carry.last_level_seq = qline.seq;
                    self.carry.level = local.level_fraction();
                }
            }
        }
        self.carry.hidden_seq = self.dram.hidden_seq;
        self.carry.hidden_val = self.dram.hidden_val;
    }
}

/// Queue of frozen lines and pre-allocated scratch buffers (ADR-0068 W7).
///
/// Not machine state: empty at every cut (Q4).
#[derive(Clone, Debug, Default)]
pub struct BatchQueue {
    /// Shared colour-image descriptor of the active batch.
    image: Image,
    /// Colour row stride in bytes (`width << (size - 1)`).
    color_stride: u32,
    /// Shared depth-image base address when `depth_use` is active.
    depth_address: u32,
    /// Depth row stride in bytes (`width << 1`).
    depth_stride: u32,
    depth_use: DepthUse,
    /// Inclusive row bounds of all queued lines.
    min_y: i32,
    max_y: i32,
    /// Cached byte bounds for O(1) settle-point overlap tests.
    color_lo: u32,
    color_hi: u32,
    depth_lo: u32,
    depth_hi: u32,
    /// Total queued pixels (for `MIN_SPLIT_PIXELS`).
    total_pixels: u32,
    /// True if `tmem` changed since the last snapshot pushed to `tmems`.
    tmem_dirty: bool,
    /// Setup key of the currently open primitive (`prims.last()`).
    current_prim_valid: bool,
    prepared: bool,
    prims: Vec<QueuedPrim>,
    lines: Vec<QueuedLine>,
    tmems: Vec<Tmem>,
    /// Pre-allocated band scratch buffers (W7).
    color_buf: Vec<u8>,
    color_ninth: Vec<u8>,
    depth_buf: Vec<u8>,
    depth_ninth: Vec<u8>,
}

/// Computes `[base + first_row * stride, base + (first_row + rows) * stride)`
/// if it stays within `u32` and `MAX_SURFACE_BYTES` and is sliceable in `memory`.
fn checked_range(
    base: u32,
    first_row: i32,
    rows: u32,
    stride: u32,
    memory: &impl BandMemory,
) -> Option<(u32, u32)> {
    let offset = (first_row as u32).checked_mul(stride)?;
    let start = base.checked_add(offset)?;
    let bytes = rows.checked_mul(stride)?;
    let end = start.checked_add(bytes)?;
    ((bytes as usize) <= MAX_SURFACE_BYTES && memory.can_slice(start, end)).then_some((start, end))
}

const fn ranges_overlap(a: (u32, u32), b: (u32, u32)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

impl BatchQueue {
    /// Creates an empty queue with scratch pre-allocated (W7).
    #[must_use]
    pub fn new() -> Self {
        let mut queue = Self::default();
        queue.prepare();
        queue
    }

    /// Pre-allocates all queue and scratch storage once at session start (W7).
    pub fn prepare(&mut self) {
        if self.prepared {
            return;
        }
        self.prims = Vec::with_capacity(MAX_PRIMS);
        self.lines = Vec::with_capacity(MAX_LINES);
        self.tmems = Vec::with_capacity(MAX_TMEMS);
        self.color_buf = vec![0; MAX_SURFACE_BYTES];
        self.color_ninth = vec![0; MAX_SURFACE_BYTES / 2];
        self.depth_buf = vec![0; MAX_SURFACE_BYTES];
        self.depth_ninth = vec![0; MAX_SURFACE_BYTES / 2];
        self.prepared = true;
    }

    /// Whether no lines are queued.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Whether `[address, address + len)` overlaps any queued colour or depth
    /// byte range (Q3.1, Q3.2, Q3.4).
    #[inline]
    #[must_use]
    pub fn touches(&self, address: u32, len: u32) -> bool {
        if self.lines.is_empty() || len == 0 {
            return false;
        }
        let end = address.saturating_add(len);
        if address < self.color_hi && end > self.color_lo {
            return true;
        }
        self.depth_use.active() && address < self.depth_hi && end > self.depth_lo
    }

    /// Records that `tmem` was modified by a load command.
    pub const fn mark_tmem_changed(&mut self) {
        self.tmem_dirty = true;
    }

    /// Records that a new primitive started (so the next queued line appends a
    /// fresh [`QueuedPrim`]).
    pub const fn mark_new_primitive(&mut self) {
        self.current_prim_valid = false;
    }

    /// Checks whether a single line can be batched on its own.
    fn line_fits(setup: &Setup, y: i32, memory: &impl BandMemory) -> bool {
        let color_stride = setup.color_row_bytes();
        let Some(color_span) = checked_range(setup.image.address, y, 1, color_stride, memory)
        else {
            return false;
        };
        if !setup.uses_depth() {
            return true;
        }
        let depth_addr = setup.depth_address & !1;
        let depth_stride = setup.depth_row_bytes();
        checked_range(depth_addr, y, 1, depth_stride, memory)
            .is_some_and(|depth_span| !ranges_overlap(color_span, depth_span))
    }

    /// Checks whether appending a line of `setup` at row `y` is compatible
    /// with the currently active batch.
    fn batch_compatible(&self, setup: &Setup, y: i32, memory: &impl BandMemory) -> bool {
        let need_prim = !self.current_prim_valid;
        let need_tmem = need_prim && (self.tmem_dirty || self.tmems.is_empty());
        if self.image != setup.image
            || self.lines.len() >= MAX_LINES
            || (need_prim && self.prims.len() >= MAX_PRIMS)
            || (need_tmem && self.tmems.len() >= MAX_TMEMS)
        {
            return false;
        }
        let depth_addr = setup.depth_address & !1;
        let uses_depth = setup.uses_depth();
        if uses_depth && self.depth_use.active() && self.depth_address != depth_addr {
            return false;
        }
        let low_y = self.min_y.min(y);
        let high_y = self.max_y.max(y);
        let rows = (high_y - low_y + 1) as u32;
        let Some(color_span) = checked_range(
            setup.image.address,
            low_y,
            rows,
            setup.color_row_bytes(),
            memory,
        ) else {
            return false;
        };
        if !self.depth_use.active() && !uses_depth {
            return true;
        }
        let active_depth = if self.depth_use.active() {
            self.depth_address
        } else {
            depth_addr
        };
        checked_range(active_depth, low_y, rows, setup.depth_row_bytes(), memory)
            .is_some_and(|depth_span| !ranges_overlap(color_span, depth_span))
    }

    /// Attempts to queue one visible line. Returns `true` if queued, or `false`
    /// after flushing any prior batch if this line must be drawn in place.
    #[allow(
        clippy::too_many_arguments,
        reason = "internal pipeline-to-queue handoff"
    )]
    pub(crate) fn try_push_line(
        &mut self,
        rasterizer: &mut Rasterizer,
        setup: &Setup,
        line: Line,
        next: Option<Line>,
        noise: Noise,
        pixels: u32,
        tmem: &Tmem,
        memory: &mut impl BandMemory,
        workers: &dyn Workers,
    ) -> bool {
        if !self.prepared {
            self.prepare();
        }
        if !Self::line_fits(setup, line.y, memory) {
            self.flush(rasterizer, memory, workers);
            return false;
        }
        if !self.lines.is_empty() && !self.batch_compatible(setup, line.y, memory) {
            self.flush(rasterizer, memory, workers);
        }
        self.record_line(setup, line, next, noise, pixels, tmem);
        true
    }

    fn record_line(
        &mut self,
        setup: &Setup,
        line: Line,
        next: Option<Line>,
        noise: Noise,
        pixels: u32,
        tmem: &Tmem,
    ) {
        let depth_use = DepthUse::from_setup(setup);
        let depth_addr = setup.depth_address & !1;
        let y = line.y;
        if self.lines.is_empty() {
            self.image = setup.image;
            self.color_stride = setup.color_row_bytes();
            self.depth_address = depth_addr;
            self.depth_stride = setup.depth_row_bytes();
            self.depth_use = depth_use;
            self.min_y = y;
            self.max_y = y;
            self.total_pixels = 0;
            self.tmem_dirty = true;
            self.current_prim_valid = false;
        } else {
            if depth_use.active() && !self.depth_use.active() {
                self.depth_address = depth_addr;
            }
            self.depth_use = self.depth_use.combine(depth_use);
            self.min_y = self.min_y.min(y);
            self.max_y = self.max_y.max(y);
        }

        let rows = (self.max_y - self.min_y + 1) as u32;
        self.color_lo = self
            .image
            .address
            .wrapping_add((self.min_y as u32).wrapping_mul(self.color_stride));
        self.color_hi = self.color_lo.wrapping_add(rows * self.color_stride);
        if self.depth_use.active() {
            self.depth_lo = self
                .depth_address
                .wrapping_add((self.min_y as u32).wrapping_mul(self.depth_stride));
            self.depth_hi = self.depth_lo.wrapping_add(rows * self.depth_stride);
        } else {
            self.depth_lo = 0;
            self.depth_hi = 0;
        }

        if !self.current_prim_valid {
            if self.tmem_dirty || self.tmems.is_empty() {
                self.tmems.push(*tmem);
                self.tmem_dirty = false;
            }
            let tmem_idx = (self.tmems.len() - 1) as u16;
            self.prims.push(QueuedPrim {
                setup: *setup,
                tmem: tmem_idx,
            });
            self.current_prim_valid = true;
        }

        let prim_idx = (self.prims.len() - 1) as u16;
        let seq = (self.lines.len() + 1) as u32;
        self.lines.push(QueuedLine {
            prim: prim_idx,
            seq,
            line,
            next,
            noise,
        });
        self.total_pixels = self.total_pixels.saturating_add(pixels);
    }

    /// Draws all queued lines across `workers`, writes the bands back in order,
    /// and merges the final carried pipeline registers into `rasterizer`.
    pub fn flush(
        &mut self,
        rasterizer: &mut Rasterizer,
        memory: &mut impl BandMemory,
        workers: &dyn Workers,
    ) {
        if self.lines.is_empty() {
            return;
        }

        let min_y = self.min_y;
        let height = (self.max_y - min_y + 1) as usize;
        let color_stride = self.color_stride as usize;
        let depth_stride = self.depth_stride as usize;
        let total_color = height * color_stride;
        let total_depth = if self.depth_use.active() {
            height * depth_stride
        } else {
            0
        };
        let color_base = self.color_lo;
        let depth_base = self.depth_lo;
        let depth_use = self.depth_use;

        memory.read_band(
            color_base,
            &mut self.color_buf[..total_color],
            &mut self.color_ninth[..total_color / 2],
        );
        if depth_use.active() {
            memory.read_band(
                depth_base,
                &mut self.depth_buf[..total_depth],
                &mut self.depth_ninth[..total_depth / 2],
            );
        }

        let band_count = if self.total_pixels < MIN_SPLIT_PIXELS {
            1
        } else {
            workers.width().clamp(1, MAX_BANDS).min(height)
        };

        let mut carries = [BandCarry::default(); MAX_BANDS];
        self.run_bands(
            band_count,
            height,
            total_color,
            total_depth,
            &mut carries[..band_count],
            workers,
        );

        // Write bands back in fixed order through `BandMemory` (W4).
        memory.write_band(
            color_base,
            &self.color_buf[..total_color],
            &self.color_ninth[..total_color / 2],
        );
        if depth_use.writes() {
            memory.write_band(
                depth_base,
                &self.depth_buf[..total_depth],
                &self.depth_ninth[..total_depth / 2],
            );
        }

        merge_carries(rasterizer, &carries[..band_count]);
        self.reset();
    }

    fn run_bands(
        &mut self,
        band_count: usize,
        height: usize,
        total_color: usize,
        total_depth: usize,
        carries: &mut [BandCarry],
        workers: &dyn Workers,
    ) {
        let min_y = self.min_y;
        let color_stride = self.color_stride as usize;
        let depth_stride = self.depth_stride as usize;
        let color_base = self.color_lo;
        let depth_base = self.depth_lo;
        let has_depth = self.depth_use.active();

        let prims = &self.prims;
        let lines = &self.lines;
        let tmems = &self.tmems;

        let mut color_tail = &mut self.color_buf[..total_color];
        let mut color_hidden_tail = &mut self.color_ninth[..total_color / 2];
        let mut depth_tail = &mut self.depth_buf[..total_depth];
        let mut depth_hidden_tail = &mut self.depth_ninth[..total_depth / 2];
        let mut carry_tail = carries;

        let mut bands: [Option<BandSlice<'_>>; MAX_BANDS] = array::from_fn(|_| None);
        for (band, slot) in bands.iter_mut().enumerate().take(band_count) {
            let row_start = height * band / band_count;
            let row_end = height * (band + 1) / band_count;
            let rows = row_end - row_start;

            let color_len = rows * color_stride;
            let (color_bytes, rest_color) = color_tail.split_at_mut(color_len);
            color_tail = rest_color;
            let (color_ninth, rest_color_hidden) = color_hidden_tail.split_at_mut(color_len / 2);
            color_hidden_tail = rest_color_hidden;
            let band_color_base = color_base + (row_start * color_stride) as u32;
            let band_color_end = band_color_base + color_len as u32;

            let (depth_bytes, depth_ninth, band_depth_base, band_depth_end) = if has_depth {
                let depth_len = rows * depth_stride;
                let (bytes, rest_depth) = depth_tail.split_at_mut(depth_len);
                depth_tail = rest_depth;
                let (ninth, rest_depth_hidden) = depth_hidden_tail.split_at_mut(depth_len / 2);
                depth_hidden_tail = rest_depth_hidden;
                let start = depth_base + (row_start * depth_stride) as u32;
                (bytes, ninth, start, start + depth_len as u32)
            } else {
                (&mut [][..], &mut [][..], 0, 0)
            };

            let (carry_slot, rest_carries) = carry_tail.split_at_mut(1);
            carry_tail = rest_carries;

            *slot = Some(BandSlice {
                top_y: min_y + row_start as i32,
                end_y: min_y + row_end as i32,
                dram: BandDram {
                    color_base: band_color_base,
                    color_end: band_color_end,
                    color_bytes,
                    color_ninth,
                    depth_base: band_depth_base,
                    depth_end: band_depth_end,
                    depth_bytes,
                    depth_ninth,
                    seq: 0,
                    hidden_seq: [0; 8],
                    hidden_val: [0; 8],
                },
                carry: &mut carry_slot[0],
            });
        }

        let mut runners: [_; MAX_BANDS] = bands.map(|mut slot| {
            move || {
                if let Some(slice) = slot.take() {
                    slice.execute(prims, lines, tmems);
                }
            }
        });
        let mut refs: [&mut Job<'_>; MAX_BANDS] = runners.each_mut().map(|job| job as &mut Job<'_>);
        workers.run(&mut refs[..band_count]);
    }

    fn reset(&mut self) {
        self.depth_use = DepthUse::None;
        self.color_lo = 0;
        self.color_hi = 0;
        self.depth_lo = 0;
        self.depth_hi = 0;
        self.total_pixels = 0;
        self.current_prim_valid = false;
        self.prims.clear();
        self.lines.clear();
        self.tmems.clear();
    }
}

/// Merges per-band carried pipeline registers in fixed order (highest `seq` wins).
fn merge_carries(rasterizer: &mut Rasterizer, carries: &[BandCarry]) {
    let mut hidden_seq = [0u32; 8];
    let mut hidden_val = [0u8; 8];
    let mut best_pixel = (0u32, [0; 4], 0, 0);
    let mut best_rgb = (0u32, [0; 3]);
    let mut best_level = (0u32, 0);

    for carry in carries {
        for slot in 0..8 {
            if carry.hidden_seq[slot] > hidden_seq[slot] {
                hidden_seq[slot] = carry.hidden_seq[slot];
                hidden_val[slot] = carry.hidden_val[slot];
            }
        }
        if carry.last_pixel_seq > best_pixel.0 {
            best_pixel = (
                carry.last_pixel_seq,
                carry.combined,
                carry.memory_alpha,
                carry.past_delta,
            );
        }
        if carry.last_mem_rgb_seq > best_rgb.0 {
            best_rgb = (carry.last_mem_rgb_seq, carry.memory_rgb);
        }
        if carry.last_level_seq > best_level.0 {
            best_level = (carry.last_level_seq, carry.level);
        }
    }

    rasterizer.apply_band_merge(
        &hidden_seq,
        hidden_val,
        (best_pixel.0 != 0).then_some((best_pixel.1, best_pixel.2, best_pixel.3)),
        (best_rgb.0 != 0).then_some(best_rgb.1),
        (best_level.0 != 0).then_some(best_level.1),
    );
}
