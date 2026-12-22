// SPDX-License-Identifier: MPL-2.0
//! The server's state and the call path every tool goes through.

use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::mpsc,
};

use serde_json::{Map, Value, json};
use top_host_api::Probe;

use crate::{
    Machine, MachineInfo, Opener, Result, ToolError,
    args::{self, Args},
    breakpoints::Point,
    catalog::Cpu,
    coverage::Coverage,
    tools::{self, Tool},
};

/// A tool's JSON result, and a PNG to show beside it.
pub(crate) struct Output {
    pub value: Value,
    pub image: Option<Vec<u8>>,
}

impl From<Value> for Output {
    fn from(value: Value) -> Self {
        Self { value, image: None }
    }
}

pub(crate) struct Session {
    pub handle: String,
    pub machine: Box<dyn Machine>,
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
    pub pads: BTreeMap<u32, u16>,
    pub states: BTreeMap<String, (Vec<u8>, u64)>,
    pub coverage: Coverage,
    /// The open `trace.start` window: its handle, frame and clock edge.
    pub window: Option<(String, u64, u64)>,
}

impl Session {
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

    pub fn status(&self) -> Value {
        let cut = self.machine.cut();
        json!({
            "running": false,
            "frame": self.frame,
            "masterClock": cut.edge,
            "clock_domain": format!("{:?}", cut.domain),
            "stopped_at": self.stopped,
        })
    }
}

/// One MCP server with at most one open session.
pub struct Server {
    pub(crate) opener: Box<dyn Opener>,
    pub(crate) session: Option<Session>,
    sessions: u64,
    handles: u64,
    pub(crate) recording: Option<Vec<Value>>,
}

impl Server {
    #[must_use]
    pub fn new(opener: Box<dyn Opener>) -> Self {
        Self {
            opener,
            session: None,
            sessions: 0,
            handles: 0,
            recording: None,
        }
    }

    pub(crate) fn next_session(&mut self) -> String {
        self.sessions += 1;
        format!("session-{}", self.sessions)
    }

    /// Handles count up for the life of the server, so a stale one never
    /// names a newer object.
    pub(crate) fn next_handle(&mut self, prefix: &str) -> String {
        self.handles += 1;
        format!("{prefix}-{}", self.handles)
    }

    pub(crate) fn session(&mut self) -> Result<&mut Session> {
        self.session
            .as_mut()
            .ok_or_else(|| ToolError::new("No game is open. Call session.load_rom first."))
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

    /// Check the arguments, run the tool and record a call that worked.
    pub(crate) fn call(&mut self, tool: &Tool, given: &Map<String, Value>) -> Result<Output> {
        let args = Args::check(tool.name, tool.params, given)?;
        if let Some(handle) = args.text("session")
            && self.session.as_ref().map(|open| open.handle.as_str()) != Some(handle)
        {
            return Err(ToolError(format!(
                "The session `{handle}` is not open. Handles are never reused."
            )));
        }
        let output = (tool.run)(self, &args)?;
        // A refused call would stop the replay.
        if !tool.name.starts_with("script.")
            && let Some(steps) = &mut self.recording
        {
            // The handle belongs to this run, so a replay must not carry it.
            let mut arguments = given.clone();
            arguments.remove("session");
            steps.push(json!({"tool": tool.name, "arguments": arguments}));
        }
        Ok(output)
    }
}
