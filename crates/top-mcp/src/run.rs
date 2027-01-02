// SPDX-License-Identifier: MPL-2.0
//! The only tools that move emulated time.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use top_host_api::{
    DcNativeState, DcProbeExt, DebugStop, DomainId, HostEvent, HostEventKind, ResetKind, RuleId,
    StepUnit, StopDetail, StopReason,
};

use crate::{
    Result, Server, ToolError,
    args::Args,
    breakpoints::access_name,
    catalog,
    inspect::hex,
    server::{Backend, FrameRemainder, Output, Session},
    visual,
};

const MAX_EVENTS: usize = 2048;
/// Stops one call may continue from by itself before it hands back.
const MAX_LOGGED_STOPS: u64 = 200_000;
const MAX_FRAMES: u64 = 1_000_000;

#[derive(Default)]
pub(crate) struct Outcome {
    pub frames: u64,
    /// The breakpoint, watchpoint, machine event, failed condition or movie
    /// that ended the run.
    pub halt: Option<Value>,
    step: StepEnd,
    pub log_limit: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum StepEnd {
    #[default]
    Pending,
    Done,
    /// The session gave up on the step.
    Lost,
}

impl Session {
    fn describe_stop(&self, stop: &DebugStop) -> Value {
        let cpu = self.cpus.iter().find(|cpu| cpu.source == stop.source);
        let pc = match stop.detail {
            StopDetail::Instruction { pc } | StopDetail::HandlerEntry { pc, .. } => Some(pc),
            _ => stop.location.as_ref().map(|location| location.pc),
        };
        let width = cpu.map_or(8, |cpu| cpu.digits);
        let mut value = json!({
            "hit": true,
            "cpu": cpu.map(|cpu| cpu.id.as_str()),
            "pc": pc,
            "pc_hex": pc.map(|pc| format!("0x{pc:0width$x}")),
            "pcDisplay": pc.zip(cpu).map(|(pc, cpu)| cpu.display(pc.into())),
            "frame": self.frame,
            "masterClock": stop.at.edge,
        });
        if let StopDetail::Access {
            address,
            kind,
            value: data,
            ..
        } = stop.detail
        {
            value["access"] = access_name(kind).into();
            value["address"] = address.into();
            value["address_hex"] = format!("0x{address:0width$x}").into();
            value["value"] = data.into();
        }
        value
    }

    /// Run up to `fields` fields, continuing over hits that only log.
    pub(crate) fn run(&mut self, fields: u64, step: Option<RuleId>) -> Result<Outcome> {
        let mut outcome = Outcome::default();
        let mut logged = 0;
        self.stopped = None;
        while outcome.frames < fields {
            if let Backend::Native(bridge) = &mut self.machine {
                // Even at 1 fps, 384 kHz stereo and the largest RGBA image
                // fit one TPB1 payload in batches of at most 16 frames.
                let count = (fields - outcome.frames).min(16);
                bridge.step(count)?;
                self.frame = bridge.frame;
                self.restored_picture = None;
                outcome.frames += count;
                self.drain_audio();
                continue;
            }
            let reason = self.machine.run_field()?;
            if self.machine.take_movie_pause() {
                outcome.halt = self.movie_halt();
                break;
            }
            self.restored_picture = None;
            self.drain_audio();
            let Some(reason) = reason else {
                outcome.frames += 1;
                self.frame += 1;
                self.turn()?;
                outcome.halt = self.condition_fault()?;
                if outcome.halt.is_some() {
                    break;
                }
                continue;
            };
            self.stop(&reason, step, &mut outcome);
            if reason.field_finalized {
                outcome.frames += 1;
                self.frame += 1;
                self.turn()?;
                if outcome.halt.is_none() {
                    outcome.halt = self.condition_fault()?;
                }
            }
            if step.is_some() && outcome.step == StepEnd::Pending && !reason.step_pending {
                outcome.step = StepEnd::Lost;
            }
            if outcome.halt.is_some() || outcome.step != StepEnd::Pending {
                break;
            }
            logged += 1;
            if logged >= MAX_LOGGED_STOPS {
                outcome.log_limit = true;
                break;
            }
        }
        self.stopped.clone_from(&outcome.halt);
        Ok(outcome)
    }

    fn stop(&mut self, reason: &StopReason, step: Option<RuleId>, outcome: &mut Outcome) {
        for stop in &reason.stops {
            if step == Some(stop.rule_id) {
                outcome.step = if matches!(stop.detail, StopDetail::StepLimit { .. }) {
                    StepEnd::Lost
                } else {
                    StepEnd::Done
                };
                continue;
            }
            let hit = self.describe_stop(stop);
            let mut known = false;
            for point in &mut self.points {
                if !point.rules.contains(&stop.rule_id) {
                    continue;
                }
                known = true;
                point.hits += 1;
                let mut hit = hit.clone();
                hit["handle"] = point.handle.as_str().into();
                hit["name"] = point.name.as_deref().into();
                hit["hit_count"] = point.hits.into();
                if point.log {
                    if self.events.len() == MAX_EVENTS {
                        self.events.pop_front();
                        self.events_lost += 1;
                    }
                    self.events.push_back(hit.clone());
                }
                if point.stop && point.hits > point.skip && outcome.halt.is_none() {
                    outcome.halt = Some(hit);
                }
            }
            if !known && outcome.halt.is_none() {
                let mut hit = hit;
                hit["handle"] = Value::Null;
                hit["reason"] = format!("{:?}", stop.detail).into();
                outcome.halt = Some(hit);
            }
        }
        if !reason.device_errors.is_empty() && outcome.halt.is_none() {
            outcome.halt = Some(json!({
                "hit": true,
                "handle": null,
                "reason": format!("{:?}", reason.device_errors),
                "frame": self.frame,
                "masterClock": reason.cut.edge,
            }));
        }
    }

    pub(crate) fn power_cycle(&mut self, kind: ResetKind) -> Result<()> {
        self.machine.input(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })?;
        self.stopped = None;
        self.restored_picture = None;
        self.clear_mapping_history();
        self.forget_condition_faults();
        self.seen.clear();
        // input.set holds its buttons until the next call, across a reset too.
        if kind == ResetKind::PowerOn {
            self.frame = 0;
            self.audio.clear();
            self.time_remainder_frames = FrameRemainder::Zero;
            // Each run from power-on has the same steps.
            self.wheels.clear();
        }
        for (port, buttons) in self.pads.clone() {
            self.send_pad(port, buttons)?;
        }
        Ok(())
    }
}

pub(crate) fn step_frames(server: &mut Server, args: &Args) -> Result<Output> {
    let frames = args.count("frames", 1, MAX_FRAMES)?;
    let session = server.session()?;
    if args.flag("reset", false) {
        session.power_cycle(ResetKind::PowerOn)?;
    }
    let start = session.frame;
    let target = start
        .checked_add(frames)
        .ok_or_else(|| ToolError::new("Frame count overflow."))?;
    let outcome = session.run(frames, None)?;
    let mut value = json!({
        "frames": outcome.frames,
        "requested": frames,
        "startFrame": start,
        "targetFrame": target,
        "breakpoint_hit": outcome.halt,
        "status": session.status(),
    });
    if outcome.frames != 0
        && let Some((video, audio)) = session.machine.field_digests()
    {
        value["digests"] = json!({
            "vid2": format!("{video:016x}"),
            "aud1": format!("{audio:016x}"),
        });
    }
    if outcome.log_limit {
        value["stopped_early"] = format!(
            "The run stopped after {MAX_LOGGED_STOPS} logged hits. Narrow the watched range, or call again to continue."
        )
        .into();
    }
    Ok(value.into())
}

pub(crate) fn status(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    let mut status = session.status();
    if let Backend::Mame(reference) = &mut session.machine
        && let Some(deck) = reference.tape_status()?
    {
        status["tape"] = deck;
    }
    if let Some(view) = dc_host_code(session) {
        status["host_code"] = view;
    }
    Ok(status.into())
}

/// How a Dreamcast runs SH-4 blocks as host code. `None` for other machines and
/// when the launch did not ask for it. A session that lost its debugger still
/// has a status, so an error is no answer either.
fn dc_host_code(session: &mut Session) -> Option<Value> {
    if session.machine.cut().domain != DomainId::Dc {
        return None;
    }
    let view = session
        .probe(|probe| Ok(probe.dc_ext().and_then(DcProbeExt::dc_native)))
        .ok()??;
    let (state, reason) = match view.state {
        DcNativeState::Active => ("active", None),
        DcNativeState::Refused(reason) => ("refused", Some(reason)),
        DcNativeState::Failed(reason) => ("failed", Some(reason)),
    };
    Some(json!({
        "state": state,
        "reason": reason,
        "blocks_compiled": view.compiled,
        "blocks_refused": view.refused,
        "blocks_released": view.released,
        "clears": view.clears,
        "runs": view.runs,
        "native_instructions": view.native_instructions,
        "block_instructions": view.block_instructions,
        "exact_instructions": view.exact_instructions,
        "idle_instructions": view.idle_instructions,
    }))
}

pub(crate) fn step(server: &mut Server, args: &Args) -> Result<Output> {
    let count = args.count("count", 1, 100_000)?;
    let session = server.session()?;
    if matches!(session.machine, Backend::Mame(_)) {
        return crate::mame::step(session, args, count);
    }
    let limit = args.count("max_frames", 60, MAX_FRAMES)?;
    let mode = args.text("mode").unwrap_or("instruction").to_owned();
    let want = args.text("cpu").map(str::to_owned);
    let address = args.address("address");
    if (mode == "run_to") != address.is_some() {
        return Err(ToolError::new(
            "`address` goes with the mode `run_to`, and only with it.",
        ));
    }
    let (cpu, unit) = session.probe(move |probe| {
        let cpu = catalog::find_cpu(probe, want.as_deref())?;
        let master = cpu.source;
        let unit = match mode.as_str() {
            "instruction" => StepUnit::Instruction { master },
            "over" => StepUnit::Over { master },
            "out" => StepUnit::Out { master },
            "source" => StepUnit::Source { master },
            "line" => StepUnit::Line,
            "run_to" => {
                let pc = match &address {
                    Some(address) => catalog::resolve(probe, cpu.space, address)?,
                    None => return Err(ToolError::new("`address` is required.")),
                };
                StepUnit::RunTo {
                    master,
                    pc: u32::try_from(pc)
                        .map_err(|_| ToolError::new("The address is too large."))?,
                }
            }
            _ => {
                return Err(ToolError(format!(
                    "`mode` must be instruction, over, out, run_to, line or source, not `{mode}`."
                )));
            }
        };
        Ok((cpu, unit))
    })?;
    let start = session.frame;
    let mut done = 0;
    let mut halt = None;
    let mut note = None;
    while done < count {
        let id = session.probe(move |probe| Ok(probe.step(unit)?))?;
        let outcome = session.run(limit, Some(id));
        let finished = matches!(&outcome, Ok(outcome) if outcome.step == StepEnd::Done);
        if !finished {
            // A step left armed would end some later run.
            let _ = session.probe(move |probe| {
                let _ = probe.clear_rule(id);
                Ok(())
            });
        }
        let outcome = outcome?;
        done += u64::from(finished);
        halt = outcome.halt;
        if halt.is_some() {
            break;
        }
        if !finished {
            note = Some(if outcome.log_limit {
                "The step crossed too many logged hits."
            } else {
                "The step did not complete within its frame limit."
            });
            break;
        }
    }
    let source = cpu.source;
    let line = session.probe(move |probe| {
        Ok(probe.location(source).ok().map(|location| {
            let text = probe
                .listing(source, location.pc, 1)
                .ok()
                .and_then(|lines| lines.into_iter().next())
                .map(|line| line.text);
            (location.pc, text)
        }))
    })?;
    let (pc, text) = line.map_or((None, None), |(pc, text)| (Some(pc), text));
    Ok(json!({
        "cpu": cpu.id,
        "steps": done,
        "completed": done == count,
        "note": note,
        "frames": session.frame.saturating_sub(start),
        "pc": pc,
        "pc_hex": pc.map(|pc| format!("0x{pc:0width$x}", width = cpu.digits)),
        "pcDisplay": pc.map(|pc| cpu.display(pc.into())),
        "instruction": text,
        "breakpoint_hit": halt,
        "status": session.status(),
    })
    .into())
}

pub(crate) fn free_run(_: &mut Server, _: &Args) -> Result<Output> {
    Err(ToolError::new(
        "This server does not run freely, so time never passes between calls. Use run.step_frames with the number of frames you want.",
    ))
}

/// Always true here: the machine rests between calls.
pub(crate) fn halt(server: &mut Server, args: &Args) -> Result<Output> {
    status(server, args)
}

pub(crate) fn step_until(server: &mut Server, args: &Args) -> Result<Output> {
    let mode = args.text("mode").unwrap_or("change").to_owned();
    if !matches!(mode.as_str(), "change" | "stable" | "non_solid") {
        return Err(ToolError(format!(
            "`mode` must be change, stable or non_solid, not `{mode}`."
        )));
    }
    let max_frames = args.count("max_frames", 300, MAX_FRAMES)?;
    let stable_need = args.count("stable_frames", 4, 60)?;
    let check_every = args.count("check_every", 1, 60)?;
    let session = server.session()?;

    let initial_hash = session
        .current_picture()
        .ok()
        .map(|pic| hex(&Sha256::digest(&pic.rgb)));
    let start_frame = session.frame;
    let mut ran = 0u64;
    let mut matched = false;
    let mut halt = None;
    let mut last_hash = initial_hash.clone();
    let mut stable_run = 0u64;

    while ran < max_frames {
        let chunk = check_every.min(max_frames - ran);
        let outcome = session.run(chunk, None)?;
        ran += outcome.frames;
        if outcome.halt.is_some() {
            halt = outcome.halt;
            break;
        }
        let pic = session.current_picture()?;
        let hash = hex(&Sha256::digest(&pic.rgb));
        match mode.as_str() {
            "change" => {
                if initial_hash.as_deref() != Some(hash.as_str()) {
                    last_hash = Some(hash);
                    matched = true;
                    break;
                }
            }
            "non_solid" => {
                if !visual::is_solid(&pic) {
                    last_hash = Some(hash);
                    matched = true;
                    break;
                }
            }
            "stable" => {
                if last_hash.as_deref() == Some(hash.as_str()) {
                    stable_run += 1;
                } else {
                    stable_run = 1;
                }
                last_hash = Some(hash);
                if stable_run >= stable_need {
                    matched = true;
                    break;
                }
            }
            _ => unreachable!(),
        }
    }

    Ok(json!({
        "mode": mode,
        "matched": matched,
        "frames": ran,
        "start_frame": start_frame,
        "frame": session.frame,
        "sha256": last_hash,
        "breakpoint_hit": halt,
        "status": session.status(),
    })
    .into())
}
