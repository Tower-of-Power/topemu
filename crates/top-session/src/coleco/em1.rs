// SPDX-License-Identifier: MPL-2.0
//! The module owns the active jacks, panel and variable-length fields.
//! A hand controller moves to a module jack. Its five joystick contacts
//! use the same action bits as the console, with no keypad strobe. The
//! module also accepts the 2600 jack devices and timestamped panel events.
//! Game Reset is a held switch in `AtariSwitches` (ADR-0020).
//!
//! See `crates/top-machine-coleco/src/em1.rs:1-47` for the switch and pins.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{
    System,
    a2600::A2600,
    coleco::{Config, Firmware, Machine, em1},
};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, CoreSession, DeviceControls, DeviceInput, DevicePath,
    EventError, ExecutionReport, FieldInfo, FrameOutputs, HostEvent, HostEventKind,
    IntegrityReport, LayerTap, Level, MediaControl, MemoryMap, OptionSet, PortDevice, PortSet,
    Probe, ResetKind, RunControl, RunOutcome, SessionCaps, StateContext, StateError, StateSink,
    StateSource, StateToken, controls::admit_device,
};

use super::devices::MODULE_HAND;
use crate::{A2600_JOYSTICK, A2600Session, A2600Settings};

/// A powered console with the expansion connector selected until power-off.
pub struct Em1Session {
    host: Box<Machine>,
    unit: A2600Session,
    info: CoreInfo,
}

impl Em1Session {
    /// Start a cartridge on the fitted board. The host cannot run separately.
    ///
    /// # Errors
    /// As for [`em1::ExpansionModule1::power_on`].
    pub fn boot(
        config: Config,
        firmware: Option<Firmware>,
        settings: A2600Settings,
        image: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, em1::Error> {
        let assembly =
            em1::ExpansionModule1::power_on(config, firmware, settings.config, image, instance)?;
        let (host, system) = assembly.into_parts();
        let unit = A2600Session::from_cartridge(settings, system, &[]);
        let info = CoreInfo {
            name: "TopEmu ColecoVision · Expansion Module #1".into(),
            systems: vec!["ColecoVision".into()],
            content_types: vec!["a26".into(), "bin".into()],
            ..unit.info().clone()
        };
        Ok(Self { host, unit, info })
    }

    /// The unscheduled console, available for inspection.
    #[must_use]
    pub fn host(&self) -> &Machine {
        &self.host
    }

    /// The running board at its exclusive cut.
    #[must_use]
    pub const fn system(&self) -> &System<A2600> {
        &self.unit.system
    }

    #[must_use]
    pub const fn unit(&self) -> &A2600Session {
        &self.unit
    }

    pub const fn take_last_field(&mut self) -> Option<FieldInfo> {
        self.unit.take_last_field()
    }

    /// # Errors
    /// Refuses a provisional cut.
    pub fn state_hash(&mut self) -> Result<u64, StateError> {
        self.unit.state_hash()
    }

    fn hand(&self, path: DevicePath) -> bool {
        path.sockets == [0; 3] && self.device(path.port) == Some(A2600_JOYSTICK)
    }
}

impl PortSet for Em1Session {
    fn devices(&self, port: u32) -> &[PortDevice] {
        self.unit.devices(port)
    }

    fn device(&self, port: u32) -> Option<u32> {
        self.unit.device(port)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        self.unit.set_device(port, device)
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        if self.hand(path) {
            Some(&MODULE_HAND)
        } else {
            self.unit.controls(path)
        }
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        if !self.hand(path) {
            return self.unit.device_state(path);
        }
        let port = usize::try_from(path.port).ok()?;
        let (directions, fire) = self.system().machine().joystick(port).unwrap_or_default();
        Some(DeviceInput {
            actions: (u32::from(directions) << 4) | u32::from(fire),
            ..DeviceInput::default()
        })
    }
}

impl CoreSession for Em1Session {
    fn info(&self) -> &CoreInfo {
        &self.info
    }

    fn caps(&self) -> &SessionCaps {
        self.unit.caps()
    }

    fn execution(&self) -> Option<ExecutionReport> {
        self.unit.execution()
    }

    fn av_info(&self) -> AvInfo {
        self.unit.av_info()
    }

    fn options(&mut self) -> &mut dyn OptionSet {
        self.unit.options()
    }

    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }

    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        None
    }

    fn memory(&self) -> &dyn MemoryMap {
        self.unit.memory()
    }

    fn levels(&self) -> Option<&[Level]> {
        self.unit.levels()
    }

    fn push_event(&mut self, mut event: HostEvent) -> Result<(), EventError> {
        match event.kind {
            HostEventKind::Device { path, input } if self.hand(path) => {
                admit_device(self, self.unit.cut(), event.at, path, &input)?;
                event.kind = HostEventKind::AtariJoypadExtra {
                    port: path.port,
                    directions: input.actions.to_le_bytes()[0] >> 4,
                    fire: input.actions & 1 != 0,
                    extra: [false; 2],
                };
            }
            HostEventKind::Pad { .. } => return Err(EventError::Unsupported),
            _ => {}
        }
        self.unit.push_event(event)
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        self.unit.run_frame(ctl, out)
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        self.unit.save_state(ctx, sink)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        self.unit.load_state(ctx, src)
    }

    fn release_state(&mut self, token: StateToken) {
        self.unit.release_state(token);
    }

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.unit.reset(kind)
    }

    fn integrity(&self) -> IntegrityReport {
        let mut report = self.unit.integrity();
        report
            .options
            .push(("coleco.expansion".into(), "em1".into()));
        report
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        self.unit.probe()
    }

    fn take_guest_diagnostics(&mut self) -> Vec<top_host_api::guest::GuestDiagnostic> {
        self.unit.take_guest_diagnostics()
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        self.unit.layers()
    }
}
