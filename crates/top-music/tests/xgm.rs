// SPDX-License-Identifier: MPL-2.0
//! Structural round-trip tests for the data-only XGM/XGM2 exporters.
//!
//! The decoders below are independent verification parsers written for
//! these tests: they check every header field, the sample tables, the
//! GD3 block and frame-by-frame command equivalence against
//! `compiler::compile`. Fixtures are the repository's authored synthetic
//! songs plus songs built in code here.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read as _,
};

use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use top_music::{
    Effect, FmInstrument, Id, Instrument, Note, Operator, PsgInstrument, RenderProfile, Row,
    Sample, Song, Subsong,
    compiler::{self},
    driver::{Tick, Write},
    format::read_song,
    xgm::{self, Format as XgmFormat},
};
use top_sound_rig::Opn2Part;

const GROOVE: &str = include_str!("fixtures/groove.topsong");
const DAC: &str = include_str!("fixtures/dac.topsong");

fn groove() -> Song {
    read_song(GROOVE).unwrap()
}

fn dac_song() -> Song {
    read_song(DAC).unwrap()
}

fn short_one_shot_dac() -> Song {
    let mut song = dac_song();
    song.samples.get_mut(&Id(0)).unwrap().loop_bounds = None;
    song
}

fn one_shot_dac() -> Song {
    let mut song = short_one_shot_dac();
    let sample = song.samples.get_mut(&Id(0)).unwrap();
    sample.pcm = (0..4_000)
        .map(|i| u8::try_from((i * 17 + 0x40) & 0xff).unwrap())
        .collect();
    song.subsongs[0].patterns[5].get_mut(&Id(0)).unwrap()[1].volume = None;
    song
}

#[derive(Clone, Debug, Default, PartialEq)]
struct ExpectedFrame {
    psg: Vec<u8>,
    key_a: Vec<u8>,
    fm_a: Vec<(u8, u8)>,
    fm_b: Vec<(u8, u8)>,
    fm_all: Vec<(Opn2Part, u8, u8)>,
}

fn expected_frames(song: &Song) -> (Vec<ExpectedFrame>, Option<usize>, bool, usize) {
    let compiled = compiler::compile(song, 0, compiler::Options::default()).unwrap();
    let uses_dac = compiled.driver.uses_dac();
    let loop_tick = compiled.driver.loop_tick();
    let mut frames = Vec::new();
    for tick in compiled.driver.ticks() {
        let mut writes: Vec<Write> = Vec::new();
        match tick {
            Tick::Plain(plain) => writes.extend(plain.iter().copied()),
            Tick::Dac(slots) => writes.extend(slots.iter().map(|slot| slot.companion)),
        }
        let mut frame = ExpectedFrame::default();
        for write in writes {
            match write {
                Write::Idle => {}
                Write::Psg(byte) => frame.psg.push(byte),
                Write::Fm { part, reg, value } => {
                    if uses_dac && part == Opn2Part::A && matches!(reg, 0x2a | 0x2b) {
                        continue;
                    }
                    frame.fm_all.push((part, reg, value));
                    if part == Opn2Part::A && reg == 0x28 {
                        frame.key_a.push(value);
                    } else if part == Opn2Part::A {
                        frame.fm_a.push((reg, value));
                    } else {
                        frame.fm_b.push((reg, value));
                    }
                }
            }
        }
        frames.push(frame);
    }
    let count = frames.len();
    (frames, loop_tick, uses_dac, count)
}

fn parse_gd3(bytes: &[u8]) -> Vec<String> {
    assert_eq!(&bytes[..4], b"Gd3 ");
    assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 0x100);
    let len = usize::try_from(u32::from_le_bytes(bytes[8..12].try_into().unwrap())).unwrap();
    assert_eq!(bytes.len(), 12 + len, "GD3 block ends the file");
    let payload = &bytes[12..];
    let units: Vec<u16> = payload
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes(pair.try_into().unwrap()))
        .collect();
    let mut fields = Vec::new();
    let mut start = 0;
    for (index, unit) in units.iter().enumerate() {
        if *unit == 0 {
            fields.push(String::from_utf16(&units[start..index]).unwrap());
            start = index + 1;
        }
    }
    assert_eq!(start, units.len(), "GD3 payload has no trailing units");
    assert_eq!(fields.len(), 11);
    fields
}

fn le24(bytes: &[u8]) -> usize {
    usize::from(bytes[0]) | usize::from(bytes[1]) << 8 | usize::from(bytes[2]) << 16
}

#[derive(Clone, Debug, Default, PartialEq)]
struct DecodedFrame {
    psg: Vec<u8>,
    key_a: Vec<u8>,
    fm_a: Vec<(u8, u8)>,
    fm_b: Vec<(u8, u8)>,
    pcm: Vec<u8>,
}

struct Xgm1 {
    flags: u8,
    table: Vec<(u16, u16)>,
    sample_data: Vec<u8>,
    frames: Vec<DecodedFrame>,
    loop_frame: Option<usize>,
    gd3: Vec<String>,
    chunk_counts: Vec<usize>,
}

fn decode_xgm1(bytes: &[u8]) -> Xgm1 {
    assert_eq!(&bytes[..4], b"XGM ");
    let mut table = Vec::new();
    for index in 0..63 {
        let at = 4 + index * 4;
        table.push((
            u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()),
            u16::from_le_bytes(bytes[at + 2..at + 4].try_into().unwrap()),
        ));
    }
    let slen = usize::from(u16::from_le_bytes(bytes[0x100..0x102].try_into().unwrap())) * 256;
    assert_eq!(bytes[0x102], 0x01);
    let flags = bytes[0x103];
    let sample_data = bytes[0x104..0x104 + slen].to_vec();
    let mlen_at = 0x104 + slen;
    let mlen = usize::try_from(u32::from_le_bytes(
        bytes[mlen_at..mlen_at + 4].try_into().unwrap(),
    ))
    .unwrap();
    let music = &bytes[mlen_at + 4..mlen_at + 4 + mlen];
    let gd3 = parse_gd3(&bytes[mlen_at + 4 + mlen..]);
    let mut frames: Vec<DecodedFrame> = Vec::new();
    let mut current = DecodedFrame::default();
    let mut starts: Vec<usize> = vec![0];
    let mut chunk_counts = Vec::new();
    let mut loop_offset: Option<usize> = None;
    let mut pos = 0usize;
    while pos < music.len() {
        let opcode = music[pos];
        pos += 1;
        match opcode {
            0x00 => {
                frames.push(std::mem::take(&mut current));
                starts.push(pos);
            }
            0x10..=0x1f => {
                let count = usize::from(opcode - 0x10) + 1;
                chunk_counts.push(count);
                for _ in 0..count {
                    current.psg.push(music[pos]);
                    pos += 1;
                }
            }
            0x20..=0x2f => {
                let count = usize::from(opcode - 0x20) + 1;
                chunk_counts.push(count);
                for _ in 0..count {
                    current.fm_a.push((music[pos], music[pos + 1]));
                    pos += 2;
                }
            }
            0x30..=0x3f => {
                let count = usize::from(opcode - 0x30) + 1;
                chunk_counts.push(count);
                for _ in 0..count {
                    current.fm_b.push((music[pos], music[pos + 1]));
                    pos += 2;
                }
            }
            0x40..=0x4f => {
                let count = usize::from(opcode - 0x40) + 1;
                chunk_counts.push(count);
                for _ in 0..count {
                    current.key_a.push(music[pos]);
                    pos += 1;
                }
            }
            0x50 => {
                current.pcm.push(music[pos]);
                pos += 1;
            }
            0x7e => {
                loop_offset = Some(le24(&music[pos..pos + 3]));
                pos += 3;
            }
            0x7f => break,
            other => panic!("unknown XGM1 opcode {other:#04x}"),
        }
    }
    assert_eq!(pos, music.len());
    let loop_frame = loop_offset.map(|offset| {
        starts
            .iter()
            .position(|start| *start == offset)
            .expect("loop offset lands on a frame start")
    });
    Xgm1 {
        flags,
        table,
        sample_data,
        frames,
        loop_frame,
        gd3,
        chunk_counts,
    }
}

fn assert_xgm1_frames(decoded: &Xgm1, expected: &[ExpectedFrame], pcm: &[Vec<u8>]) {
    assert_eq!(decoded.frames.len(), expected.len());
    assert!(decoded.chunk_counts.iter().all(|count| *count <= 16));
    for (index, (got, want)) in decoded.frames.iter().zip(expected).enumerate() {
        assert_eq!(got.psg, want.psg, "frame {index} PSG");
        assert_eq!(got.key_a, want.key_a, "frame {index} key on/off");
        assert_eq!(got.fm_a, want.fm_a, "frame {index} FM port A");
        assert_eq!(got.fm_b, want.fm_b, "frame {index} FM port B");
        assert_eq!(&got.pcm, &pcm[index], "frame {index} PCM");
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum PsgCmd {
    Tone { channel: usize, period: u16 },
    Volume { channel: usize, attenuation: u8 },
    Noise(u8),
}

#[derive(Clone, Debug, Default, PartialEq)]
struct FmFrame {
    writes: Vec<(Opn2Part, u8, u8)>,
    pcm: Vec<u8>,
}

struct Xgm2 {
    flags: u8,
    sid: Vec<u16>,
    sample_data: Vec<u8>,
    fm_frames: Vec<FmFrame>,
    fm_pcm: Vec<Vec<u8>>,
    fm_loop_frame: Option<usize>,
    fm_loop_raw: [u8; 3],
    fm_specials: BTreeSet<u8>,
    fm_chunks: Vec<usize>,
    fm_waits: Vec<usize>,
    psg_frames: Vec<Vec<PsgCmd>>,
    psg_loop_frame: Option<usize>,
    psg_loop_raw: [u8; 3],
    psg_waits: Vec<usize>,
    gd3: Vec<String>,
    gd3_bytes: Vec<u8>,
}

#[allow(clippy::too_many_lines)] // Header, FM stream and PSG stream stay in one decoder.
fn decode_xgm2(bytes: &[u8]) -> Xgm2 {
    assert_eq!(&bytes[..4], b"XGM2");
    assert_eq!(bytes[4], 0x10);
    let flags = bytes[5];
    let units = |at: usize| usize::from(u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()));
    let slen = units(6) * 256;
    let fmlen = units(8) * 256;
    let psglen = units(10) * 256;
    let mut sid = Vec::new();
    for index in 0..124 {
        let at = 0x0c + index * 2;
        sid.push(u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()));
    }
    let sample_data = bytes[0x104..0x104 + slen].to_vec();
    let fm_block = &bytes[0x104 + slen..0x104 + slen + fmlen];
    let psg_block = &bytes[0x104 + slen + fmlen..0x104 + slen + fmlen + psglen];
    let gd3_bytes = bytes[0x104 + slen + fmlen + psglen..].to_vec();
    let gd3 = parse_gd3(&gd3_bytes);

    // FM stream. `pos_to_frame` maps the byte position of a wait or command
    // opcode to the frame it belongs to, which resolves loop offsets:
    // after a flushed wait, the offset names the loop frame's first command
    // byte, or the wait opcode covering an empty loop frame.
    let mut fm_frames: Vec<FmFrame> = Vec::new();
    let mut fm_pcm: Vec<Vec<u8>> = Vec::new();
    let mut fm_specials = BTreeSet::new();
    let mut fm_chunks = Vec::new();
    let mut fm_waits = Vec::new();
    let mut pos_to_frame: BTreeMap<usize, usize> = BTreeMap::new();
    let mut current = 0usize;
    let ensure = |frames: &mut Vec<FmFrame>, pcm: &mut Vec<Vec<u8>>, index: usize| {
        while frames.len() <= index {
            frames.push(FmFrame::default());
            pcm.push(Vec::new());
        }
    };
    let mut pos = 0usize;
    let fm_loop_raw: [u8; 3];
    loop {
        let opcode = fm_block[pos];
        let at = pos;
        pos += 1;
        match opcode {
            0x00..=0x0e => {
                pos_to_frame.insert(at, current);
                let count = usize::from(opcode) + 1;
                fm_waits.push(count);
                current += count;
            }
            0x0f => {
                pos_to_frame.insert(at, current);
                let count = usize::from(fm_block[pos]) + 16;
                pos += 1;
                fm_waits.push(count);
                current += count;
            }
            0x10 => {
                pos_to_frame.insert(at, current);
                ensure(&mut fm_frames, &mut fm_pcm, current);
                let id = fm_block[pos];
                pos += 1;
                fm_frames[current].pcm.push(id);
                fm_pcm[current].push(id);
            }
            0xe0..=0xef => {
                pos_to_frame.insert(at, current);
                ensure(&mut fm_frames, &mut fm_pcm, current);
                let x = opcode - 0xe0;
                let part = if x >> 3 == 0 {
                    Opn2Part::A
                } else {
                    Opn2Part::B
                };
                let count = usize::from(x & 7) + 1;
                fm_chunks.push(count);
                for _ in 0..count {
                    fm_frames[current]
                        .writes
                        .push((part, fm_block[pos], fm_block[pos + 1]));
                    pos += 2;
                }
            }
            0xf8 => {
                pos_to_frame.insert(at, current);
                ensure(&mut fm_frames, &mut fm_pcm, current);
                fm_specials.insert(opcode);
                fm_frames[current]
                    .writes
                    .push((Opn2Part::A, 0x28, fm_block[pos]));
                pos += 1;
            }
            0xf9 => {
                pos_to_frame.insert(at, current);
                ensure(&mut fm_frames, &mut fm_pcm, current);
                fm_specials.insert(opcode);
                fm_frames[current]
                    .writes
                    .push((Opn2Part::A, 0x22, fm_block[pos]));
                pos += 1;
            }
            0xfa..=0xfd => {
                pos_to_frame.insert(at, current);
                ensure(&mut fm_frames, &mut fm_pcm, current);
                fm_specials.insert(opcode);
                let (reg, value) = match opcode {
                    0xfa => (0x27, 0x40),
                    0xfb => (0x27, 0x00),
                    0xfc => (0x2b, 0x80),
                    _ => (0x2b, 0x00),
                };
                fm_frames[current].writes.push((Opn2Part::A, reg, value));
            }
            0xff => {
                fm_loop_raw = fm_block[pos..pos + 3].try_into().unwrap();
                pos += 3;
                break;
            }
            other => panic!("unknown XGM2 FM opcode {other:#04x}"),
        }
    }
    assert!(
        fm_block[pos..].iter().all(|byte| *byte == 0),
        "FMDAT padding is zero"
    );
    let fm_loop_frame = if fm_loop_raw == [0xff, 0xff, 0xff] {
        None
    } else {
        Some(
            *pos_to_frame
                .get(&le24(&fm_loop_raw))
                .expect("FM loop offset resolves"),
        )
    };

    // PSG stream.
    let mut psg_frames: Vec<Vec<PsgCmd>> = Vec::new();
    let mut psg_waits = Vec::new();
    let mut psg_pos_to_frame: BTreeMap<usize, usize> = BTreeMap::new();
    let mut current = 0usize;
    let mut pos = 0usize;
    let psg_loop_raw: [u8; 3];
    loop {
        let opcode = psg_block[pos];
        let at = pos;
        pos += 1;
        match opcode {
            0x00..=0x0d => {
                psg_pos_to_frame.insert(at, current);
                let count = usize::from(opcode) + 1;
                psg_waits.push(count);
                current += count;
            }
            0x0e => {
                psg_pos_to_frame.insert(at, current);
                let count = usize::from(psg_block[pos]) + 15;
                pos += 1;
                psg_waits.push(count);
                current += count;
            }
            0x0f => {
                psg_loop_raw = psg_block[pos..pos + 3].try_into().unwrap();
                pos += 3;
                break;
            }
            0x10..=0x1f => panic!("unsupported XGM2 PSG opcode {opcode:#04x}"),
            0x20..=0x2b => {
                psg_pos_to_frame.insert(at, current);
                while psg_frames.len() <= current {
                    psg_frames.push(Vec::new());
                }
                let x = usize::from(opcode - 0x20);
                let period = (u16::try_from(x & 3).expect("tone high bits fit u16") << 8)
                    | u16::from(psg_block[pos]);
                pos += 1;
                psg_frames[current].push(PsgCmd::Tone {
                    channel: x >> 2,
                    period,
                });
            }
            0x2c..=0x33 => {
                psg_pos_to_frame.insert(at, current);
                while psg_frames.len() <= current {
                    psg_frames.push(Vec::new());
                }
                psg_frames[current].push(PsgCmd::Noise(opcode - 0x2c));
            }
            0x80..=0xbf => {
                psg_pos_to_frame.insert(at, current);
                while psg_frames.len() <= current {
                    psg_frames.push(Vec::new());
                }
                psg_frames[current].push(PsgCmd::Volume {
                    channel: usize::from((opcode >> 4) - 8),
                    attenuation: opcode & 0x0f,
                });
            }
            other => panic!("unknown XGM2 PSG opcode {other:#04x}"),
        }
    }
    assert!(
        psg_block[pos..].iter().all(|byte| *byte == 0),
        "PSGDAT padding is zero"
    );
    let psg_loop_frame = if psg_loop_raw == [0xff, 0xff, 0xff] {
        None
    } else {
        Some(
            *psg_pos_to_frame
                .get(&le24(&psg_loop_raw))
                .expect("PSG loop offset resolves"),
        )
    };

    Xgm2 {
        flags,
        sid,
        sample_data,
        fm_frames,
        fm_pcm,
        fm_loop_frame,
        fm_loop_raw,
        fm_specials,
        fm_chunks,
        fm_waits,
        psg_frames,
        psg_loop_frame,
        psg_loop_raw,
        psg_waits,
        gd3,
        gd3_bytes,
    }
}

fn pad_fm(frames: &mut Vec<FmFrame>, count: usize) {
    while frames.len() < count {
        frames.push(FmFrame::default());
    }
}

fn pad_psg(frames: &mut Vec<Vec<PsgCmd>>, count: usize) {
    while frames.len() < count {
        frames.push(Vec::new());
    }
}

#[derive(Clone, Copy, PartialEq)]
enum RawLatch {
    Tone(usize),
    Volume(usize),
    Noise,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PsgSnapshot {
    tone: [u16; 3],
    attenuation: [u8; 4],
    noise: u8,
}

fn psg_snapshots_from_raw(frames: &[ExpectedFrame]) -> Vec<PsgSnapshot> {
    let mut state = PsgSnapshot {
        tone: [0; 3],
        attenuation: [15; 4],
        noise: 0,
    };
    let mut latch: Option<RawLatch> = None;
    let mut snapshots = Vec::new();
    for frame in frames {
        for byte in &frame.psg {
            if byte & 0x80 != 0 {
                let register = (byte >> 4) & 7;
                if register % 2 == 1 {
                    let channel = usize::from(register / 2);
                    state.attenuation[channel] = byte & 0x0f;
                    latch = Some(RawLatch::Volume(channel));
                } else if register == 6 {
                    state.noise = byte & 0x07;
                    latch = Some(RawLatch::Noise);
                } else {
                    let channel = usize::from(register / 2);
                    state.tone[channel] = (state.tone[channel] & 0x3f0) | u16::from(byte & 0x0f);
                    latch = Some(RawLatch::Tone(channel));
                }
            } else {
                match latch {
                    Some(RawLatch::Volume(channel)) => {
                        state.attenuation[channel] = byte & 0x0f;
                    }
                    Some(RawLatch::Noise) => state.noise = byte & 0x07,
                    Some(RawLatch::Tone(channel)) => {
                        state.tone[channel] =
                            (state.tone[channel] & 0x0f) | (u16::from(byte & 0x3f) << 4);
                    }
                    None => {}
                }
            }
        }
        snapshots.push(state);
    }
    snapshots
}

fn psg_snapshots_from_commands(frames: &[Vec<PsgCmd>]) -> Vec<PsgSnapshot> {
    let mut state = PsgSnapshot {
        tone: [0; 3],
        attenuation: [15; 4],
        noise: 0,
    };
    let mut snapshots = Vec::new();
    for frame in frames {
        for command in frame {
            match *command {
                PsgCmd::Tone { channel, period } => state.tone[channel] = period & 0x3ff,
                PsgCmd::Volume {
                    channel,
                    attenuation,
                } => state.attenuation[channel] = attenuation & 0x0f,
                PsgCmd::Noise(mode) => state.noise = mode & 0x07,
            }
        }
        snapshots.push(state);
    }
    snapshots
}

fn assert_xgm2_round_trip(decoded: &mut Xgm2, expected: &[ExpectedFrame]) {
    pad_fm(&mut decoded.fm_frames, expected.len());
    pad_psg(&mut decoded.psg_frames, expected.len());
    assert_eq!(decoded.fm_frames.len(), expected.len());
    assert_eq!(decoded.psg_frames.len(), expected.len());
    assert!(decoded.fm_chunks.iter().all(|count| *count <= 8));
    for (index, (got, want)) in decoded.fm_frames.iter().zip(expected).enumerate() {
        assert_eq!(got.writes, want.fm_all, "frame {index} FM writes");
    }
    let raw = psg_snapshots_from_raw(expected);
    let got = psg_snapshots_from_commands(&decoded.psg_frames);
    assert_eq!(got, raw, "PSG register snapshots per frame");
}

fn expected_blob(sample: &Sample, target_rate: u32) -> Vec<u8> {
    let dest_len = usize::try_from(
        (sample.pcm.len() as u64 * u64::from(target_rate)).div_ceil(u64::from(sample.rate)),
    )
    .expect("resampled length fits usize");
    let mut bytes: Vec<u8> = (0..dest_len)
        .map(|i| {
            let index = usize::try_from(i as u64 * u64::from(sample.rate) / u64::from(target_rate))
                .expect("resampled index inside the source sample");
            sample.pcm[index].wrapping_sub(128)
        })
        .collect();
    bytes.resize(dest_len.div_ceil(256) * 256, 0);
    bytes
}

#[test]
fn xgm1_and_xgz_round_trip_looping_fm_psg() {
    let song = groove();
    let (expected, loop_tick, uses_dac, _) = expected_frames(&song);
    assert!(!uses_dac);
    assert_eq!(loop_tick, Some(8));
    let silent_pcm = vec![Vec::new(); expected.len()];

    let xgm = xgm::export(&song, 0, XgmFormat::Xgm).unwrap();
    let decoded = decode_xgm1(&xgm);
    assert_eq!(decoded.flags, 0x02);
    assert!(decoded.table.iter().all(|entry| *entry == (0xffff, 0x0001)));
    assert!(decoded.sample_data.is_empty());
    assert_xgm1_frames(&decoded, &expected, &silent_pcm);
    assert_eq!(decoded.loop_frame, loop_tick);
    assert!(
        decoded.chunk_counts.contains(&16),
        "16-write chunks split longer runs"
    );
    assert_eq!(decoded.gd3[4], "Sega Mega Drive / Genesis");
    assert_eq!(decoded.gd3[5], "セガ メガドライブ");
    assert_eq!(decoded.gd3[10], "render_profile=md-va3-ntsc-v1\nengine=1");

    let xgz = xgm::export(&song, 0, XgmFormat::Xgz).unwrap();
    let mut inflated = Vec::new();
    GzDecoder::new(&xgz[..]).read_to_end(&mut inflated).unwrap();
    assert_eq!(inflated, xgm);
    let decoded_xgz = decode_xgm1(&inflated);
    assert_xgm1_frames(&decoded_xgz, &expected, &silent_pcm);
    assert_eq!(decoded_xgz.loop_frame, loop_tick);
}

#[test]
fn xgm2_round_trip_looping_fm_psg_and_specials() {
    let song = groove();
    let (expected, loop_tick, _, _) = expected_frames(&song);
    let bytes = xgm::export(&song, 0, XgmFormat::Xgm2).unwrap();
    let mut decoded = decode_xgm2(&bytes);
    assert_eq!(decoded.flags, 0x04);
    assert!(decoded.sid.iter().all(|entry| *entry == 0xffff));
    assert!(decoded.sample_data.is_empty());
    assert_xgm2_round_trip(&mut decoded, &expected);
    assert_eq!(decoded.fm_loop_frame, loop_tick);
    assert_eq!(decoded.psg_loop_frame, loop_tick);
    assert!(
        decoded.fm_chunks.contains(&8),
        "8-write groups split longer runs"
    );
    for opcode in [0xf8, 0xf9, 0xfa, 0xfb] {
        assert!(
            decoded.fm_specials.contains(&opcode),
            "special opcode {opcode:#04x} exercised (key/LFO/FM3 mode)"
        );
    }
    // The GD3 block is byte-identical to the XGM1 one.
    let xgm1 = xgm::export(&song, 0, XgmFormat::Xgm).unwrap();
    let decoded1 = decode_xgm1(&xgm1);
    assert_eq!(decoded.gd3, decoded1.gd3);
    assert_eq!(&decoded.gd3_bytes[..4], b"Gd3 ");
}

#[test]
fn non_looping_exports_have_no_loop_point() {
    let mut song = groove();
    song.subsongs[0].orders.truncate(1);
    let (expected, loop_tick, _, _) = expected_frames(&song);
    assert_eq!(loop_tick, None);
    let silent_pcm = vec![Vec::new(); expected.len()];

    let decoded1 = decode_xgm1(&xgm::export(&song, 0, XgmFormat::Xgm).unwrap());
    assert_eq!(decoded1.loop_frame, None);
    assert_xgm1_frames(&decoded1, &expected, &silent_pcm);

    let mut decoded2 = decode_xgm2(&xgm::export(&song, 0, XgmFormat::Xgm2).unwrap());
    assert_eq!(decoded2.fm_loop_raw, [0xff, 0xff, 0xff]);
    assert_eq!(decoded2.psg_loop_raw, [0xff, 0xff, 0xff]);
    assert_eq!(decoded2.fm_loop_frame, None);
    assert_eq!(decoded2.psg_loop_frame, None);
    assert_xgm2_round_trip(&mut decoded2, &expected);
}

#[test]
fn pal_profile_sets_the_pal_flag_bit() {
    let mut song = groove();
    song.render_profile = RenderProfile::Pal;
    let (expected, loop_tick, _, _) = expected_frames(&song);
    let silent_pcm = vec![Vec::new(); expected.len()];

    let decoded1 = decode_xgm1(&xgm::export(&song, 0, XgmFormat::Xgm).unwrap());
    assert_eq!(decoded1.flags, 0x03);
    assert_eq!(decoded1.loop_frame, loop_tick);
    assert_xgm1_frames(&decoded1, &expected, &silent_pcm);
    assert_eq!(decoded1.gd3[10], "render_profile=md-va3-pal-v1\nengine=1");

    let mut decoded2 = decode_xgm2(&xgm::export(&song, 0, XgmFormat::Xgm2).unwrap());
    assert_eq!(decoded2.flags, 0x05);
    assert_eq!(decoded2.fm_loop_frame, loop_tick);
    assert_eq!(decoded2.psg_loop_frame, loop_tick);
    assert_xgm2_round_trip(&mut decoded2, &expected);
}

fn fm_instrument() -> Instrument {
    let operator = Operator {
        detune: 0,
        multiplier: 1,
        tl: 20,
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
        operators: [operator; 4],
        macros: BTreeMap::new(),
    })
}

fn trow(note: Note, instrument: Option<Id>, effects: Vec<Option<Effect>>) -> Row {
    Row {
        note,
        instrument,
        volume: None,
        effects,
    }
}

/// FM + PSG notes on row 0, off on row 1, 158 empty rows and a jump back
/// on the last row; at speed 2 the long empty gap must be encoded with
/// the long-wait chunks of both XGM2 streams.
fn long_wait_song() -> Song {
    let mut fm_rows = vec![Row::default(); 160];
    fm_rows[0] = trow(Note::Pitch(60), Some(Id(1)), vec![None]);
    fm_rows[1] = trow(Note::Off, None, vec![None]);
    fm_rows[159] = trow(
        Note::Empty,
        None,
        vec![Some(Effect {
            command: 0x0b,
            value: 0,
        })],
    );
    let mut psg_rows = vec![Row::default(); 2];
    psg_rows[0] = trow(Note::Pitch(60), Some(Id(2)), vec![None]);
    psg_rows[1] = trow(Note::Off, None, vec![None]);
    let mut patterns: Vec<BTreeMap<Id, Vec<Row>>> = (0..10)
        .map(|_| BTreeMap::from([(Id(0), vec![Row::default()])]))
        .collect();
    patterns[0].insert(Id(0), fm_rows);
    patterns[6].insert(Id(0), psg_rows);
    Song {
        version: top_music::SCHEMA,
        engine: 1,
        render_profile: RenderProfile::Ntsc,
        target: top_music::System::Md,
        expansion: top_music::Expansion::None,
        pwm_rate: None,
        instruments: BTreeMap::from([
            (Id(1), fm_instrument()),
            (
                Id(2),
                Instrument::Psg(PsgInstrument {
                    volume: 12,
                    macros: BTreeMap::new(),
                }),
            ),
        ]),
        samples: BTreeMap::new(),
        subsongs: vec![Subsong {
            speed: 2,
            grooves: BTreeMap::new(),
            orders: vec![vec![Id(0); 10]],
            patterns,
        }],
        ext: toml::Table::new(),
    }
}

#[test]
fn long_waits_use_long_chunks_and_loop_offsets_match() {
    let song = long_wait_song();
    let (expected, loop_tick, _, count) = expected_frames(&song);
    assert!(count > 271, "fixture spans {count} frames");
    assert_eq!(loop_tick, Some(2));
    let silent_pcm = vec![Vec::new(); expected.len()];

    let decoded1 = decode_xgm1(&xgm::export(&song, 0, XgmFormat::Xgm).unwrap());
    assert_eq!(decoded1.loop_frame, loop_tick);
    assert_xgm1_frames(&decoded1, &expected, &silent_pcm);

    let mut decoded2 = decode_xgm2(&xgm::export(&song, 0, XgmFormat::Xgm2).unwrap());
    assert_eq!(decoded2.fm_loop_frame, loop_tick);
    assert_eq!(decoded2.psg_loop_frame, loop_tick);
    assert_eq!(decoded2.fm_waits.iter().max(), Some(&271));
    assert_eq!(decoded2.psg_waits.iter().max(), Some(&270));
    assert_xgm2_round_trip(&mut decoded2, &expected);
}

#[test]
fn dac_one_shot_sample_export() {
    let song = one_shot_dac();
    let (expected, loop_tick, uses_dac, _) = expected_frames(&song);
    assert!(uses_dac);
    assert_eq!(loop_tick, None);
    let sample = &song.samples[&Id(0)];

    // The authored DAC pattern triggers on field 0 (`1701` + note) and
    // stops on field 5 (`1700`; row 1 runs at speed 3 via `F03`).
    let mut pcm = vec![Vec::new(); expected.len()];
    pcm[0].push(1);
    pcm[5].push(0);

    let decoded1 = decode_xgm1(&xgm::export(&song, 0, XgmFormat::Xgm).unwrap());
    assert_eq!(decoded1.table[0], (0, 20));
    assert!(
        decoded1.table[1..]
            .iter()
            .all(|entry| *entry == (0xffff, 0x0001))
    );
    assert_eq!(decoded1.sample_data, expected_blob(sample, 14_000));
    assert_xgm1_frames(&decoded1, &expected, &pcm);
    // The DAC enable setup write survives; `$2A`/`$2B` writes are omitted
    // (frame equivalence above already excludes them).
    assert!(decoded1.frames[0].fm_b.contains(&(0xb6, 0xc0)));
    assert!(
        decoded1
            .frames
            .iter()
            .flat_map(|frame| &frame.fm_a)
            .all(|(reg, _)| *reg != 0x2b)
    );

    let mut decoded2 = decode_xgm2(&xgm::export(&song, 0, XgmFormat::Xgm2).unwrap());
    assert_eq!(decoded2.sid[0], 0);
    assert_eq!(decoded2.sid[1], 19);
    assert!(decoded2.sid[2..].iter().all(|entry| *entry == 0xffff));
    assert_eq!(decoded2.sample_data, expected_blob(sample, 13_300));
    assert_eq!(decoded2.fm_loop_raw, [0xff, 0xff, 0xff]);
    assert!(!decoded2.fm_specials.contains(&0xfc));
    assert!(!decoded2.fm_specials.contains(&0xfd));
    assert_xgm2_round_trip(&mut decoded2, &expected);
    pad_fm(&mut decoded2.fm_frames, expected.len());
    while decoded2.fm_pcm.len() < expected.len() {
        decoded2.fm_pcm.push(Vec::new());
    }
    assert_eq!(decoded2.fm_pcm, pcm);
}

#[test]
fn short_one_shot_sample_ends_before_silent_rows_and_tiny_resample_matches_hand_math() {
    // 8 bytes at 11,250 Hz finish inside field 0, so row 1's volume 0x40 and an
    // added `110` slide execute after playback ends naturally without triggering
    // false rejections, and `1700` on field 5 sees an already stopped sample.
    let mut song = short_one_shot_dac();
    song.subsongs[0].patterns[5].get_mut(&Id(0)).unwrap()[1].effects = vec![Some(Effect {
        command: 0x01,
        value: 0x10,
    })];
    let (expected, _, _, _) = expected_frames(&song);
    let no_stop_on_field5 = {
        let mut pcm = vec![Vec::new(); expected.len()];
        pcm[0].push(1);
        pcm
    };
    let decoded1 = decode_xgm1(&xgm::export(&song, 0, XgmFormat::Xgm).unwrap());
    assert_xgm1_frames(&decoded1, &expected, &no_stop_on_field5);
    let mut decoded2 = decode_xgm2(&xgm::export(&song, 0, XgmFormat::Xgm2).unwrap());
    assert_xgm2_round_trip(&mut decoded2, &expected);

    // Hand-computed tiny non-integer-ratio resample: [0x80, 0xC0, 0x40] at 8,000 Hz.
    // XGM1 (14,000 Hz): dest_len = ceil(3 * 14000 / 8000) = 6;
    // indices floor(i * 8000 / 14000) for i=0..5 -> [0, 0, 1, 1, 2, 2]
    // converted via wrapping_sub(128) -> [0x00, 0x00, 0x40, 0x40, 0xC0, 0xC0] + 250 zeros.
    // XGM2 (13,300 Hz): dest_len = ceil(3 * 13300 / 8000) = 5;
    // indices floor(i * 8000 / 13300) for i=0..4 -> [0, 0, 1, 1, 2]
    // converted via wrapping_sub(128) -> [0x00, 0x00, 0x40, 0x40, 0xC0] + 251 zeros.
    let mut tiny = one_shot_dac();
    let sample = tiny.samples.get_mut(&Id(0)).unwrap();
    sample.rate = 8_000;
    sample.pcm = vec![0x80, 0xC0, 0x40];
    let xgm1 = decode_xgm1(&xgm::export(&tiny, 0, XgmFormat::Xgm).unwrap());
    let mut want1 = vec![0x00u8, 0x00, 0x40, 0x40, 0xC0, 0xC0];
    want1.resize(256, 0);
    assert_eq!(xgm1.sample_data, want1);
    let xgm2 = decode_xgm2(&xgm::export(&tiny, 0, XgmFormat::Xgm2).unwrap());
    let mut want2 = vec![0x00u8, 0x00, 0x40, 0x40, 0xC0];
    want2.resize(256, 0);
    assert_eq!(xgm2.sample_data, want2);
}

#[test]
fn gd3_metadata_fields_and_notes_suffix() {
    let mut song = groove();
    let mut metadata = toml::map::Map::new();
    metadata.insert("title".into(), toml::Value::String("T".into()));
    metadata.insert("title_ja".into(), toml::Value::String("TJ".into()));
    metadata.insert("game".into(), toml::Value::String("G".into()));
    metadata.insert("game_ja".into(), toml::Value::String("GJ".into()));
    metadata.insert("author".into(), toml::Value::String("A".into()));
    metadata.insert("author_ja".into(), toml::Value::String("AJ".into()));
    metadata.insert("date".into(), toml::Value::String("2026".into()));
    metadata.insert("creator".into(), toml::Value::String("C".into()));
    metadata.insert("notes".into(), toml::Value::String("hello".into()));
    song.ext
        .insert("metadata".into(), toml::Value::Table(metadata));
    let decoded = decode_xgm2(&xgm::export(&song, 0, XgmFormat::Xgm2).unwrap());
    assert_eq!(
        decoded.gd3,
        [
            "T",
            "TJ",
            "G",
            "GJ",
            "Sega Mega Drive / Genesis",
            "セガ メガドライブ",
            "A",
            "AJ",
            "2026",
            "C",
            "hello\nrender_profile=md-va3-ntsc-v1\nengine=1",
        ]
    );
}

#[test]
fn export_errors() {
    let mut non_md = groove();
    non_md.target = top_music::System::Sms;
    for format in [XgmFormat::Xgm, XgmFormat::Xgz, XgmFormat::Xgm2] {
        assert!(matches!(
            xgm::export(&non_md, 0, format),
            Err(xgm::Error::UnsupportedTarget)
        ));
    }

    for expansion in [top_music::Expansion::MegaCd, top_music::Expansion::X32] {
        let mut expanded = groove();
        expanded.expansion = expansion;
        for format in [XgmFormat::Xgm, XgmFormat::Xgz, XgmFormat::Xgm2] {
            assert!(matches!(
                xgm::export(&expanded, 0, format),
                Err(xgm::Error::UnsupportedTarget)
            ));
        }
    }

    // The authored DAC fixture's sample loops, which one-shot PCM cannot do.
    assert!(matches!(
        xgm::export(&dac_song(), 0, XgmFormat::Xgm),
        Err(xgm::Error::UnsupportedDac(_))
    ));
    assert!(matches!(
        xgm::export(&dac_song(), 0, XgmFormat::Xgm2),
        Err(xgm::Error::UnsupportedDac(_))
    ));

    // A DAC note a semitone above the sample root note would need
    // pitch-shifted playback.
    let mut shifted = one_shot_dac();
    shifted.subsongs[0].patterns[5].get_mut(&Id(0)).unwrap()[0].note = Note::Pitch(49);
    assert!(matches!(
        xgm::export(&shifted, 0, XgmFormat::Xgm),
        Err(xgm::Error::UnsupportedDac(_))
    ));

    // An upward slide on the DAC channel while a sample plays.
    let mut bent = one_shot_dac();
    bent.subsongs[0].patterns[5].get_mut(&Id(0)).unwrap()[1].effects = vec![Some(Effect {
        command: 0x01,
        value: 0x10,
    })];
    assert!(matches!(
        xgm::export(&bent, 0, XgmFormat::Xgm2),
        Err(xgm::Error::UnsupportedDac(_))
    ));

    // DAC trigger with volume column < 127.
    let mut trigger_vol = one_shot_dac();
    trigger_vol.subsongs[0].patterns[5].get_mut(&Id(0)).unwrap()[0].volume = Some(0x40);
    for format in [XgmFormat::Xgm, XgmFormat::Xgm2] {
        assert!(matches!(
            xgm::export(&trigger_vol, 0, format),
            Err(xgm::Error::UnsupportedDac(_))
        ));
    }

    // DAC row volume column < 127 while a sample is still sounding.
    let mut mid_vol = one_shot_dac();
    mid_vol.subsongs[0].patterns[5].get_mut(&Id(0)).unwrap()[1].volume = Some(0x40);
    for format in [XgmFormat::Xgm, XgmFormat::Xgm2] {
        assert!(matches!(
            xgm::export(&mid_vol, 0, format),
            Err(xgm::Error::UnsupportedDac(_))
        ));
    }

    // DAC Axx volume slide while a sample is still sounding.
    let mut slide_vol = one_shot_dac();
    slide_vol.subsongs[0].patterns[5].get_mut(&Id(0)).unwrap()[1].effects = vec![Some(Effect {
        command: 0x0a,
        value: 0x04,
    })];
    assert!(matches!(
        xgm::export(&slide_vol, 0, XgmFormat::Xgm),
        Err(xgm::Error::UnsupportedDac(_))
    ));

    // Retriggering the same DAC instrument without a volume column inherits
    // the lowered volume (< 127) set while silent and must be rejected.
    let mut inherited_vol = short_one_shot_dac();
    inherited_vol.subsongs[0].patterns[5]
        .get_mut(&Id(0))
        .unwrap()[2] = trow(Note::Pitch(48), Some(Id(3)), vec![None]);
    assert!(matches!(
        xgm::export(&inherited_vol, 0, XgmFormat::Xgm),
        Err(xgm::Error::UnsupportedDac(_))
    ));

    let mut bad_metadata = groove();
    let mut table = toml::map::Map::new();
    table.insert("title".into(), toml::Value::Integer(7));
    bad_metadata
        .ext
        .insert("metadata".into(), toml::Value::Table(table));
    assert!(matches!(
        xgm::export(&bad_metadata, 0, XgmFormat::Xgm),
        Err(xgm::Error::Metadata("title"))
    ));

    let mut nul_metadata = groove();
    let mut table = toml::map::Map::new();
    table.insert("title".into(), toml::Value::String("a\0b".into()));
    nul_metadata
        .ext
        .insert("metadata".into(), toml::Value::Table(table));
    assert!(matches!(
        xgm::export(&nul_metadata, 0, XgmFormat::Xgm2),
        Err(xgm::Error::Metadata("title"))
    ));

    assert!(matches!(
        xgm::export(&groove(), 42, XgmFormat::Xgm),
        Err(xgm::Error::Compile(compiler::Error::Subsong(42)))
    ));
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[test]
fn deterministic_sha256_digests() {
    let song = groove();
    let xgm = xgm::export(&song, 0, XgmFormat::Xgm).unwrap();
    let xgz = xgm::export(&song, 0, XgmFormat::Xgz).unwrap();
    let xgm2 = xgm::export(&song, 0, XgmFormat::Xgm2).unwrap();
    assert_eq!(
        digest(&xgm),
        "b2bf12771dea8eeda622c5cdb1d45bf34e93619299eee76dbbf109dcfe848123"
    );
    assert_eq!(
        digest(&xgz),
        "eb1e184d8ef43a3dc3865a9ce0250ee941d58153d382ddcfe9c0aafce0a9643d"
    );
    assert_eq!(
        digest(&xgm2),
        "9336051c27c24991ddb2e3230f2e84d4dd2ddfc45f5af09c3742b88e0a959ecb"
    );
    // Re-exporting is byte-identical, gzip included.
    assert_eq!(xgm::export(&song, 0, XgmFormat::Xgz).unwrap(), xgz);
    assert_eq!(xgm::export(&song, 0, XgmFormat::Xgm2).unwrap(), xgm2);
}
