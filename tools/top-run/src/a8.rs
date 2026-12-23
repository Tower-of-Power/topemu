// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS native deterministic run and state exchange.

use std::{ffi::OsString, path::Path};

use top_runtime::launch::a8::parse_cli;

pub(super) const USAGE: &str = "top-run --a8 CARTRIDGE|- FRAMES [--cart-type ID] [--bios FILE | --bios-dir DIR | --testboot FILE] [--basic FILE] [--game FILE] [--video ntsc|pal] [--port1 DEVICE] [--port2 DEVICE] [--boot normal|basic|game] [--boot-key start|select|option]... [--seed default|host|DECIMAL] [--input-script FILE] [--state-in FILE] [--state-out FILE] [--ram-cheat ADDRESS:VALUE]... [--rom-cheat OFFSET:VALUE]...";

pub(super) fn dispatch(args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let base = Path::new(".");
    let options = parse_cli(args).map_err(|error| error.to_string())?;
    let mut session = options.start(base).map_err(|error| error.to_string())?;
    let seed = session.boot_identity().seed;
    println!("a8 power-on seed={} origin={seed:?}", seed.value());
    options
        .run(&mut session, base, |digest| println!("{digest}"))
        .map_err(|error| error.to_string())
}
