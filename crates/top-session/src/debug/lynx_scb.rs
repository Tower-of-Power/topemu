// SPDX-License-Identifier: MPL-2.0
//! Retained Suzy SCB inspection and physical DRAM write attribution.

use alloc::{boxed::Box, collections::VecDeque, vec, vec::Vec};

use top_core::{Apply, Time, lynx::lynx_scb_trace as trace};
use top_host_api::{
    AppliedWrite, LastWriter, LynxScbCollision, LynxScbControl, LynxScbDisposition, LynxScbEntry,
    LynxScbLaunch, LynxScbPreview, LynxScbRect, LynxScbSetup, LynxScbStop, LynxScbTicks,
    LynxScbWriter, WriterOrigin, lynx as api,
};

use super::writers::PhysicalWriters;

const LAUNCHES: usize = 16;
const ENTRIES_PER_LAUNCH: usize = 64;
const WIDTH: usize = 160;
const HEIGHT: usize = 102;

enum Fact {
    Sprite(Apply),
    Read(u16, u8),
    Write(u16, AppliedWrite),
}

/// Publication is deferred until the scheduler retains its run. Rewind marks
/// need only save the journal length, including for single-tick tie probes.
pub(super) struct ScbInspector {
    pending: Vec<Fact>,
    launches: VecDeque<LynxScbLaunch>,
    writers: PhysicalWriters,
    current: Option<usize>,
    previous: Option<usize>,
    completed: Option<usize>,
    bytes: [u8; 27],
    fetched: usize,
    fetch_end: usize,
    pens: [u8; 16],
    preview: Option<Box<Preview>>,
    work: u8,
    restore_prefix_ticks: Option<u32>,
}

impl ScbInspector {
    pub(super) fn new(cut: Time) -> Self {
        Self {
            pending: Vec::new(),
            launches: VecDeque::new(),
            writers: PhysicalWriters::new(cut, &[(api::DRAM, 65_536)]),
            current: None,
            previous: None,
            completed: None,
            bytes: [0; 27],
            fetched: 0,
            fetch_end: 0,
            pens: [0; 16],
            preview: None,
            work: 0,
            restore_prefix_ticks: None,
        }
    }

    pub(super) const fn launches(&self) -> &VecDeque<LynxScbLaunch> {
        &self.launches
    }

    pub(super) fn apply(&mut self, event: Apply) {
        self.pending.push(Fact::Sprite(event));
    }

    pub(super) fn read(&mut self, addr: u16, value: u8) {
        self.pending.push(Fact::Read(addr, value));
    }

    pub(super) fn write(&mut self, addr: u16, write: AppliedWrite) {
        self.pending.push(Fact::Write(addr, write));
    }

    pub(super) fn external_write(&mut self, addr: u16, value: u8, at: Time) {
        self.writers.record_byte(
            api::DRAM,
            u64::from(addr),
            AppliedWrite {
                origin: WriterOrigin::DebugMutation,
                source: api::CPU,
                lanes: 1,
                value: u64::from(value),
                at,
            },
        );
    }

    pub(super) fn last_writer(&self, addr: u16) -> LastWriter {
        self.writers
            .last_writer(api::DRAM, u64::from(addr))
            .expect("Lynx DRAM")
    }

    pub(super) fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub(super) fn rewind(&mut self, len: usize) {
        self.pending.truncate(len);
    }

    pub(super) fn commit(&mut self, cut: Time) {
        let mut pending = core::mem::take(&mut self.pending);
        for fact in pending.drain(..) {
            match fact {
                Fact::Sprite(event) => self.observe(event),
                Fact::Read(addr, byte) => self.fetch(addr, byte),
                Fact::Write(addr, write) => {
                    self.writers.record_byte(api::DRAM, u64::from(addr), write);
                }
            }
        }
        self.pending = pending;
        self.writers.retain(cut);
    }

    fn clear_entry(&mut self) {
        self.current = None;
        self.previous = None;
        self.completed = None;
        self.fetch_end = 0;
        self.preview = None;
        self.restore_prefix_ticks = None;
    }

    fn current(&mut self) -> Option<&mut LynxScbEntry> {
        let index = self.current?;
        self.launches.back_mut()?.entries.get_mut(index)
    }

    fn observe(&mut self, event: Apply) {
        let [lo, hi, strobe, _] = event.addr.to_le_bytes();
        let address = u16::from_le_bytes([lo, hi]);
        match event.order {
            trace::SPRGO => self.sprgo(event, address, strobe),
            trace::BEGIN => self.begin(event.at, address),
            trace::PENS => {
                let pens = words(event.written, event.sampled);
                self.pens = core::array::from_fn(|i| {
                    let byte = pens[i / 2];
                    if i % 2 == 0 { byte >> 4 } else { byte & 15 }
                });
            }
            trace::SETUP => self.setup(words(event.written, event.sampled)),
            trace::PIXEL if self.current.is_some() => {
                let pen = event.written.to_le_bytes()[0];
                self.preview
                    .get_or_insert_with(|| Box::new(Preview::new()))
                    .put(lo, hi, pen, event.sampled != 0);
            }
            trace::CHARGE => {
                self.work = event.written.to_le_bytes()[0];
                self.restore_prefix_ticks = (event.sampled != 0).then_some(2);
            }
            trace::SPENT => self.spent(event.written, event.sampled != 0),
            trace::END => self.end(event, address),
            _ => {}
        }
    }

    fn sprgo(&mut self, event: Apply, first_scb: u16, strobe: u8) {
        let start = strobe & 1 != 0;
        let stop = if start {
            LynxScbStop::Restarted
        } else {
            LynxScbStop::Aborted
        };
        let preview = self.preview.take().map(|preview| preview.finish());
        if let Some(entry) = self.current() {
            entry.preview = preview;
            entry.disposition = LynxScbDisposition::Interrupted;
            entry.stop = Some(stop);
        }
        self.clear_entry();
        if let Some(launch) = self.launches.back_mut()
            && launch.stop.is_none()
        {
            launch.stop = Some(stop);
        }
        if start {
            if self.launches.len() == LAUNCHES {
                self.launches.pop_front();
            }
            self.launches.push_back(LynxScbLaunch {
                field: u64::from_le_bytes(words(event.written, event.sampled)),
                at: event.at,
                first_scb,
                everon_enabled: strobe & 4 != 0,
                entries: Vec::new(),
                omitted_entries: 0,
                stop: (first_scb < 0x100).then_some(LynxScbStop::TerminalLink),
            });
        }
    }

    fn begin(&mut self, at: Time, address: u16) {
        self.previous = self.completed.take();
        self.fetched = 0;
        self.fetch_end = 5;
        let Some(launch) = self
            .launches
            .back_mut()
            .filter(|launch| launch.stop.is_none())
        else {
            return;
        };
        if launch.entries.len() == ENTRIES_PER_LAUNCH {
            launch.omitted_entries = launch.omitted_entries.saturating_add(1);
            return;
        }
        self.current = Some(launch.entries.len());
        launch.entries.push(LynxScbEntry {
            address,
            started_at: at,
            completed_at: None,
            disposition: LynxScbDisposition::InProgress,
            stop: None,
            control: None,
            next: None,
            completion_link: None,
            setup: None,
            preview: None,
            collision: None,
            ticks: LynxScbTicks::default(),
            building_pc: None,
            writers: Vec::new(),
        });
    }

    fn fetch(&mut self, addr: u16, byte: u8) {
        if self.current.is_none() || self.fetched >= self.fetch_end {
            return;
        }
        self.bytes[self.fetched] = byte;
        self.fetched += 1;
        if let LastWriter::Covered { write, .. } = self.last_writer(addr)
            && let WriterOrigin::Instruction { pc } = write.origin
            // Applied host patches can have edited DRAM since this CPU write.
            && write.value == u64::from(byte)
            && let Some(entry) = self.current()
        {
            let origin = LynxScbWriter {
                address: addr,
                pc: u16::try_from(pc).expect("65SC02 PC"),
                at: write.at,
            };
            entry.writers.push(origin);
            if entry
                .building_pc
                .is_none_or(|old| old.at.edge <= origin.at.edge)
            {
                entry.building_pc = Some(origin);
            }
        }
        if self.fetched == 5 {
            let control = decode_control(self.bytes[0], self.bytes[1], self.bytes[2]);
            let next = u16::from_le_bytes([self.bytes[3], self.bytes[4]]);
            if !control.skip {
                let setup_end = [11, 15, 17, 19][usize::from(control.reload_depth)];
                let palette_addr = addr.wrapping_add(setup_end - 4);
                let palette_len = if control.reuse_palette {
                    0
                } else if palette_addr & 0xff == 0xfa {
                    6
                } else {
                    8
                };
                self.fetch_end = usize::from(setup_end + palette_len);
            }
            if let Some(entry) = self.current() {
                entry.control = Some(control);
                entry.next = Some(next);
            }
        }
    }

    fn setup(&mut self, size: [u8; 8]) {
        let setup = LynxScbSetup {
            data: u16::from_le_bytes([self.bytes[5], self.bytes[6]]),
            hpos: i16::from_le_bytes([self.bytes[7], self.bytes[8]]),
            vpos: i16::from_le_bytes([self.bytes[9], self.bytes[10]]),
            hsize: u16::from_le_bytes([size[0], size[1]]),
            vsize: u16::from_le_bytes([size[2], size[3]]),
            stretch: i16::from_le_bytes([size[4], size[5]]),
            tilt: i16::from_le_bytes([size[6], size[7]]),
            pens: self.pens,
        };
        if let Some(entry) = self.current() {
            entry.setup = Some(setup);
        }
    }

    fn spent(&mut self, ticks: u32, pipeline: bool) {
        let work = if pipeline { 2 } else { self.work };
        let mut current_ticks = ticks;
        if !pipeline && let Some(prefix) = &mut self.restore_prefix_ticks {
            current_ticks = ticks.min(*prefix);
            *prefix -= current_ticks;
            if let Some(index) = self.previous
                && let Some(launch) = self.launches.back_mut()
            {
                add_ticks(&mut launch.entries[index].ticks, 1, ticks - current_ticks);
            }
        }
        if let Some(entry) = self.current() {
            add_ticks(&mut entry.ticks, work, current_ticks);
        }
    }

    fn end(&mut self, event: Apply, next: u16) {
        let stop = if event.written & 0x100 != 0 {
            Some(LynxScbStop::StopOnCurrent)
        } else if next < 0x100 {
            Some(LynxScbStop::TerminalLink)
        } else {
            None
        };
        let preview = self.preview.take().map(|preview| preview.finish());
        if let Some(entry) = self.current() {
            let skipped = entry.control.is_some_and(|control| control.skip);
            entry.completed_at = Some(event.at);
            entry.completion_link = Some(next);
            entry.stop = stop;
            entry.disposition = if skipped {
                LynxScbDisposition::Skipped
            } else {
                LynxScbDisposition::Completed
            };
            entry.preview = preview;
            if !skipped {
                let [max_id, ..] = event.written.to_le_bytes();
                entry.collision = Some(LynxScbCollision {
                    max_id: (max_id != u8::MAX).then_some(max_id),
                    everon_flag: (event.sampled != u32::from(u8::MAX))
                        .then_some(event.sampled != 0),
                });
            }
        }
        self.completed = self.current.take();
        self.fetch_end = 0;
        if let Some(launch) = self
            .launches
            .back_mut()
            .filter(|launch| launch.stop.is_none())
        {
            launch.stop = stop;
        }
    }
}

fn words(low: u32, high: u32) -> [u8; 8] {
    let [b0, b1, b2, b3] = low.to_le_bytes();
    let [b4, b5, b6, b7] = high.to_le_bytes();
    [b0, b1, b2, b3, b4, b5, b6, b7]
}

const fn decode_control(sprctl0: u8, sprctl1: u8, sprcoll: u8) -> LynxScbControl {
    LynxScbControl {
        sprctl0,
        sprctl1,
        sprcoll,
        sprite_type: sprctl0 & 7,
        bits_per_pen: (sprctl0 >> 6) + 1,
        horizontal_flip: sprctl0 & 0x20 != 0,
        vertical_flip: sprctl0 & 0x10 != 0,
        totally_literal: sprctl1 & 0x80 != 0,
        reload_depth: (sprctl1 >> 4) & 3,
        reuse_palette: sprctl1 & 8 != 0,
        skip: sprctl1 & 4 != 0,
        start_left: sprctl1 & 1 != 0,
        start_up: sprctl1 & 2 != 0,
        collision_disabled: sprcoll & 0x20 != 0,
        collision_id: sprcoll & 15,
    }
}

fn add_ticks(cost: &mut LynxScbTicks, work: u8, ticks: u32) {
    let ticks = u64::from(ticks);
    match work {
        0 => cost.setup += ticks,
        1 => cost.offset += ticks,
        _ => cost.data += ticks,
    }
    cost.total += ticks;
}

/// Decode Suzy's remapped pen stream into a cropped 4-bpp preview without
/// reading live memory. Suzy already applied its literal/packed decoder,
/// scale, clipping and quadrant rules before emitting each pen.
struct Preview {
    pixels: Vec<u8>,
    coverage: Vec<u8>,
    left: u8,
    top: u8,
    right: u8,
    bottom: u8,
}

impl Preview {
    fn new() -> Self {
        Self {
            pixels: vec![0; WIDTH * HEIGHT / 2],
            coverage: vec![0; WIDTH * HEIGHT / 8],
            left: u8::MAX,
            top: u8::MAX,
            right: 0,
            bottom: 0,
        }
    }

    fn put(&mut self, x: u8, y: u8, pen: u8, paints: bool) {
        self.left = self.left.min(x);
        self.right = self.right.max(x);
        self.top = self.top.min(y);
        self.bottom = self.bottom.max(y);
        let index = usize::from(y) * WIDTH + usize::from(x);
        let mask = 0x80 >> (index % 8);
        let coverage = &mut self.coverage[index / 8];
        if paints || *coverage & mask == 0 {
            let shift = 4 * (1 - index % 2);
            let slot = &mut self.pixels[index / 2];
            *slot = (*slot & !(15 << shift)) | (pen << shift);
        }
        if paints {
            *coverage |= mask;
        }
    }

    fn finish(&self) -> LynxScbPreview {
        let width = self.right - self.left + 1;
        let height = self.bottom - self.top + 1;
        let len = usize::from(width) * usize::from(height);
        let mut pixels = vec![0; len.div_ceil(2)];
        let mut coverage = vec![0; len.div_ceil(8)];
        let mut dst = 0;
        for y in self.top..=self.bottom {
            for x in self.left..=self.right {
                let src = usize::from(y) * WIDTH + usize::from(x);
                let pen = (self.pixels[src / 2] >> (4 * (1 - src % 2))) & 15;
                pixels[dst / 2] |= pen << (4 * (1 - dst % 2));
                if self.coverage[src / 8] & (0x80 >> (src % 8)) != 0 {
                    coverage[dst / 8] |= 0x80 >> (dst % 8);
                }
                dst += 1;
            }
        }
        LynxScbPreview {
            bounds: LynxScbRect {
                x: self.left,
                y: self.top,
                width,
                height,
            },
            pixels,
            coverage,
        }
    }
}
