// SPDX-License-Identifier: MPL-2.0
//! A trusted, out-of-process native port for an unlinked Workbench (ADR-0080).
//!
//! Keep one [`RunGuard`] with the host for the lifetime of the run, including
//! after removing the reference. Only a new eligible native run starts clean.
//! The wire contract is `docs/tools/native-port-bridge.md`.

mod process;
mod session;
mod state;
mod wire;

use std::{ffi::OsString, hash::RandomState, io, path::PathBuf, time::Duration};

use serde_json::{Value, json};
use top_host_api::{
    EnhancementClass, FrameRef, IntegrityClaim, IntegrityReport, PixelFormat, PortDevice,
};
use top_workbench::SeatIdentity;

use process::Peer;
use wire::{Hello, Observation};

/// Map a zero-based joypad bit to a TPB1 button on player 0 or 1.
#[derive(Clone, Debug)]
pub struct Binding {
    pub port: u8,
    pub bit: u8,
    pub name: String,
}

/// A trusted executable launched with the host's privileges. Resolve the
/// digests from the actual media, settings, bindings and executable.
#[derive(Clone, Debug)]
pub struct Launch {
    pub executable: PathBuf,
    /// None selects `--topemu-bridge`. An empty list passes no arguments.
    pub args: Option<Vec<OsString>>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub bindings: Vec<Binding>,
    pub media_digest: [u8; 32],
    pub options_digest: [u8; 32],
    pub law_digest: [u8; 16],
    /// Per request, from 1 ms through 600 s.
    pub timeout: Duration,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Fault {
    ClaimRefused,
    Configuration,
    Io(io::ErrorKind),
    Disconnected,
    Timeout,
    Protocol,
    BadCut,
    Unavailable,
    /// A valid negative response. The peer remains parked.
    Refused(String),
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe => Self::Disconnected,
            kind => Self::Io(kind),
        }
    }
}

/// A host-owned latch. A run can admit a reference only once. There is no
/// detach transition. The host must also exclude other external seat kinds.
#[derive(Default)]
pub struct RunGuard {
    reference: bool,
}

impl RunGuard {
    /// Also excludes achievements, recording and submission for this run.
    #[must_use]
    pub const fn has_reference_history(&self) -> bool {
        self.reference
    }

    /// Check at dispatch, including after the reference has gone away.
    ///
    /// # Errors
    /// A run that admitted a reference refuses every claim.
    pub const fn claim(&self, _: IntegrityClaim) -> Result<(), Fault> {
        if self.reference {
            Err(Fault::ClaimRefused)
        } else {
            Ok(())
        }
    }

    /// Include the reference in the ordinary gate on the surviving run.
    pub fn apply(&self, report: &mut IntegrityReport) {
        if self.reference {
            mark_reference(report);
        }
    }
}

fn mark_reference(report: &mut IntegrityReport) {
    report
        .options
        .push(("reference".into(), "tpb:non-canonical".into()));
    report.enhancements.push(EnhancementClass::MachineAltering);
}

#[derive(Default)]
struct Pad {
    mask: u16,
    names: Vec<(u16, String)>,
}

fn mappings(bindings: &[Binding], hello: &Hello) -> Result<[Pad; 2], Fault> {
    let mut pads = [Pad::default(), Pad::default()];
    for binding in bindings {
        let pad = pads
            .get_mut(usize::from(binding.port))
            .ok_or(Fault::Configuration)?;
        let bit = 1u16
            .checked_shl(binding.bit.into())
            .ok_or(Fault::Configuration)?;
        let name = hello
            .buttons
            .iter()
            .find(|s| s.eq_ignore_ascii_case(&binding.name))
            .ok_or(Fault::Configuration)?;
        if pad.mask & bit != 0 || pad.names.iter().any(|(_, other)| other == name) {
            return Err(Fault::Configuration);
        }
        pad.mask |= bit;
        pad.names.push((bit, name.clone()));
    }
    Ok(pads)
}

pub struct TpbSession {
    peer: Peer,
    hello: Hello,
    identity: SeatIdentity,
    devices: [PortDevice; 1],
    pads: [Pad; 2],
    held: [u16; 2],
    origin: u64,
    current: Observation,
    delivered: u64,
    state_check: RandomState,
}

impl TpbSession {
    /// Start a cold reference at frame zero. No media open can launch a port.
    ///
    /// # Errors
    /// Refuses any claim or a second attachment before spawn. Also fails on
    /// invalid settings, bindings, handshake or transport.
    pub fn launch(
        config: &Launch,
        claim: Option<IntegrityClaim>,
        run: &mut RunGuard,
    ) -> Result<Self, Fault> {
        if claim.is_some() {
            return Err(Fault::ClaimRefused);
        }
        if run.reference {
            return Err(Fault::Configuration);
        }
        let mut peer = Peer::spawn(config)?;
        let hello = peer.call(&json!({"cmd":"hello","protocol":1}), vec![], Hello::parse)?;
        let pads = mappings(&config.bindings, &hello)?;
        let identity = SeatIdentity {
            system: format!("tpb:{}", hello.info.name),
            media: config.media_digest,
            options: config.options_digest,
            law: config.law_digest,
        };
        run.reference = true;
        Ok(Self {
            peer,
            current: Observation::cold(hello.initial),
            hello,
            identity,
            devices: [PortDevice {
                id: 1,
                label: "Digital pad".into(),
            }],
            pads,
            held: [0; 2],
            origin: 0,
            delivered: 0,
            state_check: RandomState::new(),
        })
    }

    /// # Errors
    /// The reference itself always refuses every claim.
    pub const fn claim(&self, _: IntegrityClaim) -> Result<(), Fault> {
        Err(Fault::ClaimRefused)
    }

    /// The terminal fault, if the connection has been retired.
    #[must_use]
    pub fn fault(&self) -> Option<&Fault> {
        self.peer.fault.as_ref()
    }

    /// Last 8192 diagnostic bytes at most. Keep them out of recordings.
    #[must_use]
    pub fn stderr(&self) -> Vec<u8> {
        self.peer.stderr()
    }

    /// The port counter since reset. The seat clock also includes older fields.
    #[must_use]
    pub const fn frame_count(&self) -> u64 {
        self.current.frame
    }

    /// Last validated raster, including a restored checkpoint's picture.
    #[must_use]
    pub fn picture(&self) -> Option<FrameRef<'_>> {
        let size = self.current.size;
        (!self.current.pixels.is_empty()).then(|| FrameRef {
            pixels: &self.current.pixels,
            width: size.width,
            height: size.height,
            pitch: size.width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: size.aspect(),
            field: None,
        })
    }

    /// Read port-defined variables without advancing or altering the machine.
    ///
    /// # Errors
    /// Requires `inspect` and an absent, text or object query. Propagates
    /// port refusals and transport faults.
    pub fn inspect(&mut self, query: Option<&Value>) -> Result<Value, Fault> {
        if !self.hello.inspect {
            return Err(Fault::Unavailable);
        }
        let mut request = json!({"cmd":"inspect"});
        if let Some(query) = query {
            if !query.is_object() && !query.is_string() {
                return Err(Fault::Configuration);
            }
            request["query"] = query.clone();
        }
        self.peer.call(&request, vec![], |reply| {
            reply
                .header_only()?
                .get_mut("data")
                .map(Value::take)
                .ok_or(Fault::Protocol)
        })
    }
}
