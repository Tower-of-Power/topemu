// SPDX-License-Identifier: MPL-2.0
//! Same-stem SBI/LSD subchannel overlays.
//!
//! A sidecar can share the input's stem or the stem of a CUE's lone binary
//! member. The input's stem takes precedence. The file's addresses are
//! absolute MSF, including the 150-frame bias
//! (see `top-disc/src/subchannel.rs`). Apply Q after source normalization.
//! The manifest records the file format and every affected frame. Media
//! hashes include the resulting Q. An additional domain binds the applied
//! frame list even when the new Q happens to match the original.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sha2::{Digest, Sha256};
use top_disc::subchannel::{Sidecar, SidecarKind};

use super::error::{DiscError, ErrorKind};
use super::import::io_at;
use super::model::BuiltDisc;

pub(super) fn find(image: &Path) -> Result<Option<(PathBuf, SidecarKind)>, DiscError> {
    let parent = image
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut found = None;
    for entry in fs::read_dir(parent).map_err(|error| io_at(parent, &error))? {
        let path = entry.map_err(|error| io_at(parent, &error))?.path();
        if path.file_stem() != image.file_stem() {
            continue;
        }
        let Some(extension) = path.extension() else {
            continue;
        };
        let kind = if extension.eq_ignore_ascii_case("sbi") {
            SidecarKind::Sbi
        } else if extension.eq_ignore_ascii_case("lsd") {
            SidecarKind::Lsd
        } else {
            continue;
        };
        if found.replace((path, kind)).is_some() {
            return Err(DiscError::new(
                ErrorKind::AmbiguousMember,
                format!("{}: multiple same-stem SBI/LSD sidecars", image.display()),
            ));
        }
    }
    Ok(found)
}

pub(super) fn load(
    image: &Path,
    member: Option<&Path>,
    built: &BuiltDisc,
) -> Result<Option<Arc<Sidecar>>, DiscError> {
    // Two BCD minute digits allow at most 450,000 distinct addresses. LSD
    // uses 15 bytes per entry, the longest encoding of either format.
    const LIMIT: u64 = 450_000 * 15;
    let found = match (find(image)?, member) {
        (None, Some(member)) if member != image => find(member)?,
        (found, _) => found,
    };
    let Some((path, kind)) = found else {
        return Ok(None);
    };
    if !fs::metadata(&path)
        .map_err(|error| io_at(&path, &error))?
        .is_file()
    {
        return Err(DiscError::new(
            ErrorKind::UnsupportedFormat,
            format!("{}: expected a regular disc sidecar file", path.display()),
        ));
    }
    let file = File::open(&path).map_err(|error| io_at(&path, &error))?;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| io_at(&path, &error))?;
    if bytes.len() as u64 > LIMIT {
        return Err(DiscError::new(
            ErrorKind::BoundExceeded,
            format!("{}: disc sidecar exceeds {LIMIT} bytes", path.display()),
        ));
    }
    let sidecar = match kind {
        SidecarKind::Sbi => Sidecar::parse_sbi(&bytes),
        SidecarKind::Lsd => Sidecar::parse_lsd(&bytes),
    }
    .map_err(|error| {
        DiscError::new(
            ErrorKind::DecodeCorrupt,
            format!("{}: {error:?}", path.display()),
        )
    })?;
    if let Some(frame) = sidecar
        .frames()
        .find(|&frame| built.track_at(frame).is_none())
    {
        return Err(DiscError::new(
            ErrorKind::InvalidTimeline,
            format!(
                "{}: sidecar frame {frame} is outside every track",
                path.display()
            ),
        ));
    }
    let has_changes = sidecar.frames().next().is_some();
    Ok(has_changes.then(|| Arc::new(sidecar)))
}

pub(super) fn fingerprint(base: [u8; 32], sidecar: Option<&Sidecar>) -> [u8; 32] {
    let Some(sidecar) = sidecar else { return base };
    let mut hash = Sha256::new();
    hash.update(b"TOP-CD-SIDECAR-v1\0");
    hash.update(base);
    hash.update([match sidecar.kind() {
        SidecarKind::Sbi => 1,
        SidecarKind::Lsd => 2,
    }]);
    for frame in sidecar.frames() {
        hash.update(frame.to_le_bytes());
    }
    hash.finalize().into()
}
