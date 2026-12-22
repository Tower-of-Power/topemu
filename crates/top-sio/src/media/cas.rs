// SPDX-License-Identifier: MPL-2.0
//! Immutable CAS playback samples (media header, CAS quirks 21–26).
//!
//! Gaps and FSK pulses are constant-level spans. Data spans retain their
//! bytes and baud rate, including across contiguous equal-rate chunks.
//! Both representations expose the same 56-cycle sample stream. The
//! leader and trailer follow U-3345. PWM decoding is reserved for #1836
//! (quirk 27). The format map and source citations are in the parent header.

use alloc::{sync::Arc, vec::Vec};

use super::MediaError;

const RATE_NUM: u64 = 3_579_545;
const RATE_DEN: u64 = 112;
const MAX_SAMPLES: u64 = (1 << 29) - 1;

#[derive(Clone, Debug, Eq, PartialEq)]
enum Signal {
    Level(bool),
    Data { baud: u16, bytes: Vec<u8> },
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Span {
    start: u64,
    signal: Signal,
}

/// A parsed CAS data track. Clones share the immutable spans.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TapeImage {
    spans: Arc<[Span]>,
    samples: u64,
}

impl TapeImage {
    /// Parses an immutable CAS image. Unknown printable chunks are skipped.
    ///
    /// # Errors
    /// Rejects a missing signature, truncated payload, invalid chunk ID,
    /// zero baud or odd FSK payload length. A complete PWM chunk returns
    /// `UnsupportedPwm` without interpreting its parameters.
    /// Returns `TooLarge` if the tape exceeds the CAS sample limit.
    pub fn parse(bytes: &[u8]) -> Result<Self, MediaError> {
        if !bytes.starts_with(b"FUJI") {
            return Err(MediaError::Unrecognised);
        }
        let mut rest = bytes;
        let mut baud = 600;
        let mut leader = true;
        let mut tape = Track::default();
        while let Some((header, after_header)) = rest.split_first_chunk::<8>() {
            let id = [header[0], header[1], header[2], header[3]];
            if !id.iter().all(|byte| (0x20..=0x7f).contains(byte)) {
                return Err(MediaError::BadChunkId);
            }
            let len = usize::from(u16::from_le_bytes([header[4], header[5]]));
            let aux = u16::from_le_bytes([header[6], header[7]]);
            let (payload, tail) = after_header
                .split_at_checked(len)
                .ok_or(MediaError::Truncated)?;
            rest = tail;
            match &id {
                b"baud" => {
                    if aux == 0 {
                        return Err(MediaError::BadBaudRate);
                    }
                    baud = aux;
                }
                b"data" => {
                    let gap = if leader { aux.max(10_000) } else { aux };
                    leader = false;
                    tape.level(gap_samples(gap), true)?;
                    tape.data(baud, payload)?;
                }
                b"fsk " => {
                    if payload.len() % 2 != 0 {
                        return Err(MediaError::BadChunkLength);
                    }
                    leader = false;
                    tape.level(gap_samples(aux), true)?;
                    let mut units = 0;
                    let mut previous = 0;
                    let mut mark = false;
                    for duration in payload.chunks_exact(2) {
                        units += u64::from(u16::from_le_bytes([duration[0], duration[1]]));
                        let end = (units * RATE_NUM + 560_000) / 1_120_000;
                        tape.level(end - previous, mark)?;
                        previous = end;
                        mark = !mark;
                    }
                }
                b"pwms" | b"pwmc" | b"pwml" | b"pwmd" => {
                    return Err(MediaError::UnsupportedPwm(id));
                }
                _ => {}
            }
        }
        tape.level(gap_samples(2000), true)?;
        if tape.end > MAX_SAMPLES {
            return Err(MediaError::TooLarge);
        }
        Ok(Self {
            spans: tape.spans.into(),
            samples: tape.end,
        })
    }

    /// The length of the data track in 56-cycle samples.
    #[must_use]
    pub const fn samples(&self) -> u64 {
        self.samples
    }

    /// The logical level at this sample. The region beyond the tape is mark.
    #[must_use]
    pub fn level(&self, position: u64) -> bool {
        if position >= self.samples {
            return true;
        }
        let index = self.spans.partition_point(|span| span.start <= position);
        let span = &self.spans[index - 1];
        match &span.signal {
            Signal::Level(mark) => *mark,
            Signal::Data { baud, bytes } => {
                let bit =
                    u128::from(position - span.start) * u128::from(RATE_DEN) * u128::from(*baud)
                        / u128::from(RATE_NUM);
                let frame_bit = bit % 10;
                match frame_bit {
                    0 => false,
                    9 => true,
                    _ => usize::try_from(bit / 10)
                        .ok()
                        .and_then(|index| bytes.get(index))
                        .is_some_and(|byte| byte & (1 << (frame_bit - 1)) != 0),
                }
            }
        }
    }
}

fn gap_samples(ms: u16) -> u64 {
    (u64::from(ms) * RATE_NUM + 56_000) / 112_000
}

#[derive(Default)]
struct Track {
    spans: Vec<Span>,
    end: u64,
}

impl Track {
    fn level(&mut self, len: u64, mark: bool) -> Result<(), MediaError> {
        if len != 0 {
            if !self
                .spans
                .last()
                .is_some_and(|span| span.signal == Signal::Level(mark))
            {
                self.spans.push(Span {
                    start: self.end,
                    signal: Signal::Level(mark),
                });
            }
            self.end = self.end.checked_add(len).ok_or(MediaError::TooLarge)?;
        }
        Ok(())
    }

    fn data(&mut self, baud: u16, payload: &[u8]) -> Result<(), MediaError> {
        if payload.is_empty() {
            return Ok(());
        }
        let (start, bytes) = match self.spans.last_mut() {
            Some(Span {
                start,
                signal: Signal::Data { baud: rate, bytes },
            }) if *rate == baud => {
                bytes.extend_from_slice(payload);
                (*start, bytes.len())
            }
            _ => {
                self.spans.push(Span {
                    start: self.end,
                    signal: Signal::Data {
                        baud,
                        bytes: payload.to_vec(),
                    },
                });
                (self.end, payload.len())
            }
        };
        let duration =
            bytes as u128 * 10 * u128::from(RATE_NUM) / (u128::from(RATE_DEN) * u128::from(baud));
        let duration = u64::try_from(duration).map_err(|_| MediaError::TooLarge)?;
        self.end = start.checked_add(duration).ok_or(MediaError::TooLarge)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    fn chunk(file: &mut Vec<u8>, id: [u8; 4], aux: u16, bytes: &[u8]) {
        file.extend(id);
        file.extend(u16::try_from(bytes.len()).unwrap().to_le_bytes());
        file.extend(aux.to_le_bytes());
        file.extend(bytes);
    }

    #[test]
    fn baud_data_leader_and_continuous_framing() {
        let mut file = b"FUJI\x00\x00\x00\x00".to_vec();
        chunk(&mut file, *b"data", 0, &[0x01]);
        chunk(&mut file, *b"baud", 1200, b"ignored");
        chunk(&mut file, *b"data", 1, &[0xff]);
        chunk(&mut file, *b"INFO", 0, b"ignored");
        chunk(&mut file, *b"data", 0, &[0x00]);
        file.extend(b"tail");
        let tape = TapeImage::parse(&file).unwrap();
        let data = 319_602;
        let faster = data + 532 + 32;
        assert_eq!(tape.samples(), faster + 532 + 63_920);
        for (start, end, mark) in [
            (0, data, true),
            (data, data + 54, false),
            (data + 54, data + 107, true),
            (data + 107, data + 480, false),
            (data + 480, faster, true),
            (faster, faster + 27, false),
            (faster + 27, faster + 267, true),
            (faster + 267, faster + 507, false),
            (faster + 507, tape.samples() + 1, true),
        ] {
            assert!(
                (start..end).all(|p| tape.level(p) == mark),
                "{start}..{end}"
            );
        }
    }

    #[test]
    fn fsk_edges_round_cumulatively_and_zero_merges() {
        let mut file = b"FUJI\x00\x00\x00\x00".to_vec();
        chunk(&mut file, *b"fsk ", 1, &[2, 0, 0, 0, 2, 0, 2, 0]);
        chunk(&mut file, *b"data", 0, &[0xff]);
        let tape = TapeImage::parse(&file).unwrap();
        assert_eq!(tape.samples(), 32 + 19 + 532 + 63_920);
        assert!(tape.level(31));
        assert!((32..45).all(|p| !tape.level(p)));
        assert!((45..51).all(|p| tape.level(p)));
        assert!(!tape.level(51));
    }

    #[test]
    fn malformed_and_unsupported_cas() {
        assert_eq!(TapeImage::parse(b"data"), Err(MediaError::Unrecognised));
        for (id, aux, payload, error) in [
            (b"fsk ", 0, &b"x"[..], MediaError::BadChunkLength),
            (b"baud", 0, &b""[..], MediaError::BadBaudRate),
            (b"\x00est", 0, &b""[..], MediaError::BadChunkId),
            (
                b"pwms",
                1,
                &b"\xd0\x07"[..],
                MediaError::UnsupportedPwm(*b"pwms"),
            ),
            (
                b"pwmc",
                1,
                &b"\x01\x01\x00"[..],
                MediaError::UnsupportedPwm(*b"pwmc"),
            ),
            (
                b"pwml",
                1,
                &b"\x01\x00"[..],
                MediaError::UnsupportedPwm(*b"pwml"),
            ),
            (
                b"pwmd",
                0x0101,
                &b"\x01"[..],
                MediaError::UnsupportedPwm(*b"pwmd"),
            ),
        ] {
            let mut file = b"FUJI\x00\x00\x00\x00".to_vec();
            chunk(&mut file, *id, aux, payload);
            assert_eq!(TapeImage::parse(&file), Err(error));
        }
        let mut file = b"FUJI\x01\x00\x00\x00".to_vec();
        assert_eq!(TapeImage::parse(&file), Err(MediaError::Truncated));
        file.push(0);
        chunk(&mut file, *b"baud", 1, &[]);
        chunk(&mut file, *b"data", 0, &vec![0; 2000]);
        assert_eq!(TapeImage::parse(&file), Err(MediaError::TooLarge));
    }
}
