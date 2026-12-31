// SPDX-License-Identifier: MPL-2.0
//! The Neo Geo AES and MVS as the desktop runs them (ADR-0021 "Durable
//! storage", ADR-0070 E3).
//!
//! [`NeoGeoSession`] decides what is durable; this module owns the files. The
//! host opens the save store on the core thread and boots the session from it.
//! The session's writer jobs then run on a worker thread, so the core thread
//! never waits on a disk.
//!
//! # Behaviour
//!
//! 1. **Stamp.** Every pass gives the session the host's time, for the stamp of
//!    the calendar in the next image (ADR-0069 K2). The first field is confirmed
//!    before the first pass, so the start gives it too.
//! 2. **Pump.** Every pass of the core loop takes the worker's answers and
//!    offers the next job, at most one in [`GAP`]. A program that writes its
//!    backup RAM all the time does not keep the disk busy.
//! 3. **Failure.** A transient failure is offered again after [`RETRY`], with
//!    the same bytes. A conflict or a refused store detaches the images of the
//!    session, and the session tells the player once. If the worker itself is
//!    gone, the player is told and every later close reports it.
//! 4. **Close.** Quitting and a game switch wait until every confirmed image is
//!    on the disk. The console has no power sequence, so no field runs for it.
//!
//! # Known unknowns
//!
//! None of its own.
use crate::{
    CommandError, NeoGeoCabinetAction, Reply,
    neogeo_store::{NeoGeoStore, NeoGeoWorker},
};
use std::{
    io,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use top_host_api::{
    Effect, EffectKind, EventError, HostEventKind, Message, MessageLevel, MessageTarget,
    MessageType, SourceId,
    neogeo::{CabinetAct, CabinetSwitch},
};
use top_session::{
    NEOGEO_DIP_FREE_PLAY_KEY, NEOGEO_DIP_FREEZE_KEY, NeoGeoSession, NeoGeoStagedCard,
    neogeo_persist::{CardId, Outcome},
};

/// The least time between two writes while the game runs.
const GAP: Duration = Duration::from_millis(500);
/// How long a failed write waits before it is offered again.
const RETRY: Duration = Duration::from_secs(2);
/// Writes of one close that may fail before it gives up.
const CLOSE_FAILURES: u32 = 3;
/// How long a close waits for one answer from the worker.
const CLOSE_WAIT: Duration = Duration::from_secs(20);

/// What a [`NeoGeoCabinetAction`] comes to.
#[derive(Debug)]
pub enum CabinetStep {
    /// It did not change the machine, and this is the answer.
    Done(Reply),
    /// It is this input for the machine.
    Event(HostEventKind),
    /// It is this input, and the store follows the card once the machine has
    /// accepted it.
    Card(HostEventKind, Box<NeoGeoStagedCard>),
}

/// A Neo Geo session with its store.
pub struct NeoGeoDesktop {
    pub(crate) session: NeoGeoSession,
    worker: Option<NeoGeoWorker>,
    in_flight: Option<u64>,
    /// No job is offered before this.
    due: Option<Instant>,
    failures: u32,
    /// The worker is gone, so nothing can be written any more.
    stopped: bool,
    notice: Option<Effect>,
}

impl NeoGeoDesktop {
    /// Wrap a session that was booted from `store`. Run on the core thread: the
    /// worker wakes it. Without a store the session keeps its images in memory.
    ///
    /// # Errors
    /// The worker thread could not be started.
    pub fn new(session: NeoGeoSession, store: Option<NeoGeoStore>) -> io::Result<Self> {
        Ok(Self {
            worker: store.map(NeoGeoWorker::start).transpose()?,
            ..Self::without_store(session)
        })
    }

    /// Wrap a session that keeps its images in memory.
    pub(crate) fn without_store(mut session: NeoGeoSession) -> Self {
        session.set_save_anchor(now_seconds());
        Self {
            session,
            worker: None,
            in_flight: None,
            due: None,
            failures: 0,
            stopped: false,
            notice: None,
        }
    }

    #[must_use]
    pub const fn session(&self) -> &NeoGeoSession {
        &self.session
    }

    pub(crate) const fn has_store(&self) -> bool {
        self.worker.is_some()
    }

    /// What `action` comes to. The machine changes by a host event only, so a
    /// movie has it (ADR-0042 L7).
    ///
    /// # Errors
    /// Refuses a switch or a card slot that the board does not have, and a card
    /// file that is not valid.
    pub(crate) fn cabinet_step(
        &mut self,
        action: NeoGeoCabinetAction,
    ) -> Result<CabinetStep, CommandError> {
        let unsupported = || CommandError::Input(EventError::Unsupported);
        let act = match action {
            NeoGeoCabinetAction::ExportCard => {
                let card = self.session.export_card().to_vec();
                return Ok(CabinetStep::Done(Reply::State(card)));
            }
            NeoGeoCabinetAction::DetachSaves => {
                self.session.detach_saves();
                return Ok(CabinetStep::Done(Reply::Done));
            }
            NeoGeoCabinetAction::SetLiveDip { bit, on } => {
                let key = match bit {
                    6 => NEOGEO_DIP_FREE_PLAY_KEY,
                    7 => NEOGEO_DIP_FREEZE_KEY,
                    _ => return Err(unsupported()),
                };
                let value = if on { "on" } else { "off" };
                return Ok(CabinetStep::Event(HostEventKind::Option {
                    key: key.into(),
                    value: value.into(),
                }));
            }
            NeoGeoCabinetAction::InsertCard {
                id,
                sealed,
                expected_head,
                write_protected,
            } => {
                if !self.session.has_card_slot() {
                    return Err(unsupported());
                }
                let saves = self.session.saves().ok_or_else(unsupported)?;
                let staged = saves
                    .stage_card(
                        CardId(id),
                        sealed.as_deref(),
                        expected_head,
                        write_protected,
                    )
                    .map_err(|error| {
                        CommandError::Io(io::Error::other(format!(
                            "Could not insert card: {error:?}"
                        )))
                    })?;
                let act = CabinetAct::CardIn {
                    image: Box::new(staged.card.bytes),
                    write_protected: staged.card.write_protected,
                };
                return Ok(CabinetStep::Card(
                    HostEventKind::NeoGeoCabinet(act),
                    Box::new(staged),
                ));
            }
            NeoGeoCabinetAction::Coin1 => CabinetAct::Press(CabinetSwitch::Coin1),
            NeoGeoCabinetAction::Coin2 => CabinetAct::Press(CabinetSwitch::Coin2),
            NeoGeoCabinetAction::Coin3 => CabinetAct::Press(CabinetSwitch::Coin3),
            NeoGeoCabinetAction::Coin4 => CabinetAct::Press(CabinetSwitch::Coin4),
            NeoGeoCabinetAction::NextGame => CabinetAct::Press(CabinetSwitch::NextGame),
            NeoGeoCabinetAction::PrevGame => CabinetAct::Press(CabinetSwitch::PreviousGame),
            NeoGeoCabinetAction::Test => CabinetAct::Press(CabinetSwitch::Test),
            NeoGeoCabinetAction::Service => CabinetAct::Press(CabinetSwitch::Service),
            NeoGeoCabinetAction::EjectCard => CabinetAct::CardOut,
            NeoGeoCabinetAction::SetCardWriteProtect(on) => CabinetAct::CardProtect(on),
        };
        Ok(CabinetStep::Event(HostEventKind::NeoGeoCabinet(act)))
    }

    /// One pass of the core loop. It never blocks.
    pub(crate) fn pump(&mut self) {
        self.session.set_save_anchor(now_seconds());
        while let Some(worker) = &self.worker {
            match worker.replies.try_recv() {
                Ok((id, outcome)) => self.answer(id, outcome),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    // No answer comes for a job that it had.
                    self.stop();
                    break;
                }
            }
        }
        if self.due.is_none_or(|due| Instant::now() >= due) {
            self.offer();
        }
    }

    pub(crate) fn take_notice(&mut self) -> Option<Effect> {
        self.notice.take()
    }

    fn answer(&mut self, id: u64, outcome: Outcome) {
        if self.in_flight == Some(id) {
            self.in_flight = None;
        }
        if matches!(outcome, Outcome::Failed { .. }) {
            self.failures = self.failures.saturating_add(1);
            self.due = Some(Instant::now() + RETRY);
            if self.failures == 1 {
                self.warn(
                    "The Neo Geo save could not be written. TopEmu will keep trying while the game runs.",
                );
            }
        } else {
            self.failures = 0;
            self.due = Some(Instant::now() + GAP);
        }
        self.session.acknowledge_save(id, outcome);
    }

    /// Hand the writer's next job to the worker, unless it has one.
    fn offer(&mut self) {
        if self.stopped || self.in_flight.is_some() {
            return;
        }
        let Some(worker) = &self.worker else { return };
        let Some(job) = self.session.save_write().cloned() else {
            return;
        };
        let id = job.id;
        if worker.submit(job).is_ok() {
            self.in_flight = Some(id);
        } else {
            self.stop();
        }
    }

    fn stop(&mut self) {
        self.in_flight = None;
        if !self.stopped {
            self.stopped = true;
            self.warn("The Neo Geo save writer stopped. Progress is not being saved.");
        }
    }

    fn warn(&mut self, text: &str) {
        self.notice = Some(Effect {
            time: self.session.cut(),
            source: SourceId(0),
            ordinal: 0,
            kind: EffectKind::Message(Message {
                text: text.into(),
                duration_ms: 6_000,
                priority: 1,
                level: MessageLevel::Warn,
                target: MessageTarget::All,
                kind: MessageType::Notification,
                progress: -1,
            }),
        });
    }

    /// Wait until every confirmed image is on the disk, or give up.
    pub(crate) fn flush(&mut self) -> io::Result<()> {
        let mut failures = 0;
        loop {
            self.offer();
            if self.stopped {
                return Err(io::Error::other("The Neo Geo save writer stopped."));
            }
            let Some(worker) = self.worker.as_ref().filter(|_| self.in_flight.is_some()) else {
                // Nothing is left to write, or the images are private.
                return Ok(());
            };
            let (id, outcome) = worker
                .replies
                .recv_timeout(CLOSE_WAIT)
                .map_err(|_| io::Error::other("The Neo Geo save did not finish."))?;
            let failed = matches!(outcome, Outcome::Failed { .. });
            self.answer(id, outcome);
            if failed {
                failures += 1;
                if failures >= CLOSE_FAILURES {
                    return Err(io::Error::other("The Neo Geo save could not be written."));
                }
            }
        }
    }

    pub(crate) fn close(&mut self) -> io::Result<()> {
        let flushed = self.flush();
        let closed = self.worker.take().map_or(Ok(()), NeoGeoWorker::close);
        flushed.and(closed)
    }
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// MVS hard DIP byte, active low, shared by both cabinet entry points.
#[must_use]
pub fn dip_byte<'a>(
    controller: crate::NeoGeoControllerKind,
    option: impl Fn(&str) -> Option<&'a str>,
) -> u8 {
    use crate::{
        NEOGEO_DIP_CHUTES_KEY, NEOGEO_DIP_COMM_ID_KEY, NEOGEO_DIP_CONTROLLER_KEY,
        NEOGEO_DIP_FREE_PLAY_KEY, NEOGEO_DIP_FREEZE_KEY, NEOGEO_DIP_LINK_KEY,
        NEOGEO_DIP_SETTING_KEY, NeoGeoControllerKind,
    };
    use top_session::{
        NEOGEO_DIP_CABINET, NEOGEO_DIP_FREE_PLAY, NEOGEO_DIP_FREEZE, NEOGEO_DIP_LINK_ENABLE,
        NEOGEO_DIP_LINK_ID, NEOGEO_DIP_MAHJONG, NEOGEO_DIP_SETTING_MODE,
    };
    let mut byte = 0xFFu8;
    let on = |name| option(name) == Some("on");
    if on(NEOGEO_DIP_SETTING_KEY) {
        byte &= !NEOGEO_DIP_SETTING_MODE;
    }
    let chutes_on = match option(NEOGEO_DIP_CHUTES_KEY) {
        Some(v) => v == "on",
        None => controller == NeoGeoControllerKind::Kizuna4p,
    };
    if chutes_on {
        byte &= !NEOGEO_DIP_CABINET;
    }
    let mahjong_on = match option(NEOGEO_DIP_CONTROLLER_KEY) {
        Some(v) => v == "on",
        None => controller == NeoGeoControllerKind::Mahjong,
    };
    if mahjong_on {
        byte &= !NEOGEO_DIP_MAHJONG;
    }
    let comm_id = option(NEOGEO_DIP_COMM_ID_KEY)
        .and_then(|s| s.parse::<u8>().ok())
        .unwrap_or(0)
        & 0x03;
    // Active-low 2-bit ID in bits 3..=4.
    let inv_id = (!comm_id & 0x03) << 3;
    byte = (byte & !NEOGEO_DIP_LINK_ID) | inv_id;
    if on(NEOGEO_DIP_LINK_KEY) {
        byte &= !NEOGEO_DIP_LINK_ENABLE;
    }
    if on(NEOGEO_DIP_FREE_PLAY_KEY) {
        byte &= !NEOGEO_DIP_FREE_PLAY;
    }
    if on(NEOGEO_DIP_FREEZE_KEY) {
        byte &= !NEOGEO_DIP_FREEZE;
    }
    byte
}

#[cfg(test)]
pub(crate) mod tests;
