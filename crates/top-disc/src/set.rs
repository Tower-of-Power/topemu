// SPDX-License-Identifier: MPL-2.0
//! Ordered disc sets and the lid actions that change the disc.
//!
//! A title on several discs is one [`DiscSet`]. [`Lid`] is the part of the
//! drive the user touches: open it, put a disc in or take it out, close it.
//! A disc change is therefore three actions, and a drive sees each of them,
//! as on the console. What a drive does when the lid opens or closes is the
//! drive's.
//!
//! The set is fixed host media. [`Lid`] is guest-visible state: a machine
//! saves [`Lid::is_open`] and [`Lid::disc`] in its own layout, and restores
//! them with [`Lid::from_parts`].

use alloc::boxed::Box;

use crate::CdMedia;

/// Discs of one title, in the order the title numbers them.
/// The default set is empty: no disc present.
#[derive(Clone, Default)]
pub struct DiscSet(Box<[CdMedia]>);

impl DiscSet {
    /// Builds a set. `None` if it is empty or has more than 255 discs.
    #[must_use]
    pub fn new(discs: Box<[CdMedia]>) -> Option<Self> {
        (!discs.is_empty() && u8::try_from(discs.len()).is_ok()).then_some(Self(discs))
    }

    #[must_use]
    pub fn discs(&self) -> &[CdMedia] {
        &self.0
    }

    /// The disc at a position, counted from zero.
    #[must_use]
    pub fn disc(&self, position: u8) -> Option<&CdMedia> {
        self.0.get(usize::from(position))
    }
}

/// One thing the user does to the drive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LidAction {
    Open,
    /// Put in the disc at this position of the set, in place of any other.
    Insert(u8),
    Remove,
    Close,
}

/// Why an action was refused. The lid is unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LidError {
    /// Discs move only while the lid is open.
    Closed,
    /// The set has no disc at that position.
    NoSuchDisc,
}

/// Lid position and the disc under it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Lid {
    open: bool,
    disc: Option<u8>,
}

impl Lid {
    /// Rebuilds saved state. `None` if the set has no such disc.
    #[must_use]
    pub fn from_parts(set: &DiscSet, open: bool, disc: Option<u8>) -> Option<Self> {
        disc.is_none_or(|position| set.disc(position).is_some())
            .then_some(Self { open, disc })
    }

    #[must_use]
    pub const fn is_open(self) -> bool {
        self.open
    }

    /// Position of the disc in the drive, whether the lid is open or not.
    #[must_use]
    pub const fn disc(self) -> Option<u8> {
        self.disc
    }

    /// Carries out one action. Opening an open lid, closing a closed one and
    /// removing an absent disc change nothing.
    ///
    /// # Errors
    /// Refuses to move a disc under a closed lid and to insert a disc the
    /// set does not have.
    pub fn apply(&mut self, set: &DiscSet, action: LidAction) -> Result<(), LidError> {
        match action {
            LidAction::Open => self.open = true,
            LidAction::Close => self.open = false,
            LidAction::Insert(_) | LidAction::Remove if !self.open => {
                return Err(LidError::Closed);
            }
            LidAction::Insert(position) => {
                set.disc(position).ok_or(LidError::NoSuchDisc)?;
                self.disc = Some(position);
            }
            LidAction::Remove => self.disc = None,
        }
        Ok(())
    }
}
