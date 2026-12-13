// SPDX-License-Identifier: MPL-2.0
//! Embedded CUE sheet and streaming BIN generator for the Mega LD digital
//! channel per `crates/top-content/src/mmi/mod.rs` notes 9-11 and `crates/top-content/src/disc/mod.rs`.
//!
//! Supports `MODE1/2352` (full ECMA-130 sync, BCD MSF header, EDC, and RSPC P/Q
//! parity), `MODE1/2048` (cooked), and `AUDIO` (little-endian s16le stereo PCM)
//! in either a single shared 2,352-byte BIN or per-track BIN files.

use std::fmt::Write as _;
use std::io::{self, Write};
use std::sync::OnceLock;

use crate::raw_audio::{AudioPattern, BYTES_PER_AUDIO_SECTOR, PAIRS_PER_SECTOR};

/// Standard initial virtual pregap for Track 1 (2 seconds = 150 sectors).
pub const INITIAL_PREGAP_SECTORS: u32 = 150;

/// Maximum exclusive lead-out absolute frame (`crates/top-content/src/disc/mod.rs` CUE grammar).
pub const MAX_LEAD_OUT_EXCLUSIVE: u32 = 450_000;

/// User payload bytes in one Mode 1 sector.
pub const MODE1_USER_DATA_LEN: usize = 2_048;

/// Raw bytes in one Mode 1 / CD-DA sector.
pub const RAW_SECTOR_LEN: usize = 2_352;

/// Data track sector representation in CUE/BIN.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DataSectorMode {
    /// Raw 2,352-byte Mode 1 sectors with sync, BCD MSF, mode 1, EDC and RSPC ECC.
    #[default]
    Mode1Raw2352,
    /// Cooked 2,048-byte Mode 1 user payloads (must live in its own BINARY FILE
    /// when paired with 2,352-byte audio tracks).
    Mode1Cooked2048,
}

impl DataSectorMode {
    #[must_use]
    const fn cue_token(self) -> &'static str {
        match self {
            Self::Mode1Raw2352 => "MODE1/2352",
            Self::Mode1Cooked2048 => "MODE1/2048",
        }
    }
}

/// Optional CUE `FLAGS` tokens supported by `crates/top-content/src/disc/mod.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrackFlags {
    /// Pre-emphasis flag (`PRE`, valid on audio tracks only).
    pub pre: bool,
    /// Digital copy permitted flag (`DCP`).
    pub dcp: bool,
}

impl TrackFlags {
    fn format_directive(self) -> Option<String> {
        let mut parts = Vec::new();
        if self.pre {
            parts.push("PRE");
        }
        if self.dcp {
            parts.push("DCP");
        }
        if parts.is_empty() {
            None
        } else {
            Some(format!("    FLAGS {}\n", parts.join(" ")))
        }
    }
}

/// Declarative specification of one track in the digital channel.
#[derive(Debug, Clone)]
pub enum DigitalTrackSpec {
    /// Mode 1 data track carrying caller-supplied user payload bytes.
    Data {
        /// `MODE1/2352` or `MODE1/2048`.
        mode: DataSectorMode,
        /// Caller-supplied bytes (zero-padded to a whole number of 2,048-byte sectors).
        payload: Vec<u8>,
        /// Minimum number of program sectors to emit (at least 1).
        min_sectors: u32,
        /// If `true` on Track 1, explicitly writes `PREGAP 00:02:00` (which
        /// yields the same single initial 150-sector virtual gap per `crates/top-content/src/disc/mod.rs`).
        explicit_initial_pregap: bool,
        /// Optional virtual `POSTGAP` sectors after this track.
        postgap_sectors: u32,
        /// Optional `FLAGS` (only `dcp` is valid on data tracks).
        flags: TrackFlags,
    },
    /// Red Book stereo PCM audio track.
    Audio {
        /// Number of program sectors (at/after `INDEX 01`; must be >= 1).
        sectors: u32,
        /// Optional stored pregap (`INDEX 00..INDEX 01`) sectors stored in the BIN.
        stored_pregap_sectors: u32,
        /// Optional virtual `PREGAP` sectors (adds timeline sectors, 0 BIN bytes).
        virtual_pregap_sectors: u32,
        /// Optional virtual `POSTGAP` sectors.
        postgap_sectors: u32,
        /// Optional extra subdivision indices (`02..=99`), as `(index_no, offset_from_index01)`.
        extra_indices: Vec<(u8, u32)>,
        /// Deterministic PCM pattern for this track.
        pattern: AudioPattern,
        /// Optional `FLAGS` (`PRE`, `DCP`).
        flags: TrackFlags,
    },
}

impl DigitalTrackSpec {
    /// Returns the number of program sectors (from `INDEX 01` onward) for this track.
    ///
    /// # Panics
    ///
    /// Panics if a data payload exceeds `u32::MAX` sectors.
    #[must_use]
    pub fn program_sectors(&self) -> u32 {
        match self {
            Self::Data {
                payload,
                min_sectors,
                ..
            } => {
                let from_payload = u32::try_from(payload.len().div_ceil(MODE1_USER_DATA_LEN))
                    .expect("payload sector count fits u32");
                from_payload.max(*min_sectors).max(1)
            }
            Self::Audio { sectors, .. } => (*sectors).max(1),
        }
    }

    #[must_use]
    const fn stored_pregap_sectors(&self) -> u32 {
        match self {
            Self::Data { .. } => 0,
            Self::Audio {
                stored_pregap_sectors,
                ..
            } => *stored_pregap_sectors,
        }
    }

    #[must_use]
    const fn virtual_pregap_sectors(&self, is_track_1: bool) -> u32 {
        match self {
            Self::Data { .. } => {
                if is_track_1 {
                    INITIAL_PREGAP_SECTORS
                } else {
                    0
                }
            }
            Self::Audio {
                virtual_pregap_sectors,
                ..
            } => {
                if is_track_1 {
                    INITIAL_PREGAP_SECTORS
                } else {
                    *virtual_pregap_sectors
                }
            }
        }
    }

    #[must_use]
    const fn postgap_sectors(&self) -> u32 {
        match self {
            Self::Data {
                postgap_sectors, ..
            }
            | Self::Audio {
                postgap_sectors, ..
            } => *postgap_sectors,
        }
    }

    #[must_use]
    const fn is_cooked_2048(&self) -> bool {
        matches!(
            self,
            Self::Data {
                mode: DataSectorMode::Mode1Cooked2048,
                ..
            }
        )
    }
}

/// How BIN members are organized relative to the CUE sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BinLayout {
    /// Single shared 2,352-byte BIN file (e.g. `"disc.bin"`).
    SingleBin(String),
    /// Separate BIN file per track (`"track01.bin"`, `"track02.bin"`, ...).
    PerTrackBins,
}

impl Default for BinLayout {
    fn default() -> Self {
        Self::SingleBin("disc.bin".to_owned())
    }
}

/// Planned layout of one BIN file inside the archive.
#[derive(Debug, Clone)]
pub struct PlannedBinFile {
    /// Path relative to the CUE sheet's directory (as written in `FILE "..." BINARY`).
    pub cue_relative_name: String,
    /// Full archive member path.
    pub archive_path: String,
    /// Indices into the `tracks` slice stored sequentially in this BIN file,
    /// paired with each track's absolute start frame for its stored sectors.
    pub track_slices: Vec<PlannedBinTrack>,
}

/// One track's stored extent inside a [`PlannedBinFile`].
#[derive(Debug, Clone, Copy)]
pub struct PlannedBinTrack {
    /// Index in `tracks`.
    pub track_idx: usize,
    /// Absolute drive frame `a` of the first stored sector (`INDEX 00` if stored,
    /// else `INDEX 01`).
    pub first_stored_aba: u32,
}

/// Computed TOC and file layout for a digital channel.
#[derive(Debug, Clone)]
pub struct DigitalPlan {
    /// Generated CUE sheet text (UTF-8, LF line endings).
    pub cue_text: String,
    /// Archive path of the CUE file.
    pub cue_archive_path: String,
    /// Exclusive lead-out absolute drive frame `a` (total timeline sectors).
    pub lead_out_aba: u32,
    /// Planned BIN files to stream into the ZIP archive.
    pub bin_files: Vec<PlannedBinFile>,
    /// Per-track `(track_number, track_start_aba, index01_aba)` summary.
    pub track_toc: Vec<(u8, u32, u32)>,
}

/// Formats a frame count as `mm:ss:ff` (two digits per field, 75 frames/s).
///
/// # Panics
///
/// Panics if `frames >= 450_000` (`mm >= 100`).
#[must_use]
pub fn format_msf(frames: u32) -> String {
    assert!(
        frames < MAX_LEAD_OUT_EXCLUSIVE,
        "CUE MSF frame {frames} exceeds 99:59:74"
    );
    let m = frames / 4_500;
    let s = (frames % 4_500) / 75;
    let f = frames % 75;
    format!("{m:02}:{s:02}:{f:02}")
}

/// Plans the CUE sheet, TOC coordinates, and BIN member list from declarative tracks.
///
/// # Errors
///
/// Returns an `io::Error` if the track list is empty, exceeds 99 tracks, mixes
/// 2048- and 2352-byte tracks in a single BIN, or exceeds the 450,000-sector
/// lead-out limit.
#[allow(clippy::too_many_lines, clippy::missing_panics_doc)]
pub fn plan_digital_channel(
    cue_archive_path: &str,
    bin_layout: &BinLayout,
    tracks: &[DigitalTrackSpec],
) -> io::Result<DigitalPlan> {
    if tracks.is_empty() || tracks.len() > 99 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "digital channel must contain 1..=99 tracks",
        ));
    }

    let cue_dir = match cue_archive_path.rsplit_once('/') {
        Some((dir, _)) if !dir.is_empty() => format!("{dir}/"),
        _ => String::new(),
    };

    let single_bin_name = match bin_layout {
        BinLayout::SingleBin(name) => {
            if tracks.iter().any(DigitalTrackSpec::is_cooked_2048) && tracks.len() > 1 {
                let all_2048 = tracks.iter().all(DigitalTrackSpec::is_cooked_2048);
                if !all_2048 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "cannot mix MODE1/2048 and 2352-byte tracks in a single BIN; use BinLayout::PerTrackBins",
                    ));
                }
            }
            Some(name.as_str())
        }
        BinLayout::PerTrackBins => None,
    };

    let mut cue = String::new();
    let mut bin_files: Vec<PlannedBinFile> = Vec::new();
    let mut track_toc: Vec<(u8, u32, u32)> = Vec::new();
    let mut abs_cursor: u32 = 0;
    let mut file_cursor: u32 = 0;

    if let Some(bin_name) = single_bin_name {
        let _ = writeln!(cue, "FILE \"{bin_name}\" BINARY");
        bin_files.push(PlannedBinFile {
            cue_relative_name: bin_name.to_owned(),
            archive_path: format!("{cue_dir}{bin_name}"),
            track_slices: Vec::new(),
        });
    }

    for (idx, track) in tracks.iter().enumerate() {
        let track_no = u8::try_from(idx + 1).expect("<= 99");
        let is_track_1 = idx == 0;

        if single_bin_name.is_none() {
            let bin_name = format!("track{track_no:02}.bin");
            let _ = writeln!(cue, "FILE \"{bin_name}\" BINARY");
            bin_files.push(PlannedBinFile {
                cue_relative_name: bin_name.clone(),
                archive_path: format!("{cue_dir}{bin_name}"),
                track_slices: Vec::new(),
            });
            file_cursor = 0;
        }

        let track_start_aba = abs_cursor;
        let virtual_pregap = track.virtual_pregap_sectors(is_track_1);
        let stored_pregap = track.stored_pregap_sectors();
        let program = track.program_sectors();
        let postgap = track.postgap_sectors();

        if is_track_1 && stored_pregap > 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Track 1 cannot have a nonempty stored INDEX 00 per `crates/top-content/src/disc/mod.rs`",
            ));
        }

        let first_stored_aba = abs_cursor
            .checked_add(virtual_pregap)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "ABA overflow"))?;
        let index01_aba = first_stored_aba
            .checked_add(stored_pregap)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "ABA overflow"))?;
        let next_abs = index01_aba
            .checked_add(program)
            .and_then(|v| v.checked_add(postgap))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "ABA overflow"))?;

        if next_abs >= MAX_LEAD_OUT_EXCLUSIVE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("lead-out {next_abs} must be < {MAX_LEAD_OUT_EXCLUSIVE}"),
            ));
        }

        match track {
            DigitalTrackSpec::Data {
                mode,
                explicit_initial_pregap,
                flags,
                ..
            } => {
                let _ = writeln!(cue, "  TRACK {track_no:02} {}", mode.cue_token());
                if let Some(fline) = flags.format_directive() {
                    cue.push_str(&fline);
                }
                if is_track_1 && *explicit_initial_pregap {
                    let _ = writeln!(cue, "    PREGAP {}", format_msf(INITIAL_PREGAP_SECTORS));
                }
                let _ = writeln!(cue, "    INDEX 01 {}", format_msf(file_cursor));
                if postgap > 0 {
                    let _ = writeln!(cue, "    POSTGAP {}", format_msf(postgap));
                }
            }
            DigitalTrackSpec::Audio {
                extra_indices,
                flags,
                ..
            } => {
                let _ = writeln!(cue, "  TRACK {track_no:02} AUDIO");
                if let Some(fline) = flags.format_directive() {
                    cue.push_str(&fline);
                }
                if !is_track_1 && virtual_pregap > 0 {
                    let _ = writeln!(cue, "    PREGAP {}", format_msf(virtual_pregap));
                }
                if stored_pregap > 0 {
                    let _ = writeln!(cue, "    INDEX 00 {}", format_msf(file_cursor));
                }
                let index01_file = file_cursor + stored_pregap;
                let _ = writeln!(cue, "    INDEX 01 {}", format_msf(index01_file));
                for &(idx_no, rel_off) in extra_indices {
                    if !(2..=99).contains(&idx_no) || rel_off == 0 || rel_off >= program {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            format!("invalid extra index {idx_no:02} offset {rel_off}"),
                        ));
                    }
                    let _ = writeln!(
                        cue,
                        "    INDEX {idx_no:02} {}",
                        format_msf(index01_file + rel_off)
                    );
                }
                if postgap > 0 {
                    let _ = writeln!(cue, "    POSTGAP {}", format_msf(postgap));
                }
            }
        }

        let current_bin = bin_files.last_mut().expect("at least one BIN");
        current_bin.track_slices.push(PlannedBinTrack {
            track_idx: idx,
            first_stored_aba,
        });

        file_cursor += stored_pregap + program;
        abs_cursor = next_abs;
        track_toc.push((track_no, track_start_aba, index01_aba));
    }

    Ok(DigitalPlan {
        cue_text: cue,
        cue_archive_path: cue_archive_path.to_owned(),
        lead_out_aba: abs_cursor,
        bin_files,
        track_toc,
    })
}

/// Streams the bytes of one [`PlannedBinFile`] directly to `w` with bounded memory.
///
/// # Errors
///
/// Returns any underlying I/O error.
#[allow(clippy::missing_panics_doc)]
pub fn stream_bin_file<W: Write + ?Sized>(
    w: &mut W,
    bin: &PlannedBinFile,
    tracks: &[DigitalTrackSpec],
) -> io::Result<()> {
    let mut sector_buf = [0u8; RAW_SECTOR_LEN];
    let mut user_buf = [0u8; MODE1_USER_DATA_LEN];

    for slice in &bin.track_slices {
        let track = &tracks[slice.track_idx];
        match track {
            DigitalTrackSpec::Data { mode, payload, .. } => {
                let count = track.program_sectors();
                for s in 0..count {
                    user_buf.fill(0);
                    let start = (s as usize) * MODE1_USER_DATA_LEN;
                    if start < payload.len() {
                        let copy_len = (payload.len() - start).min(MODE1_USER_DATA_LEN);
                        user_buf[..copy_len].copy_from_slice(&payload[start..start + copy_len]);
                    }
                    match mode {
                        DataSectorMode::Mode1Cooked2048 => {
                            w.write_all(&user_buf)?;
                        }
                        DataSectorMode::Mode1Raw2352 => {
                            encode_mode1_sector(
                                slice.first_stored_aba + s,
                                &user_buf,
                                &mut sector_buf,
                            );
                            w.write_all(&sector_buf)?;
                        }
                    }
                }
            }
            DigitalTrackSpec::Audio {
                stored_pregap_sectors,
                pattern,
                ..
            } => {
                let total_stored = *stored_pregap_sectors + track.program_sectors();
                if matches!(pattern, AudioPattern::Silent) {
                    // Stream in 32-sector zero chunks for fast full-length generation.
                    const ZERO_BATCH_SECTORS: usize = 32;
                    let zeros = vec![0u8; ZERO_BATCH_SECTORS * BYTES_PER_AUDIO_SECTOR];
                    let mut rem = total_stored as usize;
                    while rem > 0 {
                        let take = rem.min(ZERO_BATCH_SECTORS);
                        w.write_all(&zeros[..take * BYTES_PER_AUDIO_SECTOR])?;
                        rem -= take;
                    }
                } else {
                    for s in 0..total_stored {
                        if s < *stored_pregap_sectors {
                            // Stored INDEX 00 pregap: quiet distinct marker.
                            sector_buf.fill(0);
                        } else {
                            let prog_s = u64::from(s - *stored_pregap_sectors);
                            let base_pair = prog_s * PAIRS_PER_SECTOR;
                            for j in 0..PAIRS_PER_SECTOR {
                                let (l, r) = pattern.sample_at(base_pair + j);
                                let off = usize::try_from(j).expect("< 588") * 4;
                                sector_buf[off..off + 2].copy_from_slice(&l.to_le_bytes());
                                sector_buf[off + 2..off + 4].copy_from_slice(&r.to_le_bytes());
                            }
                        }
                        w.write_all(&sector_buf)?;
                    }
                }
            }
        }
    }

    Ok(())
}

/// Encodes one ECMA-130 Mode 1 raw 2,352-byte sector:
/// sync (12) + BCD MSF header (3) + mode 1 (1) + user data (2048) + EDC (4) +
/// reserved zeros (8) + RSPC P-parity (172) + RSPC Q-parity (104).
pub fn encode_mode1_sector(
    abs_frame: u32,
    user_data: &[u8; MODE1_USER_DATA_LEN],
    out: &mut [u8; RAW_SECTOR_LEN],
) {
    // Sync pattern: 00 FF*10 00.
    out[0] = 0x00;
    out[1..11].fill(0xFF);
    out[11] = 0x00;

    // Header: absolute BCD MSF + mode 1.
    let m = abs_frame / 4_500;
    let s = (abs_frame % 4_500) / 75;
    let f = abs_frame % 75;
    out[12] = to_bcd(m);
    out[13] = to_bcd(s);
    out[14] = to_bcd(f);
    out[15] = 0x01;

    // User data.
    out[16..2064].copy_from_slice(user_data);

    // EDC over bytes 0..2064.
    let edc = ecma130_edc(&out[0..2064]);
    out[2064..2068].copy_from_slice(&edc.to_le_bytes());

    // 8 zero reserved bytes.
    out[2068..2076].fill(0);

    // RSPC P-parity (43 columns x 24 words -> 43 x 2 words = 172 bytes at 2076..2248).
    let gf = gf_tables();
    compute_rspc_p(out, gf);

    // RSPC Q-parity (26 diagonals x 43 words -> 26 x 2 words = 104 bytes at 2248..2352).
    compute_rspc_q(out, gf);
}

#[allow(clippy::cast_possible_truncation)]
const fn to_bcd(val: u32) -> u8 {
    let v = val % 100;
    (((v / 10) << 4) | (v % 10)) as u8
}

/// Computes the ECMA-130 Mode 1 EDC (32-bit CRC, reflected polynomial `0xD801_8001`).
#[must_use]
#[allow(clippy::missing_panics_doc)]
pub fn ecma130_edc(bytes: &[u8]) -> u32 {
    static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            let mut v = u32::try_from(i).expect("< 256");
            for _ in 0..8 {
                if (v & 1) != 0 {
                    v = (v >> 1) ^ 0xD801_8001;
                } else {
                    v >>= 1;
                }
            }
            *slot = v;
        }
        t
    });

    let mut crc = 0u32;
    for &b in bytes {
        crc = (crc >> 8) ^ table[((crc ^ u32::from(b)) & 0xFF) as usize];
    }
    crc
}

struct Gf256Tables {
    exp: [u8; 512],
    log: [u8; 256],
}

impl Gf256Tables {
    fn mul(&self, a: u8, b: u8) -> u8 {
        if a == 0 || b == 0 {
            0
        } else {
            self.exp[usize::from(self.log[usize::from(a)]) + usize::from(self.log[usize::from(b)])]
        }
    }

    fn div(&self, a: u8, b: u8) -> u8 {
        debug_assert!(b != 0);
        if a == 0 {
            0
        } else {
            let diff =
                255 + usize::from(self.log[usize::from(a)]) - usize::from(self.log[usize::from(b)]);
            self.exp[diff % 255]
        }
    }

    fn pow_alpha(&self, power: usize) -> u8 {
        self.exp[power % 255]
    }
}

fn gf_tables() -> &'static Gf256Tables {
    static GF: OnceLock<Gf256Tables> = OnceLock::new();
    GF.get_or_init(|| {
        let mut exp = [0u8; 512];
        let mut log = [0u8; 256];
        let mut x: u16 = 1;
        for i in 0..255usize {
            let xb = u8::try_from(x).expect("< 256");
            exp[i] = xb;
            exp[i + 255] = xb;
            log[usize::from(xb)] = u8::try_from(i).expect("< 255");
            x <<= 1;
            if (x & 0x100) != 0 {
                x ^= 0x11D; // x^8 + x^4 + x^3 + x^2 + 1
            }
        }
        exp[510] = exp[0];
        exp[511] = exp[1];
        Gf256Tables { exp, log }
    })
}

fn compute_rspc_p(sector: &mut [u8; RAW_SECTOR_LEN], gf: &Gf256Tables) {
    // 43 columns; each column has 24 interleaved 16-bit words (rows 0..24) in
    // bytes 12..2076, producing 2 parity words placed in rows 24 and 25 (bytes 2076..2248).
    // Alpha + 1 in GF(2^8) is 0x03.
    const ALPHA_PLUS_1: u8 = 0x03;

    for col in 0..43usize {
        for lane in 0..2usize {
            let mut s0 = 0u8;
            let mut s1 = 0u8;
            for row in 0..24usize {
                let d = sector[12 + (row * 43 + col) * 2 + lane];
                s0 ^= d;
                s1 ^= gf.mul(d, gf.pow_alpha(25 - row));
            }
            let p0 = gf.div(s0 ^ s1, ALPHA_PLUS_1);
            let p1 = s0 ^ p0;
            sector[2076 + col * 2 + lane] = p0;
            sector[2076 + (43 + col) * 2 + lane] = p1;
        }
    }
}

fn compute_rspc_q(sector: &mut [u8; RAW_SECTOR_LEN], gf: &Gf256Tables) {
    // 26 diagonals; each diagonal spans 43 words wrapping over the 26x43 (1118-word)
    // data+P matrix in bytes 12..2248, producing 2 parity words placed at bytes 2248..2352.
    const ALPHA_PLUS_1: u8 = 0x03;
    const TOTAL_WORDS: usize = 26 * 43;

    for diag in 0..26usize {
        for lane in 0..2usize {
            let mut s0 = 0u8;
            let mut s1 = 0u8;
            for j in 0..43usize {
                let word_idx = (diag * 43 + j * 44) % TOTAL_WORDS;
                let d = sector[12 + word_idx * 2 + lane];
                s0 ^= d;
                s1 ^= gf.mul(d, gf.pow_alpha(44 - j));
            }
            let q0 = gf.div(s0 ^ s1, ALPHA_PLUS_1);
            let q1 = s0 ^ q0;
            sector[2248 + diag * 2 + lane] = q0;
            sector[2248 + (26 + diag) * 2 + lane] = q1;
        }
    }
}
