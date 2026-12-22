// SPDX-License-Identifier: MPL-2.0
//! Image normalization and identity. The rules are in the parent module.

use alloc::vec::Vec;

use sha1::{Digest, Sha1};
use sha2::Sha256;

use super::{
    COPIER_HEADER_LEN, CardPlan, Encoding, Mapper, MapperChoice, PAGE_LEN, PlanError, Region,
};

/// One boot card identified by the length and SHA-1 of its headerless bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KnownDump {
    pub name: &'static str,
    pub len: usize,
    pub sha1: [u8; 20],
    pub encoding: Encoding,
    pub region: Region,
}

const fn hex(text: &str) -> [u8; 20] {
    const fn nibble(byte: u8) -> u8 {
        match byte {
            b'0'..=b'9' => byte - b'0',
            _ => byte - b'a' + 10,
        }
    }
    let text = text.as_bytes();
    assert!(text.len() == 40);
    let mut out = [0; 20];
    let mut at = 0;
    while at < 20 {
        out[at] = (nibble(text[2 * at]) << 4) | nibble(text[2 * at + 1]);
        at += 1;
    }
    out
}

/// Length and SHA-1 of the headerless CPU-order Games Express blue firmware.
pub const GAMES_EXPRESS_BLUE: (usize, [u8; 20]) =
    (32_768, hex("014881a959e045e00f4db8f52955200865d40280"));
/// Length and SHA-1 of the headerless CPU-order Games Express green firmware.
pub const GAMES_EXPRESS_GREEN: (usize, [u8; 20]) =
    (16_384, hex("2deab749901d41072fb8bd7380c61a161aaf8ec0"));

macro_rules! dumps {
    ($($name:literal, $cpu:expr, $region:ident, $reversed:literal;)*) => {
        &[$(
            KnownDump {
                name: $name,
                len: $cpu.0,
                sha1: $cpu.1,
                encoding: Encoding::CpuOrder,
                region: Region::$region,
            },
            KnownDump {
                name: $name,
                len: $cpu.0,
                sha1: hex($reversed),
                encoding: Encoding::BitReversed,
                region: Region::$region,
            },
        )*]
    };
}

/// The firmware pool's boot cards, in both bit orders.
pub const KNOWN_DUMPS: &[KnownDump] = dumps![
    "CD-ROM System v1.0", (262_144, hex("a39a66da7de6ba94ab84d04eef7afeec7d4ee66a")), Japan,
        "64e56254b8410ee28e3e0865a13d54023a4efa96";
    "CD-ROM System v2.0", (262_144, hex("f92ea593c8a935f58f8e1c3b2fc730951ec4fa71")), Japan,
        "1a6d08daefafa77bb0802bee1fabcdaa099316a6";
    "CD-ROM System v2.1", (262_144, hex("88da02e2503f7c32810f5d93a34849d470742b6d")), Japan,
        "9a227e59237e956410a14e930e9c2bb7e6c8a62a";
    "TurboGrafx CD System Card v2.0", (262_144, hex("2bea3dac98f84b2f2f469fa77ea720b8770d598d")), Us,
        "680c79fa64b8ce99647670554d6cd4d7582d5207";
    "Super CD-ROM System v3.0", (262_144, hex("79f5ff55dd10187c7fd7b8daab0b3ffbd1f56a2c")), Japan,
        "cbad2dec0b5e1f0748736a55798ce3ae4faf5c49";
    "Super System Card v3.0", (262_144, hex("d02611d99921986147c753df14c7349b31d71950")), Us,
        "7b3fa6c265d56687d6bff09da5d34caa92e8d2ce";
    "Games Express blue card", GAMES_EXPRESS_BLUE, Japan,
        "1ee7d3a4bc3d68eb02c8746799264ba8c56adfb9";
    "Games Express green card", GAMES_EXPRESS_GREEN, Japan,
        "0552885457dee306b3d5d212cd0f6bc5c2d2c97e";
];

/// Find a boot card by its headerless bytes' length and SHA-1.
#[must_use]
pub fn known_dump(len: usize, sha1: [u8; 20]) -> Option<&'static KnownDump> {
    KNOWN_DUMPS
        .iter()
        .find(|dump| dump.len == len && dump.sha1 == sha1)
}

/// Remove a copier header, and report whether there was one.
#[must_use]
pub fn strip_copier_header(bytes: &[u8]) -> (&[u8], bool) {
    if bytes.len() >= PAGE_LEN + COPIER_HEADER_LEN && bytes.len() % PAGE_LEN == COPIER_HEADER_LEN {
        (&bytes[COPIER_HEADER_LEN..], true)
    } else {
        (bytes, false)
    }
}

/// Mirror the bits of every byte in place.
pub fn reverse_bits(bytes: &mut [u8]) {
    for byte in bytes {
        *byte = byte.reverse_bits();
    }
}

/// Which bit order gives the only plausible reset vector of a headerless image:
/// bytes `1FFE`/`1FFF`, little endian, in `E000`–`FFEF`. `None` when both or
/// neither do.
#[must_use]
pub fn encoding_from_reset_vector(rom: &[u8]) -> Option<Encoding> {
    let &[low, high] = rom.get(0x1ffe..0x2000)? else {
        return None;
    };
    let plausible = |vector: [u8; 2]| (0xe000..=0xffef).contains(&u16::from_le_bytes(vector));
    match (
        plausible([low, high]),
        plausible([low.reverse_bits(), high.reverse_bits()]),
    ) {
        (true, false) => Some(Encoding::CpuOrder),
        (false, true) => Some(Encoding::BitReversed),
        _ => None,
    }
}

/// The user's load choices for one image.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Options {
    /// Bit-order override. `None` resolves it from the image.
    pub encoding: Option<Encoding>,
    pub mapper: MapperChoice,
}

/// The rule that decided the bit order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EncodingSource {
    /// The user's override.
    Chosen,
    KnownDump,
    /// Only one order gives a plausible reset vector.
    ResetVector,
}

/// Populous: the SHA-1 of its headerless CPU-order image, and that length.
const POPULOUS: (usize, [u8; 20]) = (0x8_0000, hex("4912ccc31bdd45ef9483ea345bbe4c4ff2d70779"));

/// Resolve [`MapperChoice::Auto`] for a card known by its normalized image.
fn identified_mapper(choice: MapperChoice, len: usize, sha1: [u8; 20]) -> MapperChoice {
    if choice == MapperChoice::Auto && (len, sha1) == POPULOUS {
        MapperChoice::Populous
    } else {
        choice
    }
}

/// Content digests of one byte string.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Digests {
    pub len: usize,
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
}

impl Digests {
    fn of(bytes: &[u8]) -> Self {
        Self {
            len: bytes.len(),
            sha1: Sha1::digest(bytes).into(),
            sha256: Sha256::digest(bytes).into(),
        }
    }
}

/// A card ready to load.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Prepared {
    /// Final boot image: headerless, CPU order, patched.
    pub rom: Vec<u8>,
    pub copier_header: bool,
    pub encoding: Encoding,
    pub encoding_source: EncodingSource,
    /// See [`encoding_from_reset_vector`], computed on the headerless bytes as
    /// stored. It can differ from `encoding` under an override.
    pub vector_encoding: Option<Encoding>,
    /// Headerless bytes as stored, the key for a remembered choice.
    pub source: Digests,
    /// Final boot image: the content identity.
    pub identity: Digests,
    pub known: Option<&'static KnownDump>,
    pub plan: CardPlan,
}

impl Prepared {
    #[must_use]
    pub fn mapper(&self) -> Mapper {
        self.plan.mapper
    }

    /// Region of a known card. Unknown cards have none.
    #[must_use]
    pub fn region(&self) -> Option<Region> {
        self.known.map(|dump| dump.region)
    }
}

/// Why [`prepare`] refused an image.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PrepareError<E> {
    Plan(PlanError),
    /// Both or neither bit order is plausible: the user must choose.
    AmbiguousEncoding,
    Patch(E),
}

/// Strip, normalize, patch, hash and map one image, in that order.
///
/// `patch` receives the headerless CPU-order bytes and returns the boot image.
///
/// # Errors
/// Returns an undecided bit order, the patch error, or why the final image
/// cannot be mapped. Empty, partial-page and undecided inputs are refused
/// before `patch` runs.
pub fn prepare<E>(
    bytes: &[u8],
    options: Options,
    patch: impl FnOnce(Vec<u8>) -> Result<Vec<u8>, E>,
) -> Result<Prepared, PrepareError<E>> {
    let (body, copier_header) = strip_copier_header(bytes);
    if body.is_empty() {
        return Err(PrepareError::Plan(PlanError::Empty));
    }
    if body.len() % PAGE_LEN != 0 {
        return Err(PrepareError::Plan(PlanError::PartialPage));
    }
    let source = Digests::of(body);
    let known = known_dump(source.len, source.sha1);
    let vector_encoding = encoding_from_reset_vector(body);
    let (encoding, encoding_source) = match (options.encoding, known, vector_encoding) {
        (Some(chosen), _, _) => (chosen, EncodingSource::Chosen),
        (None, Some(dump), _) => (dump.encoding, EncodingSource::KnownDump),
        (None, None, Some(vector)) => (vector, EncodingSource::ResetVector),
        (None, None, None) => return Err(PrepareError::AmbiguousEncoding),
    };
    let mut rom = body.to_vec();
    if encoding == Encoding::BitReversed {
        reverse_bits(&mut rom);
    }
    let mapper = identified_mapper(options.mapper, rom.len(), Sha1::digest(&rom).into());
    let rom = patch(rom).map_err(PrepareError::Patch)?;
    let plan = CardPlan::new(rom.len(), mapper).map_err(PrepareError::Plan)?;
    Ok(Prepared {
        identity: Digests::of(&rom),
        rom,
        copier_header,
        encoding,
        encoding_source,
        vector_encoding,
        source,
        known,
        plan,
    })
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use core::convert::Infallible;

    use super::*;

    fn card() -> Vec<u8> {
        let mut rom = vec![0x01; PAGE_LEN * 4];
        rom[0x1ffe..0x2000].copy_from_slice(&[0x00, 0xe0]);
        rom
    }

    fn load(bytes: &[u8], encoding: Option<Encoding>) -> Prepared {
        let options = Options {
            encoding,
            ..Options::default()
        };
        prepare(bytes, options, Ok::<_, Infallible>).unwrap()
    }

    #[test]
    fn copier_header_is_stripped_only_at_the_exact_remainder() {
        let rom = card();
        let mut headered = vec![0xaa; COPIER_HEADER_LEN];
        headered.extend(&rom);
        let plain = load(&rom, None);
        let stripped = load(&headered, None);
        assert!(stripped.copier_header && !plain.copier_header);
        assert_eq!(stripped.rom, rom);
        assert_eq!(stripped.identity, plain.identity);
        assert_eq!(stripped.source, plain.source);
        let short = vec![0; COPIER_HEADER_LEN];
        assert_eq!(strip_copier_header(&short), (&short[..], false));
        assert_eq!(
            prepare(&headered[1..], Options::default(), Ok::<_, Infallible>),
            Err(PrepareError::Plan(PlanError::PartialPage))
        );
    }

    fn reversed(rom: &[u8]) -> Vec<u8> {
        rom.iter().map(|byte| byte.reverse_bits()).collect()
    }

    #[test]
    fn unknown_dumps_resolve_by_reset_vector() {
        let plain = load(&card(), None);
        assert_eq!(plain.encoding_source, EncodingSource::ResetVector);
        assert_eq!(plain.encoding, Encoding::CpuOrder);
        assert_eq!(plain.rom, card());

        let mirrored = load(&reversed(&card()), None);
        assert_eq!(mirrored.encoding_source, EncodingSource::ResetVector);
        assert_eq!(mirrored.encoding, Encoding::BitReversed);
        assert_eq!(mirrored.rom, card());
        assert_eq!(mirrored.identity, plain.identity);
        assert_ne!(mirrored.identity, mirrored.source);
        assert_eq!(mirrored.region(), None);
        // The normalized image is not reversed again.
        assert_eq!(load(&mirrored.rom, None).rom, mirrored.rom);
    }

    #[test]
    fn override_wins_and_ambiguity_needs_one() {
        let forced = load(&card(), Some(Encoding::BitReversed));
        assert_eq!(forced.encoding_source, EncodingSource::Chosen);
        assert_eq!(forced.vector_encoding, Some(Encoding::CpuOrder));
        assert_eq!(forced.rom, reversed(&card()));

        // E7E7 is plausible both ways, 4040 neither way.
        for byte in [0xe7, 0x40] {
            let mut rom = card();
            rom[0x1ffe..0x2000].fill(byte);
            assert_eq!(
                prepare(&rom, Options::default(), Ok::<_, Infallible>),
                Err(PrepareError::AmbiguousEncoding)
            );
            let chosen = load(&rom, Some(Encoding::CpuOrder));
            assert_eq!(chosen.encoding_source, EncodingSource::Chosen);
            assert_eq!(chosen.rom, rom);
        }
    }

    #[test]
    fn known_dump_rows_pair_both_orders() {
        let dump = &KNOWN_DUMPS[0];
        assert_eq!(known_dump(dump.len, dump.sha1), Some(dump));
        assert_eq!(known_dump(dump.len + PAGE_LEN, dump.sha1), None);
        for pair in KNOWN_DUMPS.chunks_exact(2) {
            assert_eq!(pair[0].encoding, Encoding::CpuOrder);
            assert_eq!(pair[1].encoding, Encoding::BitReversed);
            assert_ne!(pair[0].sha1, pair[1].sha1);
        }
    }

    #[test]
    fn populous_is_identified_by_its_normalized_hash() {
        let (len, sha1) = POPULOUS;
        let auto = MapperChoice::Auto;
        assert_eq!(identified_mapper(auto, len, sha1), MapperChoice::Populous);
        assert_eq!(identified_mapper(auto, len - PAGE_LEN, sha1), auto);
        assert_eq!(identified_mapper(auto, len, [0; 20]), auto);
        assert_eq!(
            identified_mapper(MapperChoice::Linear, len, sha1),
            MapperChoice::Linear
        );
    }

    #[test]
    fn reset_vector_decides_only_when_one_order_is_plausible() {
        let decide = |vector: u16| {
            let mut rom = card();
            rom[0x1ffe..0x2000].copy_from_slice(&vector.to_le_bytes());
            encoding_from_reset_vector(&rom)
        };
        assert_eq!(decide(0xe000), Some(Encoding::CpuOrder));
        assert_eq!(decide(0xffef), Some(Encoding::CpuOrder));
        // FFF0 is above the range, so only its byte-wise mirror, FF0F, counts.
        assert_eq!(decide(0xfff0), Some(Encoding::BitReversed));
        assert_eq!(decide(0xffff), None);
        // Stored 0700 mirrors to E000.
        assert_eq!(decide(0x0700), Some(Encoding::BitReversed));
        assert_eq!(encoding_from_reset_vector(&card()[..0x1fff]), None);
    }

    #[test]
    fn patch_sees_normalized_bytes_and_sets_the_identity() {
        let stored: Vec<u8> = card().iter().map(|byte| byte.reverse_bits()).collect();
        let options = Options {
            encoding: Some(Encoding::BitReversed),
            ..Options::default()
        };
        let patched = prepare(&stored, options, |mut rom| {
            assert_eq!(rom, card());
            rom[0] = 0x55;
            Ok::<_, Infallible>(rom)
        })
        .unwrap();
        assert_eq!(patched.rom[0], 0x55);
        assert_eq!(patched.identity, Digests::of(&patched.rom));
        assert_eq!(patched.source, Digests::of(&stored));
        assert_eq!(
            prepare(&stored, options, |_| Err(7)),
            Err(PrepareError::Patch(7))
        );
    }
}
