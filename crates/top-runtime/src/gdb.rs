// SPDX-License-Identifier: MPL-2.0
//! Read-only GDB Remote Serial Protocol stub (M3-2).
//!
//! The stub is implemented from the public GNU GDB Remote Serial
//! Protocol specification. It serves one loopback client at a time over
//! [`std::net::TcpListener`], drives a [`top_session::DebugSession`]
//! through the probe contract, and never writes guest state: register
//! and memory writes are refused, breakpoints are non-intrusive
//! instruction rules, and every GDB-owned rule is cleared when the
//! client detaches, is killed, or goes away.

pub mod m68k;
pub mod protocol;
mod server;

pub use server::GdbServer;

#[cfg(test)]
mod tests;
