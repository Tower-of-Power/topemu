// SPDX-License-Identifier: MPL-2.0
use super::*;

#[derive(Default)]
struct Clock {
    next: u64,
}

impl DotSink for Clock {
    fn ticked(&mut self, _: &crate::Raster, _: u64) {}
    fn source(&mut self, _: u32, _: u64) -> Option<u16> {
        None
    }
    fn dot(&mut self, at: u64, dot: &VideoDot) {
        self.next = at + u64::from(dot.period);
    }
}

fn dot_at_slot(p: &Ports, slot: u16) -> u16 {
    if slot == 0 {
        // H32's table also contains a slot zero in its skipped H range.
        return 0x1e9;
    }
    let timing = p.dot_plan().unwrap().timing;
    u16::try_from(timing.dots.iter().position(|&(s, _)| s == slot).unwrap()).unwrap()
}

fn run_to_h(p: &mut Ports, clock: &mut Clock, h: u16, output: &mut Vec<MdRasterEvent>) {
    for _ in 0..440 {
        let next = clock.next;
        p.sample_dots_raster(VideoHacks::DEFAULT, next, next + 1, clock, &mut |event| {
            output.push(event);
        })
        .unwrap();
        if p.raster.state.h == h {
            return;
        }
    }
    panic!("failed to reach H={h:#x}");
}

fn sprite_tables() -> Ports {
    let mut p = device();
    p.write_control(0x8540);
    for i in 0u8..80 {
        let addr = 0x8000 + u32::from(i) * 8;
        for (offset, value) in [220, 0, (i + 1) % 80, 12, 0, 0, 128, 0]
            .into_iter()
            .enumerate()
        {
            p.store_byte(addr + u32::try_from(offset).unwrap(), value);
        }
    }
    for i in 0..128 {
        p.store_byte(i, 0x11);
    }
    p.picture.line = 40;
    p.raster.state.v = 40;
    p.raster.state.h = dot_at_slot(&p, 175);
    p.refresh_line();
    p
}

fn assert_scan_visits(events: &[MdRasterEvent]) {
    use RasterEvent::SpriteScan;
    let visits: Vec<_> = events
        .iter()
        .filter_map(|e| {
            if let SpriteScan {
                target: 42,
                index,
                decision,
                y,
                ..
            } = e.kind
            {
                Some((index, decision, y))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(visits.len(), 80);
    for (i, &(index, decision, y)) in visits.iter().enumerate() {
        let i = u8::try_from(i).unwrap();
        assert_eq!(index, i);
        assert_eq!(
            (decision, y),
            match i {
                0..34 => (SpriteScanDecision::OutsideLine, 220),
                34..54 => (SpriteScanDecision::Selected { order: i - 34 }, 170),
                _ => (SpriteScanDecision::LineLimit, 170),
            }
        );
    }
}

#[test]
fn raster_capture_records_sat_changes_overflow_and_the_actual_tile_budget() {
    use RasterEvent::{SpriteAttribute, SpriteFetchEnd, SpriteScan, SpriteScanStart, SpriteTile};
    let mut p = sprite_tables();
    let mut clock = Clock::default();
    let mut events = Vec::new();
    let hole = dot_at_slot(&p, 198);
    run_to_h(&mut p, &mut clock, hole, &mut events);
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e.kind, SpriteScan { .. }))
            .count(),
        34
    );
    for i in 0..80 {
        p.store_byte(0x8000 + i * 8, 170);
    }
    let checkpoint = dot_at_slot(&p, 13);
    run_to_h(&mut p, &mut clock, checkpoint, &mut events);

    let scan_start = events
        .iter()
        .find(|e| matches!(e.kind, SpriteScanStart { .. }))
        .unwrap();
    assert_eq!(
        scan_start.kind,
        SpriteScanStart {
            target: 42,
            limit: 20
        }
    );
    assert_eq!(scan_start.beam.counters.h, dot_at_slot(&p, 181));
    assert_eq!(scan_start.beam.line, 40);
    assert_scan_visits(&events);
    assert_eq!(p.picture.flags & 0x40, 0x40);

    // Attributes re-read cached Y and fetch X from VRAM after selection.
    p.store_byte(0x8000 + 34 * 8, 169);
    p.store_byte(0x8000 + 36 * 8 + 6, 0);
    let attr = dot_at_slot(&p, 18);
    run_to_h(&mut p, &mut clock, attr, &mut events);
    assert_eq!(
        events.last().unwrap().kind,
        SpriteAttribute {
            target: 42,
            order: 0,
            index: 34,
            address: 0x8000 + 34 * 8 + 4,
            y: 169,
            x: 128,
            row: 1,
            width: 4,
            height: 1,
            attribute: 0,
        }
    );
    run_to_h(&mut p, &mut clock, checkpoint, &mut events);
    assert!(events.iter().any(|e| e.kind
        == SpriteFetchEnd {
            target: 42,
            attributes: 20,
            completed: 10,
            partial_tiles: 0,
        }));
    assert!(events.iter().any(|e| matches!(
        e.kind,
        SpriteTile {
            target: 42,
            index: 35,
            result: SpriteTileResult::Composited {
                collisions: 8,
                written: 0,
                ..
            },
            ..
        }
    )));
    assert!(events.iter().any(|e| matches!(
        e.kind,
        SpriteTile {
            target: 42,
            index: 36,
            result: SpriteTileResult::Masked,
            ..
        }
    )));
}

#[test]
fn raster_capture_reports_when_scroll_and_window_changes_are_consumed() {
    use RasterEvent::{HScrollLatch, PlaneScroll, RegisterChange, WindowLatch};
    for (mode, window_h) in [(0, 0x108), (0x81, 0x148)] {
        let mut p = device();
        p.write_control(0x8c00 | mode);
        p.write_control(0x8d20);
        for (address, value) in [(0x8000, 3u16), (0x8002, 5), (0x8400, 7), (0x8402, 9)] {
            let [lo, hi] = value.to_le_bytes();
            p.store_byte(address, lo);
            p.store_byte(address + 1, hi);
        }
        assert!(p.vsram.set16(0, 6));
        assert!(p.vsram.set16(20, 12));
        p.picture.line = 40;
        p.raster.state.v = 40;
        p.raster.state.h = dot_at_slot(&p, 0);
        let mut clock = Clock::default();
        let mut events = Vec::new();
        let h = dot_at_slot(&p, 45);
        assert!((PICTURE_START..PICTURE_START + p.raster.width().pixels()).contains(&h));
        run_to_h(&mut p, &mut clock, h, &mut events);
        let write_at = clock.next - 1;
        for word in [0x8b04, 0x8d21, 0x9182, 0x9208, 0x9182] {
            p.write_control_raster(word, write_at, 0, &mut |e| events.push(e));
        }
        assert_eq!(events.iter().filter(|e| e.tick == write_at).count(), 4);
        assert!(events.iter().any(|e| matches!(
            e.kind,
            RegisterChange {
                register: 17,
                before: 0,
                after: 0x82,
                ..
            }
        ) && e.tick == write_at
            && e.beam.line == 40));

        let h = dot_at_slot(&p, 53);
        run_to_h(&mut p, &mut clock, h, &mut events);
        assert!(events.iter().any(|e| matches!(
            e.kind,
            PlaneScroll {
                plane: 0,
                group: 6,
                hscroll: 3,
                vscroll: 12,
                vsram_word: Some(10),
                window: false
            }
        ) && e.tick > write_at
            && e.beam.line == 40));
        run_to_h(&mut p, &mut clock, window_h, &mut events);
        let latch = events.last().unwrap();
        assert_eq!(latch.kind, WindowLatch { window: [0x82, 8] });
        assert_eq!(latch.beam.counters.h, window_h);
        assert!(latch.tick > write_at);
        run_to_h(&mut p, &mut clock, h, &mut events);
        let latches: Vec<_> = events
            .iter()
            .filter_map(|e| {
                if let HScrollLatch {
                    address, scroll, ..
                } = e.kind
                {
                    Some((e.beam.line, address, scroll))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(latches, [(40, 0x8000, [3, 5]), (41, 0x8400, [7, 9])]);
        assert!(events.iter().any(|e| e.beam.line == 41
            && matches!(
                e.kind,
                PlaneScroll {
                    plane: 0,
                    group: 6,
                    hscroll: 0,
                    vscroll: 0,
                    vsram_word: None,
                    window: true
                }
            )));
    }
}

#[test]
fn raster_capture_uses_scan_width_and_skipped_opportunities_at_checkpoint() {
    use top_bus::av::md_raster::{SpriteScanEnd, SpriteScanWindow};

    for (freeze_slot, expected, scanned) in [
        (None, SpriteScanEnd::SlotsEnded, 70),
        (Some(185), SpriteScanEnd::Frozen, 68),
        (Some(181), SpriteScanEnd::Frozen, 0),
    ] {
        let mut p = sprite_tables();
        p.picture.target = 39;
        p.picture.count = 8;
        p.picture.scanned = 16;
        let mut window = SpriteScanWindow::default();
        let mut ends = Vec::new();
        let mut emit = |mut event: MdRasterEvent| {
            window.observe(&mut event.kind);
            if matches!(event.kind, RasterEvent::SpriteScanEnd { .. }) {
                ends.push(event.kind);
            }
        };
        let mut tap = RasterTap {
            tick: 0,
            emit: &mut emit,
        };
        // 28 tail opportunities plus seven head slots at H40.
        for slot in (181..210).chain(0..7) {
            p.write_debug(if freeze_slot == Some(slot) { 0x4000 } else { 0 })
                .unwrap();
            p.service_render_slot(slot, &mut tap, |_| None).unwrap();
        }
        // Neither the narrower walk limit nor a late debug change applies.
        p.write_control(0x8c00);
        p.write_debug(if freeze_slot.is_none() { 0x4000 } else { 0 })
            .unwrap();
        p.service_render_slot(13, &mut tap, |_| None).unwrap();
        assert_eq!(
            ends,
            [RasterEvent::SpriteScanEnd {
                target: 42,
                scanned,
                selected: 0,
                reason: expected
            }]
        );
    }
}
