// SPDX-License-Identifier: MPL-2.0
//! `topemu pack check`: validate a pack without a window (ADR-0043 §8.5).

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

use top_content::{
    ImportOptions, ResidentDisc, Source, StreamOptions,
    pack::{self, Body, Overlay, Pack, Report},
};
use top_runtime::config::Config;

use crate::{games_index::rom_sha1, launch::overlay};

/// Print every fault of the pack and, when it has one, its digest. With a base
/// game, also apply the overlay and print the identity of the result.
///
/// # Errors
/// Wrong arguments, a pack with a fault or an overlay that does not apply, so
/// that the exit code tells.
pub(crate) fn check(args: &[OsString]) -> io::Result<()> {
    let (path, base) = match args {
        [path] => (path, None),
        [path, flag, base] if flag == "--base" => (path, Some(Path::new(base))),
        _ => {
            return Err(io::Error::other(
                "Expected one folder or zip file: topemu pack check FOLDER|ZIP [--base ROM|DISC]",
            ));
        }
    };
    let report = pack::check(Path::new(path));
    println!("{}", text(&report));
    match report.errors.len() {
        0 => base.map_or(Ok(()), |base| result(path.into(), base)),
        1 => Err(io::Error::other("The pack has 1 error.")),
        count => Err(io::Error::other(format!("The pack has {count} errors."))),
    }
}

/// The overlay's form tells whether the base is a disc or a ROM.
fn result(path: PathBuf, base: &Path) -> io::Result<()> {
    let pack = open(&path)?;
    if !matches!(
        pack.manifest().body,
        Body::Overlay(Overlay::Sectors { .. } | Overlay::Files { .. })
    ) {
        let result = overlay::apply(&Config::default(), &Source::file(base), &[path])?;
        println!("rom-sha1 of the result: {}", rom_sha1(&result.image));
        return Ok(());
    }
    let options = ImportOptions::new();
    let streaming = StreamOptions::default();
    let disc = top_content::stream_disc(base, &options, &streaming).map_err(io::Error::other)?;
    let (disc, reports) =
        top_content::overlay_disc_with_report(disc, &mut [pack], &options, &streaming)
            .map_err(|error| io::Error::other(printable(&error.to_string())))?;
    for report in reports {
        for line in report.to_string().lines() {
            println!("{}", printable(line));
        }
    }
    println!("disc identity of the result: {}", identity(&disc));
    Ok(())
}

/// # Errors
/// Every fault of the pack, a line each.
pub(crate) fn open(path: &Path) -> io::Result<Pack> {
    Pack::open(path).map_err(|errors| {
        let lines: Vec<_> = errors.iter().map(|e| printable(&e.to_string())).collect();
        io::Error::other(lines.join("\n"))
    })
}

/// The value of `disc` in a `[[game]]` table.
pub(crate) fn identity(disc: &ResidentDisc) -> String {
    let hash = sha2::digest::Output::<sha2::Sha256>::from(disc.fingerprint());
    format!("{hash:x}")
}

/// Lay packs over a disc in their order.
///
/// # Errors
/// A pack with a fault, or one the disc beneath it refuses.
pub(crate) fn overlay_disc(
    disc: ResidentDisc,
    paths: &[PathBuf],
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> io::Result<ResidentDisc> {
    let mut packs = paths
        .iter()
        .map(|path| open(path))
        .collect::<io::Result<Vec<_>>>()?;
    top_content::overlay_disc(disc, &mut packs, options, streaming)
        .map_err(|error| io::Error::other(printable(&error.to_string())))
}

/// A pack is a stranger's file: its text may not steer the terminal.
pub(crate) fn printable(line: &str) -> String {
    line.replace(char::is_control, "\u{fffd}")
}

fn text(report: &Report) -> String {
    let mut lines: Vec<String> = report.errors.iter().map(ToString::to_string).collect();
    if let Some(digest) = report.digest {
        lines.push(format!("pack-digest-v1: {digest}"));
    }
    if report.errors.is_empty() {
        lines.push(format!("{}: no errors.", report.pack));
    }
    lines
        .iter()
        .map(|line| printable(line))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_content::pack::{PackError, Problem};

    #[test]
    fn pack_text_keeps_control_characters_out_of_the_terminal() {
        let report = Report {
            pack: "a\u{1b}[2Jb".into(),
            digest: None,
            errors: vec![PackError {
                pack: "a\u{1b}[2Jb".into(),
                line: None,
                problem: Problem::NotAPack,
            }],
        };
        assert_eq!(
            text(&report),
            "a\u{fffd}[2Jb: a pack is a folder or a zip file."
        );
    }

    #[test]
    fn pack_check_takes_exactly_one_path() {
        assert!(check(&[]).is_err());
        assert!(check(&["a".into(), "b".into()]).is_err());
        assert!(check(&["a".into(), "--base".into()]).is_err());
    }
}
