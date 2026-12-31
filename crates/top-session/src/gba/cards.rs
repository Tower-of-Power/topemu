// SPDX-License-Identifier: MPL-2.0
//! Host-side e-Reader card import and conversion (ADR-0034).

use alloc::{boxed::Box, vec, vec::Vec};

use sha2::{Digest, Sha256};
use top_core::gba::{CardId, CartInput, GbaCut, GbaExt, GbaInput, InputError};

use super::GbaSession;

pub use top_core::gba::cart::ereader::Swipe;

mod bitmap;
mod ecc;

const GEOMETRIES: [Geometry; 2] = [Geometry { blocks: 18 }, Geometry { blocks: 28 }];
const RAW_BLOCK: usize = 104;
const RAW_FIELD: usize = RAW_BLOCK - 2;
const DATA: usize = 48;
const CODEWORD: usize = 64;

#[derive(Clone, Copy)]
struct Geometry {
    blocks: usize,
}

impl Geometry {
    const fn short(self) -> bool {
        self.blocks == 18
    }
    const fn depth(self) -> usize {
        if self.short() { 28 } else { 44 }
    }
    const fn width(self) -> usize {
        35 * self.blocks + 5
    }
    const fn raw_len(self) -> usize {
        RAW_BLOCK * self.blocks
    }
    const fn bin_len(self) -> usize {
        DATA * self.depth()
    }
    const fn block_header(self) -> [u8; 8] {
        if self.short() {
            [0, 2, 0, 1, 64, 16, 0, 28]
        } else {
            [0, 3, 0, 25, 64, 16, 0, 44]
        }
    }
}

/// Parser selection for card import.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CardFormat {
    #[default]
    Auto,
    Raw,
    Bin,
    LegacyBin {
        primary_type: Option<u8>,
    },
    Bmp,
    /// Keep a geometrically valid BMP even when the codewords cannot be repaired.
    DamagedBmp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardError {
    Format,
    Ambiguous,
    Geometry,
    Header { strip: usize },
    DataChecksum { strip: usize },
    Codeword { strip: usize, fragment: usize },
    BlockHeader { strip: usize },
}

/// A strip with validated/corrected codewords and its optical swipe.
/// Damaged optical imports may carry no repaired representation.
pub struct CardStrip {
    swipe: Swipe,
    bin: Option<Box<[u8]>>,
    raw: Option<Box<[u8]>>,
    global_checksum_ok: bool,
}

impl CardStrip {
    #[must_use]
    pub const fn swipe(&self) -> &Swipe {
        &self.swipe
    }

    #[must_use]
    pub fn full_bin(&self) -> Option<&[u8]> {
        self.bin.as_deref()
    }

    #[must_use]
    pub fn raw(&self) -> Option<&[u8]> {
        self.raw.as_deref()
    }

    #[must_use]
    pub const fn global_checksum_ok(&self) -> bool {
        self.global_checksum_ok
    }

    /// Export the optical image as an uncompressed Windows 1-bpp BMP.
    #[must_use]
    pub fn bmp(&self) -> Vec<u8> {
        bitmap::export(self.swipe.bytes(), self.swipe.bytes().len() / 40)
    }

    /// Export the repaired RAW data as a BMP, when recoverable.
    #[must_use]
    pub fn repaired_bmp(&self) -> Option<Vec<u8>> {
        let raw = self.raw()?;
        let geometry = GEOMETRIES.into_iter().find(|g| g.raw_len() == raw.len())?;
        Some(bitmap::export(
            &bitmap::render(geometry, raw),
            geometry.width().div_ceil(8),
        ))
    }

    /// Export the reduced header representation, which loses full BIN metadata.
    #[must_use]
    pub fn legacy_bin(&self) -> Option<Vec<u8>> {
        let bin = self.full_bin()?;
        let mut legacy: Vec<_> = LEGACY_FIELDS.iter().map(|&offset| bin[offset]).collect();
        legacy.extend_from_slice(&bin[DATA..]);
        Some(legacy)
    }
}

fn make_swipe(dots: Box<[u8]>) -> Result<Swipe, CardError> {
    let id = CardId {
        len: dots.len() as u64,
        sha256: Sha256::digest(&dots).into(),
    };
    Swipe::from_attachment(id, dots).map_err(|_| CardError::Geometry)
}

/// Import a file as ordered swipes. RAW and full BIN can contain multiple strips.
///
/// # Errors
/// Returns the first invalid layer or refuses ambiguous segmentation.
pub fn import(bytes: &[u8], format: CardFormat) -> Result<Vec<CardStrip>, CardError> {
    match format {
        CardFormat::Raw => segmented(bytes, true),
        CardFormat::Bin => {
            if GEOMETRIES.iter().any(|g| g.bin_len() - 36 == bytes.len()) {
                legacy(bytes, None, true).map(|strip| vec![strip])
            } else {
                segmented(bytes, false)
            }
        }
        CardFormat::LegacyBin { primary_type } => {
            legacy(bytes, primary_type, false).map(|strip| vec![strip])
        }
        CardFormat::Bmp | CardFormat::DamagedBmp => {
            bmp(bytes, format == CardFormat::DamagedBmp).map(|strip| vec![strip])
        }
        CardFormat::Auto if bytes.starts_with(b"BM") => bmp(bytes, false).map(|strip| vec![strip]),
        CardFormat::Auto => match (segmented(bytes, true), import(bytes, CardFormat::Bin)) {
            (Ok(_), Ok(_)) | (Err(CardError::Ambiguous), _) | (_, Err(CardError::Ambiguous)) => {
                Err(CardError::Ambiguous)
            }
            (Ok(strips), Err(_)) | (Err(_), Ok(strips)) => Ok(strips),
            (Err(CardError::Format), Err(error)) | (Err(error), Err(_)) => Err(error),
        },
    }
}

// The file offsets form a forward-only graph. Count valid paths up to two
// and retain a predecessor for reconstruction once there is exactly one.
fn segmented(bytes: &[u8], raw: bool) -> Result<Vec<CardStrip>, CardError> {
    let unit = if raw { RAW_BLOCK } else { DATA };
    if bytes.is_empty() || bytes.len() % unit != 0 {
        return Err(CardError::Format);
    }
    let end = bytes.len() / unit;
    let mut paths = vec![(0u8, 0usize, None); end + 1];
    paths[0].0 = 1;
    let mut failure = (0, CardError::Format);
    for i in 0..end {
        let (count, strip, _) = paths[i];
        if count == 0 {
            continue;
        }
        for g in GEOMETRIES {
            let len = if raw { g.raw_len() } else { g.bin_len() };
            let next = i + len / unit;
            let Some(path) = paths.get_mut(next) else {
                continue;
            };
            let candidate = &bytes[i * unit..next * unit];
            let checked = if raw {
                // Check the header before allocating a candidate correction buffer.
                block_header(candidate, &[], g)
                    .ok_or(CardError::BlockHeader { strip })
                    .and_then(|header| decode_raw(&mut candidate.to_vec(), &[], g, strip, header))
                    .map(|_| ())
            } else {
                validate_bin(candidate, g, strip).map(|_| ())
            };
            match checked {
                Ok(()) => {
                    let total = (path.0 + count).min(2);
                    *path = (total, strip + 1, Some((i, g)));
                }
                Err(error) => {
                    let detail = |error| match error {
                        CardError::Codeword { .. } | CardError::DataChecksum { .. } => 2,
                        CardError::Format => 0,
                        _ => 1,
                    };
                    if (i, detail(error)) > (failure.0, detail(failure.1)) {
                        failure = (i, error);
                    }
                }
            }
        }
    }
    match paths[end].0 {
        0 => return Err(failure.1),
        1 => {}
        _ => return Err(CardError::Ambiguous),
    }
    let mut offsets = Vec::new();
    let mut next = end;
    while let Some((i, g)) = paths[next].2 {
        offsets.push((g, &bytes[i * unit..next * unit]));
        next = i;
    }
    offsets
        .into_iter()
        .rev()
        .enumerate()
        .map(|(index, (g, candidate))| {
            if raw {
                from_raw(candidate.to_vec(), &[], g, index, None)
            } else {
                from_bin(candidate.to_vec(), g, index)
            }
        })
        .collect()
}

fn block_header(raw: &[u8], erased: &[bool], g: Geometry) -> Option<[u8; 24]> {
    let mut header = [0; 24];
    let mut missing = [true; 24];
    let mut conflicting = [false; 24];
    for b in 0..g.blocks {
        for lane in 0..2 {
            let at = RAW_BLOCK * b + lane;
            if erased.get(at) == Some(&true) {
                continue;
            }
            let i = (2 * b + lane) % 24;
            if missing[i] {
                header[i] = raw[at];
                missing[i] = false;
            } else if header[i] != raw[at] {
                conflicting[i] = true;
            }
        }
    }
    for (missing, conflicting) in missing.iter_mut().zip(conflicting) {
        *missing |= conflicting;
    }
    ecc::decode(&mut header, &missing)?;
    header.starts_with(&g.block_header()).then_some(header)
}

const fn raw_offset(fragment: usize, byte: usize, depth: usize) -> usize {
    let k = byte * depth + fragment;
    RAW_BLOCK * (k / RAW_FIELD) + 2 + k % RAW_FIELD
}

fn from_raw(
    mut raw: Vec<u8>,
    erased: &[bool],
    g: Geometry,
    strip: usize,
    original: Option<Swipe>,
) -> Result<CardStrip, CardError> {
    let header = block_header(&raw, erased, g).ok_or(CardError::BlockHeader { strip })?;
    let (bin, global_checksum_ok) = decode_raw(&mut raw, erased, g, strip, header)?;
    let swipe = match original {
        Some(swipe) => swipe,
        None => make_swipe(bitmap::render(g, &raw))?,
    };
    Ok(CardStrip {
        swipe,
        bin: Some(bin.into_boxed_slice()),
        raw: Some(raw.into_boxed_slice()),
        global_checksum_ok,
    })
}

fn decode_raw(
    raw: &mut [u8],
    erased: &[bool],
    g: Geometry,
    strip: usize,
    header: [u8; 24],
) -> Result<(Vec<u8>, bool), CardError> {
    for (b, block) in raw.chunks_exact_mut(RAW_BLOCK).enumerate() {
        let i = (2 * b) % 24;
        block[..2].copy_from_slice(&header[i..i + 2]);
    }
    let mut bin = Vec::with_capacity(g.bin_len());
    for fragment in 0..g.depth() {
        let offsets =
            core::array::from_fn::<_, CODEWORD, _>(|j| raw_offset(fragment, j, g.depth()));
        let mut word = offsets.map(|i| raw[i]);
        let missing = offsets.map(|i| erased.get(i) == Some(&true));
        ecc::decode(&mut word, &missing).ok_or(CardError::Codeword { strip, fragment })?;
        for (i, byte) in offsets.into_iter().zip(word) {
            raw[i] = byte;
        }
        bin.extend_from_slice(&word[..DATA]);
    }
    let global_checksum_ok = validate_bin(&bin, g, strip)?;
    Ok((bin, global_checksum_ok))
}

fn from_bin(bin: Vec<u8>, g: Geometry, strip: usize) -> Result<CardStrip, CardError> {
    let global_checksum_ok = validate_bin(&bin, g, strip)?;
    let mut raw = vec![0; g.raw_len()];
    let mut header = [0; 24];
    header[..8].copy_from_slice(&g.block_header());
    ecc::encode(&mut header);
    for (b, block) in raw.chunks_exact_mut(RAW_BLOCK).enumerate() {
        let i = (2 * b) % 24;
        block[..2].copy_from_slice(&header[i..i + 2]);
    }
    for (f, fragment) in bin.chunks_exact(DATA).enumerate() {
        let mut word = [0; CODEWORD];
        word[..DATA].copy_from_slice(fragment);
        ecc::encode(&mut word);
        for (j, byte) in word.into_iter().enumerate() {
            raw[raw_offset(f, j, g.depth())] = byte;
        }
    }
    let swipe = make_swipe(bitmap::render(g, &raw))?;
    Ok(CardStrip {
        swipe,
        bin: Some(bin.into_boxed_slice()),
        raw: Some(raw.into_boxed_slice()),
        global_checksum_ok,
    })
}

fn checksums(bin: &[u8]) -> ([u8; 2], u8) {
    let sum = bin[DATA..].chunks_exact(2).fold(0u16, |sum, pair| {
        sum.wrapping_add(u16::from_be_bytes([pair[0], pair[1]]))
    });
    let header = bin[12] ^ bin[13] ^ bin[16] ^ bin[17] ^ xor(&bin[38..46]);
    ((!sum).to_be_bytes(), header)
}

fn xor(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |acc, &b| acc ^ b)
}

fn global(bin: &[u8]) -> u8 {
    !bin[..47]
        .iter()
        .copied()
        .chain(bin[DATA..].chunks_exact(DATA).map(xor))
        .fold(0u8, u8::wrapping_add)
}

fn validate_bin(bin: &[u8], g: Geometry, strip: usize) -> Result<bool, CardError> {
    if bin[..3] != [0, 48, 1]
        || &bin[26..34] != b"NINTENDO"
        || usize::from(u16::from_be_bytes([bin[6], bin[7]])) != g.bin_len() - DATA
        || bin[14] != if g.short() { 2 } else { 1 }
    {
        return Err(CardError::Header { strip });
    }
    let (data, header) = checksums(bin);
    if bin[19..21] != data || bin[46] != header {
        return Err(CardError::DataChecksum { strip });
    }
    Ok(bin[47] == global(bin))
}

const LEGACY_FIELDS: [usize; 12] = [13, 12, 16, 17, 38, 39, 40, 41, 42, 43, 44, 45];

fn legacy(bytes: &[u8], primary: Option<u8>, auto: bool) -> Result<CardStrip, CardError> {
    let g = GEOMETRIES
        .into_iter()
        .find(|g| g.bin_len() - 36 == bytes.len())
        .ok_or(CardError::Format)?;
    let mut bin = vec![0; g.bin_len()];
    bin[..12].copy_from_slice(&[
        0,
        48,
        1,
        primary.unwrap_or(if g.short() { 1 } else { 2 }),
        0,
        1,
        0,
        0,
        0,
        0,
        16,
        18,
    ]);
    bin[6..8].copy_from_slice(&if g.short() { 0x0510_u16 } else { 0x0810 }.to_be_bytes());
    bin[14] = if g.short() { 2 } else { 1 };
    bin[18] = 16;
    bin[21..38].copy_from_slice(b"\x19\0\0\0\x08NINTENDO\0\x22\0\x09");
    for (index, &offset) in LEGACY_FIELDS.iter().enumerate() {
        bin[offset] = bytes[index];
    }
    let region = bin[13] & 15;
    let number = (bin[38] >> 1) & 15;
    let count = (bin[38] >> 5) | ((bin[39] & 1) << 3);
    let card_type = (bin[3] & 1) << 4 | bin[12] >> 4;
    if auto
        && (region > 2
            || (matches!(card_type, 0 | 16 | 17 | 18)
                && (number == 0 || number > count || count > if region == 0 { 8 } else { 12 })))
    {
        return Err(CardError::Header { strip: 0 });
    }
    bin[DATA..].copy_from_slice(&bytes[12..]);
    let (data, header) = checksums(&bin);
    bin[19..21].copy_from_slice(&data);
    bin[46] = header;
    bin[47] = global(&bin);
    from_bin(bin, g, 0)
}

fn bmp(bytes: &[u8], damaged: bool) -> Result<CardStrip, CardError> {
    let (g, dots) = bitmap::normalize(bytes)?;
    let (raw, erased) = bitmap::extract(g, &dots);
    let swipe = make_swipe(dots)?;
    match from_raw(raw, &erased, g, 0, Some(swipe.clone())) {
        Err(_) if damaged => Ok(CardStrip {
            swipe,
            bin: None,
            raw: None,
            global_checksum_ok: false,
        }),
        result => result,
    }
}

impl GbaSession {
    #[must_use]
    pub fn has_ereader(&self) -> bool {
        self.system.gba_has_ereader()
    }

    /// Whether the reader holds a card or one waits for it, so that the state
    /// needs its attachment.
    #[must_use]
    pub fn card_waiting(&self) -> bool {
        self.system.gba_card_waiting()
    }

    /// Supply an immutable card attachment for input or restore.
    ///
    /// # Errors
    /// Requires a mounted e-Reader and a valid canonical attachment identity.
    pub fn attach_card(&mut self, id: CardId, bytes: Box<[u8]>) -> Result<(), InputError> {
        self.system
            .attach_gba_card(Swipe::from_attachment(id, bytes)?)
    }

    /// Queue one imported strip at a master-cycle cut.
    ///
    /// # Errors
    /// Rejects incompatible boards, late input, a claim and a full input queue.
    pub fn queue_card_swipe(&mut self, at: GbaCut, swipe: &Swipe) -> Result<(), InputError> {
        self.system.attach_gba_card(swipe.clone())?;
        self.push_input(at, GbaInput::Cartridge(CartInput::CardScan(swipe.id())))
    }
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU64;
    use top_core::gba::{
        GbaConsole,
        cart::{EReader, Overrides},
    };
    use top_host_api::{CoreSession, EventError, HostEvent, HostEventKind, StateContext};

    use super::*;
    use crate::gba::{GbaCartInputs, GbaFirmware, GbaGamePak};
    use top_core::gba::{GbaEntry, GbaFirmwareSource, resolve_gba_firmware};

    fn fixture() -> Vec<u8> {
        let mut legacy = vec![0; 1308];
        legacy[..12].copy_from_slice(&[0, 0, 0, 0, 0x22, 4, 0, 2, 2, 0, 0, 0]);
        legacy
    }

    #[test]
    fn legacy_to_raw_to_bmp_preserves_full_header() {
        let legacy = fixture();
        let strips = import(&legacy, CardFormat::Bin).unwrap();
        let bin = strips[0].full_bin().unwrap();
        assert_eq!(bin.len(), 1344);
        assert_eq!(&bin[6..8], &[5, 0x10]);
        assert_eq!(&bin[19..21], &[255; 2]);
        assert_eq!(&bin[46..48], &[0x26, 0x8a]);
        assert_eq!(strips[0].legacy_bin().unwrap(), legacy);
        let raw = strips[0].raw().unwrap();
        assert_eq!(raw[4 * 104], 0x10);
        assert_eq!(raw[11 * 104 + 1], 0x72);
        let decoded = import(raw, CardFormat::Raw).unwrap();
        let bmp = decoded[0].bmp();
        let scanned = import(&bmp, CardFormat::Auto).unwrap();
        assert_eq!(scanned[0].full_bin(), Some(bin));
        assert_eq!(scanned[0].raw(), Some(raw));
        assert_eq!(scanned[0].swipe(), strips[0].swipe());
    }

    #[test]
    fn concatenated_raw_preserves_swipe_order_and_rejects_trailing_bytes() {
        let first = fixture();
        let mut second = first.clone();
        second[12] = 4;
        let first = import(&first, CardFormat::Bin).unwrap();
        let second = import(&second, CardFormat::Bin).unwrap();
        let mut raw = first[0].raw().unwrap().to_vec();
        raw.extend_from_slice(second[0].raw().unwrap());
        let strips = import(&raw, CardFormat::Raw).unwrap();
        assert_eq!(strips.len(), 2);
        assert_eq!(strips[0].swipe(), first[0].swipe());
        assert_eq!(strips[1].swipe(), second[0].swipe());
        raw.push(0);
        assert!(import(&raw, CardFormat::Raw).is_err());

        let mut bin = first[0].full_bin().unwrap().to_vec();
        bin.extend_from_slice(second[0].full_bin().unwrap());
        bin[1344 + DATA] ^= 1;
        assert!(matches!(
            import(&bin, CardFormat::Bin),
            Err(CardError::DataChecksum { strip: 1 })
        ));
    }

    fn launch() -> GbaSession {
        let (boot, bytes) =
            resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::DirectCart, None).unwrap();
        let pak = GbaGamePak::resolve(
            0xeaff_fffeu32.to_le_bytes().to_vec().into_boxed_slice(),
            Overrides {
                ereader: Some(EReader::Japan),
                ..Overrides::default()
            },
            None,
        )
        .unwrap();
        GbaSession::launch(
            GbaConsole::Agb001,
            NonZeroU64::MIN,
            GbaFirmware { boot, bytes },
            Some(pak),
            GbaCartInputs {
                save: None,
                rtc: top_core::gba::cart::RtcSeed::default(),
            },
        )
        .unwrap()
    }

    #[test]
    fn a_swipe_event_names_a_card_that_the_cartridge_has() {
        let card = import(&fixture(), CardFormat::Bin).unwrap();
        let swipe = card[0].swipe();
        let CardId { len, sha256 } = swipe.id();
        let event = |seat| HostEvent {
            at: None,
            kind: HostEventKind::GbaCardSwipe { seat, len, sha256 },
        };
        let mut direct = launch();
        direct.queue_card_swipe(GbaCut::new(0), swipe).unwrap();
        let mut session = launch();
        let before = session.state_hash().unwrap();
        assert_eq!(session.push_event(event(0)), Err(EventError::Unsupported));
        session
            .attach_card(swipe.id(), swipe.bytes().into())
            .unwrap();
        assert_eq!(session.push_event(event(1)), Err(EventError::Unsupported));
        assert_eq!(session.state_hash().unwrap(), before);
        assert_eq!(session.push_event(event(0)), Ok(()));
        assert_eq!(session.state_hash().unwrap(), direct.state_hash().unwrap());
    }

    #[test]
    fn restore_resolves_future_swipes_before_commit() {
        let card = import(&fixture(), CardFormat::Bin).unwrap();
        let swipe = card[0].swipe();
        let mut source = launch();
        let mut target = launch();
        source.queue_card_swipe(GbaCut::new(8), swipe).unwrap();
        for context in [StateContext::SameBinary, StateContext::File] {
            let image = source.save_bytes(context).unwrap();
            let before = target.save_bytes(context).unwrap();
            assert!(target.load_bytes(context, &image).is_err());
            assert_eq!(target.save_bytes(context).unwrap(), before);
        }
        assert!(
            target
                .attach_card(swipe.id(), vec![0; 3200].into_boxed_slice())
                .is_err()
        );
        target
            .attach_card(swipe.id(), swipe.bytes().into())
            .unwrap();
        for context in [StateContext::SameBinary, StateContext::File] {
            let image = source.save_bytes(context).unwrap();
            target.load_bytes(context, &image).unwrap();
            assert_eq!(target.system.gba_last_input_seq(), Some(0));
        }
    }
}
