// SPDX-License-Identifier: MPL-2.0
//! M-MLD T1. The owner-supplied PAC firmware is optional.
#[path = "support/mld_bios.rs"]
mod corpus;

use core::num::NonZeroU64;
use corpus::owner_bios;
use top_core::{
    Board, CdRegion, MdOptions, Mode2Config, Play, RunOutcome, SegaPacBios, System, Time,
    WordRamProfile,
};

// Use the three native MD color components across the raster. The goldens
// were taken from inspected empty-tray player screens for the two BIOS hashes.
fn player_screen_digest(field: &top_core::av::Field<'_>) -> u64 {
    const WIDTH: usize = 500;
    const HEIGHT: usize = 320;
    const ROW_BYTES: usize = WIDTH * 3;
    let mut rgb = vec![0; HEIGHT * ROW_BYTES];
    for line in field.lines {
        let start = usize::from(line.raster) * ROW_BYTES;
        let Some(row) = rgb.get_mut(start..start + ROW_BYTES) else {
            continue;
        };
        let first = line.first_span as usize;
        let end = first + line.span_count as usize;
        let pixels = field.spans[first..end].iter().flat_map(|span| {
            let first = span.first as usize;
            &field.codes[first..first + usize::from(span.count)]
        });
        for (color, pixel) in row.chunks_exact_mut(3).zip(pixels) {
            for (component, byte) in color.iter_mut().enumerate() {
                *byte = u8::try_from((pixel.0 >> (3 * component)) & 7).unwrap() * 36;
            }
        }
    }
    top_state::xxh64(0, &rgb)
}

fn boot(row: SegaPacBios, checkpoint: u64, screen: u64) {
    use top_core::av::{FieldWriter, PixelCode, SourceLine, SourceSpan};
    let Some(bios) = owner_bios(row) else { return };
    let mut system = System::power_on_sega_pac(
        Mode2Config {
            board: Board {
                overseas: row.region() == CdRegion::Usa,
                ..Board::EARLY_NTSC
            },
            options: MdOptions::default(),
            bios,
            phase: 0,
            drive_phase: 0,
            strict: false,
            word: WordRamProfile::default(),
        },
        Box::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut slot = system.slot();
    let mut lines = vec![SourceLine::default(); 320];
    let mut spans = vec![SourceSpan::default(); 4096];
    let mut codes = vec![PixelCode(0); 320 * 500];
    let mut staging = top_core::MdOutput::default();
    for index in 1..=checkpoint {
        let interval = system.predict_field().unwrap();
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        let cut = Time::md(interval.end);
        let result = system.run_cd_with_output(
            &mut Play,
            cut,
            &mut slot,
            &mut staging,
            &mut writer,
            &mut (),
        );
        assert_eq!(result, RunOutcome::Reached(cut), "{row:?} at field {index}");
        if index == checkpoint {
            let field = writer.finish(system.field_info(index, interval));
            assert!(field.info.complete);
            assert_eq!(player_screen_digest(&field), screen);
        }
    }
    assert!(!system.cd_tray_open() && system.cd_disc_index().is_none());
}

#[test]
fn t1_usa_104_empty_tray() {
    boot(SegaPacBios::Usa104, 150, 0xcea2_9472_30c4_9f3b);
}

#[test]
fn t1_japan_102_empty_tray() {
    boot(SegaPacBios::Japan102, 130, 0x41bf_be72_a483_d812);
}
