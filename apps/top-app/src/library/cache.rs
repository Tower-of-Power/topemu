// SPDX-License-Identifier: MPL-2.0
//! Disposable snapshots, including which library roots have been fully scanned.
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use top_content::{Family, MemberId, Source};
use top_ui::game_list::{CartridgeDetails, DiscBadge, System};

use super::Listed;

const VERSION: u32 = 4;
// Published builds already carry their Git commit. A classifier change in any
// workspace crate invalidates reuse without requiring a second version bump.
pub(super) const CLASSIFIER: &str = concat!(env!("CARGO_PKG_VERSION"), "@", env!("TOP_GIT_COMMIT"));
const MAX_BYTES: u64 = 128 * 1024 * 1024;
pub(super) type Files = BTreeMap<PathBuf, Arc<FileEntry>>;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct Stamp {
    pub size: u64,
    modified: (bool, u64, u32),
}

impl Stamp {
    pub(crate) fn read(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        if !metadata.is_file() {
            return None;
        }
        Self::from_metadata(&metadata)
    }

    fn from_metadata(metadata: &fs::Metadata) -> Option<Self> {
        let (before, time) = match metadata
            .modified()
            .ok()?
            .duration_since(SystemTime::UNIX_EPOCH)
        {
            Ok(time) => (false, time),
            Err(error) => (true, error.duration()),
        };
        Some(Self {
            size: metadata.len(),
            modified: (before, time.as_secs(), time.subsec_nanos()),
        })
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Dependency {
    #[serde(with = "native_path")]
    path: PathBuf,
    stamp: Option<Stamp>,
}

impl Dependency {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            stamp: Self::stamp(&path),
            path,
        }
    }

    fn stamp(path: &Path) -> Option<Stamp> {
        Stamp::from_metadata(&fs::metadata(path).ok()?)
    }

    pub(super) fn unchanged(&self) -> bool {
        self.stamp.is_some() && self.stamp == Self::stamp(&self.path)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct FileEntry {
    pub stamp: Option<Stamp>,
    pub revision: [u8; 32],
    pub build: String,
    pub dependencies: Vec<Dependency>,
    pub automatic_companion: bool,
    pub games: Vec<Listed>,
}

impl FileEntry {
    /// How many of the file's games the library lists.
    pub(super) fn listed(&self) -> usize {
        self.games.iter().filter(|game| game.is_listed()).count()
    }
}

#[derive(Deserialize)]
struct Snapshot {
    version: u32,
    build: String,
    folders: Vec<OsString>,
    files: Vec<(OsString, FileEntry)>,
}

pub(super) fn read(path: &Path, roots: &[PathBuf]) -> Option<(Files, Vec<PathBuf>)> {
    let file = File::open(path).ok()?;
    if file.metadata().ok()?.len() > MAX_BYTES {
        return None;
    }
    let snapshot: Snapshot =
        serde_json::from_reader(std::io::BufReader::new(file.take(MAX_BYTES))).ok()?;
    if snapshot.version != VERSION || snapshot.build.is_empty() {
        return None;
    }
    let folders = snapshot
        .folders
        .into_iter()
        .map(PathBuf::from)
        .filter(|path| roots.contains(path))
        .collect();
    let mut files = Files::new();
    for (path, entry) in snapshot.files {
        let path = PathBuf::from(path);
        if entry.games.iter().any(|game| game.source.path != path) {
            return None;
        }
        if roots.iter().any(|root| path.starts_with(root)) {
            files.insert(path, Arc::new(entry));
        }
    }
    Some((files, folders))
}

pub(super) fn write(path: &Path, files: &Files, folders: &[PathBuf]) -> std::io::Result<()> {
    #[derive(Serialize)]
    struct Image<'a> {
        version: u32,
        build: &'static str,
        folders: Vec<&'a std::ffi::OsStr>,
        files: Vec<(&'a std::ffi::OsStr, &'a FileEntry)>,
    }
    let image = Image {
        version: VERSION,
        build: CLASSIFIER,
        folders: folders.iter().map(|path| path.as_os_str()).collect(),
        files: files
            .iter()
            .filter(|(_, file)| file.stamp.is_some() || !file.games.is_empty())
            .map(|(path, file)| (path.as_os_str(), file.as_ref()))
            .collect(),
    };
    fs::create_dir_all(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?;
    top_runtime::atomic_replace(path, &serde_json::to_vec(&image)?)
}

// Native strings round-trip filenames that cannot be represented in UTF-8.
mod native_path {
    use super::{Deserialize, Deserializer, OsString, Path, PathBuf, Serialize, Serializer};
    pub(super) fn serialize<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
        path.as_os_str().serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<PathBuf, D::Error> {
        OsString::deserialize(deserializer).map(PathBuf::from)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(remote = "Source")]
pub(super) struct SourceData {
    #[serde(with = "native_path")]
    path: PathBuf,
    #[serde(with = "member")]
    member: Option<MemberId>,
}

mod member {
    use super::{Deserialize, Deserializer, MemberId, Serialize, Serializer};
    #[allow(clippy::ref_option)] // Serde passes a reference to the field.
    pub(super) fn serialize<S: Serializer>(
        member: &Option<MemberId>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        member
            .as_ref()
            .map(|id| (id.index(), id.name(), id.shows_member_name()))
            .serialize(serializer)
    }
    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<MemberId>, D::Error> {
        let member = Option::<(usize, String, bool)>::deserialize(deserializer)?;
        Ok(member.map(|(index, name, multiple)| MemberId::listed(index, name, multiple)))
    }
}

pub(super) mod system {
    use super::{Deserialize, Deserializer, Serialize, Serializer, System};
    #[allow(clippy::ref_option, clippy::trivially_copy_pass_by_ref)] // Serde passes a reference to the field.
    pub(in crate::library) fn serialize<S: Serializer>(
        system: &Option<System>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        system.map(|system| system.info().key).serialize(serializer)
    }
    pub(in crate::library) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<System>, D::Error> {
        let key = Option::<String>::deserialize(deserializer)?;
        Ok(key.as_deref().and_then(System::from_key))
    }
}

pub(super) mod family {
    use super::{Deserialize, Deserializer, Family, Serialize, Serializer};
    #[allow(clippy::ref_option, clippy::trivially_copy_pass_by_ref)] // Serde passes a reference to the field.
    pub(in crate::library) fn serialize<S: Serializer>(
        family: &Option<Family>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        family
            .map(top_runtime::content::family_key)
            .serialize(serializer)
    }
    pub(in crate::library) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Family>, D::Error> {
        let key = Option::<String>::deserialize(deserializer)?;
        let Some(key) = key else { return Ok(None) };
        [
            Family::S32x,
            Family::MegaDrive,
            Family::MasterSystem,
            Family::GameGear,
            Family::Sg1000,
            Family::Sc3000,
            Family::NeoGeoCd,
            Family::Atari2600,
            Family::Atari7800,
            Family::NeoGeoPocket,
            Family::NeoGeoPocketColor,
            Family::NeoGeo,
            Family::GameBoy,
            Family::GameBoyColor,
            Family::Snes,
            Family::Nes,
            Family::Fds,
            Family::Lynx,
            Family::Atari5200,
            Family::ColecoVision,
            Family::Atari8Bit,
            Family::Odyssey2,
            Family::PcEngine,
            Family::SuperGrafx,
            Family::GameBoyAdvance,
            Family::Jaguar,
            Family::Gamecom,
            Family::Intellivision,
            Family::VirtualBoy,
        ]
        .into_iter()
        .find(|&family| top_runtime::content::family_key(family) == key)
        .map(Some)
        .ok_or_else(|| serde::de::Error::custom("unknown library family"))
    }
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "mirrors CartridgeDetails serde layout"
)]
#[derive(Deserialize, Serialize)]
#[serde(remote = "CartridgeDetails")]
pub(super) struct Details {
    xband: bool,
    #[serde(default)]
    sgb_enhanced: bool,
    recent_only: bool,
    missing: bool,
    // Such a row never comes from a scan.
    #[serde(skip)]
    built_in: bool,
    #[serde(with = "badge")]
    disc: Option<DiscBadge>,
    // Filled from the settings when the library is published.
    #[serde(skip)]
    disc_target: Option<top_ui::game_list::DiscTargetChoice>,
    #[serde(default)]
    console_badge: Option<String>,
    header_name: Option<String>,
    archive: Option<String>,
    file: Option<String>,
    code: Option<String>,
    publisher: Option<String>,
    year: Option<u16>,
    #[serde(default, with = "neogeo")]
    neogeo: Option<top_ui::game_list::NeoGeoEntry>,
}

mod neogeo {
    use super::{Deserialize, Deserializer, Serialize, Serializer};
    use top_ui::game_list::NeoGeoEntry;
    #[allow(clippy::ref_option)] // Serde passes a reference to the field.
    pub(super) fn serialize<S: Serializer>(
        entry: &Option<NeoGeoEntry>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        entry
            .as_ref()
            .map(|e| (&e.set, &e.parent, &e.support, e.aes_only))
            .serialize(serializer)
    }
    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<NeoGeoEntry>, D::Error> {
        let data = Option::<(String, Option<String>, String, bool)>::deserialize(deserializer)?;
        Ok(data.map(|(set, parent, support, aes_only)| NeoGeoEntry {
            set,
            parent,
            support,
            aes_only,
        }))
    }
}

mod badge {
    use super::{Deserialize, Deserializer, DiscBadge, Serialize, Serializer};
    #[allow(clippy::ref_option)] // Serde passes a reference to the field.
    pub(super) fn serialize<S: Serializer>(
        badge: &Option<DiscBadge>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        badge
            .as_ref()
            .map(|badge| (badge.label, &badge.detail))
            .serialize(serializer)
    }
    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<DiscBadge>, D::Error> {
        let badge = Option::<(String, String)>::deserialize(deserializer)?;
        badge
            .map(|(label, detail)| {
                let label = match label.as_str() {
                    "CD off" => "CD off",
                    "CD?" => "CD?",
                    "CD !" => "CD !",
                    _ => return Err(serde::de::Error::custom("unknown companion disc badge")),
                };
                Ok(DiscBadge {
                    label,
                    detail,
                    mega_cd_pairing: false,
                })
            })
            .transpose()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// ADR-0066 step 3: rows have locators and the version 4 snapshot is what
    /// it was. The text is written out so that a change of layout fails here.
    #[test]
    fn a_version_4_snapshot_reads_and_writes_back_byte_for_byte() {
        // "/r", "/r/a" as the native strings a snapshot holds.
        const ROOT: &str = r#"{"Unix":[47,114]}"#;
        const FILE: &str = r#"{"Unix":[47,114,47,97]}"#;
        let revision = ["7"; 32].join(",");
        let details = concat!(
            r#"{"xband":false,"sgb_enhanced":false,"recent_only":false,"missing":false,"#,
            r#""disc":null,"console_badge":null,"header_name":null,"archive":"a","file":null,"#,
            r#""code":null,"publisher":null,"year":null,"neogeo":null}"#,
        );
        let row = |member: &str| {
            format!(
                concat!(
                    r#"{{"source":{{"path":{},"member":{}}},"size":5,"family":"md","pbc":false,"#,
                    r#""disc":null,"candidate":null,"disc_members":[],"xband_compatible":false,"#,
                    r#""snes_xband_fingerprint":null,"snes_xband_incompatible_board":null,"#,
                    r#""details":{},"region":null}}"#,
                ),
                FILE, member, details
            )
        };
        let stored = format!(
            concat!(
                r#"{{"version":4,"build":"{}","folders":[{}],"files":[[{},"#,
                r#"{{"stamp":{{"size":5,"modified":[false,1,2]}},"revision":[{}],"build":"b","#,
                r#""dependencies":[],"automatic_companion":false,"games":[{},{}]}}]]}}"#,
            ),
            CLASSIFIER,
            ROOT,
            FILE,
            revision,
            row("null"),
            row(r#"[1,"x/b.md",true]"#),
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.json");
        fs::write(&path, &stored).unwrap();
        let root = PathBuf::from("/r");
        let (files, folders) = read(&path, std::slice::from_ref(&root)).expect("a valid snapshot");
        assert_eq!(files[Path::new("/r/a")].games.len(), 2);
        write(&path, &files, &folders).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), stored);
    }
}
