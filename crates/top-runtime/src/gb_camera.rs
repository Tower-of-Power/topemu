// SPDX-License-Identifier: MPL-2.0
//! Game Boy Pocket Camera host image source, normalization, and session delivery.
//!
//! Host image acquisition and resampling live strictly in the host runtime layer
//! (never inside `top-core`) and deliver canonical `128 × 112` `L8` frames as
//! timestamped `HostEventKind::GbCameraFrame` events so movie recording and
//! replay stay bit-identical across hosts (ADR-0025 §7.1).

use std::{
    error::Error,
    fmt, fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use top_host_api::{EventError, GB_CAMERA_HEIGHT, GB_CAMERA_PIXELS, GB_CAMERA_WIDTH};
use top_session::GbSession;

const MAX_SOURCE_DIM: u32 = 16_384;
const MAX_PNG_PIXELS: usize = 16_777_216;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12_289, 16_385, 24_577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// Integer resampling kernel used to normalize arbitrary host images to `128 × 112`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResampleFilter {
    Nearest,
    #[default]
    Bilinear,
}

impl ResampleFilter {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Nearest => "nearest",
            Self::Bilinear => "bilinear",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "nearest" => Some(Self::Nearest),
            "bilinear" => Some(Self::Bilinear),
            _ => None,
        }
    }
}

/// Deterministic built-in test patterns for Pocket Camera without external media.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestPattern {
    #[default]
    GradientBars,
    Checkerboard,
    Crosshair,
}

impl TestPattern {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GradientBars => "gradient_bars",
            Self::Checkerboard => "checkerboard",
            Self::Crosshair => "crosshair",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "gradient_bars" => Some(Self::GradientBars),
            "checkerboard" => Some(Self::Checkerboard),
            "crosshair" => Some(Self::Crosshair),
            _ => None,
        }
    }
}

/// Configured host image source for Pocket Camera capture.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GbCameraSource {
    /// Deterministic built-in test pattern.
    TestPattern { pattern: TestPattern },
    /// Still image loaded from a host file (`PNG`, `PPM`, `PGM`, or raw `128 × 112` `L8`).
    StillImage {
        path: PathBuf,
        #[serde(default)]
        filter: ResampleFilter,
    },
    /// Pluggable live webcam backend identified by optional device descriptor.
    Webcam {
        #[serde(default)]
        device: Option<String>,
        #[serde(default)]
        filter: ResampleFilter,
    },
}

impl Default for GbCameraSource {
    fn default() -> Self {
        Self::TestPattern {
            pattern: TestPattern::default(),
        }
    }
}

/// Pixel encoding of a raw host image before canonical `128 × 112` `L8` normalization.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PixelFormat {
    L8,
    Rgb8,
    Rgba8,
}

impl PixelFormat {
    const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::L8 => 1,
            Self::Rgb8 => 3,
            Self::Rgba8 => 4,
        }
    }
}

/// Raw host image buffer returned by a file decoder or webcam backend.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RawHostImage {
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub pixels: Vec<u8>,
}

/// Errors produced by host camera image loading, webcam capture, or session delivery.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GbCameraError {
    Io(String),
    UnsupportedFormat,
    InvalidImage(&'static str),
    WebcamUnavailable(String),
    Event(EventError),
}

impl fmt::Display for GbCameraError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => write!(f, "camera image I/O error: {message}"),
            Self::UnsupportedFormat => write!(f, "unsupported camera image format"),
            Self::InvalidImage(reason) => write!(f, "invalid camera image: {reason}"),
            Self::WebcamUnavailable(message) => write!(f, "webcam unavailable: {message}"),
            Self::Event(error) => write!(f, "camera frame rejected by session: {error:?}"),
        }
    }
}

impl Error for GbCameraError {}

/// Pluggable host webcam capture backend.
pub trait WebcamBackend {
    /// List available host webcam device identifiers.
    fn devices(&self) -> Vec<String> {
        Vec::new()
    }

    /// Capture one raw frame from `device` (`None` selects the default camera).
    ///
    /// # Errors
    /// Returns [`GbCameraError::WebcamUnavailable`] when no camera or backend is ready.
    fn capture(&mut self, device: Option<&str>) -> Result<RawHostImage, GbCameraError>;
}

/// Default webcam stub used when no platform capture driver is attached.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnavailableWebcam;

impl WebcamBackend for UnavailableWebcam {
    fn capture(&mut self, device: Option<&str>) -> Result<RawHostImage, GbCameraError> {
        let detail = match device {
            Some(name) if !name.is_empty() => {
                format!("webcam device '{name}' is unavailable on this host")
            }
            _ => String::from("no webcam capture backend is available on this host"),
        };
        Err(GbCameraError::WebcamUnavailable(detail))
    }
}

struct CachedStill {
    path: PathBuf,
    filter: ResampleFilter,
    frame: Box<[u8; GB_CAMERA_PIXELS]>,
}

/// Host-side Pocket Camera controller bridging image sources into [`GbSession`].
pub struct GbCameraHost<B = UnavailableWebcam> {
    source: GbCameraSource,
    backend: B,
    cached_still: Option<CachedStill>,
}

impl GbCameraHost<UnavailableWebcam> {
    /// Construct a host camera controller with the default unavailable webcam stub.
    #[must_use]
    pub fn new(source: GbCameraSource) -> Self {
        Self::with_backend(source, UnavailableWebcam)
    }
}

impl<B> GbCameraHost<B> {
    /// Construct a host camera controller with a caller-supplied webcam backend.
    #[must_use]
    pub fn with_backend(source: GbCameraSource, backend: B) -> Self {
        Self {
            source,
            backend,
            cached_still: None,
        }
    }

    /// Currently configured image source.
    #[must_use]
    pub const fn source(&self) -> &GbCameraSource {
        &self.source
    }

    /// Replace the configured image source, clearing cached still frames when needed.
    pub fn set_source(&mut self, source: GbCameraSource) {
        if self.source != source {
            self.source = source;
            self.cached_still = None;
        }
    }

    /// Access the attached webcam backend.
    #[must_use]
    pub const fn backend(&self) -> &B {
        &self.backend
    }

    /// Mutably access the attached webcam backend.
    pub const fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    /// Force the next still-image acquisition to reload from disk.
    pub fn invalidate_cache(&mut self) {
        self.cached_still = None;
    }
}

impl<B: WebcamBackend> GbCameraHost<B> {
    /// Acquire and normalize one canonical `128 × 112` `L8` frame from the configured source.
    ///
    /// # Errors
    /// Returns file I/O, image decoding, or webcam availability errors.
    pub fn acquire_frame(&mut self) -> Result<Box<[u8; GB_CAMERA_PIXELS]>, GbCameraError> {
        match &self.source {
            GbCameraSource::TestPattern { pattern } => Ok(render_test_pattern(*pattern)),
            GbCameraSource::StillImage { path, filter } => {
                if let Some(cached) = &self.cached_still
                    && cached.path == *path
                    && cached.filter == *filter
                {
                    return Ok(cached.frame.clone());
                }
                let raw = load_image_file(path)?;
                let frame = normalize_to_camera_frame(&raw, *filter)?;
                self.cached_still = Some(CachedStill {
                    path: path.clone(),
                    filter: *filter,
                    frame: frame.clone(),
                });
                Ok(frame)
            }
            GbCameraSource::Webcam { device, filter } => {
                let raw = self.backend.capture(device.as_deref())?;
                normalize_to_camera_frame(&raw, *filter)
            }
        }
    }

    /// Acquire one normalized frame and submit it to `session` at the current cut.
    ///
    /// # Errors
    /// Returns acquisition errors or session event admission errors.
    pub fn deliver_to_session(&mut self, session: &mut GbSession) -> Result<(), GbCameraError> {
        let pixels = self.acquire_frame()?;
        deliver_frame(session, pixels).map_err(GbCameraError::Event)
    }
}

/// Submit a pre-normalized canonical `128 × 112` `L8` frame to `session` at its current cut.
///
/// # Errors
/// Returns session event gate, cut, or cartridge errors.
pub fn deliver_frame(
    session: &mut GbSession,
    pixels: Box<[u8; GB_CAMERA_PIXELS]>,
) -> Result<(), EventError> {
    session.push_camera_frame(pixels)
}

/// Convert `RGB8` to linear `L8` using integer ITU-R BT.601 weights (`77/256, 150/256, 29/256`).
#[must_use]
pub fn rgb_to_l8(r: u8, g: u8, b: u8) -> u8 {
    let luma = (77 * u32::from(r) + 150 * u32::from(g) + 29 * u32::from(b) + 128) >> 8;
    u8::try_from(luma.min(255)).unwrap_or(255)
}

/// Render a deterministic `128 × 112` `L8` test pattern.
#[must_use]
pub fn render_test_pattern(pattern: TestPattern) -> Box<[u8; GB_CAMERA_PIXELS]> {
    let mut out = Box::new([0u8; GB_CAMERA_PIXELS]);
    for y in 0..GB_CAMERA_HEIGHT {
        for x in 0..GB_CAMERA_WIDTH {
            let value = match pattern {
                TestPattern::GradientBars => {
                    if y < 80 {
                        let bar = (x * 8) / GB_CAMERA_WIDTH;
                        u8::try_from((bar * 255) / 7).unwrap_or(255)
                    } else {
                        u8::try_from((x * 255) / (GB_CAMERA_WIDTH - 1)).unwrap_or(255)
                    }
                }
                TestPattern::Checkerboard => {
                    if ((x / 8) + (y / 8)) % 2 == 0 {
                        232
                    } else {
                        24
                    }
                }
                TestPattern::Crosshair => {
                    let border =
                        x == 0 || x == GB_CAMERA_WIDTH - 1 || y == 0 || y == GB_CAMERA_HEIGHT - 1;
                    let axis = x == GB_CAMERA_WIDTH / 2 || y == GB_CAMERA_HEIGHT / 2;
                    let dx = x.abs_diff(GB_CAMERA_WIDTH / 2);
                    let dy = y.abs_diff(GB_CAMERA_HEIGHT / 2);
                    let ring = (dx * dx + dy * dy).abs_diff(32 * 32) <= 48;
                    if border || axis || ring {
                        248
                    } else {
                        u8::try_from(((x + y) * 160) / (GB_CAMERA_WIDTH + GB_CAMERA_HEIGHT))
                            .unwrap_or(160)
                    }
                }
            };
            out[y * GB_CAMERA_WIDTH + x] = value;
        }
    }
    out
}

/// Convert and resample a raw host image to canonical `128 × 112` `L8` using pure integer math.
///
/// # Errors
/// Rejects zero or oversized dimensions and mismatched pixel buffer lengths.
pub fn normalize_to_camera_frame(
    image: &RawHostImage,
    filter: ResampleFilter,
) -> Result<Box<[u8; GB_CAMERA_PIXELS]>, GbCameraError> {
    if image.width == 0
        || image.height == 0
        || image.width > MAX_SOURCE_DIM
        || image.height > MAX_SOURCE_DIM
    {
        return Err(GbCameraError::InvalidImage("image dimensions out of range"));
    }
    let width = usize::try_from(image.width)
        .map_err(|_| GbCameraError::InvalidImage("image width overflow"))?;
    let height = usize::try_from(image.height)
        .map_err(|_| GbCameraError::InvalidImage("image height overflow"))?;
    let bpp = image.format.bytes_per_pixel();
    let expected = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(bpp))
        .ok_or(GbCameraError::InvalidImage("image byte size overflow"))?;
    if image.pixels.len() != expected {
        return Err(GbCameraError::InvalidImage("pixel buffer length mismatch"));
    }

    if width == GB_CAMERA_WIDTH && height == GB_CAMERA_HEIGHT && image.format == PixelFormat::L8 {
        let mut out = Box::new([0u8; GB_CAMERA_PIXELS]);
        out.copy_from_slice(&image.pixels);
        return Ok(out);
    }

    let luma = to_luma_plane(image, width * height);
    Ok(match filter {
        ResampleFilter::Nearest => resample_nearest(&luma, width, height),
        ResampleFilter::Bilinear => resample_bilinear(&luma, width, height),
    })
}

fn to_luma_plane(image: &RawHostImage, count: usize) -> Vec<u8> {
    match image.format {
        PixelFormat::L8 => image.pixels.clone(),
        PixelFormat::Rgb8 => {
            let mut out = Vec::with_capacity(count);
            for chunk in image.pixels.chunks_exact(3) {
                out.push(rgb_to_l8(chunk[0], chunk[1], chunk[2]));
            }
            out
        }
        PixelFormat::Rgba8 => {
            let mut out = Vec::with_capacity(count);
            for chunk in image.pixels.chunks_exact(4) {
                out.push(rgb_to_l8(chunk[0], chunk[1], chunk[2]));
            }
            out
        }
    }
}

fn resample_nearest(src: &[u8], width: usize, height: usize) -> Box<[u8; GB_CAMERA_PIXELS]> {
    let mut out = Box::new([0u8; GB_CAMERA_PIXELS]);
    for dy in 0..GB_CAMERA_HEIGHT {
        let sy = (((dy * 2 + 1) * height) / (GB_CAMERA_HEIGHT * 2)).min(height - 1);
        for dx in 0..GB_CAMERA_WIDTH {
            let sx = (((dx * 2 + 1) * width) / (GB_CAMERA_WIDTH * 2)).min(width - 1);
            out[dy * GB_CAMERA_WIDTH + dx] = src[sy * width + sx];
        }
    }
    out
}

fn resample_bilinear(src: &[u8], width: usize, height: usize) -> Box<[u8; GB_CAMERA_PIXELS]> {
    let mut out = Box::new([0u8; GB_CAMERA_PIXELS]);
    let src_max_x = u64::try_from(width - 1).unwrap_or(0);
    let src_max_y = u64::try_from(height - 1).unwrap_or(0);
    let dst_max_width = u64::try_from(GB_CAMERA_WIDTH - 1).unwrap_or(1);
    let dst_max_height = u64::try_from(GB_CAMERA_HEIGHT - 1).unwrap_or(1);

    for dy in 0..GB_CAMERA_HEIGHT {
        let pos_y = (u64::try_from(dy).unwrap_or(0) * src_max_y * 65_536) / dst_max_height;
        let y0 = usize::try_from(pos_y >> 16).unwrap_or(0);
        let y1 = (y0 + 1).min(height - 1);
        let fy = pos_y & 0xffff;
        let iy = 65_536 - fy;
        for dx in 0..GB_CAMERA_WIDTH {
            let pos_x = (u64::try_from(dx).unwrap_or(0) * src_max_x * 65_536) / dst_max_width;
            let x0 = usize::try_from(pos_x >> 16).unwrap_or(0);
            let x1 = (x0 + 1).min(width - 1);
            let fx = pos_x & 0xffff;
            let ix = 65_536 - fx;

            let p00 = u64::from(src[y0 * width + x0]);
            let p10 = u64::from(src[y0 * width + x1]);
            let p01 = u64::from(src[y1 * width + x0]);
            let p11 = u64::from(src[y1 * width + x1]);

            let top = p00 * ix + p10 * fx;
            let bot = p01 * ix + p11 * fx;
            let val = (top * iy + bot * fy + (1 << 31)) >> 32;
            out[dy * GB_CAMERA_WIDTH + dx] = u8::try_from(val.min(255)).unwrap_or(255);
        }
    }
    out
}

/// Load and decode a still image file (`PNG`, `PPM`, `PGM`, or raw `128 × 112` `L8`).
///
/// # Errors
/// Returns I/O errors or image format/decoding errors.
pub fn load_image_file(path: &Path) -> Result<RawHostImage, GbCameraError> {
    let bytes = fs::read(path).map_err(|error| GbCameraError::Io(error.to_string()))?;
    decode_image_bytes(&bytes)
}

/// Decode an in-memory still image (`PNG`, `PPM`, `PGM`, or raw `128 × 112` `L8`).
///
/// # Errors
/// Returns [`GbCameraError::UnsupportedFormat`] or [`GbCameraError::InvalidImage`] on bad inputs.
pub fn decode_image_bytes(bytes: &[u8]) -> Result<RawHostImage, GbCameraError> {
    if bytes.starts_with(PNG_SIGNATURE) {
        return decode_png(bytes);
    }
    if bytes.len() >= 2
        && bytes[0] == b'P'
        && matches!(bytes[1], b'2' | b'3' | b'5' | b'6')
        && bytes.get(2).is_some_and(u8::is_ascii_whitespace)
    {
        return decode_pnm(bytes);
    }
    if bytes.len() == GB_CAMERA_PIXELS {
        return Ok(RawHostImage {
            width: u32::try_from(GB_CAMERA_WIDTH).unwrap_or(128),
            height: u32::try_from(GB_CAMERA_HEIGHT).unwrap_or(112),
            format: PixelFormat::L8,
            pixels: bytes.to_vec(),
        });
    }
    Err(GbCameraError::UnsupportedFormat)
}

fn decode_pnm(bytes: &[u8]) -> Result<RawHostImage, GbCameraError> {
    let kind = bytes[1];
    let mut cursor = 2usize;
    let width = next_pnm_u32(bytes, &mut cursor)?;
    let height = next_pnm_u32(bytes, &mut cursor)?;
    let maxval = next_pnm_u32(bytes, &mut cursor)?;
    if width == 0 || height == 0 || width > MAX_SOURCE_DIM || height > MAX_SOURCE_DIM {
        return Err(GbCameraError::InvalidImage("PNM dimensions out of range"));
    }
    if maxval == 0 || maxval > 65_535 {
        return Err(GbCameraError::InvalidImage("PNM maxval out of range"));
    }
    let is_rgb = matches!(kind, b'3' | b'6');
    let channels = if is_rgb { 3usize } else { 1usize };
    let sample_count = usize::try_from(width)
        .ok()
        .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
        .and_then(|px| px.checked_mul(channels))
        .ok_or(GbCameraError::InvalidImage("PNM size overflow"))?;

    let mut pixels = Vec::with_capacity(sample_count);
    if matches!(kind, b'5' | b'6') {
        if cursor >= bytes.len() || !bytes[cursor].is_ascii_whitespace() {
            return Err(GbCameraError::InvalidImage("missing PNM data separator"));
        }
        cursor += 1;
        let payload = bytes
            .get(cursor..)
            .ok_or(GbCameraError::InvalidImage("truncated PNM payload"))?;
        if maxval <= 255 {
            if payload.len() < sample_count {
                return Err(GbCameraError::InvalidImage("truncated binary PNM data"));
            }
            for &sample in &payload[..sample_count] {
                pixels.push(scale_pnm_sample(u32::from(sample), maxval));
            }
        } else {
            let needed = sample_count
                .checked_mul(2)
                .ok_or(GbCameraError::InvalidImage("PNM 16-bit size overflow"))?;
            if payload.len() < needed {
                return Err(GbCameraError::InvalidImage("truncated 16-bit PNM data"));
            }
            for pair in payload[..needed].chunks_exact(2) {
                let sample = u32::from(u16::from_be_bytes([pair[0], pair[1]]));
                pixels.push(scale_pnm_sample(sample, maxval));
            }
        }
    } else {
        for _ in 0..sample_count {
            let sample = next_pnm_u32(bytes, &mut cursor)?;
            pixels.push(scale_pnm_sample(sample, maxval));
        }
    }
    Ok(RawHostImage {
        width,
        height,
        format: if is_rgb {
            PixelFormat::Rgb8
        } else {
            PixelFormat::L8
        },
        pixels,
    })
}

fn scale_pnm_sample(sample: u32, maxval: u32) -> u8 {
    let clamped = sample.min(maxval);
    if maxval == 255 {
        return u8::try_from(clamped).unwrap_or(255);
    }
    let scaled = (u64::from(clamped) * 255 + u64::from(maxval) / 2) / u64::from(maxval);
    u8::try_from(scaled.min(255)).unwrap_or(255)
}

fn next_pnm_u32(bytes: &[u8], cursor: &mut usize) -> Result<u32, GbCameraError> {
    loop {
        while *cursor < bytes.len() && bytes[*cursor].is_ascii_whitespace() {
            *cursor += 1;
        }
        if bytes.get(*cursor) == Some(&b'#') {
            while *cursor < bytes.len() && bytes[*cursor] != b'\n' {
                *cursor += 1;
            }
        } else {
            break;
        }
    }
    let start = *cursor;
    while *cursor < bytes.len() && bytes[*cursor].is_ascii_digit() {
        *cursor += 1;
    }
    if *cursor == start {
        return Err(GbCameraError::InvalidImage("expected PNM integer token"));
    }
    let text = core::str::from_utf8(&bytes[start..*cursor])
        .map_err(|_| GbCameraError::InvalidImage("non-UTF-8 PNM token"))?;
    text.parse::<u32>()
        .map_err(|_| GbCameraError::InvalidImage("invalid PNM integer"))
}

struct PngHeader {
    width: u32,
    height: u32,
    color_type: u8,
}

fn decode_png(bytes: &[u8]) -> Result<RawHostImage, GbCameraError> {
    let mut pos = PNG_SIGNATURE.len();
    let mut header: Option<PngHeader> = None;
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut idat = Vec::new();
    let mut saw_iend = false;

    while pos + 12 <= bytes.len() {
        let len = usize::try_from(u32::from_be_bytes([
            bytes[pos],
            bytes[pos + 1],
            bytes[pos + 2],
            bytes[pos + 3],
        ]))
        .map_err(|_| GbCameraError::InvalidImage("PNG chunk length overflow"))?;
        let chunk_type = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start
            .checked_add(len)
            .ok_or(GbCameraError::InvalidImage("PNG chunk end overflow"))?;
        let next_pos = data_end
            .checked_add(4)
            .ok_or(GbCameraError::InvalidImage("PNG CRC offset overflow"))?;
        if next_pos > bytes.len() {
            return Err(GbCameraError::InvalidImage("truncated PNG chunk"));
        }
        let expected_crc = u32::from_be_bytes([
            bytes[data_end],
            bytes[data_end + 1],
            bytes[data_end + 2],
            bytes[data_end + 3],
        ]);
        if crc32(&bytes[pos + 4..data_end]) != expected_crc {
            return Err(GbCameraError::InvalidImage("PNG chunk CRC mismatch"));
        }
        let data = &bytes[data_start..data_end];
        match chunk_type {
            b"IHDR" => header = Some(parse_png_ihdr(data)?),
            b"PLTE" => {
                if data.len() % 3 != 0 {
                    return Err(GbCameraError::InvalidImage("invalid PNG PLTE length"));
                }
                palette.clear();
                for rgb in data.chunks_exact(3) {
                    palette.push([rgb[0], rgb[1], rgb[2]]);
                }
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => {
                saw_iend = true;
                break;
            }
            _ => {}
        }
        pos = next_pos;
    }

    if !saw_iend {
        return Err(GbCameraError::InvalidImage("missing PNG IEND chunk"));
    }
    let ihdr = header.ok_or(GbCameraError::InvalidImage("missing PNG IHDR chunk"))?;
    decode_png_pixels(&ihdr, &palette, &idat)
}

fn parse_png_ihdr(data: &[u8]) -> Result<PngHeader, GbCameraError> {
    if data.len() != 13 {
        return Err(GbCameraError::InvalidImage("invalid PNG IHDR length"));
    }
    let width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
    let height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
    let bit_depth = data[8];
    let color_type = data[9];
    let compression = data[10];
    let filter_method = data[11];
    let interlace = data[12];

    if width == 0 || height == 0 || width > MAX_SOURCE_DIM || height > MAX_SOURCE_DIM {
        return Err(GbCameraError::InvalidImage("PNG dimensions out of range"));
    }
    if bit_depth != 8 || compression != 0 || filter_method != 0 || interlace != 0 {
        return Err(GbCameraError::InvalidImage(
            "only 8-bit non-interlaced PNG is supported",
        ));
    }
    if !matches!(color_type, 0 | 2 | 3 | 4 | 6) {
        return Err(GbCameraError::InvalidImage("unsupported PNG color type"));
    }
    Ok(PngHeader {
        width,
        height,
        color_type,
    })
}

fn decode_png_pixels(
    ihdr: &PngHeader,
    palette: &[[u8; 3]],
    idat: &[u8],
) -> Result<RawHostImage, GbCameraError> {
    let width = usize::try_from(ihdr.width)
        .map_err(|_| GbCameraError::InvalidImage("PNG width overflow"))?;
    let height = usize::try_from(ihdr.height)
        .map_err(|_| GbCameraError::InvalidImage("PNG height overflow"))?;
    let pixel_count = width
        .checked_mul(height)
        .filter(|&count| count <= MAX_PNG_PIXELS)
        .ok_or(GbCameraError::InvalidImage("PNG pixel count exceeds limit"))?;
    let src_bpp = match ihdr.color_type {
        0 | 3 => 1usize,
        4 => 2usize,
        2 => 3usize,
        6 => 4usize,
        _ => return Err(GbCameraError::InvalidImage("unsupported PNG color type")),
    };
    let stride = width
        .checked_mul(src_bpp)
        .ok_or(GbCameraError::InvalidImage("PNG stride overflow"))?;
    let expected = stride
        .checked_add(1)
        .and_then(|row| row.checked_mul(height))
        .ok_or(GbCameraError::InvalidImage("PNG raw length overflow"))?;

    let raw = inflate_zlib(idat, expected)?;
    if raw.len() != expected {
        return Err(GbCameraError::InvalidImage(
            "decompressed PNG length mismatch",
        ));
    }
    let unfiltered = unfilter_png(&raw, height, stride, src_bpp)?;
    convert_png_rows(ihdr, palette, &unfiltered, pixel_count)
}

fn unfilter_png(
    raw: &[u8],
    height: usize,
    stride: usize,
    bpp: usize,
) -> Result<Vec<u8>, GbCameraError> {
    let mut out = vec![0u8; height * stride];
    let mut prev = vec![0u8; stride];
    for row in 0..height {
        let src_start = row * (stride + 1);
        let filter = raw[src_start];
        let scanline = &raw[src_start + 1..src_start + 1 + stride];
        let dst = &mut out[row * stride..(row + 1) * stride];
        for i in 0..stride {
            let left = if i >= bpp { dst[i - bpp] } else { 0 };
            let above = prev[i];
            let diag = if i >= bpp { prev[i - bpp] } else { 0 };
            let predictor = match filter {
                0 => 0,
                1 => left,
                2 => above,
                3 => u8::try_from(u16::midpoint(u16::from(left), u16::from(above))).unwrap_or(0),
                4 => paeth_predictor(left, above, diag),
                _ => return Err(GbCameraError::InvalidImage("unknown PNG filter type")),
            };
            dst[i] = scanline[i].wrapping_add(predictor);
        }
        prev.copy_from_slice(dst);
    }
    Ok(out)
}

fn paeth_predictor(a: u8, b: u8, c: u8) -> u8 {
    let ai = i32::from(a);
    let bi = i32::from(b);
    let ci = i32::from(c);
    let p = ai + bi - ci;
    let pa = (p - ai).abs();
    let pb = (p - bi).abs();
    let pc = (p - ci).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn convert_png_rows(
    ihdr: &PngHeader,
    palette: &[[u8; 3]],
    unfiltered: &[u8],
    pixel_count: usize,
) -> Result<RawHostImage, GbCameraError> {
    match ihdr.color_type {
        0 => Ok(RawHostImage {
            width: ihdr.width,
            height: ihdr.height,
            format: PixelFormat::L8,
            pixels: unfiltered.to_vec(),
        }),
        2 => Ok(RawHostImage {
            width: ihdr.width,
            height: ihdr.height,
            format: PixelFormat::Rgb8,
            pixels: unfiltered.to_vec(),
        }),
        3 => {
            let mut pixels = Vec::with_capacity(pixel_count * 3);
            for &idx in unfiltered {
                let rgb = palette
                    .get(usize::from(idx))
                    .ok_or(GbCameraError::InvalidImage(
                        "PNG palette index out of bounds",
                    ))?;
                pixels.extend_from_slice(rgb);
            }
            Ok(RawHostImage {
                width: ihdr.width,
                height: ihdr.height,
                format: PixelFormat::Rgb8,
                pixels,
            })
        }
        4 => {
            let mut pixels = Vec::with_capacity(pixel_count);
            for pair in unfiltered.chunks_exact(2) {
                pixels.push(pair[0]);
            }
            Ok(RawHostImage {
                width: ihdr.width,
                height: ihdr.height,
                format: PixelFormat::L8,
                pixels,
            })
        }
        6 => Ok(RawHostImage {
            width: ihdr.width,
            height: ihdr.height,
            format: PixelFormat::Rgba8,
            pixels: unfiltered.to_vec(),
        }),
        _ => Err(GbCameraError::InvalidImage("unsupported PNG color type")),
    }
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    nbits: u8,
}

impl<'a> BitReader<'a> {
    const fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            nbits: 0,
        }
    }

    fn read_bits(&mut self, count: u8) -> Result<u32, GbCameraError> {
        while self.nbits < count {
            let byte = *self
                .data
                .get(self.pos)
                .ok_or(GbCameraError::InvalidImage("truncated deflate bitstream"))?;
            self.pos += 1;
            self.buf |= u32::from(byte) << self.nbits;
            self.nbits += 8;
        }
        let mask = if count == 32 {
            u32::MAX
        } else {
            (1u32 << count) - 1
        };
        let value = self.buf & mask;
        self.buf >>= count;
        self.nbits -= count;
        Ok(value)
    }

    fn align_byte(&mut self) {
        let drop = self.nbits & 7;
        self.buf >>= drop;
        self.nbits -= drop;
    }

    fn read_u16_le(&mut self) -> Result<u16, GbCameraError> {
        self.align_byte();
        let lo = self.read_bits(8)?;
        let hi = self.read_bits(8)?;
        u16::try_from(lo | (hi << 8))
            .map_err(|_| GbCameraError::InvalidImage("deflate u16 overflow"))
    }
}

struct HuffmanTree {
    counts: [u16; 16],
    first_code: [u32; 16],
    first_symbol: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffmanTree {
    fn from_lengths(lengths: &[u8]) -> Result<Self, GbCameraError> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len > 15 {
                return Err(GbCameraError::InvalidImage("huffman code length > 15"));
            }
            if len > 0 {
                counts[usize::from(len)] = counts[usize::from(len)]
                    .checked_add(1)
                    .ok_or(GbCameraError::InvalidImage("huffman count overflow"))?;
            }
        }
        let mut first_code = [0u32; 16];
        let mut first_symbol = [0u16; 16];
        let mut code = 0u32;
        let mut total = 0u16;
        for bits in 1..=15usize {
            code = (code + u32::from(counts[bits - 1])) << 1;
            first_code[bits] = code;
            first_symbol[bits] = total;
            total = total
                .checked_add(counts[bits])
                .ok_or(GbCameraError::InvalidImage("huffman symbol count overflow"))?;
        }
        let mut offsets = first_symbol;
        let mut symbols = vec![0u16; usize::from(total)];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let slot = usize::from(offsets[usize::from(len)]);
                offsets[usize::from(len)] += 1;
                symbols[slot] = u16::try_from(sym)
                    .map_err(|_| GbCameraError::InvalidImage("huffman symbol index overflow"))?;
            }
        }
        Ok(Self {
            counts,
            first_code,
            first_symbol,
            symbols,
        })
    }

    fn decode(&self, bits: &mut BitReader<'_>) -> Result<u16, GbCameraError> {
        let mut code = 0u32;
        for len in 1..=15usize {
            code = (code << 1) | bits.read_bits(1)?;
            let count = u32::from(self.counts[len]);
            let first = self.first_code[len];
            if code >= first && code - first < count {
                let delta = usize::try_from(code - first)
                    .map_err(|_| GbCameraError::InvalidImage("huffman index overflow"))?;
                let idx = usize::from(self.first_symbol[len]) + delta;
                return self
                    .symbols
                    .get(idx)
                    .copied()
                    .ok_or(GbCameraError::InvalidImage("corrupt huffman table"));
            }
        }
        Err(GbCameraError::InvalidImage("invalid huffman code"))
    }
}

fn inflate_zlib(data: &[u8], max_out: usize) -> Result<Vec<u8>, GbCameraError> {
    if data.len() < 6 {
        return Err(GbCameraError::InvalidImage("truncated zlib stream"));
    }
    let cmf = data[0];
    let flg = data[1];
    if (cmf & 0x0f) != 8 || (u16::from(cmf) * 256 + u16::from(flg)) % 31 != 0 || (flg & 0x20) != 0 {
        return Err(GbCameraError::InvalidImage("invalid zlib header"));
    }
    let body = &data[2..data.len() - 4];
    let expected_adler = u32::from_be_bytes([
        data[data.len() - 4],
        data[data.len() - 3],
        data[data.len() - 2],
        data[data.len() - 1],
    ]);

    let mut bits = BitReader::new(body);
    let mut out = Vec::with_capacity(max_out.min(65_536));
    loop {
        let bfinal = bits.read_bits(1)?;
        let btype = bits.read_bits(2)?;
        match btype {
            0 => inflate_stored(&mut bits, &mut out, max_out)?,
            1 => {
                let (lit, dist) = fixed_huffman_trees()?;
                inflate_huffman(&mut bits, &lit, &dist, &mut out, max_out)?;
            }
            2 => {
                let (lit, dist) = read_dynamic_trees(&mut bits)?;
                inflate_huffman(&mut bits, &lit, &dist, &mut out, max_out)?;
            }
            _ => return Err(GbCameraError::InvalidImage("reserved deflate block type")),
        }
        if bfinal != 0 {
            break;
        }
    }
    if adler32(&out) != expected_adler {
        return Err(GbCameraError::InvalidImage("zlib adler32 mismatch"));
    }
    Ok(out)
}

fn inflate_stored(
    bits: &mut BitReader<'_>,
    out: &mut Vec<u8>,
    max_out: usize,
) -> Result<(), GbCameraError> {
    let len = bits.read_u16_le()?;
    let nlen = bits.read_u16_le()?;
    if (len ^ 0xffff) != nlen {
        return Err(GbCameraError::InvalidImage("corrupt stored deflate block"));
    }
    let count = usize::from(len);
    if out.len().saturating_add(count) > max_out {
        return Err(GbCameraError::InvalidImage(
            "deflate output exceeds image size",
        ));
    }
    for _ in 0..count {
        out.push(u8::try_from(bits.read_bits(8)?).unwrap_or(0));
    }
    Ok(())
}

fn fixed_huffman_trees() -> Result<(HuffmanTree, HuffmanTree), GbCameraError> {
    let mut lit_lens = [0u8; 288];
    lit_lens[..144].fill(8);
    lit_lens[144..256].fill(9);
    lit_lens[256..280].fill(7);
    lit_lens[280..288].fill(8);
    let dist_lens = [5u8; 32];
    Ok((
        HuffmanTree::from_lengths(&lit_lens)?,
        HuffmanTree::from_lengths(&dist_lens)?,
    ))
}

fn read_dynamic_trees(
    bits: &mut BitReader<'_>,
) -> Result<(HuffmanTree, HuffmanTree), GbCameraError> {
    let hlit = usize::try_from(bits.read_bits(5)? + 257).unwrap_or(257);
    let hdist = usize::try_from(bits.read_bits(5)? + 1).unwrap_or(1);
    let hclen = usize::try_from(bits.read_bits(4)? + 4).unwrap_or(4);
    let mut cl_lens = [0u8; 19];
    for &idx in &CL_ORDER[..hclen] {
        cl_lens[idx] = u8::try_from(bits.read_bits(3)?).unwrap_or(0);
    }
    let cl_tree = HuffmanTree::from_lengths(&cl_lens)?;
    let total = hlit + hdist;
    let mut lengths = Vec::with_capacity(total);
    while lengths.len() < total {
        let sym = cl_tree.decode(bits)?;
        match sym {
            0..=15 => lengths.push(u8::try_from(sym).unwrap_or(0)),
            16 => {
                let prev = *lengths
                    .last()
                    .ok_or(GbCameraError::InvalidImage("repeat with no prior code"))?;
                let repeat = usize::try_from(bits.read_bits(2)? + 3).unwrap_or(3);
                lengths.resize(lengths.len() + repeat, prev);
            }
            17 => {
                let repeat = usize::try_from(bits.read_bits(3)? + 3).unwrap_or(3);
                lengths.resize(lengths.len() + repeat, 0);
            }
            18 => {
                let repeat = usize::try_from(bits.read_bits(7)? + 11).unwrap_or(11);
                lengths.resize(lengths.len() + repeat, 0);
            }
            _ => return Err(GbCameraError::InvalidImage("invalid code-length symbol")),
        }
    }
    if lengths.len() != total {
        return Err(GbCameraError::InvalidImage("code-length table overshoot"));
    }
    Ok((
        HuffmanTree::from_lengths(&lengths[..hlit])?,
        HuffmanTree::from_lengths(&lengths[hlit..])?,
    ))
}

fn inflate_huffman(
    bits: &mut BitReader<'_>,
    lit_tree: &HuffmanTree,
    dist_tree: &HuffmanTree,
    out: &mut Vec<u8>,
    max_out: usize,
) -> Result<(), GbCameraError> {
    loop {
        let sym = lit_tree.decode(bits)?;
        match sym {
            0..=255 => {
                if out.len() >= max_out {
                    return Err(GbCameraError::InvalidImage(
                        "deflate output exceeds image size",
                    ));
                }
                out.push(u8::try_from(sym).unwrap_or(0));
            }
            256 => return Ok(()),
            257..=285 => {
                let lidx = usize::from(sym - 257);
                let length = usize::from(LEN_BASE[lidx])
                    + usize::try_from(bits.read_bits(LEN_EXTRA[lidx])?).unwrap_or(0);
                let dsym = usize::from(dist_tree.decode(bits)?);
                if dsym >= DIST_BASE.len() {
                    return Err(GbCameraError::InvalidImage("invalid deflate distance code"));
                }
                let dist = usize::from(DIST_BASE[dsym])
                    + usize::try_from(bits.read_bits(DIST_EXTRA[dsym])?).unwrap_or(0);
                if dist == 0 || dist > out.len() || out.len().saturating_add(length) > max_out {
                    return Err(GbCameraError::InvalidImage("invalid deflate backreference"));
                }
                for _ in 0..length {
                    let byte = out[out.len() - dist];
                    out.push(byte);
                }
            }
            _ => return Err(GbCameraError::InvalidImage("invalid literal/length symbol")),
        }
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in bytes {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockWebcam {
        image: RawHostImage,
        calls: usize,
    }

    impl WebcamBackend for MockWebcam {
        fn devices(&self) -> Vec<String> {
            vec![String::from("mock-cam-0")]
        }

        fn capture(&mut self, device: Option<&str>) -> Result<RawHostImage, GbCameraError> {
            if device == Some("missing") {
                return Err(GbCameraError::WebcamUnavailable(String::from("not found")));
            }
            self.calls += 1;
            Ok(self.image.clone())
        }
    }

    fn push_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    fn make_stored_png_rgb(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
        let mut png = PNG_SIGNATURE.to_vec();
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        push_png_chunk(&mut png, b"IHDR", &ihdr);

        let stride = usize::try_from(width).unwrap() * 3;
        let mut raw = Vec::new();
        for row in rgb.chunks_exact(stride) {
            raw.push(0);
            raw.extend_from_slice(row);
        }
        let mut zlib = vec![0x78, 0x01];
        zlib.push(1); // BFINAL=1, BTYPE=00 (stored)
        let len = u16::try_from(raw.len()).unwrap();
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(len ^ 0xffff).to_le_bytes());
        zlib.extend_from_slice(&raw);
        zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
        push_png_chunk(&mut png, b"IDAT", &zlib);
        push_png_chunk(&mut png, b"IEND", &[]);
        png
    }

    #[test]
    fn test_patterns_and_integer_resampling_are_deterministic() {
        let a = render_test_pattern(TestPattern::GradientBars);
        let b = render_test_pattern(TestPattern::GradientBars);
        assert_eq!(a, b);
        assert_ne!(a, render_test_pattern(TestPattern::Checkerboard));
        assert_ne!(a, render_test_pattern(TestPattern::Crosshair));

        let solid = RawHostImage {
            width: 4,
            height: 4,
            format: PixelFormat::Rgb8,
            pixels: [120u8, 120, 120].repeat(16),
        };
        let nearest = normalize_to_camera_frame(&solid, ResampleFilter::Nearest).unwrap();
        let bilinear = normalize_to_camera_frame(&solid, ResampleFilter::Bilinear).unwrap();
        assert!(nearest.iter().all(|&p| p == 120));
        assert!(bilinear.iter().all(|&p| p == 120));
    }

    #[test]
    fn decodes_raw_ppm_pgm_and_png_into_canonical_l8_frames() {
        let raw_bytes = vec![0x66u8; GB_CAMERA_PIXELS];
        let raw = decode_image_bytes(&raw_bytes).unwrap();
        assert_eq!(
            normalize_to_camera_frame(&raw, ResampleFilter::Nearest).unwrap()[0],
            0x66
        );

        let ppm = b"P6\n# comment\n2 2\n255\n\xff\x00\x00\x00\xff\x00\x00\x00\xff\xff\xff\xff";
        let decoded_ppm = decode_image_bytes(ppm).unwrap();
        assert_eq!((decoded_ppm.width, decoded_ppm.height), (2, 2));
        let frame = normalize_to_camera_frame(&decoded_ppm, ResampleFilter::Nearest).unwrap();
        assert_eq!(frame[0], rgb_to_l8(255, 0, 0));
        assert_eq!(frame[GB_CAMERA_WIDTH - 1], rgb_to_l8(0, 255, 0));
        assert_eq!(
            frame[(GB_CAMERA_HEIGHT - 1) * GB_CAMERA_WIDTH],
            rgb_to_l8(0, 0, 255)
        );
        assert_eq!(frame[GB_CAMERA_PIXELS - 1], 255);

        let pgm = b"P2\n2 1\n15\n0 15\n";
        let decoded_pgm = decode_image_bytes(pgm).unwrap();
        assert_eq!(decoded_pgm.pixels, vec![0, 255]);

        let png = make_stored_png_rgb(2, 2, &[255, 255, 255, 0, 0, 0, 0, 0, 0, 255, 255, 255]);
        let decoded_png = decode_image_bytes(&png).unwrap();
        assert_eq!((decoded_png.width, decoded_png.height), (2, 2));
        let png_frame = normalize_to_camera_frame(&decoded_png, ResampleFilter::Nearest).unwrap();
        assert_eq!(png_frame[0], 255);
        assert_eq!(png_frame[GB_CAMERA_WIDTH - 1], 0);
        assert_eq!(png_frame[GB_CAMERA_PIXELS - 1], 255);

        let mut corrupt_png = png;
        let last = corrupt_png.len() - 1;
        corrupt_png[last] ^= 0x01;
        assert_eq!(
            decode_image_bytes(&corrupt_png),
            Err(GbCameraError::InvalidImage("PNG chunk CRC mismatch"))
        );
    }

    #[test]
    fn host_webcam_backend_reports_unavailable_and_supports_pluggable_drivers() {
        let mut unavailable = GbCameraHost::new(GbCameraSource::Webcam {
            device: Some(String::from("video0")),
            filter: ResampleFilter::Bilinear,
        });
        assert!(matches!(
            unavailable.acquire_frame(),
            Err(GbCameraError::WebcamUnavailable(_))
        ));

        let mock = MockWebcam {
            image: RawHostImage {
                width: 2,
                height: 2,
                format: PixelFormat::L8,
                pixels: vec![10, 20, 30, 40],
            },
            calls: 0,
        };
        let mut host = GbCameraHost::with_backend(
            GbCameraSource::Webcam {
                device: Some(String::from("mock-cam-0")),
                filter: ResampleFilter::Nearest,
            },
            mock,
        );
        let frame = host.acquire_frame().unwrap();
        assert_eq!(frame[0], 10);
        assert_eq!(frame[GB_CAMERA_PIXELS - 1], 40);
        assert_eq!(host.backend().calls, 1);
    }
}
