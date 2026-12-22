// SPDX-License-Identifier: MPL-2.0
//! Native PC-FX runtime. The session holds no durable writer: backup memory
//! persistence plugs into the runtime session.

use std::{io, num::NonZeroU64};

use top_host_api::{CoreSession, DebugError, FrameRef, PortSet, Time};
use top_session::{FrameDigests, IntegrityClaim, PcfxBoot, PcfxSession};

use crate::{
    AudioFamily, Clock, FieldCadence, FixedVsyncField, FrameReceiver, Runtime, RuntimeOptions,
    RuntimeSession,
    performance::{Callbacks, Stage},
    session::RuntimeRewind,
};

/// Resolved PC-FX launch parameters.
pub struct PcfxLaunch {
    pub boot: PcfxBoot,
    pub instance: NonZeroU64,
}

impl Runtime {
    /// Start a paused PC-FX runtime.
    ///
    /// # Errors
    /// Returns audio, thread-start or machine boot errors.
    pub fn spawn_pcfx(
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        launch: PcfxLaunch,
    ) -> io::Result<(Self, FrameReceiver)> {
        Self::spawn_with(clock, None, options, move |_| {
            PcfxRuntimeSession::open(launch)
        })
    }
}

/// A PC-FX session on the core thread.
pub struct PcfxRuntimeSession {
    session: PcfxSession,
}

impl From<PcfxSession> for PcfxRuntimeSession {
    fn from(session: PcfxSession) -> Self {
        Self { session }
    }
}

impl PcfxRuntimeSession {
    /// Boot a resolved console.
    ///
    /// # Errors
    /// Refuses firmware or a disc the session cannot boot.
    pub fn open(launch: PcfxLaunch) -> io::Result<Self> {
        PcfxSession::boot(launch.boot, launch.instance)
            .map(Self::from)
            .map_err(|error| io::Error::other(error.to_string()))
    }

    /// Access native input submission, movie playback, and checkpoint controls.
    pub fn session(&mut self) -> &mut PcfxSession {
        &mut self.session
    }
}

impl RuntimeSession for PcfxRuntimeSession {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        PcfxSession::ticks_per_second()
    }

    fn audio_family(&self) -> AudioFamily {
        AudioFamily::PCFX
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.session.behaviour_epoch())
    }

    fn slot_ready(&self) -> bool {
        self.session.slot_ready()
    }

    fn fixed_vsync_field(&self) -> Option<FixedVsyncField> {
        Some(FixedVsyncField {
            ticks: self.session.fixed_field_ticks(),
            tolerance: PcfxSession::cadence_tolerance(),
        })
    }

    fn take_field_cadence(&mut self) -> Option<FieldCadence> {
        let (ticks, aligned) = self.session.take_field_cadence()?;
        Some(FieldCadence { ticks, aligned })
    }

    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        self.session.restored_picture()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(&mut self.session)
    }

    fn port_one_device(&self) -> Option<u32> {
        PortSet::device(&self.session, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        PortSet::device(&self.session, 1)
    }

    fn frame_digests(&mut self) -> Option<FrameDigests> {
        self.session.digests()
    }

    fn performance_root(&self) -> Stage {
        Stage::Scheduler
    }

    fn set_profiling(&mut self, hooks: Option<Callbacks>) {
        self.session.set_profiling(hooks);
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            self.session.enter_integrity_claim(IntegrityClaim::Hardcore)
        } else {
            self.session.leave_integrity_claim();
            Ok(())
        }
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.session.integrity_mode(), false)
    }
}

impl AudioFamily {
    /// The canonical PC-FX stream uses the reference unity-gain runtime path.
    pub const PCFX: Self = Self::MegaDrive;
}
