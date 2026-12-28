// SPDX-License-Identifier: MPL-2.0
//! ADR-0079 live placement. Install the native seats first and then one
//! reference, before power-on. Only the bench thread owns the child. No
//! handle can run it outside the ordinary field, routing and mixer paths.
//!
//! The resolver chooses a qualified profile, identifies every required file
//! and checks the relationship to the native media. Keep the resolved files
//! stable for the run. This adapter rechecks the pinned bytes at placement.
//! It cannot establish that the resolver listed every dependency of a driver.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read},
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};

use sha2::{Digest, Sha256};
use top_host_api::{CoreSession, HostEvent, HostEventKind, IntegrityClaim, Ratio, Time};
use top_mame_seat::MameSession;
pub use top_mame_seat::{
    Binding, Fault, FrameTransform, Launch, Orientation, Rotation, Speaker, Stamp,
};
use top_workbench::{Seat, SeatIdentity};

use super::{BenchCommand, BenchMessage, BenchRuntime, FieldSeat, NewSeat, SeatIndex, gone};
use crate::{
    FrameReceiver, Host, Runtime, RuntimeOptions, RuntimeSession,
    input::{Input, Layout, ScriptedInput},
};

/// Resolved files relative to the single ROM directory, with SHA-256 of
/// their contents. An empty firmware set explicitly means none is required.
pub type Files = BTreeMap<PathBuf, [u8; 32]>;

/// Diagnostic evidence only. No movie manifest or execution profile.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Evidence {
    pub identity: SeatIdentity,
    pub media: Files,
    pub firmware: Files,
    pub executable: [u8; 32],
    pub plugin: [u8; 32],
    pub mapping: [u8; 32],
    /// Slot selections are process arguments outside the MS01 mapping.
    pub slots: BTreeMap<String, String>,
    /// The private writable tree starts empty on every cold launch.
    pub storage: [u8; 32],
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason)
}

fn fault(error: Fault) -> io::Error {
    io::Error::other(format!("MAME reference: {error:?}"))
}

fn digest(path: &Path) -> io::Result<[u8; 32]> {
    if !path.is_file() {
        return Err(invalid("expected a regular file"));
    }
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 8192];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Ok(hash.finalize().into());
        }
        hash.update(&buffer[..n]);
    }
}

fn files(root: &Path, names: &[PathBuf]) -> io::Result<Files> {
    let mut files = Files::new();
    for name in names {
        let path = root.join(name).canonicalize()?;
        if name.is_absolute() || !path.starts_with(root) || files.contains_key(name) {
            return Err(invalid(
                "expected distinct relative files in the MAME ROM directory",
            ));
        }
        files.insert(name.clone(), digest(&path)?);
    }
    Ok(files)
}

impl Evidence {
    /// Measure a resolved launch for comparison with a known profile. Paths
    /// identify which files to read, never their contents.
    ///
    /// # Errors
    /// Refuses missing files, unresolved identities and invalid mappings.
    pub fn measure(launch: &Launch, media: &[PathBuf], firmware: &[PathBuf]) -> io::Result<Self> {
        if launch.timeout > std::time::Duration::from_secs(600)
            || media.is_empty()
            || launch.media_digest == [0; 32]
            || launch.options_digest == [0; 32]
            || launch.law_digest == [0; 16]
            || !launch.executable.is_absolute()
            || !launch.rom_path.is_absolute()
        {
            return Err(invalid(
                "MAME needs resolved media, settings, build and absolute paths",
            ));
        }
        let root = launch.rom_path.canonicalize()?;
        if !root.is_dir() {
            return Err(invalid("expected a MAME ROM directory"));
        }
        Ok(Self {
            identity: SeatIdentity {
                system: format!("mame:{}", launch.system),
                media: launch.media_digest,
                options: launch.options_digest,
                law: launch.law_digest,
            },
            media: files(&root, media)?,
            firmware: files(&root, firmware)?,
            executable: digest(&launch.executable)?,
            plugin: Sha256::digest(top_mame_seat::BOOTSTRAP).into(),
            mapping: Sha256::digest(launch.mapping_bytes().map_err(fault)?).into(),
            slots: launch.slots.clone(),
            storage: Sha256::digest([]).into(),
        })
    }

    fn verify(&self, launch: &Launch) -> io::Result<()> {
        let measured = Self::measure(
            launch,
            &self.media.keys().cloned().collect::<Vec<_>>(),
            &self.firmware.keys().cloned().collect::<Vec<_>>(),
        )?;
        if measured != *self {
            return Err(invalid("MAME launch differs from the verified profile"));
        }
        Ok(())
    }
}

/// Initial local cut of each seat, in placement order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Origin {
    pub identity: SeatIdentity,
    pub cut: Time,
    pub rate: Ratio,
}

/// Retained separately from the native bench log, including after removal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Diagnostics {
    pub seat: SeatIndex,
    pub native: Vec<Origin>,
    pub evidence: Evidence,
    pub preroll: Stamp,
    pub screen: String,
    pub build: String,
    pub pad_masks: [u16; 2],
    pub rate: Ratio,
}

impl Diagnostics {
    /// # Errors
    /// Every claim requires a clean restart without a reference.
    pub const fn claim(&self, _: IntegrityClaim) -> Result<(), Fault> {
        Err(Fault::ClaimRefused)
    }

    /// The hosted input layout samples both pads even for a driver with
    /// just one port. Route only mapped levels. Direct events still go
    /// through the seat's full atomic validation.
    pub(super) fn route(&self, seat: SeatIndex, event: &mut HostEvent) -> bool {
        if seat != self.seat {
            return true;
        }
        let HostEventKind::Pad { port, buttons } = &mut event.kind else {
            return false;
        };
        let Some(&mask) = self.pad_masks.get(*port as usize) else {
            return false;
        };
        *buttons &= mask;
        mask != 0
    }
}

pub(super) fn permits(command: &BenchCommand) -> bool {
    !matches!(
        command,
        BenchCommand::Save
            | BenchCommand::Load(_)
            | BenchCommand::TakeLog
            | BenchCommand::RewindHold(true)
            | BenchCommand::StepBack
            | BenchCommand::SetRewind { seconds: 1.., .. }
            | BenchCommand::SetEarlyStarts(true)
    )
}

/// The native peers remain ineligible even after the child has gone.
pub(super) fn mark_observation(inspected: &mut crate::Inspected) {
    use top_host_api::{EnhancementClass::MachineAltering, entry_list_with};

    inspected.execution = None;
    if !inspected.report.enhancements.contains(&MachineAltering) {
        inspected.report.enhancements.push(MachineAltering);
    }
    if !inspected.entries.iter().any(|e| e.class == MachineAltering) {
        let report = top_host_api::IntegrityReport {
            enhancements: vec![MachineAltering],
            ..Default::default()
        };
        inspected.entries = entry_list_with(&[], &report, std::mem::take(&mut inspected.entries));
    }
}

impl BenchRuntime {
    /// Add one trusted, unlinked observation seat to the paused native bench.
    /// Use the returned handle and mailbox like those of any native seat.
    /// The initial bindings use the untimed hosted pad layout. The ROM and
    /// executable are local inputs and the child has the host's permissions.
    ///
    /// # Errors
    /// Refuses any claim before launch, an incompatible bench, a changed
    /// profile, or a child that fails to park at its initial cut.
    pub fn place_mame(
        &self,
        launch: Launch,
        expected: Evidence,
        claim: Option<IntegrityClaim>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        if claim.is_some() {
            return Err(fault(Fault::ClaimRefused));
        }
        let layout = Layout::Libretro;
        let mut options = RuntimeOptions {
            input: Some(Input::for_layout(
                ScriptedInput::default(),
                layout.defaults(),
                layout,
            )),
            ..RuntimeOptions::default()
        };
        let (mut runtime, frames, endpoints) = Runtime::channels(&mut options);
        let starter = Box::new(move || {
            expected.verify(&launch)?;
            let session = MameSession::launch(&launch, claim).map_err(fault)?;
            Ok(NewSeat {
                seat: FieldSeat::reference(Reference { session, expected }),
                refused: Vec::new(),
                endpoints,
            })
        });
        let (reply, ready) = mpsc::channel();
        self.message(BenchMessage::Mame(starter, reply))?;
        let closed = ready.recv().map_err(|_| gone())??;
        let thread = self.thread.as_ref().ok_or_else(gone)?.thread().clone();
        runtime.core = Some(Host::Bench(thread, closed));
        Ok((runtime, frames))
    }
}

/// Kept private so the ordinary standalone runtime cannot host a reference.
pub(super) struct Reference {
    pub session: MameSession,
    expected: Evidence,
}

impl Reference {
    pub fn diagnostics(&self, native: Vec<Origin>) -> io::Result<Arc<Diagnostics>> {
        let index = u8::try_from(native.len()).map_err(|_| invalid("too many bench seats"))?;
        Ok(Arc::new(Diagnostics {
            seat: SeatIndex(index),
            native,
            evidence: self.expected.clone(),
            preroll: self.session.origin(),
            screen: self.session.screen().into(),
            build: self.session.info().build_id.clone(),
            pad_masks: self.session.pad_masks(),
            rate: self.session.rate(),
        }))
    }
}

impl RuntimeSession for Reference {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second_ratio(&self) -> Ratio {
        self.session.rate()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        let rate = self.session.rate();
        NonZeroU64::new(rate.numerator / rate.denominator.get()).unwrap_or(NonZeroU64::MIN)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.session, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.session, 1)
    }

    fn slot_ready(&self) -> bool {
        false
    }
}
