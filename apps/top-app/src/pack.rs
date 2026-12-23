// SPDX-License-Identifier: MPL-2.0
//! `topemu pack check`: validate a pack without a window (ADR-0043 §8.5).

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

use top_content::{
    ImportOptions, ResidentDisc, StreamOptions,
    pack::{self, Pack, Report},
};

/// Print every fault of the pack and, when it has one, its digest. With
/// `--base`, also lay it over that disc and print the identity of the result.
///
/// # Errors
/// Wrong arguments, or a pack with a fault, so that the exit code tells.
pub(crate) fn check(args: &[OsString]) -> io::Result<()> {
    let (path, base) = match args {
        [path] => (path, None),
        [path, option, base] if option == "--base" => (path, Some(Path::new(base))),
        _ => {
            return Err(io::Error::other(
                "Expected one folder or zip file: topemu pack check FOLDER|ZIP [--base DISC]",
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

fn result(pack: PathBuf, base: &Path) -> io::Result<()> {
    let options = ImportOptions::new();
    let streaming = StreamOptions::default();
    let disc = top_content::stream_disc(base, &options, &streaming).map_err(io::Error::other)?;
    overlay(disc, &[pack], &options, &streaming).map(drop)
}

/// Lay packs over a disc in their order and print the result's identity.
///
/// # Errors
/// A pack with a fault, or one the disc beneath it refuses.
pub(crate) fn overlay(
    disc: ResidentDisc,
    paths: &[PathBuf],
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> io::Result<ResidentDisc> {
    if paths.is_empty() {
        return Ok(disc);
    }
    let mut packs = Vec::with_capacity(paths.len());
    for path in paths {
        let pack = Pack::open(path).map_err(|errors| {
            let lines: Vec<_> = errors.iter().map(|e| printable(&e.to_string())).collect();
            io::Error::other(lines.join("\n"))
        })?;
        packs.push(pack);
    }
    let disc = top_content::overlay_disc(disc, &mut packs, options, streaming)
        .map_err(|error| io::Error::other(printable(&error.to_string())))?;
    let identity: String = disc
        .fingerprint()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    // Standard output belongs to the transcript of a headless run.
    eprintln!("result {}: {identity}", disc.manifest().provenance.schema);
    Ok(disc)
}

/// A pack is a stranger's file: its text may not steer the terminal.
fn printable(line: &str) -> String {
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
