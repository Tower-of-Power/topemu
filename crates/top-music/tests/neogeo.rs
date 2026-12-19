// SPDX-License-Identifier: MPL-2.0
//! Neo Geo AES / MVS cartridge (YM2610 + ADPCM-B) schema, compiler, renderer,
//! VGM, MIDI, and cartridge region-builder tests.

use std::path::Path;
use std::process::Command;

use top_music::{
    RenderProfile, SCHEMA, System, adpcm_b,
    compiler::{self, neogeo as ng_compiler},
    format,
    midi::{self, ImportOptions},
    render::{Channel, NeoGeoChannel, Options, Renderer},
    rom,
    vgm::{self, Format},
};
use top_sound_rig::neogeo::{Board, NeoGeoWrite, OpnbBank};

fn fixture() -> top_music::Song {
    format::read_song(include_str!("fixtures/neogeo.topsong")).unwrap()
}

fn regs(compiled: &ng_compiler::CompiledNeoGeo) -> Vec<(OpnbBank, u8, u8)> {
    let mut out = Vec::new();
    let mut selected = None;
    for event in compiled.events.as_slice() {
        match event.write {
            NeoGeoWrite::OpnbAddress { bank, reg } => selected = Some((bank, reg)),
            NeoGeoWrite::OpnbData { bank, value } => {
                let (sel_bank, reg) = selected.take().expect("data without address");
                assert_eq!(sel_bank, bank);
                out.push((bank, reg, value));
            }
            NeoGeoWrite::SoundReset => panic!("unexpected sound reset"),
        }
    }
    out
}

#[test]
fn schema_v6_round_trip_and_profile_checks() {
    let song = fixture();
    format::validate_song(&song).unwrap();
    assert_eq!(song.version, SCHEMA);
    assert_eq!(song.target, System::NeoGeo);
    assert_eq!(song.channel_names().len(), 14);
    assert_eq!(song.channel_names()[13], "ADPCM-B");
    assert_eq!(song.volume_max(13), 255);
    assert!(RenderProfile::NeoGeoMvs.matches_target(System::NeoGeo));
    assert!(RenderProfile::NeoGeoAes.matches_target(System::NeoGeo));
    assert!(!RenderProfile::NgcdV1.matches_target(System::NeoGeo));
    assert_eq!(
        RenderProfile::NeoGeoMvs.field_ticks(),
        Board::Mvs.field_ticks()
    );
    assert_eq!(
        RenderProfile::NeoGeoAes.field_ticks(),
        Board::Aes.field_ticks()
    );

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("neogeo.topsong");
    format::save_song(&path, &song).unwrap();
    assert_eq!(format::load_song(&path).unwrap(), song);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(&format!("version = {SCHEMA}")), "{text}");
    assert!(text.contains("target = \"neogeo\""), "{text}");
    assert!(text.contains("kind = \"adpcm-b\""), "{text}");

    let downgraded = text.replace(&format!("version = {SCHEMA}"), "version = 6");
    let err = format::read_song(&downgraded).unwrap_err();
    assert!(
        err.to_string()
            .contains("Neo Geo cartridge requires schema 7"),
        "{err}"
    );
}

#[test]
fn adpcm_b_encoder_matches_decoder_and_packs_blocks() {
    let targets: Vec<i16> = (0..64)
        .map(|i| {
            let phase = i % 32;
            if phase < 16 {
                -8000 + 1000 * phase
            } else {
                8000 - 1000 * (phase - 16)
            }
        })
        .collect();
    let mut encoder = adpcm_b::Packer::new();
    let span = encoder.pack_i16(&targets, 6944, false).unwrap();
    assert_eq!((span.start_page, span.end_page, span.nibbles), (0, 0, 64));
    let packed = encoder.finish();
    assert_eq!(packed.bytes.len(), adpcm_b::PAGE_SIZE);
    let decoded = adpcm_b::decode(&packed.bytes);
    assert_eq!(decoded.len(), adpcm_b::PAGE_SIZE * 2);
    // Peak stays close to target amplitude and tail settles near zero.
    assert!(decoded[..64].iter().copied().max().unwrap() > 6000);
    assert!(decoded[..64].iter().copied().min().unwrap() < -6000);
    assert!(decoded[500..].iter().all(|&s| s.abs() < 200));
    // Exact Delta-N for 6944 Hz on MVS 8 MHz YM2610 is ~0x2000.
    let delta = ng_compiler::adpcm_b_delta_n(6944, 0, Board::Mvs.ym_hz());
    assert!((i32::from(delta) - 0x2000).abs() <= 1, "delta={delta:#06x}");
}

#[test]
fn compile_render_vgm_and_region_builder_cover_all_fourteen_channels() {
    let song = fixture();
    let compiled = ng_compiler::compile(&song, 0, compiler::Options::default()).unwrap();
    assert_eq!(compiled.board, Board::Mvs);
    assert!(!compiled.va.is_empty());
    assert!(!compiled.vb.is_empty());
    let writes = regs(&compiled);
    // ADPCM-B start ($10 = $80), pan ($11 = $C0), level ($1B = $FF), and key-off ($10 = $01).
    assert!(writes.contains(&(OpnbBank::A, 0x10, 0x80)));
    assert!(writes.contains(&(OpnbBank::A, 0x11, 0xc0)));
    assert!(writes.contains(&(OpnbBank::A, 0x1b, 0xff)));
    assert!(writes.contains(&(OpnbBank::A, 0x10, 0x01)));
    // ADPCM-A key-on on bank B.
    assert!(writes.contains(&(OpnbBank::B, 0x00, 0x01)));

    // Render full mix and ADPCM-B solo stem.
    let renderer = Renderer::new(&song, 0, Options::default()).unwrap();
    let mix = renderer.render_source(None).unwrap();
    let adpcm_b = renderer
        .render_source(Some(Channel::NeoGeo(NeoGeoChannel::AdpcmB)))
        .unwrap();
    assert!(mix.iter().any(|&f| f != [0, 0]));
    assert!(adpcm_b.iter().any(|&f| f != [0, 0]));

    // VGM export includes YM2610 clock (8 MHz) and both 0x82 (V-A) and 0x83 (V-B) blocks.
    let vgm_bytes = vgm::export(&song, 0, Format::Vgm).unwrap();
    assert_eq!(&vgm_bytes[..4], b"Vgm ");
    assert_eq!(
        u32::from_le_bytes(vgm_bytes[0x4c..0x50].try_into().unwrap()),
        Board::Mvs.ym_hz()
    );
    assert!(vgm_bytes.windows(3).any(|w| w == [0x67, 0x66, 0x82]));
    assert!(vgm_bytes.windows(3).any(|w| w == [0x67, 0x66, 0x83]));

    // Region builder reproduces every compiled field through the banked Z80 stream.
    let cart = rom::neogeo::build(&song, 0, None, compiler::Options::default()).unwrap();
    assert_eq!(cart.p.len(), rom::neogeo::P_LEN);
    assert_eq!(cart.s.len(), rom::neogeo::S_LEN);
    assert_eq!(cart.c.len(), rom::neogeo::C_LEN);
    assert!(cart.m1.len().is_power_of_two() && cart.m1.len() >= 64 * 1024);
    assert!(cart.vb.is_some());
    // Security block hole at $10000 is zeroed (no vendor bytes).
    assert!(
        cart.p[rom::neogeo::SECBLOCK_OFFSET
            ..rom::neogeo::SECBLOCK_OFFSET + rom::neogeo::SECBLOCK_LEN]
            .iter()
            .all(|&b| b == 0)
    );
    let decoded = rom::neogeo::read_fields(&cart.m1, compiled.fields.len() + 2);
    assert_eq!(
        &decoded[..compiled.fields.len()],
        compiled.fields.as_slice()
    );
    assert!(decoded[compiled.fields.len()].is_empty());

    // Direct rom::export points callers to top-content's .neo exporter.
    assert!(matches!(
        rom::export(&song, 0, None),
        Err(rom::Error::NeoGeoContainer)
    ));
    // Package export produces the normalized region files and 0BSD sources.
    let files = rom::package::export(&song, 0, None, compiler::Options::default()).unwrap();
    let names: Vec<&str> = files.iter().map(|(n, _)| *n).collect();
    for expected in [
        "P.bin",
        "S.bin",
        "M1.bin",
        "VA.bin",
        "VB.bin",
        "C.bin",
        "cart.s",
        "player.s",
        "README.md",
        "LICENSE",
    ] {
        assert!(names.contains(&expected), "missing {expected} in {names:?}");
    }
}

#[test]
fn midi_import_targets_neogeo() {
    // Minimal single-track SMF with one middle-C note.
    let smf: &[u8] = &[
        b'M', b'T', b'h', b'd', 0, 0, 0, 6, 0, 0, 0, 1, 0, 96, b'M', b'T', b'r', b'k', 0, 0, 0, 12,
        0, 0x90, 60, 100, 96, 0x80, 60, 0, 0, 0xff, 0x2f, 0,
    ];
    let imported = midi::import_smf(
        smf,
        ImportOptions {
            target: System::NeoGeo,
            render_profile: RenderProfile::NeoGeoMvs,
            ..ImportOptions::default()
        },
    )
    .unwrap();
    assert_eq!(imported.song.target, System::NeoGeo);
    assert_eq!(imported.song.render_profile, RenderProfile::NeoGeoMvs);
    assert_eq!(imported.song.channel_names().len(), 14);
}

#[test]
fn neogeo_runtime_matches_source() {
    let cache = std::env::var_os("TOPEMU_NGDEVKIT_CACHE")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".cache/topemu/ngdevkit")));
    let Some(toolchain) = cache.map(|c| c.join("ngdevkit-toolchain-5479fbf10bfb")) else {
        return;
    };
    if !toolchain.join("bin/m68k-neogeo-elf-as").is_file()
        || !toolchain.join("bin/z80-neogeo-ihx-sdasz80").is_file()
    {
        eprintln!("skipped: pinned ngdevkit toolchain not installed");
        return;
    }
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/neogeo-sound/build-runtime.sh");
    let out = tempfile::tempdir().unwrap();
    let status = Command::new("bash")
        .arg(script)
        .arg(out.path())
        .status()
        .unwrap();
    assert!(status.success(), "build-runtime.sh failed");
    assert_eq!(
        std::fs::read(out.path().join("neogeo-cart.bin")).unwrap(),
        rom::neogeo::cart_program()
    );
    assert_eq!(
        std::fs::read(out.path().join("neogeo-player.bin")).unwrap(),
        rom::neogeo::z80_player()
    );
}
