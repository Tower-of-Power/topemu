// SPDX-License-Identifier: MPL-2.0
//! `top-run --gdb ADDR IMAGE ...`: serve one read-only GDB client
//! session over a loopback listener and exit on detach or kill.

use std::{ffi::OsString, net::SocketAddr, path::PathBuf};

use top_core::{Md, System};
use top_session::DebugSession;

/// The default GDB stub address when only an image is given.
pub const DEFAULT_ADDR: &str = "127.0.0.1:2345";

/// Parsed `--gdb` arguments.
#[derive(Debug, Eq, PartialEq)]
pub struct GdbOptions {
    pub addr: SocketAddr,
    pub image: PathBuf,
    pub pal: bool,
    pub strict: bool,
    pub tmss: bool,
    pub bios_dir: Option<PathBuf>,
}

impl GdbOptions {
    /// Parse `ADDR IMAGE [--pal] [--strict] [--tmss] [--bios-dir DIR]`.
    /// When the first positional does not parse as a socket address it is
    /// taken as the image and the address defaults to
    /// [`DEFAULT_ADDR`].
    ///
    /// # Errors
    /// Returns the usage text on any malformed argument.
    pub fn parse(args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let mut positionals: Vec<OsString> = Vec::new();
        let mut out = Self {
            addr: DEFAULT_ADDR.parse().unwrap(),
            image: PathBuf::new(),
            pal: false,
            strict: false,
            tmss: false,
            bios_dir: None,
        };
        let mut args = args.peekable();
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--pal") => out.pal = true,
                Some("--strict") => out.strict = true,
                Some("--tmss") => out.tmss = true,
                Some("--bios-dir") => {
                    out.bios_dir = Some(args.next().ok_or(crate::USAGE)?.into());
                }
                Some(_) if arg.to_str().is_some_and(|text| !text.starts_with('-')) => {
                    positionals.push(arg);
                }
                _ => return Err(crate::USAGE.to_owned()),
            }
        }
        match positionals.len() {
            1 => {
                out.image = positionals.pop().unwrap().into();
            }
            2 => {
                let addr_text = positionals[0].to_str().ok_or(crate::USAGE)?;
                out.addr = addr_text
                    .parse()
                    .map_err(|_| format!("gdb: invalid address {addr_text:?}"))?;
                out.image = positionals[1].clone().into();
            }
            _ => return Err(crate::USAGE.to_owned()),
        }
        Ok(out)
    }
}

/// Parse the arguments after `--gdb` and serve one client session.
///
/// # Errors
/// Returns an error for malformed arguments, a refused non-loopback
/// bind, an unloadable image, or a failed stub session.
pub fn dispatch(args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let opts = GdbOptions::parse(args)?;
    let machine_opts = top_core::MdOptions {
        strict_video: opts.strict,
        ..top_core::MdOptions::default()
    };
    let run_opts = crate::Options {
        image: opts.image.clone(),
        fields: 0,
        pal: opts.pal,
        machine: machine_opts,
        irom: None,
        xband_game: None,
        bios_dir: opts.bios_dir.clone(),
        tmss: opts.tmss,
        audio: top_session::MdSettings::portable(),
        sram_in: None,
        sram_out: None,
        game_sram_in: None,
        game_sram_out: None,
    };
    let system: System<Md> = crate::load_cartridge(&run_opts)?;
    let server =
        top_runtime::gdb::GdbServer::bind(opts.addr).map_err(|error| format!("gdb: {error}"))?;
    let bound = server
        .local_addr()
        .map_err(|error| format!("gdb: {error}"))?;
    println!("gdb: listening on {bound}");
    let mut session = DebugSession::new(system);
    server
        .serve(&mut session)
        .map_err(|error| format!("gdb: {error}"))
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_ADDR, GdbOptions};
    use std::{ffi::OsString, net::SocketAddr, path::PathBuf};

    fn parse(items: &[&str]) -> Result<GdbOptions, String> {
        GdbOptions::parse(
            items
                .iter()
                .map(OsString::from)
                .collect::<Vec<_>>()
                .into_iter(),
        )
    }

    #[test]
    fn explicit_address_and_flags() {
        let opts = parse(&[
            "127.0.0.1:0",
            "game.md",
            "--pal",
            "--strict",
            "--tmss",
            "--bios-dir",
            "bios",
        ])
        .unwrap();
        assert_eq!(opts.addr, "127.0.0.1:0".parse::<SocketAddr>().unwrap());
        assert_eq!(opts.image, PathBuf::from("game.md"));
        assert!(opts.pal && opts.strict && opts.tmss);
        assert_eq!(opts.bios_dir, Some(PathBuf::from("bios")));
    }

    #[test]
    fn image_only_uses_the_default_address() {
        let opts = parse(&["game.md"]).unwrap();
        assert_eq!(opts.addr, DEFAULT_ADDR.parse().unwrap());
        assert_eq!(opts.image, PathBuf::from("game.md"));
    }

    #[test]
    fn malformed_arguments_are_refused() {
        assert!(parse(&[]).is_err());
        assert!(parse(&["a", "b", "c"]).is_err());
        assert!(parse(&["not-an-address:xyz", "game.md"]).is_err());
        assert!(parse(&["game.md", "--nope"]).is_err());
        assert!(parse(&["game.md", "--bios-dir"]).is_err());
    }

    #[test]
    fn non_loopback_bind_is_refused() {
        let addr: SocketAddr = "0.0.0.0:0".parse().unwrap();
        let error = top_runtime::gdb::GdbServer::bind(addr).err().unwrap();
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn usage_documents_the_gdb_form() {
        assert!(crate::USAGE.contains("top-run --gdb ADDR IMAGE"));
    }
}
