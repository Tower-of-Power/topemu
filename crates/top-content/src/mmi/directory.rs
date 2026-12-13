// SPDX-License-Identifier: MPL-2.0
//! Bound ZIP directory and footer reads before handing them to the ZIP library.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;

use crate::disc::METADATA_CAP;

pub(super) struct Directory {
    pub span: Range<u64>,
    pub count: usize,
    footer_at: u64,
}

impl Directory {
    pub fn read(mut file: &File, len: u64) -> io::Result<Self> {
        const FOOTER: usize = 22;
        let tail_len = len.min(FOOTER as u64 + u64::from(u16::MAX));
        let tail_start = len - tail_len;
        let mut tail = vec![0; usize::try_from(tail_len).map_err(io::Error::other)?];
        file.seek(SeekFrom::Start(tail_start))?;
        file.read_exact(&mut tail)?;
        let mut last_error = None;
        for (offset, footer) in tail.windows(FOOTER).enumerate().rev() {
            if !footer.starts_with(b"PK\x05\x06") {
                continue;
            }
            if offset + FOOTER + usize::from(le16(footer, 20)) != tail.len() {
                last_error
                    .get_or_insert_with(|| invalid("ZIP footer or comment does not end at EOF"));
                continue;
            }
            match Self::from_footer(file, footer, tail_start + offset as u64) {
                Ok(directory) => return Ok(directory),
                Err(error) => {
                    last_error.get_or_insert(error);
                }
            }
        }
        Err(last_error.unwrap_or_else(|| invalid("missing ZIP directory footer")))
    }

    fn from_footer(file: &File, footer: &[u8], footer_at: u64) -> io::Result<Self> {
        let count = le16(footer, 10);
        if footer[4..8] != [0; 4] || le16(footer, 8) != count {
            return Err(invalid("multi-disk ZIP is unsupported"));
        }
        let size = le32(footer, 12);
        let central_at = le32(footer, 16);
        let has_locator = if let Some(locator_at) = footer_at.checked_sub(20) {
            read_fixed::<4>(file, locator_at)? == *b"PK\x06\x07"
        } else {
            false
        };
        let mut directory =
            if has_locator || count == u16::MAX || size == u32::MAX || central_at == u32::MAX {
                let directory = Self::read_zip64(file, footer_at)?;
                if (count != u16::MAX && usize::from(count) != directory.count)
                    || (size != u32::MAX
                        && u64::from(size) != directory.span.end - directory.span.start)
                    || (central_at != u32::MAX && u64::from(central_at) != directory.span.start)
                {
                    return Err(invalid("ZIP64 directory disagrees with the legacy footer"));
                }
                directory
            } else {
                Self::new(
                    u64::from(central_at),
                    u64::from(size),
                    u64::from(count),
                    footer_at,
                )?
            };
        directory.footer_at = footer_at;
        let mut offset = directory.span.start;
        for _ in 0..directory.count {
            offset = directory.entry_end(file, offset)?;
        }
        directory.check_end(file, offset)?;
        Ok(directory)
    }

    /// Let the ZIP library see the selected footer and ignore its comment.
    /// A later signature inside the comment may otherwise select another footer.
    pub fn zip_reader<'a>(&self, file: &'a File) -> ZipReader<'a> {
        ZipReader {
            file,
            comment_length_at: self.footer_at + 20,
            position: 0,
        }
    }

    fn read_zip64(file: &File, footer_at: u64) -> io::Result<Self> {
        let locator_at = footer_at
            .checked_sub(20)
            .ok_or_else(|| invalid("missing ZIP64 locator"))?;
        let locator = read_fixed::<20>(file, locator_at)?;
        let record_at = le64(&locator, 8)?;
        if !locator.starts_with(b"PK\x06\x07")
            || le32(&locator, 4) != 0
            || le32(&locator, 16) != 1
            || locator_at
                .checked_sub(record_at)
                .is_none_or(|length| length < 56)
        {
            return Err(invalid("invalid ZIP64 locator bounds or disk"));
        }
        let header = read_fixed::<56>(file, record_at)?;
        let size = le64(&header, 4)?;
        if !header.starts_with(b"PK\x06\x06")
            || header[16..24] != [0; 8]
            || !(44..=METADATA_CAP).contains(&size)
            || record_at.checked_add(12 + size) != Some(locator_at)
        {
            return Err(invalid("invalid ZIP64 footer bounds or disk"));
        }
        let count = le64(&header, 32)?;
        if count != le64(&header, 24)? {
            return Err(invalid("inconsistent ZIP64 entry counts"));
        }
        Self::new(le64(&header, 48)?, le64(&header, 40)?, count, record_at)
    }

    fn new(start: u64, size: u64, count: u64, footer: u64) -> io::Result<Self> {
        if size > METADATA_CAP {
            return Err(invalid("ZIP central directory exceeds the metadata limit"));
        }
        let end = start
            .checked_add(size)
            .filter(|end| *end <= footer)
            .ok_or_else(|| invalid("ZIP directory exceeds file bounds"))?;
        if size == 0 && start != footer {
            return Err(invalid("empty ZIP directory must start at its footer"));
        }
        if count > size / 46 || count > METADATA_CAP / 256 {
            return Err(invalid(
                "ZIP entry count exceeds directory or metadata bounds",
            ));
        }
        Ok(Self {
            span: start..end,
            count: usize::try_from(count).map_err(io::Error::other)?,
            footer_at: footer,
        })
    }

    pub fn entry_end(&self, file: &File, offset: u64) -> io::Result<u64> {
        let fixed_end = offset
            .checked_add(46)
            .filter(|end| *end <= self.span.end)
            .ok_or_else(|| invalid("ZIP directory entry exceeds directory bounds"))?;
        let header = read_fixed::<46>(file, offset)?;
        if !header.starts_with(b"PK\x01\x02") {
            return Err(invalid("missing ZIP central directory entry"));
        }
        let variable = [28, 30, 32]
            .into_iter()
            .map(|at| u64::from(le16(&header, at)))
            .sum::<u64>();
        fixed_end
            .checked_add(variable)
            .filter(|end| *end <= self.span.end)
            .ok_or_else(|| invalid("ZIP directory entry exceeds directory bounds"))
    }

    pub fn check_end(&self, file: &File, offset: u64) -> io::Result<()> {
        if offset == self.span.end {
            return Ok(());
        }
        if self.span.end - offset >= 6 {
            let [p, k, tag, sig, low, high] = read_fixed::<6>(file, offset)?;
            if [p, k, tag, sig] == *b"PK\x05\x05"
                && self.span.end - offset == 6 + u64::from(u16::from_le_bytes([low, high]))
            {
                return Ok(());
            }
        }
        Err(invalid("ZIP directory size disagrees with its entries"))
    }
}

pub(super) struct ZipReader<'a> {
    file: &'a File,
    comment_length_at: u64,
    position: u64,
}

impl Read for ZipReader<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let available = (self.comment_length_at + 2).saturating_sub(self.position);
        let read = bytes
            .len()
            .min(usize::try_from(available).unwrap_or(usize::MAX));
        let original = self
            .comment_length_at
            .saturating_sub(self.position)
            .min(read as u64);
        let original = usize::try_from(original).map_err(io::Error::other)?;
        if original != 0 {
            self.file.seek(SeekFrom::Start(self.position))?;
            self.file.read_exact(&mut bytes[..original])?;
        }
        bytes[original..read].fill(0);
        self.position += read as u64;
        Ok(read)
    }
}

impl Seek for ZipReader<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.position = match position {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(offset) => (self.comment_length_at + 2).checked_add_signed(offset),
            SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
        }
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.position)
    }
}

fn read_fixed<const N: usize>(mut file: &File, offset: u64) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn le16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn le32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn le64(bytes: &[u8], offset: usize) -> io::Result<u64> {
    Ok(u64::from_le_bytes(
        bytes[offset..offset + 8]
            .try_into()
            .map_err(io::Error::other)?,
    ))
}

fn invalid(detail: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, detail)
}
