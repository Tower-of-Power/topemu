// SPDX-License-Identifier: MPL-2.0
//! What a person does at a Neo Geo besides its controllers (ADR-0042 L7).
//!
//! The hardware behind each act is specified in `top-neogeo` (`mvs.rs` for the
//! cabinet, `regs.rs` for the memory card lines).

use alloc::boxed::Box;

/// Bytes of a memory card, in the order the guest reads them.
pub const CARD_BYTES: usize = 2048;

/// One act at the cabinet or at the card slot.
///
/// Each act happens at the instant its event is admitted. An event with a later
/// time is refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CabinetAct {
    /// Close a switch and let go of it two fields later.
    Press(CabinetSwitch),
    /// Put in a card that holds `image`, in place of any other card. Refused
    /// without a card slot.
    CardIn {
        image: Box<[u8; CARD_BYTES]>,
        write_protected: bool,
    },
    /// Take the card out.
    CardOut,
    /// Move the write-protect tab of the card.
    CardProtect(bool),
}

/// A switch that somebody presses for a moment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CabinetSwitch {
    Coin1,
    Coin2,
    Coin3,
    Coin4,
    Service,
    Test,
    /// The select button of player 1, which moves an MVS to its next slot.
    NextGame,
    /// The select button of player 2, which moves an MVS to its previous slot.
    PreviousGame,
}
