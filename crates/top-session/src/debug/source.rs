// SPDX-License-Identifier: MPL-2.0
use super::{DebugSession, DebugState, SourceId, slot};
use alloc::{format, string::String, vec::Vec};
use core::ops::Range;
use top_core::MasterSlot;
use top_host_api::{
    DebugError, ListingLine, Probe, Rule, RuleId, RuleSelector, SourceRow, SourceView,
};
use top_probe::{MdRules, listing::Cpu, symbols::SourceLines};

const CONTEXT_LINES: u32 = 6;
const MAX_DISPLAY_CHARS: usize = 512;
const MAX_LISTING_ROWS: usize = 8;

pub(super) fn install_rule(
    state: &mut DebugState,
    rule: &mut Rule,
    old: Option<RuleId>,
) -> Result<(RuleId, bool), DebugError> {
    let RuleSelector::SourceLine {
        file,
        line,
        bound_line,
    } = &mut rule.selector
    else {
        return Err(DebugError::Unsupported);
    };
    let master = slot(rule.source).map_err(|_| DebugError::InvalidTarget)?;
    if *line == 0 {
        return Err(DebugError::InvalidTarget);
    }
    let table = state.symbols.source_lines_for(symbol_cpu(master));
    let pcs = bind(table, file, *line, bound_line)?;
    if let Some((&id, _)) = state.source_rule_pcs.iter().find(|&(id, prior)| {
        Some(*id) != old && *prior == pcs && state.rules[id].source == rule.source
    }) {
        return if old.is_none() {
            Ok((id, false))
        } else {
            Err(DebugError::InvalidTarget)
        };
    }
    let id = state.allocate()?;
    state.exec.break_on_pcs(id, master, &pcs);
    state.source_rule_pcs.insert(id, pcs);
    Ok((id, true))
}

/// Resolve a `file:line` request to the addresses of the first line at or after
/// it that has code. Rewrites `file` to the recorded path and fills `bound_line`.
pub(crate) fn bind(
    table: &SourceLines,
    file: &mut String,
    line: u32,
    bound_line: &mut Option<u32>,
) -> Result<Vec<u32>, DebugError> {
    if line == 0 {
        return Err(DebugError::InvalidTarget);
    }
    let path = table.resolve_file(file).ok_or(DebugError::InvalidTarget)?;
    let (actual, ranges) = table
        .code_at_or_after(path, line)
        .ok_or(DebugError::InvalidTarget)?;
    *file = path.into();
    *bound_line = Some(actual);
    Ok(ranges.iter().map(|range| range.start).collect())
}

pub(super) fn view(
    session: &DebugSession,
    source: SourceId,
    pc: Option<u32>,
    interleaved: bool,
) -> Option<SourceView> {
    let master = slot(source).ok()?;
    let table = session
        .staging
        .debug
        .symbols
        .source_lines_for(symbol_cpu(master));
    excerpt(table, pc, interleaved, |start, rows| {
        session.listing(source, start, rows)
    })
}

/// The source excerpt around `pc` from one CPU's table. `decode` returns up to
/// the requested number of consecutive listing rows from an address.
pub(crate) fn excerpt(
    table: &SourceLines,
    pc: Option<u32>,
    interleaved: bool,
    decode: impl Fn(u32, usize) -> Result<Vec<ListingLine>, DebugError>,
) -> Option<SourceView> {
    excerpt_projected(table, pc, interleaved, true, decode, |row| Some(row.pc))
}

/// Like [`excerpt`], with separate listing and source coordinates.
pub(super) fn excerpt_projected(
    table: &SourceLines,
    pc: Option<u32>,
    interleaved: bool,
    can_break: bool,
    decode: impl Fn(u32, usize) -> Result<Vec<ListingLine>, DebugError>,
    coordinate: impl Fn(&ListingLine) -> Option<u32>,
) -> Option<SourceView> {
    if !table.has_data() {
        return None;
    }
    let Some((file, current_line)) = pc.and_then(|pc| table.line_for(pc)) else {
        let diagnostic = table.diagnostic().map_or_else(
            || "No source line for the current instruction.".into(),
            String::from,
        );
        return Some(SourceView::Unavailable(diagnostic));
    };

    let mut lines = Vec::new();
    let diagnostic = match table.text(file) {
        Some(Ok(text)) => {
            let first = current_line.saturating_sub(CONTEXT_LINES).max(1);
            let last = current_line.saturating_add(CONTEXT_LINES);
            for (line, text) in (first..=last).zip(text.lines().skip((first - 1) as usize)) {
                let code = table.code_at_or_after(file, line);
                let mut row = SourceRow {
                    line,
                    text: display_text(text),
                    can_break: can_break && code.is_some(),
                    listing: Vec::new(),
                    listing_truncated: false,
                };
                if interleaved
                    && let Some((actual, ranges)) = code
                    && actual == line
                {
                    (row.listing, row.listing_truncated) = listing(&decode, &coordinate, ranges);
                }
                lines.push(row);
            }
            if lines.iter().any(|row| row.line == current_line) {
                None
            } else {
                Some(format!("Source file has no line {current_line}."))
            }
        }
        Some(Err(message)) => Some(message.into()),
        None => Some(format!("Source file unavailable: {file}")),
    };
    Some(SourceView::Excerpt {
        file: file.into(),
        current_line,
        lines,
        diagnostic,
    })
}

pub(crate) fn display_text(text: &str) -> String {
    let mut chars = text.chars();
    let mut shown: String = chars.by_ref().take(MAX_DISPLAY_CHARS).collect();
    if chars.next().is_some() {
        shown.push('…');
    }
    shown
}

fn listing(
    decode: &impl Fn(u32, usize) -> Result<Vec<ListingLine>, DebugError>,
    coordinate: &impl Fn(&ListingLine) -> Option<u32>,
    ranges: &[Range<u32>],
) -> (Vec<ListingLine>, bool) {
    let mut listing = Vec::new();
    for range in ranges.iter().take(MAX_LISTING_ROWS) {
        let budget = MAX_LISTING_ROWS - listing.len();
        let end = range.end.max(range.start + 1);
        let Ok(rows) = decode(range.start, budget + 1) else {
            continue;
        };
        // At the bus wrap the decoder resumes at zero. End this range there.
        let mut rows = rows
            .into_iter()
            .take_while(|row| coordinate(row).is_some_and(|pc| (range.start..end).contains(&pc)));
        listing.extend(rows.by_ref().take(budget));
        if rows.next().is_some() {
            return (listing, true);
        }
    }
    (listing, ranges.len() > MAX_LISTING_ROWS)
}

fn symbol_cpu(master: MasterSlot) -> Cpu {
    if master == MasterSlot::Z80 {
        Cpu::Z80
    } else {
        Cpu::M68k
    }
}
