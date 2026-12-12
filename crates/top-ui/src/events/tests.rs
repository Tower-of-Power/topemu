// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{Painter, UiBridge, UiEvent, UiInput};
use top_gfx::{GfxBackend, PresentRequest, ReadTarget, SurfaceConfig, Vsync, reference::Reference};
use top_host_api::Time;
use top_host_api::observe::*;

fn line_start(line: u16) -> ObservationRecord {
    let start = Time::md(u64::from(line) * 10260);
    let pos = RasterPosition {
        v: line,
        mode: [0, 4, 0],
        ..Default::default()
    };
    let anchor = Anchor {
        sequence: line.into(),
        at: start,
        position: pos,
    };
    ObservationRecord {
        claim: CLAIM_RASTER_LINE,
        kind: KIND_LINE_START,
        source: SOURCE_VDP,
        phase: Phase::Device,
        at: start,
        initiator: None,
        receiver: None,
        field_id: 4,
        key: SemanticKey {
            domain: 0,
            edge: start.edge,
            stage: Stage::DeviceChange,
            application_order: 0,
            source: SOURCE_VDP,
            slot: SLOT_LINE_START,
            subevent: 0,
        },
        context: Context {
            anchor: Some(anchor),
            detail: Detail::Raster {
                before_v: line.saturating_sub(1),
                after: pos,
            },
            ..Default::default()
        },
        instruction: CapturedBytes::default(),
        peek: CapturedBytes::default(),
    }
}

fn field() -> ObservationPacket {
    let mut p = ObservationPacket::reserved(96);
    p.header.session = 7;
    p.header.epoch = 1;
    p.header.revision = 1;
    p.header.partial = false;
    for line in 0..24u16 {
        let r = line_start(line);
        let start = r.at;
        p.records.push(r.clone());
        let tick = if line == 18 {
            5130
        } else {
            320 + u64::from(line) * 367
        };
        let (kind, claim, source, detail) = match line % 3 {
            0 => (
                KIND_VDP_DATA,
                CLAIM_VDP_DATA,
                SOURCE_M68000,
                Detail::Data {
                    word: 0xEEE,
                    command: Command {
                        code: 3,
                        address: 6,
                        second: false,
                    },
                    destination: Destination::Cram,
                },
            ),
            1 => (
                KIND_YM_PORT,
                CLAIM_YM_PORT,
                SOURCE_Z80,
                Detail::Ym {
                    port: 1,
                    byte: 0x27,
                },
            ),
            _ => (
                KIND_IRQ_LINE,
                CLAIM_IRQ_HINT,
                SOURCE_VDP,
                Detail::Interrupt {
                    before: Irq::default(),
                    after: Irq::default(),
                    from: 0,
                    to: 4,
                },
            ),
        };
        let at = Time::md(start.edge + tick);
        let mut e = ObservationRecord {
            kind,
            claim,
            source,
            at,
            phase: Phase::Effect,
            receiver: Some(match kind {
                KIND_YM_PORT => SOURCE_YM2612,
                KIND_IRQ_LINE => SOURCE_M68000,
                _ => SOURCE_VDP,
            }),
            key: SemanticKey {
                edge: at.edge,
                source,
                slot: slot_for_kind(kind),
                ..r.key
            },
            context: Context {
                detail,
                ..r.context
            },
            ..r
        };
        if source == SOURCE_M68000 {
            e.context.start = Some(InstructionStart {
                at: start,
                pc: 0x200,
                bank: None,
            });
            e.instruction = CapturedBytes::prefix(&[0x30, 0x80]); // MOVE.W D0,(A0)
        }
        p.records.push(e);
    }
    p.header.coverage_end = Time::md(24 * 10260);
    p.header.cut = p.header.coverage_end;
    p
}

#[test]
fn filter_and_prefill_use_captured_event_operands() {
    let p = field();
    let e = &p.records[13];
    let x = Expression::compile("line == 6 && value == $EEE").unwrap();
    assert!(evaluate(&x, e).unwrap());
    assert!(!evaluate(&x, &p.records[1]).unwrap());
    assert!(evaluate(&Expression::compile("peek8(m68k,0)").unwrap(), e).is_err());
    for action in [RuleAction::Mark, RuleAction::Stop] {
        let r = rule(e, action);
        assert_eq!(r.source, SourceId(SOURCE_M68000.into()));
        let RuleSelector::Conditional { trigger, options } = r.selector else {
            panic!()
        };
        assert_eq!(
            trigger,
            RuleTrigger::Event {
                kind: KIND_VDP_DATA,
                claim: Some(CLAIM_VDP_DATA)
            }
        );
        assert_eq!(options.condition.as_deref(), Some("value == $EEE"));
        assert_eq!(options.action, action);
    }
    let listing = |event: &ObservationRecord| {
        crate::debugger::View::from_event(event).listing(SourceId(1), 0x200, 1)
    };
    assert_eq!(listing(e).unwrap()[0].bytes, [0x30, 0x80]);
    let mut short = e.clone();
    short.instruction = CapturedBytes::prefix(&[0x30]);
    assert!(listing(&short).is_err());
}

fn dump_frame(
    painter: &mut Painter,
    backend: &mut Reference,
    out: &mut crate::UiFrame,
    size: [u32; 2],
    name: Option<&str>,
    dir: &std::path::Path,
) {
    let mut frame = backend.begin_frame().unwrap();
    painter
        .paint(
            backend,
            &mut frame,
            out.pixels_per_point,
            std::mem::take(&mut out.textures),
            if name.is_some() { &out.meshes } else { &[] },
            |err| panic!("{err}"),
        )
        .unwrap();
    backend
        .end_frame(frame, PresentRequest { vsync: Vsync::Off })
        .unwrap();
    if let Some(name) = name {
        let mut pixels = vec![0; (size[0] * size[1] * 4) as usize];
        backend
            .read_back(ReadTarget::Composed, &mut pixels)
            .unwrap();
        let img =
            egui::ColorImage::from_rgba_unmultiplied([size[0] as usize, size[1] as usize], &pixels);
        std::fs::write(
            dir.join(format!("{name}.png")),
            crate::vdp::png(&img).unwrap(),
        )
        .unwrap();
    }
}

#[test]
#[allow(clippy::cast_possible_truncation)]
fn hover_and_select_field_at_both_display_scales() {
    for scale in [1_u16, 2] {
        let mut p = field();
        let mut viewer = Viewer {
            open: true,
            ..Default::default()
        };
        let mut bridge = UiBridge::default();
        let mut painter = Painter::default();
        let mut backend = Reference::default();
        let size = [850 * u32::from(scale), 740 * u32::from(scale)];
        backend.configure_surface(&SurfaceConfig { size }).unwrap();
        let mut tick = 0;
        let mut pass = |viewer: &mut Viewer,
                        p: &ObservationPacket,
                        events: Vec<UiEvent>,
                        name: Option<&str>| {
            tick += 1;
            let mut out = bridge.run(
                UiInput {
                    size,
                    scale: f32::from(scale),
                    focused: true,
                    time: f64::from(tick) * 0.25,
                },
                events,
                |ui| {
                    viewer.show(ui, Some(p), None);
                },
            );
            if scale == 1
                && let Some(dir) = std::env::var_os("TOP_UI_DUMP")
            {
                dump_frame(
                    &mut painter,
                    &mut backend,
                    &mut out,
                    size,
                    name,
                    std::path::Path::new(&dir),
                );
            } else {
                out.textures.clear();
            }
            out.accessibility.unwrap()
        };
        pass(&mut viewer, &p, vec![], None);
        let tree = pass(&mut viewer, &p, vec![], Some("field-map"));
        let rect = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Field map"))
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let point = [
            ((rect.x0 + 46. + rect.x1 - 22.) * 0.5) as f32 * f32::from(scale),
            (rect.y0 + 9. + (rect.y1 - rect.y0 - 31.) * (18.5 / 24.)) as f32 * f32::from(scale),
        ];
        pass(&mut viewer, &p, vec![UiEvent::PointerMoved(point)], None);
        pass(&mut viewer, &p, vec![], None);
        for _ in 0..6 {
            pass(&mut viewer, &p, vec![], None);
        }
        let hover = pass(&mut viewer, &p, vec![UiEvent::PointerMoved(point)], None);
        assert!(hover.nodes.iter().any(|(_, n)| {
            n.label()
                .or(n.value())
                .is_some_and(|v| v.contains(CLAIM_VDP_DATA))
        }));
        for pressed in [true, false] {
            pass(
                &mut viewer,
                &p,
                vec![UiEvent::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
                None,
            );
        }
        assert_eq!(viewer.selected.as_ref().unwrap().1, p.records[37]);
        assert_eq!(viewer.page, 1);
        assert_eq!(viewer.focus.row().unwrap().0, p.records[37].at.edge);
        pass(
            &mut viewer,
            &p,
            vec![UiEvent::PointerGone],
            Some("event-detail"),
        );
        add_gap(&mut p);
        pass(&mut viewer, &p, vec![], Some("loss-gap"));
    }
}

fn add_gap(p: &mut ObservationPacket) {
    p.header.gap = SuffixGap {
        inexact: true,
        dropped: 17,
        first_tick: Some(242_000),
        last_tick: Some(246_230),
        payload_cap: true,
        ..Default::default()
    };
    p.header.evicted = true;
    p.header.coverage_start = Time::md(10260);
    p.records
        .retain(|r| r.at.edge >= 10260 && r.at.edge < 242_000);
    p.header.partial = true;
    p.header.revision += 1;
}
