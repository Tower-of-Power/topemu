// SPDX-License-Identifier: MPL-2.0
//! The mouse as the stylus of a touch panel, through the desktop sampler, the
//! SDL field buffer and a Game.com session with a program made here.
use std::{num::NonZeroU64, sync::Arc};

use top_core::gamecom::{Media, Model};
use top_gfx::{Rect, Rotation};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, EventError, ExecutionPhase, FrameOutputs,
    GunGeometry, GunInput, HostEvent, HostEventKind, PcmBatch, RunControl, RunOutcome, VideoOut,
};
use top_platform_sdl::SdlInput;
use top_runtime::input::InputProvider;
use top_session::{GamecomMovie, GamecomPalette, GamecomSession};
use top_ui::{Modifiers, PointerButton, UiBridge, UiEvent, UiInput};

use super::{CONTACT, POSITION, PointerState, sample, whole};

/// A window that shows the 200 × 160 panel `scale` times larger.
struct Window {
    bridge: UiBridge,
    pointer: PointerState,
    reader: SdlInput,
    scale: u16,
    device: &'static str,
    geometry: GunGeometry,
}

impl Window {
    fn new(scale: u16) -> Self {
        let reader = SdlInput::default();
        reader.set_contact_pointer(true);
        Self {
            bridge: UiBridge::default(),
            pointer: PointerState::default(),
            reader,
            scale,
            device: CONTACT,
            geometry: GamecomSession::gun_geometry(),
        }
    }

    /// The middle of a panel pixel in the window. The picture starts at
    /// (100, 80); a column of 200 or more is in the bar on its right.
    fn at(&self, [x, y]: [u16; 2]) -> [f32; 2] {
        let middle = |origin: u16, pixel: u16| {
            f32::from(origin + pixel * self.scale) + f32::from(self.scale / 2)
        };
        [middle(100, x), middle(80, y)]
    }

    /// One pump of the desktop. Returns what it publishes.
    fn pump(&mut self, gestures: &[Gesture]) -> GunInput {
        let events = gestures
            .iter()
            .map(|gesture| match *gesture {
                Gesture::Move(to) => UiEvent::PointerMoved(self.at(to)),
                Gesture::Down(at) => self.button(at, true),
                Gesture::Up(at) => self.button(at, false),
                Gesture::Gone => UiEvent::PointerGone,
            })
            .collect::<Vec<_>>();
        let image = Rect {
            x: 100,
            y: 80,
            width: 200 * u32::from(self.scale),
            height: 160 * u32::from(self.scale),
        };
        let area = Rect {
            x: 0,
            y: 40,
            width: image.width + 200,
            height: image.height + 80,
        };
        let mut result = None;
        let mut frame = self.bridge.run(
            UiInput {
                size: [area.width, area.height + 80],
                scale: 1.,
                time: 0.,
                focused: true,
            },
            events,
            |ui| {
                let (contact, position) = sample(
                    ui,
                    Some(self.device),
                    Some((image, Rotation::R0, self.geometry)),
                    Some(area),
                    true,
                    &mut self.pointer,
                    // The reload key means nothing to a stylus.
                    true,
                    [true; 2],
                    false,
                );
                if self.device == CONTACT {
                    assert_eq!(position, None, "a stylus has no crosshair");
                }
                result = contact;
            },
        );
        frame.textures.clear();
        self.reader.set_gun(result);
        result.unwrap()
    }

    fn button(&self, at: [u16; 2], pressed: bool) -> UiEvent {
        UiEvent::PointerButton {
            pos: self.at(at),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }
}

#[derive(Clone, Copy)]
enum Gesture {
    Move([u16; 2]),
    Down([u16; 2]),
    Up([u16; 2]),
    Gone,
}
use Gesture::{Down, Gone, Move, Up};

fn touch(x: u16, y: u16) -> GunInput {
    GunInput {
        x,
        y,
        offscreen: false,
        buttons: 1,
    }
}

const LIFTED: GunInput = GunInput {
    x: 0,
    y: 0,
    offscreen: true,
    buttons: 0,
};

#[test]
fn the_contact_follows_the_held_pointer_in_panel_pixels() {
    for scale in [1, 3, 4] {
        let mut window = Window::new(scale);
        assert_eq!(window.pump(&[Move([10, 20])]), LIFTED, "a hover");
        assert_eq!(window.pump(&[Down([10, 20])]), touch(10, 20));
        assert_eq!(window.pump(&[]), touch(10, 20));
        assert_eq!(window.pump(&[Move([11, 20])]), touch(11, 20));
        assert_eq!(window.pump(&[Move([199, 159])]), touch(199, 159));
        assert_eq!(window.pump(&[Up([199, 159])]), LIFTED);
        assert_eq!(window.pump(&[Move([0, 0])]), LIFTED);
    }
}

#[test]
fn the_contact_lifts_at_the_edge_and_returns_with_the_pointer() {
    let mut window = Window::new(3);
    window.pump(&[Down([190, 50])]);
    assert_eq!(window.pump(&[Move([205, 50])]), LIFTED);
    assert_eq!(window.pump(&[Move([195, 60])]), touch(195, 60));
    assert_eq!(window.pump(&[Gone]), LIFTED);
    assert_eq!(window.pump(&[Up([195, 60])]), LIFTED);
}

#[test]
fn a_tap_inside_one_pump_is_seen() {
    for after in [Up([40, 41]), Gone] {
        let mut window = Window::new(3);
        assert_eq!(window.pump(&[Down([40, 41]), after]), touch(40, 41));
        assert_eq!(window.pump(&[Up([40, 41])]), LIFTED);
        assert_eq!(window.reader.gun(), Some(touch(40, 41)));
    }
}

/// A tablet with counts of its own reports a hover too, and the reload key means
/// nothing to it. The counts do not depend on the window.
#[test]
fn a_tablet_reports_its_own_counts_with_and_without_a_press() {
    for scale in [2, 5] {
        let mut window = Window::new(scale);
        window.device = POSITION;
        window.geometry = whole([400, 320]);
        let at = |x, y, buttons| GunInput {
            x,
            y,
            offscreen: false,
            buttons,
        };
        let hover = window.pump(&[Move([100, 80])]);
        assert_eq!(hover, at(hover.x, hover.y, 0));
        assert!((200..202).contains(&hover.x) && (160..162).contains(&hover.y));
        let down = window.pump(&[Down([100, 80])]);
        assert_eq!(
            down,
            GunInput {
                buttons: 1,
                ..hover
            }
        );
        assert_eq!(window.reader.gun(), Some(down));
        let moved = window.pump(&[Move([120, 80])]);
        assert_eq!(window.reader.gun(), Some(moved));
        assert!((240..242).contains(&moved.x) && moved.buttons == 1);
        assert_eq!(
            window.pump(&[Up([120, 80])]),
            GunInput {
                buttons: 0,
                ..moved
            }
        );
    }
}

struct Silent;

impl AudioSink for Silent {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

impl EffectSink for Silent {
    fn stage(&mut self, _: Effect) {}
}

/// A console whose firmware halts: HALT, then BR T back to it.
fn console() -> GamecomSession {
    let mut internal = vec![0xff; 0x1000];
    internal[0x20..0x23].copy_from_slice(&[0xf1, 0xd8, 0xfd]);
    GamecomSession::boot_media(
        Model::Original,
        Media {
            internal_rom: internal.into(),
            system_rom: vec![0; 0x4_0000].into(),
            cartridges: [None, None],
        },
        GamecomPalette::Grey,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn latch(session: &mut GamecomSession, input: GunInput) -> Result<(), EventError> {
    session.push_event(HostEvent {
        at: None,
        kind: HostEventKind::Gun {
            port: 0,
            secondary: false,
            input,
        },
    })
}

fn run(session: &mut GamecomSession) {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Silent,
        effects: &mut Silent,
    };
    let control = RunControl {
        video: false,
        audio: false,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
}

/// A tap, then a drag that is still down at the end.
const GESTURES: [&[Gesture]; 9] = [
    &[Move([30, 30])],
    &[Down([30, 30]), Up([30, 30])],
    &[],
    &[],
    &[],
    &[Down([60, 100])],
    &[Move([80, 101])],
    &[Move([120, 110])],
    &[Move([150, 120])],
];

fn record(scale: u16) -> (Vec<u8>, Vec<u8>) {
    let mut window = Window::new(scale);
    let mut session = console();
    session.begin_movie().unwrap();
    for gestures in GESTURES {
        window.pump(gestures);
        latch(&mut session, window.reader.gun().unwrap()).unwrap();
        run(&mut session);
    }
    let movie = session.finish_movie().unwrap();
    let state = session.save_named_slot("end").unwrap();
    (movie.encode().unwrap(), state)
}

/// The log holds panel pixels, so the window's size is not part of it.
#[test]
fn a_movie_of_the_stylus_plays_in_a_window_of_another_size() {
    let (small, state) = record(2);
    assert_eq!(record(5), (small.clone(), state.clone()));

    let mut idle = console();
    for _ in GESTURES {
        run(&mut idle);
    }
    assert_ne!(idle.save_named_slot("end").unwrap(), state);

    let mut window = Window::new(5);
    let mut session = console();
    session
        .play_movie(Arc::new(GamecomMovie::decode(&small).unwrap()))
        .unwrap();
    for _ in GESTURES {
        // The live pointer is refused while the movie plays.
        window.pump(&[Down([1, 1])]);
        let live = window.reader.gun().unwrap();
        assert_eq!(latch(&mut session, live), Err(EventError::Refused));
        run(&mut session);
    }
    assert!(session.movie_finished());
    assert_eq!(session.save_named_slot("end").unwrap(), state);
}
