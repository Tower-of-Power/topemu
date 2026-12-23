// SPDX-License-Identifier: MPL-2.0
//! Authored Mega Drive picture and its field digests. No external media.
use top_core::av::{Field, FieldInfo, FieldWriter, PixelCode, SourceId, SourceLine, SourceSpan};
use top_state::xxh64;

const CONTROL: u32 = 0x00c0_0004;
const DATA: u32 = 0x00c0_0000;

fn emit(rom: &mut Vec<u8>, words: &[u16]) {
    rom.extend(words.iter().flat_map(|word| word.to_be_bytes()));
}

fn port(rom: &mut Vec<u8>, address: u32, words: &[u16]) {
    let [a, b, c, d] = address.to_be_bytes().map(u16::from);
    for &word in words {
        // MOVE.W #word,address
        emit(rom, &[0x33fc, word, (a << 8) | b, (c << 8) | d]);
    }
}

/// H40 picture with one tile row on each plane. Each vertical blank scrolls
/// both planes and changes a colour. `backdrop` is the VDP register 7 index.
pub fn program(backdrop: u8) -> Vec<u8> {
    let mut rom = vec![0; 0x200];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    port(
        &mut rom,
        CONTROL,
        &[
            0x8004,
            0x8154,
            0x8230,
            0x8407,
            0x857c,
            0x8700 | u16::from(backdrop),
            0x8b00,
            0x8c81,
            0x8d3f,
            0x8f02,
            0x9001,
            0xc000,
            0x0000,
        ],
    );
    port(&mut rom, DATA, &[0x0200, 0x0eee, 0x00e0, 0x0e00, 0x000e]);
    // Tile 1 uses indices 0 to 4. Tile 0 and the rest of VRAM are transparent.
    port(&mut rom, CONTROL, &[0x4020, 0x0000]);
    port(&mut rom, DATA, &[0x1234, 0x4021, 0x1102, 0x3344].repeat(4));
    for plane in [0x4000, 0x6000] {
        port(&mut rom, CONTROL, &[plane, 0x0003]);
        port(&mut rom, DATA, &[1, 0, 1, 1].repeat(16));
    }
    port(&mut rom, 0x00ff_0000, &[0]);

    let start = rom.len();
    // Wait for the start of vertical blank: status bit 3 clear, then set.
    for branch in [0x66f4, 0x67f4] {
        // MOVE.W CONTROL,D0 / BTST #3,D0 / BNE.S or BEQ.S to the MOVE
        emit(&mut rom, &[0x3039, 0x00c0, 0x0004, 0x0800, 3, branch]);
    }
    // ADDQ.W #1,$FF0000
    emit(&mut rom, &[0x5279, 0x00ff, 0x0000]);
    // Both horizontal scrolls (VRAM $FC00), then colour 1.
    for (command, count) in [([0x7c00, 0x0003], 2), ([0xc002, 0x0000], 1)] {
        port(&mut rom, CONTROL, &command);
        for _ in 0..count {
            // MOVE.W $FF0000,DATA
            emit(&mut rom, &[0x33f9, 0x00ff, 0x0000, 0x00c0, 0x0000]);
        }
    }
    // BRA.W start: the displacement counts from the extension word.
    let back = u16::try_from(rom.len() + 2 - start).unwrap();
    emit(&mut rom, &[0x6000, back.wrapping_neg()]);
    rom.resize(0x1000, 0);
    rom
}

/// Digests of consecutive fields.
#[derive(Debug, Default)]
pub struct Picture {
    /// Canonical digest of each field.
    pub fields: Vec<u64>,
    /// The same, without the MD transparency (YS) flag that only a machine
    /// with an attached 32X mux records.
    pub without_ys: Vec<u64>,
    /// Native codes in the last field, sorted.
    pub codes: Vec<u32>,
}

impl Picture {
    /// Capture `count` fields. `run` drives one field into the writer and
    /// returns its description.
    pub fn capture(
        count: u64,
        mut run: impl FnMut(u64, &mut FieldWriter<'_>) -> FieldInfo,
    ) -> Self {
        let mut lines = vec![SourceLine::default(); 320];
        let mut spans = vec![SourceSpan::default(); 4096];
        let mut codes = vec![PixelCode(0); 320 * 500];
        let mut picture = Self::default();
        for index in 0..count {
            let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
            let info = run(index, &mut writer);
            let field = writer.finish(info);
            assert!(
                field
                    .codes
                    .iter()
                    .all(|code| code.source_tag() == SourceId::MegaDrive as u8),
                "field {index} holds a pixel from another source"
            );
            picture.fields.push(field.digest().expect("complete field"));
            picture.codes = field.codes.iter().map(|code| code.0).collect();
            let plain: Vec<_> = field
                .codes
                .iter()
                .map(|code| PixelCode(code.0 & !PixelCode::MD_TRANSPARENT))
                .collect();
            let field = Field {
                codes: &plain,
                ..field
            };
            picture
                .without_ys
                .push(field.digest().expect("complete field"));
        }
        picture.codes.sort_unstable();
        picture.codes.dedup();
        picture
    }

    /// `canonical digest / digest without YS`, each folded over all fields.
    pub fn row(&self) -> String {
        let fold = |fields: &[u64]| {
            fields
                .iter()
                .fold(0, |seed, digest| xxh64(seed, &digest.to_be_bytes()))
        };
        format!(
            "{:016x}/{:016x}",
            fold(&self.fields),
            fold(&self.without_ys)
        )
    }
}
