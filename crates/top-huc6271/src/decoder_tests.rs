// SPDX-License-Identifier: MPL-2.0
use std::vec::Vec;

use top_bus::Size;
use top_state::{Pod, Put, Stateful, file};

use crate::{
    AC_CHROMA, AC_END_OF_BLOCK, AC_LUMA, BLOCK_JPEG, BLOCK_JPEG_TABLES, CONTROL_ENABLE,
    CONTROL_ENDLESS_SCROLL, DC_CHROMA, DC_LUMA, DC_NULL_RUN, HEADER_SCAN_LIMIT, HuffmanTable,
    Phase, Pixel, Rainbow, RainbowState, SCHEMA, STRIP_HEIGHT, STRIP_WIDTH,
};

const CLEAR: [Pixel; STRIP_WIDTH] = [Pixel::Transparent; STRIP_WIDTH];

fn enabled() -> Rainbow {
    let mut chip = Rainbow::new();
    chip.write_port(0x204, u32::from(CONTROL_ENABLE), Size::Word);
    assert!(chip.begin_transfer());
    assert!(chip.begin_strip());
    chip
}

fn send(chip: &mut Rainbow, bytes: &[u8]) {
    for &byte in bytes {
        assert!(chip.wants_byte(), "{:?}", chip.decoder_view());
        assert!(chip.push_byte(byte));
    }
}

fn promote(chip: &mut Rainbow) {
    for _ in 0..STRIP_HEIGHT {
        chip.advance_raster();
    }
}

fn packet(kind: u8, data: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::from([0xff, kind]);
    bytes.extend(u16::try_from(data.len()).unwrap().to_be_bytes());
    bytes.extend(data);
    bytes
}

#[derive(Default)]
struct Encoder {
    bytes: Vec<u8>,
    pending: u8,
    bits: u8,
}

impl Encoder {
    fn bits(&mut self, value: u16, count: u8) {
        for bit in (0..count).rev() {
            self.pending = (self.pending << 1) | u8::from(value & (1 << bit) != 0);
            self.bits += 1;
            if self.bits == 8 {
                self.byte(self.pending);
                self.bits = 0;
                self.pending = 0;
            }
        }
    }

    fn byte(&mut self, byte: u8) {
        self.bytes.push(byte);
        if byte == 0xff {
            self.bytes.push(0);
        }
    }

    fn symbol(&mut self, table: &HuffmanTable, symbol: u8) {
        let mut codes = 0..;
        let mut available = table.symbols.iter();
        for (length, count) in (1_u8..).zip(table.counts) {
            for _ in 0..count {
                let code = codes.next().unwrap();
                if available.next() == Some(&symbol) {
                    self.bits(code, length);
                    return;
                }
            }
            codes = (codes.start * 2)..;
        }
        panic!("symbol {symbol:#x} absent");
    }

    fn signed(&mut self, value: i16, bits: u8) {
        let mask = (1_u16 << bits) - 1;
        let biased = if value < 0 { value - 1 } else { value };
        self.bits(u16::from_ne_bytes(biased.to_ne_bytes()) & mask, bits);
    }

    fn block(&mut self, luma: bool, diff: i16, first_ac: Option<i16>) {
        let dc = if luma { &DC_LUMA } else { &DC_CHROMA };
        let ac = if luma { &AC_LUMA } else { &AC_CHROMA };
        let bits = u8::try_from(u16::BITS - diff.unsigned_abs().leading_zeros()).unwrap();
        self.symbol(dc, bits);
        self.signed(diff, bits);
        if let Some(value) = first_ac {
            self.symbol(ac, 1);
            self.signed(value, 1);
        }
        self.bits(u16::from(AC_END_OF_BLOCK), 5);
    }

    fn null_run(&mut self, run: u8) {
        self.symbol(&DC_LUMA, DC_NULL_RUN);
        let symbol = ((run - 1) << 4) | 1;
        self.symbol(&AC_LUMA, symbol);
        self.bits(1, 1);
    }

    fn finish(mut self, quant: Option<[[u8; 64]; 2]>) -> Vec<u8> {
        if self.bits != 0 {
            self.bits(0, 8 - self.bits);
        }
        self.bytes.extend([0, 0]);
        if let Some(quant) = quant {
            let mut payload = quant.concat();
            payload.extend(self.bytes);
            packet(BLOCK_JPEG_TABLES, &payload)
        } else {
            packet(BLOCK_JPEG, &self.bytes)
        }
    }
}

fn yuv(y: u8, u: u8, v: u8) -> Pixel {
    Pixel::Yuv { y, u, v }
}

#[test]
fn ports_use_bus_lanes_and_keep_reads_side_effect_free() {
    let mut chip = Rainbow::new();
    chip.write_port(0x221, 0xff34, Size::Word);
    chip.write_port(0x203, 0x03, Size::Byte);
    chip.write_port(0x204, 0xabcd_1203, Size::Long);
    chip.write_port(0x205, 0x55, Size::Byte);
    chip.write_port(0x206, 0x99, Size::Byte);
    chip.write_port(0x208, 0xff80, Size::Word);
    chip.write_port(0x214, 0x9234, Size::Word);
    chip.write_port(0x218, 0xffff, Size::Word);
    let view = chip.decoder_view();
    assert_eq!(view.registers.hscroll, 0x134);
    assert_eq!(view.registers.control, 0x5503);
    assert_eq!(view.registers.null_yuv, [0xff80, 0, 0]);
    assert_eq!(view.registers.hsync, 0x9234);
    assert_eq!(chip.peek_port(0x204), 0);
    assert_eq!(chip.read_port(0x204), 0);
    assert_eq!(chip.peek_line(), CLEAR);
    assert_eq!(chip.decoder_view(), view);
    chip.reset();
    assert_eq!(chip.decoder_view().registers, crate::Registers::default());
}

#[test]
fn rle_modes_cross_rows_and_clip_scroll_without_losing_pixels() {
    for (mode, index) in (0_u8..4).zip([15, 31, 63, 127]) {
        let mut chip = enabled();
        // Token 0, extended count 255, its discarded escape, then one opaque pixel.
        let token = (index << (4 - mode)) | 1;
        let bytes = packet(0xf0 + mode, &[0, 255, 0x73, token, 0, 0]);
        send(&mut chip, &bytes);
        assert_eq!(chip.decoder_view().rle_pixels, 257);
        assert!(!chip.push_byte(0));
        for _ in 0..15 {
            chip.advance_raster();
            assert_eq!(chip.take_line(), CLEAR);
        }
        assert_eq!(chip.decoded_height(), 0);
        chip.advance_raster();
        assert_eq!(chip.take_line(), CLEAR);
        let line = chip.peek_line();
        assert_eq!(line[0], Pixel::Palette(index));
        assert_eq!(line[1..], CLEAR[1..]);
        chip.write_port(0x200, 1, Size::Byte);
        assert_eq!(chip.peek_line(), CLEAR);
        chip.write_port(
            0x204,
            u32::from(CONTROL_ENABLE | CONTROL_ENDLESS_SCROLL),
            Size::Word,
        );
        assert_eq!(chip.take_line()[255], Pixel::Palette(index));
        assert_eq!(chip.peek_decoded_line(1).unwrap()[0], Pixel::Palette(index));
        for _ in 2..16 {
            assert_eq!(chip.take_line(), CLEAR);
        }
        assert_eq!(chip.peek_line(), CLEAR);
    }
}

#[test]
fn rle_finishes_extended_token_in_dummy_bytes_and_caps_the_strip() {
    let mut chip = enabled();
    // Seventeen runs of 256 overflow the strip. The last count and escape occupy
    // both trailing dummy bytes.
    let bytes = [0x30, 0xff, 0x12].repeat(17);
    send(&mut chip, &packet(0xf0, &bytes));
    assert_eq!(chip.decoder_view().rle_pixels, 4096);
    promote(&mut chip);
    assert_eq!(
        chip.peek_decoded_line(15),
        Some([Pixel::Palette(3); STRIP_WIDTH])
    );
}

fn jpeg_vector() -> Vec<u8> {
    let mut encoder = Encoder::default();
    for (diff, ac) in [(2, Some(1)), (2, None), (-6, None), (2, None)] {
        encoder.block(true, diff, ac);
    }
    encoder.block(false, 2, Some(1));
    encoder.block(false, -2, None);
    encoder.null_run(15);
    encoder.finish(Some([[4; 64], [8; 64]]))
}

#[test]
fn jpeg_dc_ac_subsampling_and_null_are_integer_samples() {
    let mut chip = enabled();
    chip.write_port(0x208, 0xff80, Size::Word);
    // Null registers are sampled when the window opens.
    send(&mut chip, &jpeg_vector());
    assert_eq!(chip.decoder_view().phase, Phase::Complete);
    promote(&mut chip);
    let top = chip.peek_decoded_line(0).unwrap();
    // DC=8 gives +4. The horizontal AC term adds +3 on the left,
    // +1 at x=3 and -3 on the right. Chroma DC=16 gives +8 and
    // its AC contributes +6 at x=0, repeated on the next pixel.
    assert_eq!(top[0], yuv(135, 142, 120));
    assert_eq!(top[1], yuv(134, 142, 120));
    assert_eq!(top[3], yuv(133, 141, 120));
    assert_eq!(top[7], yuv(129, 137, 120));
    assert_eq!(top[8], yuv(124, 135, 120));
    assert_eq!(top[16..], [yuv(128, 128, 128); STRIP_WIDTH - 16]);
    assert_eq!(chip.peek_decoded_line(8).unwrap()[0], yuv(136, 142, 120));
}

#[test]
fn jpeg_rescale_carries_to_next_strip_and_signed_table_header_is_discarded() {
    let mut chip = enabled();
    let mut encoder = Encoder::default();
    encoder.symbol(&DC_LUMA, 0x18);
    for diff in [2, 0, 0, 0] {
        encoder.block(true, diff, None);
    }
    encoder.block(false, 2, None);
    encoder.block(false, -2, None);
    encoder.null_run(15);
    send(&mut chip, &encoder.finish(Some([[4; 64], [8; 64]])));
    promote(&mut chip);
    assert_eq!(chip.peek_line()[0], yuv(136, 130, 126));

    assert!(chip.begin_strip());
    send(&mut chip, &[0xff, 0xff, 0x8f, 0xff]);
    send(&mut chip, &[255; 128]);
    let mut encoder = Encoder::default();
    for diff in [2, 0, 0, 0] {
        encoder.block(true, diff, None);
    }
    encoder.block(false, 2, None);
    encoder.block(false, -2, None);
    encoder.null_run(15);
    send(&mut chip, &encoder.finish(None));
    promote(&mut chip);
    assert_eq!(chip.peek_line()[0], yuv(136, 130, 126));
}

#[test]
fn jpeg_nonleading_null_and_zero_runs_finish_the_current_block() {
    let mut chip = enabled();
    let mut encoder = Encoder::default();
    encoder.block(true, 4, None);
    encoder.null_run(3);
    // Four sixteen-zero commands exhaust the 63 AC slots without an EOB.
    for _ in 0..4 {
        encoder.symbol(&AC_LUMA, 0x10);
    }
    encoder.block(true, 0, None);
    encoder.block(true, 0, None);
    encoder.block(false, 0, None);
    encoder.block(false, 0, None);
    encoder.null_run(15);
    send(&mut chip, &encoder.finish(Some([[4; 64], [8; 64]])));
    promote(&mut chip);
    assert_eq!(chip.peek_decoded_line(8).unwrap()[0], yuv(136, 128, 128));
    assert_eq!(chip.peek_decoded_line(8).unwrap()[16], yuv(128, 128, 128));
}

#[test]
fn malformed_jpeg_drops_partial_pixels_and_underrun_preserves_timing() {
    let mut chip = enabled();
    send(&mut chip, &packet(BLOCK_JPEG, &[0, 0, 0]));
    assert_eq!(chip.decoder_view().phase, Phase::Malformed);
    promote(&mut chip);
    assert_eq!(chip.peek_line(), CLEAR);
    assert!(chip.begin_strip());
    send(&mut chip, &packet(BLOCK_JPEG_TABLES, &[17; 127]));
    assert_eq!(chip.decoder_view().phase, Phase::Malformed);
    promote(&mut chip);
    assert_eq!(chip.peek_line(), CLEAR);
    assert!(chip.begin_strip());
    send(&mut chip, &jpeg_vector()[..140]);
    assert!(chip.wants_byte());
    assert!(chip.decoder_view().jpeg_block > 0);
    promote(&mut chip);
    assert_eq!(chip.decoder_view().phase, Phase::Underrun);
    assert_eq!(chip.peek_line(), CLEAR);
    assert!(chip.begin_strip());
    send(&mut chip, &packet(0xf0, &[0x21, 0, 0]));
    promote(&mut chip);
    assert_eq!(chip.peek_line()[0], Pixel::Palette(2));
}

#[test]
fn embedded_headers_restart_once_even_after_decode_and_carry_the_second_marker() {
    let mut chip = enabled();
    let mut encoder = Encoder::default();
    encoder.null_run(16);
    let mut first = encoder.finish(None);
    first[3] += 4;
    send(&mut chip, &first);
    assert_eq!(chip.decoder_view().jpeg_column, 16);
    send(&mut chip, &[0xff, BLOCK_JPEG, 0, 4, 0xff, 0xf0]);
    assert_eq!(chip.decoder_view().phase, Phase::Malformed);
    assert!(chip.decoder_view().marker_restart);
    promote(&mut chip);
    assert_eq!(chip.peek_line(), CLEAR);
    assert!(chip.begin_strip());
    send(&mut chip, &[0, 3, 0x41, 0, 0]);
    promote(&mut chip);
    assert_eq!(chip.peek_line()[0], Pixel::Palette(4));
}

#[test]
fn scan_exhaustion_and_disabled_windows_consume_no_bytes() {
    let mut chip = enabled();
    for _ in 0..HEADER_SCAN_LIMIT {
        assert!(chip.push_byte(0));
    }
    assert!(chip.decoder_view().no_header);
    promote(&mut chip);
    assert!(chip.begin_strip());
    assert!(!chip.push_byte(0xff));
    promote(&mut chip);
    assert!(chip.begin_transfer());
    chip.write_port(0x204, 0, Size::Byte);
    assert!(chip.begin_strip());
    assert_eq!(chip.decoder_view().phase, Phase::Disabled);
    assert!(!chip.push_byte(0xff));
    promote(&mut chip);
    assert_eq!(chip.peek_line(), CLEAR);
    chip.write_port(0x204, 1, Size::Byte);
    assert!(chip.begin_strip());
    send(&mut chip, &packet(0xf0, &[0x31, 0, 0]));
    promote(&mut chip);
    assert_eq!(chip.peek_line()[0], Pixel::Palette(3));
}

struct Bytes(Vec<u8>);
impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn restore(chip: &Rainbow) -> Rainbow {
    let mut scalars = RainbowState::default();
    chip.save_scalars(&mut scalars);
    let mut bytes = Bytes(Vec::new());
    scalars.put_file(&mut bytes);
    scalars = RainbowState::default();
    let mut input = bytes.0.as_slice();
    scalars.get_file(&mut input).unwrap();
    assert!(input.is_empty());
    Rainbow::validate(&scalars, &()).unwrap();
    let mut restored = Rainbow::new();
    restored.load_scalars(&scalars);
    chip.blocks(|original| {
        restored.blocks_mut(|dest| {
            if dest.id() == original.id() {
                assert!(dest.write(0, original.bytes()));
            }
        });
    });
    restored
}

#[test]
fn restore_mid_jpeg_at_every_byte_boundary_and_mid_rle_escape() {
    let stream = jpeg_vector();
    let mut expected = enabled();
    send(&mut expected, &stream);
    promote(&mut expected);
    for split in 1..stream.len() {
        let mut chip = enabled();
        send(&mut chip, &stream[..split]);
        chip.advance_raster();
        let mut restored = restore(&chip);
        assert_eq!(restored.decoder_view(), chip.decoder_view());
        send(&mut restored, &stream[split..]);
        promote(&mut restored);
        for y in 0..STRIP_HEIGHT {
            assert_eq!(restored.peek_decoded_line(y), expected.peek_decoded_line(y));
        }
    }

    let mut chip = enabled();
    send(&mut chip, &[0xff, 0xf0, 0, 5, 0x20, 0xff]);
    let mut restored = restore(&chip);
    send(&mut restored, &[0, 0, 0]);
    promote(&mut restored);
    assert_eq!(restored.take_line(), [Pixel::Palette(2); STRIP_WIDTH]);
    let restored = restore(&restored);
    assert_eq!(
        restored.peek_decoded_line(0),
        Some([Pixel::Palette(2); STRIP_WIDTH])
    );
    assert_eq!(restored.peek_line(), CLEAR);
}

#[test]
fn file_chunk_layout_is_locked() {
    assert_eq!((SCHEMA.tag, SCHEMA.version), (*b"RBOW", 1));
    file::assert_locked_layout(SCHEMA.tag, SCHEMA.version, file::layout::<RainbowState>());
}
