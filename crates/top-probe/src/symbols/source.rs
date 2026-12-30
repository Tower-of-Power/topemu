// SPDX-License-Identifier: MPL-2.0
//! Per-CPU debugger source coordinates. End addresses are exclusive and never
//! become breakpoints, including at a 24-bit wrap. Z80 SLD rows are exact starts.

use super::{DWARF32_TOMBSTONE, DwarfReader, message};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::{cmp::Reverse, ops::Range};
use gimli::{Dwarf, IncompleteLineProgram, Unit};
use top_host_api::evidence::{LocationScope, QualifiedLocation};

pub(super) const BUS_SIZE: u32 = 0x100_0000;
pub(super) const MAX_ROWS: usize = 262_144;
pub(super) const MAX_FILES: usize = 4096;
const MAX_PATH: usize = 4096;
const MAX_SOURCE_BYTES: usize = 1024 * 1024;
const MAX_TOTAL_SOURCE_BYTES: usize = 8 * MAX_SOURCE_BYTES;

/// What one import may still copy into the windows it fills.
pub(super) struct Budget {
    pub rows: usize,
    pub bytes: usize,
}

type Position = (usize, u32);
/// A row that shares its address with the next one, as (address, position).
pub(super) type EmptyRow = (u32, Position);
type MatrixRow = (u64, Option<Position>);

#[derive(Clone, Debug)]
struct SourceFile {
    path: String,
    comp_dir: Option<String>,
    code: BTreeMap<u32, Vec<Range<u32>>>,
    text: Option<Result<String, String>>,
}

#[derive(Clone, Debug)]
struct Span {
    /// Original instruction start, including for a wrapped continuation.
    row_start: u32,
    start: u32,
    end: u32,
    location: Option<Position>,
    max_end: u32,
    /// The row began before the window this copy describes.
    continued: bool,
}

/// Sidecars bound explicitly to the windows they describe. The same parsed
/// table can be shared by multiple loads without sharing breakpoint identity.
#[derive(Debug, Default)]
pub struct QualifiedSourceLines<'a> {
    windows: BTreeMap<LocationScope, &'a SourceLines>,
}

impl<'a> QualifiedSourceLines<'a> {
    /// Install or replace the source table for just this occurrence and window.
    /// Row addresses must already be in the producer's logical units.
    pub fn bind(&mut self, scope: LocationScope, lines: &'a SourceLines) {
        self.windows.insert(scope, lines);
    }

    /// A covering row must also start in the window. Never project a high
    /// address through the legacy bus mask or continue a row across a wrap.
    #[must_use]
    pub fn line_for(&self, at: QualifiedLocation) -> Option<(&str, u32)> {
        let lines = self.windows.get(&at.scope())?;
        let pc = u32::try_from(at.logical()).ok()?;
        if (lines.bus_16bit && pc > u32::from(u16::MAX)) || (!lines.linear && pc >= BUS_SIZE) {
            return None;
        }
        let span = lines.covering(pc)?;
        if span.row_start > pc || u64::from(span.row_start) < at.scope().logical().start {
            return None;
        }
        let (file, line) = span.location?;
        Some((&lines.files[file].path, line))
    }

    /// Exact row starts only. A source line may have multiple breakpoints.
    pub fn locations_for(
        &self,
        scope: LocationScope,
        file: &str,
        line: u32,
    ) -> impl Iterator<Item = QualifiedLocation> + '_ {
        self.windows
            .get(&scope)
            .and_then(|lines| lines.code_at_or_after(file, line))
            .filter(|(actual, _)| *actual == line)
            .into_iter()
            .flat_map(|(_, ranges)| ranges)
            .filter_map(move |range| scope.at(u64::from(range.start)))
    }
}

/// Source coordinates and breakpoint addresses for one CPU.
#[derive(Clone, Debug, Default)]
pub struct SourceLines {
    bus_16bit: bool,
    linear: bool,
    /// Code is linked at address zero, so a sequence there is not discarded.
    zero_mapped: bool,
    files: Vec<SourceFile>,
    paths: BTreeMap<String, usize>,
    spans: Vec<Span>,
    row_count: usize,
    read_bytes: usize,
    pub(super) diagnostic: Option<String>,
}

impl SourceLines {
    pub(super) fn linear() -> Self {
        Self {
            linear: true,
            ..Self::default()
        }
    }

    pub(super) fn linear_from_zero() -> Self {
        Self {
            zero_mapped: true,
            ..Self::linear()
        }
    }

    pub(super) fn set_text(&mut self, path: &str, text: &str) {
        if let Some(&id) = self.paths.get(path) {
            self.files[id].text =
                Some(cache_text(&mut self.read_bytes, text.len(), || text.into()));
        }
    }

    pub(super) fn z80() -> Self {
        Self {
            bus_16bit: true,
            ..Self::default()
        }
    }

    pub(super) fn m65sc02() -> Self {
        Self {
            bus_16bit: true,
            ..Self::default()
        }
    }

    /// The preceding row that covers this bus address, bounded by its sequence.
    #[must_use]
    pub fn line_for(&self, pc: u32) -> Option<(&str, u32)> {
        let pc = if self.bus_16bit {
            u32::from(u16::try_from(pc).ok()?)
        } else if self.linear {
            pc
        } else {
            pc & (BUS_SIZE - 1)
        };
        let (file, line) = self.covering(pc)?.location?;
        Some((&self.files[file].path, line))
    }

    fn covering(&self, pc: u32) -> Option<&Span> {
        let last = self.spans.partition_point(|span| span.start <= pc);
        self.spans[..last]
            .iter()
            .rev()
            .take_while(|span| span.max_end > pc)
            .find(|span| pc < span.end)
    }

    /// All distinct row addresses for this exact file and line.
    #[must_use]
    pub fn pcs_for(&self, file: &str, line: u32) -> Vec<u32> {
        self.code_at_or_after(file, line)
            .filter(|(actual, _)| *actual == line)
            .map_or_else(Vec::new, |(_, ranges)| {
                ranges.iter().map(|range| range.start).collect()
            })
    }

    /// The recorded path, or a unique component-aligned suffix such as a basename.
    #[must_use]
    pub fn resolve_file(&self, file: &str) -> Option<&str> {
        if let Some((path, _)) = self.paths.get_key_value(file) {
            return Some(path);
        }
        let mut matches = self.paths.keys().filter(|path| {
            path.strip_suffix(file)
                .is_some_and(|prefix| prefix.ends_with(['/', '\\']))
        });
        let path = matches.next()?;
        matches.next().is_none().then_some(path.as_str())
    }

    /// The first line at or after the requested line and the instruction ranges
    /// that start at its recorded addresses. Empty ranges denote same-address rows.
    #[must_use]
    pub fn code_at_or_after(&self, file: &str, line: u32) -> Option<(u32, &[Range<u32>])> {
        let file = &self.files[*self.paths.get(file)?];
        let (&actual, ranges) = file.code.range(line..).next()?;
        Some((actual, ranges))
    }

    #[must_use]
    pub fn has_data(&self) -> bool {
        !self.spans.is_empty() || self.diagnostic.is_some()
    }

    #[must_use]
    pub fn diagnostic(&self) -> Option<&str> {
        self.diagnostic.as_deref()
    }

    #[must_use]
    pub fn text(&self, file: &str) -> Option<Result<&str, &str>> {
        let text = self.files[*self.paths.get(file)?].text.as_ref()?;
        Some(text.as_ref().map(String::as_str).map_err(String::as_str))
    }

    pub(super) fn load_text(
        &mut self,
        mut read: impl FnMut(&str, Option<&str>, usize) -> Result<String, String>,
    ) {
        for file in &mut self.files {
            if file.text.is_some() || file.code.is_empty() {
                continue;
            }
            let limit = (MAX_TOTAL_SOURCE_BYTES - self.read_bytes).min(MAX_SOURCE_BYTES);
            let text = if limit == 0 {
                Err("Source cache size limit reached.".into())
            } else {
                read(&file.path, file.comp_dir.as_deref(), limit).and_then(|text| {
                    if text.len() > limit {
                        return Err("Source file exceeds the debugger's size limit.".into());
                    }
                    self.read_bytes += text.len();
                    Ok(text)
                })
            };
            file.text = Some(text);
        }
    }

    fn file_id(&mut self, path: &str, comp_dir: Option<String>) -> Result<usize, String> {
        if let Some(&id) = self.paths.get(path) {
            return Ok(id);
        }
        if self.files.len() >= MAX_FILES {
            return Err("too many source files".into());
        }
        let id = self.files.len();
        self.paths.insert(path.into(), id);
        self.files.push(SourceFile {
            path: path.into(),
            comp_dir,
            code: BTreeMap::new(),
            text: None,
        });
        Ok(id)
    }

    /// Keep only rows not covered by a higher-priority sidecar. A row whose
    /// start is hidden loses its breakpoint; it may still describe later bytes.
    pub(super) fn subtract_coverage(&mut self, higher: &Self) -> Result<(), String> {
        if higher.spans.is_empty() || self.spans.is_empty() {
            return Ok(());
        }
        let mut spans = Vec::new();
        for mut span in core::mem::take(&mut self.spans) {
            let first = higher
                .spans
                .partition_point(|prior| prior.max_end <= span.start);
            for prior in higher.spans[first..]
                .iter()
                .take_while(|prior| prior.start < span.end)
            {
                if prior.end <= span.start {
                    continue;
                }
                if span.start < prior.start {
                    spans.push(Span {
                        end: prior.start,
                        ..span.clone()
                    });
                }
                span.start = prior.end;
                if span.start >= span.end {
                    break;
                }
            }
            if span.start < span.end {
                spans.push(span);
            }
            if spans.len() > MAX_ROWS {
                return Err("too many source rows after applying sidecar precedence".into());
            }
        }
        for file in &mut self.files {
            for ranges in file.code.values_mut() {
                ranges.retain_mut(|range| {
                    let first = higher
                        .spans
                        .partition_point(|prior| prior.max_end <= range.start);
                    let Some(prior) = higher.spans.get(first) else {
                        return true;
                    };
                    if prior.start <= range.start {
                        return false;
                    }
                    range.end = range.end.min(prior.start);
                    true
                });
            }
            file.code.retain(|_, ranges| !ranges.is_empty());
        }
        self.row_count = self.row_count.max(spans.len());
        self.spans = spans;
        Ok(())
    }

    pub(super) fn append(&mut self, added: Self) -> Result<(), String> {
        if self.row_count + added.row_count > MAX_ROWS {
            return Err("too many source rows".into());
        }
        let new_files = added
            .files
            .iter()
            .filter(|file| !self.paths.contains_key(&file.path));
        if self.files.len() + new_files.count() > MAX_FILES {
            return Err("too many source files".into());
        }
        self.row_count += added.row_count;
        self.bus_16bit = added.bus_16bit;
        self.linear = added.linear;
        let mut ids = Vec::new();
        for file in added.files {
            let id = self.file_id(&file.path, file.comp_dir)?;
            ids.push(id);
            if self.files[id].text.is_none() {
                self.files[id].text = file.text.map(|text| {
                    text.and_then(|text| cache_text(&mut self.read_bytes, text.len(), || text))
                });
            }
            let code = &mut self.files[id].code;
            for (line, ranges) in file.code {
                let merged = code.entry(line).or_default();
                merged.extend(ranges);
                merged.sort_unstable_by_key(|range| (range.start, Reverse(range.end)));
                merged.dedup_by_key(|range| range.start);
            }
        }
        self.spans.extend(added.spans.into_iter().map(|mut span| {
            span.location = span.location.map(|(file, line)| (ids[file], line));
            span
        }));
        self.spans.sort_by_key(|span| span.start);
        let mut max_end = 0;
        for span in &mut self.spans {
            max_end = max_end.max(span.end);
            span.max_end = max_end;
        }
        Ok(())
    }

    pub(super) fn read_program<'a>(
        &mut self,
        dwarf: &Dwarf<DwarfReader<'a>>,
        unit: &Unit<DwarfReader<'a>>,
        program: IncompleteLineProgram<DwarfReader<'a>>,
        project: &impl Fn((u32, u32)) -> Option<(u32, u32)>,
    ) -> Result<(), String> {
        let mut rows = program.rows();
        let mut files = BTreeMap::new();
        let mut sequence = Vec::new();
        while let Some((header, row)) = rows.next_row().map_err(message)? {
            if self.row_count == MAX_ROWS {
                return Err("too many DWARF source rows".into());
            }
            self.row_count += 1;
            let address = row.address();
            if sequence.last().is_some_and(|&(pc, _)| pc > address) {
                return Err("DWARF source sequence addresses run backwards".into());
            }
            if row.end_sequence() {
                self.finish_sequence(&sequence, address, project)?;
                sequence.clear();
                continue;
            }
            let location = if let Some(line) = row.line() {
                let line =
                    u32::try_from(line.get()).map_err(|_| "DWARF source line out of range")?;
                let index = row.file_index();
                let file = if let Some(&file) = files.get(&index) {
                    file
                } else {
                    let entry = row.file(header).ok_or("invalid DWARF source file index")?;
                    let name = dwarf
                        .attr_string(unit, entry.path_name())
                        .map_err(message)?;
                    let directory = entry
                        .directory(header)
                        .map(|value| dwarf.attr_string(unit, value))
                        .transpose()
                        .map_err(message)?;
                    if directory.is_none()
                        && (header.version() >= 5 || entry.directory_index() != 0)
                    {
                        return Err("invalid DWARF source directory index".into());
                    }
                    let (path, comp_dir) = source_path(name, directory, unit.comp_dir)?;
                    let file = self.file_id(&path, comp_dir)?;
                    files.insert(index, file);
                    file
                };
                Some((file, line))
            } else {
                None
            };
            sequence.push((address, location));
        }
        if !sequence.is_empty() {
            return Err("DWARF source sequence has no end row".into());
        }
        Ok(())
    }

    fn finish_sequence(
        &mut self,
        sequence: &[MatrixRow],
        end: u64,
        project: &impl Fn((u32, u32)) -> Option<(u32, u32)>,
    ) -> Result<(), String> {
        let Some(&(start, _)) = sequence.first() else {
            return Ok(());
        };
        // GNU ld uses zero and LLD uses all ones or one less. Filter
        // tombstones before they can be projected into the 24-bit bus space.
        if start == 0 && !self.zero_mapped || start >= DWARF32_TOMBSTONE {
            return Ok(());
        }
        if end > u64::from(u32::MAX) + 1 || end - start > u64::from(BUS_SIZE) {
            return Err("DWARF source sequence longer than 16 MiB or above 32 bits".into());
        }
        for (index, &(address, location)) in sequence.iter().enumerate() {
            if address == end {
                break;
            }
            let address = u32::try_from(address).map_err(message)?;
            let next = sequence.get(index + 1).map_or(end, |&(address, _)| address);
            let len = u32::try_from(next - u64::from(address)).map_err(message)?;
            if let Some((address, len)) = project((address, len)) {
                self.push_row(address, len, location);
            }
        }
        Ok(())
    }

    pub(super) fn add_listing_row(
        &mut self,
        path: &str,
        line: u32,
        address: u32,
        len: u32,
    ) -> Result<(), String> {
        if self.row_count == MAX_ROWS {
            return Err("too many source rows".into());
        }
        if path.is_empty() || path.len() > MAX_PATH || path.contains('\0') {
            return Err("invalid or oversized source path".into());
        }
        let file = self.file_id(path, None)?;
        self.push_row(address, len, Some((file, line)));
        self.row_count += 1;
        Ok(())
    }

    /// Rows charged against the import limits.
    pub(super) fn row_count(&self) -> usize {
        self.row_count
    }

    /// Every row without bytes of its own, by address. It has a breakpoint, but
    /// no span.
    pub(super) fn empty_rows(&self) -> Vec<EmptyRow> {
        let mut rows = Vec::new();
        for (id, file) in self.files.iter().enumerate() {
            for (&line, ranges) in &file.code {
                let empty = ranges.iter().filter(|range| range.is_empty());
                rows.extend(empty.map(|range| (range.start, (id, line))));
            }
        }
        rows.sort_unstable();
        rows
    }

    /// The number of this file in `out`, which pays for a new path.
    fn copy_file(&self, file: usize, out: &mut Self, left: &mut Budget) -> Result<usize, String> {
        let path = &self.files[file].path;
        if !out.paths.contains_key(path) {
            left.bytes = left
                .bytes
                .checked_sub(path.len())
                .ok_or("source paths exceed 4 MiB")?;
        }
        out.file_id(path, None)
    }

    /// Copy the rows that cover `from` into `out`, with `from.start` at `to`. A
    /// row that began earlier still describes its bytes here, but gives this
    /// window no breakpoint. The rows of `self` must be sorted, and `empty`
    /// comes from [`Self::empty_rows`]. The caller checks that the target range
    /// ends below 4 GiB, and appends `out` to a new table before any query.
    pub(super) fn copy_window(
        &self,
        from: Range<u32>,
        to: u32,
        empty: &[EmptyRow],
        out: &mut Self,
        left: &mut Budget,
    ) -> Result<(), String> {
        let first = self
            .spans
            .partition_point(|span| span.max_end <= from.start);
        for span in self.spans[first..]
            .iter()
            .take_while(|span| span.start < from.end)
            .filter(|span| span.end > from.start)
        {
            left.rows = left.rows.checked_sub(1).ok_or("too many source rows")?;
            let location = match span.location {
                Some((file, line)) => Some((self.copy_file(file, out, left)?, line)),
                None => None,
            };
            let start = to + (span.start.max(from.start) - from.start);
            let end = to + (span.end.min(from.end) - from.start);
            out.row_count += 1;
            if span.start >= from.start && span.row_start == span.start {
                out.push_row(start, end - start, location);
            } else {
                out.spans.push(Span {
                    row_start: start,
                    start,
                    end,
                    location,
                    max_end: end,
                    continued: true,
                });
            }
        }
        let first = empty.partition_point(|(start, _)| *start < from.start);
        for &(start, (file, line)) in empty[first..]
            .iter()
            .take_while(|(start, _)| *start < from.end)
        {
            left.rows = left.rows.checked_sub(1).ok_or("too many source rows")?;
            let file = self.copy_file(file, out, left)?;
            out.row_count += 1;
            out.push_row(to + (start - from.start), 0, Some((file, line)));
        }
        Ok(())
    }

    /// Add the number of every `size`-byte page that a row touches. False once
    /// there are more than `limit`. The rows must be sorted.
    pub(super) fn add_pages(&self, size: u32, limit: usize, pages: &mut BTreeSet<u32>) -> bool {
        let mut next = 0;
        for span in self.spans.iter().filter(|span| span.start < span.end) {
            // Rows are in start order, so everything below `next` that this
            // row touches is present already.
            for page in next.max(span.start / size)..=(span.end - 1) / size {
                pages.insert(page);
                if pages.len() > limit {
                    return false;
                }
                next = page + 1;
            }
        }
        true
    }

    /// Every located row start, in no address order. A row that began before
    /// its window has none here. Rows without bytes come first, so the last one
    /// at an address is the one [`Self::line_for`] reports.
    pub(super) fn starts(&self) -> impl Iterator<Item = (u32, &str, u32)> {
        let spans = self.spans.iter().filter(|span| !span.continued);
        let spans = spans.filter_map(|span| Some((span.row_start, span.location?)));
        let rows = self.empty_rows().into_iter().chain(spans);
        rows.map(move |(start, (file, line))| (start, self.files[file].path.as_str(), line))
    }

    fn push_row(&mut self, address: u32, len: u32, location: Option<Position>) {
        let (pc, limit) = if self.linear {
            (address, address.saturating_add(len))
        } else {
            let pc = address & (BUS_SIZE - 1);
            (pc, (pc + len).min(BUS_SIZE))
        };
        if let Some((file, line)) = location {
            self.files[file]
                .code
                .entry(line)
                .or_default()
                .push(pc..limit);
        }
        if pc < limit {
            self.push_span(pc, pc, limit, location);
        }
        if !self.linear && pc + len > BUS_SIZE {
            self.push_span(pc, 0, pc + len - BUS_SIZE, location);
        }
    }

    fn push_span(&mut self, row_start: u32, start: u32, end: u32, location: Option<Position>) {
        self.spans.push(Span {
            row_start,
            start,
            end,
            location,
            max_end: end,
            continued: false,
        });
    }
}

fn cache_text(
    read: &mut usize,
    bytes: usize,
    text: impl FnOnce() -> String,
) -> Result<String, String> {
    let limit = (MAX_TOTAL_SOURCE_BYTES - *read).min(MAX_SOURCE_BYTES);
    if bytes > limit {
        return Err("Source file exceeds the debugger's size limit.".into());
    }
    *read += bytes;
    Ok(text())
}

fn absolute(path: &str) -> bool {
    path.starts_with(['/', '\\'])
        || matches!(path.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic())
}

fn join(base: &str, path: &str) -> String {
    if base.is_empty() || base == "." || absolute(path) {
        return path.to_string();
    }
    format!("{}/{path}", base.trim_end_matches(['/', '\\']))
}

fn source_path(
    name: DwarfReader<'_>,
    directory: Option<DwarfReader<'_>>,
    comp_dir: Option<DwarfReader<'_>>,
) -> Result<(String, Option<String>), String> {
    let name = name.to_string().map_err(message)?;
    let dir = directory
        .map(|dir| dir.to_string())
        .transpose()
        .map_err(message)?
        .unwrap_or("");
    let comp = comp_dir
        .map(|dir| dir.to_string())
        .transpose()
        .map_err(message)?
        .unwrap_or("");
    if name.is_empty() || name.len() + dir.len() + comp.len() > MAX_PATH {
        return Err("invalid or oversized DWARF source path".into());
    }
    let from_dir = join(if dir == comp { "" } else { dir }, name);
    let path = join(comp, &from_dir);
    let comp_dir = (!comp.is_empty()).then(|| comp.to_string());
    Ok((path, comp_dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_that_began_before_the_window_has_no_start_in_it() {
        let mut linked = SourceLines::linear();
        linked.add_listing_row("a.c", 7, 0x1ffc, 8).unwrap();
        linked.add_listing_row("a.c", 9, 0x2004, 4).unwrap();
        let mut table = SourceLines::linear();
        table.append(linked).unwrap();
        let mut left = Budget { rows: 8, bytes: 64 };
        let mut copy = SourceLines::linear();
        table
            .copy_window(0x2000..0x3000, 0x2000, &[], &mut copy, &mut left)
            .unwrap();
        let mut window = SourceLines::linear();
        window.append(copy).unwrap();
        assert_eq!(window.line_for(0x2000), Some(("a.c", 7)));
        assert!(window.pcs_for("a.c", 7).is_empty());
        assert!(window.starts().eq([(0x2004, "a.c", 9)]));
    }

    #[test]
    fn a_window_keeps_the_rows_that_share_an_address() {
        let mut linked = SourceLines::linear();
        for (line, address, len) in [(10, 0x2000, 0), (11, 0x2000, 2), (12, 0x3000, 0)] {
            linked.add_listing_row("a.c", line, address, len).unwrap();
        }
        let mut table = SourceLines::linear();
        table.append(linked).unwrap();
        let mut left = Budget { rows: 2, bytes: 3 };
        let mut copy = SourceLines::linear();
        let empty = table.empty_rows();
        table
            .copy_window(0x2000..0x3000, 0x6000, &empty, &mut copy, &mut left)
            .unwrap();
        assert_eq!((left.rows, left.bytes), (0, 0));
        assert_eq!(copy.pcs_for("a.c", 10), [0x6000]);
        assert_eq!(copy.pcs_for("a.c", 11), [0x6000]);
        assert!(copy.pcs_for("a.c", 12).is_empty());
        assert_eq!(copy.line_for(0x6000), Some(("a.c", 11)));
    }

    #[test]
    fn discarded_sequences_never_produce_source_breakpoint_addresses() {
        let mut lines = SourceLines::default();
        let file = lines.file_id("test.c", None).unwrap();
        for start in [0_u64, 0xffff_fffe, 0xffff_ffff, u64::MAX - 1, u64::MAX] {
            lines
                .finish_sequence(&[(start, Some((file, 1)))], start.saturating_add(1), &Some)
                .unwrap();
        }
        assert!(lines.spans.is_empty());
        assert!(lines.pcs_for("test.c", 1).is_empty());
    }
}
