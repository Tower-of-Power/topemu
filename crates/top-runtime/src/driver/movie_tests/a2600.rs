// SPDX-License-Identifier: MPL-2.0
//! Movies of the Atari 2600 on the common container (ADR-0042 §4 step 12).
use top_core::a2600::{Config, Controller, Scheme, TapeMedia};
use top_host_api::TapeKey;
use top_session::{A2600_FRAME_CUT, A2600Session, A2600Settings};

use super::*;
use crate::launch::a2600::{A2600Media, from_movie};

const VSYNC: u8 = 0x00;
const VBLANK: u8 = 0x01;
const WSYNC: u8 = 0x02;
const COLUPF: u8 = 0x08;
const COLUBK: u8 = 0x09;
const PF1: u8 = 0x0e;

struct Asm(Vec<u8>);

impl Asm {
    fn at(&self) -> usize {
        self.0.len()
    }

    fn raw(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend_from_slice(bytes);
        self
    }

    fn branch(&mut self, op: u8, target: usize) -> &mut Self {
        let offset = i8::try_from(target.cast_signed() - (self.at().cast_signed() + 2)).unwrap();
        self.raw(&[op, offset.to_le_bytes()[0]])
    }

    fn image(self) -> Vec<u8> {
        let mut image = vec![0xea; 4096];
        image[..self.0.len()].copy_from_slice(&self.0);
        image[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
        image
    }
}

/// Synthetic 262-line frame (with +100 overscan lines on odd frames when
/// `alternate` is set) that reads `SWCHA` into `COLUPF`.
pub(super) fn kernel(alternate: bool) -> Vec<u8> {
    let mut a = Asm(Vec::new());
    a.raw(&[0x78, 0xd8, 0xa2, 0xff, 0x9a]); // SEI CLD LDX #$FF TXS
    a.raw(&[0xa9, 0x00, 0x85, 0x80]); // frame counter
    let frame = a.at();
    a.raw(&[0xa9, 0x02, 0x85, VSYNC]);
    a.raw(&[0x85, WSYNC, 0x85, WSYNC, 0x85, WSYNC]);
    a.raw(&[0xa9, 0x00, 0x85, VSYNC]);
    a.raw(&[0xa2, 37]);
    let blank = a.at();
    a.raw(&[0x85, WSYNC, 0xca]).branch(0xd0, blank);
    a.raw(&[0x85, VBLANK]);
    a.raw(&[0xac, 0x80, 0x02]); // LDY SWCHA
    a.raw(&[0xa9, 0xff, 0x85, PF1, 0x84, COLUPF]);
    a.raw(&[0xa2, 192]);
    let rows = a.at();
    a.raw(&[0x86, COLUBK, 0x85, WSYNC, 0xca]).branch(0xd0, rows);
    a.raw(&[0xa9, 0x02, 0x85, VBLANK]);
    if alternate {
        a.raw(&[0xe6, 0x80, 0xa5, 0x80, 0x29, 0x01]);
        a.raw(&[0xf0, 0x04, 0xa9, 100, 0xd0, 0x02, 0xa9, 0x00]);
        a.raw(&[0x18, 0x69, 30, 0xaa]);
    } else {
        a.raw(&[0xa2, 30]);
    }
    let overscan_loop = a.at();
    a.raw(&[0x85, WSYNC, 0xca]).branch(0xd0, overscan_loop);
    let [low, high] = (0xf000 + u16::try_from(frame).unwrap()).to_le_bytes();
    a.raw(&[0x4c, low, high]);
    a.image()
}

fn boot(rom: &[u8], config: Config) -> A2600Session {
    A2600Session::new(
        A2600Settings::new(config),
        rom.into(),
        None,
        NonZeroU64::MIN,
    )
    .unwrap()
}

/// A console whose picture shows the stick.
pub(super) fn reader() -> A2600Session {
    boot(&kernel(false), Config::default())
}

/// A one-channel 8-bit 8 kHz recording of eight samples.
fn short_tape() -> TapeMedia {
    let data = [255u8, 255, 0, 0, 255, 0, 255, 0];
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + u32::try_from(data.len()).unwrap()).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&[1, 0, 1, 0]);
    wav.extend_from_slice(&8_000u32.to_le_bytes());
    wav.extend_from_slice(&8_000u32.to_le_bytes());
    wav.extend_from_slice(&[1, 0, 8, 0]);
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
    wav.extend_from_slice(&data);
    TapeMedia::Wav(wav.into())
}

fn supercharger() -> (A2600Session, TapeMedia, Vec<u8>) {
    let mut bios = vec![0xea; 2048];
    bios[0x7fc..0x7fe].copy_from_slice(&0xf800_u16.to_le_bytes());
    let tape = short_tape();
    let config = Config {
        scheme: Scheme::Ar,
        ..Config::default()
    };
    let session = A2600Session::new_supercharger(
        A2600Settings::new(config),
        &tape,
        bios.clone().into(),
        NonZeroU64::MIN,
    )
    .unwrap();
    (session, tape, bios)
}

fn fast_supercharger(fast: bool) -> (A2600Session, TapeMedia, Vec<u8>) {
    let mut bios = vec![0xea; 2048];
    for (offset, target) in [(0x5c1, 0xfdc1_u16), (0x000, 0xf800), (0x00a, 0xf80a)] {
        let [low, high] = target.to_le_bytes();
        bios[offset..offset + 3].copy_from_slice(&[0x4c, low, high]);
    }
    bios[0x7fc..0x7fe].copy_from_slice(&0xfdc1_u16.to_le_bytes());
    let program = top_core::a2600::cart::tape::test_program(
        0,
        0xf100,
        0x09,
        0x06,
        &[0xa9, 0xa5, 0x85, 0x81, 0x4c, 0x04, 0xf1],
    );
    let tape = TapeMedia::A26(program.into());
    let config = Config {
        scheme: Scheme::Ar,
        fast_tape_load: fast,
        ..Config::default()
    };
    let session = A2600Session::new_supercharger(
        A2600Settings::new(config),
        &tape,
        bios.clone().into(),
        NonZeroU64::MIN,
    )
    .unwrap();
    (session, tape, bios)
}

fn record_power_on(rig: &mut Rig<'_>) {
    rig.movie(MovieCommand::RecordFromPowerOn {
        system: "a2600".into(),
    })
    .unwrap();
}

pub(super) fn state(rig: &mut Rig<'_>) -> (Time, u64) {
    let session = &mut rig.driver.session;
    (session.cut(), session.state_hash().unwrap())
}

fn replay(
    movie: &BenchMovie,
    media: A2600Media<'_>,
    lead: Option<u8>,
) -> (MovieEvent, (Time, u64)) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let user = A2600Settings::new(Config::default());
    let mut console = from_movie(&movie, media, &user).unwrap();
    console.set_run_ahead(lead.and_then(std::num::NonZeroU8::new));
    let clock = VirtualClock::default();
    let mut player = rig(&clock, console, None);
    player.play(&movie).unwrap();
    (player.paused_by(), state(&mut player))
}

fn send(rig: &mut Rig<'_>, command: Command) {
    rig.driver.command(command).unwrap();
}

fn mutant(movie: &BenchMovie, order: &[usize]) -> BenchMovie {
    let (manifest, start) = (movie.manifest.clone(), movie.start.clone());
    let mut recorder = Recorder::new(manifest, start, ANCHOR_INTERVAL).unwrap();
    for turn in 0..movie.end {
        for &index in order {
            let record = &movie.log.records()[index];
            if let Record::Input { seat, event, .. } = record
                && record.turn() == turn
            {
                recorder.input(*seat, Time::md(0), event.clone());
            }
        }
        recorder.end_turn();
    }
    let last = movie.anchors.last().unwrap().seats.clone();
    recorder.finish(Some(last)).unwrap()
}

#[test]
fn a2600_movie_replays_timed_input_and_port_swap_with_run_ahead() {
    let rom = kernel(true);
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, boot(&rom, Config::default()), None);
    record_power_on(&mut rig);
    let paddles = u32::from(Controller::Paddles.code());
    for field in 0..7 {
        let base = rig.driver.session.cut().edge;
        match field {
            1 => send(
                &mut rig,
                Command::Input(HostEvent {
                    at: Some(Time::md(base + 30_000)),
                    kind: HostEventKind::Pad {
                        port: 0,
                        buttons: 1 << 4,
                    },
                }),
            ),
            3 => send(
                &mut rig,
                Command::Input(HostEvent {
                    at: None,
                    kind: HostEventKind::Pad {
                        port: 0,
                        buttons: 1 << 7,
                    },
                }),
            ),
            4 => send(
                &mut rig,
                Command::SetPortDevice {
                    port: 0,
                    device: paddles,
                },
            ),
            _ => {}
        }
        rig.run(1);
    }
    let end = state(&mut rig);
    let movie = rig.stop();
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("expected bound manifest");
    };
    assert_eq!(seats[0].law.field_cut, A2600_FRAME_CUT);
    assert_eq!(movie.end, 7);
    assert_eq!(movie.log.records().len(), 3);
    assert_eq!(movie.anchors.len(), 2);

    for lead in [None, Some(2)] {
        assert_eq!(
            replay(&movie, A2600Media::Cartridge(&rom), lead),
            (REPRODUCED, end),
            "run_ahead = {lead:?}"
        );
    }

    // A different seed is refused before playback starts.
    let other = Config {
        seed: 1,
        ..Config::default()
    };
    let mut wrong = self::rig(&clock, boot(&rom, other), None);
    assert_eq!(
        refusal(wrong.play(&movie)),
        MovieRefusal::Mismatch(Mismatch::Boot("seed".into()))
    );
}

#[test]
fn a2600_dropped_or_reordered_record_diverges() {
    let rom = kernel(false);
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, boot(&rom, Config::default()), None);
    record_power_on(&mut rig);
    rig.run(2);
    // Two distinct pad samples on the same turn so swapping them changes the
    // final jack state.
    send(
        &mut rig,
        Command::Input(HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: 0,
                buttons: 1 << 4,
            },
        }),
    );
    send(
        &mut rig,
        Command::Input(HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: 0,
                buttons: 1 << 7,
            },
        }),
    );
    rig.run(2);
    send(
        &mut rig,
        Command::SetPortDevice {
            port: 0,
            device: u32::from(Controller::Paddles.code()),
        },
    );
    rig.run(2);
    let end = state(&mut rig);
    let movie = rig.stop();
    assert_eq!(movie.log.records().len(), 3);
    assert_eq!(
        replay(&movie, A2600Media::Cartridge(&rom), None),
        (REPRODUCED, end)
    );
    assert_eq!(
        replay(
            &mutant(&movie, &[0, 1, 2]),
            A2600Media::Cartridge(&rom),
            None
        )
        .0,
        REPRODUCED
    );
    for order in [&[0, 1][..], &[1, 0, 2][..]] {
        let (event, _) = replay(&mutant(&movie, order), A2600Media::Cartridge(&rom), None);
        assert!(
            matches!(&event, MovieEvent::Diverged(divergence) if divergence.at.turns == movie.end),
            "{order:?}: {event:?}"
        );
    }
}

#[test]
fn a2600_fast_load_supercharger_replays_and_refuses_stock() {
    let (session, tape, bios) = fast_supercharger(true);
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, session, None);
    record_power_on(&mut rig);
    rig.run(4);
    let end = state(&mut rig);
    let movie = rig.stop();
    assert_eq!(
        replay(
            &movie,
            A2600Media::Supercharger {
                tape: &tape,
                bios: &bios,
            },
            None,
        ),
        (REPRODUCED, end)
    );

    let (stock_session, _, _) = fast_supercharger(false);
    let mut stock = self::rig(&clock, stock_session, None);
    assert_eq!(
        refusal(stock.play(&movie)),
        MovieRefusal::Mismatch(Mismatch::Boot("fast_tape_load".into()))
    );
}

#[test]
fn a2600_supercharger_records_and_replays_tape_keys() {
    let (session, tape, bios) = supercharger();
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, session, None);
    record_power_on(&mut rig);
    rig.run(1);
    send(
        &mut rig,
        Command::Input(HostEvent {
            at: None,
            kind: HostEventKind::AtariTape(TapeKey::Play),
        }),
    );
    rig.run(1);
    let end = state(&mut rig);
    let movie = rig.stop();
    assert_eq!(movie.log.records().len(), 1);
    assert!(matches!(
        &movie.log.records()[0],
        Record::Input {
            event: HostEvent {
                kind: HostEventKind::AtariTape(TapeKey::Play),
                ..
            },
            ..
        }
    ));

    let decoded = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let console = from_movie(
        &decoded,
        A2600Media::Supercharger {
            tape: &tape,
            bios: &bios,
        },
        &A2600Settings::new(Config::default()),
    )
    .unwrap();
    let mut player = self::rig(&clock, console, None);
    player.play(&decoded).unwrap();
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!(state(&mut player), end);
    assert!(player.driver.session.tape().unwrap().playing);
}

/// ADR-0065 §13, step 10: a recording of the older events and one of the
/// declared paddles, with the same moves, reach the same state.
#[test]
fn older_and_declared_paddle_recordings_of_the_same_moves_reach_the_same_state() {
    use Controller::{Joystick, Paddles};
    let rom = kernel(false);
    for controllers in [[Paddles, Paddles], [Paddles, Joystick], [Joystick, Paddles]] {
        let ends = [false, true].map(|declared| {
            let config = Config {
                controllers,
                ..Config::default()
            };
            let clock = VirtualClock::default();
            let mut rig = rig(&clock, boot(&rom, config), None);
            record_power_on(&mut rig);
            let samples = [
                ([0_u16, 65_535], [false, true]),
                ([40_000, 12_345], [true, true]),
                ([40_001, 12_000], [true, false]),
                ([65_535, 0], [false, false]),
            ];
            for (turn, (resistance, fire)) in samples.into_iter().enumerate() {
                for (port, unit) in (0_u32..).zip(controllers) {
                    let kind = if unit == Joystick {
                        HostEventKind::Pad {
                            port,
                            buttons: 1 << (4 + turn),
                        }
                    } else if declared {
                        let mut input = top_host_api::DeviceInput::default();
                        input.axes[..2].copy_from_slice(&resistance.map(i32::from));
                        input.actions = u32::from(fire[0]) | u32::from(fire[1]) << 8;
                        HostEventKind::Device {
                            path: top_host_api::DevicePath::port(port),
                            input,
                        }
                    } else {
                        HostEventKind::AtariPaddles {
                            port,
                            resistance,
                            fire,
                        }
                    };
                    send(&mut rig, Command::Input(HostEvent { at: None, kind }));
                }
                rig.run(1);
            }
            let end = state(&mut rig);
            let movie = rig.stop();
            assert_eq!(
                replay(&movie, A2600Media::Cartridge(&rom), None),
                (REPRODUCED, end),
                "{controllers:?}"
            );
            end
        });
        assert_eq!(ends[0], ends[1], "{controllers:?}");
    }
}
