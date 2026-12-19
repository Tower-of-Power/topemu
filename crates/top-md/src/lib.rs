// SPDX-License-Identifier: MPL-2.0
//! Mega Drive / Genesis family hardware modules (`ADR-0004`).
//!
//! This family crate owns reusable Mega Drive address decode ([`decode`]:
//! target mapping, lane helpers, frozen `Pod` wire tags for
//! [`decode::Target`], and Power Base Converter compatibility-mode decode) so
//! decode behaviour can be tested without building `top-core`. Scheduler
//! grants, routing effects, `MdIsland`, `BoardState`, and `System<Md>` stay in
//! `top-core::md`, which forwards the shared decode types and helpers from
//! here. This crate must not depend on `top-core`, `top-session`,
//! `top-runtime`, `top-content`, `top-time`, `alloc`, `sha1`, `sha2`, or any
//! sibling family crate.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod decode;

#[cfg(test)]
mod decode_tests;
