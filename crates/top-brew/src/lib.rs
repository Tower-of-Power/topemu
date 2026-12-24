// SPDX-License-Identifier: MPL-2.0
//! `top-brew` — structures of the BREW operating environment as a Zeebo game sees it.
//!
//! # Overview
//!
//! A Zeebo game is a BREW module: native ARM code that reaches every system service through
//! interfaces, i.e. objects whose first word points to a table of function pointers
//! (`docs/research/zeebo/README.md` §3). Plan decision D1 re-implements those interfaces
//! instead of booting the console's software; decision D6 makes every table slot a gate
//! address that leaves the interpreter. This cut holds data and structures only:
//!
//! - [`limits`]: the numbers the platform gives an application.
//! - [`module`]: the files of a title, the module image forms, the module information
//!   record.
//! - [`object`]: the object model and the interface tables whose method order is sourced.
//! - [`inventory`]: the list of interfaces the console supports.
//! - [`event`]: application events and the default gamepad-to-key mapping, by name.
//! - [`storage`]: where a title and its save data live, and the save-data rules.
//! - [`state`]: the savestate scalars of the runtime (personality version, clock, timers).
//!
//! There is no runtime behaviour here: no loader, no event loop, no interface
//! implementation (phases L, B and BI of the plan).
//!
//! # Numbered quirks
//!
//! 1. One thread of control, cooperative: an event handler runs to completion; timers,
//!    resume callbacks and cooperative threads all pass through the same event loop.
//! 2. The module binary is loaded whole into the application heap, so its size counts
//!    against the 32 MiB heap limit.
//! 3. On suspend a game must release every HID object and create them again on resume.
//! 4. The Home button, pressed briefly, reaches a game as the "clear" key; held for more
//!    than three seconds it suspends the game. The power button reaches a game as a release
//!    of the "end" key.
//! 5. The developer guide gives two mappings for a press of the right stick: the second
//!    soft key in its mapping table, and "select" in the prose after it.
//!    [`event::DEFAULT_KEY_MAP`] follows the table; U-5420 covers the conflict.
//! 6. Reading the time-of-day clock costs "a few milliseconds" more than reading the uptime
//!    clock (U-5460).
//!
//! # Known unknowns
//!
//! - U-5400: processor mode, load address policy, ARM or Thumb, float ABI of an applet.
//! - U-5410: byte layout of the module image ([`module::ModuleForm`]).
//! - U-5411: byte layout of the module information file ([`module::parse_info`] returns
//!   [`module::InfoError::LayoutNotSourced`]).
//! - U-5412: what the signature file and the licence interface cover.
//! - U-5420: method order and class identifiers of every interface beyond the four base
//!   tables in [`object`]; numeric values of event and key codes. None is written here.
//! - U-5461: the watchdog limit of quirk 1.
//!
//! # References
//!
//! - Zeebo Inc., *Zeebo Developer Guide* 0.97: §2.3 (file sizes), §4 (events, timers,
//!   multitasking), §5.1 (heap, stack, file system), §6 (HID and the key mapping), §9.4
//!   (audio concurrency), §11.3 (save data), §11.8 (power button), §11.9 (known issues),
//!   appendix A (supported interfaces).
//! - Qualcomm, *BREW SDK API Reference* and *BREW Programming Concepts*: module entry,
//!   `IBase`, `IModule`, `IApplet` (recalled, not re-read in the session that wrote this).
//! - `docs/research/zeebo/README.md` §3, §4; `docs/research/zeebo/plan.md` D1, D6, D14.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod event;
pub mod inventory;
pub mod limits;
pub mod module;
pub mod object;
pub mod state;
pub mod storage;

#[cfg(test)]
mod tests;
