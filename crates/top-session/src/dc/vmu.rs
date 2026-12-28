// SPDX-License-Identifier: MPL-2.0
//! # Docked Visual Memory at a Dreamcast field cut (MCH-08, ADR-0078 step 2)
//!
//! The controller at port 0–3 exposes sockets 1 and 2. A socket holds one
//! tagged memory unit. Its Maple functions share that address [1][2].
//!
//! | Function | Session interface |
//! | --- | --- |
//! | FT1 storage | 128 KiB flash, selected at launch |
//! | FT2 LCD | 48 × 32 mono panel and four icons, read through `AuxTap` |
//! | FT3 timer | six buttons, independent calendar and mono piezo speaker |
//!
//! 1. FT3 bits 0–5 are active-low Up, Down, Left, Right, A, B. Mode and
//!    Sleep read released on US v1.05. The docked keys have no default
//!    bindings, so a press on the pad never also reaches the unit [1][3].
//! 2. Byte zero bit 7 of the raw FT2 image lights the lower right dot when
//!    docked. Only the presenter rotates the image. A held panel survives
//!    any number of fields between writes [1][3].
//! 3. A run can stop at several intermediate cuts in one field. Buffer the
//!    speaker on the machine's 48 kHz grid across those cuts and take the
//!    latest pending screen once. Neither changes console video or audio [3].
//!
//! The hardware timing questions U-5271 and U-5275 stay with Maple. Live
//! card exchange (MPL-15) is separate from launch-time persistence.
//!
//! ## References
//!
//! 1. `docs/research/dc/maple.md:78–85,184–203,234–258` (R-06, `consensus`
//!    for layout, `single-source` for US v1.05 button behaviour).
//! 2. `docs/adr/0070-save-media.md:249–257,344–356` (socket and unit identity).
//! 3. `docs/adr/0078-auxiliary-screen-parts.md:128–168,174–207,211–240`
//!    (presentation and input contract).

use top_core::{
    System,
    av::AuxPart,
    dc::{Dc, DcExt, Vmu, VmuMount},
};
use top_host_api::{AuxSurfaceInfo, DevicePath, PortSet};

use super::{BootError, CONTROLLER, DcSession};
use crate::{AuxBank, AuxMonoPalette};

/// One memory unit at power-on. Its tag follows the unit across launches.
#[derive(Clone, Copy)]
pub struct VmuConfig<'a> {
    /// Port 0–3 and sockets `[1, 0, 0]` or `[2, 0, 0]`.
    pub path: DevicePath,
    /// Nonzero ADR-0070 unit tag supplied by the host.
    pub unit: [u8; 32],
    /// Existing 128 KiB image, or `None` to format a new unit.
    pub flash: Option<&'a [u8]>,
}

impl DcSession {
    pub(super) fn fit_vmus(
        &mut self,
        units: &[VmuConfig<'_>],
        calendars: impl Fn(DevicePath) -> Option<super::Battery>,
    ) -> Result<(), BootError> {
        for (index, &VmuConfig { path, unit, flash }) in units.iter().enumerate() {
            let invalid = BootError::Vmu(path);
            if unit == [0; 32]
                || units[..index]
                    .iter()
                    .any(|other| other.unit == unit || other.path == path)
            {
                return Err(invalid);
            }
            self.set_device(path.port, CONTROLLER)
                .map_err(|_| invalid)?;
            let mount = match calendars(path) {
                Some(clock) => VmuMount::Saved {
                    flash,
                    date: clock.calendar().ok_or(invalid)?,
                    phase: clock.phase,
                },
                None => flash.map_or(VmuMount::Formatted, VmuMount::Image),
            };
            self.system
                .dc_insert_vmu(path, unit, mount)
                .map_err(|_| invalid)?;
            let vmu = self.vmu(path).ok_or(invalid)?;
            let info = AuxSurfaceInfo {
                path,
                key: "memory-unit",
                label: "Visual Memory Unit",
                screen: vmu.screen_desc(),
                has_speaker: vmu.has_speaker(),
            };
            self.aux
                .attach(info, AuxMonoPalette::LCD_PAPER)
                .map_err(|_| invalid)?;
        }
        publish(&mut self.system, &mut self.aux);
        Ok(())
    }

    pub(super) fn socket(&self, path: DevicePath) -> Option<(usize, usize)> {
        let [socket @ 1..=2, 0, 0] = path.sockets else {
            return None;
        };
        (self.device(path.port) == Some(CONTROLLER))
            .then(|| (path.port as usize, usize::from(socket - 1)))
    }

    pub(super) fn vmu(&self, path: DevicePath) -> Option<&Vmu> {
        let (port, socket) = self.socket(path)?;
        self.system.machine().vmu(port, socket)
    }

    pub(super) fn has_vmu(&self, port: u32) -> bool {
        (0..2).any(|socket| self.system.machine().vmu(port as usize, socket).is_some())
    }

    /// The memory unit's working flash image at the current cut.
    #[must_use]
    pub fn vmu_flash(&self, path: DevicePath) -> Option<&[u8]> {
        let (port, socket) = self.socket(path)?;
        self.system.machine().vmu_flash(port, socket)
    }
}

/// The machine checks every socket tag before a load. Its restored units
/// each start with a pending panel, even while the console is paused.
pub(super) fn publish(system: &mut System<Dc>, bank: &mut AuxBank) {
    system.dc_take_vmu_screens(|screen| {
        let committed = bank.commit_screen(screen);
        debug_assert!(committed, "every mounted unit has a matching panel");
    });
}
