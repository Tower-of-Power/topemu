// SPDX-License-Identifier: MPL-2.0
//! Host-side PC-FX board selection and uploaded program import.

use std::{fs, io, path::Path};

pub use top_core::pcfx::{HuExeError, HuExeProgram};

use crate::{DiscError, PcfxBoard, ResidentDisc, identify_disc};

/// File extensions used by PC-FXGA uploads. Admission checks `HuEXE001` magic.
pub const HUEXE_EXTENSIONS: &[&str] = &["ex", "huexe"];

/// Select the card only for a catalogued pair of PC-FXGA boot sectors.
///
/// # Errors
/// Reports a media read failure during disc identification.
pub fn disc_board(disc: Option<&ResidentDisc>) -> Result<PcfxBoard, DiscError> {
    Ok(identify_disc(disc)?
        .pcfx
        .map_or(PcfxBoard::Console, |disc| disc.board))
}

/// Read the ordered uploads, with the executable last.
///
/// # Errors
/// Returns an I/O error for unreadable files or invalid `HuEXE` images.
pub fn load_huexe(paths: &[impl AsRef<Path>]) -> io::Result<HuExeProgram> {
    let images = paths.iter().map(fs::read).collect::<io::Result<Vec<_>>>()?;
    HuExeProgram::parse(images).map_err(io::Error::other)
}
