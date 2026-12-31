// SPDX-License-Identifier: MPL-2.0
//! Memory maps for external disassemblers, shared by every board that has
//! one. A block names a range of one CPU over one physical store. It carries
//! no byte. `tools/re/ghidra_recipe.py` checks the same rules when it reads
//! the file.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use top_host_api::DebugError;

use crate::{Result, ToolError, args::Args, inspect::write_file, server::Output};

pub(crate) const MAX_BLOCKS: usize = 512;
pub(crate) const MAX_BYTES: usize = 256 * 1024;

pub(crate) struct Blocks {
    system: &'static str,
    rows: Vec<Value>,
}

impl Blocks {
    pub fn new(system: &'static str) -> Self {
        let rows = Vec::new();
        Self { system, rows }
    }

    pub fn add(
        &mut self,
        name: &str,
        store: u16,
        base: u64,
        offset: u64,
        length: u64,
        overlay: bool,
    ) -> Result<&mut Value> {
        if self.rows.len() >= MAX_BLOCKS || length == 0 {
            return Err(ToolError(format!(
                "Invalid or oversized {} block map.",
                self.system
            )));
        }
        self.rows
            .push(json!({"name":name, "store":store, "base":base,
            "offset":offset, "length":length, "overlay":overlay}));
        self.rows.last_mut().ok_or(DebugError::Unavailable.into())
    }

    pub fn bank(
        &mut self,
        prefix: &str,
        store: u16,
        base: u64,
        offset: u64,
        length: u64,
        bank: u64,
    ) -> Result<()> {
        let name = format!("{prefix}_{base:04X}_B{bank:02X}");
        let block = self.add(&name, store, base, offset, length, true)?;
        block["bank"] = bank.to_string().into();
        Ok(())
    }

    pub fn rows_mut(&mut self) -> &mut [Value] {
        &mut self.rows
    }
}

impl From<Blocks> for Value {
    fn from(blocks: Blocks) -> Self {
        Self::Array(blocks.rows)
    }
}

/// What a session knows about addresses of the blocks. Every address is the
/// CPU's own and comes with the index of its block.
#[derive(Default)]
pub(crate) struct Marks {
    /// One name for each address, spelled as the file did.
    pub names: BTreeMap<(usize, u32), String>,
    /// First byte of each observed instruction.
    pub code: Vec<(usize, u32)>,
    /// Observed data that never ran, as start and length.
    pub data: Vec<(usize, u32, u32)>,
}

/// Largest document returned in the answer and written to a file.
pub(crate) struct Limit {
    pub system: &'static str,
    pub inline: usize,
    pub file: usize,
}

impl Limit {
    /// Write the document to `path`, or return `inline`.
    pub fn deliver(
        &self,
        args: &Args,
        language: &Value,
        document: &str,
        inline: impl FnOnce() -> Value,
    ) -> Result<Output> {
        let path = args.text("path");
        let limit = if path.is_some() {
            self.file
        } else {
            self.inline
        };
        if document.len() > limit {
            let hint = if path.is_none() && self.file > self.inline {
                " Write it to a path."
            } else {
                ""
            };
            return Err(ToolError(format!(
                "{} recipe exceeds {} KiB.{hint}",
                self.system,
                limit / 1024
            )));
        }
        if let Some(path) = path {
            write_file(path, document.as_bytes())?;
            return Ok(json!({"path":path,"language":language,"bytes":document.len()}).into());
        }
        Ok(inline().into())
    }
}

#[cfg(test)]
mod tests {
    use super::{Blocks, MAX_BLOCKS};

    #[test]
    fn excessive_wraps_refuse_the_whole_map() {
        let mut blocks = Blocks::new("Test");
        for index in 0..MAX_BLOCKS {
            blocks
                .add(&format!("PART_{index}"), 257, index as u64, 0, 1, false)
                .unwrap();
        }
        let error = blocks.add("EXTRA", 257, 0, 0, 1, true).unwrap_err();
        assert_eq!(error.0, "Invalid or oversized Test block map.");
        assert_eq!(blocks.rows.len(), MAX_BLOCKS);
    }
}
