// SPDX-License-Identifier: MPL-2.0
//! CJK fallback faces for the interface (UX-B5, issue #1043).
//!
//! `top-ui` bundles IBM Plex Sans JP after every text face, so kana and the
//! JIS X 0208 kanji always draw. This module adds what the host has on top
//! of that: one system face per CJK script, ordered by the interface
//! locale, and, only when the host lacks the locale's own script, an
//! optional font pack that was verified before use.
//!
//! # Quirks
//!
//! 1. The locale decides which script comes first: `ja` puts the Japanese
//!    face first, `zh-Hans`/`zh-CN`/`zh-SG` Simplified Chinese,
//!    `zh-Hant`/`zh-TW`/`zh-HK`/`zh-MO` Traditional Chinese, `ko` Korean.
//!    A script subtag wins over a region (`zh-Hant-CN` is Traditional). A
//!    bare `zh` is Simplified. Every other locale keeps the order the app
//!    always used: Japanese, Simplified, Traditional, Korean. Han
//!    characters shared by the scripts then take the shapes the reader
//!    expects.
//! 2. A face file that answers for several scripts (a `.ttc` that
//!    fontconfig returns for more than one language) is read once and
//!    counts as covering each of them.
//! 3. A font pack is considered only for the locale's preferred script,
//!    only when no system face covers it, and never for Japanese, which the
//!    bundled face covers. A pack is loaded from `<data root>/fonts/packs/`;
//!    a missing one is asked of a [`PackSource`]. The default source is
//!    [`Offline`]: nothing is downloaded.
//! 4. Before pack bytes are loaded or saved, the licence text must be
//!    non-empty and name the pack's licence, and the font's SHA-256 must
//!    equal the pinned digest. A tampered or unlicensed cache file is
//!    rejected; the source is then asked for a fresh copy, and when that
//!    fails too the interface keeps the bundled face and the system faces.
//!    Nothing here panics or blocks on the network.
//!
//! # References
//!
//! * BCP 47 language tags, RFC 5646 §2.2 (script and region subtags).
//! * `notofonts/noto-cjk` tag `Sans2.004`, `Sans/SubsetOTF/{SC,TC,KR}`
//!   (digests below) and its `LICENSE` (SIL Open Font License 1.1).
use std::{
    fmt::{self, Write as _},
    fs, io,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

/// A CJK writing system with its own preferred glyph shapes.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum CjkScript {
    Japanese,
    SimplifiedChinese,
    TraditionalChinese,
    Korean,
}

impl CjkScript {
    /// The order for locales that are not CJK (quirk 1).
    const DEFAULT_ORDER: [Self; 4] = [
        Self::Japanese,
        Self::SimplifiedChinese,
        Self::TraditionalChinese,
        Self::Korean,
    ];

    /// The script a BCP 47 tag (or POSIX locale name) writes in, if CJK.
    pub(super) fn for_locale(tag: &str) -> Option<Self> {
        let tag = tag.split(['.', '@']).next().unwrap_or_default();
        let subtags: Vec<String> = tag
            .split(['-', '_'])
            .map(|subtag| subtag.trim().to_ascii_lowercase())
            .collect();
        let has = |wanted: &[&str]| subtags.iter().skip(1).any(|s| wanted.contains(&s.as_str()));
        match subtags.first().map(String::as_str) {
            Some("ja") => Some(Self::Japanese),
            Some("ko") => Some(Self::Korean),
            Some("zh") => Some(if has(&["hant"]) {
                Self::TraditionalChinese
            } else if has(&["hans"]) {
                Self::SimplifiedChinese
            } else if has(&["tw", "hk", "mo"]) {
                Self::TraditionalChinese
            } else {
                Self::SimplifiedChinese
            }),
            _ => None,
        }
    }

    /// Every script, `preferred` first, the rest in the default order.
    pub(super) fn order(preferred: Option<Self>) -> [Self; 4] {
        let mut order = Self::DEFAULT_ORDER;
        if let Some(first) = preferred
            && let Some(at) = order.iter().position(|&script| script == first)
        {
            order[..=at].rotate_right(1);
        }
        order
    }
}

/// One fallback face and the scripts it answers for.
struct Face {
    path: PathBuf,
    scripts: Vec<CjkScript>,
    bytes: Vec<u8>,
    index: u32,
}

/// The system faces, in the default order (quirk 2).
fn discover() -> Vec<Face> {
    let mut faces: Vec<Face> = Vec::new();
    for (script, path, index) in candidates() {
        if let Some(face) = faces.iter_mut().find(|face| face.path == path) {
            if !face.scripts.contains(&script) {
                face.scripts.push(script);
            }
            continue;
        }
        if let Ok(bytes) = fs::read(&path) {
            faces.push(Face {
                path,
                scripts: vec![script],
                bytes,
                index,
            });
        }
    }
    faces
}

/// Sort faces by their best script in `order`; ties keep discovery order.
fn sort_faces(faces: &mut [Face], order: [CjkScript; 4]) {
    faces.sort_by_key(|face| {
        face.scripts
            .iter()
            .filter_map(|script| order.iter().position(|wanted| wanted == script))
            .min()
            .unwrap_or(order.len())
    });
}

fn into_fallbacks(faces: Vec<Face>) -> Vec<(Vec<u8>, u32)> {
    faces
        .into_iter()
        .map(|face| (face.bytes, face.index))
        .collect()
}

/// The system CJK faces in the default order.
pub(super) fn system_cjk() -> Vec<(Vec<u8>, u32)> {
    system_cjk_for_locale("")
}

/// The system CJK faces, the locale's own script first (quirk 1).
pub(super) fn system_cjk_for_locale(tag: &str) -> Vec<(Vec<u8>, u32)> {
    let mut faces = discover();
    sort_faces(&mut faces, CjkScript::order(CjkScript::for_locale(tag)));
    into_fallbacks(faces)
}

/// The system faces in the locale's order, and whether a pack is wanted for a
/// script that none of them covers (quirk 3).
pub(super) fn system_fallbacks(tag: &str) -> (Vec<(Vec<u8>, u32)>, bool) {
    let preferred = CjkScript::for_locale(tag);
    let mut faces = discover();
    sort_faces(&mut faces, CjkScript::order(preferred));
    let wants_pack = preferred.is_some_and(|script| {
        FONT_PACKS.iter().any(|spec| spec.script == script)
            && !faces.iter().any(|face| face.scripts.contains(&script))
    });
    (into_fallbacks(faces), wants_pack)
}

/// The fallback faces for an interface locale: the system faces in the
/// locale's order, and a verified pack first when the host lacks the
/// locale's script (quirk 3). A pack that could not be used is returned as
/// the problem, for the diagnostic log; the faces are usable either way.
pub(super) fn cjk_fallbacks(
    tag: &str,
    packs: &PackCache<'_>,
) -> (Vec<(Vec<u8>, u32)>, Option<PackError>) {
    let (faces, problem) = assemble(tag, discover(), packs);
    (into_fallbacks(faces), problem)
}

fn assemble(tag: &str, faces: Vec<Face>, packs: &PackCache<'_>) -> (Vec<Face>, Option<PackError>) {
    assemble_from(tag, faces, packs, &FONT_PACKS)
}

/// [`assemble`] over the pack table `specs`.
fn assemble_from(
    tag: &str,
    mut faces: Vec<Face>,
    packs: &PackCache<'_>,
    specs: &[FontPackSpec],
) -> (Vec<Face>, Option<PackError>) {
    let preferred = CjkScript::for_locale(tag);
    sort_faces(&mut faces, CjkScript::order(preferred));
    let Some(script) = preferred else {
        return (faces, None);
    };
    if faces.iter().any(|face| face.scripts.contains(&script)) {
        return (faces, None);
    }
    let Some(spec) = specs.iter().find(|spec| spec.script == script) else {
        return (faces, None);
    };
    match packs.load(spec) {
        Ok(bytes) => {
            faces.insert(
                0,
                Face {
                    path: packs.dir.join(spec.file),
                    scripts: vec![script],
                    bytes,
                    index: 0,
                },
            );
            (faces, None)
        }
        Err(problem) => (faces, Some(problem)),
    }
}

// --------------------------------------------------------------------------
// Font packs

/// An optional font pack: a pinned font file and its licence.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct FontPackSpec {
    pub script: CjkScript,
    /// Human-readable name, for the diagnostic log.
    pub name: &'static str,
    /// SPDX identifier of the licence the pack ships under.
    pub licence: &'static str,
    /// Text the licence file must contain to count as that licence.
    pub licence_marker: &'static str,
    /// SHA-256 of the font file, lowercase hex.
    pub sha256: &'static str,
    /// File name in the pack cache; the licence is `<file>.LICENSE`.
    pub file: &'static str,
}

const OFL_MARKER: &str = "SIL Open Font License";

/// The packs the app accepts. Japanese has none: the bundled face covers it.
pub(super) const FONT_PACKS: [FontPackSpec; 3] = [
    FontPackSpec {
        script: CjkScript::SimplifiedChinese,
        name: "Noto Sans SC Regular (noto-cjk Sans2.004)",
        licence: "OFL-1.1",
        licence_marker: OFL_MARKER,
        sha256: "faa6c9df652116dde789d351359f3d7e5d2285a2b2a1f04a2d7244df706d5ea9",
        file: "NotoSansSC-Regular.otf",
    },
    FontPackSpec {
        script: CjkScript::TraditionalChinese,
        name: "Noto Sans TC Regular (noto-cjk Sans2.004)",
        licence: "OFL-1.1",
        licence_marker: OFL_MARKER,
        sha256: "5bab0cb3c1cf89dde07c4a95a4054b195afbcfe784d69d75c340780712237537",
        file: "NotoSansTC-Regular.otf",
    },
    FontPackSpec {
        script: CjkScript::Korean,
        name: "Noto Sans KR Regular (noto-cjk Sans2.004)",
        licence: "OFL-1.1",
        licence_marker: OFL_MARKER,
        sha256: "69975a0ac8472717870aefeab0a4d52739308d90856b9955313b2ad5e0148d68",
        file: "NotoSansKR-Regular.otf",
    },
];

/// A pack's font and licence, before or after verification.
pub(super) struct PackFiles {
    pub font: Vec<u8>,
    pub licence: String,
}

/// Why a pack was not used. The interface falls back either way.
#[derive(Debug)]
pub(super) enum PackError {
    /// Not cached, and the source could not provide it (offline, HTTP
    /// error, no source configured).
    Unavailable { pack: &'static str, reason: String },
    /// The licence text is empty or does not name the pack's licence.
    Licence {
        pack: &'static str,
        licence: &'static str,
    },
    /// The font's SHA-256 is not the pinned one.
    Digest { pack: &'static str, found: String },
    /// The cache could not be read.
    Io {
        pack: &'static str,
        error: io::Error,
    },
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable { pack, reason } => write!(f, "{pack} is not available: {reason}"),
            Self::Licence { pack, licence } => {
                write!(f, "{pack} was rejected: no {licence} licence text")
            }
            Self::Digest { pack, found } => {
                write!(
                    f,
                    "{pack} was rejected: SHA-256 {found} is not the pinned digest"
                )
            }
            Self::Io { pack, error } => write!(f, "{pack} could not be read: {error}"),
        }
    }
}

/// Where a pack missing from the cache comes from.
pub(super) trait PackSource {
    /// The pack's font and licence. Unverified: the cache checks both.
    fn fetch(&self, spec: &FontPackSpec) -> Result<PackFiles, PackError>;
}

/// The default source: never touches the network (quirk 3).
pub(super) struct Offline;

impl PackSource for Offline {
    fn fetch(&self, spec: &FontPackSpec) -> Result<PackFiles, PackError> {
        Err(PackError::Unavailable {
            pack: spec.name,
            reason: "not in the font pack folder, and downloads are off".to_owned(),
        })
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Quirk 4: the licence first, then the digest.
pub(super) fn verify(spec: &FontPackSpec, files: &PackFiles) -> Result<(), PackError> {
    if files.licence.trim().is_empty() || !files.licence.contains(spec.licence_marker) {
        return Err(PackError::Licence {
            pack: spec.name,
            licence: spec.licence,
        });
    }
    let found = sha256_hex(&files.font);
    if !found.eq_ignore_ascii_case(spec.sha256) {
        return Err(PackError::Digest {
            pack: spec.name,
            found,
        });
    }
    Ok(())
}

/// The pack folder, `<data root>/fonts/packs/`, and where missing packs
/// come from.
pub(super) struct PackCache<'a> {
    dir: PathBuf,
    source: &'a dyn PackSource,
}

impl<'a> PackCache<'a> {
    pub(super) fn new(dir: PathBuf, source: &'a dyn PackSource) -> Self {
        Self { dir, source }
    }

    fn licence_path(&self, spec: &FontPackSpec) -> PathBuf {
        self.dir.join(format!("{}.LICENSE", spec.file))
    }

    /// The cached files, `None` when either is missing.
    fn read_cached(&self, spec: &FontPackSpec) -> Result<Option<PackFiles>, PackError> {
        let io_error = |error: io::Error| PackError::Io {
            pack: spec.name,
            error,
        };
        let Some(font) = read_if_present(&self.dir.join(spec.file)).map_err(io_error)? else {
            return Ok(None);
        };
        let Some(licence) = read_if_present(&self.licence_path(spec)).map_err(io_error)? else {
            return Ok(None);
        };
        Ok(Some(PackFiles {
            font,
            licence: String::from_utf8_lossy(&licence).into_owned(),
        }))
    }

    /// The verified font bytes of `spec`: from the cache, else from the
    /// source (then saved to the cache).
    pub(super) fn load(&self, spec: &FontPackSpec) -> Result<Vec<u8>, PackError> {
        let rejected = match self.read_cached(spec)? {
            Some(files) => match verify(spec, &files) {
                Ok(()) => return Ok(files.font),
                Err(problem) => Some(problem),
            },
            None => None,
        };
        let files = match self.source.fetch(spec) {
            Ok(files) => files,
            // A rejected cache file says more than "offline".
            Err(problem) => return Err(rejected.unwrap_or(problem)),
        };
        verify(spec, &files)?;
        // A cache that cannot be written only costs the next fetch.
        let _ = self.save(spec, &files);
        Ok(files.font)
    }

    fn save(&self, spec: &FontPackSpec, files: &PackFiles) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        fs::write(self.licence_path(spec), files.licence.as_bytes())?;
        fs::write(self.dir.join(spec.file), &files.font)
    }
}

fn read_if_present(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

// --------------------------------------------------------------------------
// System discovery

#[cfg(target_os = "linux")]
fn candidates() -> Vec<(CjkScript, PathBuf, u32)> {
    [
        (CjkScript::Japanese, "ja:charset=3042"),
        (CjkScript::SimplifiedChinese, "zh-cn:charset=4e2d"),
        (CjkScript::TraditionalChinese, "zh-tw:charset=570b"),
        (CjkScript::Korean, "ko:charset=ac00"),
    ]
    .into_iter()
    .filter_map(|(script, query)| {
        let output = std::process::Command::new("fc-match")
            .args([
                "--format",
                "%{file}\n%{index}\n%{charset}\n",
                &format!(":lang={query}"),
            ])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = std::str::from_utf8(&output.stdout).ok()?;
        let mut lines = stdout.lines();
        let path = PathBuf::from(lines.next()?);
        // Fontconfig stores named-instance bits above the collection index.
        let index = lines.next()?.parse::<u32>().ok()? & 0xffff;
        let wanted = u32::from_str_radix(query.split_once('=')?.1, 16).ok()?;
        let covers = lines.next()?.split_ascii_whitespace().any(|range| {
            let (lo, hi) = range.split_once('-').unwrap_or((range, range));
            u32::from_str_radix(lo, 16).is_ok_and(|lo| lo <= wanted)
                && u32::from_str_radix(hi, 16).is_ok_and(|hi| wanted <= hi)
        });
        covers.then_some((script, path, index))
    })
    .collect()
}

#[cfg(target_os = "windows")]
fn candidates() -> Vec<(CjkScript, PathBuf, u32)> {
    let Some(windows) = std::env::var_os("WINDIR") else {
        return Vec::new();
    };
    let fonts = PathBuf::from(windows).join("Fonts");
    [
        (CjkScript::Japanese, "YuGothR.ttc"),
        (CjkScript::SimplifiedChinese, "msyh.ttc"),
        (CjkScript::TraditionalChinese, "msjh.ttc"),
        (CjkScript::Korean, "malgun.ttf"),
    ]
    .map(|(script, name)| (script, fonts.join(name), 0))
    .into()
}

#[cfg(target_os = "macos")]
fn candidates() -> Vec<(CjkScript, PathBuf, u32)> {
    let fonts = PathBuf::from("/System/Library/Fonts");
    // Face 0 of PingFang.ttc is the Simplified Chinese design. Its
    // Traditional designs sit at other face indices that are not pinned
    // here, so zh-Hant hosts draw Han with this face, or with the verified
    // Traditional Chinese pack once one is cached (quirk 3).
    [
        (CjkScript::Japanese, "ヒラギノ角ゴシック W3.ttc"),
        (CjkScript::SimplifiedChinese, "PingFang.ttc"),
        (CjkScript::Korean, "AppleSDGothicNeo.ttc"),
    ]
    .map(|(script, name)| (script, fonts.join(name), 0))
    .into()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const TEST_FONT: &[u8] = b"pretend font pack bytes";
    const TEST_LICENCE: &str =
        "This Font Software is licensed under the SIL Open Font License, Version 1.1.";
    const TEST_PACK: FontPackSpec = FontPackSpec {
        script: CjkScript::SimplifiedChinese,
        name: "test pack",
        licence: "OFL-1.1",
        licence_marker: OFL_MARKER,
        sha256: "03f71b65593e963945cad7b398048a1806a06fd16260196b5079013b7d92c118",
        file: "TestPack.otf",
    };

    /// Serves fixed files and counts the requests.
    struct Fixed {
        font: &'static [u8],
        licence: &'static str,
        calls: Cell<u32>,
    }

    impl Fixed {
        fn new(font: &'static [u8], licence: &'static str) -> Self {
            Self {
                font,
                licence,
                calls: Cell::new(0),
            }
        }
    }

    impl PackSource for Fixed {
        fn fetch(&self, _: &FontPackSpec) -> Result<PackFiles, PackError> {
            self.calls.set(self.calls.get() + 1);
            Ok(PackFiles {
                font: self.font.to_vec(),
                licence: self.licence.to_owned(),
            })
        }
    }

    fn face(script: CjkScript, name: &str) -> Face {
        Face {
            path: PathBuf::from(name),
            scripts: vec![script],
            bytes: name.as_bytes().to_vec(),
            index: 0,
        }
    }

    fn system_faces() -> Vec<Face> {
        vec![
            face(CjkScript::Japanese, "ja"),
            face(CjkScript::SimplifiedChinese, "sc"),
            face(CjkScript::TraditionalChinese, "tc"),
            face(CjkScript::Korean, "ko"),
        ]
    }

    fn order_for(tag: &str) -> Vec<String> {
        let mut faces = system_faces();
        sort_faces(&mut faces, CjkScript::order(CjkScript::for_locale(tag)));
        faces
            .into_iter()
            .map(|face| String::from_utf8(face.bytes).expect("ASCII names"))
            .collect()
    }

    #[test]
    fn locale_picks_the_first_script() {
        assert_eq!(order_for("ja"), ["ja", "sc", "tc", "ko"]);
        assert_eq!(order_for("ja_JP.UTF-8"), ["ja", "sc", "tc", "ko"]);
        assert_eq!(order_for("zh-CN"), ["sc", "ja", "tc", "ko"]);
        assert_eq!(order_for("zh-Hans"), ["sc", "ja", "tc", "ko"]);
        assert_eq!(order_for("zh-SG"), ["sc", "ja", "tc", "ko"]);
        assert_eq!(order_for("zh-TW"), ["tc", "ja", "sc", "ko"]);
        assert_eq!(order_for("zh_HK"), ["tc", "ja", "sc", "ko"]);
        assert_eq!(order_for("zh-Hant-CN"), ["tc", "ja", "sc", "ko"]);
        assert_eq!(order_for("ko"), ["ko", "ja", "sc", "tc"]);
        for latin in ["en-US", "es", "de", "pt-BR", ""] {
            assert_eq!(order_for(latin), ["ja", "sc", "tc", "ko"], "{latin}");
            assert_eq!(CjkScript::for_locale(latin), None, "{latin}");
        }
    }

    #[test]
    fn a_shared_face_ranks_by_its_best_script() {
        let mut faces = vec![
            face(CjkScript::Japanese, "ja"),
            Face {
                scripts: vec![CjkScript::Japanese, CjkScript::Korean],
                ..face(CjkScript::Japanese, "shared")
            },
        ];
        sort_faces(&mut faces, CjkScript::order(Some(CjkScript::Korean)));
        assert_eq!(faces[0].bytes, b"shared");
    }

    #[test]
    fn a_cached_valid_pack_passes() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        fs::write(dir.path().join(TEST_PACK.file), TEST_FONT).expect("font written");
        fs::write(dir.path().join("TestPack.otf.LICENSE"), TEST_LICENCE).expect("licence written");
        let cache = PackCache::new(dir.path().to_owned(), &Offline);
        assert_eq!(cache.load(&TEST_PACK).expect("a valid pack"), TEST_FONT);
    }

    #[test]
    fn a_fetched_pack_is_verified_then_cached() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let source = Fixed::new(TEST_FONT, TEST_LICENCE);
        let cache = PackCache::new(dir.path().join("packs"), &source);
        assert_eq!(cache.load(&TEST_PACK).expect("a valid pack"), TEST_FONT);
        assert_eq!(source.calls.get(), 1);
        // The second load is served offline from the cache.
        let offline = PackCache::new(dir.path().join("packs"), &Offline);
        assert_eq!(offline.load(&TEST_PACK).expect("cached"), TEST_FONT);
    }

    #[test]
    fn a_tampered_pack_is_rejected() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        fs::write(dir.path().join(TEST_PACK.file), b"tampered bytes").expect("font written");
        fs::write(dir.path().join("TestPack.otf.LICENSE"), TEST_LICENCE).expect("licence written");
        let cache = PackCache::new(dir.path().to_owned(), &Offline);
        assert!(matches!(
            cache.load(&TEST_PACK),
            Err(PackError::Digest { .. })
        ));
        // A fetched copy with the wrong bytes is neither used nor saved.
        let source = Fixed::new(b"other bytes", TEST_LICENCE);
        let empty = tempfile::tempdir().expect("a temporary folder");
        let fetching = PackCache::new(empty.path().to_owned(), &source);
        assert!(matches!(
            fetching.load(&TEST_PACK),
            Err(PackError::Digest { .. })
        ));
        assert!(!empty.path().join(TEST_PACK.file).exists());
    }

    #[test]
    fn a_pack_without_its_licence_is_rejected() {
        for licence in ["", "   ", "All rights reserved."] {
            let files = PackFiles {
                font: TEST_FONT.to_vec(),
                licence: licence.to_owned(),
            };
            assert!(
                matches!(verify(&TEST_PACK, &files), Err(PackError::Licence { .. })),
                "{licence:?}"
            );
        }
        // A font with no licence file next to it is not a cached pack.
        let dir = tempfile::tempdir().expect("a temporary folder");
        fs::write(dir.path().join(TEST_PACK.file), TEST_FONT).expect("font written");
        let cache = PackCache::new(dir.path().to_owned(), &Offline);
        assert!(matches!(
            cache.load(&TEST_PACK),
            Err(PackError::Unavailable { .. })
        ));
        let source = Fixed::new(TEST_FONT, "");
        let fetching = PackCache::new(dir.path().to_owned(), &source);
        assert!(matches!(
            fetching.load(&TEST_PACK),
            Err(PackError::Licence { .. })
        ));
        assert!(!dir.path().join("TestPack.otf.LICENSE").exists());
    }

    #[test]
    fn offline_falls_back_to_the_system_faces() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let cache = PackCache::new(dir.path().to_owned(), &Offline);
        let faces = vec![face(CjkScript::Japanese, "ja")];
        let (faces, problem) = assemble("zh-TW", faces, &cache);
        assert_eq!(faces.len(), 1);
        assert_eq!(faces[0].bytes, b"ja");
        let problem = problem.expect("the missing pack is reported");
        assert!(matches!(problem, PackError::Unavailable { .. }));
        assert!(problem.to_string().contains("Noto Sans TC"));
    }

    #[test]
    fn packs_are_asked_only_when_the_script_is_missing() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let source = Fixed::new(b"unused", TEST_LICENCE);
        let cache = PackCache::new(dir.path().to_owned(), &source);
        // The host covers Simplified Chinese.
        let (faces, problem) = assemble("zh-CN", system_faces(), &cache);
        assert!(problem.is_none());
        assert_eq!(faces[0].bytes, b"sc");
        // Japanese is covered by the bundled face; Latin locales want none.
        for tag in ["ja", "en-US", "es", "de"] {
            let (faces, problem) = assemble(tag, Vec::new(), &cache);
            assert!(faces.is_empty() && problem.is_none(), "{tag}");
        }
        assert_eq!(source.calls.get(), 0);
    }

    #[test]
    fn a_pack_with_the_wrong_digest_is_never_inserted() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let spec = &FONT_PACKS[2];
        assert_eq!(spec.script, CjkScript::Korean);
        // A pack whose digest does not match is never inserted.
        let source = Fixed::new(TEST_FONT, TEST_LICENCE);
        let cache = PackCache::new(dir.path().to_owned(), &source);
        let (faces, problem) = assemble("ko", vec![face(CjkScript::Japanese, "ja")], &cache);
        assert_eq!(faces.len(), 1);
        assert!(matches!(problem, Some(PackError::Digest { .. })));
        assert_eq!(source.calls.get(), 1);
    }

    #[test]
    fn a_verified_pack_goes_first() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let source = Fixed::new(TEST_FONT, TEST_LICENCE);
        let cache = PackCache::new(dir.path().to_owned(), &source);
        // The host has Japanese only; the Simplified Chinese pack verifies.
        let system = vec![face(CjkScript::Japanese, "ja")];
        let (faces, problem) = assemble_from("zh-CN", system, &cache, &[TEST_PACK]);
        assert!(problem.is_none(), "{problem:?}");
        assert_eq!(faces.len(), 2);
        assert_eq!(faces[0].bytes, TEST_FONT);
        assert_eq!(faces[0].scripts, [CjkScript::SimplifiedChinese]);
        assert_eq!(faces[0].path, dir.path().join(TEST_PACK.file));
        assert_eq!(faces[0].index, 0);
        assert_eq!(faces[1].bytes, b"ja");
        assert_eq!(source.calls.get(), 1);
    }

    #[test]
    fn pinned_packs_are_well_formed() {
        for spec in &FONT_PACKS {
            assert_eq!(spec.sha256.len(), 64, "{}", spec.name);
            assert!(spec.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(!spec.licence.is_empty() && !spec.licence_marker.is_empty());
            assert_ne!(spec.script, CjkScript::Japanese);
        }
        assert_eq!(sha256_hex(TEST_FONT), TEST_PACK.sha256);
    }
}
