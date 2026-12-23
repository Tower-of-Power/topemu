// SPDX-License-Identifier: MPL-2.0
//! Synthetic Mega LD `.mmi` fixture builder (`crates/top-mmi-synth`).
//!
//! Clean-room dev-only crate authored strictly from `crates/top-content/src/mmi/mod.rs`,
//! `crates/top-laseractive/src/transport.rs`, `crates/top-content/src/disc/mod.rs`, and
//! `docs/adr/0017-mega-ld-composition.md`.
//!
//! Generates deterministic `.mmi` ZIP64 archives containing `MediaInfo.json`,
//! stored QON/QOI2 `RawVideo` with per-picture markers and (on `910 × 525`
//! rasters) VBI biphase rows, headerless s16le stereo `RawAudio`, and embedded
//! CUE/BIN `DigitalAudio` tracks — plus streaming full-length (~30 min)
//! admission fixtures and deliberately broken negative-test variants.

#![forbid(unsafe_code)]

pub mod broken;
pub mod digital;
pub mod manifest;
pub mod qoi2;
pub mod qon;
pub mod raw_audio;
pub mod vbi;
pub mod video;
pub mod zip64;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufWriter, Cursor, Seek, Write};
use std::path::Path;

use broken::BrokenVariant;
use digital::{BinLayout, DataSectorMode, DigitalPlan, DigitalTrackSpec, TrackFlags};
use manifest::{MediaInfoJson, MediumJson, StreamJson};
use qon::{DEFAULT_NTSC_DURATION_US, QonHeader, QonMutation};
use raw_audio::{AudioPattern, PAIRS_PER_SECTOR, lead_in_skip_pairs, stream_raw_audio};
use vbi::{
    FieldVbi, PictureVbi, SPEC_VBI_ROWS, VBI_CAV_STOP, VBI_CLV_CODE, VBI_LEAD_IN, VBI_LEAD_OUT,
    VbiRowPattern, vbi_cav_picture,
};
use video::{PictureParams, VideoDimensions, VideoRegion, synthesize_picture_rgb24};
use zip64::{CompressionMethod, EntryOptions, WrittenEntry, Zip64Writer};

/// `LaserDisc` playback geometry (`CAV` or `CLV`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiscFormat {
    /// Constant Angular Velocity (`NTSC-CAV`).
    #[default]
    Cav,
    /// Constant Linear Velocity (`NTSC-CLV`).
    Clv,
}

impl DiscFormat {
    /// Default `MediaInfo.json` medium `format` spelling (ends with `CAV` or `CLV`).
    #[must_use]
    pub const fn default_format_str(self) -> &'static str {
        match self {
            Self::Cav => "NTSC-CAV",
            Self::Clv => "NTSC-CLV",
        }
    }

    /// Returns `true` for CLV.
    #[must_use]
    pub const fn is_clv(self) -> bool {
        matches!(self, Self::Clv)
    }
}

/// Video picture counts across lead-in, active, and lead-out regions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoRegions {
    /// Pictures in the lead-in region (QON indices `0..lead_in`).
    pub lead_in: u32,
    /// Pictures in the active region (QON indices `lead_in..lead_in + active`; must be > 0).
    pub active: u32,
    /// Pictures in the lead-out region (QON indices `lead_in + active..total`).
    pub lead_out: u32,
}

impl VideoRegions {
    /// Total picture count `lead_in + active + lead_out`.
    #[must_use]
    pub const fn total(self) -> u32 {
        self.lead_in + self.active + self.lead_out
    }

    /// Maps a zero-based QON index to `(VideoRegion, region_local_zero_based_index)`.
    ///
    /// # Panics
    ///
    /// Panics if `qon_index >= self.total()`.
    #[must_use]
    pub const fn classify(self, qon_index: u32) -> (VideoRegion, u32) {
        if qon_index < self.lead_in {
            (VideoRegion::LeadIn, qon_index)
        } else if qon_index < self.lead_in + self.active {
            (VideoRegion::Active, qon_index - self.lead_in)
        } else {
            assert!(qon_index < self.total(), "qon_index out of range");
            (VideoRegion::LeadOut, qon_index - self.lead_in - self.active)
        }
    }
}

/// Declarative specification of one side's `RawVideo` QON stream.
#[derive(Debug, Clone)]
pub struct VideoSpec {
    /// File name inside the side directory (e.g. `"video.qon"`).
    pub file_name: String,
    /// `MediaInfo.json` stream `name`.
    pub stream_name: String,
    /// `MediaInfo.json` stream `format` (`"QON"` per `crates/top-content/src/mmi/mod.rs` notes 1-4).
    pub format: String,
    /// Raster width and height (`VideoDimensions::NTSC_FULL` required for VBI).
    pub dimensions: VideoDimensions,
    /// Lead-in, active, and lead-out picture counts.
    pub regions: VideoRegions,
    /// QON channel count (`3` or `4`; default `3`, also emitted in `MediaInfo.json`).
    pub channels: u8,
    /// QON colour space (`0` = sRGB, `1` = linear; default `0`).
    pub colorspace: u8,
    /// QON per-picture duration metadata in microseconds.
    pub duration_us: u32,
    /// One-based active CAV picture numbers that should receive a `$82CFFF`
    /// picture-stop code on Field A primary (valid only when `dimensions == NTSC_FULL`).
    pub stop_active_pictures: Vec<u32>,
    /// Explicit per-QON-index VBI overrides (key = zero-based QON index;
    /// non-empty overrides are valid only when `dimensions == NTSC_FULL`).
    pub vbi_overrides: BTreeMap<u32, PictureVbi>,
    /// Optional zero-based QON index whose picture uses the all-7-opcode QOI2
    /// exercise pattern (with VBI rows painted on top when `dimensions == NTSC_FULL`).
    pub exercise_all_qoi2_opcodes_on_picture: Option<u32>,
}

impl Default for VideoSpec {
    fn default() -> Self {
        Self {
            file_name: "video.qon".to_owned(),
            stream_name: "AnalogVideo".to_owned(),
            format: "QON".to_owned(),
            dimensions: VideoDimensions::COMPACT,
            regions: VideoRegions {
                lead_in: 3,
                active: 10,
                lead_out: 2,
            },
            channels: 3,
            colorspace: 0,
            duration_us: DEFAULT_NTSC_DURATION_US,
            // Compact (160x120) fixtures carry no VBI per crates/top-content/src/mmi/mod.rs note 12.
            stop_active_pictures: Vec::new(),
            vbi_overrides: BTreeMap::new(),
            exercise_all_qoi2_opcodes_on_picture: None,
        }
    }
}

impl VideoSpec {
    /// Returns `true` when this video stream's dimensions support VBI (`910 × 525`).
    #[must_use]
    pub const fn has_vbi(&self) -> bool {
        self.dimensions.supports_vbi()
    }

    /// Validates that VBI test codes are not requested on a non-`910 × 525` raster.
    ///
    /// # Errors
    ///
    /// Returns `io::ErrorKind::InvalidInput` if `dimensions != NTSC_FULL` while
    /// `stop_active_pictures` or any non-empty `vbi_overrides` entry is configured.
    pub fn validate_vbi_config(&self) -> io::Result<()> {
        if !self.dimensions.supports_vbi() {
            let has_nonempty_override = self.vbi_overrides.values().any(|v| !v.is_empty());
            if !self.stop_active_pictures.is_empty() || has_nonempty_override {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "VBI codes require 910x525 (VideoDimensions::NTSC_FULL); {}x{} carries no VBI",
                        self.dimensions.width, self.dimensions.height
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Resolves the effective [`PictureVbi`] painted into zero-based `qon_index`.
    ///
    /// Returns an empty [`PictureVbi`] for any raster smaller than `910 × 525`
    /// (`crates/top-content/src/mmi/mod.rs` note 12).
    #[must_use]
    pub fn effective_vbi(&self, qon_index: u32, disc_format: DiscFormat) -> PictureVbi {
        if !self.dimensions.supports_vbi() {
            return PictureVbi::default();
        }
        if let Some(&explicit) = self.vbi_overrides.get(&qon_index) {
            return explicit;
        }
        let (region, local) = self.regions.classify(qon_index);
        match region {
            VideoRegion::LeadIn => PictureVbi {
                field_a: FieldVbi::primary_code(VBI_LEAD_IN),
                field_b: FieldVbi::empty(),
            },
            VideoRegion::LeadOut => PictureVbi {
                field_a: FieldVbi::primary_code(VBI_LEAD_OUT),
                field_b: FieldVbi::empty(),
            },
            VideoRegion::Active => {
                let pic_num = local + 1;
                if !disc_format.is_clv() && self.stop_active_pictures.contains(&pic_num) {
                    PictureVbi {
                        field_a: FieldVbi::primary_code(VBI_CAV_STOP),
                        field_b: FieldVbi::primary_code(vbi_cav_picture(pic_num)),
                    }
                } else if disc_format.is_clv() {
                    PictureVbi {
                        field_a: FieldVbi::primary_code(VBI_CLV_CODE),
                        field_b: FieldVbi::empty(),
                    }
                } else {
                    PictureVbi {
                        field_a: FieldVbi::primary_code(vbi_cav_picture(pic_num)),
                        field_b: FieldVbi::empty(),
                    }
                }
            }
        }
    }
}

/// Declarative specification of one side's `RawAudio` stream.
#[derive(Debug, Clone)]
pub struct RawAudioSpec {
    /// File name inside the side directory (e.g. `"audio.pcm"`).
    pub file_name: String,
    /// `MediaInfo.json` stream `name`.
    pub stream_name: String,
    /// `MediaInfo.json` stream `format` (`"PCM"` per `crates/top-content/src/mmi/mod.rs` notes 1-4).
    pub format: String,
    /// Channel count advertised in `MediaInfo.json` (`2` per `crates/top-content/src/mmi/mod.rs` notes 1-4).
    pub channels: u32,
    /// Override the number of video lead-in pictures used to compute the skip
    /// prefix. When `None`, uses `video.regions.lead_in`.
    pub lead_in_pictures_override: Option<u32>,
    /// Override the number of active pairs after the lead-in skip. When `None`,
    /// defaults to `digital_lead_out_aba * 588` so the normalized extent covers
    /// the entire playable digital interval.
    pub active_pairs: Option<u64>,
    /// Deterministic stereo sample pattern.
    pub pattern: AudioPattern,
}

impl Default for RawAudioSpec {
    fn default() -> Self {
        Self {
            file_name: "audio.pcm".to_owned(),
            stream_name: "AnalogAudio".to_owned(),
            format: "PCM".to_owned(),
            channels: 2,
            lead_in_pictures_override: None,
            active_pairs: None,
            pattern: AudioPattern::default_analog_ramp(),
        }
    }
}

/// Declarative specification of one side's `Redbook` (`DigitalAudio`) channel.
#[derive(Debug, Clone)]
pub struct DigitalSpec {
    /// CUE path relative to the side directory (supports nested subdirs, e.g. `"digital/disc.cue"`).
    pub cue_subpath: String,
    /// `MediaInfo.json` stream `name` (spec requires `"DigitalAudio"`).
    pub stream_name: String,
    /// `MediaInfo.json` stream `format` (`"CUE"` per `crates/top-content/src/mmi/mod.rs` notes 1-4).
    pub format: String,
    /// Channel count advertised in `MediaInfo.json` (`2` per `crates/top-content/src/mmi/mod.rs` notes 1-4).
    pub channels: u32,
    /// Single-BIN or per-track BIN layout.
    pub bin_layout: BinLayout,
    /// Tracks in consecutive 1-based order.
    pub tracks: Vec<DigitalTrackSpec>,
}

impl Default for DigitalSpec {
    fn default() -> Self {
        Self {
            cue_subpath: "digital/disc.cue".to_owned(),
            stream_name: "DigitalAudio".to_owned(),
            format: "CUE".to_owned(),
            channels: 2,
            bin_layout: BinLayout::default(),
            tracks: vec![
                DigitalTrackSpec::Data {
                    mode: DataSectorMode::Mode1Raw2352,
                    payload: b"SEGA MEGA LD SYNTHETIC TEST PAYLOAD".to_vec(),
                    min_sectors: 16,
                    explicit_initial_pregap: false,
                    postgap_sectors: 0,
                    flags: TrackFlags::default(),
                },
                DigitalTrackSpec::Audio {
                    sectors: 24,
                    stored_pregap_sectors: 0,
                    virtual_pregap_sectors: 150,
                    postgap_sectors: 0,
                    extra_indices: Vec::new(),
                    pattern: AudioPattern::default_digital_ramp(),
                    flags: TrackFlags::default(),
                },
            ],
        }
    }
}

/// Declarative specification of one Mega LD side inside an `.mmi` archive.
#[derive(Debug, Clone)]
pub struct SideSpec {
    /// Unique side selection name in `MediaInfo.json`.
    pub name: String,
    /// Medium type (`"LD"` for `LaserDisc`).
    pub medium_type: String,
    /// CAV or CLV geometry.
    pub disc_format: DiscFormat,
    /// Optional explicit `format` string override in `MediaInfo.json`.
    pub format_override: Option<String>,
    /// Numeric ordering sequence number (`1`, `2`, ...).
    pub sequence_no: u32,
    /// Volume number (`1`, ...).
    pub volume_no: u32,
    /// Side number (`1`, `2`, ...).
    pub side_no: u32,
    /// Descriptive `physicalType`.
    pub physical_type: String,
    /// Descriptive `masterReference`.
    pub master_reference: String,
    /// Archive directory prefix for this side's files (e.g. `"side1"`).
    pub dir_prefix: String,
    /// Analog video (`RawVideo`) spec.
    pub video: VideoSpec,
    /// Analog audio (`RawAudio`) spec.
    pub raw_audio: RawAudioSpec,
    /// Digital channel (`Redbook` / `DigitalAudio`) spec.
    pub digital: DigitalSpec,
}

impl SideSpec {
    /// Creates a default compact CAV side (`160 × 120`, **no VBI**) with the
    /// given sequence/side number.
    #[must_use]
    pub fn compact_cav(side_no: u32) -> Self {
        Self {
            name: format!("Side {side_no}"),
            medium_type: "LD".to_owned(),
            disc_format: DiscFormat::Cav,
            format_override: None,
            sequence_no: side_no,
            volume_no: 1,
            side_no,
            physical_type: "LaserDisc".to_owned(),
            master_reference: format!("TOP-SYNTH-REF-{side_no}"),
            dir_prefix: format!("side{side_no}"),
            video: VideoSpec::default(),
            raw_audio: RawAudioSpec::default(),
            digital: DigitalSpec::default(),
        }
    }

    /// Creates a full-resolution `910 × 525` CAV side (VBI-capable) with the
    /// given sequence/side number.
    #[must_use]
    pub fn ntsc_full_cav(side_no: u32) -> Self {
        let mut side = Self::compact_cav(side_no);
        side.video.dimensions = VideoDimensions::NTSC_FULL;
        side
    }

    fn member_path(&self, rel: &str) -> String {
        if self.dir_prefix.is_empty() {
            rel.to_owned()
        } else {
            format!("{}/{rel}", self.dir_prefix.trim_end_matches('/'))
        }
    }
}

/// Archive-level packaging options for [`MmiSpec`].
#[derive(Debug, Clone, Default)]
pub struct ArchiveOptions {
    /// Force ZIP64 headers on every entry and EOCD even when sizes fit in 32 bits.
    pub force_zip64: bool,
    /// Reverse the physical order of non-manifest entries inside the ZIP archive
    /// (to test that ZIP entry order does not alter side identity digests).
    pub reverse_entry_order: bool,
    /// Compression method for non-video members (`MediaInfo.json`, `RawAudio`,
    /// `CUE`, `BIN`). `RawVideo` is always stored unless a broken variant asks
    /// for `CompressedRawVideo`.
    pub non_video_compression: Option<CompressionMethod>,
    /// Optional stored sparse zero member written before the side streams to
    /// push member offsets past 4 GiB (`> 0xFFFF_FFFF`) on sparse-capable disks.
    pub sparse_pad_member: Option<(String, u64)>,
}

/// Complete declarative specification of a synthetic `.mmi` archive.
#[derive(Debug, Clone)]
pub struct MmiSpec {
    /// Disc set title (`MediaInfo.json` root `name`).
    pub title: String,
    /// Optional catalog identifier (`MediaInfo.json` root `catalogId`).
    pub catalog_id: Option<String>,
    /// Target system (`"MegaLD"` by default).
    pub system: String,
    /// Region code hint (`"U"` or `"J"`).
    pub region_code: String,
    /// Sides serialized into `MediaInfo.json` in this exact array order.
    pub sides: Vec<SideSpec>,
    /// ZIP64 and archive layout options.
    pub archive: ArchiveOptions,
}

impl MmiSpec {
    /// Single compact CAV side (`160 × 120`, **no VBI**, `B = 3` lead-in,
    /// `10` active, `2` lead-out, Mode 1 data + audio digital tracks) for fast
    /// reader/codec tests.
    #[must_use]
    pub fn compact_cav() -> Self {
        Self {
            title: "Synthetic Mega LD Compact CAV (No VBI)".to_owned(),
            catalog_id: Some("TOP-SYNTH-CAV-01".to_owned()),
            system: "MegaLD".to_owned(),
            region_code: "U".to_owned(),
            sides: vec![SideSpec::compact_cav(1)],
            archive: ArchiveOptions::default(),
        }
    }

    /// Full-raster NEC PAC fixture with an LD picture stop and CD data/audio tracks.
    #[must_use]
    pub fn ldrom2() -> Self {
        let mut spec = Self::ntsc_full_cav();
        spec.system = "LDROM2".into();
        spec.title = "Synthetic LD-ROM² NTSC CAV".into();
        spec.catalog_id = None;
        spec.region_code = "J".into();
        spec.sides[0].video.regions.active = 72;
        spec.sides[0].video.stop_active_pictures = vec![62];
        if let DigitalTrackSpec::Data { payload, .. } = &mut spec.sides[0].digital.tracks[0] {
            *payload = b"NEC PAC SYNTHETIC TEST PAYLOAD".to_vec();
        }
        spec
    }

    /// Single full-resolution NTSC (`910 × 525`) CAV side with VBI codes painted
    /// on the fixed spec array rows `15/16` (Field A) and `278/279` (Field B).
    #[must_use]
    pub fn ntsc_full_cav() -> Self {
        let mut spec = Self::compact_cav();
        "Synthetic Mega LD NTSC 910x525 CAV".clone_into(&mut spec.title);
        spec.catalog_id = Some("TOP-SYNTH-NTSC-01".to_owned());
        spec.sides[0].video.dimensions = VideoDimensions::NTSC_FULL;
        spec.sides[0].video.regions = VideoRegions {
            lead_in: 3,
            active: 6,
            lead_out: 2,
        };
        spec.sides[0].video.stop_active_pictures = vec![4];
        spec
    }

    /// Two-side `910 × 525` (`VideoDimensions::NTSC_FULL`, VBI-capable) fixture
    /// authored in **reverse JSON `sequenceNo` order** (side 2 CLV listed first,
    /// side 1 CAV listed second), exercising:
    /// - CAV and CLV formats + nested CUE paths on `910 × 525` rasters
    /// - `B = 3` lead-in alignment (`skip = 4,414` pairs)
    /// - All 7 QOI2 opcode classes including multi-literal slot reuse
    /// - Malformed primary VBI with valid fallback on exact rows `15/16`
    /// - Conflicting valid primary VBI masking a secondary stop
    /// - Second-field-only CAV `$82CFFF` stop on exact row `278`
    #[must_use]
    pub fn two_side_reversed_cav_clv() -> Self {
        let mut side1 = SideSpec::ntsc_full_cav(1);
        "Disc 1 Side A (CAV)".clone_into(&mut side1.name);
        side1.disc_format = DiscFormat::Cav;
        side1.sequence_no = 1;
        side1.volume_no = 1;
        side1.side_no = 1;
        side1.video.regions = VideoRegions {
            lead_in: 3,
            active: 8,
            lead_out: 2,
        };
        side1.video.stop_active_pictures = Vec::new();
        side1.video.exercise_all_qoi2_opcodes_on_picture = Some(3);
        // Active pic 2 (QON 4): malformed primary with valid secondary stop fallback.
        side1.video.vbi_overrides.insert(
            4,
            PictureVbi {
                field_a: FieldVbi::malformed_with_fallback(VBI_CAV_STOP),
                field_b: FieldVbi::empty(),
            },
        );
        // Active pic 3 (QON 5): valid non-stop primary masks secondary stop.
        side1.video.vbi_overrides.insert(
            5,
            PictureVbi {
                field_a: FieldVbi {
                    primary: VbiRowPattern::Code(vbi_cav_picture(3)),
                    secondary: VbiRowPattern::Code(VBI_CAV_STOP),
                },
                field_b: FieldVbi::empty(),
            },
        );
        // Active pic 4 (QON 6): second-field-only stop ($82CFFF only on field B).
        side1.video.vbi_overrides.insert(
            6,
            PictureVbi {
                field_a: FieldVbi::primary_code(vbi_cav_picture(4)),
                field_b: FieldVbi::primary_code(VBI_CAV_STOP),
            },
        );
        "nested/digital/side1.cue".clone_into(&mut side1.digital.cue_subpath);

        let mut side2 = SideSpec::ntsc_full_cav(2);
        "Disc 1 Side B (CLV)".clone_into(&mut side2.name);
        side2.disc_format = DiscFormat::Clv;
        side2.sequence_no = 2;
        side2.volume_no = 1;
        side2.side_no = 2;
        side2.video.regions = VideoRegions {
            lead_in: 2,
            active: 6,
            lead_out: 2,
        };
        side2.video.stop_active_pictures = Vec::new();
        "nested/digital/side2.cue".clone_into(&mut side2.digital.cue_subpath);
        side2.raw_audio.pattern = AudioPattern::SquareTone {
            left_hz: 440,
            right_hz: 880,
            amplitude: 6_000,
        };

        Self {
            title: "Synthetic Mega LD Two-Side CAV+CLV".to_owned(),
            catalog_id: Some("TOP-SYNTH-2SIDE-01".to_owned()),
            system: "MegaLD".to_owned(),
            region_code: "U".to_owned(),
            // Deliberately listed in reverse sequenceNo order (2 then 1).
            sides: vec![side2, side1],
            archive: ArchiveOptions::default(),
        }
    }
}

/// Configuration for streaming a full-length (~30 minute) Mega LD side.
#[derive(Debug, Clone)]
pub struct FullLengthOptions {
    /// Disc format (`CAV` or `CLV`).
    pub disc_format: DiscFormat,
    /// Number of Mode 1 data sectors in Track 1 (default `150`).
    pub data_sectors: u32,
    /// Number of audio sectors in Track 2 (default `134_700`; combined with
    /// Track 1 + pregaps this yields ~135,150 sectors ≈ 30 min ≈ 303 MiB BIN,
    /// well above the 256 MiB resident cap).
    pub audio_sectors: u32,
    /// Optional caller-supplied payload embedded in Track 1.
    pub data_payload: Vec<u8>,
    /// Video raster dimensions (default `COMPACT` for fast admission without VBI).
    pub video_dimensions: VideoDimensions,
    /// Video region picture counts (default `lead_in: 3, active: 30, lead_out: 2`).
    pub video_regions: VideoRegions,
    /// Force ZIP64 headers.
    pub force_zip64: bool,
}

impl Default for FullLengthOptions {
    fn default() -> Self {
        Self {
            disc_format: DiscFormat::Clv,
            data_sectors: 150,
            audio_sectors: 134_700,
            data_payload: b"SEGA MEGA LD FULL-LENGTH STREAMING ADMISSION PAYLOAD".to_vec(),
            video_dimensions: VideoDimensions::COMPACT,
            video_regions: VideoRegions {
                lead_in: 3,
                active: 30,
                lead_out: 2,
            },
            force_zip64: true,
        }
    }
}

/// Summary of a synthesized `.mmi` archive returned by the write functions.
#[derive(Debug, Clone)]
pub struct BuildReport {
    /// Written ZIP archive entries in physical archive order.
    pub entries: Vec<WrittenEntry>,
    /// Per-side computed summary (in `MmiSpec.sides` order).
    pub sides: Vec<SideReport>,
}

/// Computed layout details for one generated side.
#[derive(Debug, Clone)]
pub struct SideReport {
    /// Side `name`.
    pub name: String,
    /// Side `sequenceNo`.
    pub sequence_no: u32,
    /// `true` iff this side uses `910 × 525` (`VideoDimensions::NTSC_FULL`)
    /// and carries VBI rows; `false` for compact no-VBI fixtures.
    pub has_vbi: bool,
    /// Archive path of `RawVideo`.
    pub video_member: String,
    /// Archive path of `RawAudio`.
    pub raw_audio_member: String,
    /// Archive path of `Redbook` CUE sheet.
    pub cue_member: String,
    /// Spec lead-in skipped stereo pairs `floor(B * 44100 * 1001 / 30000)`.
    pub raw_audio_spec_skip_pairs: u64,
    /// Active stereo pairs written after lead-in in `RawAudio`.
    pub raw_audio_active_pairs: u64,
    /// Actual complete stereo pairs written to the `RawAudio` member.
    pub raw_audio_written_pairs: u64,
    /// Actual byte length written to the `RawAudio` member (including any
    /// deliberate misalignment trailing bytes in negative variants).
    pub raw_audio_written_bytes: u64,
    /// Exclusive digital lead-out ABA.
    pub digital_lead_out_aba: u32,
    /// Per-track `(track_no, start_aba, index01_aba)` TOC summary.
    pub track_toc: Vec<(u8, u32, u32)>,
}

/// Writes a valid synthetic `.mmi` archive to a caller-given filesystem path
/// by streaming directly to disk (no whole-archive buffering).
///
/// # Errors
///
/// Returns any I/O or validation error encountered while planning or writing.
pub fn write_mmi_to_path(path: &Path, spec: &MmiSpec) -> io::Result<BuildReport> {
    let file = File::create(path)?;
    let mut buffered = BufWriter::with_capacity(64 * 1024, file);
    let report = write_mmi_internal(&mut buffered, spec, None)?;
    buffered.flush()?;
    Ok(report)
}

/// Writes a valid synthetic `.mmi` archive to any `Write + Seek` sink.
///
/// # Errors
///
/// Returns any I/O or validation error encountered while planning or writing.
pub fn write_mmi_to_writer<W: Write + Seek>(writer: W, spec: &MmiSpec) -> io::Result<BuildReport> {
    write_mmi_internal(writer, spec, None)
}

/// Writes a valid synthetic `.mmi` archive into an in-memory `Vec<u8>`.
///
/// # Errors
///
/// Returns any I/O or validation error encountered while planning or writing.
pub fn build_mmi_bytes(spec: &MmiSpec) -> io::Result<(Vec<u8>, BuildReport)> {
    let mut cursor = Cursor::new(Vec::new());
    let report = write_mmi_internal(&mut cursor, spec, None)?;
    Ok((cursor.into_inner(), report))
}

/// Streams a full-length (~30 minute, >300 MiB digital BIN + matching `RawAudio`)
/// `.mmi` fixture directly to `path` with bounded O(1) memory for the reader's
/// streaming admission test.
///
/// # Errors
///
/// Returns any I/O or planning error.
pub fn write_full_length_mmi(path: &Path, options: &FullLengthOptions) -> io::Result<BuildReport> {
    let mut side = SideSpec::compact_cav(1);
    "Full Length Side 1".clone_into(&mut side.name);
    side.disc_format = options.disc_format;
    side.video.dimensions = options.video_dimensions;
    side.video.regions = options.video_regions;
    side.video.stop_active_pictures = if options.video_dimensions.supports_vbi() {
        vec![10]
    } else {
        Vec::new()
    };
    side.raw_audio.pattern = AudioPattern::Silent;
    side.digital = DigitalSpec {
        cue_subpath: "digital/full_side.cue".to_owned(),
        stream_name: "DigitalAudio".to_owned(),
        format: "CUE".to_owned(),
        channels: 2,
        bin_layout: BinLayout::SingleBin("full_side.bin".to_owned()),
        tracks: vec![
            DigitalTrackSpec::Data {
                mode: DataSectorMode::Mode1Raw2352,
                payload: options.data_payload.clone(),
                min_sectors: options.data_sectors,
                explicit_initial_pregap: false,
                postgap_sectors: 0,
                flags: TrackFlags::default(),
            },
            DigitalTrackSpec::Audio {
                sectors: options.audio_sectors,
                stored_pregap_sectors: 0,
                virtual_pregap_sectors: 150,
                postgap_sectors: 0,
                extra_indices: Vec::new(),
                pattern: AudioPattern::Silent,
                flags: TrackFlags::default(),
            },
        ],
    };

    let spec = MmiSpec {
        title: "Synthetic Mega LD Full-Length Side".to_owned(),
        catalog_id: Some("TOP-SYNTH-FULL-01".to_owned()),
        system: "MegaLD".to_owned(),
        region_code: "U".to_owned(),
        sides: vec![side],
        archive: ArchiveOptions {
            force_zip64: options.force_zip64,
            reverse_entry_order: false,
            non_video_compression: Some(CompressionMethod::Stored),
            sparse_pad_member: None,
        },
    };

    write_mmi_to_path(path, &spec)
}

/// Writes a deliberately broken `.mmi` fixture for negative validation tests
/// to a caller-given filesystem path.
///
/// # Errors
///
/// Returns any I/O error while writing.
pub fn write_broken_mmi_to_path(
    path: &Path,
    base: &MmiSpec,
    variant: &BrokenVariant,
) -> io::Result<BuildReport> {
    let file = File::create(path)?;
    let mut buffered = BufWriter::with_capacity(64 * 1024, file);
    let report = write_mmi_internal(&mut buffered, base, Some(variant))?;
    buffered.flush()?;
    Ok(report)
}

/// Builds a deliberately broken `.mmi` fixture in memory for negative tests.
///
/// # Errors
///
/// Returns any I/O error while building.
pub fn build_broken_mmi_bytes(
    base: &MmiSpec,
    variant: &BrokenVariant,
) -> io::Result<(Vec<u8>, BuildReport)> {
    let mut cursor = Cursor::new(Vec::new());
    let report = write_mmi_internal(&mut cursor, base, Some(variant))?;
    Ok((cursor.into_inner(), report))
}

struct PreparedSide<'a> {
    spec: &'a SideSpec,
    video_member: String,
    raw_audio_member: String,
    digital_plan: DigitalPlan,
    effective_regions: VideoRegions,
    spec_skip_pairs: u64,
    written_lead_in_pairs: u64,
    active_pairs: u64,
    trailing_audio_bytes: usize,
}

#[allow(clippy::too_many_lines)]
fn write_mmi_internal<W: Write + Seek>(
    writer: W,
    spec: &MmiSpec,
    broken: Option<&BrokenVariant>,
) -> io::Result<BuildReport> {
    if spec.sides.is_empty() && !matches!(broken, Some(BrokenVariant::EmptyMediaList)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "MmiSpec must contain at least one side",
        ));
    }

    // Plan each side first so we know digital lead-outs and exact member paths.
    let mut prepared: Vec<PreparedSide<'_>> = Vec::with_capacity(spec.sides.len());
    for (idx, side) in spec.sides.iter().enumerate() {
        side.video.validate_vbi_config()?;

        let mut regions = side.video.regions;
        if idx == 0 && matches!(broken, Some(BrokenVariant::ZeroActiveVideoRegion)) {
            regions.active = 0;
        } else if regions.active == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("side '{}' must have framesInActiveRegion > 0", side.name),
            ));
        }

        let cue_member = side.member_path(&side.digital.cue_subpath);
        let digital_plan = digital::plan_digital_channel(
            &cue_member,
            &side.digital.bin_layout,
            &side.digital.tracks,
        )?;

        let skip_b = side
            .raw_audio
            .lead_in_pictures_override
            .unwrap_or(regions.lead_in);
        let spec_skip_pairs = lead_in_skip_pairs(skip_b);
        let mut written_lead_in_pairs = spec_skip_pairs;
        let mut active_pairs = side
            .raw_audio
            .active_pairs
            .unwrap_or(u64::from(digital_plan.lead_out_aba) * PAIRS_PER_SECTOR);
        let mut trailing_audio_bytes = 0usize;

        if idx == 0 {
            match broken {
                Some(BrokenVariant::ShortRawAudioLeadIn) => {
                    written_lead_in_pairs = spec_skip_pairs.saturating_sub(100);
                    active_pairs = 0;
                }
                Some(BrokenVariant::ShortRawAudioActive) => {
                    active_pairs = active_pairs.min(500);
                }
                Some(BrokenVariant::MisalignedRawAudio) => {
                    trailing_audio_bytes = 2;
                }
                _ => {}
            }
        }

        let video_member = if idx == 0 && matches!(broken, Some(BrokenVariant::UnsafeMemberPath)) {
            "../escape.qon".to_owned()
        } else {
            side.member_path(&side.video.file_name)
        };

        prepared.push(PreparedSide {
            spec: side,
            video_member,
            raw_audio_member: side.member_path(&side.raw_audio.file_name),
            digital_plan,
            effective_regions: regions,
            spec_skip_pairs,
            written_lead_in_pairs,
            active_pairs,
            trailing_audio_bytes,
        });
    }

    // Build MediaInfo.json document.
    let manifest = build_manifest(spec, &prepared, broken);

    let mut zip = Zip64Writer::new(writer, spec.archive.force_zip64);
    let mut entries = Vec::new();
    let non_video_method = spec
        .archive
        .non_video_compression
        .unwrap_or(CompressionMethod::Stored);

    // Optional sparse padding member before real streams (to test ZIP64 >4 GiB offsets).
    if let Some((ref pad_name, pad_len)) = spec.archive.sparse_pad_member {
        entries.push(zip.add_stored_sparse_zeros(pad_name, pad_len)?);
    }

    // Write MediaInfo.json (unless omitted by BrokenVariant::MissingMediaInfo).
    if !matches!(broken, Some(BrokenVariant::MissingMediaInfo)) {
        let manifest_bytes = match broken {
            Some(BrokenVariant::MalformedMediaInfoJson) => {
                b"{ \"name\": \"Broken\", \"media\": [ ".to_vec()
            }
            Some(BrokenVariant::DuplicateJsonKeys) => manifest.to_json_bytes_with_duplicate_key(),
            _ => manifest.to_json_bytes(),
        };
        let mut opts = EntryOptions {
            compression: Some(non_video_method),
            force_zip64: spec.archive.force_zip64,
            ..EntryOptions::default()
        };
        if matches!(broken, Some(BrokenVariant::ConflictingZipMetadata)) {
            opts.conflicting_cd_metadata = true;
        }
        entries.push(zip.add_bytes("MediaInfo.json", &manifest_bytes, opts)?);

        if matches!(broken, Some(BrokenVariant::CaseCollisionMembers)) {
            entries.push(zip.add_bytes(
                "mediainfo.json",
                &manifest_bytes,
                EntryOptions {
                    compression: Some(non_video_method),
                    force_zip64: spec.archive.force_zip64,
                    ..EntryOptions::default()
                },
            )?);
        }
    }

    // Build ordered list of side indices to write into the archive.
    let side_order: Vec<usize> = if matches!(broken, Some(BrokenVariant::EmptyMediaList)) {
        Vec::new()
    } else if spec.archive.reverse_entry_order {
        (0..prepared.len()).rev().collect()
    } else {
        (0..prepared.len()).collect()
    };

    for side_idx in side_order {
        let p = &prepared[side_idx];
        let is_target = side_idx == 0;

        // Write each side's members (optionally reversed when reverse_entry_order is set).
        if spec.archive.reverse_entry_order {
            write_digital_members(
                &mut zip,
                p,
                non_video_method,
                spec.archive.force_zip64,
                is_target,
                broken,
                &mut entries,
            )?;
            write_raw_audio_member(
                &mut zip,
                p,
                non_video_method,
                spec.archive.force_zip64,
                is_target,
                broken,
                &mut entries,
            )?;
            write_video_member(
                &mut zip,
                p,
                spec.archive.force_zip64,
                is_target,
                broken,
                &mut entries,
            )?;
        } else {
            write_video_member(
                &mut zip,
                p,
                spec.archive.force_zip64,
                is_target,
                broken,
                &mut entries,
            )?;
            write_raw_audio_member(
                &mut zip,
                p,
                non_video_method,
                spec.archive.force_zip64,
                is_target,
                broken,
                &mut entries,
            )?;
            write_digital_members(
                &mut zip,
                p,
                non_video_method,
                spec.archive.force_zip64,
                is_target,
                broken,
                &mut entries,
            )?;
        }
    }

    zip.finish()?;

    let sides = prepared
        .iter()
        .map(|p| {
            let written_pairs = p.written_lead_in_pairs + p.active_pairs;
            let written_bytes = written_pairs * 4 + p.trailing_audio_bytes as u64;
            SideReport {
                name: p.spec.name.clone(),
                sequence_no: p.spec.sequence_no,
                has_vbi: p.spec.video.has_vbi(),
                video_member: p.video_member.clone(),
                raw_audio_member: p.raw_audio_member.clone(),
                cue_member: p.digital_plan.cue_archive_path.clone(),
                raw_audio_spec_skip_pairs: p.spec_skip_pairs,
                raw_audio_active_pairs: p.active_pairs,
                raw_audio_written_pairs: written_pairs,
                raw_audio_written_bytes: written_bytes,
                digital_lead_out_aba: p.digital_plan.lead_out_aba,
                track_toc: p.digital_plan.track_toc.clone(),
            }
        })
        .collect();

    Ok(BuildReport { entries, sides })
}

#[allow(clippy::too_many_lines)]
fn build_manifest(
    spec: &MmiSpec,
    prepared: &[PreparedSide<'_>],
    broken: Option<&BrokenVariant>,
) -> MediaInfoJson {
    let system = match broken {
        Some(BrokenVariant::WrongSystem { system }) => system.clone(),
        _ => spec.system.clone(),
    };

    let mut media: Vec<MediumJson> = if matches!(broken, Some(BrokenVariant::EmptyMediaList)) {
        Vec::new()
    } else {
        prepared
            .iter()
            .enumerate()
            .map(|(idx, p)| {
                let is_target = idx == 0;
                let format = p
                    .spec
                    .format_override
                    .clone()
                    .unwrap_or_else(|| p.spec.disc_format.default_format_str().to_owned());

                let lead_in = p.effective_regions.lead_in;
                let active = p.effective_regions.active;
                let mut lead_out = p.effective_regions.lead_out;
                // Mutate lead-out rather than lead-in so RawAudio lead-in skip
                // remains valid and MismatchedRegionCounts has only one defect.
                if is_target && matches!(broken, Some(BrokenVariant::MismatchedRegionCounts)) {
                    lead_out += 2;
                }

                let redbook_name =
                    if is_target && matches!(broken, Some(BrokenVariant::WrongRedbookStreamName)) {
                        "NotDigitalAudio".to_owned()
                    } else {
                        p.spec.digital.stream_name.clone()
                    };

                let cue_file =
                    if is_target && matches!(broken, Some(BrokenVariant::MissingCueMember)) {
                        "missing/nonexistent.cue".to_owned()
                    } else {
                        p.digital_plan.cue_archive_path.clone()
                    };

                let mut streams = vec![
                    StreamJson {
                        name: p.spec.video.stream_name.clone(),
                        stream_type: "RawVideo".to_owned(),
                        file: p.video_member.clone(),
                        format: p.spec.video.format.clone(),
                        // Q3: emit RawVideo channels equal to QON header channels (3 or 4).
                        channels: Some(u32::from(p.spec.video.channels)),
                        frames_in_lead_in_region: Some(lead_in),
                        frames_in_active_region: Some(active),
                        frames_in_lead_out_region: Some(lead_out),
                    },
                    StreamJson {
                        name: p.spec.raw_audio.stream_name.clone(),
                        stream_type: "RawAudio".to_owned(),
                        file: p.raw_audio_member.clone(),
                        format: p.spec.raw_audio.format.clone(),
                        channels: Some(p.spec.raw_audio.channels),
                        frames_in_lead_in_region: None,
                        frames_in_active_region: None,
                        frames_in_lead_out_region: None,
                    },
                    StreamJson {
                        name: redbook_name,
                        stream_type: "Redbook".to_owned(),
                        file: cue_file,
                        format: p.spec.digital.format.clone(),
                        channels: Some(p.spec.digital.channels),
                        frames_in_lead_in_region: None,
                        frames_in_active_region: None,
                        frames_in_lead_out_region: None,
                    },
                ];

                if is_target && let Some(BrokenVariant::UnknownStreamType { spelling }) = broken {
                    streams.push(StreamJson {
                        name: "ExtraStream".to_owned(),
                        stream_type: spelling.clone(),
                        file: p.raw_audio_member.clone(),
                        format: "Unknown".to_owned(),
                        channels: None,
                        frames_in_lead_in_region: None,
                        frames_in_active_region: None,
                        frames_in_lead_out_region: None,
                    });
                }

                MediumJson {
                    name: p.spec.name.clone(),
                    medium_type: p.spec.medium_type.clone(),
                    format,
                    sequence_no: p.spec.sequence_no,
                    volume_no: p.spec.volume_no,
                    side_no: p.spec.side_no,
                    physical_type: p.spec.physical_type.clone(),
                    master_reference: p.spec.master_reference.clone(),
                    streams,
                }
            })
            .collect()
    };

    if matches!(broken, Some(BrokenVariant::AmbiguousSideIdentity))
        && let Some(first) = media.first().cloned()
    {
        media.push(first);
    }

    MediaInfoJson {
        name: spec.title.clone(),
        catalog_id: spec.catalog_id.clone(),
        system,
        region_code: spec.region_code.clone(),
        media,
    }
}

fn write_video_member<W: Write + Seek>(
    zip: &mut Zip64Writer<W>,
    p: &PreparedSide<'_>,
    force_zip64: bool,
    is_target: bool,
    broken: Option<&BrokenVariant>,
    entries: &mut Vec<WrittenEntry>,
) -> io::Result<()> {
    let total_pics = p.effective_regions.total();
    let dims = p.spec.video.dimensions;
    let mut payloads: Vec<Vec<u8>> = Vec::with_capacity(total_pics as usize);

    for qon_idx in 0..total_pics {
        let (region, local) = p.effective_regions.classify(qon_idx);
        let vbi = p.spec.video.effective_vbi(qon_idx, p.spec.disc_format);

        let encoded = if p.spec.video.exercise_all_qoi2_opcodes_on_picture == Some(qon_idx) {
            let mut rgb = qoi2::build_opcode_exercise_rgb24(dims.width, dims.height);
            // Paint fixed VBI rows only on full 910x525 rasters.
            if dims.supports_vbi() {
                let stride = (dims.width as usize) * 3;
                let mut paint = |row_idx: u32, pat| {
                    let s = (row_idx as usize) * stride;
                    vbi::paint_vbi_row(&mut rgb[s..s + stride], dims.width, pat);
                };
                paint(SPEC_VBI_ROWS.field_a_primary, vbi.field_a.primary);
                paint(SPEC_VBI_ROWS.field_a_secondary, vbi.field_a.secondary);
                paint(SPEC_VBI_ROWS.field_b_primary, vbi.field_b.primary);
                paint(SPEC_VBI_ROWS.field_b_secondary, vbi.field_b.secondary);
            }
            qoi2::encode_rgb24_with_rgba_first(&rgb)
        } else {
            let rgb = synthesize_picture_rgb24(PictureParams {
                dimensions: dims,
                side_no: p.spec.side_no,
                is_clv: p.spec.disc_format.is_clv(),
                qon_index: qon_idx,
                region,
                region_local_index: local,
                vbi,
            });
            qoi2::encode_rgb24(&rgb)
        };
        payloads.push(encoded);
    }

    let qon_mutation = if is_target {
        match broken {
            Some(BrokenVariant::BadQonMagic) => QonMutation::BadMagic,
            Some(BrokenVariant::InterframeQonHeader) => QonMutation::HeaderInterframeFlag,
            Some(BrokenVariant::InterframeQonPicture) => QonMutation::PictureInterframeFlag(0),
            Some(BrokenVariant::TruncatedQonIndex) => QonMutation::TruncateIndex,
            Some(BrokenVariant::OutOfBoundsQonOffset) => QonMutation::OutOfBoundsOffset,
            Some(BrokenVariant::OverlappingQonRecords) => QonMutation::OverlappingRecords,
            Some(BrokenVariant::TruncatedQoi2Picture) => QonMutation::TruncatePicture(0),
            Some(BrokenVariant::Qoi2RunPastEnd) => QonMutation::RunPastEndPicture(0),
            Some(BrokenVariant::Qoi2TrailingPayload) => QonMutation::TrailingPayloadPicture(0),
            _ => QonMutation::None,
        }
    } else {
        QonMutation::None
    };

    let compression = if is_target && matches!(broken, Some(BrokenVariant::CompressedRawVideo)) {
        CompressionMethod::Deflate
    } else {
        CompressionMethod::Stored
    };

    let header = QonHeader {
        width: dims.width,
        height: dims.height,
        channels: p.spec.video.channels,
        colorspace: p.spec.video.colorspace,
        flags: 0,
        picture_count: total_pics,
        duration_us: p.spec.video.duration_us,
    };

    let entry = zip.add_streamed(
        &p.video_member,
        EntryOptions {
            compression: Some(compression),
            force_zip64,
            may_exceed_4gib: force_zip64,
            ..EntryOptions::default()
        },
        |w| qon::write_qon(w, header, &payloads, qon_mutation),
    )?;
    entries.push(entry);
    Ok(())
}

fn write_raw_audio_member<W: Write + Seek>(
    zip: &mut Zip64Writer<W>,
    p: &PreparedSide<'_>,
    method: CompressionMethod,
    force_zip64: bool,
    is_target: bool,
    broken: Option<&BrokenVariant>,
    entries: &mut Vec<WrittenEntry>,
) -> io::Result<()> {
    let corrupt_crc = is_target && matches!(broken, Some(BrokenVariant::BadZipCrc));
    let estimated_bytes = (p.written_lead_in_pairs + p.active_pairs)
        .saturating_mul(4)
        .saturating_add(p.trailing_audio_bytes as u64);

    let entry = zip.add_streamed(
        &p.raw_audio_member,
        EntryOptions {
            compression: Some(method),
            force_zip64,
            may_exceed_4gib: force_zip64 || estimated_bytes >= u64::from(u32::MAX),
            corrupt_crc,
            conflicting_cd_metadata: false,
        },
        |w| {
            stream_raw_audio(
                w,
                p.written_lead_in_pairs,
                p.active_pairs,
                p.spec.raw_audio.pattern,
                p.trailing_audio_bytes,
            )
        },
    )?;
    entries.push(entry);
    Ok(())
}

fn write_digital_members<W: Write + Seek>(
    zip: &mut Zip64Writer<W>,
    p: &PreparedSide<'_>,
    method: CompressionMethod,
    force_zip64: bool,
    is_target: bool,
    broken: Option<&BrokenVariant>,
    entries: &mut Vec<WrittenEntry>,
) -> io::Result<()> {
    if is_target && matches!(broken, Some(BrokenVariant::MissingCueMember)) {
        return Ok(());
    }

    let cue_text = if is_target {
        match broken {
            Some(BrokenVariant::BadCueReference) => {
                "FILE \"does_not_exist.bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n"
                    .to_owned()
            }
            Some(BrokenVariant::InvalidCueSyntax) => {
                "FILE \"disc.bin\" BINARY\n  BOGUS_DIRECTIVE 99:99:99\n".to_owned()
            }
            _ => p.digital_plan.cue_text.clone(),
        }
    } else {
        p.digital_plan.cue_text.clone()
    };

    entries.push(zip.add_bytes(
        &p.digital_plan.cue_archive_path,
        cue_text.as_bytes(),
        EntryOptions {
            compression: Some(method),
            force_zip64,
            ..EntryOptions::default()
        },
    )?);

    if is_target && matches!(broken, Some(BrokenVariant::BadCueReference)) {
        return Ok(());
    }

    for bin in &p.digital_plan.bin_files {
        let entry = zip.add_streamed(
            &bin.archive_path,
            EntryOptions {
                compression: Some(method),
                force_zip64,
                may_exceed_4gib: force_zip64
                    || u64::from(p.digital_plan.lead_out_aba) * 2_352 >= u64::from(u32::MAX),
                ..EntryOptions::default()
            },
            |w| digital::stream_bin_file(w, bin, &p.spec.digital.tracks),
        )?;
        entries.push(entry);
    }

    Ok(())
}
