// SPDX-License-Identifier: MPL-2.0
use super::{Error, Key};
use crate::{Get, Pod, Put, xxh64};
use alloc::vec::Vec;
use core::ops::Range;

pub(super) const HEADER: usize = 23;
pub(super) const OVERHEAD: usize = HEADER + 8;

pub(super) fn take<'a>(src: &mut &'a [u8], n: usize) -> Result<&'a [u8], Error> {
    let (value, rest) = src.split_at_checked(n).ok_or(Error::Malformed)?;
    *src = rest;
    Ok(value)
}

// A short frontend buffer is an ordinary encode error. Never split it at an
// unchecked wire length, even when a caller supplies a custom Pod.
pub(super) struct Sink<'a> {
    pub bytes: &'a mut [u8],
    pub used: usize,
    pub full: bool,
}
impl Put for Sink<'_> {
    fn put(&mut self, bytes: &[u8]) {
        if let Some(target) = self
            .bytes
            .get_mut(self.used..)
            .and_then(|tail| tail.get_mut(..bytes.len()))
        {
            target.copy_from_slice(bytes);
            self.used += bytes.len();
        } else {
            self.full = true;
        }
    }
}

pub(super) struct Writer<'a> {
    pub sink: Sink<'a>,
    pub count: u32,
}
impl Writer<'_> {
    pub fn chunk(
        &mut self,
        key: Key,
        version: u16,
        layout: u64,
        payload: impl FnOnce(&mut Sink<'_>),
    ) -> Result<(), Error> {
        if key.kind < 0x80 {
            super::locked(key, version, layout)?;
        }
        let start = self.sink.used;
        self.sink.put(&key.tag);
        self.sink.put(&key.path);
        self.sink.put(&[key.kind]);
        version.put(&mut self.sink);
        layout.put(&mut self.sink);
        let length_at = self.sink.used;
        self.sink.put(&[0; 4]);
        let body = self.sink.used;
        payload(&mut self.sink);
        if self.sink.full {
            return Err(Error::Capacity);
        }
        let len = u32::try_from(self.sink.used - body).map_err(|_| Error::Capacity)?;
        self.sink.bytes[length_at..body].copy_from_slice(&len.to_be_bytes());
        let sum = xxh64(0, &self.sink.bytes[start..self.sink.used]);
        sum.put(&mut self.sink);
        if self.sink.full {
            return Err(Error::Capacity);
        }
        self.count = self.count.checked_add(1).ok_or(Error::Capacity)?;
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct Entry {
    pub key: Key,
    pub version: u16,
    pub layout: u64,
    pub payload: Range<usize>,
    pub seen: bool,
}

pub(super) fn image_len(input: &[u8], mut bytes: &[u8]) -> Result<usize, Error> {
    loop {
        let header = Get::get::<HEADER>(&mut bytes)?;
        let len = u32::from_be_bytes(header[19..].try_into().expect("chunk length field"));
        let len = usize::try_from(len).map_err(|_| Error::Malformed)?;
        // Take the payload and checksum separately, even on a 32-bit host.
        // A maximum wire length plus the frame overhead may overflow usize.
        take(&mut bytes, len)?;
        take(&mut bytes, 8)?;
        if header.starts_with(b"END ") {
            return Ok(input.len() - bytes.len());
        }
    }
}

pub(super) fn directory(
    input: &[u8],
    mut bytes: &[u8],
    entries: &mut Vec<Entry>,
) -> Result<(), Error> {
    entries.clear();
    loop {
        let framed = bytes;
        let key = Key {
            tag: Get::get(&mut bytes)?,
            path: Get::get(&mut bytes)?,
            kind: Get::get::<1>(&mut bytes)?[0],
        };
        let version = u16::from_be_bytes(Get::get(&mut bytes)?);
        let layout = u64::from_be_bytes(Get::get(&mut bytes)?);
        let len = u32::from_be_bytes(Get::get(&mut bytes)?) as usize;
        let offset = input.len() - bytes.len();
        let payload = take(&mut bytes, len)?;
        let sum = xxh64(0, &framed[..framed.len() - bytes.len()]);
        if sum != u64::from_be_bytes(Get::get(&mut bytes)?) {
            return Err(Error::Checksum(key));
        }
        if key.tag == *b"END " {
            if key != super::END
                || version != 1
                || layout != super::end_layout()
                || !bytes.is_empty()
                || u32::try_from(entries.len())
                    .map_err(|_| Error::Capacity)?
                    .to_be_bytes()
                    != payload
            {
                return Err(Error::Malformed);
            }
            break;
        }
        if entries.is_empty() && key != super::IDENTITY {
            return Err(Error::Missing(super::IDENTITY));
        }
        if entries.len() == entries.capacity() {
            return Err(Error::Capacity);
        }
        entries.push(Entry {
            key,
            version,
            layout,
            payload: offset..offset + len,
            seen: false,
        });
    }
    entries.sort_unstable_by_key(|entry| entry.key);
    if let Some(pair) = entries.windows(2).find(|pair| pair[0].key == pair[1].key) {
        return Err(Error::Duplicate(pair[0].key));
    }
    Ok(())
}
