// SPDX-License-Identifier: MPL-2.0
//! F9d. The main thread presents, and the runtime owns timing and audio.
use std::{
    hint::black_box,
    io::{self, Write},
    num::NonZeroU64,
    sync::mpsc,
    time::{Duration, Instant},
};

use top_gfx::FramePacket;
use top_host_api::{
    CoreSession, FrameOutputs, Probe, Rule, RuleSelector, RunControl, RunOutcome, Time,
};
use top_runtime::{Command, Event, MonotonicClock, Runtime, RuntimeSession};
use top_session::{DebugSession, EffectJournal, PauseHandle};

use crate::session::PROFILE;

struct Measured {
    session: DebugSession,
    presenter: bool,
    fields: u64,
    finished: mpsc::Sender<()>,
    release: mpsc::Receiver<()>,
    pause: Option<PauseHandle>,
}

impl RuntimeSession for Measured {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }
    fn presenter_session(&mut self) -> Option<&mut DebugSession> {
        self.presenter.then_some(&mut self.session)
    }
    fn cut(&self) -> Time {
        self.session.cut()
    }
    fn ticks_per_second(&self) -> NonZeroU64 {
        self.session.ticks_per_second()
    }
    fn active_lines(&self) -> Option<u32> {
        Some(u32::from(self.session.active_video_lines()))
    }
    fn pause_handle(&mut self) -> Option<PauseHandle> {
        self.pause.clone()
    }

    fn run_field<'a>(
        &'a mut self,
        journal: &mut EffectJournal,
        index: u64,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'a>,
    ) -> RunOutcome {
        // At entry the preceding field's audio, pacing and status are complete.
        if index == self.fields {
            self.finished.send(()).expect("presenter");
            self.release.recv().expect("counter stopped");
            self.session.pause_handle().unwrap().request();
        }
        journal.run_frame(index, &mut self.session, ctl, out)
    }
}

fn handshake() {
    io::stdout().flush().unwrap();
    let mut line = String::new();
    assert!(io::stdin().read_line(&mut line).unwrap() > 0);
}

pub fn run(name: &str, entry: &str, placement: &str, fields: u64) {
    #[allow(clippy::assertions_on_constants)] // Reject debug runs, while allowing debug builds.
    {
        assert!(!cfg!(debug_assertions), "use a release build");
    }
    assert!(matches!(name, "full" | "game" | "game-h32") && fields > 0);
    assert!(matches!(entry, "play" | "armed"));
    assert!(matches!(placement, "core" | "presenter"));
    let presenter = placement == "presenter";
    let armed = entry == "armed";
    let (rom, _) = crate::workload(name);
    let system = crate::machine(crate::board(name), &rom, 1);
    let (finished, done) = mpsc::channel();
    let (resume, release) = mpsc::channel();
    let (runtime, mut frames) = Runtime::spawn(MonotonicClock::default(), None, move |_| {
        let mut session = DebugSession::new(system);
        session.set_dac_profile(PROFILE);
        let pause = Some(session.pause_handle().unwrap());
        if armed {
            session
                .set_rule(Rule {
                    source: top_session::M68K,
                    selector: RuleSelector::Instruction { pc: 0x00ff_fffe },
                })
                .unwrap();
        }
        Ok(Measured {
            session,
            presenter,
            fields,
            finished,
            release,
            pause,
        })
    })
    .unwrap();
    // Drop the sender before the runtime on unwind so a blocked core can exit.
    let release_core = resume;
    println!("READY {}", std::process::id());
    handshake();
    let start = Instant::now();
    runtime.send(0, Command::Resume).unwrap();
    let mut shown = 0;
    let mut fingerprint = 0;
    loop {
        let complete = match done.recv_timeout(Duration::from_millis(1)) {
            Ok(()) => true,
            Err(mpsc::RecvTimeoutError::Timeout) => false,
            Err(err) => panic!("core exited: {err}"),
        };
        if let Some(FramePacket::Software(frame)) = frames.take() {
            shown += 1;
            fingerprint = sample(frame.as_frame());
            frames.recycle(frame);
        }
        drain_events(&runtime);
        if complete {
            break;
        }
    }
    let elapsed = start.elapsed().as_secs_f64();
    let status = runtime.status();
    let dropped = frames.dropped();
    assert_eq!(shown + dropped, fields);
    println!(
        "DONE {elapsed:.6} {:.6} {} {} {} {} {} {:?} {fingerprint:016x}",
        emulated_seconds(status.cut.edge),
        status.missed_deadlines,
        status.slips,
        status.audio.underruns,
        shown,
        dropped,
        status.audio.band
    );
    handshake();
    release_core.send(()).unwrap();
    runtime.shutdown().unwrap();
}

#[allow(clippy::cast_precision_loss)] // Host reporting only.
fn emulated_seconds(edge: u64) -> f64 {
    edge as f64 / crate::NTSC_HZ as f64
}

// Cover geometry and sample the final picture without adding a full frame scan to the measurement.
fn sample(frame: top_host_api::FrameRef<'_>) -> u64 {
    let mut hash = u64::from(frame.width) << 32 | u64::from(frame.height);
    for chunk in black_box(frame.pixels).chunks(4093) {
        hash = hash.rotate_left(7) ^ u64::from(chunk[0]);
    }
    hash
}

fn drain_events(runtime: &Runtime) {
    for event in runtime.events().try_iter() {
        match event {
            Event::Command { result, .. } => {
                result.unwrap();
            }
            Event::Stopped(reason) => panic!("unexpected stop: {reason:?}"),
            _ => {}
        }
    }
}
