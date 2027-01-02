// SPDX-License-Identifier: MPL-2.0
//! Model Context Protocol server over the generic debugger contract.
//!
//! The crate owns the protocol, the tool registry, argument checks and the
//! tool logic. It names no runtime: a host implements [`Opener`] and
//! [`Machine`] (ADR-0005 §12, ADR-0013 §6). `topemu --mcp` is that host.
//!
//! Tool names and result shapes follow the published agent skills for the
//! ares, Exodus and Mesen MCP servers, taken from their documentation.
//! `docs/tools/mcp.md` lists the tools and every known difference.
//!
//! Emulated time moves only inside `run.*` calls, so every other tool sees a
//! stopped machine.

mod args;
mod audio;
mod breakpoints;
mod catalog;
mod cdl_mesen;
mod compare;
mod coverage;
mod evidence;
mod idc;
mod input;
mod inspect;
mod io_tools;
mod layout;
mod lspc;
mod mame;
mod md;
mod md_annotations;
mod md_cdc;
mod md_chains;
mod movie;
mod native;
mod neo_annotations;
mod neo_debug;
mod neo_ghidra;
mod neo_symbols;
mod neogeo;
mod ngcd;
mod protocol;
mod provenance;
mod recipe;
mod regions;
mod run;
mod script;
mod server;
mod symbols;
mod tools;
mod trace;
mod visual;
mod ym2610;

#[cfg(test)]
mod tests;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use top_host_api::{
    DebugError, DeviceControls, DeviceInput, DevicePath, ExecutionProfile, HostEvent, Probe,
    StopReason, TapeStatus, Time, Ym2610VgmCapture,
};

pub use protocol::serve;
pub use regions::{Region, RegionMemory};
pub use script::run_file;
pub use server::Server;

/// A refused or failed tool call. The text goes to the client unchanged.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ToolError(pub String);

impl ToolError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.0)
    }
}

impl std::error::Error for ToolError {}

impl From<std::io::Error> for ToolError {
    fn from(error: std::io::Error) -> Self {
        Self(error.to_string())
    }
}

impl From<DebugError> for ToolError {
    fn from(error: DebugError) -> Self {
        Self(match error {
            DebugError::InvalidCondition { offset } => {
                format!("The condition is not valid at character {offset}.")
            }
            DebugError::Unsupported => "This system's debugger does not support that.".into(),
            DebugError::UnknownRule => "The rule no longer exists.".into(),
            DebugError::Unavailable => {
                "That state is not available at this point. Memory may be unmapped or have side effects when read.".into()
            }
            DebugError::Refused => "The session refused the operation.".into(),
            DebugError::RefusedBecause(reason) => {
                format!("The session refused the operation: {reason}")
            }
            DebugError::IntegrityRequiresColdBoot => {
                "Integrity mode requires a cold boot first.".into()
            }
            DebugError::IntegrityOption(option) => {
                format!("Integrity mode refuses the option {option}.")
            }
            DebugError::InvalidTarget => {
                "The address, range or value is not valid for this target.".into()
            }
            DebugError::QueueFull => "The debugger has no room for another entry.".into(),
        })
    }
}

pub type Result<T> = std::result::Result<T, ToolError>;

/// What `session.load_rom` asks the host to open.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LoadRequest {
    pub path: PathBuf,
    /// The client's system name, such as `32x` or `gba`.
    pub system: Option<String>,
    /// A firmware image. The host searches its folder.
    pub bios: Option<PathBuf>,
    /// Where the session keeps its saves. Without it they are discarded.
    pub base_dir: Option<PathBuf>,
    /// Explicit Atari XEGS launch options interpreted by the host.
    pub a8: Option<serde_json::Value>,
    /// Per-game core options applied before staging/spawning.
    pub options: BTreeMap<String, String>,
}

/// What `movie.open` asks the host to open.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MovieRequest {
    pub path: PathBuf,
    /// The game files, in the order that `movie.inspect` lists them.
    pub media: Vec<PathBuf>,
    /// A firmware folder, or an image in it.
    pub bios: Option<PathBuf>,
    /// The base folder whose saves hold a game that was installed from its
    /// disc. It is only read.
    pub base_dir: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MovieMode {
    /// The input comes from the movie.
    #[default]
    Playing,
    /// At the end of the movie. The next field goes on live.
    Ended,
    /// The input goes to the machine and into a new movie.
    Recording,
    /// The movie is over or was stopped, and the session went on without it.
    Live,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MovieOutcome {
    /// Every anchor matched, the last one included.
    Reproduced,
    Diverged,
    /// Nothing contradicts the movie and not enough confirms it.
    Unchecked,
}

/// What an anchor compares of one machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MovieMark {
    pub edge: u64,
    pub state: u64,
    /// Video and audio digests of the last field, where the anchor has them.
    pub output: Option<(u64, u64)>,
}

/// The first anchor that the machine did not reproduce.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MovieDivergence {
    pub field: u64,
    /// Counted from 0, for a movie of several machines.
    pub machine: usize,
    pub expected: Option<MovieMark>,
    pub found: Option<MovieMark>,
}

/// Where the playback or the recording of a movie stands.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MoviePlayback {
    pub mode: MovieMode,
    /// Complete fields, counted as the movie counts them. For a live session,
    /// the field where it left the movie.
    pub field: u64,
    /// While recording, this is `field`.
    pub end: u64,
    /// The execution profile that the movie was recorded in, for a report. A
    /// replay does not need the same one.
    pub recorded_profile: Option<String>,
    /// The field of the last anchor that matched.
    pub last_match: Option<u64>,
    pub divergence: Option<MovieDivergence>,
    pub outcome: Option<MovieOutcome>,
    /// The machine refused an input of the movie, which ended the playback.
    pub refused: Option<String>,
}

/// Exact nominal video/audio rates and native geometry reported by a session.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AvSummary {
    pub width: u32,
    pub height: u32,
    pub fps_num: u64,
    pub fps_den: u64,
    pub sample_rate_num: u64,
    pub sample_rate_den: u64,
    pub aspect_num: u64,
    pub aspect_den: u64,
}

impl AvSummary {
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn fps_hz(&self) -> Option<f64> {
        (self.fps_num > 0 && self.fps_den > 0).then(|| self.fps_num as f64 / self.fps_den as f64)
    }

    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn sample_rate_hz(&self) -> Option<f64> {
        (self.sample_rate_num > 0 && self.sample_rate_den > 0)
            .then(|| self.sample_rate_num as f64 / self.sample_rate_den as f64)
    }
}

/// One batch of canonical stereo `i16` PCM emitted by a session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioChunk {
    pub sample_rate: f64,
    pub samples: Vec<[i16; 2]>,
}

/// One core option exposed by a system.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OptionSummary {
    pub key: String,
    pub label: String,
    pub default: String,
    pub current: Option<String>,
    pub values: Vec<String>,
    pub takes_effect_on_load: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MachineInfo {
    pub system: String,
    pub game: String,
}

/// The native picture, before any presentation effect.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Three bytes per pixel, rows from the top, no padding.
    pub rgb: Vec<u8>,
}

/// Work on the debugger contract, run where the session lives.
pub type ProbeOperation = Box<dyn FnOnce(&mut dyn Probe) + Send>;

/// One open, stopped game.
pub trait Machine {
    fn info(&self) -> MachineInfo;

    /// The execution profile that runs, which can differ from the settings.
    /// `None` for a machine that has no profiles.
    fn execution_profile(&self) -> Option<ExecutionProfile> {
        None
    }

    /// Named memory for machines without a processor probe.
    fn region_memory(&mut self) -> Option<&mut dyn RegionMemory> {
        None
    }

    /// Fields advanced by the host while opening an explicit launch script.
    fn initial_fields(&self) -> u64 {
        0
    }

    /// Canonical video and audio digests of the last retained field.
    fn field_digests(&self) -> Option<(u64, u64)> {
        None
    }

    /// Exact nominal video/audio rates and native geometry, when known.
    fn av_info(&self) -> Option<AvSummary> {
        None
    }

    /// The cassette deck at the current cut, for a game that loads from one.
    fn tape(&self) -> Option<TapeStatus> {
        None
    }

    /// The movie this session was opened from or recorded last, also after it
    /// went live.
    fn movie(&self) -> Option<MoviePlayback> {
        None
    }

    /// The last [`Self::run_field`] ran nothing, because the playback ended or
    /// found a difference. Clears the notice.
    fn take_movie_pause(&mut self) -> bool {
        false
    }

    /// Leave the movie at the current cut and go on live.
    ///
    /// # Errors
    /// The session plays no movie or refused.
    fn stop_movie(&mut self) -> Result<()> {
        Err(ToolError::new("This session plays no movie."))
    }

    /// Record a movie from the present cut, which is a field boundary, or from
    /// power-on, if the machine has not run.
    ///
    /// # Errors
    /// The machine cannot record, or not from there. The text names the reason.
    fn record_movie(&mut self, _from_power_on: bool) -> Result<()> {
        Err(ToolError::new("This session records no movies."))
    }

    /// End the recording and go on live. Returns the movie file.
    ///
    /// # Errors
    /// The session records no movie, or the movie is damaged.
    fn finish_recording(&mut self) -> Result<Vec<u8>> {
        Err(ToolError::new("This session records no movie."))
    }

    /// Drain canonical stereo PCM batches captured since the previous call.
    fn take_audio(&mut self) -> Vec<AudioChunk> {
        Vec::new()
    }

    /// Trigger a cabinet or console switch action (e.g. Neo Geo MVS `coin1`,
    /// `service`, `test`, or Atari console buttons).
    ///
    /// # Errors
    /// The system does not support console actions or does not recognize `action`.
    fn console_action(&mut self, _action: &str) -> Result<()> {
        Err(ToolError::new(
            "This system does not support console or cabinet actions over MCP.",
        ))
    }

    /// Options accepted by this system, when the host can enumerate them.
    fn available_options(&self) -> Vec<OptionSummary> {
        Vec::new()
    }

    /// The current cut.
    fn cut(&self) -> Time;

    /// The declared controls of the device at `path` and the levels that the
    /// machine holds. `None` without such a device.
    fn device(&self, _path: DevicePath) -> Option<(&'static DeviceControls, DeviceInput)> {
        None
    }

    /// The picture that an XG-1 light gun of the Atari 2600 or 7800 on `port`
    /// aims at: its first raster in the field and its height. `None` without
    /// that gun.
    fn xg1_window(&self, _port: u32) -> Option<[u16; 2]> {
        None
    }

    /// The difficulty switches of an Atari 7800, left then right, true in
    /// position A. `None` on other machines. `SWCHB` is not the source: it
    /// shows the output latch on the pins that the game drives.
    fn a7800_difficulty(&self) -> Option<[bool; 2]> {
        None
    }

    /// Run to the end of the current field, or to a stop before it.
    ///
    /// # Errors
    /// The host lost the session or refused to run.
    fn run_field(&mut self) -> Result<Option<StopReason>>;

    /// Admit one host event at the current cut.
    ///
    /// # Errors
    /// The session refused the event.
    fn input(&mut self, event: HostEvent) -> Result<()>;

    /// Run `operation` on the session's probe and wait for it.
    ///
    /// # Errors
    /// The session has no debugger, or the host lost it.
    fn probe(&mut self, operation: ProbeOperation) -> Result<()>;

    /// The last completed picture.
    ///
    /// # Errors
    /// No field has completed yet.
    fn picture(&mut self) -> Result<Picture>;

    /// # Errors
    /// The session refused, for example inside a field.
    fn save_state(&mut self) -> Result<Vec<u8>>;

    /// # Errors
    /// The state does not fit this session.
    fn load_state(&mut self, state: Vec<u8>) -> Result<()>;
}

/// What a host wrote for one `ym2610.vgm` export.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VgmExport {
    /// Size of the finished file.
    pub bytes: usize,
    /// Length on the 44.1 kHz VGM sample grid.
    pub samples: u32,
}

/// Encodes a YM2610 capture and writes it to a checked `.vgm` or `.vgz` path.
/// `.vgz` asks for gzip. A failed call must leave any previous file intact.
///
/// The encoder stays in the host, so this crate needs no music dependency.
pub type Ym2610VgmExporter = Box<dyn Fn(&Ym2610VgmCapture, &Path) -> Result<VgmExport>>;

/// A library discovered without executing any of its code.
pub struct LibretroCore {
    pub id: String,
    pub path: PathBuf,
    pub name: String,
    pub extensions: Vec<String>,
}

pub trait Opener {
    /// # Errors
    /// The host cannot enumerate local libretro libraries.
    fn libretro_cores(&self) -> Result<Vec<LibretroCore>> {
        Err(ToolError::new("Libretro hosting is unavailable."))
    }

    /// Open a trusted library selected explicitly through `session.open`.
    ///
    /// # Errors
    /// The host does not support libretro or could not start the game.
    fn open_libretro(
        &mut self,
        _core: &std::path::Path,
        _request: &LoadRequest,
    ) -> Result<Box<dyn Machine>> {
        Err(ToolError::new("Libretro hosting is unavailable."))
    }

    /// Describe a movie file without running it.
    ///
    /// # Errors
    /// The file is no readable movie, or the host plays none.
    fn inspect_movie(&self, _path: &Path) -> Result<serde_json::Value> {
        Err(ToolError::new("Movies are unavailable."))
    }

    /// Open a movie stopped at its start.
    ///
    /// # Errors
    /// The media, the firmware or the machine are not those of the movie. The
    /// message says which, with the digests expected and found.
    fn open_movie(&mut self, _request: &MovieRequest) -> Result<Box<dyn Machine>> {
        Err(ToolError::new("Movies are unavailable."))
    }

    /// Open a stopped game at its initial cut or after explicit scripted fields.
    ///
    /// # Errors
    /// The file did not start. The message says why.
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>>;
}
