// SPDX-License-Identifier: MPL-2.0
//! Headless CLI driver for Neo Geo AES/MVS stock firmware qualification
//! (I-NG-BOOT1, #886).
//!
//! Uses the shared evaluators in `top_content::neogeo::qualify`. Reads private
//! media only from paths supplied on the command line or through
//! `TOP_CORPUS_DIR` / `TOP_NEOGEO_BIOS_DIR` / `TOP_NEOGEO_CART_DIR`. Never
//! prints ROM or BIOS bytes.

use std::ffi::OsString;
use std::path::PathBuf;
use top_content::firmware::neogeo::{CATALOG, Role, Row};
use top_content::neogeo::qualify::{
    DEFAULT_MAX_FIELDS, FirmwarePool, Gate, board_of, load_cartridge, parse_row, run_gate_variant,
};
use top_content::neogeo::{inventory, recipe};
use top_core::neogeo::BoardVariant;

pub(super) const USAGE: &str = "top-run --neogeo-qualify --gate all|aes-empty|aes-cart-title|mvs-empty-crosshatch|mvs-service-menu|mvs-game-boot --bios-dir DIR [--bios-sha1 SHA1] [--row mvs|mvs-game|aes|aes-dev] [--variant KEY] [--cart PATH] [--bios-zip PATH] [--fields N] [--print]";

struct Options {
    gate: Option<Gate>,
    bios_dir: PathBuf,
    bios_sha1: Option<String>,
    row: Option<Row>,
    variant: Option<BoardVariant>,
    cart: Option<PathBuf>,
    bios_zip: Option<PathBuf>,
    fields: u64,
    print: bool,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let mut gate = None;
        let mut all_gates = false;
        let mut bios_dir = None;
        let mut bios_sha1 = None;
        let mut row = None;
        let mut variant = None;
        let mut cart = None;
        let mut bios_zip = None;
        let mut fields = DEFAULT_MAX_FIELDS;
        let mut print = false;

        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--gate") => {
                    let value = args.next().ok_or(USAGE)?;
                    let value = value.to_str().ok_or(USAGE)?;
                    if value == "all" {
                        all_gates = true;
                        gate = None;
                    } else {
                        all_gates = false;
                        gate = Some(
                            Gate::from_key(value)
                                .ok_or_else(|| format!("unknown --gate {value:?}\n{USAGE}"))?,
                        );
                    }
                }
                Some("--bios-dir") => {
                    bios_dir = Some(PathBuf::from(args.next().ok_or(USAGE)?));
                }
                Some("--bios-sha1") => {
                    let value = args.next().ok_or(USAGE)?;
                    bios_sha1 = Some(value.to_str().ok_or(USAGE)?.to_ascii_lowercase());
                }
                Some("--row") => {
                    let value = args.next().ok_or(USAGE)?;
                    let value = value.to_str().ok_or(USAGE)?;
                    row = Some(
                        parse_row(value)
                            .ok_or_else(|| format!("unknown --row {value:?}\n{USAGE}"))?,
                    );
                }
                Some("--variant") => {
                    let value = args.next().ok_or(USAGE)?;
                    let value = value.to_str().ok_or(USAGE)?;
                    variant = Some(
                        BoardVariant::from_key(value)
                            .ok_or_else(|| format!("unknown --variant {value:?}\n{USAGE}"))?,
                    );
                }
                Some("--cart") => {
                    cart = Some(PathBuf::from(args.next().ok_or(USAGE)?));
                }
                Some("--bios-zip") => {
                    bios_zip = Some(PathBuf::from(args.next().ok_or(USAGE)?));
                }
                Some("--fields") => {
                    let value = args.next().ok_or(USAGE)?;
                    fields = value
                        .to_str()
                        .and_then(|s| s.parse::<u64>().ok())
                        .filter(|&n| n > 0)
                        .ok_or(USAGE)?;
                }
                Some("--print") => print = true,
                _ => {
                    return Err(format!(
                        "unknown argument: {}\n{USAGE}",
                        arg.to_string_lossy()
                    ));
                }
            }
        }

        if !all_gates && gate.is_none() {
            return Err(format!("missing --gate\n{USAGE}"));
        }
        let bios_dir = bios_dir.ok_or_else(|| format!("missing --bios-dir\n{USAGE}"))?;
        Ok(Self {
            gate,
            bios_dir,
            bios_sha1,
            row,
            variant,
            cart,
            bios_zip,
            fields,
            print,
        })
    }
}

pub(super) fn run_qualify(args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let opts = Options::parse(args)?;
    let pool = FirmwarePool::scan(&opts.bios_dir)
        .map_err(|e| format!("firmware scan {}: {e}", opts.bios_dir.display()))?;
    if pool.is_empty() {
        return Err(format!(
            "no catalogued Neo Geo firmware found under {}",
            opts.bios_dir.display()
        ));
    }

    let catalogue = recipe::builtin().map_err(|e| e.to_string())?;
    let inv = inventory::builtin().ok();
    let loaded_cart = opts
        .cart
        .as_deref()
        .map(|path| load_cartridge(path, catalogue, inv, opts.bios_zip.as_deref()))
        .transpose()?;

    let gates: Vec<Gate> = match opts.gate {
        Some(gate) => vec![gate],
        None => Gate::ALL.to_vec(),
    };

    let mut any_failed = false;
    for gate in gates {
        if gate.needs_cartridge() && loaded_cart.is_none() {
            eprintln!("SKIP  {} (no --cart supplied)", gate.key());
            continue;
        }
        let row = opts.row.unwrap_or_else(|| gate.default_row());
        if opts.gate.is_none() && board_of(row) != board_of(gate.default_row()) {
            continue;
        }
        let targets: Vec<&'static str> = if let Some(sha1) = &opts.bios_sha1 {
            CATALOG
                .iter()
                .find(|entry| entry.role == Role::Bios && entry.sha1 == sha1)
                .map(|entry| entry.sha1)
                .into_iter()
                .collect()
        } else {
            match pool.resolve_default(row) {
                Ok(resolved) => vec![resolved.bios.sha1],
                Err(err) => {
                    eprintln!("SKIP  {} {} ({err})", gate.key(), row.name());
                    continue;
                }
            }
        };

        if targets.is_empty() {
            return Err(format!(
                "BIOS SHA-1 {:?} is not in CORPUS0 CATALOG",
                opts.bios_sha1
            ));
        }

        for bios_sha1 in targets {
            if opts.gate.is_none()
                && CATALOG
                    .iter()
                    .find(|entry| entry.role == Role::Bios && entry.sha1 == bios_sha1)
                    .is_some_and(|entry| !entry.accepted_by(row))
            {
                eprintln!(
                    "SKIP  {} {} {bios_sha1} (not accepted by row)",
                    gate.key(),
                    row.name()
                );
                continue;
            }
            let resolved = pool.resolve_by_bios_sha1(row, bios_sha1)?;
            let cart = if gate.needs_cartridge() {
                loaded_cart.clone()
            } else {
                None
            };
            let report = run_gate_variant(gate, row, opts.variant, &resolved, cart, opts.fields)?;
            if opts.print {
                println!("{}", report.to_tsv_line());
            } else {
                let status = if report.qualified {
                    "QUALIFIED"
                } else {
                    "UNQUALIFIED"
                };
                println!(
                    "{status:11} {} {} {} fields={} video={:016x} audio={:016x} {}",
                    report.gate.key(),
                    row.name(),
                    report.bios_sha1,
                    report.fields_run,
                    report.video_digest,
                    report.audio_digest,
                    report.detail,
                );
            }
            if !report.qualified {
                any_failed = true;
            }
        }
    }

    if any_failed {
        Err("one or more qualification gates reported unqualified".into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Options;
    use std::ffi::OsString;
    use std::path::Path;
    use top_content::firmware::neogeo::Row;
    use top_content::neogeo::qualify::{DEFAULT_MAX_FIELDS, Gate};

    #[test]
    fn parses_neogeo_qualify_flags() {
        let opts = Options::parse(
            [
                "--gate",
                "mvs-empty-crosshatch",
                "--bios-dir",
                "corpus/bios",
                "--bios-sha1",
                "4F5ED7105B7128794654CE82B51723E16E389543",
                "--row",
                "mvs",
                "--variant",
                "mv-1fz",
                "--fields",
                "1200",
                "--print",
            ]
            .map(OsString::from)
            .into_iter(),
        )
        .unwrap();
        assert_eq!(opts.gate, Some(Gate::MvsEmptyCrosshatch));
        assert_eq!(opts.bios_dir, Path::new("corpus/bios"));
        assert_eq!(
            opts.bios_sha1.as_deref(),
            Some("4f5ed7105b7128794654ce82b51723e16e389543")
        );
        assert_eq!(opts.row, Some(Row::Mvs));
        assert_eq!(opts.variant, Some(top_core::neogeo::BoardVariant::Mv1Fz));
        assert_eq!(opts.fields, 1200);
        assert!(opts.print);

        let all = Options::parse(
            ["--gate", "all", "--bios-dir", "corpus/bios"]
                .map(OsString::from)
                .into_iter(),
        )
        .unwrap();
        assert_eq!(all.gate, None);
        assert_eq!(all.fields, DEFAULT_MAX_FIELDS);
    }

    #[test]
    fn rejects_missing_gate_or_bios_dir() {
        assert!(Options::parse(["--bios-dir", "corpus"].map(OsString::from).into_iter()).is_err());
        assert!(Options::parse(["--gate", "aes-empty"].map(OsString::from).into_iter()).is_err());
        assert!(
            Options::parse(
                ["--gate", "bogus", "--bios-dir", "corpus"]
                    .map(OsString::from)
                    .into_iter()
            )
            .is_err()
        );
    }
}
