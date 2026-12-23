// SPDX-License-Identifier: MPL-2.0
//! `topemu pack check`: validate a pack without a window (ADR-0043 §8.5).

use std::{ffi::OsString, io, path::Path};

use top_content::pack::{self, Report};

/// Print every fault of the pack and, when it has one, its digest.
///
/// # Errors
/// Wrong arguments, or a pack with a fault, so that the exit code tells.
pub(crate) fn check(args: &[OsString]) -> io::Result<()> {
    let [path] = args else {
        return Err(io::Error::other(
            "Expected one folder or zip file: topemu pack check FOLDER|ZIP",
        ));
    };
    let report = pack::check(Path::new(path));
    println!("{}", text(&report));
    match report.errors.len() {
        0 => Ok(()),
        1 => Err(io::Error::other("The pack has 1 error.")),
        count => Err(io::Error::other(format!("The pack has {count} errors."))),
    }
}

/// A pack is a stranger's file: its text may not steer the terminal.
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
        .map(|line| line.replace(char::is_control, "\u{fffd}"))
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
    }
}
