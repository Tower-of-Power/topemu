// SPDX-License-Identifier: MPL-2.0
//! Input stage of the tile accelerator. Parameter lengths and the list
//! interrupts come from the system architecture document; the control words
//! are those that public software sends.
use top_holly::sb::{Interrupts, SB_ISTERR, SB_ISTNRM, error};
use top_holly::ta::{Global, InputState, Parameter};
use top_pvr2_format::param::{ListType, PolygonKind, TileRect, Vertex, VertexKind};

const END_OF_LIST: u32 = 0;
const USER_CLIP: u32 = 0x2000_0000;
const OBJECT_LIST_SET: u32 = 0x4000_0000;
const POLYGON: u32 = 0x8000_0000;
const SPRITE: u32 = 0xA000_0000;
const VERTEX: u32 = 0xE000_0000;
const TEXTURE: u32 = 1 << 3;
const OFFSET: u32 = 1 << 2;
const VOLUME: u32 = 1 << 6;
const FLOATING: u32 = 1 << 4;
const INTENSITY: u32 = 2 << 4;

const fn list(n: u32) -> u32 {
    n << 24
}

/// A unit with a control word and recognisable content.
fn unit(pcw: u32) -> [u32; 8] {
    [pcw, 1, 2, 3, 4, 5, 6, 7]
}

#[derive(Default)]
struct Bench {
    ta: InputState,
    irq: Interrupts,
}

impl Bench {
    fn send(&mut self, pcw: u32) -> Option<Parameter> {
        self.ta.feed(&unit(pcw), &mut self.irq)
    }

    fn normal(&self) -> u32 {
        // Without the two summary bits.
        self.irq.read(SB_ISTNRM).unwrap() & 0x3FFF_FFFF
    }

    fn errors(&self) -> u32 {
        self.irq.read(SB_ISTERR).unwrap()
    }
}

#[test]
fn every_list_opens_and_ends_with_its_interrupt() {
    for (n, kind, bit) in [
        (0, ListType::Opaque, 7),
        (1, ListType::OpaqueModifierVolume, 8),
        (2, ListType::Translucent, 9),
        (3, ListType::TranslucentModifierVolume, 10),
        (4, ListType::PunchThrough, 21),
    ] {
        let mut bench = Bench::default();
        assert!(bench.send(POLYGON | list(n)).is_some());
        assert_eq!(bench.ta.list, Some(kind));
        // Another list type does not matter while this one is open.
        assert!(bench.send(POLYGON | list((n + 2) % 5)).is_some());
        assert_eq!(bench.ta.list, Some(kind));
        assert_eq!(bench.normal(), 0);
        assert_eq!(bench.send(END_OF_LIST), Some(Parameter::EndOfList(kind)));
        assert_eq!(bench.normal(), 1 << bit);
        assert_eq!((bench.ta.list, bench.ta.lists_done), (None, 1 << n));
        assert_eq!(bench.errors(), 0);
    }
}

#[test]
fn a_lone_end_of_list_does_nothing() {
    let mut bench = Bench::default();
    assert_eq!(bench.send(END_OF_LIST), None);
    assert_eq!((bench.normal(), bench.errors()), (0, 0));
    assert_eq!(bench.ta, InputState::default());
}

#[test]
fn units_per_parameter() {
    // Object control bits, units of the global and units of a vertex.
    for (control, global, vertex, kind) in [
        (0, 1, 1, VertexKind::P0),
        (FLOATING, 1, 1, VertexKind::P1),
        (INTENSITY, 1, 1, VertexKind::P2),
        (TEXTURE, 1, 1, VertexKind::P3),
        (TEXTURE | FLOATING, 1, 2, VertexKind::P5),
        (TEXTURE | FLOATING | 1, 1, 2, VertexKind::P6),
        (TEXTURE | OFFSET | INTENSITY, 2, 1, VertexKind::P7),
        (VOLUME, 1, 1, VertexKind::P9),
        (VOLUME | INTENSITY, 2, 1, VertexKind::P10),
        (VOLUME | TEXTURE, 1, 2, VertexKind::P11),
        (VOLUME | TEXTURE | INTENSITY | 1, 2, 2, VertexKind::P14),
    ] {
        let mut bench = Bench::default();
        if global == 2 {
            assert_eq!(bench.send(POLYGON | control), None);
        }
        let done = bench.send(POLYGON | control);
        assert!(matches!(done, Some(Parameter::Polygon(..))), "{control:x}");
        for _ in 0..2 {
            if vertex == 2 {
                assert_eq!(bench.send(VERTEX), None, "{control:x}");
            }
            // The control bits of the vertex itself are ignored.
            let second = if vertex == 2 { 0 } else { VERTEX | 0x7F };
            let done = bench.send(second);
            assert!(
                matches!(done, Some(Parameter::Vertex(k, _)) if k == kind),
                "{control:x}: {done:?}"
            );
        }
        assert_eq!(bench.errors(), 0);
    }
}

#[test]
fn a_long_parameter_joins_both_units() {
    let mut bench = Bench::default();
    bench.send(POLYGON | TEXTURE | FLOATING);
    assert_eq!(bench.send(VERTEX | (1 << 28)), None);
    // The second unit is data: a control word pattern in it means nothing.
    let second = [0x6000_0000, 11, 12, 13, 14, 15, 16, 17];
    let Some(Parameter::Vertex(kind, words)) = bench.ta.feed(&second, &mut bench.irq) else {
        panic!("no vertex");
    };
    assert_eq!(words[..8], unit(VERTEX | (1 << 28)));
    assert_eq!(words[8..], second);
    let vertex = Vertex::parse(kind, &words).unwrap();
    assert!(vertex.end_of_strip);
    assert_eq!((vertex.xyz, vertex.uv[0]), ([1, 2, 3], [4, 5]));
    assert_eq!(bench.errors(), 0);
}

#[test]
fn sprites_and_modifier_volumes() {
    let mut bench = Bench::default();
    assert!(matches!(
        bench.send(SPRITE | list(2) | TEXTURE),
        Some(Parameter::Sprite(_))
    ));
    assert_eq!(bench.send(VERTEX), None);
    assert!(matches!(
        bench.send(9),
        Some(Parameter::Vertex(VertexKind::Sprite1, _))
    ));
    bench.send(END_OF_LIST);

    // The same parameter type is a volume in a volume list.
    assert!(matches!(
        bench.send(POLYGON | list(3) | VOLUME),
        Some(Parameter::ModifierVolume(_))
    ));
    assert_eq!(bench.send(VERTEX), None);
    assert!(matches!(
        bench.send(9),
        Some(Parameter::Vertex(VertexKind::ModifierVolume, _))
    ));
    assert_eq!(bench.errors(), 0);
}

#[test]
fn clip_and_object_list_set() {
    let tiles = TileRect {
        x_min: 4,
        y_min: 5,
        x_max: 6,
        y_max: 7,
    };
    let mut bench = Bench::default();
    assert_eq!(bench.send(USER_CLIP), Some(Parameter::UserTileClip(tiles)));
    assert_eq!((bench.ta.list, bench.ta.user_clip), (None, tiles));
    assert_eq!(
        bench.send(OBJECT_LIST_SET | list(4)),
        Some(Parameter::ObjectListSet { pointer: 0, tiles })
    );
    assert_eq!(bench.ta.list, Some(ListType::PunchThrough));
}

#[test]
fn illegal_parameters_raise_the_error() {
    let illegal = 1 << error::TA_ILLEGAL_PARAMETER;
    // Reserved parameter types, reserved list types, a vertex too early, and
    // floating colour with two volumes.
    for pcw in [
        0x6000_0000,
        0xC000_0000,
        POLYGON | list(5),
        SPRITE | list(7),
        VERTEX,
        POLYGON | VOLUME | FLOATING,
    ] {
        let mut bench = Bench::default();
        assert_eq!(bench.send(pcw), None, "{pcw:x}");
        assert_eq!(bench.errors(), illegal, "{pcw:x}");
        assert_eq!(bench.ta.global, Global::None);
        // The next parameter is read normally.
        assert_eq!(
            bench.send(POLYGON),
            Some(Parameter::Polygon(PolygonKind::Type0, {
                let mut words = [0; 16];
                words[..8].copy_from_slice(&unit(POLYGON));
                words
            }))
        );
    }
    let mut bench = Bench::default();
    bench.send(POLYGON | list(1));
    assert_eq!(bench.send(SPRITE), None);
    assert_eq!(bench.errors(), illegal);
}

#[test]
fn start_drops_half_a_parameter() {
    let mut bench = Bench::default();
    bench.send(USER_CLIP);
    bench.send(POLYGON);
    bench.send(END_OF_LIST);
    bench.send(SPRITE | list(2));
    bench.send(VERTEX);
    let clip = bench.ta.user_clip;
    bench.ta.start();
    let expected = InputState {
        user_clip: clip,
        ..InputState::default()
    };
    assert_eq!(bench.ta, expected);
    // No interrupt for the list that was cut off.
    assert_eq!(bench.normal(), 1 << 7);
}
