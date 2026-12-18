// SPDX-License-Identifier: MPL-2.0
//! The source excerpt of an Atari 2600 session: the lines around the instruction at a
//! program counter, from the sidecars' rows (`top_probe::a2600`) and the text a host
//! read. Display only: nothing here reaches the machine, and a program with no sidecar
//! has no excerpt.
//!
//! A line that produced code can hold a breakpoint (`can_break`): a source-line rule
//! breaks at every address the line produced, in its own bank
//! ([`crate::debug::a2600`]). A source step (`StepUnit::Source`) steps by line.

use alloc::{format, string::String, vec::Vec};
use top_host_api::{ListingLine, Probe, SourceRow, SourceView};

use super::A2600Session;
use crate::debug::a2600::{M6507, rom_image};

const CONTEXT_LINES: u32 = 6;
const MAX_DISPLAY_CHARS: usize = 512;
const MAX_LISTING_ROWS: usize = 8;

/// The line of the instruction at `pc` in the current mapping: its own bank's row
/// first, then a row the sidecar gave no bank.
fn line_at(session: &A2600Session, pc: u32) -> Option<(&str, u32)> {
    let rows = session.debug.symbols.source();
    rom_image(&session.system, pc)
        .and_then(|image| rows.line_for(pc, Some(image)))
        .or_else(|| rows.line_for(pc, None))
}

pub(super) fn view(
    session: &A2600Session,
    pc: Option<u32>,
    interleaved: bool,
) -> Option<SourceView> {
    let table = session.debug.symbols.source();
    if !table.has_data() {
        return None;
    }
    let Some((pc, (file, current))) = pc.and_then(|pc| line_at(session, pc).map(|line| (pc, line)))
    else {
        return Some(SourceView::Unavailable(
            "No source line for the current instruction.".into(),
        ));
    };
    let mut lines = Vec::new();
    let diagnostic = match table.text(file) {
        Some(Ok(text)) => {
            let first = current.saturating_sub(CONTEXT_LINES).max(1);
            let last = current.saturating_add(CONTEXT_LINES);
            for (line, text) in (first..=last).zip(text.lines().skip((first - 1) as usize)) {
                let places = table.places_for(file, line);
                let mut row = SourceRow {
                    line,
                    text: display_text(text),
                    can_break: !places.is_empty(),
                    listing: Vec::new(),
                    listing_truncated: false,
                };
                if interleaved && !places.is_empty() {
                    (row.listing, row.listing_truncated) = listing(session, pc, &places);
                }
                lines.push(row);
            }
            if lines.iter().any(|row| row.line == current) {
                None
            } else {
                Some(format!("Source file has no line {current}."))
            }
        }
        Some(Err(message)) => Some(message.into()),
        None => Some(format!("Source file unavailable: {file}")),
    };
    Some(SourceView::Excerpt {
        file: file.into(),
        current_line: current,
        lines,
        diagnostic,
    })
}

fn display_text(text: &str) -> String {
    let mut chars = text.chars();
    let mut shown: String = chars.by_ref().take(MAX_DISPLAY_CHARS).collect();
    if chars.next().is_some() {
        shown.push('…');
    }
    shown
}

/// The instructions a line produced. A row in a bank that is not the mapped one
/// cannot be read now, so it is left out and the view says the list is partial.
///
/// A place holds a 13-bit bus address; it is shown in the mirror the program counter
/// runs in (`$F020`, not `$1020`), as the rest of the listing and the user's own
/// listing file show it.
fn listing(
    session: &A2600Session,
    pc: u32,
    places: &[top_probe::a2600::Place],
) -> (Vec<ListingLine>, bool) {
    let mirror = pc & !top_probe::a2600::BUS_MASK;
    let mut rows = Vec::new();
    let mut partial = places.len() > MAX_LISTING_ROWS;
    for place in places.iter().take(MAX_LISTING_ROWS) {
        let address = mirror | (u32::from(place.address) & top_probe::a2600::BUS_MASK);
        let mapped = place
            .image
            .is_none_or(|image| rom_image(&session.system, address) == Some(image));
        if !mapped {
            partial = true;
            continue;
        }
        if let Ok(mut row) = session.listing(M6507, address, 1) {
            rows.append(&mut row);
        }
    }
    (rows, partial)
}
