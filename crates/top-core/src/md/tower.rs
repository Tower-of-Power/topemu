//! One Mega Drive with a unit on each of its two edges (ADR-0041 §2.2).
//!
//! A [`Tower`] owns the console and what is plugged into it. Each unit owns its
//! devices and its side of the connector. Neither unit names the other: what
//! crosses between them is listed in the header of `attached`.
//!
//! | Machine | Cartridge edge | Expansion edge |
//! |---|---|---|
//! | `S32xMachine` | `x32::S32xUnit` | `NoExpansion` |
//! | `CdMachine` | `ConsoleSlot` | `mcd::MegaCdUnit` |
//! | `S32xCdMachine` | `x32::S32xUnit` | `mcd::MegaCdUnit` |
//!
//! The plain console is [`MdMachine`] itself, without a tower around it. The
//! cartridge of every machine is still in the chip block of the console.

use super::MdMachine;

/// A console, the unit on its cartridge edge and the unit on its expansion
/// edge. `C` is the power-on configuration of the whole assembly.
pub struct Tower<S, E, C> {
    pub(crate) md: MdMachine,
    pub(crate) slot: S,
    pub(crate) expansion: E,
    pub(crate) config: C,
}
