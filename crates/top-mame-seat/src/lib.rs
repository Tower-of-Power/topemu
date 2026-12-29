// SPDX-License-Identifier: MPL-2.0
//! A non-canonical MAME 0.289 reference for an unlinked native bench.
//!
//! The reference owns one trusted executable, never a library handle.
//! See ADR-0079 and `docs/research/mame-in-workbench.md` for the pinned
//! API evidence and the qualification still required before live use.

mod process;
mod session;
mod state;
mod wire;

use std::{collections::BTreeMap, hash::RandomState, io, path::PathBuf, time::Duration};

use top_host_api::{IntegrityClaim, PortDevice};
use top_workbench::SeatIdentity;

use process::Peer;
pub use process::{validate_media, validate_slots};
pub use wire::{
    FrameTransform, GuestTime, Orientation, Rotation, SpeakerBlock, Stamp, transform_xrgb8888,
};
use wire::{Hello, Position, Reader};

/// Exact plugin bytes installed in each private working directory. A live
/// host can verify its pinned profile before starting the process.
pub const BOOTSTRAP: &[u8] = include_bytes!("boot.lua");

/// A zero-based pad bit and the exact digital field it controls. The token
/// includes the MAME player where relevant (for example `P1_BUTTON1`).
#[derive(Clone, Debug)]
pub struct Binding {
    pub port: u8,
    pub button: u8,
    pub tag: String,
    pub mask: u32,
    pub token: String,
}

#[derive(Clone, Debug)]
pub struct Speaker {
    /// Absolute MAME device tag, including the leading colon.
    pub tag: String,
    /// Zero-based index within this speaker.
    pub channel: u8,
}

/// Input from the host's media resolver. The caller must select a trusted
/// binary and supply the digests of the resolved set and launch profile.
#[derive(Clone, Debug)]
pub struct Launch {
    pub executable: PathBuf,
    pub rom_path: PathBuf,
    pub system: String,
    pub media_digest: [u8; 32],
    pub options_digest: [u8; 32],
    /// Build and bridge protocol identity for bench placement only.
    pub law_digest: [u8; 16],
    pub bindings: Vec<Binding>,
    /// Left then right. Select the same channel twice for mono.
    pub speakers: [Speaker; 2],
    pub timeout: Duration,
    /// Optional validated MAME media slots (e.g. `cart`, `flop1`, `cass`,
    /// `quik`) mapped to local file paths or softlist item names.
    pub media: BTreeMap<String, String>,
    /// Device selections by slot name. An empty map keeps driver defaults.
    pub slots: BTreeMap<String, String>,
    /// Optional host-side frame orientation transform (raw by default).
    pub transform: FrameTransform,
}

impl Launch {
    /// The exact ordered digital and speaker mapping sent to MS01.
    ///
    /// # Errors
    /// Refuses an invalid driver, deadline or mapping as at launch.
    pub fn mapping_bytes(&self) -> Result<Vec<u8>, Fault> {
        wire::configuration(self).map(|(bytes, _)| bytes)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fault {
    ClaimRefused,
    Configuration,
    Io(io::ErrorKind),
    Disconnected,
    Timeout,
    Protocol,
    BadCut,
    Unavailable,
    NoCassette,
    AmbiguousCassette,
    EmptyCassette,
}

/// Immediate cassette commands at the parked cut. Rewind stops first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum TapeAction {
    Status = 0,
    Play = 1,
    Stop = 2,
    Rewind = 3,
}

/// Mounted cassette at the current guest time. Both times are in seconds.
#[derive(Debug, PartialEq)]
pub struct Cassette {
    pub tag: String,
    pub position: f64,
    pub length: f64,
    pub playing: bool,
    pub stopped: bool,
    pub motor_state: bool,
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe => Self::Disconnected,
            kind => Self::Io(kind),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Inputs {
    pads: [u16; 2],
    soft_reset: bool,
}

impl Inputs {
    fn encode(self) -> [u8; 5] {
        let [a, b] = self.pads[0].to_le_bytes();
        let [c, d] = self.pads[1].to_le_bytes();
        [u8::from(self.soft_reset), a, b, c, d]
    }
}

pub struct MameSession {
    peer: Peer,
    hello: Hello,
    grid: wire::Grid,
    applied: Orientation,
    identity: SeatIdentity,
    position: Position,
    devices: [PortDevice; 1],
    masks: [u16; 2],
    inputs: Inputs,
    pixels: Vec<u8>,
    blocks: Vec<SpeakerBlock>,
    delivered: u64,
    fault: Option<Fault>,
    reset_epoch: u64,
    state_check: RandomState,
}

impl MameSession {
    /// Start parked at the first running callback, before any field credits.
    ///
    /// # Errors
    /// Refuses every integrity claim before launch. Also fails on invalid
    /// mappings, unsupported builds, interactive startup or transport errors.
    pub fn launch(launch: &Launch, claim: Option<IntegrityClaim>) -> Result<Self, Fault> {
        if claim.is_some() {
            return Err(Fault::ClaimRefused);
        }
        let (config, masks) = wire::configuration(launch)?;
        let mut peer = Peer::spawn(launch)?;
        let reply = peer
            .exchange(wire::OPEN, 0, &config, 2048)
            .inspect_err(|_| peer.retire())?;
        let hello = wire::hello(&reply, &launch.system)?;
        let applied = launch.transform.resolve(hello.orientation);
        let identity = SeatIdentity {
            system: format!("mame:{}", launch.system),
            media: launch.media_digest,
            options: launch.options_digest,
            law: launch.law_digest,
        };
        Ok(Self {
            peer,
            position: Position::initial(hello.origin),
            grid: hello.grid,
            hello,
            applied,
            identity,
            devices: [PortDevice {
                id: 1,
                label: "Digital pad".into(),
            }],
            masks,
            inputs: Inputs::default(),
            pixels: Vec::new(),
            blocks: Vec::new(),
            delivered: 0,
            fault: None,
            reset_epoch: 0,
            state_check: RandomState::new(),
        })
    }

    /// # Errors
    /// A foreign reference cannot enter a clean epoch, even after reset.
    pub const fn claim(&self, _: IntegrityClaim) -> Result<(), Fault> {
        Err(Fault::ClaimRefused)
    }

    #[must_use]
    pub const fn fault(&self) -> Option<Fault> {
        self.fault
    }

    /// Validated digital fields accepted on each of the two host pads.
    #[must_use]
    pub const fn pad_masks(&self) -> [u16; 2] {
        self.masks
    }

    #[must_use]
    pub const fn origin(&self) -> Stamp {
        self.hello.origin
    }

    #[must_use]
    pub const fn stamp(&self) -> Stamp {
        self.position.stamp
    }

    /// Completed field credits at the current cut, independent of screen counters.
    #[must_use]
    pub const fn field_index(&self) -> u64 {
        self.position.edge
    }

    /// Nominal duration of a field in the current display mode.
    #[must_use]
    pub const fn period_attoseconds(&self) -> u64 {
        self.grid.period
    }

    /// Actual guest time since preroll, including partial reconfiguration fields.
    #[must_use]
    pub fn elapsed_attoseconds(&self) -> u128 {
        self.stamp().time.ticks() - self.origin().time.ticks()
    }

    #[must_use]
    pub fn screen(&self) -> &str {
        &self.hello.screen
    }

    /// Screen orientation reported by MAME (`screen:orientation()`).
    #[must_use]
    pub const fn orientation(&self) -> Orientation {
        self.hello.orientation
    }

    /// Orientation transform applied to outgoing `XRGB8888` rasters.
    #[must_use]
    pub const fn applied_orientation(&self) -> Orientation {
        self.applied
    }

    /// Unclipped observations from the last successful field, even when
    /// playback was disabled.
    #[must_use]
    pub fn speaker_blocks(&self) -> &[SpeakerBlock] {
        &self.blocks
    }

    /// Recreate the guest. The caller must form a new bench at this origin.
    /// This is distinct from a cold launch with pristine storage.
    ///
    /// # Errors
    /// The old session is lost on failure or a change of identity.
    pub fn hard_reset(mut self) -> Result<Self, Fault> {
        let reply = self.exchange(wire::HARD, &[], 2048)?;
        let system = self
            .hello
            .info
            .systems
            .first()
            .ok_or(Fault::Configuration)?;
        let hello = wire::hello(&reply, system)?;
        if hello.info != self.hello.info
            || hello.screen != self.hello.screen
            || hello.grid != self.hello.grid
            || hello.orientation != self.hello.orientation
        {
            return Err(Fault::Configuration);
        }
        self.position = Position::initial(hello.origin);
        self.grid = hello.grid;
        self.hello = hello;
        self.inputs = Inputs::default();
        self.pixels.clear();
        self.blocks.clear();
        self.delivered = 0;
        self.reset_epoch = self.reset_epoch.checked_add(1).ok_or(Fault::Protocol)?;
        Ok(self)
    }

    /// Read a named device state entry without running a debugger command.
    ///
    /// # Errors
    /// Returns `Unavailable` for an unknown entry, or a transport fault.
    pub fn register(&mut self, device: &str, name: &str) -> Result<u64, Fault> {
        let mut body = Vec::new();
        wire::put_name(&mut body, device)?;
        wire::put_name(&mut body, name)?;
        let reply = self.exchange(wire::REGISTER, &body, 8)?;
        self.validate(Reader(&reply).number())
    }

    /// Read up to 4096 bytes of validated 8-bit RAM backing covering a range
    /// in the configured address map. This observes the backing storage,
    /// independently of any dynamic handlers installed over the range.
    ///
    /// # Errors
    /// Refuses unknown, non-RAM or ambiguous ranges and invalid lengths.
    pub fn ram(
        &mut self,
        device: &str,
        space: &str,
        address: u32,
        length: u16,
    ) -> Result<Vec<u8>, Fault> {
        if !(1..=4096).contains(&length) || address.checked_add(u32::from(length) - 1).is_none() {
            return Err(Fault::Configuration);
        }
        let mut body = Vec::new();
        wire::put_name(&mut body, device)?;
        wire::put_name(&mut body, space)?;
        body.extend(address.to_le_bytes());
        body.extend(length.to_le_bytes());
        let reply = self.exchange(wire::RAM, &body, length.into())?;
        if reply.len() != usize::from(length) {
            return self.validate(Err(Fault::Protocol));
        }
        Ok(reply)
    }

    fn exchange(&mut self, op: u8, body: &[u8], limit: usize) -> Result<Vec<u8>, Fault> {
        if let Some(fault) = self.fault {
            return Err(fault);
        }
        let result = self.peer.exchange(op, self.position.edge, body, limit);
        if matches!(result, Err(Fault::Unavailable)) {
            return result;
        }
        self.validate(result)
    }

    fn validate<T>(&mut self, result: Result<T, Fault>) -> Result<T, Fault> {
        result.inspect_err(|&fault| {
            self.fault = Some(fault);
            self.peer.retire();
        })
    }
}
