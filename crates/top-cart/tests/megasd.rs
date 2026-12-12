// SPDX-License-Identifier: MPL-2.0
//! Official command contract plus explicitly tagged HACK-0020 policy tests.
use top_bus::{CycleKind, CycleReq, Device, Size};
use top_cart::{
    Board, CartScalars, Cartridge, Format, Image,
    megasd::{COMMAND_MASTER_CYCLES, Config, Track},
};
use top_state::{Pod, Stateful};
use top_time::Time;
struct Bytes(Vec<u8>);
impl top_state::Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}
const KEY: u32 = 0x3f7fa;
const CMD: u32 = 0x3f7fe;
const DATA: u32 = 0x3f800;
fn tracks() -> [Track; 2] {
    [
        Track {
            start_sector: 150,
            length_sectors: 100,
            ..Track::default()
        },
        Track {
            start_sector: 250,
            length_sectors: 100,
            cue_loop: 1,
            cue_offset_sectors: 7,
        },
    ]
}
fn config() -> Config {
    Config {
        pack_fingerprint: [42; 32],
        ..Config::default()
    }
    .with_tracks(&tracks())
}
fn cart(config: Option<Config>) -> Cartridge {
    let mut cart = Cartridge::new(
        Image::load(&vec![0xa5; 0x40000], Format::Raw).unwrap(),
        Board {
            megasd: config,
            ..Board::linear(160_000)
        },
        *b"test",
    )
    .unwrap();
    if config.is_some() {
        cart.install_megasd_tracks(&tracks()).unwrap();
    }
    cart
}
fn req(addr: u32, size: Size, data: u16, kind: CycleKind) -> CycleReq {
    CycleReq {
        addr,
        size,
        data: data.into(),
        kind,
        ..CycleReq::default()
    }
}
fn write(c: &mut Cartridge, addr: u32, size: Size, data: u16, tick: u64) {
    c.apply(&req(addr, size, data, CycleKind::Write), Time::md(tick));
}
fn read(c: &Cartridge, addr: u32) -> u16 {
    c.read_driven(&req(addr, Size::Word, 0, CycleKind::Read), Time::md(0))
        .data
}
fn command(c: &mut Cartridge, word: u16, tick: u64) {
    write(c, CMD, Size::Word, word, tick);
    c.advance_to(Time::md(tick + COMMAND_MASTER_CYCLES * 3));
}
#[test]
fn overlay_lanes_ids_shared_and_version() {
    let mut c = cart(Some(config()));
    assert_eq!(read(&c, KEY - 4), 0xa5a5);
    assert!(!c.debug_port(KEY - 4));
    assert!(!c.debug_port(0x03_ffff));
    write(&mut c, KEY, Size::Byte, 0xcd, 0);
    write(&mut c, KEY + 1, Size::Byte, 0x54, 0);
    assert_eq!(read(&c, KEY - 4), 0xa5a5);
    write(&mut c, KEY, Size::Word, 0xcd54, 0);
    assert_eq!(read(&c, KEY - 4), 0x4241);
    assert!(c.debug_port(KEY - 4));
    assert!(c.debug_port(0x03_ffff));
    assert_eq!(read(&c, KEY - 2), 0x5445);
    for i in (0..2048).step_by(2) {
        write(
            &mut c,
            DATA + i,
            Size::Word,
            u16::try_from(i).unwrap() ^ 0xabcd,
            0,
        );
    }
    write(&mut c, KEY, Size::Word, 0, 0);
    assert_eq!(read(&c, DATA), 0xa5a5);
    assert!(!c.debug_port(DATA));
    write(&mut c, KEY, Size::Word, 0xcd54, 0);
    assert_eq!(read(&c, 0x3fffe), 0x07fe ^ 0xabcd);
    command(&mut c, 0x1000, 0);
    assert_eq!(
        &c.megasd_state().unwrap().shared[..16],
        b"MEGASD\x01\x04\x00\x00\xff\xff\x00\x00\x00\x00"
    );
    assert_eq!(read(&c, 0x3fffe), 0x07fe ^ 0xabcd);
    write(&mut c, KEY + 1, Size::Byte, 0x54, 2000);
    assert_eq!(read(&c, KEY - 4), 0xa5a5);
    assert!(cart(None).megasd_state().is_none());
}
#[test]
fn audio_intent_firmware_and_sector_units() {
    for fw in [3, 4] {
        let mut cfg = config();
        cfg.firmware = fw;
        let mut c = cart(Some(cfg));
        write(&mut c, KEY, Size::Word, 0xcd54, 0);
        command(&mut c, 0x1101, 0);
        assert_eq!(
            (
                c.megasd_state().unwrap().play,
                c.megasd_state().unwrap().looping
            ),
            (1, false)
        );
        command(&mut c, 0x1201, 2000);
        assert!(c.megasd_state().unwrap().looping);
        command(&mut c, 0x1300, 4000);
        assert_eq!(c.megasd_state().unwrap().play, 2);
        command(&mut c, 0x1600, 6000);
        assert_eq!(read(&c, KEY + 2), 0);
        command(&mut c, 0x1400, 8000);
        command(&mut c, 0x1600, 10000);
        assert_eq!(read(&c, KEY + 2), u16::from(fw == 4));
        command(&mut c, 0x155a, 12000);
        assert_eq!(c.megasd_state().unwrap().volume, 0x5a);
        command(&mut c, 0x1396, 14000);
        let s = c.megasd_state().unwrap();
        assert_eq!(
            (s.play, s.fade_sectors),
            if fw == 4 { (1, 150) } else { (2, 0) }
        );
        write(&mut c, DATA, Size::Word, 0, 16000);
        write(&mut c, DATA + 2, Size::Word, 12, 16000);
        command(&mut c, 0x1a01, 16000);
        if fw == 4 {
            assert_eq!(c.megasd_state().unwrap().loop_sector, 162);
        } else {
            assert!(c.megasd_state().unwrap().unsupported_opcode(0x1a));
        }
        command(&mut c, 0x1102, 18000);
        let s = c.megasd_state().unwrap();
        assert_eq!(
            (s.looping, s.loop_from_cue, s.loop_sector),
            if fw == 4 {
                (true, true, 257)
            } else {
                (false, false, 250)
            }
        );
        for (off, value) in [(0, 150), (4, 240), (8, 160)] {
            write(&mut c, DATA + off, Size::Word, 0, 20000);
            write(&mut c, DATA + off + 2, Size::Word, value, 20000);
        }
        command(&mut c, 0x1b01, 20000);
        if fw == 4 {
            let s = c.megasd_state().unwrap();
            assert_eq!(
                (
                    s.source,
                    s.start_sector,
                    s.end_sector,
                    s.loop_sector,
                    s.loop_from_cue
                ),
                (2, 150, 240, 160, false)
            );
        } else {
            assert!(c.megasd_state().unwrap().unsupported_opcode(0x1b));
        }
    }
}
#[test]
fn noninstant_busy_closed_overlay_and_pending_snapshot_roundtrip() {
    let cfg = config();
    let mut c = cart(Some(cfg));
    write(&mut c, KEY, Size::Word, 0xcd54, 0);
    write(&mut c, CMD, Size::Byte, 0x11, 0);
    assert!(!c.megasd_state().unwrap().pending);
    write(&mut c, CMD, Size::Word, 0x1201, 100);
    assert_ne!(read(&c, CMD) >> 8, 0);
    write(&mut c, CMD, Size::Word, 0x1300, 101);
    write(&mut c, KEY, Size::Word, 0, 102);
    assert_eq!(c.next_output_change(), Time::md(1252));
    c.advance_to(Time::md(1251));
    assert_eq!(c.megasd_state().unwrap().play, 0);
    let mut state = CartScalars::power_on();
    c.save_scalars(&mut state);
    let mut bytes = Bytes(vec![]);
    state.put_file(&mut bytes);
    let mut decoded = CartScalars::power_on();
    decoded.get_file(&mut bytes.0.as_slice()).unwrap();
    Cartridge::validate(&decoded, c.config()).unwrap();
    let mut restored = cart(Some(cfg));
    restored.load_scalars(&decoded);
    for c in [&mut c, &mut restored] {
        c.advance_to(Time::md(1252));
    }
    assert_eq!(c.megasd_state(), restored.megasd_state());
    let s = c.megasd_state().unwrap();
    assert_eq!((s.play, s.rejected_busy), (1, 1));
    assert!(s.active_hack().is_some());
    let mut other = c.board();
    other.megasd.as_mut().unwrap().pack_fingerprint[0] ^= 1;
    assert_ne!(c.board().fingerprint(0), other.fingerprint(0));
}
#[test]
fn restored_pending_deadline_and_overlay_are_immediate_without_reset() {
    for overlay in [false, true] {
        let cfg = config();
        let mut original = cart(Some(cfg));
        write(&mut original, KEY, Size::Word, 0xcd54, 0);
        write(&mut original, CMD, Size::Word, 0x1201, 100);
        if !overlay {
            write(&mut original, KEY, Size::Word, 0, 101);
        }
        let mut saved = CartScalars::power_on();
        original.save_scalars(&mut saved);
        let mut bytes = Bytes(vec![]);
        saved.put_file(&mut bytes);
        let mut decoded = CartScalars::power_on();
        decoded.get_file(&mut bytes.0.as_slice()).unwrap();
        Cartridge::validate(&decoded, original.config()).unwrap();
        let mut restored = cart(Some(cfg));
        if !overlay {
            write(&mut restored, KEY, Size::Word, 0xcd54, 0);
        }
        restored.load_scalars(&decoded);
        assert_eq!(restored.next_output_change(), Time::md(1252));
        assert_eq!(restored.device_window(), original.device_window());
        assert_eq!(restored.megasd_state(), original.megasd_state());
    }
}

#[test]
fn unsupported_is_visible_and_never_fabricates_data_or_success() {
    let mut c = cart(Some(config()));
    write(&mut c, KEY, Size::Word, 0xcd54, 0);
    command(&mut c, 0x1101, 0);
    command(&mut c, 0x1600, 2000);
    write(&mut c, DATA, Size::Word, 0xbeef, 4000);
    for (i, op) in [0x17, 0x18, 0x19, 0x1c, 0x1d, 0x1e, 0x1f, 0x20, 0x21, 0xff]
        .into_iter()
        .enumerate()
    {
        let tick = 4000 + i as u64 * 4000;
        command(&mut c, 0x1600, tick); // Seed success before each refusal.
        command(&mut c, u16::from(op) << 8, tick + 2000);
        let s = c.megasd_state().unwrap();
        assert!(s.unsupported_opcode(op));
        assert_eq!(s.response, u16::from(!(0x1c..=0x1f).contains(&op)));
        assert_eq!(&s.shared[..2], &[0xbe, 0xef]);
        assert_eq!(s.play, 1);
    }
    command(&mut c, 0x1163, 46000);
    assert_eq!(c.megasd_state().unwrap().invalid_requests, 1);
    c.reset();
    assert!(!c.megasd_state().unwrap().overlay);
    let cfg = config().with_hack(top_cart::megasd::HackId::MegaSdCommandModel, false);
    assert!(
        Cartridge::new(
            Image::load(&[], Format::Raw).unwrap(),
            Board {
                megasd: Some(cfg),
                ..Board::linear(1)
            },
            *b"test"
        )
        .is_err()
    );
}

#[test]
fn frozen_v2_reset_payload() {
    let mut bytes = Bytes(vec![]);
    CartScalars::power_on().put_file(&mut bytes);
    bytes
        .0
        .truncate(bytes.0.len() - 7 - top_cart::megasd::State::FILE_LEN);
    let fixture: Vec<u8> = include_str!("fixtures/cart-v2-reset.hex")
        .trim()
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    assert_eq!(bytes.0, fixture);
}

#[test]
fn cue_no_loop_and_checkpointed_fade_pause_and_parameter_snapshot() {
    let metadata = [Track {
        start_sector: 150,
        length_sectors: 100,
        cue_loop: 2,
        cue_offset_sectors: 0,
    }];
    let cfg = Config::default().with_tracks(&metadata);
    let make = || {
        let mut c = Cartridge::new(
            Image::load(&[], Format::Raw).unwrap(),
            Board {
                megasd: Some(cfg),
                ..Board::linear(160_000)
            },
            *b"test",
        )
        .unwrap();
        c.install_megasd_tracks(&metadata).unwrap();
        c
    };
    let mut c = make();
    write(&mut c, KEY, Size::Word, 0xcd54, 0);
    command(&mut c, 0x1201, 0);
    assert!(!c.megasd_state().unwrap().looping);
    assert!(c.megasd_state().unwrap().loop_from_cue);
    command(&mut c, 0x1560, 2000);
    for (i, cmd) in [0x1396, 0x1300, 0x1400].into_iter().enumerate() {
        command(&mut c, cmd, 4000 + i as u64 * 2000);
        let expected = *c.megasd_state().unwrap();
        if i == 0 {
            assert_eq!(
                (expected.fade_start_tick, expected.fade_start_volume),
                (5152, 0x60)
            );
        }
        let mut scalars = CartScalars::power_on();
        c.save_scalars(&mut scalars);
        let mut wire = Bytes(vec![]);
        scalars.put_file(&mut wire);
        let mut decoded = CartScalars::power_on();
        decoded.get_file(&mut wire.0.as_slice()).unwrap();
        let mut restored = make();
        restored.load_scalars(&decoded);
        assert_eq!(*restored.megasd_state().unwrap(), expected);
    }
    // Shared parameter writes during busy cannot alter the accepted range.
    for (off, value) in [(0, 150), (4, 240), (8, 160)] {
        write(&mut c, DATA + off, Size::Word, 0, 10000);
        write(&mut c, DATA + off + 2, Size::Word, value, 10000);
    }
    write(&mut c, CMD, Size::Word, 0x1b01, 10000);
    write(&mut c, DATA + 2, Size::Word, 200, 10001);
    c.advance_to(Time::md(11152));
    assert_eq!(c.megasd_state().unwrap().start_sector, 150);
    let wrong = [Track {
        start_sector: 151,
        ..metadata[0]
    }];
    assert!(c.install_megasd_tracks(&wrong).is_err());
}

#[test]
fn uninstalled_track_projection_is_a_visible_attachment_diagnostic() {
    let mut c = Cartridge::new(
        Image::load(&[], Format::Raw).unwrap(),
        Board {
            megasd: Some(config()),
            ..Board::linear(160_000)
        },
        *b"test",
    )
    .unwrap();
    assert!(c.megasd_state().unwrap().tracks_not_installed);
    write(&mut c, KEY, Size::Word, 0xcd54, 0);
    command(&mut c, 0x1101, 0);
    let state = c.megasd_state().unwrap();
    assert!(state.tracks_not_installed);
    assert_eq!((state.play, state.invalid_requests), (0, 1));
    c.install_megasd_tracks(&tracks()).unwrap();
    assert!(!c.megasd_state().unwrap().tracks_not_installed);
    c.reset();
    assert!(!c.megasd_state().unwrap().tracks_not_installed);
}

#[test]
fn resume_and_volume_cancel_pending_fade_under_the_registered_policy() {
    let mut c = cart(Some(config()));
    write(&mut c, KEY, Size::Word, 0xcd54, 0);
    command(&mut c, 0x1101, 0);
    for (i, cancel) in [0x1400, 0x1580].into_iter().enumerate() {
        let tick = 2000 + i as u64 * 4000;
        command(&mut c, 0x1396, tick);
        assert_eq!(c.megasd_state().unwrap().fade_sectors, 150);
        command(&mut c, cancel, tick + 2000);
        assert_eq!(c.megasd_state().unwrap().fade_sectors, 0);
        assert_eq!(c.megasd_state().unwrap().play, 1);
    }
}
