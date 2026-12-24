// SPDX-License-Identifier: MPL-2.0
//! The `BupChip` on the board, with music made for these tests.

use alloc::{vec, vec::Vec};
use core::{num::NonZeroU64, ops::ControlFlow};

use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};
use top_cart::a7800::{Mapper, Ram, RamDecode, Window};
use top_time::Time;

use super::{
    A7800, A7800Ext, A7800StateExt, A7800TimingProfile, Bios, BiosRole, BoardConfig, BusMaster,
    Config, HscMedia, PowerOnError, SaveMedia, System,
    bupchip::{Board, BupChip, Music},
};

const PORT: u16 = 0x8007;
/// The ROM byte below the port.
const ROM: u8 = 0x5a;
/// Play song 0.
const PLAY: u8 = 0x80;

fn chunk(letters: [u8; 4], entry: &[u8], payload: &[u8]) -> Vec<u8> {
    [&letters, &1_u32.to_le_bytes()[..], entry, payload].concat()
}

/// One looped ramp of 64 values and a song that holds a note.
fn music(peak: i8) -> Music {
    let words =
        |fields: &[u32]| -> Vec<u8> { fields.iter().flat_map(|f| f.to_le_bytes()).collect() };
    let ramp: Vec<u8> = (0..64).map(|i| (peak - i).to_le_bytes()[0]).collect();
    let samples = chunk(*b"CSMP", &words(&[24, 64, 48_000 << 16, 256 << 16]), &ramp);
    let instruments = chunk(
        *b"CINS",
        &words(&[0, 20, 0]),
        &[3, 127, 0, 0, 2, 0, 0, 64, 0, 0xff, 0xff, 0],
    );
    let song = chunk(
        *b"CMUS",
        &[&[1], &13_u32.to_le_bytes()[..]].concat(),
        &[3, 69, 0xff, 0xff, 13],
    );
    Music::new(Board::Souper, &samples, &instruments, &[&song]).unwrap()
}

fn config(region: A7800TimingProfile, mapper: Mapper) -> Config {
    Config {
        cartridge: BoardConfig {
            region: match region {
                A7800TimingProfile::Ntsc => top_cart::a7800::Region::Ntsc,
                A7800TimingProfile::Pal => top_cart::a7800::Region::Pal,
            },
            mapper,
            window: Window::Ram(Ram {
                capacity: 0x8000,
                decode: RamDecode::SouperPaged,
                battery: false,
            }),
            ..BoardConfig::default()
        },
        ..Config::default()
    }
}

/// A Souper cartridge whose boot program sends one Play command.
fn board(region: A7800TimingProfile, music: Option<&Music>) -> System<A7800> {
    let len = BiosRole::for_region(region).image_len();
    let base = u16::MAX - u16::try_from(len - 1).unwrap();
    // MARIA on, or the whole address space decodes as a 2600.
    let mut program = vec![0xa9, 2, 0x85, 1];
    program.extend([0xa9, PLAY, 0x8d, 7, 0x80, 0x8d, 7, 0x80, 0x4c]);
    program.extend((base + 12).to_le_bytes());
    let mut image = vec![0xea; len];
    image[..program.len()].copy_from_slice(&program);
    image[len - 4..len - 2].copy_from_slice(&base.to_le_bytes());
    A7800::power_on_expanded(
        config(region, Mapper::Souper),
        &vec![ROM; 0x8_0000],
        Bios::synthetic(&image),
        NonZeroU64::MIN,
        None,
        SaveMedia {
            hsc: HscMedia::default(),
            eeprom: None,
            bupchip: music,
        },
    )
    .unwrap()
}

#[derive(Default)]
struct Pcm(Vec<[i16; 2]>);

impl FrameSink for Pcm {
    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.first, self.0.len() as u64);
        self.0.extend_from_slice(batch.frames);
    }
}

fn play(system: &mut System<A7800>, end: u64) -> Vec<[i16; 2]> {
    let mut pcm = Pcm::default();
    system
        .a7800_run_until_av(Time::a7800(end), &mut pcm)
        .unwrap();
    pcm.0
}

fn positional(system: &System<A7800>) -> Vec<u8> {
    let mut state = vec![0; system.a7800_positional_len()];
    system
        .a7800_encode(&mut state, &mut system.state_scratch())
        .unwrap();
    state
}

#[test]
fn guest_writes_play_the_same_frames_on_both_consoles() {
    let music = music(120);
    // The boot program sends its command between the first two PCM edges.
    let mut device = BupChip::new(music.clone());
    let mut expected = vec![[0; 2]];
    for frame in 0..2000 {
        device.clock();
        if frame == 0 {
            device.write(PORT, PLAY);
            device.write(PORT, PLAY);
        }
        expected.push([i16::try_from(device.level() / 2).unwrap(); 2]);
    }
    assert!(expected[..200].iter().all(|&frame| frame == [0; 2]));
    assert!(expected[300..].windows(2).any(|pair| pair[0] != pair[1]));
    for region in [A7800TimingProfile::Ntsc, A7800TimingProfile::Pal] {
        let mut system = board(region, Some(&music));
        let hz = system.a7800_timebase().ticks_per_second();
        // 1500 frames of 48 kHz on either master clock.
        let pcm = play(&mut system, hz / 32);
        assert!(pcm.len() >= 1500);
        assert_eq!(pcm, expected[..pcm.len()], "{region:?}");
        // The port has no read side.
        assert_eq!(system.a7800_peek(BusMaster::Sally, PORT), ROM);
        // Without music data the cartridge has no device and stays silent.
        let mut silent = board(region, None);
        assert!(silent.a7800_bupchip().is_none());
        assert!(
            play(&mut silent, hz / 32)
                .iter()
                .all(|&frame| frame == [0; 2])
        );
    }
}

#[test]
fn batched_and_observed_runs_agree() {
    let music = music(120);
    let mut fast = board(A7800TimingProfile::Ntsc, Some(&music));
    let mut exact = board(A7800TimingProfile::Ntsc, Some(&music));
    let (mut a, mut b) = (Pcm::default(), Pcm::default());
    for end in [1, 25_001, 77_777, 200_000, 400_003, 2_000_011] {
        let end = Time::a7800(end);
        fast.a7800_run_until_av(end, &mut a).unwrap();
        exact
            .a7800_run_observed(end, Some(&mut b), &mut |_| ControlFlow::Continue(()))
            .unwrap();
        assert_eq!(positional(&fast), positional(&exact));
    }
    assert_eq!(a.0, b.0);
    assert!(a.0.iter().any(|&frame| frame != [0; 2]));
}

#[test]
fn states_continue_the_song_and_belong_to_its_music() {
    let ours = music(120);
    let mut system = board(A7800TimingProfile::Ntsc, Some(&ours));
    system.a7800_run_until(Time::a7800(150_001)).unwrap();
    let state = positional(&system);
    let mut tools = system.a7800_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let used = system.a7800_save_file(&mut file, &mut tools).unwrap();
    system.a7800_run_until(Time::a7800(400_000)).unwrap();
    let end = positional(&system);
    assert_ne!(state, end);

    for from_file in [false, true] {
        let load = |target: &mut System<A7800>| {
            if from_file {
                let mut tools = target.a7800_file_tools().unwrap();
                target
                    .a7800_load_file(&file[..used], &mut tools)
                    .map(|_| ())
                    .map_err(|_| ())
            } else {
                target
                    .a7800_decode(&state, &mut target.state_scratch())
                    .map_err(|_| ())
            }
        };
        let mut again = board(A7800TimingProfile::Ntsc, Some(&ours));
        load(&mut again).unwrap();
        again.a7800_run_until(Time::a7800(400_000)).unwrap();
        assert_eq!(positional(&again), end);

        // Other music, or none, is another machine.
        load(&mut board(A7800TimingProfile::Ntsc, Some(&music(100)))).unwrap_err();
        load(&mut board(A7800TimingProfile::Ntsc, None)).unwrap_err();
    }
}

#[test]
fn music_needs_the_souper_board() {
    let mut config = config(A7800TimingProfile::Ntsc, Mapper::Linear);
    config.cartridge.window = Window::Unclaimed;
    let refused = A7800::power_on_expanded(
        config,
        &vec![ROM; 0x8000],
        Bios::synthetic(&[0xea; 4096]),
        NonZeroU64::MIN,
        None,
        SaveMedia {
            bupchip: Some(&music(120)),
            ..SaveMedia::default()
        },
    );
    assert!(matches!(refused, Err(PowerOnError::UnsupportedScheme(_))));
}
