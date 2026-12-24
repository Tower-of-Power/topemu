// SPDX-License-Identifier: MPL-2.0
//! Memory cards and other units: one that goes into a socket, and what the
//! player calls it (ADR-0070 §2.3 N4 and §2.4).
//!
//! # Rules
//!
//! 1. A unit is its id. `save-units.toml` has titles and write-protect switches
//!    and nothing that a card needs: without the file the cards are still in the
//!    folder of saves, and [`stored`] finds them.
//! 2. A file that cannot be read as this format is not written over.
//! 3. What another version put into the file stays there.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};
use top_host_api::{
    SaveDecl, SaveId,
    saves::{ClockPart, FirstImage, SaveSize},
};
use top_session::save_set::UnitTag;

use crate::{
    content_key::hex,
    io_worker::{at_path, atomic_replace, read_optional},
    save_media::FileSize,
    save_names::{Holder, NoName, SaveFiles, new_unit, save_files, unit_tag},
};

/// A unit and the socket that it goes into, for
/// [`Command::InsertUnit`](crate::Command::InsertUnit).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Unit {
    pub at: SaveId,
    /// The id of the device in the port's declaration.
    pub device: u32,
    pub tag: UnitTag,
    /// The player's write-protect switch.
    pub protected: bool,
    pub(crate) files: SaveFiles,
    pub(crate) size: FileSize,
    /// The contents of a new one.
    pub(crate) first: Vec<u8>,
}

impl Unit {
    /// The unit with this id, for the socket `at` of a family with this slug and
    /// this list.
    ///
    /// # Errors
    /// Refuses a row that is no unit, one whose size or first contents only the
    /// family knows, and one with a clock beside its memory, which nothing writes
    /// for a unit yet.
    pub fn new(
        slug: &str,
        decls: &[SaveDecl],
        at: SaveId,
        device: u32,
        id: [u8; 16],
        protected: bool,
    ) -> Result<Self, NoName> {
        let row = usize::from(at.decl);
        let files = save_files(slug, decls, row, Holder::Unit(id))?;
        let decl = &decls[row];
        let (SaveSize::Fixed(size), FirstImage::Fill(fill)) = (decl.size, decl.first) else {
            return Err(NoName::Declaration);
        };
        if decl.clock == ClockPart::Beside {
            return Err(NoName::Declaration);
        }
        at.validate(decls).map_err(|_| NoName::Declaration)?;
        Ok(Self {
            at,
            device,
            tag: unit_tag(slug, decl.key, id),
            protected,
            files,
            size: FileSize::Exactly(size.into()),
            first: vec![fill; usize::try_from(size).map_err(|_| NoName::Declaration)?],
        })
    }
}

/// The ids of the units of one kind that have a file in the folder of saves, in
/// the order of the ids.
///
/// # Errors
/// Reports a folder that cannot be read. One that does not exist has no units.
pub fn stored(saves: &Path, slug: &str, decl: &SaveDecl) -> io::Result<Vec<[u8; 16]>> {
    let list = match fs::read_dir(saves) {
        Ok(list) => list,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(at_path(saves, error)),
    };
    let start = format!("{slug}-{}-", decl.key);
    let end = format!(".{}", decl.extension);
    let mut ids = Vec::new();
    for entry in list {
        let entry = entry.map_err(|error| at_path(saves, error))?;
        if !entry.path().is_file() {
            continue;
        }
        let name = entry.file_name();
        let id = name
            .to_str()
            .and_then(|name| name.strip_prefix(&start)?.strip_suffix(&end))
            .and_then(parse);
        ids.extend(id);
    }
    ids.sort_unstable();
    Ok(ids)
}

/// Makes a new unit from the plain contents of one, such as the file of another
/// program (ADR-0070 B6). It replaces no other. The answer is its id.
///
/// # Errors
/// Refuses contents of another length, a row that is no unit of one size, and
/// reports a file that cannot be written.
pub fn import(saves: &Path, slug: &str, decl: &SaveDecl, image: &[u8]) -> io::Result<[u8; 16]> {
    let invalid = |text: String| io::Error::new(io::ErrorKind::InvalidData, text);
    let SaveSize::Fixed(size) = decl.size else {
        return Err(io::ErrorKind::Unsupported.into());
    };
    if image.len() as u64 != u64::from(size) {
        let found = image.len();
        return Err(invalid(format!(
            "the file has {found} bytes and a card has {size}"
        )));
    }
    let id = new_unit()?;
    let files = save_files(slug, std::slice::from_ref(decl), 0, Holder::Unit(id))
        .map_err(|error| invalid(format!("no name for the unit: {error:?}")))?;
    let name = files.memory.ok_or(io::ErrorKind::Unsupported)?;
    fs::create_dir_all(saves).map_err(|error| at_path(saves, error))?;
    let path = saves.join(name);
    if path.try_exists().map_err(|error| at_path(&path, error))? {
        return Err(at_path(&path, io::ErrorKind::AlreadyExists.into()));
    }
    atomic_replace(&path, image).map_err(|error| at_path(&path, error))?;
    Ok(id)
}

/// 32 lower-case digits, as in the name of the file.
fn parse(text: &str) -> Option<[u8; 16]> {
    let id = u128::from_str_radix(text, 16).ok()?.to_be_bytes();
    (hex("", &id) == text).then_some(id)
}

/// What the player set for a unit.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Label {
    /// Empty for one without a title. The desktop then shows a number.
    pub title: String,
    pub protected: bool,
}

/// `save-units.toml` in the folder of settings.
pub struct UnitLabels {
    path: PathBuf,
    document: DocumentMut,
}

impl UnitLabels {
    /// # Errors
    /// Names a file that cannot be read or is not in this format.
    pub fn open(path: PathBuf) -> io::Result<Self> {
        let invalid =
            |error: String| at_path(&path, io::Error::new(io::ErrorKind::InvalidData, error));
        let bytes = read_optional(&path).map_err(|error| at_path(&path, error))?;
        let text = String::from_utf8(bytes.unwrap_or_default())
            .map_err(|error| invalid(error.to_string()))?;
        let document: DocumentMut = text
            .parse()
            .map_err(|error: toml_edit::TomlError| invalid(error.to_string()))?;
        if document
            .get("unit")
            .is_some_and(|rows| !rows.is_array_of_tables())
        {
            return Err(invalid("\"unit\" is not a list of tables".into()));
        }
        Ok(Self { path, document })
    }

    #[must_use]
    pub fn get(&self, unit: UnitTag) -> Label {
        let rows = self.document.get("unit").and_then(Item::as_array_of_tables);
        let Some(row) = rows.and_then(|rows| rows.iter().find(|row| is(row, unit))) else {
            return Label::default();
        };
        Label {
            title: row
                .get("title")
                .and_then(Item::as_str)
                .unwrap_or_default()
                .to_owned(),
            protected: row
                .get("protected")
                .and_then(Item::as_bool)
                .unwrap_or_default(),
        }
    }

    /// Stores the label and writes the file.
    ///
    /// # Errors
    /// Reports a file that cannot be written. The label is set all the same.
    pub fn set(&mut self, unit: UnitTag, label: &Label) -> io::Result<()> {
        let rows = self
            .document
            .entry("unit")
            .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()))
            .as_array_of_tables_mut()
            .ok_or(io::ErrorKind::InvalidData)?;
        let place = rows.iter().position(|row| is(row, unit));
        if place.is_none() {
            let mut row = Table::new();
            row.insert("tag", value(hex("", &unit)));
            rows.push(row);
        }
        let row = rows
            .get_mut(place.unwrap_or(rows.len() - 1))
            .ok_or(io::ErrorKind::InvalidData)?;
        row.insert("title", value(&label.title));
        row.insert("protected", value(label.protected));
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|error| at_path(dir, error))?;
        }
        atomic_replace(&self.path, self.document.to_string().as_bytes())
            .map_err(|error| at_path(&self.path, error))
    }
}

fn is(row: &Table, unit: UnitTag) -> bool {
    row.get("tag").and_then(Item::as_str) == Some(&hex("", &unit))
}

#[cfg(test)]
mod tests {
    use top_host_api::{
        DevicePath,
        saves::{SaveForm, SaveOwner},
    };

    use super::*;
    use crate::tests::Scratch;

    const LIST: &[SaveDecl] = &[SaveDecl {
        key: "card",
        label: "Memory card",
        owner: SaveOwner::Unit,
        size: SaveSize::Fixed(4),
        form: SaveForm::Raw,
        clock: ClockPart::None,
        extension: "mcr",
        first: FirstImage::Fill(0xff),
    }];
    const AT: SaveId = SaveId {
        console: 0,
        decl: 0,
        at: DevicePath::port(2),
    };

    #[test]
    fn a_unit_knows_its_tag_its_file_and_its_first_contents() {
        let id = std::array::from_fn(|at| u8::try_from(at).unwrap());
        let unit = Unit::new("psx", LIST, AT, 7, id, true).unwrap();
        // From a separate program (ADR-0070 U5).
        assert_eq!(
            hex("", &unit.tag),
            "36a06c6d68127b3d2b14f1127a78ac3e1ed6baaa1de2b143d299914636009030"
        );
        assert_eq!(
            unit.files.memory.as_deref(),
            Some("psx-card-000102030405060708090a0b0c0d0e0f.mcr")
        );
        assert_eq!(unit.first, [0xff; 4]);
        let generated = [SaveDecl {
            first: FirstImage::Generated,
            ..LIST[0]
        }];
        let clock = [SaveDecl {
            clock: ClockPart::Beside,
            ..LIST[0]
        }];
        for (list, at) in [
            (&generated[..], AT),
            (&clock[..], AT),
            (LIST, SaveId { decl: 1, ..AT }),
        ] {
            assert_eq!(
                Unit::new("psx", list, at, 7, id, false),
                Err(NoName::Declaration)
            );
        }
    }

    #[test]
    fn the_cards_in_the_folder_are_found_without_a_list() {
        let dir = Scratch::new();
        let find = |dir: &Path| stored(dir, "psx", &LIST[0]).unwrap();
        assert_eq!(find(&dir.0.join("none")), [[0; 16]; 0]);
        for name in [
            "psx-card-ffffffffffffffffffffffffffffffff.mcr",
            "psx-card-00000000000000000000000000000001.mcr",
            "psx-card-00000000000000000000000000000001.mcr.lock",
            "psx-card-0000000000000000000000000000000A.mcr",
            "psx-card-1.mcr",
            "n64-card-00000000000000000000000000000002.mcr",
        ] {
            fs::write(dir.0.join(name), []).unwrap();
        }
        fs::create_dir(dir.0.join(format!("psx-card-{}.mcr", "2".repeat(32)))).unwrap();
        assert_eq!(find(&dir.0), [1_u128.to_be_bytes(), [0xff; 16]]);
    }

    #[test]
    fn an_import_makes_a_new_card_and_replaces_none() {
        let dir = Scratch::new();
        let saves = dir.0.join("saves");
        let import = |image: &[u8]| import(&saves, "psx", &LIST[0], image);
        let ids = [import(&[1; 4]).unwrap(), import(&[1; 4]).unwrap()];
        assert_ne!(ids[0], ids[1]);
        for id in ids {
            let unit = Unit::new("psx", LIST, AT, 7, id, false).unwrap();
            let path = saves.join(unit.files.memory.unwrap());
            assert_eq!(fs::read(path).unwrap(), [1; 4]);
        }
        for wrong in [&[][..], &[1; 5]] {
            let error = import(wrong).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        }
        assert_eq!(stored(&saves, "psx", &LIST[0]).unwrap().len(), 2);
    }

    #[test]
    fn a_label_is_kept_and_the_rest_of_the_file_too() {
        let dir = Scratch::new();
        let path = dir.0.join("settings").join("save-units.toml");
        let mut labels = UnitLabels::open(path.clone()).unwrap();
        assert_eq!(labels.get([1; 32]), Label::default());
        let label = |title: &str, protected| Label {
            title: title.into(),
            protected,
        };
        labels.set([1; 32], &label("Racing \"A\"", false)).unwrap();
        labels.set([2; 32], &label("", true)).unwrap();
        let mut text = fs::read_to_string(&path).unwrap();
        text.push_str("later = 3\n");
        fs::write(&path, format!("# mine\nformat = 9\n{text}")).unwrap();

        let mut labels = UnitLabels::open(path.clone()).unwrap();
        assert_eq!(labels.get([1; 32]), label("Racing \"A\"", false));
        labels.set([1; 32], &label("Racing", true)).unwrap();
        let labels = UnitLabels::open(path.clone()).unwrap();
        assert_eq!(labels.get([1; 32]), label("Racing", true));
        assert_eq!(labels.get([2; 32]), label("", true));
        let text = fs::read_to_string(&path).unwrap();
        for kept in ["# mine", "format = 9", "later = 3"] {
            assert!(text.contains(kept), "{text}");
        }

        for broken in ["unit = 3", "unit = [", "[unit]"] {
            fs::write(&path, broken).unwrap();
            let error = UnitLabels::open(path.clone()).err().unwrap();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{broken}");
        }
    }
}
