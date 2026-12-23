// SPDX-License-Identifier: MPL-2.0
//! T2a. Synthetic streams from top-mmi-synth and the C1 direct bridge harness.

use super::*;
use crate::{LdFormat, LdRegions, LdSide, PictureVbi, VbiEntry, VbiField, VbiTable};
use top_mmi_synth::{
    SideSpec,
    digital::{DigitalTrackSpec, encode_mode1_sector, plan_digital_channel},
    raw_audio::AudioPattern,
    vbi::{VBI_CAV_STOP, VbiRowPattern},
};

struct Analog(AudioPattern);
impl FrameSource for Analog {
    fn identity(&self) -> [u8; 32] {
        [0x67; 32]
    }
    fn media_digest(&self) -> [u8; 32] {
        [0x68; 32]
    }
    fn read(&self, aba: u32, frame: &mut Frame) -> Result<(), MediaFault> {
        *frame = Frame::default();
        for (pair, raw) in frame.raw.chunks_exact_mut(4).enumerate() {
            let (left, right) = self.0.sample_at(u64::from(aba) * 588 + pair as u64);
            raw[..2].copy_from_slice(&left.to_le_bytes());
            raw[2..].copy_from_slice(&right.to_le_bytes());
        }
        Ok(())
    }
}

fn side(number: u8, stop: bool) -> LdSide {
    let mut synth = SideSpec::ntsc_full_cav(u32::from(number));
    synth.video.regions.active = 74;
    synth.video.stop_active_pictures = if stop { vec![62] } else { Vec::new() };
    let DigitalTrackSpec::Data { min_sectors, .. } = &mut synth.digital.tracks[0] else {
        unreachable!()
    };
    *min_sectors = 32;
    let plan =
        plan_digital_channel("test.cue", &synth.digital.bin_layout, &synth.digital.tracks).unwrap();
    let tracks: Box<[_]> = plan
        .track_toc
        .iter()
        .map(|&(n, start, index_one)| CdTrack {
            start,
            index_one,
            data: n == 1,
        })
        .collect();
    let sectors = (0..plan.lead_out_aba)
        .map(|pos| {
            let marker = u8::try_from(pos % 256).unwrap();
            let mut raw = [0; 2352];
            if pos < tracks[1].start {
                encode_mode1_sector(pos, &[marker; 2048], &mut raw);
            } else {
                let start = u64::from(pos.saturating_sub(tracks[1].index_one)) * 588;
                for (pair, bytes) in raw.chunks_exact_mut(4).enumerate() {
                    let (l, r) =
                        AudioPattern::default_digital_ramp().sample_at(start + pair as u64);
                    bytes[..2].copy_from_slice(&l.to_le_bytes());
                    bytes[2..].copy_from_slice(&r.to_le_bytes());
                }
            }
            CdSector {
                raw,
                subcode: [marker; 96],
            }
        })
        .collect();
    let digital = CdMedia::new(tracks, plan.lead_out_aba)
        .unwrap()
        .with_sectors(sectors)
        .unwrap()
        .with_fingerprint([number; 32]);
    let regions = synth.video.regions;
    let pictures = (0..regions.total())
        .map(|index| {
            let authored = synth.video.effective_vbi(index, synth.disc_format);
            let entry = |field, primary| {
                let code = if let VbiRowPattern::Code(code) = primary {
                    code
                } else {
                    0
                };
                VbiEntry {
                    field,
                    code,
                    valid: code != 0,
                    stop: code == VBI_CAV_STOP,
                }
            };
            PictureVbi {
                field_a: entry(VbiField::A, authored.field_a.primary),
                field_b: entry(VbiField::B, authored.field_b.primary),
            }
        })
        .collect();
    LdSide {
        sequence: u32::from(number),
        side: u32::from(number),
        format: if number == 1 {
            LdFormat::Cav
        } else {
            LdFormat::Clv
        },
        regions: LdRegions {
            lead_in: regions.lead_in,
            active: regions.active,
            lead_out: regions.lead_out,
        },
        digital: Arc::new(digital),
        analog: Arc::new(Analog(synth.raw_audio.pattern)),
        vbi: VbiTable::new(pictures),
        video_identity: [0x15; 32],
        identity: [number; 32],
    }
}

fn fixture(stop: bool) -> System<MdCd> {
    let mut s = System::power_on_mode2(authored(), Box::default(), NonZeroU64::MIN).unwrap();
    let m = &mut s.machine.sys;
    m.config.board = CdBoard::SegaPac;
    m.config.sides = vec![side(1, stop), side(2, false)];
    m.config.discs = m
        .config
        .sides
        .iter()
        .map(|side| Arc::clone(&side.digital))
        .collect();
    m.config.disc_set_digest = mld::manifest_digest(&m.config.sides);
    m.expansion.island.c.inserted = Some(0);
    m.expansion.island.c.pac = Some(Bridge::default());
    m.expansion.island.c.cdd = cdd::Cdd::power_pac(0);
    System::bind_attachment(s.machine.sys, [0; 16], NonZeroU64::MIN).unwrap()
}

fn write(addr: u32, value: u8) -> CycleReq {
    CycleReq {
        addr,
        size: Size::Byte,
        kind: CycleKind::Write,
        data: u32::from(value),
        ..CycleReq::default()
    }
}

fn input(s: &mut System<MdCd>, index: u8, value: u8, edge: u64) {
    port(s, write(0xfd_fe41 + 2 * u32::from(index), value), edge);
}

fn output(s: &mut System<MdCd>, index: u8) -> u8 {
    u8::try_from(port(
        s,
        CycleReq {
            addr: 0xfd_fe81 + 2 * u32::from(index),
            size: Size::Byte,
            kind: CycleKind::Read,
            ..CycleReq::default()
        },
        0,
    ))
    .unwrap()
}

fn port(s: &mut System<MdCd>, req: CycleReq, edge: u64) -> u16 {
    let m = &mut s.machine.sys;
    play::pac_access(
        m.expansion.island.c.pac.as_mut().unwrap(),
        &mut m.expansion.island.c.pac_cache,
        &mut m.expansion.island.c.stream,
        &req,
        0,
        mld::Access {
            side: m.config.side(m.expansion.island.c.inserted),
            edge,
            when: Time::drive(edge),
        },
    )
}

fn transport(s: &System<MdCd>) -> mld::Transport {
    s.machine.sys.expansion.island.c.pac.unwrap().transport
}

fn drive(s: &mut System<MdCd>, cut: u64) {
    let m = &mut s.machine.sys;
    let t = DomainTimebase::with_drive(m.config.epoch, m.config.drive);
    let (md, mut cd) = m.split_port();
    cd.drive_pac_before(md, &t, Time::drive(cut)).unwrap();
}

fn settle_seek(s: &mut System<MdCd>) -> u64 {
    while transport(s).seek_left != 0 {
        drive(s, transport(s).service.unwrap() + 1);
    }
    transport(s).next_pair.unwrap()
}

fn run(s: &mut System<MdCd>, cut: Time) {
    assert_eq!(
        s.run_until(&mut Play, cut, &mut s.slot()),
        RunOutcome::Reached(cut)
    );
}

const SECTOR: u64 = DriveClock::SECTOR_EDGES;
const PAIR: u64 = DriveClock::SAMPLE_EDGES;

#[test]
fn t2a_cav_clv_and_track_queries() {
    let mut s = fixture(false);
    input(&mut s, 2, 5, 0);
    assert_eq!(output(&mut s, 0x18), 0x61);
    assert_eq!(output(&mut s, 2), 0xc5);
    input(&mut s, 5, 2, 0);
    assert_eq!(output(&mut s, 0x11), 1);

    // Stage CAV seek to picture 1 (ABA 0), retaining the actual running state.
    input(&mut s, 0, 0, 0);
    input(&mut s, 2, 0x25, 0);
    input(&mut s, 6, 6, 0);
    input(&mut s, 0, 0x81, 0);
    assert_eq!(transport(&s).aba, 0);
    assert_eq!(output(&mut s, 0x18), 1);

    let now = s.cut();
    s.set_cd_tray(now, true).unwrap();
    s.select_cd_disc(now, Some(1)).unwrap();
    s.set_cd_tray(now, false).unwrap();
    input(&mut s, 2, 2, 0);
    input(&mut s, 0, 0, 0);
    input(&mut s, 2, 0x25, 0);
    input(&mut s, 0x0a, 1, 0);
    input(&mut s, 0, 0x80, 0);
    assert_eq!(transport(&s).aba, 75);
    assert_eq!((output(&mut s, 0x18), output(&mut s, 0x19)), (1, 1));
    assert_eq!((output(&mut s, 2), output(&mut s, 3)), (0xc6, 0x88));
}

fn request_status(cdd: &mut cdd::Cdd, edge: u64) {
    // Status command, written as ten low nibbles.
    for i in 0..5 {
        cdd.register(
            0x42 + i * 2,
            &CycleReq {
                addr: 0xff_8042 + i * 2,
                size: Size::Word,
                data: if i == 4 { 15 } else { 0 },
                kind: CycleKind::Write,
                ..CycleReq::default()
            },
            edge,
            false,
        )
        .unwrap();
    }
}

#[test]
fn t2a_pair_clock_is_independent_of_cdc_and_service_even_at_a_tie() {
    let mut s = fixture(false);
    let c = &mut s.machine.sys.expansion.island.c;
    c.gate
        .register(Port::Sub, 0x32, &write(0xf8033, 0x70), 0)
        .unwrap();
    for (index, value) in [(1, 0x20), (10, 0x84)] {
        c.cdc
            .register(Port::Sub, 4, &write(0xf8005, index), 0, false)
            .unwrap();
        c.cdc
            .register(Port::Sub, 6, &write(0xf8007, value), 0, false)
            .unwrap();
    }
    input(&mut s, 2, 5, 0);
    let start = settle_seek(&mut s);
    let c = &mut s.machine.sys.expansion.island.c;
    request_status(&mut c.cdd, start);
    c.pac.as_mut().unwrap().transport.service = Some(start + 1);
    drive(&mut s, start + 1);
    assert_eq!(s.machine.sys.expansion.island.c.gate.drive_irq, 0x40);
    drive(&mut s, start + 2);
    assert_eq!(s.machine.sys.expansion.island.c.gate.drive_irq, 0x50);

    drive(&mut s, start + 587 * PAIR + 1);
    assert_eq!((transport(&s).aba, transport(&s).pair), (150, 587));
    drive(&mut s, start + SECTOR - PAIR / 4 + 1);
    assert!(s.machine.sys.expansion.island.c.cdc.irq());
    assert_eq!(s.machine.sys.expansion.island.c.gate.drive_irq, 0x70);
    assert_eq!(
        &s.machine.sys.expansion.island.c.buffer.bytes()[16..2064],
        &[150; 2048]
    );
    let c = &mut s.machine.sys.expansion.island.c;
    c.gate.drive_irq = 0;
    c.pac.as_mut().unwrap().transport.service = Some(start + SECTOR);
    request_status(&mut c.cdd, start + 587 * PAIR);
    drive(&mut s, start + SECTOR);
    assert_eq!(transport(&s).aba, 150);
    drive(&mut s, start + SECTOR + 1);
    assert_eq!(transport(&s).aba, 151);
    assert_eq!(s.machine.sys.expansion.island.c.cdd.pos, 150);
    assert_eq!(s.machine.sys.expansion.island.c.gate.drive_irq, 0x50);
    drive(&mut s, start + 2 * SECTOR + 1);
    assert_eq!(transport(&s).aba, 152);

    let edge = start + 2 * SECTOR + PAIR;
    let audio_aba = s.machine.sys.config.sides[0].digital.tracks()[1].index_one;
    input(&mut s, 0, 0, edge);
    input(&mut s, 2, 0x25, edge);
    input(&mut s, 6, 5, edge);
    input(&mut s, 7, 2, edge);
    input(&mut s, 0, 0x81, edge);
    let start = settle_seek(&mut s);
    drive(&mut s, start + SECTOR + 1);
    assert_eq!(transport(&s).aba, i32::try_from(audio_aba).unwrap() + 1);
    assert!(transport(&s).delivery_side.is_none());
    assert_ne!(transport(&s).digital_pair, [0; 2]);
}

#[test]
fn t2a_step_scan_vbi_cancel_order_and_programmed_stop() {
    for (mode, expected) in [
        (0x21, [151, 152, 152]),
        (0x22, [150, 151, 151]),
        (0x33, [158, 166, 174]),
    ] {
        let mut s = fixture(false);
        input(&mut s, 3, mode, 0);
        input(&mut s, 2, 5, 0);
        let start = settle_seek(&mut s);
        for (index, want) in expected.into_iter().enumerate() {
            drive(&mut s, start + (index as u64 + 1) * SECTOR + 1);
            assert_eq!(transport(&s).aba, want);
        }
    }
    for cancel_before in [false, true] {
        let mut s = fixture(true);
        input(&mut s, 2, 5, 0);
        let start = settle_seek(&mut s);
        if cancel_before {
            input(&mut s, 0x0c, 0x80, start);
        }
        drive(&mut s, start + 2 * SECTOR + 1);
        assert_eq!(output(&mut s, 9), u8::from(!cancel_before));
        input(&mut s, 0x0c, 0x80, start + 2 * SECTOR + 1);
        drive(&mut s, start + 3 * SECTOR + 1);
        assert_eq!(transport(&s).aba, if cancel_before { 153 } else { 152 });
    }

    // Picture 63 maps to ABA 155. A programmed stop is equality, not crossing.
    for (mode, status) in [(0, 3), (0x33, 0)] {
        let mut s = fixture(false);
        input(&mut s, 2, 5, 0);
        input(&mut s, 3, mode, 0);
        input(&mut s, 6, 3, 0);
        input(&mut s, 10, 0x63, 0);
        let start = settle_seek(&mut s);
        drive(&mut s, start + 5 * SECTOR + 1);
        assert_eq!(output(&mut s, 9), status);
    }

    // Scan to ABA 153 so both the programmed comparator and picture 62 hit.
    for stop in [false, true] {
        let mut s = fixture(stop);
        input(&mut s, 2, 5, 0);
        input(&mut s, 3, 0x32, 0);
        input(&mut s, 6, 0x83, 0);
        input(&mut s, 10, 0x62, 0);
        let start = settle_seek(&mut s);
        drive(&mut s, start + SECTOR + 1);
        assert_eq!(output(&mut s, 9), u8::from(stop));
        if stop {
            assert_eq!(transport(&s).aba, 153);
            assert!(transport(&s).programmed.is_none());
        } else {
            assert_eq!(transport(&s).aba, 150);
            assert_eq!(transport(&s).programmed, Some(153));
            assert!(transport(&s).seek_left >= 20);
        }
    }
}

#[test]
fn t2a_mid_seek_round_trips_and_ordered_tray_events() {
    let mut s = fixture(false);
    input(&mut s, 2, 5, 0);
    let middle = Time::drive(2_000_000);
    run(&mut s, middle);
    assert!(transport(&s).seek_left > 0);
    let mut slot = s.slot();
    let mut scratch = s.state_scratch();
    let mut raw = vec![0; s.cd_positional_len()];
    let mut file_tools = s.cd_file_tools().unwrap();
    let mut file = vec![0; file_tools.size_bound()];
    s.save(&mut slot).unwrap();
    s.encode_cd(&mut raw, &mut scratch).unwrap();
    let used = s.save_cd_file(&mut file, &mut file_tools).unwrap();
    let end = Time::drive(5_020_000);
    run(&mut s, end);
    let digest = top_state::scalar_hash(
        *b"MLD ",
        *b"MLD ",
        &s.machine.sys.expansion.island.c.pac.unwrap(),
    );
    for form in 0..3 {
        match form {
            0 => s.load(&mut slot).unwrap(),
            1 => s.decode_cd(&raw, &mut scratch).unwrap(),
            _ => {
                s.load_cd_file(&file[..used], &mut file_tools).unwrap();
            }
        }
        run(&mut s, end);
        assert_eq!(
            digest,
            top_state::scalar_hash(
                *b"MLD ",
                *b"MLD ",
                &s.machine.sys.expansion.island.c.pac.unwrap()
            )
        );
    }

    for _ in 0..2 {
        s.load(&mut slot).unwrap();
        assert!(s.select_cd_disc(middle, Some(1)).is_err());
        assert!(s.set_cd_tray(Time::drive(middle.edge - 1), true).is_err());
        s.set_cd_tray(middle, true).unwrap();
        assert!(s.select_cd_disc(middle, Some(2)).is_err());
        s.select_cd_disc(middle, Some(1)).unwrap();
        s.set_cd_tray(middle, false).unwrap();
        run(&mut s, end);
        assert_eq!(s.cd_disc_index(), Some(1));
        assert_eq!(transport(&s).media_events, 3);
        assert_eq!(transport(&s).seek_left, 0);
        assert!(transport(&s).next_pair.is_none());
    }
}

#[test]
fn t2a_admission_checks_precede_bios_selection() {
    let a = side(1, false);
    let b = side(2, false);
    let ordered = [a.clone(), b.clone()];
    let reversed = [b, a.clone()];
    assert_ne!(
        mld::manifest_digest(&ordered),
        mld::manifest_digest(&reversed)
    );
    let mut short = a.clone();
    short.regions.active += 1;
    let many = (1..=100)
        .map(|sequence| LdSide {
            sequence,
            ..a.clone()
        })
        .collect();
    for (sides, inserted) in [
        (reversed.into(), None),
        (vec![short], None),
        (ordered.into(), Some(2)),
        (many, None),
    ] {
        assert!(matches!(
            System::power_on_sega_pac_with_sides(
                authored(),
                Box::default(),
                NonZeroU64::MIN,
                sides,
                inserted
            ),
            Err(CdLoadError::InvalidProfile)
        ));
    }
}

#[test]
fn t2a_last_bcd_track_and_pending_irqs_survive_open() {
    let mut s = fixture(false);
    let tracks = (0..99)
        .map(|i| CdTrack {
            start: if i == 0 { 0 } else { 150 + i },
            index_one: 150 + i,
            data: false,
        })
        .collect();
    s.machine.sys.config.sides[0].digital = Arc::new(CdMedia::new(tracks, 249).unwrap());
    input(&mut s, 5, 0x99, 0);
    assert_eq!(
        [0x11, 0x12, 0x13, 0x14].map(|i| output(&mut s, i)),
        [1, 0, 3, 0x23]
    );
    s.machine.sys.expansion.island.c.gate.drive_irq = 0x60;
    s.set_cd_tray(s.cut(), true).unwrap();
    assert_eq!(s.machine.sys.expansion.island.c.gate.drive_irq, 0x60);
}

// T2b, crates/top-core/src/mld/video.rs §§2-4 (notes 1-6) (single-source, ares). The video table and
// digital channel come from the same synthetic CAV side as T2a.
#[test]
fn t2b_line_zero_joins_foreign_edges_and_holds_the_accepted_field() {
    use crate::av::{FieldWriter, PixelCode, SourceLine, SourceSpan};
    let mut s = fixture(false);
    for (i, v) in [(1, 0x80), (0xc, 0x23), (2, 5)] {
        input(&mut s, i, v, 0);
    }
    let p = &mut s
        .machine
        .sys
        .expansion
        .island
        .c
        .pac
        .as_mut()
        .unwrap()
        .transport;
    p.seek_left = 0;
    p.next_pair = Some(PAIR);
    let mut slot = s.slot();
    let mut out = crate::MdOutput::with_capacity(4096, 150_000, 1024);
    let mut lines = vec![SourceLine::default(); 320];
    let mut spans = vec![SourceSpan::default(); 4096];
    let mut codes = vec![PixelCode(0); 150_000];
    for index in 0..2 {
        let interval = s.predict_field().unwrap();
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        out.start_ld_field();
        let end = Time::md(interval.end);
        if index == 1 {
            let at = s
                .machine
                .sys
                .config
                .drive
                .align_up(s.machine.sys.config.timebase(), s.cut())
                + 137;
            let tick = s.machine.sys.config.drive.md_ceiling(at);
            let cut = Time::drive(at);
            assert_eq!(
                s.run_cd_with_output(&mut Play, cut, &mut slot, &mut out, &mut writer, &mut ()),
                RunOutcome::Reached(cut)
            );
            input(&mut s, 0x1b, 0, at);
            input(&mut s, 0xc, 0x22, at);
            assert_eq!(
                s.run_cd_with_output(&mut Play, end, &mut slot, &mut out, &mut writer, &mut ()),
                RunOutcome::Reached(end)
            );
            let field = writer.finish(s.field_info(index, interval));
            let video = out.ld_video(&field).unwrap();
            let line = video.lines.iter().position(|l| l.runs.len() > 1).unwrap();
            let runs = &video.runs[video.lines[line].runs.clone()];
            assert_eq!(field.lines[line].origin + u64::from(runs[1].start), tick);
            assert_eq!(runs[0].len, runs[1].start);
            assert_eq!((runs[0].mix.backdrop, runs[1].mix.backdrop), (63, 0));
            let mix = video.runs[video
                .lines
                .iter()
                .find(|l| l.raster == 0)
                .unwrap()
                .runs
                .start]
                .mix;
            assert_eq!(
                mix.picture,
                Some(crate::PictureKey {
                    side: [1; 32],
                    region: crate::LdRegion::Active,
                    index: 60
                })
            );
            assert!(mix.second && mix.hold && !mix.blank);
            assert_eq!(mix.graphics, 63);
            assert_eq!(video.backdrop.len(), field.codes.len());
        } else {
            assert_eq!(
                s.run_cd_with_output(&mut Play, end, &mut slot, &mut out, &mut writer, &mut ()),
                RunOutcome::Reached(end)
            );
        }
    }
}

fn audio_fixture() -> System<MdCd> {
    let mut s = fixture(false);
    for (i, v) in [(1, 0x80), (0xf, 255), (2, 5)] {
        input(&mut s, i, v, 0);
    }
    let m = &mut s.machine.sys;
    let p = &mut m.expansion.island.c.pac.as_mut().unwrap().transport;
    p.seek_left = 0;
    p.next_pair = Some(PAIR);
    p.aba = i32::try_from(m.config.sides[0].digital.tracks()[1].index_one).unwrap();
    p.track = 2;
    s
}

fn levels(s: &System<MdCd>) -> mld::Levels {
    s.machine.sys.expansion.island.c.pac.unwrap().levels()
}

#[test]
fn t2b_old_digital_updated_analog_routing_and_stationary_pair() {
    let mut s = audio_fixture();
    drive(&mut s, 4 * PAIR + 1);
    let p = transport(&s);
    let analog =
        AudioPattern::default_analog_ramp().sample_at(u64::try_from(p.aba).unwrap() * 588 + 3);
    assert_eq!(p.pair, 3);
    assert_eq!(levels(&s), [[-7954, 7978], [analog.0, analog.1]]);
    let edge = 4 * PAIR + 1;
    input(&mut s, 0xe, 2, edge);
    input(&mut s, 0x1e, 6, edge);
    input(&mut s, 0x1f, 128, edge);
    assert_eq!(levels(&s)[1], [analog.1 / 2, analog.1]);
    input(&mut s, 0x1e, 15, edge);
    assert_eq!(levels(&s)[1], [analog.1 / 2, 0]);
    input(&mut s, 0x1e, 2, edge);
    input(&mut s, 0x1f, 255, edge);
    s.machine
        .sys
        .expansion
        .island
        .c
        .pac
        .as_mut()
        .unwrap()
        .transport
        .analog_pair = [1, -257];
    assert_eq!(levels(&s)[1], [-1; 2]);
    input(&mut s, 0xd, 3, edge);
    input(&mut s, 0xf, 128, edge);
    assert_eq!(levels(&s)[0], [-1996, 2002]);
    input(&mut s, 1, 0, edge);
    input(&mut s, 0xd, 0x83, edge);
    assert_eq!(levels(&s), [[-7954; 2], [0; 2]]);
    input(&mut s, 1, 0x40, edge);
    assert_eq!(levels(&s), [[0; 2]; 2]);
    input(&mut s, 0xd, 0x10, edge);
    assert_eq!(levels(&s), [[0; 2], [-1; 2]]);
    input(&mut s, 1, 0x80, edge);
    input(&mut s, 3, 0x20, edge);
    assert_eq!(levels(&s), [[0; 2]; 2]);

    let mut paused = fixture(false);
    input(&mut paused, 1, 0x80, 0);
    input(&mut paused, 2, 4, 0);
    drive(&mut paused, PAIR + 1);
    assert!(transport(&paused).next_pair.is_none());
    assert_eq!(levels(&paused), [[0; 2], [6550, -8950]]);
}

#[derive(Default)]
struct Capture(Vec<[i16; 2]>);
impl crate::av::AudioSink for Capture {
    fn push(&mut self, batch: crate::av::PcmBatch<'_>) {
        self.0.extend_from_slice(batch.frames);
    }
}

fn capture(s: &mut System<MdCd>, edge: u64, exact: bool) -> Vec<[i16; 2]> {
    let mut samples = Capture::default();
    let mut out = crate::MdOutput::default();
    let mut slot = s.slot();
    let cut = Time::drive(edge);
    if exact {
        assert_eq!(
            s.run_cd_with_output(
                &mut Inspect::trace(Silent, TableKind::Exact),
                cut,
                &mut slot,
                &mut out,
                &mut (),
                &mut samples
            ),
            RunOutcome::Reached(cut)
        );
    } else {
        assert_eq!(
            s.run_cd_with_output(&mut Play, cut, &mut slot, &mut out, &mut (), &mut samples),
            RunOutcome::Reached(cut)
        );
    }
    samples.0
}

#[test]
fn t2b_gain_and_overload_survive_restore_and_disabled_delivery() {
    let mut prior = None;
    for exact in [false, true] {
        let mut s = audio_fixture();
        s.machine.sys.config.sides[0].analog = Arc::new(Analog(AudioPattern::Constant {
            left: -32000,
            right: 32000,
        }));
        let edge = PAIR * 6 + 117;
        let head = capture(&mut s, edge, exact);
        assert!(head.contains(&[i16::MIN, i16::MAX]));
        input(&mut s, 0x1e, 6, edge);
        run(&mut s, Time::drive(edge + 17));
        let mut slot = s.slot();
        s.save(&mut slot).unwrap();
        let mut tools = s.cd_file_tools().unwrap();
        let mut file = vec![0; tools.size_bound()];
        let used = s.save_cd_file(&mut file, &mut tools).unwrap();
        let mut expected = None;
        let mut prefix = None;
        for form in 0..3 {
            match form {
                1 => s.load(&mut slot).unwrap(),
                2 => {
                    s.load_cd_file(&file[..used], &mut tools).unwrap();
                }
                _ => {}
            }
            let at = edge + 3 * PAIR + 79;
            input(&mut s, 0x1f, 128, edge + 17);
            if form < 2 {
                let mixed = capture(&mut s, at, exact);
                assert!(mixed.len() >= 3 && mixed[0][0] < mixed[1][0]);
                assert_eq!(*prefix.get_or_insert_with(|| mixed.clone()), mixed);
            } else {
                run(&mut s, Time::drive(at));
            }
            input(&mut s, 0xf, 127, at);
            let first = s.audio_position();
            let tail = capture(&mut s, PAIR * 24, exact);
            assert!(tail.len() > 12 && tail[3][0] > -24000 && tail[3][1] == i16::MAX);
            let digest = crate::av::audio_digest(first, &tail).unwrap();
            assert_eq!(*prior.get_or_insert(digest), digest);
            assert_eq!(*expected.get_or_insert_with(|| tail.clone()), tail);
        }
    }
}

#[test]
fn t2b_field_selection_is_accepted_before_hold_and_not_retargeted_by_disc_swap() {
    for selector in [0, 1] {
        let mut s = fixture(false);
        for (i, v) in [(1, 0x80), (0xc, 0x22 | selector), (2, 5)] {
            input(&mut s, i, v, 0);
        }
        let p = &mut s
            .machine
            .sys
            .expansion
            .island
            .c
            .pac
            .as_mut()
            .unwrap()
            .transport;
        p.seek_left = 0;
        p.next_pair = Some(PAIR);
        run(&mut s, Time::drive(PAIR + 1));
        let cut = s.cut();
        s.set_cd_tray(cut, true).unwrap();
        s.select_cd_disc(cut, Some(1)).unwrap();
        s.set_cd_tray(cut, false).unwrap();
        let mut slot = s.slot();
        s.save(&mut slot).unwrap();
        for _ in 0..2 {
            run(&mut s, Time::md(2_700_000));
            let m = &s.machine.sys;
            let pac = m.expansion.island.c.pac.as_ref().unwrap();
            let mix = pac.mix(pac.video(), &m.config.sides);
            assert!(mix.hold && !mix.blank);
            assert_eq!(mix.second, selector == 1);
            assert_eq!(mix.picture.unwrap().side, [1; 32]);
            s.load(&mut slot).unwrap();
        }
    }
}

#[test]
fn t2b_fault_replay_retains_exactly_the_field_prefix() {
    use crate::av::{FieldWriter, PixelCode, SourceLine, SourceSpan};
    struct Offline;
    impl FrameSource for Offline {
        fn identity(&self) -> [u8; 32] {
            [0x67; 32]
        }
        fn media_digest(&self) -> [u8; 32] {
            [0x68; 32]
        }
        fn read(&self, frame: u32, _: &mut Frame) -> Result<(), MediaFault> {
            Err(MediaFault {
                frame,
                container: "test".into(),
                path: "synthetic".into(),
                code: 1,
                reason: "offline".into(),
            })
        }
    }
    let mut s = fixture(false);
    let mut slot = s.slot();
    let interval = s.predict_field().unwrap();
    let end = Time::md(interval.end);
    let mut out = crate::MdOutput::default();
    let mut lines = vec![SourceLine::default(); 320];
    let mut spans = vec![SourceSpan::default(); 4096];
    let mut codes = vec![PixelCode(0); 150_000];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    out.start_ld_field();
    let cut = Time::drive(9 * PAIR + 1);
    assert_eq!(
        s.run_cd_with_output(&mut Play, cut, &mut slot, &mut out, &mut writer, &mut ()),
        RunOutcome::Reached(cut)
    );
    input(&mut s, 2, 4, cut.edge);
    let source = core::mem::replace(&mut s.machine.sys.config.sides[0].analog, Arc::new(Offline));
    let stop = s.run_cd_with_output(&mut Play, end, &mut slot, &mut out, &mut writer, &mut ());
    assert!(matches!(stop, RunOutcome::MediaFault { cut, .. } if cut == Time::drive(10 * PAIR)));
    s.machine.sys.config.sides[0].analog = source;
    assert_eq!(
        s.run_cd_with_output(&mut Play, end, &mut slot, &mut out, &mut writer, &mut ()),
        RunOutcome::Reached(end)
    );
    let field = writer.finish(s.field_info(0, interval));
    assert!(out.ld_video(&field).is_some());
}
