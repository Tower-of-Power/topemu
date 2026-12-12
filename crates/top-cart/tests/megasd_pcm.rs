// SPDX-License-Identifier: MPL-2.0
//! Spec §§2–3 plus explicitly provisional HACK-0020 audio policies.
use top_bus::{CycleKind, CycleReq, Device, Size};
use top_cart::{
    Board, CartScalars, Cartridge, Format, Image,
    megasd::{Config, State, Track},
};
use top_state::{Pod, Stateful};
use top_time::Time;
const KEY: u32 = 0x03_f7fa;
const COMMAND: u32 = 0x03_f7fe;
const SHARED: u32 = 0x03_f800;
const RATE: u64 = 44_100;
const SECTOR: u64 = 588;
fn request(addr: u32, kind: CycleKind, data: u16) -> CycleReq {
    CycleReq {
        addr,
        kind,
        size: Size::Word,
        data: data.into(),
        ..CycleReq::default()
    }
}
fn write(cart: &mut Cartridge, addr: u32, value: u16, tick: u64) {
    cart.apply(&request(addr, CycleKind::Write, value), Time::md(tick));
}
fn command(cart: &mut Cartridge, value: u16, tick: u64) -> u64 {
    write(cart, COMMAND, value, tick);
    let complete = tick + 1152;
    cart.advance_to(Time::md(complete));
    complete
}
fn fixture(hz: u64, cue_loop: u8) -> Cartridge {
    let tracks = [Track {
        start_sector: 150,
        length_sectors: 2,
        cue_loop,
        cue_offset_sectors: u32::from(cue_loop == 1),
    }];
    let config = Config::default().with_tracks(&tracks);
    let mut cart = Cartridge::new(
        Image::load(&vec![0xa5; 0x40000], Format::Raw).unwrap(),
        Board {
            megasd: Some(config),
            ..Board::linear(u32::try_from(hz / 1000).unwrap())
        },
        *b"test",
    )
    .unwrap();
    cart.install_megasd_tracks(&tracks).unwrap();
    cart.enable_megasd_pcm(hz, 0).unwrap();
    write(&mut cart, KEY, 0xcd54, 0);
    cart
}
fn state(cart: &Cartridge) -> &State {
    cart.megasd_state().unwrap()
}
fn edge(n: u64, hz: u64) -> u64 {
    (n * hz).div_ceil(RATE)
}
fn snapshot(cart: &Cartridge) -> CartScalars {
    struct Bytes(Vec<u8>);
    impl top_state::Put for Bytes {
        fn put(&mut self, data: &[u8]) {
            self.0.extend_from_slice(data);
        }
    }
    let mut src = CartScalars::power_on();
    cart.save_scalars(&mut src);
    let mut bytes = Bytes(vec![]);
    src.put_file(&mut bytes);
    let mut decoded = CartScalars::power_on();
    decoded.get_file(&mut bytes.0.as_slice()).unwrap();
    Cartridge::validate(&decoded, cart.config()).unwrap();
    decoded
}
#[test]
fn one_shot_and_offset_range_cue_loops_have_exact_edges_and_native_samples() {
    for hz in [161_079_525, 159_610_272] {
        let mut cart = fixture(hz, 0);
        let start = command(&mut cart, 0x1101, 0);
        let mut bytes = Vec::new();
        for n in 0..2 * SECTOR {
            cart.advance_to(Time::md(start + edge(n, hz)));
            let s = state(&cart);
            assert_eq!(s.cursor.position, 150 * SECTOR + n);
            let tone = [
                if n % 20 < 10 { 12000 } else { -12000 },
                if n % 14 < 7 { -6000 } else { 6000 },
            ];
            let level = s.pcm_level(tone);
            assert_eq!(level, tone.map(i32::from));
            for v in level {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        // Independent expected PCM bytes, indexed by source sample rather than time.
        let expected: Vec<u8> = (0..1176)
            .flat_map(|n| {
                let left: i32 = if n % 20 < 10 { 12000 } else { -12000 };
                let right: i32 = if n % 14 < 7 { -6000 } else { 6000 };
                [left.to_le_bytes(), right.to_le_bytes()].concat()
            })
            .collect();
        assert_eq!(top_state::xxh64(0, &bytes), top_state::xxh64(0, &expected));
        let end = start + edge(1176, hz);
        assert_eq!(cart.next_output_change(), Time::md(end));
        cart.advance_to(Time::md(end - 1));
        assert_eq!(state(&cart).play, 1);
        cart.advance_to(Time::md(end));
        assert_eq!(
            (state(&cart).play, state(&cart).cursor.transition_tick),
            (3, end)
        );
        command(&mut cart, 0x1600, end + 1);
        assert_eq!(state(&cart).response, 0);
        for (opcode, cue, offset) in [
            (0x1201, 0, 0),
            (0x1a01, 0, 1),
            (0x1101, 1, 1),
            (0x1b01, 0, 1),
        ] {
            let mut cart = fixture(hz, cue);
            write(&mut cart, SHARED, 0, 0);
            write(&mut cart, SHARED + 2, 1, 0);
            if opcode == 0x1b01 {
                for (off, value) in [(0, 150), (4, 152), (8, 151)] {
                    write(&mut cart, SHARED + off, 0, 0);
                    write(&mut cart, SHARED + off + 2, value, 0);
                }
            }
            let start = command(&mut cart, opcode, 0);
            let first_loop = start + edge(1176, hz);
            cart.advance_to(Time::md(first_loop));
            assert_eq!(state(&cart).cursor.position, (150 + offset) * SECTOR);
            assert_eq!(
                (
                    state(&cart).cursor.loops,
                    state(&cart).cursor.transition_tick
                ),
                (1, first_loop)
            );
            let loop_length = (2 - offset) * SECTOR;
            cart.advance_to(Time::md(start + edge(1176 + 3 * loop_length + 13, hz)));
            assert_eq!(state(&cart).cursor.position, (150 + offset) * SECTOR + 13);
            assert_eq!(state(&cart).cursor.loops, 4);
        }
        let mut once = fixture(hz, 2);
        let start = command(&mut once, 0x1201, 0);
        once.advance_to(Time::md(start + edge(1176, hz)));
        assert_eq!(state(&once).play, 3, "CUE NOLOOP overrides loop command");
    }
}
#[test]
fn pause_volume_fade_and_all_intermediate_savestates_replay_identically() {
    for hz in [161_079_525, 159_610_272] {
        for point in 0..5 {
            let mut cart = fixture(hz, 0);
            write(&mut cart, COMMAND, 0x1201, 0);
            let cut = match point {
                0 => 700, // command busy
                1 => {
                    cart.advance_to(Time::md(1152));
                    command(&mut cart, 0x1301, 2000) + hz / 150
                } // fading
                2 => {
                    cart.advance_to(Time::md(1152));
                    command(&mut cart, 0x1300, 9000) + 10_000
                } // paused with a fraction
                3 => 1152 + edge(1176, hz) - 1, // immediately before loop
                _ => {
                    cart.advance_to(Time::md(1152));
                    command(&mut cart, 0x1101, 2000) + edge(1176, hz) - 1
                } // before end
            };
            cart.advance_to(Time::md(cut));
            let saved = snapshot(&cart);
            let mut restored = fixture(hz, 0);
            restored.load_scalars(&saved);
            for to in [cut + 1, cut + hz / 20, cut + hz / 10] {
                cart.advance_to(Time::md(to));
                restored.advance_to(Time::md(to));
                assert_eq!(state(&cart), state(&restored));
                assert_eq!(
                    state(&cart).pcm_level([12000, -6000]),
                    state(&restored).pcm_level([12000, -6000])
                );
            }
        }
        let mut cart = fixture(hz, 0);
        command(&mut cart, 0x1201, 0);
        let pause = command(&mut cart, 0x1300, 9000);
        let held = state(&cart).cursor;
        assert_eq!(held.transition_tick, pause);
        cart.advance_to(Time::md(pause + hz));
        assert_eq!(
            (state(&cart).cursor.position, state(&cart).cursor.phase),
            (held.position, held.phase)
        );
        assert_eq!(state(&cart).pcm_level([12000, -6000]), [0, 0]);
        command(&mut cart, 0x1400, pause + hz + 1);
        let volume = command(&mut cart, 0x1580, pause + hz + 2000);
        assert_eq!(state(&cart).pcm_level([12000, -6000]), [6023, -3011]);
        let fade = command(&mut cart, 0x1301, volume + 1);
        let fade_end = fade + hz.div_ceil(75);
        cart.advance_to(Time::md(fade_end - 1));
        assert_eq!(state(&cart).play, 1);
        cart.advance_to(Time::md(fade_end));
        assert_eq!(
            (state(&cart).play, state(&cart).cursor.transition_tick),
            (2, fade_end)
        );
        command(&mut cart, 0x1400, fade_end + 1);
        assert_eq!(state(&cart).pcm_level([12000, -6000]), [6023, -3011]);
    }
}
#[test]
fn dynamic_overlay_fast_path_and_plain_cartridges_are_bit_identical() {
    let rom: Vec<u8> = (0..0x40_0000_u32).map(|i| i.to_le_bytes()[0]).collect();
    let mut plain = Cartridge::new(
        Image::load(&rom, Format::Raw).unwrap(),
        Board::linear(1),
        *b"test",
    )
    .unwrap();
    let mut mdplus = Cartridge::new(
        Image::load(&rom, Format::Raw).unwrap(),
        Board {
            megasd: Some(Config::default()),
            ..Board::linear(1)
        },
        *b"test",
    )
    .unwrap();
    for open in [false, true, false] {
        write(&mut mdplus, KEY, if open { 0xcd54 } else { 0 }, 0);
        assert_eq!(plain.device_window(), 0x40_0000..0x40_0000);
        for address in (0..0x40_0000).step_by(2) {
            let req = request(address, CycleKind::Read, 0);
            let expected = plain.read_driven(&req, Time::md(0));
            assert_eq!(plain.linear_rom(address).unwrap().read(&req), expected);
            let overlay = open && (0x03_f7f6..0x04_0000).contains(&address);
            assert_eq!(mdplus.linear_rom(address).is_none(), overlay);
            if !overlay {
                assert_eq!(mdplus.linear_rom(address).unwrap().read(&req), expected);
            }
        }
    }
    // Writes still use the device path even while ROM reads are certified.
    write(&mut plain, KEY, 0xcd54, 0);
    assert!(plain.megasd_state().is_none());
}
