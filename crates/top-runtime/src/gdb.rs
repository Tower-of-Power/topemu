// SPDX-License-Identifier: MPL-2.0
//! GDB Remote Serial Protocol stub for per-architecture [`GdbTarget`] sessions.
//!
//! The stub is implemented from the public GNU GDB Remote Serial
//! Protocol specification. It serves one loopback client at a time over
//! [`std::net::TcpListener`] and drives any [`GdbTarget`] session (such as
//! [`top_session::DebugSession`], [`top_session::NgcdSession`],
//! [`top_session::NeoGeoSession`], [`top_session::PcfxSession`] or
//! [`arm::ArmSession`])
//! through the probe contract. It supports register and memory
//! inspection, instruction breakpoints, read/write/access watchpoints,
//! and admitted register and memory writes (gated by [`GdbConfig`] and
//! the session's A0-mut admission pipeline). Every GDB-owned rule is
//! cleared when the client detaches, is killed, or disconnects, while
//! session locks and mutation history persist.

pub mod arm;
pub mod gba;
mod huc6280;
pub mod live;
pub mod m68k;
pub mod protocol;
mod sally;
mod server;
pub mod sh2;
pub mod target;
pub mod v810;

pub use live::LiveGdb;
pub use server::{DEFAULT_ADDR, GdbConfig, GdbServer};
pub use target::{ByteOrder, GdbArch, GdbRegister, GdbTarget, MemoryRegion};

#[cfg(test)]
mod tests;
