// SPDX-License-Identifier: MPL-2.0
//! `pack.toml` to the typed manifest. The parser goes on after a fault, so
//! that an author sees every one of them at once.

use toml::{
    Spanned,
    de::{DeTable, DeValue},
};

use super::{
    Asset, Body, ByteRange, CellKey, Colours, Conditions, FORMAT, FileReplacement, Flip, Game,
    GameIdentity, Graphics, GraphicsSystem, Grid, Layer, Manifest, Matching, Overlay, PaletteKey,
    PathFault, Place, Problem, Rule, SectorMode, SectorRange, Volume, source::is_ignored,
};

const COMMON: [&str; 4] = ["format", "kind", "pack", "game"];
const GRAPHICS: [&str; 2] = ["graphics", "replace"];
const OVERLAY: [&str; 4] = ["overlay", "file", "sectors", "bytes"];

/// What could be read, and everything that is wrong.
pub(super) struct Parsed {
    /// `pack.name`, when it can be told.
    pub name: Option<String>,
    /// Without the tables that have a fault. Absent when the common part or
    /// the table of the kind is unusable.
    pub manifest: Option<Manifest>,
    /// Every file named with a valid path, in reading order.
    pub assets: Vec<Asset>,
    pub faults: Vec<Fault>,
}

pub(super) struct Fault {
    pub line: u32,
    pub problem: Problem,
}

#[derive(Clone, Copy)]
enum Kind {
    Graphics,
    Overlay,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Form {
    Files,
    Sectors,
    Bytes,
    Patch,
}

/// One table with its name and the line of its header.
struct Section<'a, 'i> {
    name: &'static str,
    table: &'a DeTable<'i>,
    line: u32,
}

impl<'a, 'i> Section<'a, 'i> {
    fn get(&self, key: &str) -> Option<&'a Spanned<DeValue<'i>>> {
        self.table
            .iter()
            .find_map(|(name, value)| (**name.get_ref() == *key).then_some(value))
    }

    fn path(&self, key: &str) -> String {
        if self.name.is_empty() {
            key.into()
        } else {
            format!("{}.{key}", self.name)
        }
    }
}

struct Parser {
    /// The offset at which each line begins.
    lines: Vec<usize>,
    assets: Vec<Asset>,
    faults: Vec<Fault>,
}

pub(super) fn parse(text: &str) -> Parsed {
    let (document, syntax) = DeTable::parse_recoverable(text);
    let root = Section {
        name: "",
        table: document.get_ref(),
        line: 1,
    };
    let name = root
        .get("pack")
        .and_then(|pack| pack.get_ref().get("name"))
        .and_then(|name| name.get_ref().as_str())
        .filter(|name| !name.trim().is_empty())
        .map(str::to_owned);
    let mut parser = Parser {
        lines: std::iter::once(0)
            .chain(text.match_indices('\n').map(|(at, _)| at + 1))
            .collect(),
        assets: Vec::new(),
        faults: Vec::new(),
    };

    // Before anything else: a later format may change every other rule.
    if let Some(value) = root.get("format")
        && let Some(found) = integer(value.get_ref()).filter(|&found| found > FORMAT)
    {
        let line = parser.line(value);
        parser.fault(line, Problem::NewerFormat { found });
        return parser.finish(name, None);
    }
    if !syntax.is_empty() {
        for error in syntax {
            let line = parser.line_at(error.span().map_or(0, |span| span.start));
            parser.fault(line, Problem::Syntax(error.message().to_owned()));
        }
        return parser.finish(name, None);
    }
    let manifest = parser.manifest(&root);
    parser.finish(name, manifest)
}

impl Parser {
    fn finish(mut self, name: Option<String>, manifest: Option<Manifest>) -> Parsed {
        self.faults.sort_by_key(|fault| fault.line);
        Parsed {
            name,
            manifest,
            assets: self.assets,
            faults: self.faults,
        }
    }

    fn line_at(&self, offset: usize) -> u32 {
        let line = self.lines.partition_point(|&start| start <= offset);
        u32::try_from(line).unwrap_or(u32::MAX)
    }

    fn line<T>(&self, value: &Spanned<T>) -> u32 {
        self.line_at(value.span().start)
    }

    fn fault(&mut self, line: u32, problem: Problem) {
        self.faults.push(Fault { line, problem });
    }

    // --- Tables and values -------------------------------------------------

    fn known(&mut self, section: &Section<'_, '_>, known: &[&'static str]) {
        for (key, value) in section.table {
            let name: &str = key.get_ref();
            if !known.contains(&name) {
                let table = match value.get_ref() {
                    DeValue::Table(_) => true,
                    DeValue::Array(items) => {
                        matches!(items.first().map(Spanned::get_ref), Some(DeValue::Table(_)))
                    }
                    _ => false,
                };
                self.fault(
                    self.line(key),
                    Problem::UnknownKey {
                        key: name.to_owned(),
                        table,
                        suggestion: suggest(name, known),
                    },
                );
            }
        }
    }

    fn misplaced(&mut self, section: &Section<'_, '_>, keys: &[&str], needs: &'static str) {
        for key in keys {
            if let Some(value) = section.get(key) {
                self.fault(
                    self.line(value),
                    Problem::MisplacedKey {
                        key: section.path(key),
                        needs,
                    },
                );
            }
        }
    }

    fn wrong(&mut self, line: u32, key: String, found: String, expected: &str) {
        self.fault(
            line,
            Problem::Value {
                key,
                found,
                expected: expected.into(),
            },
        );
    }

    /// Report an absent key. A key that is present with a wrong value has
    /// been reported by whoever read it.
    fn require(&mut self, section: &Section<'_, '_>, key: &str) {
        if section.get(key).is_none() {
            self.fault(
                section.line,
                Problem::MissingKey {
                    key: section.path(key),
                },
            );
        }
    }

    /// The value of `key`, if it is there and `read` accepts it.
    fn value<T>(
        &mut self,
        section: &Section<'_, '_>,
        key: &str,
        expected: &str,
        read: impl FnOnce(&DeValue<'_>) -> Option<T>,
    ) -> Option<T> {
        let value = section.get(key)?;
        let result = read(value.get_ref());
        if result.is_none() {
            let line = self.line(value);
            self.wrong(line, section.path(key), shown(value.get_ref()), expected);
        }
        result
    }

    fn text(&mut self, section: &Section<'_, '_>, key: &str) -> Option<String> {
        self.value(section, key, "text in quotes", |value| {
            value.as_str().map(str::to_owned)
        })
    }

    fn required_text(&mut self, section: &Section<'_, '_>, key: &str) -> Option<String> {
        self.require(section, key);
        self.text(section, key)
    }

    fn flag(&mut self, section: &Section<'_, '_>, key: &str) -> Option<bool> {
        self.value(section, key, "`true` or `false`", boolean)
    }

    fn choice<T: Copy>(
        &mut self,
        section: &Section<'_, '_>,
        key: &str,
        choices: &[(&str, T)],
    ) -> Option<T> {
        self.value(section, key, &one_of(choices), |value| pick(value, choices))
    }

    fn required_choice<T: Copy>(
        &mut self,
        section: &Section<'_, '_>,
        key: &str,
        choices: &[(&str, T)],
    ) -> Option<T> {
        self.require(section, key);
        self.choice(section, key, choices)
    }

    fn table<'a, 'i>(
        &mut self,
        root: &Section<'a, 'i>,
        name: &'static str,
    ) -> Option<Section<'a, 'i>> {
        let Some(value) = root.get(name) else {
            self.fault(
                1,
                Problem::MissingKey {
                    key: format!("[{name}]"),
                },
            );
            return None;
        };
        let line = self.line(value);
        if let DeValue::Table(table) = value.get_ref() {
            return Some(Section { name, table, line });
        }
        let expected = format!("one `[{name}]` table");
        self.wrong(line, name.into(), shown(value.get_ref()), &expected);
        None
    }

    fn tables<'a, 'i>(
        &mut self,
        root: &Section<'a, 'i>,
        name: &'static str,
    ) -> Vec<Section<'a, 'i>> {
        let Some(value) = root.get(name) else {
            return Vec::new();
        };
        let expected = format!("`[[{name}]]` tables, with two brackets");
        let DeValue::Array(items) = value.get_ref() else {
            let line = self.line(value);
            self.wrong(line, name.into(), shown(value.get_ref()), &expected);
            return Vec::new();
        };
        let mut sections = Vec::with_capacity(items.len());
        for item in items {
            let line = self.line(item);
            if let DeValue::Table(table) = item.get_ref() {
                sections.push(Section { name, table, line });
            } else {
                self.wrong(line, name.into(), shown(item.get_ref()), &expected);
            }
        }
        sections
    }

    /// A path of the pack. Every valid one is also kept in `assets`.
    fn asset(&mut self, section: &Section<'_, '_>, key: &str) -> Option<Asset> {
        let path = self.required_text(section, key)?;
        let line = section.get(key).map_or(section.line, |v| self.line(v));
        if let Some(fault) = path_fault(&path) {
            self.fault(line, Problem::Path { path, fault });
            return None;
        }
        let asset = Asset { path, line };
        self.assets.push(asset.clone());
        Some(asset)
    }

    // --- The common part ---------------------------------------------------

    fn manifest(&mut self, root: &Section<'_, '_>) -> Option<Manifest> {
        self.known(root, &[&COMMON[..], &GRAPHICS, &OVERLAY].concat());
        self.require(root, "format");
        self.value(root, "format", "the number 1", |value| {
            integer(value).filter(|&format| format == FORMAT)
        });
        let kind = self.required_choice(
            root,
            "kind",
            &[("graphics", Kind::Graphics), ("overlay", Kind::Overlay)],
        );
        let pack = self.table(root, "pack");
        let head = pack.as_ref().and_then(|pack| self.pack(pack));
        let games = self.games(root);
        let body = match kind? {
            Kind::Graphics => {
                self.misplaced(root, &OVERLAY, "`kind = \"overlay\"`");
                self.graphics(root).map(Body::Graphics)
            }
            Kind::Overlay => {
                self.misplaced(root, &GRAPHICS, "`kind = \"graphics\"`");
                self.overlay(root, &games).map(Body::Overlay)
            }
        };
        let mut manifest = head?;
        manifest.games = games;
        manifest.body = body?;
        Some(manifest)
    }

    /// The manifest with the fields of `[pack]`; the caller fills the rest.
    fn pack(&mut self, pack: &Section<'_, '_>) -> Option<Manifest> {
        self.known(
            pack,
            &["id", "name", "version", "authors", "description", "url"],
        );
        self.require(pack, "id");
        let id = self.value(
            pack,
            "id",
            "lowercase letters, digits and hyphens",
            |value| {
                let id = value.as_str()?;
                let valid = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
                (!id.is_empty() && id.chars().all(valid)).then(|| id.to_owned())
            },
        );
        let name = self.required_text(pack, "name");
        let version = self.required_text(pack, "version");
        let authors = self.value(pack, "authors", "a list of names in quotes", |value| {
            value
                .as_array()?
                .iter()
                .map(|author| author.get_ref().as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
        });
        let description = self.text(pack, "description");
        let url = self.text(pack, "url");
        Some(Manifest {
            id: id?,
            name: name?,
            version: version?,
            authors: authors.unwrap_or_default(),
            description,
            url,
            games: Vec::new(),
            body: Body::Graphics(Graphics {
                system: GraphicsSystem::MegaDrive,
                scale: 1,
                rules: Vec::new(),
            }),
        })
    }

    fn games(&mut self, root: &Section<'_, '_>) -> Vec<Game> {
        let sections = self.tables(root, "game");
        if lacks_tables(root, "game") {
            self.fault(
                1,
                Problem::MissingKey {
                    key: "[[game]]".into(),
                },
            );
        }
        let mut games = Vec::new();
        for section in &sections {
            self.known(section, &["title", "rom-sha1", "disc"]);
            let title = self.text(section, "title");
            let rom = self.hash::<20>(section, "rom-sha1");
            let disc = self.hash::<32>(section, "disc");
            match (section.get("rom-sha1"), section.get("disc")) {
                (Some(_), Some(_)) => self.fault(
                    section.line,
                    Problem::Conflict {
                        first: "game.rom-sha1",
                        second: "game.disc",
                    },
                ),
                (None, None) => self.fault(
                    section.line,
                    Problem::MissingKey {
                        key: "game.rom-sha1` or `game.disc".into(),
                    },
                ),
                _ => {
                    let identity = rom
                        .map(GameIdentity::RomSha1)
                        .or(disc.map(GameIdentity::Disc));
                    games.extend(identity.map(|identity| Game {
                        title,
                        identity,
                        line: section.line,
                    }));
                }
            }
        }
        games
    }

    fn hash<const N: usize>(&mut self, section: &Section<'_, '_>, key: &str) -> Option<[u8; N]> {
        let expected = format!("{} hexadecimal digits", 2 * N);
        self.value(section, key, &expected, |value| hex(value.as_str()?))
    }

    // --- Graphics ----------------------------------------------------------

    fn graphics(&mut self, root: &Section<'_, '_>) -> Option<Graphics> {
        const COLOURS: [(&str, Colours); 2] = [("game", Colours::Game), ("own", Colours::Own)];
        let section = self.table(root, "graphics");
        let mut head = None;
        let mut colours = None;
        if let Some(section) = &section {
            self.known(section, &["system", "scale", "colours"]);
            let systems = [("md", GraphicsSystem::MegaDrive)];
            let system = self.required_choice(section, "system", &systems);
            self.require(section, "scale");
            let scale = self.value(section, "scale", "a whole number from 1 to 4", |value| {
                let scale = u32::try_from(integer(value)?).ok()?;
                (1..=4).contains(&scale).then_some(scale)
            });
            colours = self.required_choice(section, "colours", &COLOURS);
            head = system.zip(scale);
        }
        let mut rules = Vec::new();
        for section in &self.tables(root, "replace") {
            self.known(
                section,
                &[
                    "image",
                    "cell",
                    "cells",
                    "match",
                    "colours",
                    "layer",
                    "priority",
                    "palette-line",
                    "palette",
                    "flip",
                ],
            );
            let image = self.asset(section, "image");
            let grid = self.grid(section);
            let matching = self.choice(
                section,
                "match",
                &[("cell", Matching::Cell), ("group", Matching::Group)],
            );
            let own = self.choice(section, "colours", &COLOURS);
            let conditions = self.conditions(section);
            if let (Some(image), Some(grid), Some(colours)) = (image, grid, own.or(colours)) {
                rules.push(Rule {
                    image,
                    grid,
                    matching: matching.unwrap_or_default(),
                    colours,
                    conditions,
                    line: section.line,
                });
            }
        }
        let (system, scale) = head?;
        colours?;
        Some(Graphics {
            system,
            scale,
            rules,
        })
    }

    fn conditions(&mut self, section: &Section<'_, '_>) -> Conditions {
        const LAYERS: [(&str, Layer); 4] = [
            ("plane-a", Layer::PlaneA),
            ("plane-b", Layer::PlaneB),
            ("window", Layer::Window),
            ("sprite", Layer::Sprite),
        ];
        let expected = format!("{}, or a list of them", one_of(&LAYERS));
        let layers = self.value(section, "layer", &expected, |value| match value {
            DeValue::Array(items) if !items.is_empty() => items
                .iter()
                .map(|item| pick(item.get_ref(), &LAYERS))
                .collect(),
            _ => pick(value, &LAYERS).map(|layer| vec![layer]),
        });
        Conditions {
            layers,
            priority: self.flag(section, "priority"),
            palette_line: self.value(section, "palette-line", "0, 1, 2 or 3", |value| {
                let line = u8::try_from(integer(value)?).ok()?;
                (line < 4).then_some(line)
            }),
            palette: self.value(section, "palette", "16 lowercase hex digits", |value| {
                key64(value.as_str()?).map(PaletteKey)
            }),
            flip: self.choice(
                section,
                "flip",
                &[
                    ("none", Flip::None),
                    ("h", Flip::Horizontal),
                    ("v", Flip::Vertical),
                    ("hv", Flip::Both),
                ],
            ),
        }
    }

    fn grid(&mut self, section: &Section<'_, '_>) -> Option<Grid> {
        const CELL: &str = "a cell key of 16 lowercase hex digits, `\"blank\"` or `\"-\"`";
        const ROWS: &str = "a list of rows, each a list of cell keys";
        match (section.get("cell"), section.get("cells")) {
            (Some(_), Some(_)) => {
                self.fault(
                    section.line,
                    Problem::Conflict {
                        first: "replace.cell",
                        second: "replace.cells",
                    },
                );
                None
            }
            (None, None) => {
                self.fault(
                    section.line,
                    Problem::MissingKey {
                        key: "replace.cells` or `replace.cell".into(),
                    },
                );
                None
            }
            (Some(_), None) => {
                let cell = self.value(section, "cell", CELL, cell)?;
                Some(Grid {
                    columns: 1,
                    rows: 1,
                    cells: vec![cell],
                })
            }
            (None, Some(value)) => {
                let key = || section.path("cells");
                let rows = value.get_ref().as_array().filter(|rows| !rows.is_empty());
                let Some(rows) = rows else {
                    let line = self.line(value);
                    self.wrong(line, key(), shown(value.get_ref()), ROWS);
                    return None;
                };
                let before = self.faults.len();
                let mut columns = None;
                let mut cells = Vec::new();
                for row in rows {
                    let line = self.line(row);
                    let Some(row) = row.get_ref().as_array().filter(|row| !row.is_empty()) else {
                        self.wrong(line, key(), shown(row.get_ref()), ROWS);
                        continue;
                    };
                    let width = *columns.get_or_insert(row.len());
                    if row.len() != width {
                        let found = format!("a row of {} cells", row.len());
                        let expected = format!("{width}, as in the first row");
                        self.wrong(line, key(), found, &expected);
                    }
                    for item in row {
                        if let Some(cell) = cell(item.get_ref()) {
                            cells.push(cell);
                        } else {
                            let line = self.line(item);
                            self.wrong(line, key(), shown(item.get_ref()), CELL);
                        }
                    }
                }
                if self.faults.len() > before {
                    return None;
                }
                Some(Grid {
                    columns: u32::try_from(columns?).ok()?,
                    rows: u32::try_from(rows.len()).ok()?,
                    cells,
                })
            }
        }
    }

    // --- Overlays ----------------------------------------------------------

    fn overlay(&mut self, root: &Section<'_, '_>, games: &[Game]) -> Option<Overlay> {
        let section = self.table(root, "overlay")?;
        self.known(
            &section,
            &["form", "volume", "grow", "md-checksum", "patch", "result"],
        );
        let form = self.required_choice(
            &section,
            "form",
            &[
                ("files", Form::Files),
                ("sectors", Form::Sectors),
                ("bytes", Form::Bytes),
                ("patch", Form::Patch),
            ],
        )?;
        let forms: [(Form, &[&str], &[&'static str], &'static str); 4] = [
            (Form::Files, &["volume"], &["file"], "`form = \"files\"`"),
            (Form::Sectors, &[], &["sectors"], "`form = \"sectors\"`"),
            (
                Form::Bytes,
                &["grow", "md-checksum"],
                &["bytes"],
                "`form = \"bytes\"`",
            ),
            (Form::Patch, &["patch"], &[], "`form = \"patch\"`"),
        ];
        for (owner, keys, tables, needs) in forms {
            if owner != form {
                self.misplaced(&section, keys, needs);
                self.misplaced(root, tables, needs);
                continue;
            }
            for &table in tables {
                if lacks_tables(root, table) {
                    self.fault(section.line, Problem::EmptyOverlay { table });
                }
            }
        }
        self.game_identities(form, games);
        match form {
            Form::Files => {
                let volume =
                    self.required_choice(&section, "volume", &[("iso9660", Volume::Iso9660)]);
                let result = self.hash(&section, "result");
                let files = self.files(root);
                Some(Overlay::Files {
                    volume: volume?,
                    files,
                    result,
                })
            }
            Form::Sectors => Some(Overlay::Sectors {
                result: self.hash(&section, "result"),
                ranges: self.sectors(root),
            }),
            Form::Bytes => Some(Overlay::Bytes {
                grow: self.flag(&section, "grow").unwrap_or_default(),
                fix_md_checksum: self
                    .choice(&section, "md-checksum", &[("fix", true)])
                    .unwrap_or_default(),
                result: self.hash(&section, "result"),
                ranges: self.bytes(root),
            }),
            Form::Patch => {
                let patch = self.asset(&section, "patch");
                let result = self.hash(&section, "result");
                Some(Overlay::Patch {
                    patch: patch?,
                    result,
                })
            }
        }
    }

    /// An overlay changes a disc or a ROM, never either: a game named by the
    /// other identity could never match.
    fn game_identities(&mut self, form: Form, games: &[Game]) {
        let disc = matches!(form, Form::Files | Form::Sectors);
        for game in games {
            let (key, needs) = match game.identity {
                GameIdentity::RomSha1(_) if disc => {
                    ("game.rom-sha1", "`form = \"bytes\"` or `form = \"patch\"`")
                }
                GameIdentity::Disc(_) if !disc => {
                    ("game.disc", "`form = \"files\"` or `form = \"sectors\"`")
                }
                _ => continue,
            };
            self.fault(
                game.line,
                Problem::MisplacedKey {
                    key: key.into(),
                    needs,
                },
            );
        }
    }

    fn files(&mut self, root: &Section<'_, '_>) -> Vec<FileReplacement> {
        let mut files = Vec::new();
        for section in &self.tables(root, "file") {
            self.known(section, &["path", "with", "place"]);
            let path = self.required_text(section, "path");
            let with = self.asset(section, "with");
            let place = self.choice(
                section,
                "place",
                &[("auto", Place::Auto), ("in-place", Place::InPlace)],
            );
            if let (Some(path), Some(with)) = (path, with) {
                files.push(FileReplacement {
                    path,
                    with,
                    place: place.unwrap_or_default(),
                    line: section.line,
                });
            }
        }
        files
    }

    fn sectors(&mut self, root: &Section<'_, '_>) -> Vec<SectorRange> {
        let mut ranges = Vec::new();
        for section in &self.tables(root, "sectors") {
            self.known(section, &["lba", "mode", "file"]);
            self.require(section, "lba");
            let lba = self.value(section, "lba", "a sector number from 0", |value| {
                u32::try_from(integer(value)?).ok()
            });
            let mode = self.required_choice(
                section,
                "mode",
                &[("mode1", SectorMode::Mode1), ("raw", SectorMode::Raw)],
            );
            let file = self.asset(section, "file");
            if let (Some(lba), Some(mode), Some(file)) = (lba, mode, file) {
                ranges.push(SectorRange {
                    lba,
                    mode,
                    file,
                    line: section.line,
                });
            }
        }
        ranges
    }

    fn bytes(&mut self, root: &Section<'_, '_>) -> Vec<ByteRange> {
        let mut ranges = Vec::new();
        for section in &self.tables(root, "bytes") {
            self.known(section, &["at", "file"]);
            self.require(section, "at");
            let at = self.value(section, "at", "an offset from 0", integer);
            let file = self.asset(section, "file");
            if let (Some(at), Some(file)) = (at, file) {
                ranges.push(ByteRange {
                    at,
                    file,
                    line: section.line,
                });
            }
        }
        ranges
    }
}

/// Whether not one `[[name]]` is there. A value of another type is not absent.
fn lacks_tables(root: &Section<'_, '_>, name: &str) -> bool {
    root.get(name)
        .is_none_or(|value| matches!(value.get_ref(), DeValue::Array(items) if items.is_empty()))
}

fn boolean(value: &DeValue<'_>) -> Option<bool> {
    match value {
        DeValue::Boolean(flag) => Some(*flag),
        _ => None,
    }
}

/// A whole number that is not negative.
fn integer(value: &DeValue<'_>) -> Option<u64> {
    let number = value.as_integer()?;
    u64::from_str_radix(number.as_str(), number.radix()).ok()
}

fn pick<T: Copy>(value: &DeValue<'_>, choices: &[(&str, T)]) -> Option<T> {
    let text = value.as_str()?;
    choices
        .iter()
        .find_map(|&(name, choice)| (name == text).then_some(choice))
}

fn one_of<T>(choices: &[(&str, T)]) -> String {
    let names: Vec<_> = choices
        .iter()
        .map(|(name, _)| format!("`\"{name}\"`"))
        .collect();
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

/// A cell of a grid: `Some(None)` is `"-"`.
#[expect(clippy::option_option, reason = "refused, no cell, and a cell")]
fn cell(value: &DeValue<'_>) -> Option<Option<CellKey>> {
    match value.as_str()? {
        "-" => Some(None),
        "blank" => Some(Some(CellKey::BLANK)),
        key => key64(key).map(|key| Some(CellKey(key))),
    }
}

fn key64(text: &str) -> Option<u64> {
    let digit = |c: u8| c.is_ascii_digit() || (b'a'..=b'f').contains(&c);
    (text.len() == 16 && text.bytes().all(digit))
        .then(|| u64::from_str_radix(text, 16).ok())
        .flatten()
}

fn hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != 2 * N || !text.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0; N];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * index..2 * index + 2], 16).ok()?;
    }
    Some(bytes)
}

/// A value as an error message shows it.
fn shown(value: &DeValue<'_>) -> String {
    const MOST: usize = 60;
    match value {
        DeValue::String(text) if text.chars().count() > MOST => {
            format!("`\"{}…\"`", text.chars().take(MOST).collect::<String>())
        }
        DeValue::String(text) => format!("`\"{text}\"`"),
        DeValue::Integer(number) => format!("`{number}`"),
        DeValue::Float(number) => format!("`{number}`"),
        DeValue::Boolean(flag) => format!("`{flag}`"),
        DeValue::Datetime(_) => "a date".into(),
        DeValue::Array(items) if items.is_empty() => "an empty list".into(),
        DeValue::Array(_) => "a list".into(),
        DeValue::Table(_) => "a table".into(),
    }
}

fn path_fault(path: &str) -> Option<PathFault> {
    let bytes = path.as_bytes();
    if path.contains('\\') {
        Some(PathFault::Backslash)
    } else if path.starts_with('/') {
        Some(PathFault::Absolute)
    } else if bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some(PathFault::DriveLetter)
    } else if path.split('/').any(|name| name == "..") {
        Some(PathFault::Parent)
    } else if path.split('/').any(str::is_empty) {
        Some(PathFault::Empty)
    } else if path.split('/').any(is_ignored) {
        Some(PathFault::Ignored)
    } else {
        None
    }
}

/// The known key closest to a misspelt one, at most two edits away.
fn suggest(key: &str, known: &[&'static str]) -> Option<&'static str> {
    let key: Vec<char> = key.chars().take(33).collect();
    if key.len() > 32 {
        return None;
    }
    known
        .iter()
        .map(|&name| (edits(&key, name), name))
        .filter(|&(edits, name)| edits <= 2 && edits < name.len().min(key.len()))
        .min_by_key(|&(edits, _)| edits)
        .map(|(_, name)| name)
}

/// Insertions, deletions and substitutions between two words.
fn edits(from: &[char], to: &str) -> usize {
    let mut row: Vec<usize> = (0..=from.len()).collect();
    for (index, wanted) in to.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = index + 1;
        for (at, &have) in from.iter().enumerate() {
            let substituted = diagonal + usize::from(have != wanted);
            diagonal = row[at + 1];
            row[at + 1] = substituted.min(diagonal + 1).min(row[at] + 1);
        }
    }
    row[from.len()]
}
