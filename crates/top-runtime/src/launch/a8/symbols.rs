// SPDX-License-Identifier: MPL-2.0
//! Bounded host reads for assembler sidecars found beside a loose XEGS image.

use std::{
    fs,
    io::{self, Read},
    path::Path,
};
use top_probe::a8::MAX_SIDECAR_BYTES;
use top_session::a8::{A8Session, A8Symbols};

/// Imported debugger names beside a cartridge, with any discovery errors.
#[derive(Clone, Default)]
pub struct Sidecars {
    symbols: A8Symbols,
    diagnostics: Vec<String>,
}

impl Sidecars {
    /// Look for sidecars by stem. The parser chooses the format by content.
    #[must_use]
    pub fn discover(cartridge: &Path) -> Self {
        let mut files = Vec::new();
        let mut diagnostics = Vec::new();
        for extension in ["lab", "sym", "lst", "dbg"] {
            let path = cartridge.with_extension(extension);
            if path == cartridge {
                continue;
            }
            let name = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            match read(&path) {
                Ok(bytes) => files.push((name, bytes)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => diagnostics.push(format!("symbols not loaded: {name}: {error}")),
            }
        }
        let input: Vec<_> = files
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        let (symbols, messages) = A8Symbols::import(&input);
        diagnostics.extend(messages);
        Self {
            symbols,
            diagnostics,
        }
    }

    /// The sidecars that could not be read or imported.
    #[must_use]
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }

    /// Install the discovered symbols in a debugger session.
    pub fn install(self, session: &mut A8Session) {
        session.set_symbols(self.symbols, self.diagnostics);
    }
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(io::Error::other("expected a regular file"));
    }
    let limit = MAX_SIDECAR_BYTES as u64;
    let oversized = || io::Error::other("file exceeds the debugger's size limit");
    if metadata.len() > limit {
        return Err(oversized());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_SIDECAR_BYTES {
        return Err(oversized());
    }
    Ok(bytes)
}
