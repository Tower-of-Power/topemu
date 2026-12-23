// SPDX-License-Identifier: MPL-2.0
//! Command contract of `crates/top-cart/src/megasd.rs`. Official unless a test
//! comment gives another confidence level.
use top_bus::{CycleKind, CycleReq, Device, Size};
use top_cart::{
    Board, CartScalars, Cartridge, Format, Image,
    megasd::{Config, State, Track},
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
    cart_with(config, &tracks())
}
fn cart_with(config: Option<Config>, tracks: &[Track]) -> Cartridge {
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
        cart.install_megasd_tracks(tracks).unwrap();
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
    c.advance_to(Time::md(tick + 1));
}
fn parameters(c: &mut Cartridge, values: &[u32], tick: u64) {
    for (off, value) in (0_u32..).step_by(4).zip(values) {
        let high = u16::try_from(value >> 16).unwrap();
        let low = u16::try_from(value & 0xffff).unwrap();
        write(c, DATA + off, Size::Word, high, tick);
        write(c, DATA + off + 2, Size::Word, low, tick);
    }
}
/// Run a command that must change nothing but the command record itself.
fn ignored(c: &mut Cartridge, word: u16, tick: u64) {
    let before = *c.megasd_state().unwrap();
    command(c, word, tick);
    let after = *c.megasd_state().unwrap();
    assert_eq!(
        after,
        State {
            command: after.command,
            parameters: after.parameters,
            completion_tick: after.completion_tick,
            ..before
        },
        "command {word:04x}"
    );
}
fn round_trip(c: &Cartridge) -> CartScalars {
    let mut saved = CartScalars::power_on();
    c.save_scalars(&mut saved);
    let mut bytes = Bytes(vec![]);
    saved.put_file(&mut bytes);
    let mut decoded = CartScalars::power_on();
    decoded.get_file(&mut bytes.0.as_slice()).unwrap();
    Cartridge::validate(&decoded, c.config()).unwrap();
    decoded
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
    // Consensus: the key port reads back its key while open, and a byte write
    // to either lane changes nothing.
    assert_eq!(read(&c, KEY), 0xcd54);
    for (addr, value) in [(KEY, 0), (KEY + 1, 0), (KEY, 0xcd), (KEY + 1, 0x54)] {
        write(&mut c, addr, Size::Byte, value, 2000);
        assert_eq!(read(&c, KEY - 4), 0x4241);
    }
    write(&mut c, KEY, Size::Word, 0xcd55, 2000);
    assert_eq!(read(&c, KEY), 0xa5a5);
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
fn a_command_is_ready_before_the_next_bus_cycle() {
    // Note 3, single-source (GPGX): software never observes busy.
    let mut c = cart(Some(config()));
    write(&mut c, KEY, Size::Word, 0xcd54, 0);
    write(&mut c, CMD, Size::Word, 0x1201, 100);
    assert_eq!(c.next_output_change(), Time::md(101));
    c.advance_to(Time::md(101));
    assert_eq!(read(&c, CMD), 0);
    write(&mut c, CMD, Size::Word, 0x1300, 102);
    c.advance_to(Time::md(103));
    assert_eq!(read(&c, CMD), 0);
    let s = c.megasd_state().unwrap();
    assert_eq!((s.play, s.looping, s.rejected_busy), (2, true, 0));
}
#[test]
fn pending_edge_closed_overlay_and_snapshot_roundtrip() {
    // Note 3, single-source (GPGX). A later edge from an older save is covered
    // by the unit tests beside the device.
    let cfg = config();
    let mut c = cart(Some(cfg));
    write(&mut c, KEY, Size::Word, 0xcd54, 0);
    write(&mut c, CMD, Size::Byte, 0x11, 0);
    assert!(!c.megasd_state().unwrap().pending);
    write(&mut c, CMD, Size::Word, 0x1201, 100);
    assert_eq!(read(&c, CMD), 0x0100);
    write(&mut c, CMD, Size::Word, 0x1300, 100);
    write(&mut c, KEY, Size::Word, 0, 100);
    assert_eq!(c.next_output_change(), Time::md(101));
    c.advance_to(Time::md(100));
    assert_eq!(c.megasd_state().unwrap().play, 0);
    let mut restored = cart(Some(cfg));
    restored.load_scalars(&round_trip(&c));
    for c in [&mut c, &mut restored] {
        c.advance_to(Time::md(101));
    }
    assert_eq!(c.megasd_state(), restored.megasd_state());
    let s = c.megasd_state().unwrap();
    assert_eq!((s.play, s.rejected_busy), (1, 1));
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
            write(&mut original, KEY, Size::Word, 0, 100);
        }
        let decoded = round_trip(&original);
        let mut restored = cart(Some(cfg));
        if !overlay {
            write(&mut restored, KEY, Size::Word, 0xcd54, 0);
        }
        restored.load_scalars(&decoded);
        assert_eq!(restored.next_output_change(), Time::md(101));
        assert_eq!(restored.device_window(), original.device_window());
        assert_eq!(restored.megasd_state(), original.megasd_state());
    }
}

#[test]
fn unsupported_is_visible_and_never_fabricates_data_or_success() {
    // Note 3, single-source (GPGX): file commands answer 0, while data commands
    // without a data track and undefined opcodes keep the previous response.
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
        assert_eq!(s.response, u16::from(!(0x1c..=0x21).contains(&op)));
        assert_eq!(&s.shared[..2], &[0xbe, 0xef]);
        assert_eq!(s.play, 1);
    }
    command(&mut c, 0x1163, 46000);
    assert_eq!(c.megasd_state().unwrap().invalid_requests, 1);
    let cfg = Config {
        firmware: 5,
        ..config()
    };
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
                (4001, 0x60)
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
    // Shared parameter writes after the command cannot alter the accepted range.
    for (off, value) in [(0, 150), (4, 240), (8, 160)] {
        write(&mut c, DATA + off, Size::Word, 0, 10000);
        write(&mut c, DATA + off + 2, Size::Word, value, 10000);
    }
    write(&mut c, CMD, Size::Word, 0x1b01, 10000);
    write(&mut c, DATA + 2, Size::Word, 200, 10000);
    c.advance_to(Time::md(10001));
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
    parameters(&mut c, &[150, 240, 160], 2000);
    command(&mut c, 0x1b01, 2000);
    let state = c.megasd_state().unwrap();
    assert_eq!((state.play, state.invalid_requests), (0, 2));
    c.install_megasd_tracks(&tracks()).unwrap();
    assert!(!c.megasd_state().unwrap().tracks_not_installed);
    c.reset();
    assert!(!c.megasd_state().unwrap().tracks_not_installed);
}

#[test]
fn resume_and_volume_leave_a_running_fade_in_place() {
    // Note 4, single-source (GPGX).
    let mut c = cart(Some(config()));
    write(&mut c, KEY, Size::Word, 0xcd54, 0);
    command(&mut c, 0x1101, 0);
    command(&mut c, 0x1396, 2000);
    ignored(&mut c, 0x1400, 3000);
    command(&mut c, 0x1580, 4000);
    let s = c.megasd_state().unwrap();
    assert_eq!((s.play, s.fade_sectors, s.fade_start_tick), (1, 150, 2001));
    assert_eq!((s.volume, s.fade_start_volume), (0x80, 0x80));
    // A second request restarts the envelope; parameter 0 cancels it.
    command(&mut c, 0x1310, 5000);
    let s = c.megasd_state().unwrap();
    assert_eq!((s.play, s.fade_sectors, s.fade_start_tick), (1, 16, 5001));
    command(&mut c, 0x1300, 6000);
    let s = c.megasd_state().unwrap();
    assert_eq!((s.play, s.fade_sectors, s.volume), (2, 0, 0x80));
}

#[test]
fn pause_acts_only_while_playing_and_resume_only_while_paused() {
    // Note 4, single-source (GPGX).
    let mut c = cart(Some(config()));
    write(&mut c, KEY, Size::Word, 0xcd54, 0);
    for (i, word) in [0x1300, 0x1396, 0x1400].into_iter().enumerate() {
        ignored(&mut c, word, i as u64 * 10);
    }
    command(&mut c, 0x1101, 1000);
    ignored(&mut c, 0x1400, 1100);
    command(&mut c, 0x1300, 2000);
    assert_eq!(c.megasd_state().unwrap().play, 2);
    ignored(&mut c, 0x1300, 3000);
    ignored(&mut c, 0x1396, 4000);
    command(&mut c, 0x1400, 5000);
    let s = c.megasd_state().unwrap();
    assert_eq!((s.play, s.fade_sectors), (1, 0));
}

#[test]
fn reset_closes_the_overlay_and_restores_the_register_defaults() {
    // Note 3: overlay official; response and playback consensus; shared area
    // and volume single-source (GPGX).
    let mut c = cart(Some(config()));
    let cold = *c.megasd_state().unwrap();
    assert_eq!((cold.volume, cold.response, cold.play), (255, 0, 0));
    assert!(!cold.overlay && !cold.pending && cold.shared == [0; 2048]);
    write(&mut c, KEY, Size::Word, 0xcd54, 0);
    parameters(&mut c, &[0x1234_5678], 0);
    for (i, word) in [0x1201, 0x1600, 0x1540, 0x1396, 0x1700, 0x1163]
        .into_iter()
        .enumerate()
    {
        command(&mut c, word, 100 + i as u64 * 10);
    }
    assert_eq!(c.megasd_state().unwrap().response, 1);
    c.reset();
    assert_eq!(*c.megasd_state().unwrap(), cold);
}

#[test]
fn track_loop_offset_past_the_end_loops_from_the_track_start() {
    // Note 7, single-source (GPGX).
    let mut c = cart(Some(config()));
    write(&mut c, KEY, Size::Word, 0xcd54, 0);
    for (i, (offset, expected)) in [(99, 249), (100, 150), (u32::MAX, 150)]
        .into_iter()
        .enumerate()
    {
        let tick = i as u64 * 100;
        parameters(&mut c, &[offset], tick);
        command(&mut c, 0x1a01, tick);
        let s = c.megasd_state().unwrap();
        assert_eq!((s.play, s.looping, s.loop_sector), (1, true, expected));
        assert_eq!(s.invalid_requests, 0);
    }
}

#[test]
fn sector_ranges_are_corrected_against_the_track_list() {
    // Note 7, single-source (GPGX); accepting a loop sector in a later track
    // follows the manual, which states no limit.
    let track = |start_sector, length_sectors, cue_loop, cue_offset_sectors| Track {
        start_sector,
        length_sectors,
        cue_loop,
        cue_offset_sectors,
    };
    let tracks = [
        track(150, 100, 0, 0),
        Track::default(), // Absent CUE number.
        track(260, 100, 0, 0),
        track(360, 100, 1, 7),
        track(460, 50, 2, 0),
    ];
    let mut c = cart_with(Some(Config::default().with_tracks(&tracks)), &tracks);
    write(&mut c, KEY, Size::Word, 0xcd54, 0);
    // (parameter, start, end, loop) -> (start, end, looping, loop, from CUE)
    let cases = [
        // End past the last track is clamped.
        ((1, 160, 9999, 170), (160, 510, true, 170, false)),
        ((1, 160, u32::MAX, 170), (160, 510, true, 170, false)),
        // End at or before the start selects the end of the start track.
        ((1, 160, 160, 170), (160, 250, true, 170, false)),
        ((1, 160, 0, 170), (160, 250, true, 170, false)),
        // A start outside every track moves to the next one, over the hole too.
        ((1, 0, 200, 170), (150, 200, true, 170, false)),
        ((1, 0, 120, 170), (150, 250, true, 170, false)),
        ((1, 255, 300, 262), (260, 300, true, 262, false)),
        // The loop sector may precede the start or lie in a later track.
        ((1, 160, 200, 150), (160, 200, true, 150, false)),
        ((1, 160, 400, 300), (160, 400, true, 300, false)),
        // Otherwise it falls back to the start track's first sector.
        ((1, 160, 200, 149), (160, 200, true, 150, false)),
        ((1, 160, 200, 200), (160, 200, true, 150, false)),
        ((1, 160, 200, u32::MAX), (160, 200, true, 150, false)),
        // Only bit 0 of the parameter counts.
        ((3, 160, 200, 170), (160, 200, true, 170, false)),
        ((2, 160, 200, 170), (160, 200, false, 170, false)),
        // The start track's CUE comment wins, with the same loop bounds.
        ((0, 370, 400, 380), (370, 400, true, 367, true)),
        ((1, 362, 365, 363), (362, 365, true, 360, true)),
        ((1, 470, 480, 475), (470, 480, false, 460, true)),
    ];
    let mut tick = 100;
    for ((param, start, end, restart), expected) in cases {
        parameters(&mut c, &[start, end, restart], tick);
        command(&mut c, 0x1b00 | param, tick);
        let s = c.megasd_state().unwrap();
        assert_eq!(
            (
                s.start_sector,
                s.end_sector,
                s.looping,
                s.loop_sector,
                s.loop_from_cue
            ),
            expected,
            "param {param}, start {start}, end {end}, loop {restart}"
        );
        assert_eq!((s.source, s.play, s.invalid_requests), (2, 1, 0));
        assert_eq!(s.cursor.position, u64::from(s.start_sector) * 588);
        round_trip(&c);
        tick += 100;
    }
    // A start at or past the end of the last track selects nothing.
    for (i, start) in [510, u32::MAX].into_iter().enumerate() {
        let before = *c.megasd_state().unwrap();
        parameters(&mut c, &[start, 520, 0], tick);
        command(&mut c, 0x1b01, tick);
        let s = c.megasd_state().unwrap();
        assert_eq!(usize::try_from(s.invalid_requests).unwrap(), i + 1);
        assert_eq!(
            (s.play, s.start_sector, s.end_sector, s.response),
            (1, before.start_sector, before.end_sector, before.response)
        );
        tick += 100;
    }
}

#[test]
fn rom_runs_leave_the_megasd_board_to_the_general_path() {
    let c = Cartridge::new(
        Image::load(&[0x5a; 0x400], Format::Raw).unwrap(),
        Board {
            megasd: Some(config()),
            ..Board::linear(160_000)
        },
        *b"test",
    )
    .unwrap();
    assert_eq!(c.rom_run(0x100, 16), None);
}
