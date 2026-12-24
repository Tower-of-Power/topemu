// SPDX-License-Identifier: MPL-2.0
//! The save media of a system as data (ADR-0070 §2.2).
//!
//! A family lists every part that keeps its contents without power: one
//! [`SaveDecl`] for each physical part. A start answers which of them it has, as
//! [`SaveId`]s.
//!
//! # Rules
//!
//! 1. The hardware decides the owner. Bytes that go along when the cartridge
//!    moves to another console belong to the content. Bytes that stay in a
//!    console sold without anything in it belong to the console. A thing that
//!    fits in a pocket by itself is a unit.
//! 2. A key and a role are permanent: names of files, states and movies hold
//!    them. An index in the list is not, so nothing stores a [`SaveId`].
//! 3. [`SaveId::role`] is the only code that makes the text of a role in a movie
//!    and in a [`ClockStart`](crate::clock::ClockStart) (ADR-0070 M1, ADR-0069
//!    S10).
//! 4. No file is named here. `top-runtime` does it, from the same declaration.

use alloc::string::String;
use core::fmt::Write as _;

use crate::{DevicePath, controls::is_key};

/// One physical part that keeps its contents without power.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SaveDecl {
    /// Permanent name, unique in the list: "flash", "eeprom", "card".
    pub key: &'static str,
    /// English name. The saves page looks for a translation first.
    pub label: &'static str,
    pub owner: SaveOwner,
    pub size: SaveSize,
    pub form: SaveForm,
    pub clock: ClockPart,
    /// Extension of the memory's file: "sav", "eep", "card".
    pub extension: &'static str,
    pub first: FirstImage,
}

/// What the contents move with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaveOwner {
    Console,
    /// The medium in one place of the start: "cartridge", "cartridge.2".
    Content {
        role: &'static str,
    },
    /// A thing of its own, such as a memory card.
    Unit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaveSize {
    /// 0 only for a clock without a memory.
    Fixed(u32),
    /// The content says: its header, its board or a table. No memory there gives
    /// no medium.
    ByContent { most: u32 },
    /// A body with a length of its own, up to this many bytes.
    UpTo(u32),
}

/// What the file of the memory holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaveForm {
    /// The bytes of the part, as other programs write them.
    Raw,
    /// Writes over a supplied image, in sectors of this many bytes.
    Sectors(u32),
    /// Writes over a supplied image or a set of files, in the family's own form.
    Family,
}

/// The contents of a part that was never written.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirstImage {
    Fill(u8),
    /// The family makes it.
    Generated,
}

/// Where the data of a clock with the same battery is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockPart {
    None,
    /// In a file of its own beside the memory.
    Beside,
    /// Among the bytes of the memory. Only the family's codec finds it.
    Inside,
}

/// Extensions that files beside a memory have.
const TAKEN: [&str; 5] = ["bak", "lock", "rtc", "tmp", "topw"];

impl SaveDecl {
    /// Checks one declaration. The rules between the rows of a list are
    /// `check_saves` in `top-runtime`.
    ///
    /// # Errors
    /// Names the first rule that is broken.
    pub fn validate(&self) -> Result<(), SaveDeclError> {
        if !is_key(self.key) {
            return Err(SaveDeclError::Key);
        }
        if matches!(self.owner, SaveOwner::Content { role } if !is_role(role)) {
            return Err(SaveDeclError::Role);
        }
        let extension = self.extension;
        if extension.is_empty()
            || !extension
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
            || TAKEN.contains(&extension)
        {
            return Err(SaveDeclError::Extension);
        }
        let most = match self.size {
            SaveSize::Fixed(size) | SaveSize::ByContent { most: size } | SaveSize::UpTo(size) => {
                size
            }
        };
        let only_a_clock = self.size == SaveSize::Fixed(0) && self.clock == ClockPart::Beside;
        if most == 0 && !only_a_clock || self.form == SaveForm::Sectors(0) {
            return Err(SaveDeclError::Size);
        }
        // A console and a unit have no supplied image to keep the writes of.
        if self.form != SaveForm::Raw && !matches!(self.owner, SaveOwner::Content { .. }) {
            return Err(SaveDeclError::Form);
        }
        Ok(())
    }
}

/// The rule that a [`SaveDecl`] breaks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaveDeclError {
    /// The key breaks the rule for the keys of controls: a-z, 0-9 and '-', with
    /// a letter, and not a reserved word.
    Key,
    /// The role is not a key, or a key with '.' and a number from 2.
    Role,
    /// The extension is empty, has a character other than a-z and 0-9, or is
    /// that of a file beside the memory.
    Extension,
    /// A size of 0 without a clock beside it, or sectors of no bytes.
    Size,
    /// Writes over a supplied image, in a part that has none.
    Form,
}

/// A role is a key. A second place of the same kind adds a number:
/// "cartridge.2" (ADR-0066 I7).
fn is_role(role: &str) -> bool {
    let Some((kind, number)) = role.split_once('.') else {
        return is_key(role);
    };
    let digits = number.bytes().all(|byte| byte.is_ascii_digit());
    is_key(kind)
        && digits
        && !number.starts_with('0')
        && number.parse::<u8>().is_ok_and(|number| number >= 2)
}

/// One save medium of one start. It lives as long as the session.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SaveId {
    /// 0, or a later console of a fused link session.
    pub console: u8,
    /// Index in the family's list.
    pub decl: u8,
    /// The socket of a unit. [`DevicePath::CONSOLE`] for the others.
    pub at: DevicePath,
}

impl SaveId {
    /// Whether the family's list can have this medium.
    ///
    /// # Errors
    /// Names what does not fit.
    pub fn validate(&self, decls: &[SaveDecl]) -> Result<(), SaveIdError> {
        let decl = decls
            .get(usize::from(self.decl))
            .ok_or(SaveIdError::NoDeclaration)?;
        let place = self.at == DevicePath::CONSOLE
            || decl.owner == SaveOwner::Unit && self.at.port != DevicePath::CONSOLE.port;
        if place && self.at.is_valid() {
            Ok(())
        } else {
            Err(SaveIdError::Place)
        }
    }

    /// The role of the medium in a movie: the key of its declaration, and for a
    /// unit in a socket `@` and the socket: "flash", "card@2", "card@0.1".
    /// The console is not in it, because each has a row of its own in the
    /// movie. Two media of one console have two roles, because keys are unique
    /// and a socket holds one unit.
    ///
    /// # Panics
    /// If the list has no such declaration, which [`Self::validate`] refuses.
    #[must_use]
    pub fn role(&self, decls: &[SaveDecl]) -> String {
        let mut role = String::from(decls[usize::from(self.decl)].key);
        if self.at != DevicePath::CONSOLE {
            let _ = write!(role, "@{}", self.at.port);
            for socket in self
                .at
                .sockets
                .into_iter()
                .take_while(|&socket| socket != 0)
            {
                let _ = write!(role, ".{socket}");
            }
        }
        role
    }
}

/// Why a [`SaveId`] does not fit a list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaveIdError {
    NoDeclaration,
    /// A path with a gap, or a socket for a part that is in none.
    Place,
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLASH: SaveDecl = SaveDecl {
        key: "flash",
        label: "Console memory",
        owner: SaveOwner::Console,
        size: SaveSize::Fixed(0x2000),
        form: SaveForm::Raw,
        clock: ClockPart::None,
        extension: "bin",
        first: FirstImage::Generated,
    };
    const CARD: SaveDecl = SaveDecl {
        key: "memory-unit",
        label: "Memory unit",
        owner: SaveOwner::Unit,
        extension: "card",
        first: FirstImage::Fill(0),
        ..FLASH
    };
    const DISK: SaveDecl = SaveDecl {
        key: "floppy",
        label: "Floppy disk",
        owner: SaveOwner::Content { role: "floppy" },
        form: SaveForm::Family,
        ..FLASH
    };

    const fn with_role(role: &'static str) -> SaveDecl {
        SaveDecl {
            owner: SaveOwner::Content { role },
            ..DISK
        }
    }

    #[test]
    fn a_declaration_names_the_rule_it_breaks() {
        use SaveDeclError as E;
        let clock = SaveDecl {
            size: SaveSize::Fixed(0),
            clock: ClockPart::Beside,
            ..FLASH
        };
        for decl in [FLASH, CARD, DISK, clock, with_role("cartridge.2")] {
            assert_eq!(decl.validate(), Ok(()), "{decl:?}");
        }
        for (decl, error) in [
            (SaveDecl { key: "", ..FLASH }, E::Key),
            (
                SaveDecl {
                    key: "Card",
                    ..FLASH
                },
                E::Key,
            ),
            (
                SaveDecl {
                    key: "a.b",
                    ..FLASH
                },
                E::Key,
            ),
            (with_role(""), E::Role),
            (with_role("cartridge."), E::Role),
            (with_role("cartridge.1"), E::Role),
            (with_role("cartridge.02"), E::Role),
            (with_role("cartridge.+2"), E::Role),
            (with_role("cartridge.2.3"), E::Role),
            (
                SaveDecl {
                    extension: "",
                    ..FLASH
                },
                E::Extension,
            ),
            (
                SaveDecl {
                    extension: "SAV",
                    ..FLASH
                },
                E::Extension,
            ),
            (
                SaveDecl {
                    extension: "a.b",
                    ..FLASH
                },
                E::Extension,
            ),
            (
                SaveDecl {
                    extension: "rtc",
                    ..FLASH
                },
                E::Extension,
            ),
            (
                SaveDecl {
                    extension: "topw",
                    ..FLASH
                },
                E::Extension,
            ),
            (
                SaveDecl {
                    size: SaveSize::Fixed(0),
                    ..FLASH
                },
                E::Size,
            ),
            (
                SaveDecl {
                    size: SaveSize::UpTo(0),
                    ..clock
                },
                E::Size,
            ),
            (
                SaveDecl {
                    size: SaveSize::ByContent { most: 0 },
                    ..clock
                },
                E::Size,
            ),
            (
                SaveDecl {
                    form: SaveForm::Sectors(0),
                    ..DISK
                },
                E::Size,
            ),
            (
                SaveDecl {
                    form: SaveForm::Sectors(512),
                    ..CARD
                },
                E::Form,
            ),
            (
                SaveDecl {
                    form: SaveForm::Family,
                    ..FLASH
                },
                E::Form,
            ),
        ] {
            assert_eq!(decl.validate(), Err(error), "{decl:?}");
        }
    }

    #[test]
    fn a_role_is_the_key_and_the_socket() {
        let decls = [FLASH, CARD, DISK];
        let id = |decl, at| SaveId {
            console: 1,
            decl,
            at,
        };
        let socket = |port, sockets| DevicePath { port, sockets };
        for (id, role) in [
            (id(0, DevicePath::CONSOLE), "flash"),
            (id(1, DevicePath::port(2)), "memory-unit@2"),
            (id(1, socket(0, [1, 0, 0])), "memory-unit@0.1"),
            (id(1, socket(3, [2, 1, 12])), "memory-unit@3.2.1.12"),
            // A slot that has no number (ADR-0070 U3).
            (id(1, DevicePath::CONSOLE), "memory-unit"),
            (id(2, DevicePath::CONSOLE), "floppy"),
        ] {
            assert_eq!(id.validate(&decls), Ok(()));
            assert_eq!(id.role(&decls), role);
        }
        for (id, error) in [
            (id(3, DevicePath::CONSOLE), SaveIdError::NoDeclaration),
            (id(0, DevicePath::port(0)), SaveIdError::Place),
            (id(2, DevicePath::port(0)), SaveIdError::Place),
            (id(1, socket(0, [0, 1, 0])), SaveIdError::Place),
            (id(1, socket(u32::MAX, [1, 0, 0])), SaveIdError::Place),
        ] {
            assert_eq!(id.validate(&decls), Err(error), "{id:?}");
        }
    }
}
