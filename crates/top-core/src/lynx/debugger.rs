// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use top_bus::{Observer, av::AudioSink};
use top_state::Slot;
use top_time::Time;

use super::{
    Lynx, Machine,
    audio::PcmCapture,
    board::{ObserveOpts, TABLE},
    video::LynxRetain,
};
use crate::{
    Inspect, Rewind, RuleMatch, RunOutcome, System,
    exec::{Composition, DebugHistory, Execution, Pass, RunMark, flatten, site_order, take_ties},
};

impl System<Lynx> {
    /// Run with ADR-0013 exclusive cuts. The caller can waive the pending
    /// rules reported by this run once through `inspect.resume.replace`.
    pub fn run_lynx_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.run_lynx_stop(
            inspect,
            target,
            recovery,
            endpoint,
            &mut (),
            None,
            ObserveOpts::default(),
        )
    }

    /// Run with ADR-0013 exclusive cuts while capturing rewindable canonical
    /// `SourceId::LynxLcd` video spans.
    pub fn run_lynx_stoppable_with_video<O, R, V>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        video: &mut V,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        V: LynxRetain,
    {
        self.run_lynx_stop(
            inspect,
            target,
            recovery,
            endpoint,
            video,
            None,
            ObserveOpts::default(),
        )
    }

    /// Publish the PCM interval retained by the stoppable run.
    pub fn run_lynx_stoppable_with_audio<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.run_lynx_stop(
            inspect,
            target,
            recovery,
            endpoint,
            &mut (),
            Some(sink),
            ObserveOpts::default(),
        )
    }

    /// Publish both canonical video spans and the retained PCM interval for
    /// a stoppable debugger run.
    pub fn run_lynx_stoppable_with_av<O, R, V>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        video: &mut V,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        V: LynxRetain,
    {
        self.run_lynx_stop(
            inspect,
            target,
            recovery,
            endpoint,
            video,
            Some(sink),
            ObserveOpts::default(),
        )
    }

    /// Publish canonical video and audio, with optional Mikey timer and palette
    /// observations sent through the same observer as the debugger rules.
    #[allow(clippy::too_many_arguments)] // The AV sinks and Mikey subscription are independent.
    pub fn run_lynx_stoppable_with_mikey<O, R, V>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        video: &mut V,
        sink: &mut impl AudioSink,
        observe_mikey: bool,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        V: LynxRetain,
    {
        self.run_lynx_stop(
            inspect,
            target,
            recovery,
            endpoint,
            video,
            Some(sink),
            ObserveOpts {
                mikey: observe_mikey,
                events: false,
            },
        )
    }

    /// Publish canonical video and audio, with optional Mikey panel and event-viewer
    /// observations routed through the single shared observer (`#421`, `#424`).
    #[allow(clippy::too_many_arguments)] // The AV sinks and observation toggles are independent.
    pub fn run_lynx_stoppable_observed<O, R, V>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        video: &mut V,
        sink: &mut impl AudioSink,
        observe_mikey: bool,
        observe_events: bool,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        V: LynxRetain,
    {
        self.run_lynx_stop(
            inspect,
            target,
            recovery,
            endpoint,
            video,
            Some(sink),
            ObserveOpts {
                mikey: observe_mikey,
                events: observe_events,
            },
        )
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)] // Keep the staging and replay transaction in one scope.
    fn run_lynx_stop<O, R, V>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        video: &mut V,
        audio: Option<&mut dyn AudioSink>,
        observe: ObserveOpts,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
        V: LynxRetain,
    {
        let from = self.cut();
        if Lynx::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !inspect.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| endpoint.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        if let Err(error) = self.save(recovery) {
            return RunOutcome::StateError(error);
        }

        if let Some(history) = inspect.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || history.cut != from
            {
                inspect.invalidate_history();
            } else if history.admissions != self.debug_admissions {
                inspect.resume.clear();
            }
        }
        let entry = RunMark::take(inspect);
        let video_mark = video.mark();
        if audio.is_some() {
            let first = self.machine.sys.bus.mixer.index();
            self.machine.sys.bus.pcm.arm(first);
        }
        self.machine.begin_provisional();
        let mut run = Execution::new_reference(inspect, target, &TABLE);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.with_exact_matches();
        self.machine
            .sys
            .run_with_video_observed(&mut run, from.edge, video, observe);

        let cut = Time::lynx(run.stop_at);
        let mut ties = Vec::new();
        take_ties(&mut run.requests, cut.edge, &mut ties);
        if run.through.is_some_and(|edge| edge >= cut.edge) {
            entry.restore(run.exec);
            video.resume(video_mark);
            if let Err(error) = top_state::load(&mut self.machine, recovery) {
                self.machine.sys.bus.pcm.discard();
                return RunOutcome::StateError(error);
            }
            self.machine.begin_provisional();
            let mut retain = Execution::new_reference(run.exec, cut, &TABLE);
            retain.pass = Pass::Retain;
            retain.from = from.edge;
            retain.with_exact_matches();
            self.machine
                .sys
                .run_with_video_observed(&mut retain, from.edge, video, observe);
            take_ties(&mut retain.requests, cut.edge, &mut ties);
        }
        self.machine.set_cut(cut);

        // Steal retained PCM before the tie probe runs one tick past the cut.
        let stolen = audio.is_some().then(|| self.machine.sys.bus.pcm.steal());

        // A probe due at the returned frontier must be reported without
        // publishing its effects, host inputs, counters, video spans, or observer events.
        let inspect = run.exec;
        if let Err(error) = self.save(endpoint) {
            entry.restore(inspect);
            video.resume(video_mark);
            self.machine.sys.bus.pcm.discard();
            let error = top_state::load(&mut self.machine, recovery)
                .err()
                .unwrap_or(error);
            return RunOutcome::StateError(error);
        }
        let mark = RunMark::take(inspect);
        self.machine.begin_provisional();
        let mut test = Execution::new_reference(inspect, Time::lynx(cut.edge + 1), &TABLE);
        test.pass = Pass::Ties;
        test.from = cut.edge;
        test.with_exact_matches();
        self.machine
            .sys
            .run_with_video(&mut test, cut.edge, &mut ());
        take_ties(&mut test.requests, cut.edge, &mut ties);
        mark.restore(test.exec);
        if let Err(error) = top_state::load(&mut self.machine, endpoint) {
            entry.restore(test.exec);
            video.resume(video_mark);
            self.machine.sys.bus.pcm.discard();
            let error = top_state::load(&mut self.machine, recovery)
                .err()
                .unwrap_or(error);
            return RunOutcome::StateError(error);
        }

        if let (Some(sink), Some((first, frames))) = (audio, stolen) {
            PcmCapture::publish(first, &frames, sink);
        }

        let inspect = test.exec;
        inspect.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut,
        });
        if cut != from {
            inspect.resume.clear();
        }
        let mut stops = flatten(ties, |_| None);
        stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
        stops.dedup_by_key(|s| (s.at, s.site, s.occurrence, s.rule_id));
        if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }
}
