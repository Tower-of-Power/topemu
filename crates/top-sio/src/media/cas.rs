// SPDX-License-Identifier: MPL-2.0
//! Immutable CAS playback samples (media header, CAS quirks 21–26).
//!
//! Gaps and FSK pulses are constant-level spans. Data spans retain their
//! bytes and baud rate, including across contiguous equal-rate chunks. PWM
//! runs keep their widths instead of one span per pulse. Every form exposes
//! the same 56-cycle sample stream. The leader and trailer follow U-3345 and
//! the unstated PWM details U-3348. The format map and source citations are
//! in the parent header.

use alloc::{sync::Arc, vec::Vec};

use super::MediaError;

const RATE_NUM: u64 = 3_579_545;
const RATE_DEN: u64 = 112;
const MAX_SAMPLES: u64 = (1 << 29) - 1;

/// Times inside a PWM chunk are in units of half a sample at its rate,
/// counted from the sample `origin` where its pulses start. `first` is the
/// level of the first half of a pulse.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Pwm {
    rate: u16,
    origin: u64,
    first: bool,
}

impl Pwm {
    /// Tape samples from `origin` to the edge at `units`, rounded.
    fn samples(self, units: u64) -> u64 {
        let half = RATE_DEN * u64::from(self.rate);
        (units * RATE_NUM + half) / (2 * half)
    }

    /// The last unit whose edge is at or before tape sample `position`.
    fn units(self, position: u64) -> u64 {
        let half = RATE_DEN * u64::from(self.rate);
        ((2 * (position - self.origin) + 1) * half - 1) / RATE_NUM
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Signal {
    Level(bool),
    Data {
        baud: u16,
        bytes: Vec<u8>,
    },
    /// Equal pulses of one `pwmc` record, `half` units in each half.
    Square {
        pwm: Pwm,
        start: u64,
        half: u64,
    },
    /// The half-pulses of a `pwml` chunk, by the unit each one ends.
    Halves {
        pwm: Pwm,
        ends: Vec<u64>,
    },
    /// The bytes of a `pwmd` chunk, one pulse a bit, by the unit each byte
    /// ends.
    Bits {
        pwm: Pwm,
        widths: [u8; 2],
        msb_first: bool,
        bytes: Vec<u8>,
        ends: Vec<u64>,
    },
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
    /// zero baud, a chunk of the wrong length or a bad PWM parameter.
    /// Returns `TooLarge` if the tape exceeds the CAS sample limit.
    pub fn parse(bytes: &[u8]) -> Result<Self, MediaError> {
        if !bytes.starts_with(b"FUJI") {
            return Err(MediaError::Unrecognised);
        }
        let mut rest = bytes;
        let mut baud = 600;
        let mut leader = true;
        let mut tape = Track::default();
        let mut format = PwmFormat::default();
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
                b"pwms" => format = PwmFormat::parse(aux, payload)?,
                b"pwmc" => {
                    if payload.len() % 3 != 0 {
                        return Err(MediaError::BadChunkLength);
                    }
                    tape.level(gap_samples(aux), true)?;
                    tape.squares(format, payload)?;
                }
                b"pwml" => {
                    if payload.len() % 2 != 0 {
                        return Err(MediaError::BadChunkLength);
                    }
                    leader = false;
                    tape.level(gap_samples(aux), true)?;
                    tape.halves(format, payload)?;
                }
                b"pwmd" => {
                    let widths = aux.to_le_bytes();
                    if widths.contains(&0) {
                        return Err(MediaError::BadPwmParameter);
                    }
                    tape.bits(format, widths, payload)?;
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
            Signal::Square { pwm, start, half } => {
                pwm.first ^ ((pwm.units(position) - start) / half % 2 == 1)
            }
            Signal::Halves { pwm, ends } => {
                let units = pwm.units(position);
                pwm.first ^ (ends.partition_point(|&end| end <= units) % 2 == 1)
            }
            Signal::Bits {
                pwm,
                widths,
                msb_first,
                bytes,
                ends,
            } => {
                let mut units = pwm.units(position);
                let index = ends.partition_point(|&end| end <= units);
                units -= index.checked_sub(1).map_or(0, |before| ends[before]);
                let byte = bytes.get(index).copied().unwrap_or(0);
                for bit in 0..8 {
                    let shift = if *msb_first { 7 - bit } else { bit };
                    let half = u64::from(widths[usize::from((byte >> shift) & 1)]);
                    if units < 2 * half {
                        return pwm.first ^ (units >= half);
                    }
                    units -= 2 * half;
                }
                true
            }
        }
    }
}

fn gap_samples(ms: u16) -> u64 {
    (u64::from(ms) * RATE_NUM + 56_000) / 112_000
}

/// What the last `pwms` chunk set (U-3348 before any).
#[derive(Clone, Copy)]
struct PwmFormat {
    rate: u16,
    first: bool,
    msb_first: bool,
}

impl Default for PwmFormat {
    fn default() -> Self {
        Self {
            rate: 2000,
            first: false,
            msb_first: false,
        }
    }
}

impl PwmFormat {
    fn parse(aux: u16, payload: &[u8]) -> Result<Self, MediaError> {
        let &[low, high] = payload else {
            return Err(MediaError::BadChunkLength);
        };
        let rate = u16::from_le_bytes([low, high]);
        let first = match aux & 3 {
            1 => false,
            2 => true,
            _ => return Err(MediaError::BadPwmParameter),
        };
        if rate == 0 {
            return Err(MediaError::BadPwmParameter);
        }
        Ok(Self {
            rate,
            first,
            msb_first: aux & 4 != 0,
        })
    }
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

    fn pwm(&self, format: PwmFormat) -> Pwm {
        Pwm {
            rate: format.rate,
            origin: self.end,
            first: format.first,
        }
    }

    /// Ends the PWM chunk that started at `pwm.origin` after `units`.
    fn finish_pwm(&mut self, pwm: Pwm, units: u64) -> Result<(), MediaError> {
        self.end = pwm
            .origin
            .checked_add(pwm.samples(units))
            .ok_or(MediaError::TooLarge)?;
        Ok(())
    }

    fn squares(&mut self, format: PwmFormat, records: &[u8]) -> Result<(), MediaError> {
        let pwm = self.pwm(format);
        let mut units = 0;
        for record in records.chunks_exact(3) {
            let half = u64::from(record[0]);
            let count = u64::from(u16::from_le_bytes([record[1], record[2]]));
            let next = units + 2 * half * count;
            if pwm.samples(next) > pwm.samples(units) {
                self.spans.push(Span {
                    start: pwm.origin + pwm.samples(units),
                    signal: Signal::Square {
                        pwm,
                        start: units,
                        half,
                    },
                });
            }
            units = next;
        }
        self.finish_pwm(pwm, units)
    }

    fn halves(&mut self, format: PwmFormat, widths: &[u8]) -> Result<(), MediaError> {
        let pwm = self.pwm(format);
        let mut units = 0;
        let ends: Vec<u64> = widths
            .chunks_exact(2)
            .map(|width| {
                units += 2 * u64::from(u16::from_le_bytes([width[0], width[1]]));
                units
            })
            .collect();
        if pwm.samples(units) != 0 {
            self.spans.push(Span {
                start: pwm.origin,
                signal: Signal::Halves { pwm, ends },
            });
        }
        self.finish_pwm(pwm, units)
    }

    fn bits(&mut self, format: PwmFormat, widths: [u8; 2], bytes: &[u8]) -> Result<(), MediaError> {
        let pwm = self.pwm(format);
        let mut units = 0;
        let ends: Vec<u64> = bytes
            .iter()
            .map(|byte| {
                let ones = u64::from(byte.count_ones());
                units += 2 * (ones * u64::from(widths[1]) + (8 - ones) * u64::from(widths[0]));
                units
            })
            .collect();
        if pwm.samples(units) != 0 {
            self.spans.push(Span {
                start: pwm.origin,
                signal: Signal::Bits {
                    pwm,
                    widths,
                    msb_first: format.msb_first,
                    bytes: bytes.to_vec(),
                    ends,
                },
            });
        }
        self.finish_pwm(pwm, units)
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

    /// Run lengths of the levels from `start` to `end`.
    fn runs(tape: &TapeImage, start: u64, end: u64) -> Vec<(bool, u64)> {
        let mut runs: Vec<(bool, u64)> = Vec::new();
        for level in (start..end).map(|p| tape.level(p)) {
            match runs.last_mut() {
                Some((last, length)) if *last == level => *length += 1,
                _ => runs.push((level, 1)),
            }
        }
        runs
    }

    #[test]
    fn pwm_pulses_keep_their_widths_edge_and_bit_order() {
        // At 31,960 Hz a PWM sample is just under one tape sample.
        let mut file = b"FUJI\x00\x00\x00\x00".to_vec();
        chunk(&mut file, *b"pwms", 1, &31_960_u16.to_le_bytes());
        chunk(&mut file, *b"pwmc", 0, &[10, 2, 0]);
        let tape = TapeImage::parse(&file).unwrap();
        assert_eq!(
            runs(&tape, 0, 40),
            [(false, 10), (true, 10), (false, 10), (true, 10)]
        );

        // Falling edge, most significant bit first: one long and seven short.
        let mut file = b"FUJI\x00\x00\x00\x00".to_vec();
        chunk(&mut file, *b"pwms", 6, &31_960_u16.to_le_bytes());
        chunk(&mut file, *b"pwmd", 0x0804, &[0x80]);
        let tape = TapeImage::parse(&file).unwrap();
        assert_eq!(
            runs(&tape, 0, 24)[..4],
            [(true, 8), (false, 8), (true, 4), (false, 4)]
        );
        assert_eq!(tape.samples(), 72 + 63_920);

        let mut file = b"FUJI\x00\x00\x00\x00".to_vec();
        chunk(&mut file, *b"pwms", 2, &31_960_u16.to_le_bytes());
        chunk(&mut file, *b"pwml", 0, &[3, 0, 5, 0, 7, 0]);
        let tape = TapeImage::parse(&file).unwrap();
        assert_eq!(runs(&tape, 0, 15), [(true, 3), (false, 5), (true, 7)]);
    }

    #[test]
    fn malformed_cas() {
        assert_eq!(TapeImage::parse(b"data"), Err(MediaError::Unrecognised));
        for (id, aux, payload, error) in [
            (b"fsk ", 0, &b"x"[..], MediaError::BadChunkLength),
            (b"baud", 0, &b""[..], MediaError::BadBaudRate),
            (b"\x00est", 0, &b""[..], MediaError::BadChunkId),
            (b"pwms", 1, &b"\xd0"[..], MediaError::BadChunkLength),
            (b"pwms", 3, &b"\xd0\x07"[..], MediaError::BadPwmParameter),
            (b"pwms", 1, &b"\x00\x00"[..], MediaError::BadPwmParameter),
            (b"pwmc", 0, &b"\x01\x01"[..], MediaError::BadChunkLength),
            (b"pwml", 0, &b"\x01"[..], MediaError::BadChunkLength),
            (b"pwmd", 0x0100, &b"\x01"[..], MediaError::BadPwmParameter),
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
