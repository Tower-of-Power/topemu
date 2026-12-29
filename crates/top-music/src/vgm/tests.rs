// SPDX-License-Identifier: MPL-2.0
use std::io::Read as _;

use flate2::read::GzDecoder;

use super::*;

const GROOVE: &str = include_str!("../../tests/fixtures/groove.topsong");
const DAC: &str = include_str!("../../tests/fixtures/dac.topsong");

#[derive(Debug)]
struct Decoded {
    projection: Projection,
    psg_clock: u32,
    ym_clock: u32,
    psg_config: [u8; 4],
    gd3: Vec<String>,
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

// Test reader for the emitted subset. The command cursor and elapsed waits
// independently check the writer's file offsets and declared sample counts.
fn check_header(bytes: &[u8]) {
    assert_eq!(&bytes[..4], b"Vgm ");
    assert_eq!(read_u32(bytes, 4) as usize + 4, bytes.len());
    assert_eq!(read_u32(bytes, 8), 0x171);
    for offset in [0x10, 0x24, 0x30, 0x38, 0x3c] {
        assert_eq!(
            read_u32(bytes, offset),
            0,
            "unused VGM field at {offset:#x}"
        );
    }
}

fn decode(file: &[u8]) -> Decoded {
    let mut inflated = Vec::new();
    let bytes = if file.starts_with(&[0x1f, 0x8b]) {
        GzDecoder::new(file).read_to_end(&mut inflated).unwrap();
        &inflated
    } else {
        file
    };
    check_header(bytes);
    let data = read_u32(bytes, 0x34) as usize + 0x34;
    let gd3 = read_u32(bytes, 0x14) as usize + 0x14;
    let loop_offset = read_u32(bytes, 0x1c) as usize;
    let mut position = 0_u32;
    let mut operations = Vec::new();
    let mut loop_point = None;
    let mut cursor = data;
    loop {
        assert!(cursor < gd3);
        if loop_offset != 0 && cursor == loop_offset + 0x1c {
            loop_point = Some(LoopPoint {
                operation_index: operations.len(),
                sample: position,
            });
        }
        let opcode = bytes[cursor];
        cursor += 1;
        let operation = match opcode {
            0x50 => {
                let value = bytes[cursor];
                cursor += 1;
                Operation::Psg(value)
            }
            0x52 | 0x53 => {
                let reg = bytes[cursor];
                let value = bytes[cursor + 1];
                cursor += 2;
                let part = if opcode == 0x52 {
                    Opn2Part::A
                } else {
                    Opn2Part::B
                };
                Operation::Ym2612 { part, reg, value }
            }
            0x61 => {
                position += u32::from(u16::from_le_bytes([bytes[cursor], bytes[cursor + 1]]));
                cursor += 2;
                continue;
            }
            0x62 | 0x63 => {
                position += if opcode == 0x62 { 735 } else { 882 };
                continue;
            }
            0x70..=0x7f => {
                position += u32::from(opcode & 0x0f) + 1;
                continue;
            }
            0x66 => break,
            _ => panic!("unexpected VGM command {opcode:02x} at {cursor:#x}"),
        };
        operations.push(TimedOperation {
            sample: position,
            operation,
        });
    }
    assert_eq!(cursor, gd3);
    assert_eq!(read_u32(bytes, 0x18), position);
    assert_eq!(loop_offset != 0, loop_point.is_some());
    assert_eq!(
        read_u32(bytes, 0x20),
        loop_point.map_or(0, |point| position - point.sample)
    );

    assert_eq!(&bytes[gd3..gd3 + 4], b"Gd3 ");
    assert_eq!(read_u32(bytes, gd3 + 4), 0x100);
    let payload = &bytes[gd3 + 12..];
    assert_eq!(read_u32(bytes, gd3 + 8) as usize, payload.len());
    assert_eq!(payload.len() % 2, 0);
    let utf16: Vec<_> = payload
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let fields = utf16
        .strip_suffix(&[0])
        .unwrap()
        .split(|&unit| unit == 0)
        .map(|field| String::from_utf16(field).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(fields.len(), 11);
    Decoded {
        projection: Projection {
            operations,
            total_samples: position,
            loop_point,
        },
        psg_clock: read_u32(bytes, 0x0c),
        ym_clock: read_u32(bytes, 0x2c),
        psg_config: bytes[0x28..0x2c].try_into().unwrap(),
        gd3: fields,
    }
}

#[test]
fn compiled_fixtures_round_trip_vgm_and_vgz() {
    for (input, total, loop_start, psg_clock, ym_clock) in [
        (GROOVE, 20_607, Some(5_888), 3_579_545, 7_670_454),
        (DAC, 9_760, None, 3_546_895, 7_600_489),
    ] {
        let song = crate::format::read_song(&format!(
            "{input}\n[ext.metadata]\ntitle = 'Signal 🎵'\ntitle_ja = '信号'\ngame = 'Fixture'\nauthor = 'Composer'\nnotes = 'Test notes'\n"
        )).unwrap();
        let compiled = compiler::compile(&song, 0, compiler::Options::default()).unwrap();
        let loop_tick = compiled
            .driver
            .loop_tick()
            .map(|field| field as u64 * song.render_profile.field_mclk() * 3);
        let expected = project(
            &compiled.events,
            song.render_profile,
            compiled.driver.end_time(),
            loop_tick,
        )
        .unwrap();
        assert_eq!(expected.total_samples, total);
        assert_eq!(expected.loop_point.map(|point| point.sample), loop_start);
        if compiled.driver.uses_dac() {
            assert!(expected.operations.iter().any(|op| matches!(
                op.operation, Operation::Ym2612 { part: Opn2Part::A, reg: 0x2a, value } if value != 128
            )));
        } else {
            assert!(
                expected
                    .operations
                    .iter()
                    .any(|op| matches!(op.operation, Operation::Psg(_)))
            );
        }

        let vgm = export(&song, 0, Format::Vgm).unwrap();
        let vgz = export(&song, 0, Format::Vgz).unwrap();
        assert!(vgz.starts_with(&[0x1f, 0x8b]));
        let mut inflated = Vec::new();
        GzDecoder::new(vgz.as_slice())
            .read_to_end(&mut inflated)
            .unwrap();
        assert_eq!(inflated, vgm);
        let notes = format!(
            "Test notes\nrender_profile={}\nengine=1",
            song.render_profile.as_str()
        );
        for bytes in [&vgm, &vgz] {
            let actual = decode(bytes);
            assert_eq!(actual.projection, expected);
            assert_eq!((actual.psg_clock, actual.ym_clock), (psg_clock, ym_clock));
            assert_eq!(actual.psg_config, [9, 0, 16, 6]);
            assert_eq!(
                actual.gd3,
                [
                    "Signal 🎵",
                    "信号",
                    "Fixture",
                    "",
                    "Sega Mega Drive / Genesis",
                    "セガ メガドライブ",
                    "Composer",
                    "",
                    "",
                    "",
                    &notes
                ]
            );
        }
    }
}

fn strobe(tick: u64, seq: u64, write: MdWrite) -> TimedWrite {
    TimedWrite { tick, seq, write }
}

#[test]
fn loop_boundary_preserves_order_at_a_sample_tie() {
    let song = crate::format::read_song(GROOVE).unwrap();
    let log = EventLog::new(vec![
        strobe(3_002, 2, MdWrite::PsgWrite { value: 0x90 }),
        strobe(3_001, 1, MdWrite::PsgWrite { value: 0x80 }),
        strobe(
            3_001,
            0,
            MdWrite::Opn2Data {
                part: Opn2Part::A,
                value: 0x54,
            },
        ),
        strobe(
            1_000,
            0,
            MdWrite::Opn2Address {
                part: Opn2Part::B,
                reg: 0x30,
            },
        ),
        strobe(3_003, 0, MdWrite::PsgWrite { value: 0x91 }),
    ])
    .unwrap();
    let projection = project(&log, song.render_profile, 9_132, Some(3_002)).unwrap();
    let actual = decode(&encode(&projection, &song, None, None).unwrap()).projection;
    assert_eq!(
        actual,
        Projection {
            operations: [
                Operation::Ym2612 {
                    part: Opn2Part::B,
                    reg: 0x30,
                    value: 0x54
                },
                Operation::Psg(0x80),
                Operation::Psg(0x90),
                Operation::Psg(0x91)
            ]
            .map(|operation| TimedOperation {
                sample: 1,
                operation
            })
            .to_vec(),
            total_samples: 3,
            loop_point: Some(LoopPoint {
                operation_index: 2,
                sample: 1
            }),
        }
    );
    let hz = ticks_per_second(false);
    assert_eq!(sample(9_131, hz).unwrap(), 2);
    assert_eq!(sample(1, 88_200).unwrap(), 1);
    assert!(matches!(
        project(
            &EventLog::default(),
            song.render_profile,
            3_003,
            Some(3_002)
        ),
        Err(Error::Loop)
    ));
}

#[test]
fn silent_loop_and_split_waits_round_trip() {
    let song = crate::format::read_song(GROOVE).unwrap();
    let hz = ticks_per_second(false);
    let projection = project(
        &EventLog::default(),
        song.render_profile,
        hz * 4,
        Some(hz * 2),
    )
    .unwrap();
    let actual = decode(&encode(&projection, &song, None, None).unwrap()).projection;
    assert_eq!(actual.total_samples, 176_400);
    assert_eq!(
        actual.loop_point,
        Some(LoopPoint {
            operation_index: 0,
            sample: 88_200
        })
    );
    assert!(actual.operations.is_empty());
}

#[test]
fn unsupported_latch_traces_have_strobe_diagnostics() {
    let profile = RenderProfile::Ntsc;
    let a = Opn2Part::A;
    let data = MdWrite::Opn2Data {
        part: a,
        value: 0x80,
    };
    let address = |reg| MdWrite::Opn2Address { part: a, reg };
    for (events, loop_tick, expected) in [
        (vec![strobe(1_000, 7, data)], None, "without an address"),
        (
            vec![
                strobe(0, 0, address(0x30)),
                strobe(500, 0, data),
                strobe(501, 0, address(0x31)),
            ],
            None,
            "interfere",
        ),
        (
            vec![
                strobe(0, 0, address(0x2a)),
                strobe(5_000, 0, data),
                strobe(6_000, 0, address(0x30)),
            ],
            Some(4_000),
            "selection changes on replay",
        ),
    ] {
        let log = EventLog::new(events).unwrap();
        let error = project(&log, profile, 20_000, loop_tick).unwrap_err();
        assert!(matches!(error, Error::Unsupported { reason, .. } if reason.contains(expected)));
        assert!(error.to_string().contains("sequence"));
    }
}

#[test]
fn psg_note_and_release_export_the_expected_operations() {
    use crate::{Id, Instrument, Note, Row};

    let mut song = crate::format::read_song(GROOVE).unwrap();
    let Instrument::Psg(instrument) = song.instruments.get_mut(&Id(2)).unwrap() else {
        panic!("fixture instrument 02 must be PSG");
    };
    instrument.macros.clear();
    let sub = &mut song.subsongs[0];
    sub.speed = 1;
    sub.orders = vec![vec![Id(0); crate::CHANNELS]];
    sub.patterns = vec![[(Id(0), vec![Row::default(); 2])].into(); crate::CHANNELS];
    let rows = sub.patterns[6].get_mut(&Id(0)).unwrap();
    rows[0].note = Note::Pitch(57);
    rows[0].instrument = Some(Id(2));
    rows[1].note = Note::Off;
    let actual = decode(&export(&song, 0, Format::Vgm).unwrap()).projection;
    // A-4 rounds to period 254. Each PSG byte occupies a separate driver slot.
    let operations =
        [(2, 0x8e), (3, 0x0f), (5, 0x93), (738, 0x9f)].map(|(sample, value)| TimedOperation {
            sample,
            operation: Operation::Psg(value),
        });
    assert_eq!(actual.operations, operations);
    assert_eq!(actual.total_samples, 1472);
    assert_eq!(actual.loop_point, None);
}

#[test]
fn ym2610_capture_encodes_adpcm_a_and_adpcm_b_data_blocks_and_vgz() {
    let adpcm_a = [0x12u8, 0x34, 0x56, 0x78];
    let adpcm_b = [0x9au8, 0xbc, 0xde, 0xf0, 0x11];
    let writes = [
        Ym2610CaptureWrite {
            tick: 0,
            bank: OpnbBank::A,
            reg: 0x11,
            value: 0xc0,
        },
        Ym2610CaptureWrite {
            tick: 1_536_000_000 / 60,
            bank: OpnbBank::B,
            reg: 0x00,
            value: 0x01,
        },
        Ym2610CaptureWrite {
            tick: 1_536_000_000 / 30,
            bank: OpnbBank::A,
            reg: 0x10,
            value: 0x80,
        },
    ];
    let capture = Ym2610Capture {
        tick_hz: 1_536_000_000,
        chip_hz: 8_000_000,
        duration_ticks: 1_536_000_000 / 20,
        writes: &writes,
        adpcm_a: &adpcm_a,
        adpcm_b: &adpcm_b,
        system: "SNK Neo Geo MVS",
        system_ja: "",
        title: "Sound test",
        notes: "captured",
    };
    let vgm = encode_ym2610_capture(&capture, Format::Vgm).unwrap();
    check_header(&vgm);
    assert_eq!(read_u32(&vgm, 0x4c), 8_000_000);
    assert_eq!(read_u32(&vgm, 0x18), 2_205); // 44100 / 20
    assert_eq!(capture.total_samples().unwrap(), 2_205);
    assert_eq!(read_u32(&vgm, 0x34), 0x50 - 0x34);

    let a_len = u32::try_from(adpcm_a.len()).unwrap();
    let b_len = u32::try_from(adpcm_b.len()).unwrap();

    // Data stream starts at $50 with ADPCM-A ($82) then ADPCM-B ($83).
    let mut cursor = 0x50;
    assert_eq!(&vgm[cursor..cursor + 3], &[0x67, 0x66, 0x82]);
    assert_eq!(read_u32(&vgm, cursor + 3), 8 + a_len);
    assert_eq!(read_u32(&vgm, cursor + 7), a_len);
    assert_eq!(read_u32(&vgm, cursor + 11), 0);
    assert_eq!(&vgm[cursor + 15..cursor + 15 + adpcm_a.len()], &adpcm_a);
    cursor += 15 + adpcm_a.len();

    assert_eq!(&vgm[cursor..cursor + 3], &[0x67, 0x66, 0x83]);
    assert_eq!(read_u32(&vgm, cursor + 3), 8 + b_len);
    assert_eq!(read_u32(&vgm, cursor + 7), b_len);
    assert_eq!(read_u32(&vgm, cursor + 11), 0);
    assert_eq!(&vgm[cursor + 15..cursor + 15 + adpcm_b.len()], &adpcm_b);
    cursor += 15 + adpcm_b.len();

    // First write at sample 0: Bank A $11 = $C0 (opcode $58).
    assert_eq!(&vgm[cursor..cursor + 3], &[0x58, 0x11, 0xc0]);
    cursor += 3;
    // Wait 735 samples (1/60s -> opcode $62), then Bank B $00 = $01 (opcode $59).
    assert_eq!(vgm[cursor], 0x62);
    cursor += 1;
    assert_eq!(&vgm[cursor..cursor + 3], &[0x59, 0x00, 0x01]);
    cursor += 3;
    // Wait 735 samples -> Bank A $10 = $80 (ADPCM-B start).
    assert_eq!(vgm[cursor], 0x62);
    cursor += 1;
    assert_eq!(&vgm[cursor..cursor + 3], &[0x58, 0x10, 0x80]);

    // VGZ round-trips cleanly back to the exact VGM payload.
    let vgz = encode_ym2610_capture(&capture, Format::Vgz).unwrap();
    assert!(vgz.starts_with(&[0x1f, 0x8b]));
    let mut inflated = Vec::new();
    GzDecoder::new(&vgz[..]).read_to_end(&mut inflated).unwrap();
    assert_eq!(inflated, vgm);
}
