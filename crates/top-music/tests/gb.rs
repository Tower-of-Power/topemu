// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color APU music target: model, compiler, 48 kHz renderer,
//! standalone `.gb` cartridge export, VGM 1.71 export, MIDI and schema migration.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use top_music::{
    ENGINE, Effect, Expansion, GB_DEFAULT_WAVE, GB_FIELD_TICKS, GB_TICKS_PER_SECOND, GbInstrument,
    Id, Instrument, Macro, MacroTarget, Note, PsgInstrument, RenderProfile, Row, SCHEMA, Song,
    Subsong, System,
    compiler::{
        self,
        gb::{self, GbWrite, noise_register, pulse_period, wave_period, wave_volume_reg},
    },
    format,
    midi::{self, ImportOptions},
    render::{Channel, GbChannel, MdChannel, Options, Renderer},
    rom::{self, gb as gb_rom},
    vgm,
};

const A4: u8 = 57;

const fn wr(reg: u8, value: u8) -> GbWrite {
    GbWrite { reg, value }
}

fn gb_patch(duty: u8, volume: u8) -> Instrument {
    Instrument::Gb(GbInstrument {
        duty,
        volume,
        env_pace: 0,
        env_up: false,
        length: None,
        sweep: 0,
        noise_short: false,
        wave: None,
        macros: BTreeMap::new(),
    })
}

fn gb_wave_patch(volume: u8, wave: [u8; 16]) -> Instrument {
    Instrument::Gb(GbInstrument {
        duty: 0,
        volume,
        env_pace: 0,
        env_up: false,
        length: None,
        sweep: 0,
        noise_short: false,
        wave: Some(wave),
        macros: BTreeMap::new(),
    })
}

fn gb_noise_patch(volume: u8, env_pace: u8, noise_short: bool) -> Instrument {
    Instrument::Gb(GbInstrument {
        duty: 0,
        volume,
        env_pace,
        env_up: false,
        length: None,
        sweep: 0,
        noise_short,
        wave: None,
        macros: BTreeMap::new(),
    })
}

fn row(note: Note, instrument: Option<u8>, volume: Option<u8>, effect: Option<(u8, u8)>) -> Row {
    Row {
        note,
        instrument: instrument.map(Id),
        volume,
        effects: vec![effect.map(|(command, value)| Effect { command, value })],
    }
}

fn song(
    profile: RenderProfile,
    speed: u8,
    instruments: BTreeMap<Id, Instrument>,
    channels: [Vec<Row>; 4],
) -> Song {
    let patterns = channels
        .into_iter()
        .map(|rows| BTreeMap::from([(Id(0), rows)]))
        .collect();
    Song {
        version: SCHEMA,
        engine: ENGINE,
        render_profile: profile,
        target: System::Gb,
        expansion: Expansion::None,
        pwm_rate: None,
        instruments,
        samples: BTreeMap::new(),
        subsongs: vec![Subsong {
            speed,
            grooves: BTreeMap::new(),
            orders: vec![vec![Id(0); 4]],
            patterns,
        }],
        ext: toml::Table::new(),
    }
}

#[test]
fn model_defines_four_gb_channels_profiles_and_instrument_compatibility() {
    assert_eq!(
        System::Gb.channel_names(),
        ["Pulse 1", "Pulse 2", "Wave", "Noise"]
    );
    assert_eq!(RenderProfile::GbDmg.as_str(), "gb-dmg-v1");
    assert_eq!(RenderProfile::GbCgb.as_str(), "gb-cgb-v1");
    assert!(RenderProfile::GbDmg.is_gb());
    assert!(RenderProfile::GbCgb.is_gb());
    assert_eq!(
        RenderProfile::GbDmg.gb_variant(),
        Some(top_gb_apu::Variant::Dmg)
    );
    assert_eq!(
        RenderProfile::GbCgb.gb_variant(),
        Some(top_gb_apu::Variant::CgbE)
    );
    assert!(RenderProfile::GbDmg.matches_target(System::Gb));
    assert!(RenderProfile::GbCgb.matches_target(System::Gb));
    assert!(!RenderProfile::GbDmg.matches_target(System::Md));
    assert!(!RenderProfile::Ntsc.matches_target(System::Gb));
    assert_eq!(RenderProfile::GbDmg.tick_hz(), GB_TICKS_PER_SECOND);
    assert_eq!(RenderProfile::GbCgb.field_ticks(), GB_FIELD_TICKS);
    assert!(!RenderProfile::GbDmg.is_pal());

    let patch = gb_patch(2, 12);
    let psg = Instrument::Psg(PsgInstrument {
        volume: 12,
        macros: BTreeMap::new(),
    });
    for ch in 0..4 {
        assert!(System::Gb.compatible(&patch, ch));
        assert!(!System::Gb.compatible(&psg, ch));
        assert!(!System::Md.compatible(&patch, ch));
        assert_eq!(System::Gb.volume_max(ch), 15);
    }
    assert!(!System::Gb.compatible(&patch, 4));
}

#[test]
fn pitch_and_register_equations_match_gb_apu_hardware_spec() {
    // Pulse A-4 (440 Hz): 131,072 / 440 = 297.89 -> 298 -> X = 2048 - 298 = 1750.
    assert_eq!(pulse_period(i32::from(A4) * 256), 1750);
    // Wave A-4 (440 Hz): 65,536 / 440 = 148.95 -> 149 -> X = 2048 - 149 = 1899.
    assert_eq!(wave_period(i32::from(A4) * 256), 1899);
    // Clamping at low and high extremes (note 119 is not yet clamped).
    assert_eq!(pulse_period(0), 0);
    assert_eq!(pulse_period(119 * 256), 2040);
    assert_eq!(pulse_period(160 * 256), 2047);
    assert_eq!(wave_period(0), 0);
    assert_eq!(wave_period(119 * 256), 2044);
    assert_eq!(wave_period(160 * 256), 2047);

    // NR32 output level mapping: 0%, 25%, 50%, 100%.
    assert_eq!(wave_volume_reg(0), 0x00);
    assert_eq!(wave_volume_reg(4), 0x60);
    assert_eq!(wave_volume_reg(8), 0x40);
    assert_eq!(wave_volume_reg(15), 0x20);

    // NR43 clock shift never enters frozen S=14 or S=15; width bit follows short_mode.
    for note in [0u8, 24, 48, A4, 84, 119] {
        let wide = noise_register(i32::from(note) * 256, false, None);
        let metallic = noise_register(i32::from(note) * 256, true, None);
        assert!((wide >> 4) <= 13);
        assert_eq!(wide & 0x08, 0);
        assert_eq!(metallic & 0x08, 0x08);
        assert_eq!(wide & !0x08, metallic & !0x08);
    }
}

#[test]
fn compiler_emits_power_on_pan_sweep_safe_wave_ram_and_noise_writes() {
    let custom_wave = [
        0xF0, 0xE1, 0xD2, 0xC3, 0xB4, 0xA5, 0x96, 0x87, 0x78, 0x69, 0x5A, 0x4B, 0x3C, 0x2D, 0x1E,
        0x0F,
    ];
    let mut ch1_patch = GbInstrument {
        duty: 2,
        volume: 14,
        env_pace: 2,
        env_up: false,
        length: Some(32),
        sweep: 0x29, // pace 2, negate, shift 1
        noise_short: false,
        wave: None,
        macros: BTreeMap::new(),
    };
    ch1_patch.macros.insert(
        MacroTarget::Noise,
        Macro {
            values: vec![2, 3],
            loop_start: None,
        },
    );
    let instruments = BTreeMap::from([
        (Id(0), Instrument::Gb(ch1_patch)),
        (Id(1), gb_patch(1, 12)),
        (Id(2), gb_wave_patch(14, custom_wave)),
        (Id(3), gb_noise_patch(11, 1, true)),
    ]);
    let s = song(
        RenderProfile::GbDmg,
        2,
        instruments,
        [
            vec![
                row(Note::Pitch(A4), Some(0), None, Some((0x21, 2))),
                row(Note::Off, None, None, None),
            ],
            vec![
                row(Note::Pitch(A4 + 4), Some(1), None, Some((0x21, 1))),
                row(Note::Off, None, None, None),
            ],
            vec![
                row(Note::Pitch(36), Some(2), None, Some((0x22, 0x55))),
                row(Note::Off, None, None, None),
            ],
            vec![
                row(Note::Pitch(60), Some(3), None, None),
                row(Note::Off, None, None, None),
            ],
        ],
    );
    let compiled = gb::compile(&s, 0, compiler::Options::default()).unwrap();
    assert_eq!(compiled.fields.len(), 4);

    let f0 = &compiled.fields[0];
    // APU power-on, default NR50/NR51, then updated NR50 ($55) and NR51 (CH1 L, CH2 R, CH3/4 LR).
    assert_eq!(f0[0], wr(0x26, 0x80));
    assert!(f0.contains(&wr(0x24, 0x55)));
    // CH1 L only (bit 4), CH2 R only (bit 1), CH3 both (bits 6,2), CH4 both (bits 7,3) -> 0xDE.
    assert!(f0.contains(&wr(0x25, 0xDE)));
    // CH1 sweep NR10 = $29 and length-enabled trigger.
    assert!(f0.contains(&wr(0x10, 0x29)));
    assert!(f0.contains(&wr(0x11, (2 << 6) | 32)));
    // CH3 disables DAC ($1A = 0) BEFORE writing Wave RAM ($30..=$3F), then re-enables ($1A = $80).
    let dac_off = f0
        .iter()
        .position(|&w| w == wr(0x1A, 0x00))
        .expect("NR30 off");
    let first_wave = f0.iter().position(|w| w.reg == 0x30).expect("wave byte 0");
    let dac_on = f0
        .iter()
        .position(|&w| w == wr(0x1A, 0x80))
        .expect("NR30 on");
    assert!(dac_off < first_wave && first_wave < dac_on);
    for (idx, &byte) in custom_wave.iter().enumerate() {
        let reg = 0x30 + u8::try_from(idx).unwrap();
        assert!(f0.contains(&wr(reg, byte)));
    }
    // Field 1 applies the CH1 duty macro step 1 (duty 3 -> NR11 = (3 << 6) | 32).
    assert!(compiled.fields[1].contains(&wr(0x11, (3 << 6) | 32)));
    // Field 2 silences all 4 channels cleanly.
    for reg in [0x12, 0x17, 0x1A, 0x21] {
        assert!(compiled.fields[2].contains(&wr(reg, 0x00)));
    }
}

#[test]
fn renderer_produces_exact_48khz_mix_stems_loops_tail_and_fade_for_dmg_and_cgb() {
    let fixture = format::read_song(include_str!("fixtures/gb.topsong")).unwrap();
    let renderer = Renderer::new(&fixture, 0, Options::default()).unwrap();
    let mix = renderer.render(None).unwrap();
    assert_eq!(mix.len() as u64, renderer.frame_count());
    assert!(mix.iter().any(|frame| frame[0] != 0 || frame[1] != 0));
    // Deterministic repeat render matches bit-for-bit.
    assert_eq!(mix, renderer.render(None).unwrap());

    // Every one of the four GB stems renders audibly and matches frame_count.
    for stem in [
        GbChannel::Pulse1,
        GbChannel::Pulse2,
        GbChannel::Wave,
        GbChannel::Noise,
    ] {
        let pcm = renderer.render_source(Some(Channel::Gb(stem))).unwrap();
        assert_eq!(pcm.len(), mix.len());
        assert!(
            pcm.iter().any(|frame| frame[0] != 0 || frame[1] != 0),
            "expected audible stem {stem:?}"
        );
    }
    // Foreign stem is rejected.
    assert!(matches!(
        renderer.render_source(Some(Channel::Md(MdChannel::Psg1))),
        Err(top_music::render::Error::Stem)
    ));

    // CGB profile renders cleanly with tail and fade.
    let mut cgb = fixture;
    cgb.render_profile = RenderProfile::GbCgb;
    let tailed = Renderer::new(
        &cgb,
        0,
        Options {
            loops: NonZeroU32::new(2).unwrap(),
            fade_samples: 64,
            tail_samples: 128,
        },
    )
    .unwrap();
    let pcm = tailed.render(None).unwrap();
    assert_eq!(pcm.len() as u64, tailed.frame_count());
    assert_eq!(*pcm.last().unwrap(), [0, 0]);
}

#[test]
fn rom_export_round_trips_checksums_profiles_long_idle_runs_and_multibank_mbc1() {
    let fixture = format::read_song(include_str!("fixtures/gb.topsong")).unwrap();
    let compiled = gb::compile(&fixture, 0, compiler::Options::default()).unwrap();
    let rom = rom::export(&fixture, 0, None).unwrap();

    // Small fixture packs into a 32 KiB ROM-only cartridge with valid checksums.
    assert_eq!(rom.len(), 2 * gb_rom::BANK);
    assert_eq!(rom[0x0143], 0x00); // DMG
    assert_eq!(rom[0x0147], 0x00); // ROM ONLY
    assert_eq!(rom[0x0148], 0x00); // 32 KiB
    assert_eq!(rom[0x014D], gb_rom::header_checksum(&rom));
    assert_eq!(
        u16::from_be_bytes([rom[0x014E], rom[0x014F]]),
        gb_rom::global_checksum(&rom)
    );
    // Title is written and zero-padded; homebrew logo region stays zeroed.
    assert_eq!(&rom[0x0134..0x013B], b"GB TEST");
    assert!(rom[0x0104..0x0134].iter().all(|&byte| byte == 0));

    let (decoded_fields, decoded_loop) = gb_rom::read_stream(&rom).unwrap();
    assert_eq!(decoded_fields, compiled.fields);
    assert_eq!(decoded_loop, compiled.loop_field);
    assert_eq!(gb_rom::read_fields(&rom).unwrap(), compiled.fields);

    // Explicit CGB profile override sets $0143 = $80 and updates checksums.
    let cgb_rom = rom::export(&fixture, 0, Some(RenderProfile::GbCgb)).unwrap();
    assert_eq!(cgb_rom[0x0143], 0x80);
    assert_eq!(cgb_rom[0x014D], gb_rom::header_checksum(&cgb_rom));
    assert_eq!(
        u16::from_be_bytes([cgb_rom[0x014E], cgb_rom[0x014F]]),
        gb_rom::global_checksum(&cgb_rom)
    );

    // Looping song with > 140 idle fields exercises IDLE_MAX (0x7D) chunking and loop JUMP.
    let mut idle_rows = vec![Row::default(); 20];
    idle_rows[0] = row(Note::Pitch(A4), Some(0), None, None);
    idle_rows[19] = row(Note::Empty, None, None, Some((0xB, 0)));
    let looping = song(
        RenderProfile::GbDmg,
        8,
        BTreeMap::from([(Id(0), gb_patch(2, 12))]),
        [
            idle_rows,
            vec![Row::default(); 20],
            vec![Row::default(); 20],
            vec![Row::default(); 20],
        ],
    );
    let compiled_loop = gb::compile(&looping, 0, compiler::Options::default()).unwrap();
    assert!(compiled_loop.loop_field.is_some());
    assert!(compiled_loop.fields.len() > 140);
    let loop_rom = rom::export(&looping, 0, None).unwrap();
    let (fields, loop_field) = gb_rom::read_stream(&loop_rom).unwrap();
    assert_eq!(fields, compiled_loop.fields);
    assert_eq!(loop_field, compiled_loop.loop_field);
}

#[test]
fn rom_export_scales_to_mbc1_and_reports_typed_region_and_package_errors() {
    let fixture = format::read_song(include_str!("fixtures/gb.topsong")).unwrap();
    assert!(matches!(
        rom::export(&fixture, 0, Some(RenderProfile::Pal)),
        Err(rom::Error::GbRegion)
    ));
    assert!(matches!(
        rom::package::export(&fixture, 0, None, compiler::Options::default()),
        Err(rom::Error::GbPackage)
    ));

    // Build a dense 4-channel arpeggiated song whose stream exceeds one 16 KiB ROMX bank,
    // forcing MBC1 multi-bank packing (64 KiB, cart type $01, ROM size code $01).
    let wave_a = GB_DEFAULT_WAVE;
    let mut wave_b = GB_DEFAULT_WAVE;
    wave_b.reverse();
    let instruments = BTreeMap::from([
        (Id(0), gb_patch(2, 14)),
        (Id(1), gb_wave_patch(14, wave_a)),
        (Id(2), gb_wave_patch(14, wave_b)),
    ]);
    let rows_per_pat = 128usize;
    let mut orders = Vec::new();
    let mut patterns: Vec<BTreeMap<Id, Vec<Row>>> = vec![BTreeMap::new(); 4];
    for pat in 0u8..12 {
        orders.push(vec![Id(pat); 4]);
        let mut ch0 = Vec::with_capacity(rows_per_pat);
        let mut ch2 = Vec::with_capacity(rows_per_pat);
        for r in 0..rows_per_pat {
            let note = 48 + u8::try_from((usize::from(pat) * 3 + r) % 24).unwrap();
            ch0.push(row(Note::Pitch(note), Some(0), None, None));
            let wave_id = if r % 2 == 0 { 1 } else { 2 };
            ch2.push(row(Note::Pitch(note - 12), Some(wave_id), None, None));
        }
        patterns[0].insert(Id(pat), ch0);
        patterns[1].insert(Id(pat), vec![Row::default(); rows_per_pat]);
        patterns[2].insert(Id(pat), ch2);
        patterns[3].insert(Id(pat), vec![Row::default(); rows_per_pat]);
    }
    let big = Song {
        version: SCHEMA,
        engine: ENGINE,
        render_profile: RenderProfile::GbCgb,
        target: System::Gb,
        expansion: Expansion::None,
        pwm_rate: None,
        instruments,
        samples: BTreeMap::new(),
        subsongs: vec![Subsong {
            speed: 1,
            grooves: BTreeMap::new(),
            orders,
            patterns,
        }],
        ext: toml::Table::new(),
    };
    let compiled = gb::compile(&big, 0, compiler::Options::default()).unwrap();
    let mbc1_rom = rom::export(&big, 0, None).unwrap();
    assert!(mbc1_rom.len() >= 4 * gb_rom::BANK);
    assert_eq!(mbc1_rom[0x0147], 0x01); // MBC1
    assert!(mbc1_rom[0x0148] >= 0x01); // >= 64 KiB
    assert_eq!(mbc1_rom[0x014D], gb_rom::header_checksum(&mbc1_rom));
    assert_eq!(
        u16::from_be_bytes([mbc1_rom[0x014E], mbc1_rom[0x014F]]),
        gb_rom::global_checksum(&mbc1_rom)
    );
    let (decoded, loop_field) = gb_rom::read_stream(&mbc1_rom).unwrap();
    assert_eq!(decoded, compiled.fields);
    assert_eq!(loop_field, compiled.loop_field);
}

#[test]
fn vgm_export_midi_round_trip_and_schema_9_migration_work() {
    let fixture = format::read_song(include_str!("fixtures/gb.topsong")).unwrap();
    assert_eq!(fixture.version, SCHEMA);

    // VGM 1.71 export carries the 4,194,304 Hz DMG clock at $80 and 0xB3 register writes.
    let vgm_bytes = vgm::export(&fixture, 0, vgm::Format::Vgm).unwrap();
    assert_eq!(&vgm_bytes[..4], b"Vgm ");
    assert_eq!(
        u32::from_le_bytes(vgm_bytes[0x80..0x84].try_into().unwrap()),
        4_194_304
    );
    let data_offset = 0x34
        + usize::try_from(u32::from_le_bytes(
            vgm_bytes[0x34..0x38].try_into().unwrap(),
        ))
        .unwrap();
    assert_eq!(data_offset, 0x84);
    assert!(vgm_bytes[data_offset..].contains(&0xB3));

    // MIDI export -> import round-trips cleanly onto System::Gb.
    let smf = midi::export_smf(&fixture, 0, midi::ExportOptions::default()).unwrap();
    let imported = midi::import_smf(
        &smf,
        ImportOptions {
            target: System::Gb,
            render_profile: RenderProfile::GbDmg,
            ..ImportOptions::default()
        },
    )
    .unwrap();
    assert_eq!(imported.song.target, System::Gb);
    assert_eq!(imported.song.render_profile, RenderProfile::GbDmg);
    assert!(imported.report.notes_imported > 0);
    assert!(gb::compile(&imported.song, 0, compiler::Options::default()).is_ok());

    // Schema 9 rejects Game Boy songs declared at schema 8.
    let text = include_str!("fixtures/gb.topsong");
    let downgraded = text.replace("version = 9", "version = 8");
    assert!(format::read_song(&downgraded).is_err());

    // Older fixtures (including v8 Lynx and v6 NGP) still migrate cleanly to the current schema.
    let migrated_lynx = format::read_song(include_str!("fixtures/lynx.topsong")).unwrap();
    assert_eq!(migrated_lynx.version, SCHEMA);
    let migrated = format::read_song(include_str!("fixtures/ngp.topsong")).unwrap();
    assert_eq!(migrated.version, SCHEMA);
}
