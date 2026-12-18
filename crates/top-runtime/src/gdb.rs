// SPDX-License-Identifier: MPL-2.0
//! GDB Remote Serial Protocol stub for the Mega Drive and Neo Geo family 68000.
//!
//! The stub is implemented from the public GNU GDB Remote Serial
//! Protocol specification. It serves one loopback client at a time over
//! [`std::net::TcpListener`] and drives a [`GdbTarget`] session (the Mega
//! Drive's [`top_session::DebugSession`] or the Neo Geo CD's, see [`target`])
//! through the probe contract. It supports register and memory
//! inspection, instruction breakpoints, read/write/access watchpoints,
//! and admitted register and memory writes (gated by [`GdbConfig`] and
//! the session's A0-mut admission pipeline). Every GDB-owned rule is
//! cleared when the client detaches, is killed, or disconnects, while
//! session locks and mutation history persist.

pub mod live;
pub mod m68k;
pub mod protocol;
mod server;
pub mod target;

pub use live::LiveGdb;
pub use server::{DEFAULT_ADDR, GdbConfig, GdbServer};
pub use target::{GdbTarget, MemoryRegion};

#[cfg(test)]
mod tests;
