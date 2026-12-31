// SPDX-License-Identifier: MPL-2.0
//! The list of cheats a session runs, as the host sends it and as a movie
//! holds it.
//!
//! An event of a movie holds the whole list, one text for each entry. The Game
//! Boy Advance runs a list of instructions, whose texts start with `gba:`.
//! Every other session runs a set of patches.
use top_cheats::{
    Patch, Patches,
    gba::{Operation, Program},
};

#[derive(Clone, Debug)]
pub(crate) enum Cheats {
    Patches(Patches),
    Gba(Box<Program>),
}

impl Default for Cheats {
    fn default() -> Self {
        Self::Patches(Patches::default())
    }
}

/// Two lists are equal if the machine runs the same with them. No cheat is on
/// with an empty list of either kind.
impl PartialEq for Cheats {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Patches(a), Self::Patches(b)) => a == b,
            (Self::Gba(a), Self::Gba(b)) => a.operations().eq(b.operations()),
            _ => self.is_empty() && other.is_empty(),
        }
    }
}

impl Cheats {
    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Self::Patches(patches) => patches.is_empty(),
            Self::Gba(program) => program.operations().len() == 0,
        }
    }

    /// The entries as an event holds them.
    pub(crate) fn codes(&self) -> Vec<String> {
        match self {
            Self::Patches(patches) => patches.patches().map(|patch| patch.to_string()).collect(),
            Self::Gba(program) => program.operations().map(|op| op.to_string()).collect(),
        }
    }

    /// The list that an event holds. `None` for a code this build cannot read,
    /// and for entries of both kinds in one list.
    pub(crate) fn parse(codes: &[String]) -> Option<Self> {
        let patches: Result<Vec<Patch>, _> = codes.iter().map(|code| code.parse()).collect();
        if let Ok(patches) = patches {
            return Some(Self::Patches(Patches::from_patches(patches)));
        }
        let ops: Result<Vec<Operation>, _> = codes.iter().map(|code| code.parse()).collect();
        let program = Program::from_operations(ops.ok()?).ok()?;
        Some(Self::Gba(Box::new(program)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_cheats::{Kind, gba::decode_list};

    #[test]
    fn a_list_comes_back_from_the_texts_of_its_event() {
        let program = decode_list(Kind::Ram, "02000000:01\n02000002:02").unwrap();
        let gba = Cheats::Gba(Box::new(program));
        let patches = Cheats::Patches(Patches::from_patches([Patch::RamByte {
            address: 0xc000,
            value: 5,
        }]));
        for list in [&gba, &patches] {
            assert!(!list.is_empty());
            assert_eq!(Cheats::parse(&list.codes()).as_ref(), Some(list));
        }
        assert_ne!(gba, patches);
        assert_ne!(gba, Cheats::default());
        assert_eq!(Cheats::Gba(Box::default()), Cheats::default());
        assert_eq!(Cheats::parse(&[]), Some(Cheats::default()));

        let mixed = [gba.codes(), patches.codes()].concat();
        assert_eq!(Cheats::parse(&mixed), None);
        assert_eq!(Cheats::parse(&["gba:".into()]), None);
    }
}
