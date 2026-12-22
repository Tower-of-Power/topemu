// SPDX-License-Identifier: MPL-2.0
use std::vec::Vec;

use top_state::{Pod, Put};

use crate::{
    AuroraState, ColorSource, DebugPlane, DisplayControl, HuC6273, RetiredCommand, Straps,
    SwapTrigger, TextureBanks, Vertex,
    command::{Packet, Parser, Primitive},
    geometry::{Projected, UNIT, clip_line, coincident_line, front_facing},
    light,
    regs::{
        AEMP, AFL, CMDONE, CSE, FSY, HBL, HSY, OVF, PESYNC, RBDONE, RHIT, SPDONE, TESYNC, VBL, VSY,
    },
    transform::Transform,
};

fn chip() -> HuC6273 {
    HuC6273::new(Straps::default())
}

fn send(chip: &mut HuC6273, op: u8, option: u8, words: &[u16]) {
    let length = u16::try_from(words.len() + 1).unwrap();
    let header = (u16::from(op) << 12) | (u16::from(option) << 8) | length;
    for word in [header]
        .into_iter()
        .chain(words.iter().copied())
        .chain([0xbeef])
    {
        chip.write16(0, word);
        chip.advance(1);
    }
}

fn packed(chip: &mut HuC6273, bank: u16, addr: u16, words: &[u16]) {
    chip.write16(6, bank);
    for (index, &word) in words.iter().enumerate() {
        chip.write16(
            0x10000 + u32::from(addr) + 2 * u32::try_from(index).unwrap(),
            word,
        );
    }
}

// Quirks 1 and 30.
#[test]
fn reset_map_fifo_word_order_and_read_only_registers() {
    let mut chip = chip();
    for (offset, value) in [
        (0, 32),
        (2, 32),
        (4, 0x0205),
        (0x0c, 0),
        (0x10, AEMP),
        (0x14, 0x94a9),
        (0x16, 0x8193),
        (0x20, 0),
        (0x22, 255),
        (0x24, 0),
        (0x26, 255),
        (0x2c, 0x1200),
        (0x2e, 0x0100),
        (0x30, 0),
        (0x3c, 0),
        (0x42, 0),
    ] {
        assert_eq!(chip.read16(offset), value, "{offset:#x}");
    }
    chip.write32(0, 0xbeef_a201);
    assert_eq!(chip.read16(2), 30);
    chip.advance(2);
    assert_eq!(chip.read16(0x10) & (CSE | TESYNC), TESYNC);
    for offset in [0x32, 0x40, 0x60] {
        chip.write16(offset, 0xffff);
        assert_eq!(chip.read16(offset), 0);
    }
    chip.write16(1, 0xa201);
    chip.write32(0x10000, 0x1234_5678);
    assert_eq!(chip.read16(0), 32);
    assert_eq!(chip.read16(0x10000), 0);
    chip.write16(0x2e, 2);
    chip.advance(9);
    chip.write16(0x14, 1);
    assert_eq!(chip.read16(0x14), 0x94a9);
    chip.advance(1);
    chip.write16(0x14, 1);
    assert_eq!(chip.read16(0x14), 1);
}

// Quirks 2 and 22.
#[test]
fn sprite_diagnostics_and_control_fields() {
    let mut chip = chip();
    assert_eq!(chip.read16(0x2a) & 0x31, 0x31);
    let table = 0x6dc * 32;
    packed(&mut chip, 31, table, &[0x2000, 0, 1, 1, 0, 0]);
    chip.write16(0x18, 0x00fe);
    chip.write16(0x1a, 0xdc01);
    assert_eq!(chip.read16(0x2a) & 0xf00, 0x100);
    assert_ne!(chip.read16(0x28) & 0x20, 0);
    chip.advance(2);
    assert_eq!(chip.read16(0x2a) & 0xf00, 0x300);
    chip.advance(3);
    assert_ne!(chip.read16(0x2a) & 0x800, 0);
    chip.advance(30);
    assert_eq!(chip.read16(0x28) & 0x20, 0);
    assert_ne!(chip.read16(0x10) & SPDONE, 0);
    chip.write16(0x0e, SPDONE);
    chip.write16(0x18, 0);
    chip.write16(0x1a, 0);
    chip.advance(2048);
    assert_ne!(chip.read16(0x28) & 0x20, 0);
    assert_eq!(chip.read16(0x10) & SPDONE, 0);
    chip.advance(4);
    assert_eq!(chip.read16(0x28) & 0x20, 0);
    assert_ne!(chip.read16(0x10) & SPDONE, 0);
}

// Quirk 3.
#[test]
fn irq_mask_clear_and_same_cycle_priority() {
    let mut chip = chip();
    chip.write16(0x0e, AEMP);
    chip.write16(0x12, 0x1234);
    chip.write16(0x0e, RBDONE);
    assert_eq!(chip.read16(0x10), RBDONE);
    assert!(!chip.irq_line());
    chip.write16(0x0c, RBDONE | 1);
    assert!(chip.irq_line());
    assert_eq!(chip.read16(0x0c), RBDONE);
    chip.advance(1);
    chip.write16(0x0e, RBDONE);
    assert!(!chip.irq_line());
    chip.write16(0x10, TESYNC | 1);
    chip.write16(0x0e, TESYNC);
    chip.write16(0x12, 0x5678);
    assert_eq!(chip.read16(0x10), TESYNC);
    assert_eq!(chip.read16(0x12), 0x5678);
    chip.advance(1);
    chip.write16(0x12, 0x1111);
    chip.write16(0x10, 0);
    assert_eq!(chip.read16(0x10), 0);
}

// Quirk 4 and TE hold.
#[test]
fn thresholds_overflow_held_te_and_software_restart() {
    let mut chip = chip();
    chip.write16(0x0e, AEMP);
    chip.write16(4, 0xfc05 | 0x0200);
    assert_eq!(chip.read16(4), 0x0205);
    chip.write16(0x30, 1);
    for _ in 0..27 {
        chip.write16(0, 0);
    }
    assert_eq!(chip.read16(0), 5);
    assert_ne!(chip.read16(0x10) & AFL, 0);
    for _ in 0..6 {
        chip.write16(2, 0);
    }
    assert_eq!(chip.read16(0), 0);
    assert_ne!(chip.read16(0x10) & OVF, 0);
    chip.write16(0x30, 0);
    chip.advance(12);
    assert_eq!(chip.read16(0), 0);
    assert_ne!(chip.read16(0x28) & 0x10, 0);
    chip.write16(0x0c, OVF | CSE);
    chip.write16(0x2c, 0x1007);
    chip.write16(0x2e, 1);
    assert_eq!(chip.read16(0), 32);
    assert_eq!(chip.read16(0x2c), 0x1007);
    assert_eq!(chip.read16(0x0c), OVF | CSE);
    assert_ne!(chip.read16(0x10) & AEMP, 0);
    chip.advance(5);
    chip.write16(0, 0xa201);
    assert_eq!(chip.read16(0), 32);
    chip.advance(1);
    chip.write16(0, 0xa201);
    chip.write16(0, 0);
    chip.advance(2);
    assert_ne!(chip.read16(0x10) & CSE, 0);
}

// Quirk 5.
#[test]
fn shared_texture_apertures_and_straps() {
    let mut chip = chip();
    chip.write16(0x20000, 0xffff);
    chip.write16(0x20002, 0x15a);
    assert_eq!(chip.read16(0x20000), 0x1ff);
    assert_eq!(chip.read16(0x10000), 0x5aff);
    chip.write16(0x10000, 0xa54c);
    assert_eq!(chip.read16(0x20000), 0x004c);
    assert_eq!(chip.read16(0x20002), 0x00a5);
    chip.write16(6, 16);
    assert_eq!(chip.read16(0x10000), 0xa54c);

    let mut wide = HuC6273::new(Straps {
        wide_texels: true,
        banks: TextureBanks::ThirtyTwo,
        revision: 3,
    });
    wide.write16(0x20000, 0xffff);
    assert_eq!(wide.read16(0x2e), 0x0603);
    assert_eq!(wide.read16(0x20000), 0x0fff);
}

// Quirk 6.
#[test]
fn optional_terminators_and_packets_larger_than_fifo() {
    let mut chip = chip();
    send(&mut chip, 10, 1, &[0; 252]);
    assert_eq!(chip.read16(0x10) & CSE, 0);
    chip.write16(0x28, 1);
    for word in [0x8640, 0x0301, 0xc002, 255, 0xbeef, 0xa201] {
        chip.write16(0, word);
        chip.advance(1);
    }
    assert_eq!(chip.read16(0x12), 0x0301);
    assert_eq!(chip.read16(0x10) & (RBDONE | TESYNC | CSE), RBDONE | TESYNC);
}

#[test]
fn zero_length_strip_reuses_vertices_until_restart() {
    let mut parser = Parser::default();
    assert!(!parser.push(0x1200, false));
    for word in 1..=13 {
        assert!(!parser.push(word, false));
    }
    let packet = parser.ready().unwrap();
    let layout = Primitive::decode(packet).unwrap();
    assert_eq!(layout.vertex(packet.body, 0, 2, 0).position, [8, 9, 10]);
    parser.complete();
    assert!(parser.valid());
    for word in 14..=20 {
        assert!(!parser.push(word, false));
    }
    let packet = parser.ready().unwrap();
    let layout = Primitive::decode(packet).unwrap();
    assert_eq!(layout.vertex(packet.body, 0, 0, 0).position, [4, 5, 6]);
    assert_eq!(layout.vertex(packet.body, 0, 1, 0).position, [8, 9, 10]);
    assert!(packet.strip_odd);
    assert_eq!(layout.new_vertices(0, packet.shared_prefix), 1);
}

// Quirk 7.
#[test]
fn facet_layout_and_last_vertex_color_with_uv_and_strips() {
    let data = [
        1, 2, 3, 4, 5, 6, 0xabc, 7, 8, 9, 10, 11, 12, 0x567, 13, 14, 15, 16, 17, 18,
    ];
    let packet = Packet {
        op: 1,
        option: 2,
        body: &data,
        shared_prefix: false,
        strip_odd: false,
    };
    let primitive = Primitive::decode(packet).unwrap();
    assert_eq!(primitive.count, 2);
    let last = primitive.vertex(&data, 0, 2, 0);
    assert_eq!(last.color, 0xabc);
    assert_eq!(last.position, [7, 8, 9]);
    assert_eq!(last.normal, Some([10, 11, 12]));
    let shared = primitive.vertex(&data, 1, 1, 0);
    assert_eq!(shared.position, [7, 8, 9]);
    assert!(primitive.reverse_winding(1, false));
    let mut te = Transform::default();
    te.write(6, &[0x101]);
    te.write(12, &[253, 5]);
    te.write(13, &[0x0abc]);
    set_object(&mut te);
    let texture = Packet {
        op: 2,
        option: 4,
        body: &[0x0105, 255, 0, 0, 0, 4, 10, 0, 0, 0, 3, 2, 0, 0, 0],
        shared_prefix: false,
        strip_odd: false,
    };
    let primitive = Primitive::decode(texture).unwrap();
    let projected: [Projected; 3] = te.project(primitive, texture.body, 0).unwrap();
    let vertices = projected.map(Vertex::from);
    assert_eq!((vertices[0].u, vertices[0].v, vertices[0].i), (2, 4, 42));
    assert_eq!(te.source(primitive).color, ColorSource::Texture);
    te.write(6, &[0x100]);
    assert_eq!(te.source(primitive).color, ColorSource::IndexedTexture);
}

// Quirks 8 and 10.
#[test]
fn image_and_pe_readbacks_order_around_completion() {
    let mut chip = chip();
    send(&mut chip, 9, 3, &[0x0280]);
    assert_ne!(chip.read16(0x10) & PESYNC, 0);
    send(&mut chip, 13, 3, &[]);
    assert_eq!(chip.read16(0x12), 0x0200);
    send(&mut chip, 14, 2, &[0xfabc]);
    send(&mut chip, 15, 2, &[]);
    assert_eq!(chip.read16(0x12), 0x0abc);
    chip.advance(1);
    chip.write16(0x0e, RBDONE);
    send(&mut chip, 10, 0, &[1, 1, 1, 1, 0x3a5, 0x2345]);
    send(&mut chip, 7, 0, &[1, 1]);
    assert_eq!(chip.read16(0x10) & RBDONE, 0);
    chip.advance(4);
    assert_ne!(chip.read16(0x10) & RBDONE, 0);
    assert_eq!(chip.read16(0x12), 0x03a5);
    send(&mut chip, 6, 1, &[0, 0, 1, 1, 0x123]);
    assert_ne!(chip.read16(0x10) & CSE, 0);
}

// Quirks 9 and 11.
#[test]
fn te_address_map_matrices_signed_truncation_and_results() {
    let mut chip = chip();
    send(
        &mut chip,
        8,
        0,
        &[0x2000, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    );
    send(&mut chip, 12, 0, &[30]);
    assert_eq!(chip.read16(0x12), 7);
    send(&mut chip, 8, 15, &[255, 0xffff]);
    send(&mut chip, 12, 0, &[255]);
    assert_eq!(chip.read16(0x12), 0);
    send(
        &mut chip,
        8,
        10,
        &[
            0x7fff, 0, 0, 0, 0, 0x7fff, 0, 0, 0, 0, 0x7fff, 0, 0, 0, 0, 0,
        ],
    );
    send(&mut chip, 10, 3, &[128, 0xff80, 2]);
    send(&mut chip, 10, 11, &[]);
    send(&mut chip, 10, 2, &[]);
    assert_eq!(chip.read16(0x60), 127);
    assert_eq!(chip.read16(0x62), 0xff80);
    assert_eq!(chip.read16(0x64), 1);
    assert_ne!(chip.read16(0x10) & TESYNC, 0);
    send(
        &mut chip,
        8,
        0,
        &[128, 0, 0, 0, 0, 128, 0, 0, 0, 0, 128, 0, 0, 0, 0, 128],
    );
    send(
        &mut chip,
        8,
        11,
        &[0x8000, 0x8000, 0x8000, 0x7fff, 0x7fff, 0x7fff],
    );
    send(&mut chip, 10, 1, &[0x2000, 0xe000, 0, 0xe000, 0x2000, 0]);
    send(&mut chip, 10, 12, &[]);
    assert_eq!(
        [0x60, 0x62, 0x64, 0x66, 0x68, 0x6a].map(|a| chip.read16(a)),
        [32, 32, 0, 0xffe0, 0xffe0, 0]
    );
}

fn set_object(te: &mut Transform) {
    te.write(0, &[128, 0, 0, 0, 0, 128, 0, 0, 0, 0, 128, 0, 0, 0, 0, 128]);
    te.write(8, &[128, 128, 0xff80, 128]);
    te.write(7, &[0, 0, 255, 239]);
}

// Quirk 12. The subpixel and intersection precision exercise the U-1757 model.
#[test]
fn projection_clipping_winding_and_coincident_depth() {
    let mut te = Transform::default();
    set_object(&mut te);
    let packet = Packet {
        op: 2,
        option: 8,
        body: &[0, 0, 0xc000, 0x2000, 0, 0xc000, 0, 0x2000, 0xc000],
        shared_prefix: false,
        strip_odd: false,
    };
    let layout = Primitive::decode(packet).unwrap();
    let [a, b, c] = te.project(layout, packet.body, 0).unwrap();
    let pixel = Vertex::from(a);
    assert_eq!((pixel.x, pixel.y, pixel.z), (128 * 256, 128 * 256, 32767));
    assert!(front_facing([a, b, c], false));
    assert!(!front_facing([a, b, c], true));
    let same = Projected {
        z: 0,
        intensity: 30 * UNIT,
        ..a
    };
    let line = coincident_line([a, same, b]).unwrap();
    assert_eq!(line[0].z, line[1].z);
    assert_eq!(line[0].intensity, line[1].intensity);
    let clipped = clip_line([Projected { x: -UNIT, ..a }, b], [0, 0, 255, 239]).unwrap();
    assert_eq!(clipped[0].x, 0);
    te.write(15, &[54, 0xff80]);
    assert!(te.project::<3>(layout, packet.body, 0).is_none());
}

// Quirk 13. Integer approximation recorded under U-1757.
#[test]
fn ambient_diffuse_specular_and_normal_flip() {
    let normal = [0, 0, 0x7fff];
    let light = [normal, [0; 3]];
    let intensity = |normal, coefficients, material, flip, specular| {
        let level = light::level(normal, light, coefficients, flip, specular);
        light::intensity(level, material)
    };
    assert_eq!(
        intensity(normal, [0x4000, 0, 0, 0, 0], 32, false, false),
        16
    );
    let coeff = [0x1000, 0x4000, 0, 0x2000, 0];
    let diffuse = intensity(normal, coeff, 63, false, false);
    assert!(diffuse > 32);
    assert!(intensity(normal, coeff, 63, false, true) > diffuse);
    let reversed = [0, 0, -0x7fff];
    assert!(intensity(reversed, coeff, 63, false, false) < diffuse);
    assert_eq!(intensity(reversed, coeff, 63, true, false), diffuse);
    // The lit texel multiplier keeps its floor and ceiling.
    assert_eq!(light::texture_response(0), 34 * light::UNIT / 100);
    assert_eq!(
        light::texture_response(4 * light::UNIT),
        116 * light::UNIT / 100
    );
    let half = light::texture_response(light::UNIT / 2);
    assert_eq!(half, 34 * light::UNIT / 100 + light::UNIT / 2 * 86 / 100);
}

// Quirk 18 and host side of quirk 17.
#[test]
fn sync_latches_raster_edges_and_delayed_video_window() {
    let mut chip = chip();
    chip.write16(0x28, 0x8000);
    assert!(chip.video_selected());
    chip.write16(0x14, (9 << 7) | 2);
    chip.write16(0x16, (3 << 7) | 1);
    chip.write16(0x3c, 1);
    chip.write16(0x2c, 0);
    send(&mut chip, 9, 3, &[0x0600]);
    send(&mut chip, 10, 0, &[0, 0, 0, 0, 0x123, 0]);
    chip.advance(4);
    send(&mut chip, 9, 5, &[0x0d]);
    chip.set_sync(true, true);
    assert_eq!(chip.read16(0x10) & (VSY | HSY | RHIT), VSY | HSY);
    assert_ne!(chip.read16(0x28) & 0x200, 0);
    chip.set_sync(false, false);
    chip.set_sync(true, false);
    chip.advance(2);
    assert_eq!(chip.read16(0x10) & RHIT, 0);
    chip.advance(1);
    assert_ne!(chip.read16(0x10) & RHIT, 0);
    assert_eq!(chip.scan_out(7), 0);
    assert_eq!(chip.scan_out(8), 0x123);
    chip.scan_out(9);
    assert_ne!(chip.read16(0x10) & HBL, 0);
    chip.set_sync(false, false);
    chip.set_sync(true, false);
    chip.set_sync(false, false);
    chip.set_sync(true, false);
    assert_ne!(chip.read16(0x10) & VBL, 0);
    assert_ne!(chip.read16(0x28) & 0x400, 0);
}

// Quirks 19–21 and PE sync timing.
#[test]
fn swap_fence_clear_order_and_auto_stop() {
    let mut chip = chip();
    chip.write16(0x14, (4 << 7) | 1);
    chip.write16(0x16, (2 << 7) | 1);
    chip.write16(0x2c, 0x0301);
    send(&mut chip, 9, 5, &[5]);
    send(&mut chip, 9, 6, &[0x246]);
    send(&mut chip, 9, 5, &[4]);
    send(&mut chip, 9, 3, &[0x0280]);
    assert_eq!(chip.read16(0x10) & PESYNC, 0);
    assert_ne!(chip.read16(0x28) & 0x40, 0);
    chip.set_sync(true, true);
    chip.scan_out(1);
    chip.scan_out(4);
    assert_eq!(chip.read16(0x28) & 0x840, 0x840);
    chip.advance(1);
    assert_eq!(chip.read16(0x10) & PESYNC, 0);
    chip.advance(134_010);
    assert_ne!(chip.read16(0x10) & PESYNC, 0);
    send(&mut chip, 7, 0, &[0, 0]);
    chip.advance(4);
    assert_eq!(chip.read16(0x12), 0x246);
    for _ in 0..2 {
        chip.set_sync(false, false);
        chip.set_sync(true, false);
    }
    assert_ne!(chip.read16(0x10) & FSY, 0);
    assert!(chip.front.timing.frame_stopped);
    chip.write16(0, 0);
    chip.advance(3);
    assert_eq!(chip.read16(0), 31);
    chip.write16(0x2e, 1);
    chip.advance(6);
    assert_eq!(chip.read16(0), 32);
    assert!(!chip.front.timing.frame_stopped);
}

// Quirks 24 and 30.
#[test]
fn macro_crosses_banks_and_pending_uses_staged_registers() {
    let mut chip = chip();
    packed(&mut chip, 0, 0xfffe, &[0x8602]);
    packed(&mut chip, 1, 0, &[1, 0xbeef]);
    packed(&mut chip, 2, 0, &[0xc002, 255, 0xbeef]);
    chip.write16(0, 0);
    chip.write16(6, 0);
    chip.write16(8, 0xffff);
    chip.write16(0x0a, 7);
    assert_eq!(chip.read16(0), 0);
    chip.write16(0, 0xffff);
    chip.advance(1);
    chip.write16(6, 3);
    chip.write16(8, 1);
    chip.write16(0x0a, 6);
    chip.write16(6, 2);
    assert_eq!(chip.read16(0x28) & 0x1100, 0x1100);
    chip.advance(2);
    assert_eq!(chip.read16(0x28) & 0x1100, 0x1000);
    assert_ne!(chip.read16(0x10) & CMDONE, 0);
    chip.advance(5);
    assert_eq!(chip.read16(0x28) & 0x1100, 0);
    assert_eq!(chip.read16(0x10) & (CSE | RBDONE), RBDONE);
    assert_eq!(chip.read16(0x12), 1);
}

// Quirk 25. Vertex costs are single-source estimates.
#[test]
fn transform_pixel_and_sync_stages_have_distinct_busy_intervals() {
    let mut chip = chip();
    set_object(&mut chip.front.te);
    send(&mut chip, 8, 6, &[0x100]);
    send(&mut chip, 4, 8, &[0, 0, 0, 0x2000, 0, 0]);
    assert_eq!(chip.read16(0x28) & 0x98, 0x10);
    chip.advance(429);
    assert_eq!(chip.read16(0x28) & 0x98, 0x10);
    chip.advance(1);
    assert_eq!(chip.read16(0x28) & 0x98, 0x88);
    chip.write16(0, 0x9302);
    chip.write16(0, 0x0280);
    chip.write16(0, 0xbeef);
    chip.advance(3);
    assert_eq!(chip.read16(0x10) & PESYNC, 0);
    chip.advance(1024);
    assert_ne!(chip.read16(0x10) & PESYNC, 0);
    assert_eq!(chip.read16(0x28) & 0x98, 0);
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn state_round_trip_during_a_macro_and_partial_packet() {
    let mut a = chip();
    packed(&mut a, 0, 0, &[0x8602, 0x0201, 0xbeef, 0xc002, 255, 0xbeef]);
    a.write16(0x0a, 12);
    a.advance(2);
    let mut bytes = Bytes::default();
    a.state().put_file(&mut bytes);
    let mut restored = AuroraState::default();
    let mut input = bytes.0.as_slice();
    restored.get_file(&mut input).unwrap();
    assert!(input.is_empty());
    let mut b = chip();
    packed(&mut b, 0, 0, &[0x8602, 0x0201, 0xbeef, 0xc002, 255, 0xbeef]);
    b.load_state(&restored).unwrap();
    a.advance(32);
    b.advance(32);
    let snapshot = |chip: &HuC6273| {
        let mut bytes = Bytes::default();
        chip.state().put_file(&mut bytes);
        bytes.0
    };
    assert_eq!(a.read16(0x12), 0x0201);
    assert_eq!(snapshot(&a), snapshot(&b));
}

#[test]
fn debugger_peeks_fifo_and_reports_retired_commands() {
    let mut chip = chip();
    chip.write32(0, 0xbeef_a201);
    let queued = chip.debug_view();
    assert_eq!(queued.fifo_len, 2);
    assert_eq!(&queued.fifo[..2], &[0xa201, 0xbeef]);
    let mut retired = Vec::new();
    chip.advance_observed(2, |packet| retired.push(packet));
    assert_eq!(chip.debug_view().fifo_len, 0);
    assert_eq!(
        retired,
        [RetiredCommand {
            opcode: 10,
            option: 2,
            words: 0,
            prefix: [0; 4]
        }]
    );
}

#[test]
fn debugger_reads_display_without_hidden_clear() {
    let mut chip = chip();
    chip.pixel.control_write(5, &[1]);
    assert!(chip.pixel.swap(DisplayControl(0x80), SwapTrigger::Hblank));
    let [_, buffer, _, depth] = chip.memory_mut();
    let _ = buffer.set16w(0, 0x7321);
    let _ = depth.set16w(0, 0x89ab);
    let plane = DebugPlane::Display(0);
    assert_eq!(chip.debug_sample(plane, 0, 0).unwrap().0, 0x7321);
    assert_eq!(
        chip.debug_sample(DebugPlane::Depth, 0, 0),
        Some((0x89ab, 0x89ab))
    );
    assert_eq!(chip.debug_sample(plane, 256, 0), None);
    assert_eq!(chip.debug_sample(plane, 0, 0).unwrap().0, 0x7321);
    let _ = chip.pixel.scan_out(0, 0);
    assert_ne!(chip.debug_sample(plane, 0, 0).unwrap().0, 0x7321);
}
