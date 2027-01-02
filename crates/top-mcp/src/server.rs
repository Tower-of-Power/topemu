// SPDX-License-Identifier: MPL-2.0
//! The server's state and the call path every tool goes through.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ops::{Deref, DerefMut},
    path::PathBuf,
    sync::mpsc,
};

use serde_json::{Map, Value, json};
use top_host_api::{DomainId, Probe};

use crate::{
    Machine, MachineInfo, Opener, Picture, Result, ToolError, Ym2610VgmExporter,
    args::{self, Args},
    audio::AudioBuffer,
    breakpoints::Point,
    catalog::Cpu,
    coverage::Coverage,
    input::Layout,
    mame::Mame,
    native::NativeBridge,
    tools::{self, Changes, Tool},
};

/// Preserve unused duration across saves and best-frame searches. A MAME
/// screen can change rate, so its remainder uses a fixed unit of time.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) enum FrameRemainder {
    #[default]
    Zero,
    Native(u128),
    MameAttoseconds(u128),
    Host(f64),
}

/// Saved in-memory checkpoint including deterministic stepping and pad state.
#[derive(Clone, Debug)]
pub(crate) struct SavedSlot {
    pub data: Vec<u8>,
    pub frame: u64,
    pub time_remainder_frames: FrameRemainder,
    pub pads: BTreeMap<u32, u64>,
    pub axes: BTreeMap<u32, crate::input::Places>,
    pub wheels: BTreeMap<u32, top_session::HeldWheel>,
    pub picture: Option<Picture>,
}

/// A tool's JSON result, and a PNG to show beside it.
pub(crate) struct Output {
    pub value: Value,
    pub image: Option<Vec<u8>>,
    pub meta: Option<Value>,
}

impl From<Value> for Output {
    fn from(value: Value) -> Self {
        Self {
            value,
            image: None,
            meta: None,
        }
    }
}

/// Keep protocol-specific operations local to MCP. All backends share Machine
/// for the ordinary frame, audio and state tools.
pub(crate) enum Backend {
    Host(Box<dyn Machine>),
    Native(Box<NativeBridge>),
    Mame(Box<Mame>),
}

impl Deref for Backend {
    type Target = dyn Machine;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Host(m) => m.as_ref(),
            Self::Native(m) => m.as_ref(),
            Self::Mame(m) => m.as_ref(),
        }
    }
}

impl DerefMut for Backend {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::Host(m) => m.as_mut(),
            Self::Native(m) => m.as_mut(),
            Self::Mame(m) => m.as_mut(),
        }
    }
}

pub(crate) struct Session {
    pub handle: String,
    /// Optional human-friendly alias (e.g. `"neogeo"`, `"32x"`).
    pub name: Option<String>,
    pub machine: Backend,
    pub info: MachineInfo,
    pub path: PathBuf,
    /// Empty when the system has no debugger.
    pub cpus: Vec<Cpu>,
    /// Completed fields since power-on.
    pub frame: u64,
    pub points: Vec<Point>,
    pub events: VecDeque<Value>,
    pub events_lost: u64,
    /// The stop the machine rests at, until it runs again.
    pub stopped: Option<Value>,
    /// Register values at the last `cpu.registers`, by processor.
    pub seen: BTreeMap<String, BTreeMap<&'static str, u64>>,
    pub pads: BTreeMap<u32, u64>,
    /// The axes that `input.set` holds at a place, by port.
    pub axes: BTreeMap<u32, crate::input::Places>,
    /// Ports of a libretro session that `axes` made a light gun.
    pub guns: BTreeSet<u32>,
    /// Ports with a control on its way to the position that `pads` asks for.
    pub turning: BTreeSet<u32>,
    /// The rhythm of the driving controllers of an Atari 2600, by port.
    pub wheels: BTreeMap<u32, top_session::HeldWheel>,
    pub states: BTreeMap<String, SavedSlot>,
    pub coverage: Coverage,
    pub symbols: std::sync::Arc<crate::symbols::Table>,
    pub md_labels: top_probe::mlb::md::Labels,
    pub evidence: crate::evidence::Cache,
    // Standalone GEN planes have no image pins. Keep graph cursors independent.
    pub gen_evidence: crate::evidence::Cache,
    /// The open `trace.start` window: its handle, frame and clock edge.
    pub window: Option<(String, u64, u64)>,
    /// Rolling canonical stereo PCM buffer captured during `run.*` calls.
    pub audio: AudioBuffer,
    /// Fractional frame remainder carried across `compare.step` `duration_ms` calls.
    pub time_remainder_frames: FrameRemainder,
    /// Fallback picture captured at `state.save`, valid immediately after
    /// `state.load` until the next field runs or reset occurs.
    pub restored_picture: Option<Picture>,
}

impl Session {
    /// A timeline or configuration change invalidates both kinds of
    /// mapping-dependent data. Starting a new CDL alone preserves symbols.
    pub fn clear_mapping_history(&mut self) {
        self.evidence.clear();
        self.gen_evidence.clear();
        self.symbols = std::sync::Arc::default();
        self.md_labels = top_probe::mlb::md::Labels::default();
    }

    /// Last completed picture, falling back to a checkpoint's captured picture
    /// right after `state.load` when the core has not published a fresh frame yet.
    pub fn current_picture(&mut self) -> Result<Picture> {
        match self.machine.picture() {
            Ok(pic) => Ok(pic),
            Err(err) => self.restored_picture.clone().ok_or(err),
        }
    }
    /// Run `operation` on the probe and return its result.
    pub fn probe<T: Send + 'static>(
        &mut self,
        operation: impl FnOnce(&mut dyn Probe) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (send, receive) = mpsc::channel();
        self.machine.probe(Box::new(move |probe| {
            let _ = send.send(operation(probe));
        }))?;
        receive
            .recv()
            .map_err(|_| ToolError::new("The session dropped the debugger operation."))?
    }

    pub fn memory_prefix(&self) -> String {
        format!("mem-{}-", self.handle)
    }

    pub fn fps_hz(&self) -> Option<f64> {
        self.machine.av_info().and_then(|av| av.fps_hz())
    }

    #[allow(clippy::cast_precision_loss)]
    pub fn virtual_time_ms(&self) -> Option<f64> {
        let ms = if let Backend::Mame(reference) = &self.machine {
            reference.elapsed_attoseconds() as f64 / crate::mame::ATTOS_PER_MS as f64
        } else {
            (self.frame as f64) * 1000.0 / self.fps_hz()?
        };
        Some((ms * 100.0).round() / 100.0)
    }

    pub fn drain_audio(&mut self) {
        for chunk in self.machine.take_audio() {
            self.audio.push_chunk(&chunk);
        }
    }

    pub fn av_json(&self) -> Option<Value> {
        let av = self.machine.av_info()?;
        Some(json!({
            "width": av.width,
            "height": av.height,
            "fps": av.fps_hz().map(|f| (f * 10_000.0).round() / 10_000.0),
            "fps_ratio": [av.fps_num, av.fps_den],
            "sample_rate": av.sample_rate_hz().map(|r| (r * 100.0).round() / 100.0),
            "aspect_ratio": [av.aspect_num, av.aspect_den],
        }))
    }

    pub fn status(&self) -> Value {
        let cut = self.machine.cut();
        let domain = match self.machine {
            Backend::Native(_) => "native_frame".into(),
            Backend::Mame(_) => "mame_frame".into(),
            Backend::Host(_) if self.info.system == "libretro" => "libretro_frame".into(),
            // These machines share the legacy Md wire tag. Name the board
            // whose ticks masterClock counts, leaving state and event tags intact.
            Backend::Host(_) if cut.domain == DomainId::Md => {
                match Layout::for_system(&self.info.system) {
                    Layout::Atari2600 => "Atari2600",
                    Layout::Atari5200 => "Atari5200",
                    Layout::Xegs => "Atari8Bit",
                    Layout::Coleco => "Coleco",
                    Layout::Intv => "Intv",
                    _ => "Md",
                }
                .into()
            }
            Backend::Host(_) => format!("{:?}", cut.domain),
        };
        let mut value = json!({
            "running": false,
            "frame": self.frame,
            "masterClock": cut.edge,
            "clock_domain": domain,
            "stopped_at": self.stopped,
        });
        if let Backend::Mame(reference) = &self.machine {
            reference.status(&mut value);
        }
        if let Some(tape) = self.machine.tape() {
            value["tape"] = crate::io_tools::deck_json(&tape);
        }
        if let Some(movie) = self.machine.movie() {
            value["movie"] = crate::movie::playback_json(&movie);
        }
        if let Some(ms) = self.virtual_time_ms() {
            value["virtual_time_ms"] = ms.into();
        }
        if let Some(fps) = self.fps_hz() {
            value["fps"] = ((fps * 10_000.0).round() / 10_000.0).into();
        }
        value
    }
}

/// One MCP server that can hold one or more open sessions side by side.
pub struct Server {
    pub(crate) opener: Box<dyn Opener>,
    pub(crate) native_ports: bool,
    pub(crate) ym2610_vgm_exporter: Option<Ym2610VgmExporter>,
    pub(crate) sessions: BTreeMap<String, Session>,
    /// Default session handle when a call omits `session`.
    pub(crate) active: Option<String>,
    /// Temporary override set by `Server::call` when a call passes `session`.
    target: Option<String>,
    sessions_created: u64,
    handles: u64,
    pub(crate) recording: Option<Vec<Value>>,
}

impl Server {
    #[must_use]
    pub fn new(opener: Box<dyn Opener>) -> Self {
        Self {
            opener,
            native_ports: false,
            ym2610_vgm_exporter: None,
            sessions: BTreeMap::new(),
            active: None,
            target: None,
            sessions_created: 0,
            handles: 0,
            recording: None,
        }
    }

    /// Allow trusted clients and scripts to launch local executables with
    /// the permissions and environment of this process.
    #[must_use]
    pub fn with_native_ports(mut self) -> Self {
        self.native_ports = true;
        self
    }

    /// Let `ym2610.vgm` export captures to local files through the host.
    #[must_use]
    pub fn with_ym2610_vgm_exporter(mut self, exporter: Ym2610VgmExporter) -> Self {
        self.ym2610_vgm_exporter = Some(exporter);
        self
    }

    pub(crate) fn next_session(&mut self) -> String {
        self.sessions_created += 1;
        format!("session-{}", self.sessions_created)
    }

    /// Handles count up for the life of the server, so a stale one never
    /// names a newer object.
    pub(crate) fn next_handle(&mut self, prefix: &str) -> String {
        self.handles += 1;
        format!("{prefix}-{}", self.handles)
    }

    /// Resolve a session handle or alias to its canonical handle.
    pub(crate) fn resolve_session(&self, spec: &str) -> Result<String> {
        if self.sessions.contains_key(spec) {
            return Ok(spec.to_owned());
        }
        if let Some((handle, _)) = self
            .sessions
            .iter()
            .find(|(_, s)| s.name.as_deref() == Some(spec))
        {
            return Ok(handle.clone());
        }
        Err(ToolError(format!(
            "The session `{spec}` is not open. Handles are never reused."
        )))
    }

    pub(crate) fn session_mut(&mut self, handle: &str) -> Result<&mut Session> {
        self.sessions.get_mut(handle).ok_or_else(|| {
            ToolError(format!(
                "The session `{handle}` is not open. Handles are never reused."
            ))
        })
    }

    pub(crate) fn target_handle(&self) -> Result<String> {
        self.target
            .clone()
            .or_else(|| self.active.clone())
            .ok_or_else(|| ToolError::new("No game is open. Call session.load_rom first."))
    }

    pub(crate) fn session(&mut self) -> Result<&mut Session> {
        let handle = self.target_handle()?;
        self.session_mut(&handle)
    }

    pub(crate) fn find(name: &str) -> Result<&'static Tool> {
        tools::TOOLS
            .iter()
            .find(|tool| tool.name == name)
            .ok_or_else(|| {
                let hint = args::nearest(name, tools::TOOLS.iter().map(|tool| tool.name))
                    .map_or_else(String::new, |near| format!(" Did you mean `{near}`?"));
                ToolError(format!("Unknown tool `{name}`.{hint}"))
            })
    }

    // A comparison is diagnostic even if the active session is unrelated.
    fn references_mame(&self, tool: &str, args: &Args) -> bool {
        let reference = |handle: &str| {
            self.sessions
                .get(handle)
                .is_some_and(|s| matches!(s.machine, Backend::Mame(_)))
        };
        if tool.starts_with("compare.") || tool == "trace.diff" {
            return ["a", "b"].iter().any(|key| {
                args.text(key)
                    .and_then(|spec| self.resolve_session(spec).ok())
                    .is_some_and(|h| reference(&h))
            });
        }
        if tool.starts_with("session.") || tool.starts_with("script.") {
            return false;
        }
        self.target
            .as_deref()
            .or(self.active.as_deref())
            .is_some_and(reference)
    }

    /// The session takes its input from a movie, so its machine must not be
    /// changed (ADR-0042 §2.12).
    fn plays_movie(&self, handle: Result<String>) -> bool {
        handle
            .ok()
            .and_then(|handle| self.sessions.get(&handle))
            .and_then(|session| session.machine.movie())
            .is_some_and(|movie| movie.mode == crate::MovieMode::Playing)
    }

    /// Refuse a call that would change the machine of a playing movie. This is
    /// before the tool runs, so a refused call has run no field.
    fn guard_movie(&self, tool: &Tool, args: &Args) -> Result<()> {
        let blamed = match tool.changes {
            Changes::Nothing => None,
            Changes::Session => self
                .plays_movie(self.target_handle())
                .then(|| tool.name.to_owned()),
            Changes::With(flag) => (args.flag(flag, false)
                && self.plays_movie(self.target_handle()))
            .then(|| format!("{} with `{flag}`", tool.name)),
            Changes::Named(pairs) => pairs
                .iter()
                .find(|(change, session)| {
                    args.has(change)
                        && args
                            .text(session)
                            .is_some_and(|spec| self.plays_movie(self.resolve_session(spec)))
                })
                .map(|(change, _)| format!("{} with `{change}`", tool.name)),
        };
        blamed.map_or(Ok(()), |call| {
            Err(ToolError(format!(
                "{call} would change the machine while the movie plays. Call movie.stop first to go on live from here."
            )))
        })
    }

    /// Check the arguments, run the tool and record a call that worked.
    pub(crate) fn call(&mut self, tool: &Tool, given: &Map<String, Value>) -> Result<Output> {
        let args = Args::check(tool.name, tool.params, given)?;
        let previous_target = self.target.take();
        if let Some(spec) = args.text("session") {
            match self.resolve_session(spec) {
                Ok(handle) => self.target = Some(handle),
                Err(error) => {
                    self.target = previous_target;
                    return Err(error);
                }
            }
        }
        let reference = self.references_mame(tool.name, &args);
        let result = self
            .guard_movie(tool, &args)
            .and_then(|()| (tool.run)(self, &args));
        self.target = previous_target;
        let mut output = result?;
        if reference && let Some(object) = output.value.as_object_mut() {
            object.insert("canonical".into(), false.into());
        }
        // A refused call would stop the replay.
        if !tool.name.starts_with("script.")
            && let Some(steps) = &mut self.recording
        {
            // Keep a user-chosen alias in multi-session recordings, drop raw handles.
            let mut arguments = given.clone();
            if let Some(Value::String(spec)) = arguments.get("session")
                && spec.starts_with("session-")
            {
                arguments.remove("session");
            }
            steps.push(json!({"tool": tool.name, "arguments": arguments}));
        }
        Ok(output)
    }
}
