// SPDX-License-Identifier: MPL-2.0
//! What is wrong with a pack, as data. The `Display` text is the English
//! message of the command line; the desktop localises the same values.

use std::fmt;

use super::{Colours, FORMAT};

/// One fault of one pack.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackError {
    /// The pack's `name`, or its file name while the manifest cannot tell.
    pub pack: String,
    /// The line of `pack.toml` that caused it, counted from 1.
    pub line: Option<u32>,
    pub problem: Problem,
}

/// The kinds of fault, each with what was found and what was expected.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Problem {
    /// The pack itself, or one of its folders, cannot be read.
    Unreadable(String),
    /// Neither a folder nor a zip file.
    NotAPack,
    /// No `pack.toml` where one is accepted. `found` is a name that differs
    /// from it only by case.
    NoManifest {
        found: Option<String>,
    },
    /// A zip whose root holds several packs: their folders.
    SeveralPacks(Vec<String>),
    /// More files than the reader accepts.
    TooManyFiles {
        limit: usize,
    },
    /// The manifest is larger than the reader accepts.
    ManifestTooLarge {
        limit: u64,
    },
    /// Two files share one path once their names are normalised.
    DuplicatePath {
        path: String,
    },
    /// A zip member that is neither stored nor deflated.
    Compression {
        path: String,
        method: String,
    },
    /// An encrypted zip member.
    Encrypted {
        path: String,
    },
    /// The pack was written for a later format.
    NewerFormat {
        found: u64,
    },
    /// The manifest is not valid TOML.
    Syntax(String),
    UnknownKey {
        key: String,
        table: bool,
        suggestion: Option<&'static str>,
    },
    MissingKey {
        key: String,
    },
    /// A known key where it has no meaning. `needs` says where it has one.
    MisplacedKey {
        key: String,
        needs: &'static str,
    },
    /// Two keys of which only one may be given.
    Conflict {
        first: &'static str,
        second: &'static str,
    },
    /// An overlay without one table of its form.
    EmptyOverlay {
        table: &'static str,
    },
    /// A value of the wrong type, or outside the values a key accepts.
    Value {
        key: String,
        found: String,
        expected: String,
    },
    /// A path that no pack may contain.
    Path {
        path: String,
        fault: PathFault,
    },
    /// A named file is absent. `found` differs from it only by case.
    MissingFile {
        path: String,
        found: Option<String>,
    },
    /// A named file is a symbolic link, or lies beneath one.
    Link {
        path: String,
    },
    /// A named file is a folder or another special file.
    NotAFile {
        path: String,
    },
    /// One file is named by two spellings that only normalisation unites.
    TwoSpellings {
        path: String,
        other: String,
    },
    /// A named file cannot be read.
    FileUnreadable {
        path: String,
        reason: String,
    },
    /// The picture does not cover its grid at the pack's scale.
    PictureSize {
        path: String,
        /// Columns and rows of the grid.
        cells: (u32, u32),
        scale: u32,
        found: (u32, u32),
        expected: (u32, u32),
    },
    /// The picture's form does not match its rule's `colours`.
    PictureForm {
        path: String,
        colours: Colours,
        found: PictureForm,
    },
    /// Not a PNG, or a damaged one.
    PictureBroken {
        path: String,
        reason: String,
    },
}

/// Why a path of the manifest is refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PathFault {
    /// Empty, or with an empty name between two `/`.
    Empty,
    /// A `..` component.
    Parent,
    /// A leading `/`.
    Absolute,
    Backslash,
    DriveLetter,
    /// A name that packs ignore: `.` and every name that begins with it,
    /// `__MACOSX`, `Thumbs.db` and `desktop.ini`.
    Ignored,
}

/// The form of a refused picture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PictureForm {
    Indexed { colours: usize },
    Grey,
    TrueColour,
    SixteenBit,
}

impl fmt::Display for PathFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "a name in it is empty",
            Self::Parent => "a pack cannot name files outside itself with `..`",
            Self::Absolute => "a path starts at the pack's folder, without a leading `/`",
            Self::Backslash => "names are separated by `/`, not by a backslash",
            Self::DriveLetter => "a path starts at the pack's folder, without a drive letter",
            Self::Ignored => {
                "packs ignore names that begin with `.`, `__MACOSX`, `Thumbs.db` and `desktop.ini`"
            }
        })
    }
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let pack = &self.pack;
        if self.problem.is_about_manifest() {
            write!(f, "{pack}, `pack.toml`")?;
            if let Some(line) = self.line {
                write!(f, " line {line}")?;
            }
            let end = match &self.problem {
                Problem::UnknownKey {
                    suggestion: Some(_),
                    ..
                } => "",
                _ => ".",
            };
            return write!(f, ": {}{end}", ManifestText(&self.problem));
        }
        let line = Line(self.line);
        match &self.problem {
            Problem::NewerFormat { found } => write!(
                f,
                "{pack} needs a newer TopEmu (pack format {found}, this version reads {FORMAT})."
            ),
            Problem::MissingFile { path, found } => {
                write!(f, "{pack}: `{path}`{line} is not in the pack.")?;
                if let Some(found) = found {
                    write!(f, " Found `{found}`: names are case-sensitive.")?;
                }
                Ok(())
            }
            Problem::Link { path } => write!(
                f,
                "{pack}: `{path}`{line} is a symbolic link. Put the file itself in the pack."
            ),
            Problem::NotAFile { path } => write!(f, "{pack}: `{path}`{line} is not a file."),
            Problem::TwoSpellings { path, other } => write!(
                f,
                "{pack}: `{path}`{line} and `{other}` are one file written with different \
                 Unicode characters. Write the path the same way everywhere."
            ),
            Problem::FileUnreadable { path, reason } => {
                write!(f, "{pack}: `{path}`{line} cannot be read: {reason}.")
            }
            Problem::PictureSize {
                path,
                cells,
                scale,
                found,
                expected,
            } => write!(
                f,
                "{pack}: `{path}`{line} is {} × {}. {} by {} cells at scale {scale} need {} × {}.",
                found.0, found.1, cells.0, cells.1, expected.0, expected.1
            ),
            Problem::PictureForm {
                path,
                colours,
                found,
            } => {
                write!(f, "{pack}: `{path}`{line} ")?;
                form_text(f, *colours, *found)
            }
            Problem::PictureBroken { path, reason } => {
                write!(f, "{pack}: `{path}`{line} is not a usable PNG: {reason}.")
            }
            other => write!(f, "{pack}: {}.", SourceText(other)),
        }
    }
}

impl std::error::Error for PackError {}

impl Problem {
    const fn is_about_manifest(&self) -> bool {
        matches!(
            self,
            Self::ManifestTooLarge { .. }
                | Self::Syntax(_)
                | Self::UnknownKey { .. }
                | Self::MissingKey { .. }
                | Self::MisplacedKey { .. }
                | Self::Conflict { .. }
                | Self::EmptyOverlay { .. }
                | Self::Value { .. }
                | Self::Path { .. }
        )
    }
}

struct Line(Option<u32>);

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.map_or(Ok(()), |line| write!(f, " (line {line})"))
    }
}

struct ManifestText<'a>(&'a Problem);

impl fmt::Display for ManifestText<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Problem::ManifestTooLarge { limit } => {
                write!(f, "the file is larger than {} MiB", limit >> 20)
            }
            Problem::Syntax(reason) => write!(f, "this is not valid TOML: {reason}"),
            Problem::UnknownKey {
                key,
                table,
                suggestion,
            } => {
                let what = if *table { "table" } else { "key" };
                write!(f, "unknown {what} `{key}`. ")?;
                match suggestion {
                    Some(known) => write!(f, "Did you mean `{known}`?"),
                    None => f.write_str("If it is not a mistake, the pack needs a newer TopEmu"),
                }
            }
            Problem::MissingKey { key } => write!(f, "`{key}` is missing"),
            Problem::MisplacedKey { key, needs } => write!(f, "`{key}` belongs with {needs}"),
            Problem::Conflict { first, second } => {
                write!(f, "`{first}` and `{second}` cannot be given together")
            }
            Problem::EmptyOverlay { table } => write!(
                f,
                "the overlay changes nothing: it has no `[[{table}]]` table"
            ),
            Problem::Value {
                key,
                found,
                expected,
            } => write!(f, "`{key}` is {found}. Expected {expected}"),
            Problem::Path { path, fault } => write!(f, "`{path}` is not a path in a pack: {fault}"),
            _ => Ok(()),
        }
    }
}

struct SourceText<'a>(&'a Problem);

impl fmt::Display for SourceText<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Problem::Unreadable(reason) => write!(f, "cannot be read: {reason}"),
            Problem::NotAPack => f.write_str("a pack is a folder or a zip file"),
            Problem::NoManifest { found: None } => f.write_str("there is no `pack.toml` in it"),
            Problem::NoManifest { found: Some(found) } => write!(
                f,
                "there is no `pack.toml` in it. Found `{found}`: names are case-sensitive"
            ),
            Problem::SeveralPacks(folders) => write!(
                f,
                "this zip holds several packs ({}). Make one zip of each",
                folders.join(", ")
            ),
            Problem::TooManyFiles { limit } => write!(f, "it holds more than {limit} files"),
            Problem::DuplicatePath { path } => write!(f, "two files have the path `{path}`"),
            Problem::Compression { path, method } => write!(
                f,
                "`{path}` is compressed with {method}. Expected a zip with stored or deflated files"
            ),
            Problem::Encrypted { path } => write!(
                f,
                "`{path}` is encrypted. Expected a zip without a password"
            ),
            _ => Ok(()),
        }
    }
}

fn form_text(f: &mut fmt::Formatter<'_>, colours: Colours, found: PictureForm) -> fmt::Result {
    match (colours, found) {
        (Colours::Game, PictureForm::Indexed { colours }) => write!(
            f,
            "has a palette of {colours} colours. Save it with 16 colours; 64 is the most a \
             picture may have."
        ),
        (Colours::Game, _) => f.write_str(
            "is not an indexed picture. Save it with 16 colours, or set `colours = \"own\"` for \
             this rule.",
        ),
        (Colours::Own, PictureForm::Indexed { .. }) => f.write_str(
            "is an indexed picture. Save it as RGBA with 8 bits per channel, or set `colours = \
             \"game\"` for this rule.",
        ),
        (Colours::Own, PictureForm::SixteenBit) => {
            f.write_str("has 16 bits per channel. Save it as RGBA with 8 bits per channel.")
        }
        (Colours::Own, _) => {
            f.write_str("is a grey picture without alpha. Save it as RGBA with 8 bits per channel.")
        }
    }
}
