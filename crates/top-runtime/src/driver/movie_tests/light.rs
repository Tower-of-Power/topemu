// SPDX-License-Identifier: MPL-2.0
//! The light that a probe measured is input like any other: a movie holds it,
//! and a playback does not look at the host again (ADR-0065 §4.2).
use top_gfx::{LIGHT_SURFACE, Rect, Rotation, gun_aim};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, DeviceInput, DevicePath, EventError, FrameRef, IntegrityReport,
    LayerTap, Level, MediaControl, MemoryMap, OptionSet, PixelFormat, PortDevice, PortSet, Probe,
    Ratio, RunControl, SessionCaps, StateContext, StateSink, StateSource, StateToken,
    controls::{ControlKind, ControlSpec, DeviceControls, Hint, Rest, admit_device},
};

use super::*;
use crate::input::{GunInput, InputProvider};

const PORT: DevicePath = DevicePath::port(0);
const SIZE: u32 = 80;

static PROBE: DeviceControls = DeviceControls {
    key: "probe",
    controls: &[
        ControlSpec {
            key: "trigger",
            label: "Trigger",
            kind: ControlKind::Action {
                bit: 0,
                latching: false,
            },
            hint: Hint::Pad(0),
        },
        ControlSpec {
            key: "light",
            label: "Light",
            kind: ControlKind::Absolute {
                slot: 0,
                low: 0,
                high: 65_535,
                rest: Rest::Springs(0),
                travel: None,
            },
            hint: Hint::Light,
        },
    ],
    motors: &[],
};

/// The place for a unit in the probe, and the one unit that fits.
pub(super) const UNIT: DevicePath = DevicePath {
    port: 0,
    sockets: [1, 0, 0],
};
pub(super) const PACK: u32 = 7;

/// The levels of the probe, its unit, and the pads when the machine has two
/// ports.
struct Socket(DeviceInput, u32, Option<Pads>);

/// The first port takes the probe or a pad without a declaration, and the
/// second port has such a pad.
#[derive(Default)]
struct Pads {
    /// The first port has a pad now.
    first: bool,
}

/// The ids of the devices of a machine with two ports.
pub(super) const PROBE_ID: u32 = 1;
pub(super) const PAD_ID: u32 = 2;

impl Socket {
    fn has_probe(&self) -> bool {
        !self.2.as_ref().is_some_and(|pads| pads.first)
    }
}

impl PortSet for Socket {
    fn devices(&self, _: u32) -> &[PortDevice] {
        &[]
    }
    fn device(&self, port: u32) -> Option<u32> {
        match port {
            0 if self.has_probe() => Some(PROBE_ID),
            0 | 1 => self.2.as_ref().map(|_| PAD_ID),
            _ => None,
        }
    }
    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        match (&mut self.2, port, device) {
            (Some(pads), 0, PROBE_ID | PAD_ID) => {
                pads.first = device == PAD_ID;
                Ok(())
            }
            _ => Err(ControlError::Unsupported),
        }
    }
    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        (path == PORT && self.has_probe()).then_some(&PROBE)
    }
    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        (path == PORT && self.has_probe()).then_some(self.0)
    }
    fn socket_device(&self, path: DevicePath) -> Option<u32> {
        (path == UNIT).then_some(self.1)
    }
}

/// The test pattern with a probe in its port. Its state depends on every
/// sample and on the field in which it came.
pub(crate) struct Lamp {
    pattern: Pattern,
    socket: Socket,
    seen: Vec<(u64, u32, i32)>,
    units: Vec<(u64, u32)>,
    pads: Vec<(u64, u32, u16)>,
    pixels: Vec<u8>,
}

impl Lamp {
    pub(crate) fn new() -> Self {
        // Brighter to the right, with a white lamp in the middle.
        let level = |x: u32, y: u32| {
            if (36..44).contains(&x) && (36..44).contains(&y) {
                0xff
            } else {
                x * 2
            }
        };
        let places = (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (x, y)));
        Self {
            pattern: Pattern(TestPatternSession::new(), None),
            socket: Socket(DeviceInput::default(), PACK, None),
            seen: Vec::new(),
            units: Vec::new(),
            pads: Vec::new(),
            pixels: places
                .flat_map(|(x, y)| (level(x, y) * 0x01_0101).to_ne_bytes())
                .collect(),
        }
    }

    /// The machine with a second port, whose pad declares nothing.
    pub(super) fn with_pads() -> Self {
        let mut lamp = Self::new();
        lamp.socket.2 = Some(Pads::default());
        lamp
    }
}

impl RuntimeSession for Lamp {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }
    fn cut(&self) -> Time {
        self.pattern.cut()
    }
    fn ticks_per_second(&self) -> NonZeroU64 {
        self.pattern.ticks_per_second()
    }
    fn state_hash(&mut self) -> Result<u64, StateError> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        (
            self.pattern.state_hash()?,
            &self.seen,
            &self.units,
            &self.pads,
        )
            .hash(&mut hash);
        Ok(hash.finish())
    }
    fn replay_law(&mut self) -> Option<ReplayLaw> {
        self.pattern.replay_law()
    }
    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        self.pattern.manifest_consoles()
    }
    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        Some(FrameRef {
            pixels: &self.pixels,
            width: SIZE,
            height: SIZE,
            pitch: SIZE * 4,
            format: PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: 1,
                denominator: NonZeroU64::MIN,
            },
            field: None,
        })
    }
}

impl CoreSession for Lamp {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        self.pattern.0.execution()
    }

    fn info(&self) -> &CoreInfo {
        self.pattern.0.info()
    }
    fn caps(&self) -> &SessionCaps {
        self.pattern.0.caps()
    }
    fn av_info(&self) -> AvInfo {
        self.pattern.0.av_info()
    }
    fn options(&mut self) -> &mut dyn OptionSet {
        self.pattern.0.options()
    }
    fn ports(&mut self) -> &mut dyn PortSet {
        &mut self.socket
    }
    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        None
    }
    fn memory(&self) -> &dyn MemoryMap {
        self.pattern.0.memory()
    }
    fn levels(&self) -> Option<&[Level]> {
        None
    }
    fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
        if let HostEventKind::Attach {
            path: UNIT,
            device: device @ (0 | PACK),
        } = event.kind
        {
            self.socket.1 = device;
            self.units.push((self.pattern.cut().edge, device));
            return Ok(());
        }
        if let HostEventKind::Pad { port, buttons } = event.kind
            && self.socket.device(port) == Some(PAD_ID)
        {
            self.pads.push((self.pattern.cut().edge, port, buttons));
            return Ok(());
        }
        let HostEventKind::Device { path, input } = event.kind else {
            return Err(EventError::Unsupported);
        };
        let cut = self.pattern.cut();
        admit_device(&self.socket, cut, event.at, path, &input)?;
        self.socket.0 = input;
        self.seen.push((cut.edge, input.actions, input.axes[0]));
        Ok(())
    }
    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        self.pattern.0.run_frame(ctl, out)
    }
    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        self.pattern.0.save_state(ctx, sink)
    }
    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        self.pattern.0.load_state(ctx, src)
    }
    fn release_state(&mut self, token: StateToken) {
        self.pattern.0.release_state(token);
    }
    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.pattern.0.reset(kind)
    }
    fn integrity(&self) -> IntegrityReport {
        self.pattern.0.integrity()
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        None
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

/// A pointer that goes over the picture of a window from the left to the right
/// and shoots in every fifth field.
struct Sweep {
    window: Rect,
    field: u32,
}

impl InputProvider for Sweep {
    fn poll(&mut self, _: u64, _: &mut dyn FnMut(ControlChange)) {}
    fn gun(&mut self) -> Option<GunInput> {
        let along = |start: u32, length: u32, place: u32| {
            f64::from(start) + (f64::from(place) + 0.5) * f64::from(length) / f64::from(SIZE)
        };
        let place = 20 + self.field;
        let point = [
            along(self.window.x, self.window.width, place),
            along(self.window.y, self.window.height, 40),
        ];
        self.field += 1;
        Some(GunInput {
            buttons: u8::from(self.field.is_multiple_of(5)),
            ..gun_aim(point, self.window, Rotation::R0, LIGHT_SURFACE)
        })
    }
}

fn sweep(x: u32, width: u32, height: u32) -> Input {
    let window = Rect {
        x,
        y: 7,
        width,
        height,
    };
    Input::new(Sweep { window, field: 0 }, Vec::new())
}

#[test]
fn measured_light_replays_in_another_window() {
    let clock = VirtualClock::default();
    let mut recorded = Vec::new();
    for (x, width, height) in [(0, 640, 480), (133, 1501, 977)] {
        let mut rig = rig(&clock, Lamp::new(), Some(sweep(x, width, height)));
        rig.record();
        rig.run(40);
        let end = rig.driver.session.state_hash().unwrap();
        recorded.push((rig.stop(), end));
    }
    let (movie, end) = &recorded[0];
    // The same points of the same fields, so the same levels in both windows.
    assert_eq!(*end, recorded[1].1);
    assert_eq!(movie.log.records(), recorded[1].0.log.records());
    let levels: Vec<_> = movie
        .log
        .records()
        .iter()
        .filter_map(|record| match record {
            Record::Input {
                event:
                    HostEvent {
                        kind: HostEventKind::Device { input, .. },
                        ..
                    },
                ..
            } => Some((input.actions, input.axes[0])),
            _ => None,
        })
        .collect();
    assert!(levels.contains(&(1, 65_535)), "a shot at the lamp");
    assert!(levels.iter().any(|&(_, light)| light < 20_000));

    // The player's pointer moves over another window, and the movie plays on.
    let mut player = rig(&clock, Lamp::new(), Some(sweep(9, 123, 77)));
    player.play(movie).unwrap();
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!(player.driver.session.state_hash().unwrap(), *end);
}

/// A click on a panel is input like a key: the movie holds the press and its
/// end, and a playback without a panel does the same.
#[test]
fn a_press_on_a_panel_replays() {
    let clock = VirtualClock::default();
    let idle = || Some(sweep(0, 640, 480));
    let mut rig = rig(&clock, Lamp::new(), idle());
    rig.record();
    rig.run(1);
    rig.driver
        .command(Command::SetControl {
            path: PORT,
            control: "trigger",
            value: 1,
        })
        .unwrap();
    rig.run(20);
    let end = rig.driver.session.state_hash().unwrap();
    let movie = rig.stop();
    let mut player = super::rig(&clock, Lamp::new(), idle());
    player.play(&movie).unwrap();
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!(player.driver.session.state_hash().unwrap(), end);

    // Without the click, the same fields end elsewhere.
    let mut other = super::rig(&clock, Lamp::new(), idle());
    other.record();
    other.run(21);
    assert_ne!(other.driver.session.state_hash().unwrap(), end);
}
