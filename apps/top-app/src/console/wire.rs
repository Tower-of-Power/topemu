// SPDX-License-Identifier: MPL-2.0
//! What goes from the program to its console window: one JSON record a line.
use std::io::{self, BufRead, Write};

use serde::{Deserialize, Serialize};
use top_activity::{Area, Level};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Record {
    Line {
        /// Since the program started.
        ms: u64,
        level: String,
        area: String,
        text: String,
    },
    /// Lines left out here, because they came faster than the window reads.
    Dropped { count: u64 },
    /// The language setting, as the configuration writes it.
    Language { setting: String },
    /// The program ends. Without this record before the end of the stream,
    /// it crashed or was killed.
    End { error: Option<String> },
}

impl Record {
    pub(super) fn line(ms: u64, level: Level, area: Area, text: String) -> Self {
        Self::Line {
            ms,
            level: level.name().into(),
            area: area.name().into(),
            text,
        }
    }
}

pub(super) fn write(out: &mut impl Write, record: &Record) -> io::Result<()> {
    serde_json::to_writer(&mut *out, record)?;
    out.write_all(b"\n")
}

/// Give every record of `input` to `each`, up to the end of the stream. A
/// line that is not a record, such as one cut short by a crash, is skipped.
pub(crate) fn read(mut input: impl BufRead, mut each: impl FnMut(Record)) -> io::Result<()> {
    let mut line = Vec::new();
    while input.read_until(b'\n', &mut line)? != 0 {
        if let Ok(record) = serde_json::from_slice(&line) {
            each(record);
        }
        line.clear();
    }
    Ok(())
}
