// SPDX-License-Identifier: MPL-2.0
use std::{collections::VecDeque, time::Duration};

use top_core::Time;
pub use top_core::{DiagnosticEvent, Drive, DriveState, DriveStatus};
use top_host_api::{
    DeviceControls, DeviceInput, DevicePath, HostEventKind, PortSet,
    controls::{ControlKind, Rest},
};

use crate::{AudioBand, AudioStatus, PictureActivity, RewindActivity, RuntimeSession};

const HEALTH_PERIOD: Duration = Duration::from_secs(5);
/// Emulated time between two lines about one axis.
const AXIS_PERIOD_MS: u64 = 1000;

#[derive(Clone, Copy, Debug, Default)]
pub struct Stamp {
    pub field: u64,
    pub emulated_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputSource {
    Pad,
    Tap {
        socket: u8,
        ea: bool,
    },
    Gun {
        secondary: bool,
    },
    Mouse,
    Paddle,
    Trackball,
    /// The console's own controls. The port means nothing.
    Console,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buttons {
    pub port: u32,
    pub source: InputSource,
    pub mask: u32,
}

impl Buttons {
    pub(crate) fn from_event(event: &HostEventKind) -> Option<Self> {
        let (port, source, mask) = match *event {
            HostEventKind::Pad { port, buttons } => (port, InputSource::Pad, buttons.into()),
            HostEventKind::TapPad {
                port,
                socket,
                ea,
                buttons,
            } => (port, InputSource::Tap { socket, ea }, buttons.into()),
            HostEventKind::Gun {
                port,
                secondary,
                input,
            } => (
                port,
                InputSource::Gun { secondary },
                u32::from(input.buttons),
            ),
            HostEventKind::Mouse { port, buttons, .. } => {
                (port, InputSource::Mouse, u32::from(buttons))
            }
            HostEventKind::Paddle { port, fire, .. } => {
                (port, InputSource::Paddle, u32::from(fire))
            }
            HostEventKind::Trackball { port, input } => {
                (port, InputSource::Trackball, u32::from(input.buttons))
            }
            HostEventKind::Device { path, input } if path == DevicePath::CONSOLE => {
                (path.port, InputSource::Console, input.actions)
            }
            // Its low bits are the pad's.
            HostEventKind::Device { path, input } => (
                path.port,
                match path.sockets[0] {
                    0 => InputSource::Pad,
                    socket => InputSource::Tap {
                        socket: socket - 1,
                        ea: false,
                    },
                },
                input.actions,
            ),
            _ => return None,
        };
        Some(Self { port, source, mask })
    }
}

/// A sample of a device that declares its controls.
pub(crate) struct Axes {
    path: DevicePath,
    controls: &'static DeviceControls,
    input: DeviceInput,
}

impl Axes {
    pub(crate) fn from_event(ports: &dyn PortSet, event: &HostEventKind) -> Option<Self> {
        let HostEventKind::Device { path, input } = *event else {
            return None;
        };
        let controls = ports.controls(path)?;
        Some(Self {
            path,
            controls,
            input,
        })
    }
}

/// An absolute control of a declared device, in guest counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AxisLevel {
    pub path: DevicePath,
    pub label: &'static str,
    pub value: i32,
}

struct AxisTrace {
    pending: AxisLevel,
    /// The value of the last line, or the rest position before the first one.
    told: Option<i32>,
    told_ms: Option<u64>,
}

/// The absolute controls, with at most one line for each in every period.
#[derive(Default)]
struct AxisLog(Vec<AxisTrace>);

impl AxisLog {
    fn take(&mut self, sample: &Axes) {
        for control in sample.controls.controls {
            let ControlKind::Absolute { slot, rest, .. } = control.kind else {
                continue;
            };
            let level = AxisLevel {
                path: sample.path,
                label: control.label,
                value: sample.input.axes[usize::from(slot)],
            };
            if let Some(trace) = self.0.iter_mut().find(|trace| {
                trace.pending.path == level.path && trace.pending.label == level.label
            }) {
                trace.pending = level;
            } else if self.0.len() < 64 {
                self.0.push(AxisTrace {
                    pending: level,
                    told: match rest {
                        Rest::Springs(rest) => Some(rest),
                        Rest::Stays => None,
                    },
                    told_ms: None,
                });
            }
        }
    }

    fn tell(&mut self, now: u64, mut line: impl FnMut(AxisLevel)) {
        for trace in &mut self.0 {
            // A load or a rewind can set the time back.
            let due = trace
                .told_ms
                .is_none_or(|last| now < last || now - last >= AXIS_PERIOD_MS);
            if due && trace.told != Some(trace.pending.value) {
                line(trace.pending);
                trace.told = Some(trace.pending.value);
                trace.told_ms = Some(now);
            }
        }
    }
}

/// Where the core thread's time went from the start of one field to the start
/// of the next, in timer or display-paced play. The parts add up to
/// [`Self::interval`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FieldParts {
    /// The machine's field, its digests and its picture, without disc reads.
    pub machine: Duration,
    /// Disc frame reads made by the machine.
    pub disc: Duration,
    /// Saving the machine state and picture into the rewind history.
    pub rewind: Duration,
    /// Resampling the field's audio and queueing it for the device.
    pub audio: Duration,
    /// Everything else: status, commands, saves and handing the picture over.
    pub other: Duration,
    /// Parked until the next deadline or display refresh.
    pub wait: Duration,
}

impl FieldParts {
    #[must_use]
    pub fn busy(&self) -> Duration {
        self.machine + self.disc + self.rewind + self.audio + self.other
    }

    #[must_use]
    pub fn interval(&self) -> Duration {
        self.busy() + self.wait
    }
}

/// The open account of the running field.
#[derive(Default)]
pub(crate) struct FieldAccount {
    start: Option<Duration>,
    parts: FieldParts,
}

impl FieldAccount {
    /// Open the account of a field at `now` and return the previous one.
    /// `None` after a reset: there is no interval to share out.
    pub(crate) fn open(&mut self, now: Duration) -> Option<FieldParts> {
        let mut parts = std::mem::take(&mut self.parts);
        let start = self.start.replace(now)?;
        parts.other = now.saturating_sub(start).saturating_sub(parts.interval());
        Some(parts)
    }

    /// Forget the open field: the next interval spans a pause or a jump.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    /// The part to add to, while a field is open.
    pub(crate) fn part(&mut self) -> Option<&mut FieldParts> {
        self.start.is_some().then_some(&mut self.parts)
    }
}

/// Delivered on the runtime thread, in field order. The sink is optional
/// and independent of the runtime's UI event queue.
#[derive(Clone, Copy, Debug)]
pub enum Entry {
    Position,
    AudioBand(AudioBand),
    /// The time of a completed field and of the wait after it.
    Field(FieldParts),
    /// The timer gave up on this much lateness and started afresh.
    Slip(Duration),
    Core(DiagnosticEvent),
    CoreOverflow(u64),
    MldVideoFault(top_session::mld::Fault),
    Buttons(Buttons),
    Axis(AxisLevel),
    Controller {
        port: u8,
        device: Option<u32>,
    },
    Health {
        speed: f64,
        p50: Option<Duration>,
        p99: Option<Duration>,
        audio: AudioStatus,
        drive: Option<DriveStatus>,
    },
    /// The counts so far, reported with [`Self::Health`] once there are any.
    Rewind(RewindActivity),
    Pictures(PictureActivity),
}

pub type Sink = Box<dyn Fn(Stamp, Entry) + Send>;

pub(crate) struct Capture {
    sink: Sink,
    // At most the most recent 2048 retained fields in this reporting period.
    costs: VecDeque<Duration>,
    deadline: Duration,
    // (Last emitted state, last accepted state); one entry per input source.
    buttons: Vec<(Buttons, Buttons)>,
    axes: AxisLog,
    devices: [Option<u32>; 2],
    mld_fault: Option<top_session::mld::Fault>,
}

impl Capture {
    pub(crate) fn new(sink: Sink, now: Duration, session: &dyn RuntimeSession) -> Self {
        Self {
            sink,
            costs: VecDeque::with_capacity(2048),
            deadline: now + HEALTH_PERIOD,
            buttons: Vec::new(),
            axes: AxisLog::default(),
            devices: [session.port_one_device(), session.port_two_device()],
            mld_fault: None,
        }
    }

    pub(crate) const fn deadline(&self) -> Duration {
        self.deadline
    }

    fn stamp(field: u64, cut: Time, rate: u64) -> Stamp {
        Stamp {
            field,
            emulated_ms: u64::try_from(u128::from(cut.edge) * 1000 / u128::from(rate))
                .unwrap_or(u64::MAX),
        }
    }

    pub(crate) fn buttons(&mut self, value: Buttons) {
        if let Some((_, pending)) = self
            .buttons
            .iter_mut()
            .find(|(_, pending)| pending.port == value.port && pending.source == value.source)
        {
            *pending = value;
        } else if self.buttons.len() < 32 {
            self.buttons.push((Buttons { mask: 0, ..value }, value));
        }
    }

    pub(crate) fn axes(&mut self, sample: &Axes) {
        self.axes.take(sample);
    }

    pub(crate) fn clear_input(&mut self) {
        self.buttons.clear();
        self.axes = AxisLog::default();
    }

    pub(crate) fn position(&self, session: &dyn RuntimeSession, field: u64) -> Stamp {
        let stamp = Self::stamp(field, session.cut(), session.ticks_per_second().get());
        (self.sink)(stamp, Entry::Position);
        stamp
    }

    pub(crate) fn audio_band(&self, session: &dyn RuntimeSession, field: u64, band: AudioBand) {
        self.note(session, field, Entry::AudioBand(band));
    }

    pub(crate) fn note(&self, session: &dyn RuntimeSession, field: u64, entry: Entry) {
        let stamp = Self::stamp(field, session.cut(), session.ticks_per_second().get());
        (self.sink)(stamp, entry);
    }

    pub(crate) fn drain(
        &mut self,
        session: &mut dyn RuntimeSession,
        field: u64,
        cost: Option<Duration>,
    ) {
        let stamp = self.position(session, field);
        for (port, device) in [session.port_one_device(), session.port_two_device()]
            .into_iter()
            .enumerate()
        {
            if self.devices[port] != device {
                self.devices[port] = device;
                (self.sink)(
                    stamp,
                    Entry::Controller {
                        port: u8::try_from(port + 1).unwrap(),
                        device,
                    },
                );
            }
        }
        if let Some(cost) = cost {
            if self.costs.len() == self.costs.capacity() {
                self.costs.pop_front();
            }
            self.costs.push_back(cost);
            for (previous, pending) in &mut self.buttons {
                if previous != pending {
                    (self.sink)(stamp, Entry::Buttons(*pending));
                    *previous = *pending;
                }
            }
            self.axes.tell(stamp.emulated_ms, |level| {
                (self.sink)(stamp, Entry::Axis(level));
            });
        }
        let fault = session.mld_status().and_then(|status| status.fault);
        // Keep a sustained failure readable, but log a changed key or a fault
        // that recurs after a successful field.
        if let Some(fault) = fault
            && self.mld_fault.is_none_or(|last| {
                last.key != fault.key || last.pass.generation != fault.pass.generation
            })
        {
            (self.sink)(stamp, Entry::MldVideoFault(fault));
        }
        self.mld_fault = fault;
        if let Some(machine) = session.diagnostic_machine() {
            let dropped =
                machine.drain_diagnostics(&mut |event| (self.sink)(stamp, Entry::Core(event)));
            if dropped != 0 {
                (self.sink)(stamp, Entry::CoreOverflow(dropped));
            }
        }
    }

    pub(crate) fn health(
        &mut self,
        session: &mut dyn RuntimeSession,
        field: u64,
        now: Duration,
        speed: f64,
        audio: AudioStatus,
        (rewind, pictures): (RewindActivity, PictureActivity),
    ) {
        if now < self.deadline {
            return;
        }
        self.deadline = now + HEALTH_PERIOD;
        let stamp = self.position(session, field);
        let costs = self.costs.make_contiguous();
        costs.sort_unstable();
        let percentile = |p: usize| {
            let rank = (costs.len() * p).div_ceil(100);
            rank.checked_sub(1).map(|i| costs[i])
        };
        (self.sink)(
            stamp,
            Entry::Health {
                speed,
                p50: percentile(50),
                p99: percentile(99),
                audio,
                drive: session
                    .diagnostic_machine()
                    .and_then(|m| m.diagnostic_drive()),
            },
        );
        if rewind.cuts != 0 || rewind.full != 0 {
            (self.sink)(stamp, Entry::Rewind(rewind));
        }
        if pictures.posted != 0 {
            (self.sink)(stamp, Entry::Pictures(pictures));
        }
        self.costs.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_has_every_button_of_a_declared_device_and_of_the_console() {
        let actions = 1 << 19 | 1 << 1;
        let input = DeviceInput {
            actions,
            ..DeviceInput::default()
        };
        let seen = |path| {
            let buttons = Buttons::from_event(&HostEventKind::Device { path, input }).unwrap();
            (buttons.source, buttons.mask)
        };
        assert_eq!(seen(DevicePath::port(1)), (InputSource::Pad, actions));
        assert_eq!(seen(DevicePath::CONSOLE), (InputSource::Console, actions));
    }

    #[test]
    fn an_axis_that_moves_has_one_line_a_second_and_its_last_value() {
        let mut lines = Vec::new();
        let mut axes = AxisLog::default();
        let mut field = |ms, steering| {
            let mut input = DeviceInput::default();
            input.axes[0] = steering;
            axes.take(&Axes {
                path: DevicePath::port(0),
                controls: &top_session::arcade::devices::DRIVING,
                input,
            });
            axes.tell(ms, |level| {
                lines.push((ms, level.label, level.value));
            });
        };
        // At rest there is nothing to say.
        field(0, 128);
        for (ms, steering) in [(16, 144), (32, 160), (48, 176), (1015, 176), (1016, 176)] {
            field(ms, steering);
        }
        field(3000, 176);
        // A load sets the time back.
        field(40, 128);
        assert_eq!(
            lines,
            [
                (16, "Steering", 144),
                (1016, "Steering", 176),
                (40, "Steering", 128)
            ]
        );
    }
}
