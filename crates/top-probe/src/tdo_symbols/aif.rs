// SPDX-License-Identifier: MPL-2.0

use alloc::{sync::Arc, vec::Vec};

use super::{ADDRESS_LIMIT, MAX_RECORDS, ParseResult, Parsed, SourceLine, normalize_path};

const AIF_HEADER: usize = 0x80;
const ASD_HEADER: usize = 36;

#[derive(Clone, Copy)]
enum Endian {
    Big,
    Little,
}

impl Endian {
    fn half(self, bytes: &[u8], offset: usize) -> Option<u16> {
        let value = bytes.get(offset..)?.get(..2)?.try_into().ok()?;
        Some(match self {
            Self::Big => u16::from_be_bytes(value),
            Self::Little => u16::from_le_bytes(value),
        })
    }

    fn word(self, bytes: &[u8], offset: usize) -> Option<u32> {
        let value = bytes.get(offset..)?.get(..4)?.try_into().ok()?;
        Some(match self {
            Self::Big => u32::from_be_bytes(value),
            Self::Little => u32::from_le_bytes(value),
        })
    }

    fn size(self, bytes: &[u8], offset: usize) -> Option<usize> {
        usize::try_from(self.word(bytes, offset)?).ok()
    }
}

pub(super) fn parse_image(bytes: &[u8]) -> ParseResult<Parsed> {
    let endian = match Endian::Big.word(bytes, 0) {
        Some(0xe1a0_0000) => Endian::Big,
        Some(0x0000_a0e1) => Endian::Little,
        _ => return Err("unrecognized or compressed AIF header".into()),
    };
    let debug = image_debug_area(bytes, endian).ok_or("invalid or truncated AIF debug area")?;
    if debug.is_empty() {
        return Err("AIF contains no debug data".into());
    }
    parse_debug(debug, endian)
}

fn image_debug_area(bytes: &[u8], endian: Endian) -> Option<&[u8]> {
    let header = bytes.get(..AIF_HEADER)?;
    if endian.word(header, 0x38)? != 0 {
        return None;
    }
    let entry = endian.word(header, 0x0c)?;
    let ro = endian.size(header, 0x14)?;
    let rw = endian.size(header, 0x18)?;
    let size = endian.size(header, 0x1c)?;
    let kind = endian.word(header, 0x24)?;
    if (ro | rw | size) % 4 != 0 || kind > 3 || (kind == 0) != (size == 0) {
        return None;
    }
    let base = match entry {
        0xeb00_0000..=0xebff_ffff if ro >= AIF_HEADER => ro,
        0..=0x0fff_ffff => AIF_HEADER.checked_add(ro)?,
        _ => return None,
    };
    bytes.get(base.checked_add(rw)?..)?.get(..size)
}

fn section_header(bytes: &[u8], endian: Endian) -> Option<usize> {
    let tag = endian.word(bytes, 0)?;
    let header_len = usize::try_from(tag >> 16).ok()?;
    (tag & 0xffff == 1 && header_len >= ASD_HEADER && header_len % 4 == 0).then_some(header_len)
}

fn section_endian(bytes: &[u8]) -> Option<Endian> {
    [Endian::Big, Endian::Little]
        .into_iter()
        .find(|&endian| section_header(bytes, endian).is_some())
}

pub(super) fn is_asd(bytes: &[u8]) -> bool {
    section_endian(bytes).is_some()
}

pub(super) fn parse_sections(bytes: &[u8]) -> ParseResult<Parsed> {
    parse_debug(
        bytes,
        section_endian(bytes).ok_or("missing ASD section header")?,
    )
}

fn parse_debug(mut bytes: &[u8], endian: Endian) -> ParseResult<Parsed> {
    let mut parsed = Parsed::default();
    while !bytes.is_empty() {
        let head_len = section_header(bytes, endian).ok_or("invalid ASD section header")?;
        let section =
            sized_record(bytes, endian, 28, head_len).ok_or("invalid ASD section size")?;
        let [language, flags, _, version] = section
            .get(4..8)
            .and_then(|value| <[u8; 4]>::try_from(value).ok())
            .ok_or("truncated ASD flags")?;
        if language == 0 {
            symbols(&mut parsed, section, head_len, endian)?;
        } else if flags & 1 != 0 {
            if !matches!(version, 2 | 3) {
                return Err("unsupported ASD source line version".into());
            }
            source(&mut parsed.lines, section, version, endian)
                .ok_or("invalid ASD file or line table")?;
        }
        bytes = bytes.get(section.len()..).ok_or("truncated ASD section")?;
    }
    Ok(parsed)
}

fn sized_record(bytes: &[u8], endian: Endian, offset: usize, min: usize) -> Option<&[u8]> {
    let len = endian.size(bytes, offset)?;
    if len < min || len % 4 != 0 {
        return None;
    }
    bytes.get(..len)
}

fn symbols(
    parsed: &mut Parsed,
    section: &[u8],
    head_len: usize,
    endian: Endian,
) -> ParseResult<()> {
    let records = section.get(head_len..).ok_or("truncated ASD header")?;
    let count = endian.size(section, 32).ok_or("missing ASD symbol count")?;
    if count > MAX_RECORDS {
        return Err("too many ASD symbols".into());
    }
    let (entries, strings) = records
        .split_at_checked(count * 8)
        .ok_or("truncated ASD symbols")?;
    let strings = sized_record(strings, endian, 0, 4).ok_or("invalid ASD string table")?;
    for entry in entries.chunks_exact(8) {
        let flags_and_name = endian.word(entry, 0).ok_or("missing ASD symbol flags")?;
        if flags_and_name & 0x0600_0000 == 0 {
            continue;
        }
        let offset =
            usize::try_from(flags_and_name & 0x00ff_ffff).map_err(|_| "invalid ASD name offset")?;
        if offset < 4 {
            return Err("invalid ASD name offset".into());
        }
        let name = string_at(strings, offset).ok_or("invalid ASD symbol name")?;
        let address = endian.word(entry, 4).ok_or("missing ASD symbol address")?;
        parsed.symbol(name, address)?;
    }
    Ok(())
}

fn string_at(bytes: &[u8], offset: usize) -> Option<&str> {
    let tail = bytes.get(offset..)?;
    let end = tail.iter().position(|&byte| byte == 0)?;
    core::str::from_utf8(tail.get(..end)?).ok()
}

fn source(rows: &mut Vec<SourceLine>, section: &[u8], version: u8, endian: Endian) -> Option<()> {
    let offset = endian.size(section, 24)?;
    let info = section.get(offset..)?;
    let tag = endian.word(info, 0)?;
    if tag & 0xffff != 10 {
        return None;
    }
    let len = usize::try_from(tag >> 16).ok()?;
    let mut files = if len == 0 { info } else { info.get(..len)? }.get(4..)?;
    while endian.word(files, 0)? != 0 {
        let file = sized_record(files, endian, 0, 16)?;
        source_file(rows, file, version, endian)?;
        files = files.get(file.len()..)?;
    }
    Some(())
}

fn source_file(rows: &mut Vec<SourceLine>, file: &[u8], version: u8, endian: Endian) -> Option<()> {
    // Skip entry size and date, then the length-prefixed, word-padded filename.
    let len = usize::from(*file.get(8)?);
    let name = core::str::from_utf8(file.get(9..9 + len)?).ok()?;
    let path: Arc<str> = normalize_path(name).into();
    let mut fragments = file.get((9 + len).next_multiple_of(4)..)?;
    let count = endian.size(fragments, 0)?;
    fragments = fragments.get(4..)?;
    for _ in 0..count {
        let fragment = sized_record(fragments, endian, 0, 20)?;
        if !path.is_empty() {
            source_fragment(rows, fragment, &path, version, endian)?;
        }
        fragments = fragments.get(fragment.len()..)?;
    }
    Some(())
}

fn source_fragment(
    rows: &mut Vec<SourceLine>,
    fragment: &[u8],
    path: &Arc<str>,
    version: u8,
    endian: Endian,
) -> Option<()> {
    let mut line = endian.word(fragment, 4)?;
    let last_line = endian.word(fragment, 8)?;
    let mut address = u64::from(endian.word(fragment, 12)?);
    let end = address + u64::from(endian.word(fragment, 16)?);
    if end > ADDRESS_LIMIT {
        return None;
    }
    let mut data = fragment.get(20..)?;
    while address < end {
        let (code_inc, line_inc, size) = line_increment(data, version, endian)?;
        let next = address + u64::from(code_inc);
        if next > end || line > last_line || rows.len() == MAX_RECORDS {
            return None;
        }
        if code_inc != 0 && line != 0 {
            rows.push(SourceLine {
                file: Arc::clone(path),
                line,
                start: u32::try_from(address).ok()?,
                end: next,
                statement: true,
            });
        }
        address = next;
        line = line.checked_add(u32::from(line_inc))?;
        data = data.get(size..)?;
    }
    Some(())
}

fn line_increment(data: &[u8], version: u8, endian: Endian) -> Option<(u16, u16, usize)> {
    let [code, line, ..] = *data else { return None };
    match (code, line, version) {
        (0, 0, _) => Some((endian.half(data, 4)?, endian.half(data, 2)?, 6)),
        (0, 64, 3) => Some((endian.half(data, 4)?, endian.half(data, 2)?, 8)),
        (_, 64..=255, 3) => Some((u16::from(code), 0, 2)),
        _ => Some((u16::from(code), u16::from(line), 2)),
    }
}
