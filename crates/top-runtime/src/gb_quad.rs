// SPDX-License-Identifier: MPL-2.0
//! Native input and asynchronous battery I/O for the DMG-07 desk.

use std::{
    collections::BTreeSet,
    fs, io,
    num::NonZeroU64,
    path::Path,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
};

use top_core::{
    System,
    gb::{
        Gb,
        dmg07::{GbQuadSeat, QUAD_DELIVERY_TICKS},
    },
};
use top_host_api::{
    CoreSession, ExecutionPhase, FrameOutputs, FrameRef, HostEvent, HostEventKind, RunControl,
    RunOutcome, Time, clock::ClockChoice,
};
use top_session::{
    EffectJournal, WriteAck,
    gb::CartClock,
    gb_quad::{GbQuadSession, gb_quad_save_filename},
};

use crate::{
    Clock, FieldCadence, FrameReceiver, Runtime, RuntimeOptions, RuntimeSession,
    input::{Button, Control, InputProvider},
    io_worker::SaveWorker,
    session::RuntimeRewind,
};

const BUTTONS: [Button; 8] = [
    Button::Up,
    Button::Down,
    Button::Left,
    Button::Right,
    Button::B,
    Button::A,
    Button::Select,
    Button::Start,
];
const KEYS: [[u16; 8]; 4] = [
    [0x52, 0x51, 0x50, 0x4f, 0x1d, 0x1b, 0x06, 0x28],
    [0x1a, 0x16, 0x04, 0x07, 0x09, 0x0a, 0x15, 0x17],
    [0x0c, 0x0e, 0x0d, 0x0f, 0x11, 0x10, 0x18, 0x12],
    [0x60, 0x5a, 0x5c, 0x5e, 0x59, 0x5b, 0x5f, 0x61],
];

/// Import a seat's durable image and start its clock, before coupling. A
/// missing B–D slot may borrow the standalone image as a read-only seed.
///
/// # Errors
/// Returns save read, decode or import errors.
pub fn seed_battery(
    system: &mut System<Gb>,
    seat: GbQuadSeat,
    folder: &Path,
    clock: ClockChoice,
) -> io::Result<CartClock> {
    let Some(name) = gb_quad_save_filename(system, seat) else {
        return Ok(CartClock::default());
    };
    let mut image = read_optional(&folder.join(name))?;
    if image.is_none()
        && seat != GbQuadSeat::A
        && let Some(standalone) = gb_quad_save_filename(system, GbQuadSeat::A)
    {
        image = read_optional(&folder.join(standalone))?;
    }
    let (_, clock) = CartClock::open(system, image.as_deref(), clock).map_err(|error| {
        io::Error::other(format!(
            "{} battery save is unreadable. {error:?}",
            seat.label()
        ))
    })?;
    Ok(clock)
}

fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io::Error::other(format!(
            "Could not read {}. {error}",
            path.display()
        ))),
    }
}

struct QuadInput<I> {
    provider: I,
    pressed: BTreeSet<Control>,
}

impl<I: InputProvider> QuadInput<I> {
    fn latch(&mut self, session: &mut GbQuadSession) {
        let cut = session.cut();
        self.provider
            .poll(cut.edge / QUAD_DELIVERY_TICKS, &mut |change| {
                if change.pressed {
                    self.pressed.insert(change.control);
                } else {
                    self.pressed.remove(&change.control);
                }
            });
        for seat in GbQuadSeat::ALL {
            let keys = KEYS[seat as usize];
            let slot = seat as u8;
            let buttons = BUTTONS
                .into_iter()
                .zip(keys)
                .fold(0, |mask, (button, key)| {
                    let pressed = self.pressed.contains(&Control::Gamepad(slot, button))
                        || self.pressed.contains(&Control::Key(key));
                    mask | (u16::from(pressed) << (button as u8))
                });
            // Four independent pad levels, stamped at the current cut.
            let _ = session.push_event(HostEvent {
                at: Some(cut),
                kind: HostEventKind::Pad {
                    port: u32::from(slot),
                    buttons,
                },
            });
        }
    }
}

struct Battery {
    worker: Option<SaveWorker>,
    pending: Option<u64>,
    reported_failure: bool,
}

impl Battery {
    fn poll(&mut self, session: &mut GbQuadSession, seat: GbQuadSeat) -> io::Result<()> {
        self.receive(session, seat, false)?;
        self.offer(session, seat)
    }

    fn offer(&mut self, session: &mut GbQuadSession, seat: GbQuadSeat) -> io::Result<()> {
        if self.pending.is_some() {
            return Ok(());
        }
        let Some(worker) = &self.worker else {
            return Ok(());
        };
        let Some(write) = session.take_save_write(seat) else {
            return Ok(());
        };
        if let Err(error) = worker.write((write.id, write.bytes)) {
            session.acknowledge_save(seat, write.id, WriteAck::Incomplete);
            return Err(error);
        }
        self.pending = Some(write.id);
        Ok(())
    }

    fn receive(
        &mut self,
        session: &mut GbQuadSession,
        seat: GbQuadSeat,
        wait: bool,
    ) -> io::Result<()> {
        let (Some(worker), Some(expected)) = (&self.worker, self.pending) else {
            return Ok(());
        };
        let reply = if wait {
            worker
                .replies
                .recv()
                .map_err(|_| TryRecvError::Disconnected)
        } else {
            worker.replies.try_recv()
        };
        let result = match reply {
            Ok((id, result)) if id == expected => result,
            Ok(_) => Err(io::Error::other("Unexpected battery write acknowledgment")),
            Err(TryRecvError::Empty) => return Ok(()),
            Err(TryRecvError::Disconnected) => Err(io::Error::other("Battery writer stopped")),
        };
        self.pending = None;
        session.acknowledge_save(
            seat,
            expected,
            if result.is_ok() {
                WriteAck::Complete
            } else {
                WriteAck::Incomplete
            },
        );
        result
    }

    fn flush(&mut self, session: &mut GbQuadSession, seat: GbQuadSeat) -> io::Result<()> {
        // A failed previous offer is requeued by receive. Try the newest
        // confirmed image once more for this explicit flush.
        let _ = self.receive(session, seat, true);
        set_host_time(session);
        session.save_clock(seat);
        self.offer(session, seat)?;
        self.receive(session, seat, true)
    }
}

/// The stamps of the saves need the time now.
fn set_host_time(session: &mut GbQuadSession) {
    if let Some(utc) = crate::launch::gb::now_unix_seconds() {
        session.set_save_epoch(utc);
    }
}

impl Drop for Battery {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.close();
        }
    }
}

struct LinkedGbQuad<I> {
    session: GbQuadSession,
    input: QuadInput<I>,
    batteries: [Option<Battery>; 4],
    failures: Sender<io::Error>,
    field_start: Option<Time>,
}

impl<I: InputProvider> LinkedGbQuad<I> {
    fn poll_batteries(&mut self) {
        set_host_time(&mut self.session);
        for seat in GbQuadSeat::ALL {
            if let Some(battery) = &mut self.batteries[seat as usize] {
                match battery.poll(&mut self.session, seat) {
                    Ok(()) if battery.pending.is_none() => battery.reported_failure = false,
                    Err(error) if !battery.reported_failure => {
                        battery.reported_failure = true;
                        let _ = self.failures.send(io::Error::other(format!(
                            "{} battery save failed. {error}",
                            seat.label()
                        )));
                    }
                    _ => {}
                }
            }
        }
    }
}

impl<I: InputProvider> RuntimeSession for LinkedGbQuad<I> {
    fn clock_readings(&self) -> Vec<top_host_api::clock::ClockReading> {
        self.session.clock_readings()
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }
    fn cut(&self) -> Time {
        self.session.cut()
    }
    fn ticks_per_second(&self) -> NonZeroU64 {
        self.session.ticks_per_second()
    }
    fn port_one_device(&self) -> Option<u32> {
        Some(1)
    }
    fn port_two_device(&self) -> Option<u32> {
        Some(1)
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.session.session_identity().behaviour_epoch)
    }

    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        Some(self.session.picture())
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(&mut self.session)
    }

    fn run_field<'frame>(
        &'frame mut self,
        journal: &mut EffectJournal,
        index: u64,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        if ctl.phase == ExecutionPhase::Retained {
            self.field_start = Some(self.session.cut());
            self.input.latch(&mut self.session);
        }
        journal.run_frame(index, &mut self.session, ctl, out)
    }

    fn take_field_cadence(&mut self) -> Option<FieldCadence> {
        let start = self.field_start.take()?;
        self.poll_batteries();
        let ticks = self.cut().edge - start.edge;
        (ticks != 0).then_some(FieldCadence {
            ticks,
            aligned: ticks == QUAD_DELIVERY_TICKS,
        })
    }

    fn commit_durable(&mut self) -> io::Result<()> {
        let mut result = Ok(());
        for seat in GbQuadSeat::ALL {
            if let Some(battery) = &mut self.batteries[seat as usize] {
                result = result.and(battery.flush(&mut self.session, seat));
            }
        }
        result
    }

    fn finish_console(&mut self) -> io::Result<()> {
        let mut result = self.commit_durable();
        for battery in self.batteries.iter_mut().flatten() {
            if let Some(worker) = battery.worker.take() {
                result = result.and(worker.close());
            }
        }
        result
    }
}

impl Runtime {
    /// Start a paused quad session, with four physical pad slots and a worker
    /// for each occupied battery-backed seat.
    ///
    /// # Errors
    /// Returns runtime or save-worker startup errors.
    pub fn spawn_gb_quad(
        clock: impl Clock + Send + 'static,
        session: GbQuadSession,
        folder: &Path,
        input: impl InputProvider + 'static,
        mut options: RuntimeOptions,
    ) -> io::Result<(Self, FrameReceiver, Receiver<io::Error>)> {
        let paths = GbQuadSeat::ALL.map(|seat| {
            session
                .battery_save_filename(seat)
                .map(|name| folder.join(name))
        });
        let (failures, notices) = mpsc::channel();
        options.input = None;
        let (runtime, frames) = Self::spawn_with(clock, None, options, move |_| {
            let mut batteries = [None, None, None, None];
            for (slot, path) in batteries.iter_mut().zip(paths) {
                if let Some(path) = path {
                    *slot = Some(Battery {
                        worker: Some(SaveWorker::start_writing(path)?),
                        pending: None,
                        reported_failure: false,
                    });
                }
            }
            Ok(LinkedGbQuad {
                session,
                input: QuadInput {
                    provider: input,
                    pressed: BTreeSet::new(),
                },
                batteries,
                failures,
                field_start: None,
            })
        })?;
        Ok((runtime, frames, notices))
    }
}
