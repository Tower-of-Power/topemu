// SPDX-License-Identifier: MPL-2.0
//! CPU start-up values and continuation digests shared by several assemblies.
//!
//! Every board that carries an MC68000 or a Z80 binds the generated entry
//! table of that chip into its [`top_state::MachineIdentity`]. The digests are
//! savestate identity: the fold, the entry order and the field order are
//! frozen. The helpers live here, next to the assemblies and below all of
//! them, because the chip crates seal their whole source tree into the CPU
//! behaviour digest, so adding a file there would change that identity.

use top_m68000::Registers;
use top_state::xxh64;

/// Digests of the MC68000 and Z80 entry tables, in that order.
#[must_use]
pub fn continuation_identity() -> [u64; 2] {
    [m68000_continuations(), z80_continuations()]
}

/// Digest of the MC68000 entry table.
#[must_use]
pub fn m68000_continuations() -> u64 {
    continuation_digest(
        top_m68000::ENTRIES
            .iter()
            .map(|entry| (entry.id, entry.continuation)),
    )
}

/// Digest of the Z80 entry table.
#[must_use]
pub fn z80_continuations() -> u64 {
    continuation_digest(
        top_z80::ENTRIES
            .iter()
            .map(|entry| (entry.id, entry.continuation)),
    )
}

fn continuation_digest(entries: impl Iterator<Item = (u16, u64)>) -> u64 {
    entries.fold(0, |seed, (id, contract)| {
        xxh64(xxh64(seed, &id.to_le_bytes()), &contract.to_le_bytes())
    })
}

/// MC68000 registers handed to a cold start, before the reset exception loads
/// the supervisor stack pointer and the program counter.
#[must_use]
pub const fn initial_main() -> Registers {
    Registers {
        d: [0; 8],
        a: [0; 7],
        usp: 0,
        ssp: 0,
        sr: 0x2700,
        au: 0,
        ird: 0,
        irc: 0,
    }
}
