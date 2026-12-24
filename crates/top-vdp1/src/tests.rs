// SPDX-License-Identifier: MPL-2.0
//! Values pinned against the VDP1 User's Manual (ST-013-R3-061694). Page
//! numbers are the printed ones.

use super::*;

/// A table from its sixteen words.
fn table(words: [u16; 16]) -> Command {
    let mut bytes = [0; COMMAND_BYTES];
    for (pair, word) in bytes.chunks_exact_mut(2).zip(words) {
        pair.copy_from_slice(&word.to_be_bytes());
    }
    Command::parse(&bytes)
}

fn control(ctrl: u16) -> Command {
    let mut words = [0; 16];
    words[0] = ctrl;
    table(words)
}

#[test]
fn the_control_word_gives_end_jump_zoom_flip_and_kind() {
    assert!(control(0x8000).end());
    assert!(control(0x4000).skip());
    assert!(!control(0x3FFF).skip());
    assert_eq!(control(0x0000).jump(), Jump::Next);
    assert_eq!(control(0x1000).jump(), Jump::Assign);
    assert_eq!(control(0x2000).jump(), Jump::Call);
    assert_eq!(control(0x3000).jump(), Jump::Return);
    assert_eq!(control(0x0A00).zoom_point(), 0xA);
    assert_eq!(control(0x0010).flip(), (true, false));
    assert_eq!(control(0x0020).flip(), (false, true));
    let kinds = [
        (0, Kind::NormalSprite),
        (1, Kind::ScaledSprite),
        (2, Kind::DistortedSprite),
        (4, Kind::Polygon),
        (5, Kind::Polyline),
        (6, Kind::Line),
        (8, Kind::UserClipping),
        (9, Kind::SystemClipping),
        (10, Kind::LocalCoordinates),
        (15, Kind::Undefined(15)),
    ];
    for (code, kind) in kinds {
        assert_eq!(control(code).kind(), kind);
    }
}

#[test]
fn addresses_sizes_and_vertices_come_from_their_words() {
    let command = table([
        0, 0x0004, 0x002C, 0x1234, 0x2000, 0x0820, 0xFFFF, 0x0010, 0x013F, 0x00DF, 0, 0, 0, 0x8000,
        0xFFFF, 0,
    ]);
    assert_eq!(command.link_address(), 0x20);
    assert_eq!(command.colour_mode(), ColourMode::Rgb);
    assert_eq!(command.colour_calculation(), ColourCalculation::Gouraud);
    assert_eq!(command.colr, 0x1234);
    assert_eq!(command.character_address(), 0x1_0000);
    assert_eq!(command.character_size(), (64, 32));
    assert_eq!(command.vertices, [-1, 16, 319, 223, 0, 0, 0, -32768]);
    assert_eq!(command.gouraud_address(), 0x7_FFF8);
}

#[test]
fn modr_packs_the_write_only_mode_bits() {
    let mut chip = Vdp1::new(Config);
    chip.write(reg::TVMR, 0x9);
    chip.write(reg::FBCR, 0x1C);
    chip.write(reg::PTMR, 0x2);
    // VER = 1, PTM1, EOS, DIE, DIL, VBE and TVM = 1; FCM = 0.
    assert_eq!(chip.read(reg::MODR), Some(0x11E9));
    chip.write(reg::FBCR, 0x02);
    assert_eq!(chip.read(reg::MODR), Some(0x1119));
}

#[test]
fn only_the_status_registers_can_be_read() {
    let chip = Vdp1::new(Config);
    for offset in (reg::TVMR..=reg::ENDR).step_by(2) {
        assert_eq!(chip.read(offset), None);
    }
    for offset in [reg::EDSR, reg::LOPR, reg::COPR] {
        assert_eq!(chip.read(offset), Some(0));
    }
}

#[test]
fn manual_change_and_erase_follow_page_38() {
    let mut chip = Vdp1::new(Config);
    chip.write(reg::FBCR, 0);
    assert!(!chip.state().erase_pending && !chip.state().change_pending);
    chip.write(reg::FBCR, 2);
    assert!(chip.state().erase_pending && !chip.state().change_pending);
    let mut chip = Vdp1::new(Config);
    chip.write(reg::FBCR, 3);
    assert!(!chip.state().erase_pending && chip.state().change_pending);
}

#[test]
fn drawing_starts_on_plot_trigger_one_and_ends_on_any_endr_write() {
    let mut chip = Vdp1::new(Config);
    assert_eq!(chip.write(reg::PTMR, 1), Effect::StartDrawing);
    assert_eq!(chip.write(reg::PTMR, 2), Effect::None);
    assert_eq!(chip.write(reg::ENDR, 0), Effect::EndDrawing);
}

#[test]
fn the_erase_rectangle_counts_8_or_16_pixels() {
    let mut chip = Vdp1::new(Config);
    // X1 = 1, Y1 = 2; X3 = 40, Y3 = 223.
    chip.write(reg::EWLR, 1 << 9 | 2);
    chip.write(reg::EWRR, 40 << 9 | 0xDF);
    assert_eq!(chip.state().erase_rectangle(), Some((8, 2, 319, 223)));
    chip.write(reg::TVMR, 1);
    assert_eq!(chip.state().erase_rectangle(), Some((16, 2, 639, 223)));
    chip.write(reg::EWRR, 223);
    assert_eq!(chip.state().erase_rectangle(), None);
}

#[test]
fn frame_shapes_fill_one_frame_buffer() {
    for code in 0..5 {
        let (width, height, bytes) = FrameShape::from_tvmr(code).geometry();
        assert_eq!((width * height * bytes) as usize, FRAME_BUFFER_BYTES);
    }
}

#[test]
fn memories_wrap_and_the_two_buffers_are_separate() {
    let mut chip = Vdp1::new(Config);
    assert!(chip.write_vram(0x8_0020, &[0x80, 0x09]));
    let command = chip.command(0x20);
    assert!(command.end());
    assert_eq!(command.kind(), Kind::SystemClipping);
    assert!(!chip.write_vram(0x7_FFFF, &[1, 2]));
    assert!(chip.write_draw_buffer(0x4_0000, &[0xAB]));
    assert_eq!(chip.draw_buffer()[0], 0xAB);
    assert_eq!(chip.display_buffer()[0], 0);
}

#[test]
fn state_survives_a_save_and_rejects_a_table_address_outside_vram() {
    let mut chip = Vdp1::new(Config);
    chip.write(reg::EWDR, 0x8000);
    let mut saved = Vdp1State::power_on();
    chip.save_scalars(&mut saved);
    assert!(Vdp1::validate(&saved, chip.config()).is_ok());
    let mut other = Vdp1::new(Config);
    other.load_scalars(&saved);
    assert_eq!(other.state(), chip.state());
    saved.next_command = 0x8_0000;
    assert!(Vdp1::validate(&saved, chip.config()).is_err());
}
