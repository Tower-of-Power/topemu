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
mod breakpoints;
mod catalog;
mod coverage;
mod inspect;
mod io_tools;
mod protocol;
mod run;
mod script;
mod server;
mod tools;
mod trace;

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use top_host_api::{DebugError, HostEvent, Probe, StopReason, Time};

pub use protocol::serve;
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

    /// Fields advanced by the host while opening an explicit launch script.
    fn initial_fields(&self) -> u64 {
        0
    }

    /// Canonical video and audio digests of the last retained field.
    fn field_digests(&self) -> Option<(u64, u64)> {
        None
    }

    /// The current cut.
    fn cut(&self) -> Time;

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

pub trait Opener {
    /// Open a stopped game at its initial cut or after explicit scripted fields.
    ///
    /// # Errors
    /// The file did not start. The message says why.
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>>;
}
