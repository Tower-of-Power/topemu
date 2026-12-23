// SPDX-License-Identifier: MPL-2.0
//! Explicit headless launch shared by scripts and MCP.

use std::{fmt, io, path::Path};

use top_i18n::t;
use top_runtime::{
    config::Config,
    launch::a8::{FrameDigest, LaunchError, Options, ToolLaunchError},
};
use top_session::A8Session;
use top_ui::settings::DataFolder;

pub(crate) fn prepare(
    mut options: Options,
    base: &Path,
    config: &Config,
    emit: impl FnMut(FrameDigest),
) -> io::Result<A8Session> {
    if options.bios_dir.is_none() && options.bios.is_none() && options.testboot.is_none() {
        let folder = crate::folders::headless_folders()?.path(DataFolder::Bios, config);
        if folder.is_dir() {
            options.bios_dir = Some(folder);
        }
    }
    let mut session = options.start(base).map_err(error)?;
    options.run(&mut session, base, emit).map_err(error)?;
    Ok(session)
}

pub(crate) fn error(error: ToolLaunchError) -> io::Error {
    io::Error::other(Problem(error))
}

#[derive(Debug)]
struct Problem(ToolLaunchError);

impl fmt::Display for Problem {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let detail = self.0.to_string();
        let message = match &self.0 {
            ToolLaunchError::InvalidPort { port, value } => t!(
                "a8-invalid-port",
                port = u32::from(*port),
                device = value.as_str()
            ),
            ToolLaunchError::Launch(LaunchError::Cartridge(_)) => {
                t!("a8-cartridge-help", detail = detail.as_str())
            }
            ToolLaunchError::Launch(LaunchError::WrongCartridgeFamily) => t!("a8-cartridge-family"),
            ToolLaunchError::Launch(
                LaunchError::Firmware(_)
                | LaunchError::FirmwareHashMissing { .. }
                | LaunchError::FirmwareHashMismatch { .. }
                | LaunchError::FirmwareRead { .. },
            ) => t!("a8-firmware-help", detail = detail.as_str()),
            _ => detail,
        };
        out.write_str(&message)
    }
}

impl std::error::Error for Problem {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}
