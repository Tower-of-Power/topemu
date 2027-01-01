// SPDX-License-Identifier: MPL-2.0
use std::{fs, io, sync::mpsc, time::Instant};
use top_activity::{Area, Level, small_step};
use top_host_api::{DebugError, EffectKind, EventError, MessageTarget, RunOutcome, StepUnit};
use top_i18n::t;
use top_runtime::{
    Clock, Command, CommandError, Event, Reply, atomic_replace, input, movie::MovieRefusal,
};
use top_session::M68K;
use top_ui::{
    debugger::{self, View, ViewRequest},
    shell::{SAVE_NEEDS_PICTURE, Screen, ShellCommand},
};

use super::{Desktop, Dialog, Pending, say, slots};

/// Whether "advance one frame" runs one field. The families listed here take
/// the step from their debugger.
pub(super) const fn advances_by_field(family: top_content::Family) -> bool {
    use top_content::Family;

    !matches!(
        family,
        Family::MegaDrive
            | Family::MasterSystem
            | Family::GameGear
            | Family::Sg1000
            | Family::Sc3000
            | Family::NeoGeo
            | Family::NeoGeoCd
            | Family::Pcfx
            | Family::Tdo
            | Family::NeoGeoPocket
            | Family::NeoGeoPocketColor
            | Family::GameBoy
            | Family::GameBoyColor
            | Family::Atari2600
            | Family::Atari7800
    )
}

/// Consoles without a reset button use their power switch.
const fn reset_kind(family: top_content::Family) -> top_host_api::ResetKind {
    use top_content::Family;
    use top_host_api::ResetKind;
    match family {
        Family::Atari2600 | Family::Atari7800 | Family::Lynx | Family::Dc => ResetKind::PowerOn,
        _ => ResetKind::Soft,
    }
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    #[allow(clippy::too_many_lines)] // Synchronize frame, inspector and capture lifetimes in one pump.
    pub(super) fn refresh_game(&mut self) -> (bool, Option<u64>) {
        let recording_changed = self.poll_recording();
        if self
            .game
            .as_ref()
            .is_some_and(|game| game.core.runtime.events().disconnected())
        {
            // The core thread ended on its own: a panic or a damaged restore.
            self.diagnostic_as(
                Level::Error,
                Area::Runtime,
                format_args!("The emulation core stopped unexpectedly"),
            );
            let reason = match self.close() {
                Err(error) => error.to_string(),
                Ok(()) => "The emulation core stopped.".into(),
            };
            self.achievements.unload_game();
            say(&reason);
            self.dialog = Some(Dialog::plain("The game stopped", vec![reason]));
            return (true, None);
        }
        self.flush_queued_save();
        let Some(game) = &mut self.game else {
            return (recording_changed, None);
        };
        let status = game.core.runtime.status();
        self.presenter.video_rotation = status.video_rotation;
        game.speed_line.report(&status);
        if game.core.diagnostic_log.is_some() {
            game.diagnostic_run.sample(&status);
        }
        if game.hosted.is_none()
            && !game.ngcd
            && game.family == top_content::Family::MegaDrive
            && !game.is_pbc()
            && status.port_two_device.is_some()
            && game.last_port_two_device != status.port_two_device
        {
            use top_host_api::OptionSet;
            let configured = crate::settings(&self.config.settings, &game.key);
            let expected = configured
                .value("md_pad_2")
                .and_then(|value| top_session::md_port_choice("md_pad_2", value))
                .map(|(_, id)| if id == 772 { 516 } else { id });
            game.last_port_two_device = status.port_two_device;
            if status.port_two_device != expected {
                self.notice = Some(("State restored a different controller; the attached device is used for this session.".into(), self.clock.now().as_secs_f64()+5.));
            }
        }
        self.debugger.set_gdb_address(status.gdb_addr);
        if status.integrity {
            self.debugger.clear_tools();
            self.show_debugger = false;
            self.debugger.close_memory_windows();
            self.debugger.close_watch_overlay();
            if self.vdp_viewers.any_open() {
                self.vdp_viewers.close_all();
            }
        }
        let started = (self.performance.is_some() || self.recording.is_some()).then(Instant::now);
        game.core.frames.interlace = self.presenter.interlace_shown();
        let clock = (self.recording.is_some() || game.core.diagnostic_log.is_some())
            .then_some(&self.clock as &dyn top_runtime::Clock);
        let (new_picture, ticket) = self.presenter.take_timed(&mut game.core.frames, clock);
        if new_picture {
            drop(game.load_wait.take());
            if game.core.diagnostic_log.is_some()
                && let Some(frame) = self.presenter.picture.as_ref()
            {
                game.diagnostic_run.video_mode(frame.as_frame());
            }
        }
        if new_picture && let Some(start) = started {
            let elapsed = start.elapsed();
            if self.recording.is_some() {
                self.recording_conversion += elapsed;
            }
            if let Some(perf) = &mut self.performance {
                perf.converted(elapsed);
            }
        }
        let mut changed =
            recording_changed || new_picture || game.fired_hacks != status.fired_video_hacks;
        if let Some(hosted) = &mut game.hosted
            && let Some(rx) = &hosted.snapshot_rx
        {
            match rx.try_recv() {
                Ok(Some(snapshot)) => {
                    hosted.snapshot_rx = None;
                    hosted.update_snapshot(snapshot);
                    if let Some(cd) = &mut game.cd {
                        cd.reading.titles = hosted.disc_titles();
                    }
                    changed = true;
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    hosted.snapshot_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(cd) = &mut game.cd {
            let fault = status.mld.is_some_and(|mld| mld.fault.is_some());
            changed |= std::mem::replace(&mut cd.reading.video_fault, fault) != fault;
        }
        game.fired_hacks = status.fired_video_hacks;
        changed |= super::events::refresh(game, self.events.open, &status);
        if let Some(reader) = &game.reader {
            match reader.try_recv() {
                Ok(view) => {
                    game.reader = None;
                    game.view = view;
                    self.debugger.accept_tools(&mut game.view);
                    if let Some(stop) = game.stop.take() {
                        self.debugger
                            .observe(&game.view, &RunOutcome::Stopped(stop));
                    }
                    self.debugger
                        .set_running(!game.core.runtime.status().paused);
                    changed = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => game.reader = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if new_picture || !status.paused {
            self.vdp_viewers.clear_preview();
            self.presenter.preview.set(None);
        }
        super::vdp::sync_capture(game, self.vdp_viewers.palette_open());
        let viewers_open = self.vdp_viewers.any_open();
        let memory_open = self.debugger.memory_windows_open();
        let request = if self.show_debugger {
            Some(self.debugger.view_request())
        } else if memory_open || self.debugger.console_open() || self.debugger.watch_overlay_open()
        {
            Some(self.debugger.memory_view_request())
        } else {
            None
        };
        let request = if viewers_open {
            let capture = self.vdp_viewers.capture();
            Some(match request {
                Some(request) => request.with_vdp(capture),
                None => ViewRequest::vdp_only(capture),
            })
        } else {
            request
        };
        let a5200_video = game.family == top_content::Family::Atari5200
            && request.as_ref().is_some_and(ViewRequest::a5200_video);
        if !status.rewinding && a5200_video != game.a5200_video_capture {
            let action = top_host_api::WorkspaceCommand::A5200Video(a5200_video);
            match game.core.send(Command::Workspace(action)) {
                Ok(_) => game.a5200_video_capture = a5200_video,
                Err(error) => super::say(&error.to_string()),
            }
        }
        let a7800_display_list = game.hardware_family == top_content::Family::Atari7800
            && request
                .as_ref()
                .is_some_and(ViewRequest::a7800_display_list);
        if !status.rewinding && a7800_display_list != game.a7800_display_list_capture {
            let action = top_host_api::WorkspaceCommand::A7800Capture(
                top_host_api::A7800Page::DisplayList,
                a7800_display_list,
            );
            match game.core.send(Command::Workspace(action)) {
                Ok(_) => game.a7800_display_list_capture = a7800_display_list,
                Err(error) => super::say(&error.to_string()),
            }
        }
        let a7800_cpu_bus = game.hardware_family == top_content::Family::Atari7800
            && request.as_ref().is_some_and(ViewRequest::a7800_cpu_bus);
        if !status.rewinding && a7800_cpu_bus != game.a7800_cpu_bus_capture {
            let action = top_host_api::WorkspaceCommand::A7800Capture(
                top_host_api::A7800Page::CpuBus,
                a7800_cpu_bus,
            );
            match game.core.send(Command::Workspace(action)) {
                Ok(_) => game.a7800_cpu_bus_capture = a7800_cpu_bus,
                Err(error) => super::say(&error.to_string()),
            }
        }
        let a7800_memory = game.hardware_family == top_content::Family::Atari7800
            && request.as_ref().is_some_and(ViewRequest::a7800_memory);
        if !status.rewinding && a7800_memory != game.a7800_memory_capture {
            let action = top_host_api::WorkspaceCommand::A7800Capture(
                top_host_api::A7800Page::Memory,
                a7800_memory,
            );
            match game.core.send(Command::Workspace(action)) {
                Ok(_) => game.a7800_memory_capture = a7800_memory,
                Err(error) => super::say(&error.to_string()),
            }
        }
        let a7800_dma_budget = game.hardware_family == top_content::Family::Atari7800
            && request.as_ref().is_some_and(ViewRequest::a7800_dma_budget);
        if !status.rewinding && a7800_dma_budget != game.a7800_dma_budget_capture {
            let action = top_host_api::WorkspaceCommand::A7800Capture(
                top_host_api::A7800Page::DmaBudget,
                a7800_dma_budget,
            );
            match game.core.send(Command::Workspace(action)) {
                Ok(_) => game.a7800_dma_budget_capture = a7800_dma_budget,
                Err(error) => super::say(&error.to_string()),
            }
        }
        let a7800_guest = game.hardware_family == top_content::Family::Atari7800
            && request.as_ref().is_some_and(ViewRequest::a7800_guest);
        if !status.rewinding && a7800_guest != game.a7800_guest_capture {
            let action = top_host_api::WorkspaceCommand::A7800Capture(
                top_host_api::A7800Page::Guest,
                a7800_guest,
            );
            match game.core.send(Command::Workspace(action)) {
                Ok(_) => game.a7800_guest_capture = a7800_guest,
                Err(error) => super::say(&error.to_string()),
            }
        }
        let a7800_symbols = game.hardware_family == top_content::Family::Atari7800
            && request.as_ref().is_some_and(ViewRequest::a7800_symbols);
        if !status.rewinding && a7800_symbols != game.a7800_symbols_capture {
            let action = top_host_api::WorkspaceCommand::A7800Capture(
                top_host_api::A7800Page::Symbols,
                a7800_symbols,
            );
            match game.core.send(Command::Workspace(action)) {
                Ok(_) => game.a7800_symbols_capture = a7800_symbols,
                Err(error) => super::say(&error.to_string()),
            }
        }
        let a7800_audio = game.hardware_family == top_content::Family::Atari7800
            && request.as_ref().is_some_and(ViewRequest::a7800_audio);
        if !status.rewinding && a7800_audio != game.a7800_audio_panel {
            let action = top_host_api::WorkspaceCommand::A7800AudioPanel(a7800_audio);
            match game.core.send(Command::Workspace(action)) {
                Ok(_) => game.a7800_audio_panel = a7800_audio,
                Err(error) => super::say(&error.to_string()),
            }
        }
        let jag = request.as_ref().and_then(ViewRequest::jag_device_capture);
        if !status.rewinding && jag != game.jag_device_capture {
            let action = top_host_api::WorkspaceCommand::JagDeviceCapture(jag);
            match game.core.send(Command::Workspace(action)) {
                Ok(_) => game.jag_device_capture = jag,
                Err(error) => super::say(&error.to_string()),
            }
        }
        let jag_bus_timeline = request.as_ref().is_some_and(ViewRequest::jag_bus_timeline);
        if !status.rewinding && jag_bus_timeline != game.jag_bus_timeline_capture {
            let action = top_host_api::WorkspaceCommand::JagBusTimeline(jag_bus_timeline);
            match game.core.send(Command::Workspace(action)) {
                Ok(_) => game.jag_bus_timeline_capture = jag_bus_timeline,
                Err(error) => super::say(&error.to_string()),
            }
        }
        let guest_faults = request.as_ref().is_some_and(ViewRequest::guest_faults);
        if !status.rewinding
            && guest_faults != game.guest_faults_capture.is_some()
            && let Some(switch) = game.guest_faults_capture.or(game.view.fault_switch())
        {
            match game.core.send(Command::Workspace(switch(guest_faults))) {
                Ok(_) => {
                    game.guest_faults_capture = guest_faults.then_some(switch);
                    game.refresh = true;
                }
                Err(error) => super::say(&error.to_string()),
            }
        }
        if game.reader.is_none()
            && (game.refresh || (request.is_some() && new_picture) || request != game.request)
        {
            let was_monitoring = game
                .request
                .as_ref()
                .is_some_and(ViewRequest::pcfx_audio_cd_open);
            let monitoring = request
                .as_ref()
                .is_some_and(ViewRequest::pcfx_audio_cd_open);
            if monitoring != was_monitoring
                && let Err(error) = game.core.send(Command::CapturePcfxAudioCd(monitoring))
            {
                super::say(&error.to_string());
                return (changed, ticket);
            }
            game.request.clone_from(&request);
            game.reader = game
                .core
                .runtime
                .inspect(move |probe, _| {
                    request
                        .zip(probe)
                        .map_or_else(View::default, |(req, probe)| req.capture(probe))
                })
                .ok();
            game.refresh = false;
        }
        (changed, ticket)
    }

    pub(super) fn event(&mut self, event: Event) {
        let log = self
            .game
            .as_ref()
            .and_then(|game| game.core.diagnostic_log.as_ref());
        crate::diagnostic_log::received(log, &event);
        if let Event::Command { tag, .. } = &event
            && let Some(game) = &mut self.game
            && game.pause_intent.is_some_and(|(sent, _)| sent == *tag)
        {
            // The core has taken the newest pause or resume; its status rules.
            game.pause_intent = None;
        }
        match event {
            Event::GuestDiagnostic(diagnostic) => self.guest_diagnostic(&diagnostic),
            Event::ConsoleOff(off) => self.console_off(off),
            event => self.game_event(event),
        }
    }

    /// The console powered itself off, or its close ran out of time: the game
    /// is over and its save is durable, so return to the library.
    fn console_off(&mut self, off: top_runtime::ConsoleOff) {
        let hosted = self.game.as_ref().is_some_and(|game| game.hosted.is_some());
        let message = match off {
            top_runtime::ConsoleOff::PoweredOff if hosted => {
                "The core shut down. Its save is stored."
            }
            top_runtime::ConsoleOff::PoweredOff => "The console powered off. Its save is stored.",
            top_runtime::ConsoleOff::Abrupt => {
                "The console did not shut down in time. The last confirmed save was kept."
            }
        };
        match self.close() {
            Ok(()) => self.notify(message.into(), 6.),
            // The save could not be finished: say so, never that it is stored.
            Err(error) => self.report(error),
        }
        self.achievements.unload_game();
    }

    #[allow(clippy::too_many_lines)] // One dispatch keeps tagged session replies and host UI updates together.
    fn game_event(&mut self, event: Event) {
        let Some(game) = &mut self.game else { return };
        match event {
            Event::Performance(frame) => {
                if let Some(perf) = &mut self.performance {
                    perf.field(*frame);
                }
            }
            Event::Command { tag, result } => {
                let pending = game.pending.remove(&tag);
                match (pending, result) {
                    (_, Ok(Reply::EventSymbols(symbols))) if game.event_feed.is_some() => {
                        self.events.symbols = Some(symbols);
                    }
                    (Some(Pending::EnableIntegrity), Ok(_)) => {
                        // Only an admitted transition hides the desktop Stop control.
                        if let Err(error) = game.core.send(Command::StopGdb) {
                            self.report(error);
                        }
                    }
                    (
                        Some(Pending::EnableIntegrity),
                        Err(CommandError::Debug(DebugError::IntegrityRequiresColdBoot)),
                    ) => {
                        self.achievements.request_cold_boot_prompt(
                            "Enabling Hardcore mode requires a clean cold reboot/reset (ADR-0022 §5)."
                                .to_owned(),
                        );
                        game.refresh = true;
                        for line in self.achievements.drain_logs() {
                            self.diagnostic(format_args!("{line}"));
                        }
                    }
                    (
                        Some(Pending::EnableIntegrity),
                        Err(CommandError::Debug(DebugError::IntegrityOption(
                            top_session::TDO_PLAY_PROFILE_CLAIM_REFUSAL,
                        ))),
                    ) => self.report(self.bridge.locale().t("tdo-claim-requires-exact")),
                    (
                        Some(Pending::EnableIntegrity),
                        Err(CommandError::Debug(DebugError::IntegrityOption(
                            top_session::execution::EXACT_REQUIRED,
                        ))),
                    ) => self.report(self.bridge.locale().t("execution-claim-requires-exact")),
                    (
                        Some(Pending::EnableIntegrity),
                        Err(CommandError::Debug(DebugError::IntegrityOption(reason))),
                    ) if game.family == top_content::Family::Jaguar => {
                        let id = match reason {
                            top_session::jag::CD_SPEED_CLAIM_REFUSAL => "jaguar-claim-cd-speed",
                            top_session::jag::CLOCK_SCALE_CLAIM_REFUSAL => "jaguar-claim-clock-scale",
                            top_session::jag::IDLE_LOOP_CLAIM_REFUSAL => "jaguar-claim-idle-loop",
                            top_session::jag::PLAY_CLAIM_REFUSAL => "jaguar-claim-play",
                            _ => "jaguar-claim-unqualified",
                        };
                        self.report(self.bridge.locale().t(id));
                    }
                    (pending, Err(CommandError::PauseRateLimited { frames_remaining })) => {
                        #[allow(clippy::cast_precision_loss)]
                        let fps = game
                            .core
                            .runtime
                            .status()
                            .content_rate
                            .map_or(60.0, |rate| {
                                rate.numerator as f64 / rate.denominator.get() as f64
                            });
                        let message = self.achievements.handle_pause_rate_limited(
                            frames_remaining,
                            fps,
                            self.config.settings.retroachievements.notifications,
                            self.clock.now().as_secs_f64(),
                        );
                        if matches!(pending, Some(Pending::Debug(_))) {
                            self.debugger.command_failed(message.clone());
                            game.refresh = true;
                        }
                        self.notify(message, 3.0);
                    }
                    (Some(Pending::Events), Err(error)) => {
                        game.event_feed = None;
                        if !game.core.runtime.status().integrity {
                            self.events.open = false;
                            self.report(format!("Event capture refused: {error:?}"));
                        }
                    }
                    (Some(Pending::Cheats), Ok(Reply::Cheats(support))) => {
                        self.cheat_support(support);
                    }
                    (Some(Pending::Palette(modified)), Ok(_)) => {
                        game.refresh = true;
                        if modified && !std::mem::replace(&mut game.palette_notice_seen, true) {
                            let now = self.clock.now().as_secs_f64();
                            if self.screenshot_file.is_none()
                                && self.notice.as_ref().is_none_or(|(_, until)| *until <= now)
                            {
                                self.notice = Some(("Session debug-modified".into(), now + 4.));
                            }
                        }
                    }
                    (
                        pending,
                        Err(CommandError::Debug(DebugError::RefusedBecause(
                            reason @ (top_session::jag::TIMING_DEBUGGER_REQUIRES_EXACT
                            | top_session::TDO_PLAY_PROFILE_DEBUG_REFUSAL),
                        ))),
                    ) => {
                        let id = if reason == top_session::TDO_PLAY_PROFILE_DEBUG_REFUSAL {
                            "tdo-debugger-requires-exact"
                        } else {
                            "jaguar-debugger-requires-exact"
                        };
                        let message = self.bridge.locale().t(id);
                        if self.events.open
                            && matches!(
                                pending,
                                Some(Pending::Debug(debugger::Command::SetRule(_)))
                            )
                        {
                            self.events.rule_result = Some(message.clone());
                        }
                        self.debugger.command_failed(message);
                        game.refresh = true;
                    }
                    (Some(Pending::Debug(action)), result) => {
                        if self.events.open && matches!(action, debugger::Command::SetRule(_)) {
                            self.events.rule_result = match &result {
                                Ok(Reply::Rule(id)) => Some(format!("Created rule #{id}")),
                                Err(CommandError::Debug(DebugError::InvalidCondition {
                                    offset,
                                })) => Some(format!("Invalid condition at byte {offset}")),
                                Err(error) => Some(format!("Rule refused: {error:?}")),
                                _ => None,
                            };
                        }
                        let outcome = match result {
                            // The cut the runtime admitted the pause at, not
                            // the status read now, which may have moved on.
                            Ok(Reply::Paused(cut)) => Ok(Some(cut)),
                            Ok(_) => Ok(None),
                            Err(CommandError::MustBePaused) => {
                                self.debugger.command_failed(
                                    "Stop rewinding and pause before retrying.".into(),
                                );
                                game.refresh = true;
                                return;
                            }
                            Err(CommandError::Io(error))
                                if matches!(action, debugger::Command::StartGdb { .. }) =>
                            {
                                self.debugger.command_failed(format!(
                                    "Could not start the local GDB server: {error}"
                                ));
                                game.refresh = true;
                                return;
                            }
                            Err(CommandError::Debug(error)) => Err(error),
                            Err(_) => Err(DebugError::Unsupported),
                        };
                        self.debugger.command_result(&game.view, &action, outcome);
                        game.refresh = true;
                    }
                    (Some(Pending::ExportTdoNvram(path)), Ok(Reply::State(bytes))) => {
                        match super::tdo_nvram::export_new(&path, &bytes) {
                            Ok(()) => self.notify(t!("tdo-nvram-exported"), 2.),
                            Err(error) => self.report(error),
                        }
                    }
                    (Some(Pending::MemoryCard(slot, choice)), result) => {
                        self.card_answer(slot, choice, result.is_ok());
                    }
                    (Some(Pending::Clocks), result) => self.clocks_read(result),
                    (Some(Pending::ClockChange), result) => self.clock_changed(result.is_ok()),
                    (Some(Pending::KeepSave(id)), result) => {
                        self.saves_kept(Screen::One, id, result.is_ok());
                    }
                    (Some(Pending::MemoryCardImage(slot)), Ok(Reply::State(bytes))) => {
                        self.card_image(slot, Some(&bytes));
                    }
                    (Some(Pending::MemoryCardImage(slot)), _) => self.card_image(slot, None),
                    (Some(Pending::ExportMemoryCard(path)), Ok(Reply::State(bytes))) => {
                        self.write_card(&path, &bytes);
                    }
                    (
                        Some(Pending::Load(slot)),
                        Err(CommandError::Load(top_session::GuardError::Load(
                            top_host_api::StateError::OtherUnit { at, unit },
                        ))),
                    ) => self.state_needs_card(slot, at, unit),
                    (Some(Pending::ExportMemoryCard(_)), Err(_)) => {
                        self.report(t!("memory-cards-export-empty"));
                    }
                    (Some(Pending::ExportPceSave(path)), Ok(Reply::State(bytes))) => {
                        match atomic_replace(&path, &bytes) {
                            Ok(()) => self.notify(t!("pce-save-exported"), 2.),
                            Err(error) => self.report(error),
                        }
                    }
                    (Some(Pending::ImportPceSave), Ok(_)) => {
                        self.notify(t!("pce-save-imported"), 2.);
                    }
                    (Some(Pending::ImportPceSave), Err(error)) => {
                        let message = match error {
                            CommandError::State(top_host_api::StateError::Refused) => {
                                t!("pce-save-import-integrity")
                            }
                            _ => t!("pce-save-import-refused"),
                        };
                        self.report(message);
                    }
                    (Some(Pending::GbaCheats), Err(error)) => {
                        let reason = match error {
                            CommandError::Debug(DebugError::RefusedBecause(reason)) => {
                                reason.to_owned()
                            }
                            CommandError::Debug(DebugError::QueueFull) => {
                                t!("cheats-gba-too-many")
                            }
                            _ => t!("cheats-gba-session"),
                        };
                        self.report(t!("cheats-gba-refused", reason = reason));
                    }
                    (Some(Pending::SwipeCard(count)), Ok(_)) => {
                        self.notify(t!("ereader-card-queued", count = count), 4.);
                    }
                    (Some(Pending::SwipeCard(_)), Err(error)) => {
                        let message = match error {
                            CommandError::Input(EventError::Full) => {
                                t!("ereader-card-queue-full")
                            }
                            _ => t!("ereader-card-refused"),
                        };
                        self.report(message);
                    }
                    (_, Ok(Reply::Roll(page))) => {
                        self.input_roll.update(super::movies::roll_page(*page));
                        game.refresh = true;
                    }
                    (_, Ok(Reply::Movie(movie))) => {
                        self.input_roll.close();
                        self.save_movie(&movie);
                    }
                    // The answer to the card that goes in counts. Nothing was
                    // recording any more when the game closed.
                    (Some(Pending::MemoryCardOut), _)
                    | (Some(Pending::MovieAtClose), Err(CommandError::Movie(MovieRefusal::Idle))) =>
                        {}
                    (_, Err(CommandError::Movie(refusal))) => self.report(t!(
                        "shell-notice-movie-refused",
                        reason = refusal.to_string()
                    )),
                    (Some(Pending::ExportPcfx(path, store)), Ok(Reply::State(bytes))) => {
                        let message = match store {
                            top_session::PcfxSaveStore::Internal => "pcfx-exported-internal",
                            top_session::PcfxSaveStore::FxBmp => "pcfx-exported-card",
                        };
                        match atomic_replace(&path, &bytes) {
                            Ok(()) => self.notify(self.bridge.locale().t(message), 2.),
                            Err(error) => self.report(error),
                        }
                    }
                    (Some(Pending::ExportBram(path)), Ok(Reply::State(bytes))) => {
                        match atomic_replace(&path, &bytes) {
                            Ok(()) => self.notify("Exported backup RAM".into(), 2.),
                            Err(error) => self.report(error),
                        }
                    }
                    (Some(Pending::Save(slot)), Ok(Reply::State(bytes))) => {
                        let path = game.slot_path(slot);
                        let ra_rx = game.pending_ra_save.remove(&slot);
                        let integrity = game.core.runtime.status().integrity;
                        let _step = small_step!(
                            States,
                            "Write slot {} ({})",
                            slot.get(),
                            crate::launch::report::size(bytes.len() as u64)
                        );
                        match fs::create_dir_all(path.parent().expect("slot has a folder"))
                            .and_then(|()| top_runtime::slot::write(&path, &bytes))
                            .and_then(|()| slots::Slot::read(&path))
                        {
                            Ok(image) => {
                                let sidecar = super::achievements::ra_sidecar_path(&path);
                                let mut sidecar_err = None;
                                if !integrity && !self.achievements.is_hardcore_active() {
                                    if let Some(rx) = ra_rx
                                        && let Ok(Some(progress)) =
                                            rx.recv_timeout(std::time::Duration::from_millis(100))
                                    {
                                        if let Err(err) = atomic_replace(&sidecar, &progress) {
                                            sidecar_err = Some(format!(
                                                "Could not save achievement progress sidecar: {err}"
                                            ));
                                        }
                                    } else {
                                        let _ = fs::remove_file(&sidecar);
                                    }
                                } else {
                                    let _ = fs::remove_file(&sidecar);
                                }
                                game.slots[slot.index()] = image;
                                if let Some(err) = sidecar_err {
                                    self.report(err);
                                }
                                self.notify(format!("Saved slot {}", slot.get()), 2.);
                            }
                            Err(error) => self.report(error),
                        }
                    }
                    (Some(Pending::Load(slot)), Ok(_)) => {
                        // A load leaves the stop behind it: a save now
                        // waits for the next completed field.
                        game.debug_stop = false;
                        if !game.core.runtime.status().integrity
                            && !self.achievements.is_hardcore_active()
                        {
                            let sidecar =
                                super::achievements::ra_sidecar_path(&game.slot_path(slot));
                            if let Ok(progress) = fs::read(&sidecar)
                                && !progress.is_empty()
                                && let Err(err) =
                                    game.core.runtime.deserialize_achievement_progress(progress)
                            {
                                self.report(format!(
                                    "Could not restore achievement progress sidecar: {err}"
                                ));
                            }
                        }
                        self.notify(format!("Loaded slot {}", slot.get()), 2.);
                    }
                    (
                        Some(Pending::Load(slot)),
                        Err(CommandError::Load(top_session::GuardError::Load(
                            top_host_api::StateError::Incompatible,
                        ))),
                    ) if game
                        .cd
                        .as_ref()
                        .is_some_and(|cd| cd.reading.kind != top_ui::shell::DiscKind::Fds)
                        && game.hosted.is_none()
                        && game.family != top_content::Family::Jaguar =>
                    {
                        let set = game.cd.as_ref().expect("CD session").reading.detail.clone();
                        self.report(format!("Slot {} needs the same ordered disc set, console region, BIOS and machine settings. This session: {set}", slot.get()));
                    }
                    (
                        Some(Pending::Load(slot)),
                        Err(CommandError::Load(top_session::GuardError::Load(
                            top_host_api::StateError::IncompatibleOption(
                                top_session::PRO_SD_IDENTITY_FIELD,
                            ),
                        ))),
                    ) => self.report(t!("md-pro-state-mismatch", slot = slot.get())),
                    (
                        Some(Pending::Load(slot)),
                        Err(CommandError::Load(top_session::GuardError::Load(
                            top_host_api::StateError::IncompatibleOption(
                                top_session::jag::STATE_SETTINGS,
                            ),
                        ))),
                    ) => self.report(t!("jaguar-state-machine-mismatch", slot = slot.get())),
                    (
                        Some(Pending::Load(slot)),
                        Err(CommandError::Load(top_session::GuardError::Load(
                            top_host_api::StateError::IncompatibleOption(
                                top_session::jag::STATE_REQUIRES_EXACT,
                            ),
                        ))),
                    ) => self.report(t!(self.bridge.locale() => "jaguar-state-requires-exact", slot = slot.get())),
                    (
                        Some(Pending::Load(slot)),
                        Err(CommandError::Load(top_session::GuardError::Load(
                            top_host_api::StateError::IncompatibleOption(
                                top_session::jag::STATE_REQUIRES_PLAY,
                            ),
                        ))),
                    ) => self.report(t!(self.bridge.locale() => "jaguar-state-requires-play", slot = slot.get())),
                    (
                        Some(Pending::Load(slot)),
                        Err(CommandError::Load(top_session::GuardError::Load(
                            top_host_api::StateError::IncompatibleOption(
                                top_session::jag::STATE_REQUIRES_OLDER_PLAY,
                            ),
                        ))),
                    ) => self.report(t!(self.bridge.locale() => "jaguar-state-requires-older-play", slot = slot.get())),
                    (
                        Some(Pending::Load(slot)),
                        Err(CommandError::Load(top_session::GuardError::Load(
                            top_host_api::StateError::IncompatibleOption(
                                top_session::jag::STATE_SAVES,
                            ),
                        ))),
                    ) => self.report(t!("jaguar-state-save-mismatch", slot = slot.get())),
                    (
                        Some(Pending::Load(slot)),
                        Err(CommandError::Load(top_session::GuardError::Load(error))),
                    ) if game.family == top_content::Family::Jaguar => {
                        self.report(if error == top_host_api::StateError::Incompatible {
                            t!("jaguar-state-machine-mismatch", slot = slot.get())
                        } else {
                            t!("jaguar-state-invalid", slot = slot.get())
                        });
                    }
                    (
                        Some(Pending::Load(slot)),
                        Err(CommandError::Load(top_session::GuardError::Load(
                            top_host_api::StateError::Incompatible,
                        ))),
                    ) if game.family == top_content::Family::Arcade && game.hosted.is_none() => {
                        self.report(t!("arcade-state-machine-mismatch", slot = slot.get()));
                    }
                    // A cartridge can start on another console than the one
                    // that saved the slot, such as after a Region change.
                    (
                        Some(Pending::Load(slot)),
                        Err(CommandError::Load(top_session::GuardError::Load(
                            top_host_api::StateError::Incompatible,
                        ))),
                    ) if matches!(
                        game.family,
                        top_content::Family::MegaDrive | top_content::Family::S32x
                    ) && game.hosted.is_none() =>
                    {
                        self.report(t!("md-state-machine-mismatch", slot = slot.get()));
                    }
                    (
                        Some(Pending::Load(slot)),
                        Err(CommandError::Load(top_session::GuardError::Load(
                            top_host_api::StateError::Incompatible,
                        ))),
                    ) => self.report(t!("state-machine-mismatch", slot = slot.get())),
                    // The cut moved between the check and the save: at a
                    // Developer stop inside a field, say why; anywhere
                    // else, wait for the next completed field (UX-A3).
                    (
                        Some(Pending::Save(slot)),
                        Err(CommandError::State(top_host_api::StateError::Invalid)),
                    ) => {
                        if self.audience.is_developer() && game.debug_stop {
                            self.notify(SAVE_NEEDS_PICTURE.into(), 6.);
                        } else {
                            game.queued_save = Some(slot);
                        }
                    }
                    (Some(Pending::Save(slot)), Err(error)) => {
                        self.report(format!("Slot {} was not saved: {error:?}", slot.get()));
                    }
                    (_, Err(error)) => self.report(format!("Command refused: {error:?}")),
                    _ => {}
                }
            }
            Event::Movie(event) => self.movie_event(event),
            Event::Renderer(drawn_by) => {
                let notice = crate::launch::dc::show_renderer(
                    self.bridge.locale(),
                    &mut game.board,
                    &drawn_by,
                );
                if let Some(cd) = &mut game.cd {
                    cd.reading.short.clone_from(&game.board.short);
                    cd.reading.detail.clone_from(&game.board.full);
                }
                if let Some(notice) = notice {
                    self.notify(notice, 6.);
                }
            }
            Event::Stopped(stop) => {
                let live_m92_error = game
                    .live_m92
                    .then(|| {
                        stop.device_errors
                            .iter()
                            .flat_map(|fault| &fault.diagnostics)
                            .find_map(|diagnostic| match diagnostic {
                                top_host_api::Diagnostic::Media {
                                    container, reason, ..
                                } if container == "m92" => Some(reason.clone()),
                                _ => None,
                            })
                    })
                    .flatten();
                let wrong_float_mode = stop.wrong_float_mode();
                let kdebug_halt = stop
                    .stops
                    .iter()
                    .any(|hit| hit.detail == top_host_api::StopDetail::KDebugHalt);
                // The debugger workspace is a Developer tool: the Player view
                // only learns that the game stopped itself.
                let can_debug = self.audience.is_developer() && !game.lighter_execution();
                if kdebug_halt && can_debug {
                    self.show_debugger = true;
                }
                // The 7800 board stops itself when the BIOS refuses the
                // cartridge (code 1) or selects the 2600's video (code 2).
                let a7800_refusal = (game.hardware_family == top_content::Family::Atari7800)
                    .then(|| stop.device_errors.first().map(|fault| fault.code))
                    .flatten();
                game.reader = None;
                // A breakpoint or an instruction step stops inside a field;
                // a pause and a frame step finish theirs.
                game.debug_stop = !stop.field_finalized;
                game.stop = Some(stop);
                game.refresh = true;
                if let Some(error) = live_m92_error {
                    // The host can fail after the launch was logged as started.
                    let locator = game.locator.clone();
                    self.log_launch(format_args!("Runtime stopped: {locator} kind=m92: {error}"));
                    self.notify(error, 6.);
                }
                if let Some(code @ (1 | 2)) = a7800_refusal {
                    self.report(if code == 1 {
                        top_i18n::t!("error-a7800-signature-refused")
                    } else {
                        top_i18n::t!("error-a7800-2600-video")
                    });
                }
                if wrong_float_mode {
                    self.report(top_i18n::t!("error-float-mode"));
                }
                if kdebug_halt && !can_debug {
                    self.notify(
                        "The game stopped itself (KDebug halt). Resume to continue.".into(),
                        6.,
                    );
                }
            }
            Event::SaveFailed(error) => self.report(error),
            Event::SaveDetached(notice) => self.save_detached(Screen::One, notice),
            Event::MegaNetDialFailed(detail) => {
                use std::io::Write as _;
                let message = format!("Mega Net could not connect to {detail}");
                let _ = writeln!(io::stderr().lock(), "topemu: {message}");
                self.show_notice(message, 6.);
            }
            Event::InputFailed(error) => self.report(format!("Input refused: {error:?}")),
            Event::RewindCaptureFailed(error) => self.report(format!("Rewind failed: {error:?}")),
            Event::HardwareFrameUnsupported => {
                self.report("The presenter cannot draw the core's hardware frame.");
            }
            Event::Effect(effect) => match effect.kind {
                EffectKind::Message(message) => {
                    if message.target != MessageTarget::Osd {
                        say(&message.text);
                    }
                    if message.target != MessageTarget::Log {
                        self.notify(message.text, f64::from(message.duration_ms) / 1000.);
                    }
                }
                EffectKind::GbPrintedPage(_) => {}
                EffectKind::X32Sought => self.disc_seeks_x32(effect.time),
            },
            _ => {}
        }
    }
    #[allow(clippy::too_many_lines)] // Central mapping from shell commands to runtime inputs.
    pub(super) fn game_command(&mut self, command: ShellCommand) -> io::Result<()> {
        if let Some(game) = self.game.as_ref()
            && let Some(cd) = game.cd.as_ref()
        {
            let index = match command {
                ShellCommand::CdDisc(index) => Some(index),
                ShellCommand::CdTray(false) => game
                    .core
                    .runtime
                    .status()
                    .cd_tray
                    .map(|tray| tray.state().2),
                _ => None,
            };
            if index.is_some_and(|index| (index as usize) < cd.targets.len())
                && crate::disc_target::uses_32x_cd(&cd.targets, &self.config.settings) != cd.x32cd
            {
                return Err(io::Error::other(
                    "The disc system choice changed. Start the disc set again to use it.",
                ));
            }
        }
        if let ShellCommand::SaveSlot(slot) = command
            && let Some(game) = self.game.as_mut()
        {
            let status = game.core.runtime.status();
            if !status.slot_ready {
                // The session would refuse it (`save_slot`). Only the
                // Developer view's stop inside a field, whose next picture
                // waits for Advance frame, says why. Anywhere else the save
                // waits for the next completed field: about one field while
                // running, or the first one after a resume (UX-A3).
                // The pause the player last asked for, as the notice says.
                let paused = game.paused();
                let refused = self.audience.is_developer() && paused && game.debug_stop;
                if !refused {
                    game.queued_save = Some(slot);
                }
                if refused {
                    self.notify(SAVE_NEEDS_PICTURE.into(), 6.);
                } else if paused {
                    self.notify(t!("shell-notice-save-queued", slot = slot.get()), 3.);
                }
                return Ok(());
            }
        }
        // Two quick presses must not both read the same stale status.
        let pausing = command == ShellCommand::TogglePause
            && self.game.as_ref().is_some_and(|game| !game.paused());
        let Some(game) = &mut self.game else {
            return Ok(());
        };
        let (command, pending) = match command {
            ShellCommand::Screenshot => return self.save_screenshot(),
            ShellCommand::TogglePause if pausing => (
                Command::UserPause,
                Some(Pending::Debug(debugger::Command::Pause)),
            ),
            ShellCommand::TogglePause | ShellCommand::Continue => {
                return self.debug(debugger::Command::Continue);
            }
            ShellCommand::AdvanceFrame
                if game.hosted.is_some()
                    || game.cd.is_some()
                    || game.linked
                    || game.lighter_execution()
                    || advances_by_field(game.family) =>
            {
                (Command::RunField, None)
            }
            ShellCommand::AdvanceFrame => {
                return self.debug(debugger::Command::Step(StepUnit::Field));
            }
            ShellCommand::StepInstruction => {
                let default = match game.family {
                    top_content::Family::S32x => top_session::SH_MASTER,
                    top_content::Family::Pcfx => top_session::PCFX_V810,
                    top_content::Family::MegaDrive | top_content::Family::Jaguar => M68K,
                    top_content::Family::PcEngine | top_content::Family::SuperGrafx => {
                        top_session::pce::PCE_CPU_SOURCE
                    }
                    _ => top_session::Z80,
                };
                let master = self.debugger.selected_cpu(&game.view).unwrap_or(default);
                return self.debug(debugger::Command::Step(StepUnit::Instruction { master }));
            }
            ShellCommand::SaveSlot(slot) => {
                if !game.core.runtime.status().integrity
                    && !self.achievements.is_hardcore_active()
                    && let Ok(rx) = game.core.runtime.serialize_achievement_progress()
                {
                    game.pending_ra_save.insert(slot, rx);
                }
                (
                    Command::Save {
                        label: format!("Slot {}", slot.get()),
                    },
                    Some(Pending::Save(slot)),
                )
            }
            ShellCommand::LoadSlot(slot) => {
                // A save still waiting for a picture would keep the loaded
                // state instead of the one it was asked for.
                game.queued_save = None;
                let _step = small_step!(States, "Read slot {}", slot.get());
                (
                    Command::Load(fs::read(game.slot_path(slot))?),
                    Some(Pending::Load(slot)),
                )
            }
            ShellCommand::MarsView(view) => {
                return self.set_mars_view(view);
            }
            ShellCommand::GgView(view) => {
                if game.linked {
                    self.presenter.gg_view = view;
                    game.refresh = true;
                }
                return Ok(());
            }
            ShellCommand::GgAudioFocus { seat_b } => {
                if !game.linked {
                    return Ok(());
                }
                (
                    Command::Input(top_host_api::HostEvent {
                        at: None,
                        kind: top_host_api::HostEventKind::Option {
                            key: top_session::GG_AUDIO_FOCUS_KEY.into(),
                            value: if seat_b { "b" } else { "a" }.into(),
                        },
                    }),
                    None,
                )
            }
            ShellCommand::CdTray(open) => (
                Command::Input(top_host_api::HostEvent {
                    at: None,
                    kind: top_host_api::HostEventKind::DiscEjected(open),
                }),
                None,
            ),
            ShellCommand::CdDisc(index) => (
                Command::Input(top_host_api::HostEvent {
                    at: None,
                    kind: top_host_api::HostEventKind::DiscIndex(index),
                }),
                None,
            ),
            ShellCommand::Tape(key) => (
                Command::Input(top_host_api::HostEvent {
                    at: None,
                    kind: top_host_api::HostEventKind::AtariTape(key),
                }),
                None,
            ),
            ShellCommand::Console(switch) => {
                use top_runtime::input::ConsoleAction as Action;
                use top_ui::shell::ConsoleSwitch as Switch;
                (
                    Command::Console(match switch {
                        Switch::GameReset => Action::GameReset,
                        Switch::Select => Action::Select,
                        Switch::Colour => Action::ToggleColour,
                        Switch::LeftDifficulty => Action::ToggleLeftDifficulty,
                        Switch::RightDifficulty => Action::ToggleRightDifficulty,
                        Switch::Pause => Action::Pause,
                        Switch::Start => Action::Start,
                        Switch::Option => Action::Option,
                    }),
                    None,
                )
            }
            ShellCommand::Reset => (
                Command::Input(top_host_api::HostEvent {
                    at: None,
                    kind: top_host_api::HostEventKind::Reset(reset_kind(game.family)),
                }),
                None,
            ),
            ShellCommand::PocketPower => {
                if !game.family.is_pocket() {
                    return Ok(());
                }
                (
                    Command::Input(top_host_api::HostEvent {
                        at: None,
                        kind: top_host_api::HostEventKind::Option {
                            key: top_session::NGP_POWER_KEY.into(),
                            value: "press".into(),
                        },
                    }),
                    None,
                )
            }
            ShellCommand::NeoGeoCoin1 => (
                Command::NeoGeoCabinet(top_runtime::NeoGeoCabinetAction::Coin1),
                None,
            ),
            ShellCommand::NeoGeoCoin2 => (
                Command::NeoGeoCabinet(top_runtime::NeoGeoCabinetAction::Coin2),
                None,
            ),
            ShellCommand::NeoGeoTest => (
                Command::NeoGeoCabinet(top_runtime::NeoGeoCabinetAction::Test),
                None,
            ),
            ShellCommand::NeoGeoService => (
                Command::NeoGeoCabinet(top_runtime::NeoGeoCabinetAction::Service),
                None,
            ),
            ShellCommand::ToggleKeypad
            | ShellCommand::OpenKeypadForPad
            | ShellCommand::CalibrateStick => {
                if game.keypad().is_none() {
                    return Ok(());
                }
                let Some(top_ui::keypad::KeypadAction::Keys { path, keys }) =
                    self.a5200.command(&command)
                else {
                    return Ok(());
                };
                (super::a5200::keys_command(path, keys), None)
            }
            ShellCommand::ToggleConsolePanel | ShellCommand::OpenConsolePanelForPad => {
                super::declared_controls::console_command(&mut self.console_panel, &command);
                return Ok(());
            }
            ShellCommand::OpenNeoGeoManager => {
                self.neogeo_manager.open();
                return Ok(());
            }
            ShellCommand::RewindField => (Command::Rewind { fields: 1 }, None),
            ShellCommand::ToggleFastForward => {
                return game.playback.update(
                    |buttons| buttons.fast_forward_latched = !buttons.fast_forward_latched,
                    |command| game.core.send(command),
                );
            }
            ShellCommand::SetIntegrityMode(enabled) => {
                game.refresh = true;
                (
                    Command::SetIntegrityMode(enabled),
                    enabled.then_some(Pending::EnableIntegrity),
                )
            }
            _ => return Ok(()),
        };
        let tag = if matches!(pending, Some(Pending::Debug(debugger::Command::Pause))) {
            game.send_pause(command, true)?
        } else {
            game.core.send(command)?
        };
        if let Some(pending) = pending {
            game.pending.insert(tag, pending);
        }
        Ok(())
    }

    /// Write a save that waited for a completed picture once the core has
    /// one: the next field while running, or the first after a resume
    /// (UX-A3). A refusal on the way queues it again.
    fn flush_queued_save(&mut self) {
        let Some(game) = &mut self.game else { return };
        let Some(slot) = game
            .queued_save
            .filter(|_| game.core.runtime.status().slot_ready)
        else {
            return;
        };
        game.queued_save = None;
        if let Err(error) = self.game_command(ShellCommand::SaveSlot(slot)) {
            // Keep the save for the next field rather than losing it.
            if let Some(game) = self.game.as_mut() {
                game.queued_save = Some(slot);
            }
            self.report(error);
        }
    }

    fn set_mars_view(&mut self, view: top_host_api::S32xView) -> io::Result<()> {
        if let Some(game) = self.game.as_mut().filter(|g| g.has_mars_video()) {
            game.core.send(Command::Input(top_host_api::HostEvent {
                at: None,
                kind: top_host_api::HostEventKind::Option {
                    key: top_session::S32X_VIDEO_VIEW_KEY.into(),
                    value: view.key().into(),
                },
            }))?;
            self.presenter.mars_view = view;
        }
        Ok(())
    }

    pub(super) fn debug(&mut self, action: debugger::Command) -> io::Result<()> {
        // The ordinary pause toggle uses Continue to resume the game.
        if !matches!(action, debugger::Command::Continue)
            && self
                .game
                .as_ref()
                .is_some_and(super::Running::lighter_execution)
        {
            return Err(io::Error::other(
                self.bridge.locale().t("execution-debugger-requires-exact"),
            ));
        }
        if matches!(
            action,
            debugger::Command::Continue | debugger::Command::Step(_)
        ) {
            self.vdp_viewers.clear_preview();
            self.presenter.preview.set(None);
        }
        let Some(game) = &mut self.game else {
            return Ok(());
        };
        let command = match &action {
            debugger::Command::Workspace(action) => Command::Workspace(action.clone()),
            debugger::Command::StartGdb { port, allow_writes } => Command::StartGdb {
                addr: ([127, 0, 0, 1], *port).into(),
                config: top_runtime::gdb::GdbConfig {
                    allow_writes: *allow_writes,
                },
            },
            debugger::Command::StopGdb => Command::StopGdb,
            debugger::Command::TrackLastWriter(enabled) => Command::TrackLastWriter(*enabled),
            debugger::Command::SetKDebugConsole(enabled) => Command::SetKDebugConsole(*enabled),
            debugger::Command::ClearKDebugConsole => Command::ClearKDebugConsole,
            debugger::Command::BreakAtLabel(label) => Command::BreakAtLabel(label.clone()),
            debugger::Command::SetRule(rule) => Command::SetRule(rule.clone()),
            debugger::Command::ReplaceRule(id, rule) => Command::ReplaceRule(*id, rule.clone()),
            debugger::Command::Clear(id) => Command::ClearRule(*id),
            debugger::Command::Continue => Command::Resume,
            debugger::Command::Pause => Command::Pause,
            debugger::Command::Step(unit) => Command::Step(*unit),
            debugger::Command::SavePng { .. }
            | debugger::Command::SaveJagFiles(_)
            | debugger::Command::SaveVgm { .. }
            | debugger::Command::SaveSnesAudio { .. } => return Ok(()),
        };
        let tag = match &action {
            // The core resumes when it admits a step and pauses again at its
            // stop, so a press before the stop pauses, as it would after.
            debugger::Command::Continue | debugger::Command::Step(_) => {
                game.send_pause(command, false)?
            }
            debugger::Command::Pause => game.send_pause(command, true)?,
            _ => game.core.send(command)?,
        };
        game.pending.insert(tag, Pending::Debug(action));
        Ok(())
    }
}

#[test]
fn dreamcast_reset_keeps_the_selected_disc_and_video_mode() {
    use top_core::{CdMedia, CdTrack};
    use top_host_api::{CoreSession as _, MediaControl as _, ResetKind};
    use top_runtime::launch::dc::{
        BootFirmware, Cable, CivilTime, ConsoleProfile, ConsoleRegion, DcStart,
        ResolvedRenderConfig,
    };

    let disc = |lead_out| {
        let track = CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        };
        CdMedia::new(Box::new([track]), lead_out).unwrap()
    };
    let mut profile = ConsoleProfile::retail(ConsoleRegion::Europe);
    profile.cable = Cable::Rgb;
    let start = DcStart {
        firmware: BootFirmware {
            bytes: vec![0; 0x20_0000].into(),
            revision: "test",
            path: std::path::PathBuf::new(),
        },
        profile,
        discs: vec![disc(190), disc(200), disc(210)],
        initial: 1,
        date: CivilTime::Y2000,
        render: ResolvedRenderConfig::default(),
        execution: top_host_api::ExecutionProfile::Exact,
        renderer: None,
        native: false,
    };
    let mut session = start.open().unwrap();
    assert_eq!(session.image_index(), 1);
    session.set_ejected(true).unwrap();
    session.set_image_index(2).unwrap();
    session.set_ejected(false).unwrap();
    let reset = reset_kind(top_content::Family::Dc);
    assert_eq!(reset, ResetKind::PowerOn);
    session.reset(reset).unwrap();
    assert_eq!((session.ejected(), session.image_index()), (false, 2));
    let fps = session.av_info().fps;
    assert_eq!(fps.numerator, 50 * fps.denominator.get());
}
