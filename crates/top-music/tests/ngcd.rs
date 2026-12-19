// SPDX-License-Identifier: MPL-2.0
//! Neo Geo CD (YM2610/OPNB) schema, compiler, renderer, VGM and MIDI tests.

use std::collections::BTreeMap;
use std::io::Read as _;

use flate2::read::GzDecoder;
use top_music::{
    DacInstrument, Effect, Expansion, FmInstrument, Id, Instrument, MacroTarget, Note, Operator,
    PsgInstrument, RenderProfile, Row, SCHEMA, Sample, Song, Subsong, System,
    compiler::{self, Limit},
    format,
    midi::{self, ExportOptions, ImportOptions},
    render::{Channel, NgcdChannel, Options, Renderer},
    vgm::{self, Format},
};
use top_sound_rig::{
    TimedWrite,
    ngcd::{FIELD_TICKS, NgcdRig, NgcdWrite, OpnbBank, TICKS_PER_SECOND},
};

fn fm_instrument() -> Instrument {
    let operator = |tl: u8| Operator {
        detune: 0,
        multiplier: 1,
        tl,
        rate_scale: 0,
        attack: 31,
        am: false,
        decay: 4,
        sustain_rate: 0,
        sustain_level: 2,
        release: 8,
        ssg_eg: 0,
    };
    Instrument::Fm(FmInstrument {
        algorithm: 7,
        feedback: 0,
        ams: 0,
        fms: 0,
        operators: [operator(127), operator(127), operator(127), operator(12)],
        macros: BTreeMap::new(),
    })
}

fn sample_data() -> Vec<u8> {
    (0..128u32)
        .map(|i| u8::try_from((i * 37 + 11) & 0xff).expect("byte"))
        .collect()
}

fn row(
    note: Note,
    instrument: Option<Id>,
    volume: Option<u8>,
    effects: Vec<Option<Effect>>,
) -> Row {
    Row {
        note,
        instrument,
        volume,
        effects,
    }
}

#[allow(clippy::unnecessary_wraps)]
fn fx(command: u8, value: u8) -> Option<Effect> {
    Some(Effect { command, value })
}

/// A looping 13-channel NGCD song: FM1-4, SSG tone/noise/both, ADPCM-A1-2.
fn ngcd_song() -> Song {
    let mut patterns: Vec<BTreeMap<Id, Vec<Row>>> = (0..13)
        .map(|_| BTreeMap::from([(Id(0), vec![Row::default(); 4])]))
        .collect();
    let mut set = |ch: usize, at: usize, value: Row| {
        patterns[ch].get_mut(&Id(0)).expect("pattern")[at] = value;
    };
    for (ch, pitch) in [(0, 60u8), (1, 67), (2, 72), (3, 55)] {
        set(
            ch,
            0,
            row(Note::Pitch(pitch), Some(Id(0)), Some(40), vec![fx(0x21, 3)]),
        );
        set(ch, 1, row(Note::Off, None, None, vec![None]));
    }
    // Jump back to order 0 on the last row so the subsong loops.
    set(0, 3, row(Note::Empty, None, None, vec![fx(0xB, 0)]));
    set(
        4,
        0,
        row(Note::Pitch(60), Some(Id(1)), Some(6), vec![fx(0x20, 0)]),
    );
    set(4, 1, row(Note::Off, None, None, vec![None]));
    set(
        5,
        0,
        row(
            Note::Pitch(64),
            Some(Id(1)),
            Some(5),
            vec![fx(0x20, 1), fx(0x22, 5)],
        ),
    );
    set(5, 1, row(Note::Off, None, None, vec![None]));
    set(
        6,
        0,
        row(Note::Pitch(67), Some(Id(1)), Some(4), vec![fx(0x20, 2)]),
    );
    set(6, 1, row(Note::Off, None, None, vec![None]));
    set(
        7,
        0,
        row(Note::Pitch(48), Some(Id(2)), Some(10), vec![fx(0x21, 3)]),
    );
    set(7, 1, row(Note::Off, None, None, vec![None]));
    set(8, 0, row(Note::Pitch(48), Some(Id(2)), Some(8), vec![None]));
    set(8, 1, row(Note::Off, None, None, vec![None]));

    Song {
        version: SCHEMA,
        engine: top_music::ENGINE,
        render_profile: RenderProfile::NgcdV1,
        target: System::Ngcd,
        expansion: Expansion::None,
        pwm_rate: None,
        instruments: BTreeMap::from([
            (Id(0), fm_instrument()),
            (
                Id(1),
                Instrument::Psg(PsgInstrument {
                    volume: 12,
                    macros: BTreeMap::new(),
                }),
            ),
            (
                Id(2),
                Instrument::AdpcmA(DacInstrument {
                    sample: Id(0),
                    root_note: 48,
                }),
            ),
        ]),
        samples: BTreeMap::from([(
            Id(0),
            Sample {
                rate: 8000,
                pcm: sample_data(),
                loop_bounds: None,
            },
        )]),
        subsongs: vec![Subsong {
            speed: 4,
            grooves: BTreeMap::new(),
            orders: vec![vec![Id(0); 13]],
            patterns,
        }],
        ext: BTreeMap::new().into_iter().collect(),
    }
}

fn regs(compiled: &compiler::ngcd::CompiledNgcd) -> Vec<(OpnbBank, u8, u8)> {
    let mut out = Vec::new();
    let mut selected = None;
    for event in compiled.events.as_slice() {
        match event.write {
            NgcdWrite::OpnbAddress { bank, reg } => selected = Some((bank, reg)),
            NgcdWrite::OpnbData { bank, value } => {
                let (sel_bank, reg) = selected.take().expect("data without address");
                assert_eq!(sel_bank, bank);
                out.push((bank, reg, value));
            }
            other => panic!("unexpected NGCD write {other:?}"),
        }
    }
    out
}

fn has(regs: &[(OpnbBank, u8, u8)], bank: OpnbBank, reg: u8, value: u8) -> bool {
    regs.contains(&(bank, reg, value))
}

/// The spec's exact YM2610 FM pitch, recomputed from the shared pitch table.
fn expected_fm_pitch(pitch: i32) -> (u8, u8) {
    const RATIO: [u64; 13] = [
        16_777_216, 17_774_841, 18_831_788, 19_951_585, 21_137_968, 22_394_897, 23_726_566,
        25_137_421, 26_632_170, 28_215_802, 29_893_600, 31_671_166, 33_554_432,
    ];
    let octave = pitch.div_euclid(12 * 256);
    let rem = pitch.rem_euclid(12 * 256);
    let n = usize::try_from(rem / 256).expect("octave interval");
    let frac = u64::try_from(rem % 256).expect("fraction");
    let ratio = RATIO[n] + (RATIO[n + 1] - RATIO[n]) * frac / 256;
    let ratio = if octave < 0 {
        ratio >> -octave
    } else {
        ratio << octave
    };
    let hz_q16 = ratio * 440 * 65_536 / (RATIO[9] << 4);
    let block = u128::from(u32::try_from(pitch.div_euclid(12 * 256).clamp(0, 7)).unwrap_or(0));
    let den = (8_056_000u128 << block) * 65_536;
    let fnum = ((u128::from(hz_q16) * 144 * (1u128 << 21) + den / 2) / den).min(2047);
    let packed = (block << 11) | fnum;
    (
        u8::try_from(packed >> 8).expect("high byte"),
        u8::try_from(packed & 0xff).expect("low byte"),
    )
}

#[test]
fn schema_v4_round_trip_and_migrations() {
    let song = ngcd_song();
    format::validate_song(&song).unwrap();
    assert_eq!(song.channel_names().len(), 13);
    assert_eq!(RenderProfile::NgcdV1.field_ticks(), FIELD_TICKS);
    assert_eq!(RenderProfile::NgcdV1.tick_hz(), TICKS_PER_SECOND);
    assert!(RenderProfile::NgcdV1.matches_target(System::Ngcd));
    assert!(!RenderProfile::NgcdV1.matches_target(System::Md));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.topsong");
    format::save_song(&path, &song).unwrap();
    assert_eq!(format::load_song(&path).unwrap(), song);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(&format!("version = {SCHEMA}")), "{text}");
    assert!(text.contains("target = \"ngcd\""), "{text}");
    assert!(text.contains("render_profile = \"ngcd-v1\""), "{text}");
    assert!(text.contains("kind = \"adpcm-a\""), "{text}");
    // The authored schema 4 fixture migrates to the current schema as NGCD.
    let fixture = format::read_song(include_str!("fixtures/ngcd.topsong")).unwrap();
    assert_eq!(fixture.target, System::Ngcd);
    assert_eq!(fixture.version, SCHEMA);

    // NGCD under schema 3 is rejected.
    let downgraded = text.replace(&format!("version = {SCHEMA}"), "version = 3");
    let error = format::read_song(&downgraded).unwrap_err();
    assert!(
        error.to_string().contains("Neo Geo CD requires schema 4"),
        "{error}"
    );

    // Schema 1 and 2 documents migrate forward.
    let groove = format::read_song(include_str!("fixtures/groove.topsong")).unwrap();
    assert_eq!(groove.version, SCHEMA);

    // Schema 3 Mega CD and 32X songs migrate cleanly to the current schema.
    for expansion in [Expansion::MegaCd, Expansion::X32] {
        let mut md = groove.clone();
        md.version = SCHEMA;
        md.expansion = expansion;
        md.pwm_rate = (expansion == Expansion::X32).then_some(22_050);
        let extra = if expansion == Expansion::MegaCd { 8 } else { 2 };
        let instrument = match expansion {
            Expansion::MegaCd => Instrument::Pcm(DacInstrument {
                sample: Id(0),
                root_note: 48,
            }),
            _ => Instrument::Pwm(DacInstrument {
                sample: Id(0),
                root_note: 48,
            }),
        };
        md.instruments.insert(Id(3), instrument);
        md.samples.insert(
            Id(0),
            Sample {
                rate: 22_050,
                pcm: vec![128; 16],
                loop_bounds: None,
            },
        );
        let sub = &mut md.subsongs[0];
        for _ in 10..10 + extra {
            sub.patterns
                .push(BTreeMap::from([(Id(0), vec![Row::default(); 4])]));
        }
        for order in &mut sub.orders {
            order.resize(10 + extra, Id(0));
        }
        format::validate_song(&md).unwrap();
        let path = dir.path().join(format!("md-{expansion:?}.topsong"));
        format::save_song(&path, &md).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let migrated =
            format::read_song(&text.replace(&format!("version = {SCHEMA}"), "version = 3"))
                .unwrap();
        assert_eq!(migrated.version, SCHEMA);
        assert_eq!(migrated.expansion, expansion);
        assert_eq!(migrated, md);
    }

    // Expansions stay MD-only, and NGCD effect ranges are enforced.
    let mut bad = song.clone();
    bad.expansion = Expansion::MegaCd;
    assert!(format::validate_song(&bad).is_err());
    for (channel, command, value) in [(4usize, 0x20, 4u8), (7, 0x10, 0), (0, 0x17, 0), (7, 1, 0)] {
        let mut bad = song.clone();
        bad.subsongs[0].patterns[channel].get_mut(&Id(0)).unwrap()[0].effects =
            vec![fx(command, value)];
        assert!(
            format::validate_song(&bad).is_err(),
            "channel {channel} effect {command:02X}={value} must be rejected"
        );
    }
}

#[test]
fn compiler_projects_fm_ssg_and_adpcm_a_registers() {
    let song = ngcd_song();
    let compiled = compiler::ngcd::compile(&song, 0, compiler::Options::default()).unwrap();
    let regs = regs(&compiled);

    // Init writes.
    assert!(has(&regs, OpnbBank::B, 0x01, 0x3f));
    assert!(has(&regs, OpnbBank::A, 0x07, 0x3f));
    for i in 0..3 {
        assert!(has(&regs, OpnbBank::A, 0x08 + i, 0));
    }

    // FM1..FM4 key codes and suffixes 1/2 only (never 0 or 3).
    for key in [0xf1, 0xf2, 0xf5, 0xf6] {
        assert!(has(&regs, OpnbBank::A, 0x28, key), "key {key:02X}");
    }
    for (bank, reg, _) in &regs {
        if *reg >= 0x30 {
            assert!(
                matches!(reg & 3, 1 | 2),
                "FM register {reg:02X} on {bank:?} uses an ignored suffix"
            );
        }
        // ADPCM-B does not exist on NGCD.
        assert!(
            !(*bank == OpnbBank::A && (0x10..=0x1b).contains(reg)),
            "ADPCM-B register {reg:02X}"
        );
    }
    // Exact FM1 pitch for C-4 (60) in bank A suffix 1.
    let (high, low) = expected_fm_pitch(60 * 256);
    assert!(has(&regs, OpnbBank::A, 0xa5, high), "FM1 pitch high");
    assert!(has(&regs, OpnbBank::A, 0xa1, low), "FM1 pitch low");
    // FM3 lives in bank B suffix 1.
    assert!(regs.iter().any(|&(b, r, _)| b == OpnbBank::B && r == 0xa5));

    // SSG: shared noise period from 0x22, tone-only/noise/both mixer mask.
    assert!(has(&regs, OpnbBank::A, 0x06, 5));
    assert!(has(&regs, OpnbBank::A, 0x07, 0x0a), "SSG mixer mask");
    assert!(has(&regs, OpnbBank::A, 0x08, 6), "SSG1 volume");
    assert!(regs.iter().any(|&(b, r, _)| b == OpnbBank::A && r == 0x00));
    assert!(regs.iter().any(|&(b, r, _)| b == OpnbBank::A && r == 0x01));

    // ADPCM-A1/A2 on bank B: level/pan, start/end pages, key on/off.
    assert!(!compiled.pcm.is_empty());
    assert_eq!(compiled.pcm.len() % 256, 0);
    assert!(
        has(&regs, OpnbBank::B, 0x08, 0xc0 | 0x0a),
        "ADPCM-A1 level/pan"
    );
    assert!(
        has(&regs, OpnbBank::B, 0x09, 0xc0 | 0x08),
        "ADPCM-A2 level/pan"
    );
    assert!(has(&regs, OpnbBank::B, 0x10, 0), "ADPCM-A1 start low");
    assert!(has(&regs, OpnbBank::B, 0x18, 0), "ADPCM-A1 start high");
    assert!(has(&regs, OpnbBank::B, 0x20, 0), "ADPCM-A1 end low");
    assert!(has(&regs, OpnbBank::B, 0x28, 0), "ADPCM-A1 end high");
    assert!(has(&regs, OpnbBank::B, 0x00, 0x01), "ADPCM-A1 key on");
    assert!(has(&regs, OpnbBank::B, 0x00, 0x02), "ADPCM-A2 key on");
    assert!(has(&regs, OpnbBank::B, 0x00, 0x81), "ADPCM-A1 key off");

    // Every strobe fits strictly inside its field, and the song loops.
    let end = compiled.end_time();
    assert!(
        compiled
            .events
            .as_slice()
            .iter()
            .all(|event| event.tick < end)
    );
    assert!(compiled.loop_field.is_some(), "looping subsong loop point");
    assert!(compiled.loop_time().is_some_and(|t| t < end));
}

#[test]
fn compiler_reports_pcm_ram_overflow() {
    let mut song = ngcd_song();
    song.samples.get_mut(&Id(0)).expect("sample").pcm = vec![200; 200_000];
    song.samples.get_mut(&Id(0)).expect("sample").rate = 1000;
    let error = compiler::ngcd::compile(&song, 0, compiler::Options::default()).unwrap_err();
    assert!(
        matches!(
            error,
            compiler::Error::Budget {
                limit: Limit::PcmRam,
                available: 4096,
                ..
            }
        ),
        "{error}"
    );
}

#[test]
fn render_matches_direct_rig_and_stems() {
    let song = ngcd_song();
    let renderer = Renderer::new(&song, 0, Options::default()).unwrap();
    let mix = renderer.render_source(None).unwrap();
    assert!(mix.iter().any(|frame| *frame != [0, 0]));

    let compiled = compiler::ngcd::compile(&song, 0, compiler::Options::default()).unwrap();
    let mut rig = NgcdRig::new(&compiled.events, &compiled.pcm);
    let mut direct = Vec::new();
    rig.render_until(compiled.end_time(), |_, frame| direct.push(frame));
    assert_eq!(direct.len(), mix.len(), "direct rig frame count");
    assert_eq!(direct, mix, "renderer must match the direct NgcdRig");

    let played = [
        NgcdChannel::Fm(0),
        NgcdChannel::Fm(1),
        NgcdChannel::Fm(2),
        NgcdChannel::Fm(3),
        NgcdChannel::Ssg(0),
        NgcdChannel::Ssg(1),
        NgcdChannel::Ssg(2),
        NgcdChannel::AdpcmA(0),
        NgcdChannel::AdpcmA(1),
    ];
    let mut stems = Vec::new();
    for channel in played {
        let stem = renderer
            .render_source(Some(Channel::Ngcd(channel)))
            .unwrap();
        assert!(
            stem.iter().any(|frame| *frame != [0, 0]),
            "{channel:?} stem must sound"
        );
        stems.push(stem);
    }
    for index in 2..6u8 {
        let stem = renderer
            .render_source(Some(Channel::Ngcd(NgcdChannel::AdpcmA(index))))
            .unwrap();
        assert!(
            stem.iter().all(|frame| *frame == [0, 0]),
            "unplayed ADPCM-A{index} stem must be silent"
        );
        stems.push(stem);
    }
    // A stem from another board is rejected.
    assert!(
        renderer
            .render_source(Some(Channel::Md(top_music::render::MdChannel::Fm1)))
            .is_err()
    );

    let mut max_diff = 0i32;
    for (index, frame) in mix.iter().enumerate() {
        for sample in 0..2 {
            let sum: i32 = stems
                .iter()
                .map(|stem| i32::from(stem[index][sample]))
                .sum();
            max_diff = max_diff.max((sum - i32::from(frame[sample])).abs());
        }
    }
    assert!(
        max_diff <= 16,
        "stem sum differs from mix by {max_diff} (board mixer truncation tolerance)"
    );
}

struct ParsedVgm {
    ops: Vec<(u32, OpnbBank, u8, u8)>,
    pcm: Vec<u8>,
    total: u32,
    loop_samples: u32,
    loop_index: usize,
    system: String,
    system_ja: String,
}

fn parse_vgm(bytes: &[u8]) -> ParsedVgm {
    assert_eq!(&bytes[0..4], b"Vgm ");
    let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    assert_eq!(u32_at(0x08), 0x171);
    let total = u32_at(0x18);
    let loop_offset = u32_at(0x1c);
    let loop_pos = if loop_offset == 0 {
        usize::MAX
    } else {
        0x1c + loop_offset as usize
    };
    let mut pos = 0x34 + u32_at(0x34) as usize;
    let mut sample = 0u32;
    let mut ops = Vec::new();
    let mut pcm = Vec::new();
    let mut loop_index = usize::MAX;
    let mut loop_sample = 0u32;
    loop {
        if pos == loop_pos {
            loop_index = ops.len();
            loop_sample = sample;
        }
        match bytes[pos] {
            0x66 => break,
            0x67 => {
                assert_eq!(bytes[pos + 1], 0x66);
                let kind = bytes[pos + 2];
                let len = u32_at(pos + 3) as usize;
                if kind == 0x82 {
                    let image = u32_at(pos + 7) as usize;
                    let start = u32_at(pos + 11) as usize;
                    assert_eq!(start, 0);
                    assert_eq!(len, image + 8);
                    pcm = bytes[pos + 15..pos + 15 + image].to_vec();
                }
                pos += 7 + len;
            }
            0x58 | 0x59 => {
                let bank = if bytes[pos] == 0x58 {
                    OpnbBank::A
                } else {
                    OpnbBank::B
                };
                ops.push((sample, bank, bytes[pos + 1], bytes[pos + 2]));
                pos += 3;
            }
            0x61 => {
                sample += u32::from(u16::from_le_bytes([bytes[pos + 1], bytes[pos + 2]]));
                pos += 3;
            }
            0x62 => {
                sample += 735;
                pos += 1;
            }
            0x63 => {
                sample += 882;
                pos += 1;
            }
            0x70..=0x7f => {
                sample += u32::from(bytes[pos] - 0x6f);
                pos += 1;
            }
            other => panic!("unexpected VGM command {other:02X} at {pos}"),
        }
    }
    assert_eq!(sample, total, "parsed waits must reach total samples");
    pos += 1;
    assert_eq!(&bytes[pos..pos + 4], b"Gd3 ");
    let gd3_len = u32_at(pos + 8) as usize;
    let mut cursor = pos + 12;
    let mut fields = Vec::new();
    for _ in 0..11 {
        let mut units = Vec::new();
        loop {
            let unit = u16::from_le_bytes([bytes[cursor], bytes[cursor + 1]]);
            cursor += 2;
            if unit == 0 {
                break;
            }
            units.push(unit);
        }
        fields.push(String::from_utf16_lossy(&units));
    }
    assert_eq!(cursor, pos + 12 + gd3_len);
    ParsedVgm {
        ops,
        pcm,
        total,
        loop_samples: if loop_index == usize::MAX {
            0
        } else {
            total - loop_sample
        },
        loop_index,
        system: fields[4].clone(),
        system_ja: fields[5].clone(),
    }
}

#[test]
fn vgm_l1_header_data_block_and_replay() {
    let song = ngcd_song();
    let compiled = compiler::ngcd::compile(&song, 0, compiler::Options::default()).unwrap();
    let projection = vgm::project_ngcd(
        &compiled.events,
        compiled.profile,
        compiled.end_time(),
        compiled.loop_time(),
    )
    .unwrap();
    let bytes = vgm::export(&song, 0, Format::Vgm).unwrap();
    let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    assert_eq!(u32_at(0x34), 0x1c, "0x50 header data offset");
    assert_eq!(u32_at(0x4c), 8_056_000);
    assert_eq!(u32_at(0x4c) & 0x8000_0000, 0);
    assert_eq!(u32_at(0x0c), 0);
    assert_eq!(u32_at(0x10), 0);
    assert_eq!(&bytes[0x28..0x30], &[0; 8]);
    assert_eq!(&bytes[0x50..0x53], &[0x67, 0x66, 0x82]);
    assert!(bytes.windows(3).any(|w| w == [0x58, 0x28, 0xf1]));
    assert!(bytes.windows(2).any(|w| w == [0x59, 0x00]));

    let parsed = parse_vgm(&bytes);
    assert_eq!(parsed.pcm, compiled.pcm);
    assert_eq!(parsed.total, projection.total_samples);
    assert_eq!(u32_at(0x18), parsed.total);
    let point = projection.loop_point.expect("loop point");
    assert_eq!(parsed.loop_samples, parsed.total - point.sample);
    assert_eq!(u32_at(0x20), parsed.loop_samples);
    assert_eq!(parsed.loop_index, point.operation_index);
    assert_eq!(parsed.system, "SNK Neo Geo CD");
    assert_eq!(parsed.system_ja, "ネオジオCD");
    let expected_ops: Vec<(u32, OpnbBank, u8, u8)> = projection
        .operations
        .iter()
        .map(|op| match op.operation {
            vgm::Operation::Ym2610 { bank, reg, value } => (op.sample, bank, reg, value),
            other => panic!("unexpected projection operation {other:?}"),
        })
        .collect();
    assert_eq!(parsed.ops, expected_ops);

    // VGZ is the gzip of the same VGM bytes.
    let vgz = vgm::export(&song, 0, Format::Vgz).unwrap();
    let mut inflated = Vec::new();
    GzDecoder::new(&vgz[..]).read_to_end(&mut inflated).unwrap();
    assert_eq!(inflated, bytes);

    // Replay the parsed writes and 0x82 PCM image through NgcdRig: the
    // quantized replay must be audible and match the song's energy.
    let mut events = Vec::new();
    for (index, (sample, bank, reg, value)) in parsed.ops.iter().enumerate() {
        let tick = u64::from(*sample) * TICKS_PER_SECOND / 44_100;
        events.push(TimedWrite {
            tick,
            seq: u64::try_from(index * 2).expect("seq"),
            write: NgcdWrite::OpnbAddress {
                bank: *bank,
                reg: *reg,
            },
        });
        events.push(TimedWrite {
            tick: tick + 1,
            seq: u64::try_from(index * 2 + 1).expect("seq"),
            write: NgcdWrite::OpnbData {
                bank: *bank,
                value: *value,
            },
        });
    }
    let log = top_sound_rig::EventLog::new(events).unwrap();
    let end_tick = u64::from(parsed.total) * TICKS_PER_SECOND / 44_100;
    let mut replay = NgcdRig::new(&log, &parsed.pcm);
    let mut frames = Vec::new();
    replay.render_until(end_tick, |_, frame| frames.push(frame));
    let peak = |frames: &[top_music::render::Frame]| {
        frames
            .iter()
            .flat_map(|frame| frame.iter().map(|s| i32::from(*s).abs()))
            .max()
            .unwrap_or(0)
    };
    let mut direct_rig = NgcdRig::new(&compiled.events, &compiled.pcm);
    let mut direct = Vec::new();
    direct_rig.render_until(compiled.end_time(), |_, frame| direct.push(frame));
    assert!(
        frames.iter().any(|frame| *frame != [0, 0]),
        "VGM replay must be audible"
    );
    assert!(
        peak(&frames) * 2 > peak(&direct) && peak(&direct) * 2 > peak(&frames),
        "VGM replay peak {} vs direct {}",
        peak(&frames),
        peak(&direct)
    );
}

#[test]
fn midi_export_and_import_round_trip() {
    let song = ngcd_song();
    let bytes = midi::export_smf(&song, 0, ExportOptions::default()).unwrap();
    assert!(bytes.starts_with(b"MThd"));
    let imported = midi::import_smf(
        &bytes,
        ImportOptions {
            target: System::Ngcd,
            render_profile: RenderProfile::NgcdV1,
            speed: 4,
            rows_per_pattern: 64,
            quantize_delays: false,
        },
    )
    .unwrap();
    assert_eq!(imported.song.target, System::Ngcd);
    assert_eq!(imported.song.render_profile, RenderProfile::NgcdV1);
    assert!(imported.report.notes_imported > 0, "{:?}", imported.report);
    assert!(
        imported
            .song
            .instruments
            .values()
            .any(|i| matches!(i, Instrument::Fm(_)))
    );
    assert!(
        imported
            .song
            .instruments
            .values()
            .any(|i| matches!(i, Instrument::Psg(_)))
    );
    assert!(
        imported
            .song
            .instruments
            .values()
            .all(|i| !matches!(i, Instrument::AdpcmA(_)))
    );
    assert!(imported.song.samples.is_empty());
    // The imported song re-exports and compiles cleanly.
    midi::export_smf(&imported.song, 0, ExportOptions::default()).unwrap();
    compiler::ngcd::compile(&imported.song, 0, compiler::Options::default()).unwrap();
}

#[test]
fn macro_targets_are_accepted_on_ngcd_instruments() {
    // A noise macro on the PSG instrument validates and compiles; the
    // ADPCM-A instrument carries no macros.
    let mut song = ngcd_song();
    if let Instrument::Psg(psg) = song.instruments.get_mut(&Id(1)).expect("psg") {
        psg.macros.insert(
            MacroTarget::Noise,
            top_music::Macro {
                values: vec![3],
                loop_start: None,
            },
        );
    }
    format::validate_song(&song).unwrap();
    compiler::ngcd::compile(&song, 0, compiler::Options::default()).unwrap();
}

#[test]
fn compiler_packs_only_subsong_referenced_adpcm_samples() {
    let mut song = ngcd_song();
    song.samples.insert(
        Id(1),
        Sample {
            rate: 1000,
            pcm: vec![200; 200_000],
            loop_bounds: None,
        },
    );
    song.instruments.insert(
        Id(3),
        Instrument::AdpcmA(DacInstrument {
            sample: Id(1),
            root_note: 48,
        }),
    );
    let compiled = compiler::ngcd::compile(&song, 0, compiler::Options::default()).unwrap();
    assert!(compiled.pcm.len() <= top_music::adpcm_a::MAX_BYTES);
}
