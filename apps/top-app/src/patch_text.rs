// SPDX-License-Identifier: MPL-2.0
//! Why a patch or a ROM overlay did not apply, in the interface's language.
//! The command line sets no language, so it gets the English text.

use sha1::{Sha1, digest::Output};
use top_content::{
    patch::{HashSubject, PatchError},
    rom_overlay::{ListedRom, OverlayError, OverlayProblem},
};
use top_i18n::t;

pub(crate) fn patch(error: &PatchError) -> String {
    match error {
        PatchError::UnknownFormat => t!("error-patch-format"),
        PatchError::WrongMagic => t!("error-patch-other-format"),
        PatchError::Truncated => t!("error-patch-incomplete"),
        PatchError::InvalidData(reason) => t!("error-patch-invalid", reason = *reason),
        PatchError::Unsupported(what) => t!("error-patch-unsupported", feature = *what),
        PatchError::OffsetOverflow => t!("error-patch-offset"),
        PatchError::OutputTooLarge => t!("error-patch-too-large"),
        PatchError::AllocationFailed => t!("error-patch-memory"),
        PatchError::SizeMismatch => t!("error-patch-size"),
        PatchError::CrcMismatch(subject) => check(*subject, "CRC32"),
        PatchError::Adler32Mismatch(subject) => check(*subject, "Adler-32"),
        PatchError::Sha1Mismatch(subject) => check(*subject, "SHA-1"),
        PatchError::Sha256Mismatch(subject) => check(*subject, "SHA-256"),
    }
}

fn check(subject: HashSubject, algorithm: &str) -> String {
    let id = match subject {
        HashSubject::Patch => "error-patch-check-patch",
        HashSubject::Base => "error-patch-check-base",
        HashSubject::Result => "error-patch-check-result",
    };
    t!(id, algorithm = algorithm)
}

/// One line that begins with the pack's name. A pack is a stranger's file, so
/// the caller still makes the line printable.
pub(crate) fn overlay(error: &OverlayError) -> String {
    let reason = match &error.problem {
        // This one names its pack itself.
        OverlayProblem::Pack(error) => return error.to_string(),
        OverlayProblem::NotAnOverlay => t!("error-overlay-graphics"),
        OverlayProblem::NeedsDisc => t!("error-overlay-needs-disc"),
        OverlayProblem::OtherRom { found, listed } => {
            let listed: Vec<_> = listed.iter().map(listed_rom).collect();
            t!(
                "error-overlay-other-rom",
                found = hex(found),
                listed = listed.join(", ")
            )
        }
        OverlayProblem::PastEnd {
            path,
            line,
            end,
            length,
        } => t!(
            "error-overlay-past-end",
            path = path.as_str(),
            line = line.to_string(),
            end = format!("{end:#x}"),
            length = format!("{length:#x}")
        ),
        OverlayProblem::Size(error) => patch(error),
        OverlayProblem::Patch { path, error } => t!(
            "error-overlay-patch",
            path = path.as_str(),
            reason = patch(error)
        ),
        OverlayProblem::NotMegaDrive(family) => {
            t!("error-overlay-not-mega-drive", system = family.label())
        }
        OverlayProblem::NotBusOrder => t!("error-overlay-not-plain"),
        OverlayProblem::NoChecksum { length } => {
            t!("error-overlay-no-checksum", length = length.to_string())
        }
        OverlayProblem::OtherResult { found, expected } => t!(
            "error-overlay-other-result",
            expected = hex(expected),
            found = hex(found)
        ),
    };
    format!("{}: {reason}", error.pack)
}

fn listed_rom(rom: &ListedRom) -> String {
    let sha1 = hex(&rom.sha1);
    match &rom.title {
        Some(title) => format!("{sha1} ({title})"),
        None => sha1,
    }
}

fn hex(sha1: &[u8; 20]) -> String {
    format!("{:x}", Output::<Sha1>::from(*sha1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_names_what_it_was_given() {
        let error = |problem| OverlayError {
            pack: "Blue".into(),
            problem,
        };
        let other = overlay(&error(OverlayProblem::OtherRom {
            found: [0xab; 20],
            listed: vec![ListedRom {
                title: Some("Quest".into()),
                sha1: [0xcd; 20],
            }],
        }));
        assert!(other.starts_with("Blue: "), "{other}");
        assert!(other.contains(&"ab".repeat(20)), "{other}");
        assert!(
            other.contains(&format!("{} (Quest)", "cd".repeat(20))),
            "{other}"
        );
        let past = overlay(&error(OverlayProblem::PastEnd {
            path: "a.bin".into(),
            line: 1240,
            end: 0x201,
            length: 0x200,
        }));
        for text in ["a.bin", "1240", "0x201", "0x200"] {
            assert!(past.contains(text), "{past}");
        }
        let nested = overlay(&error(OverlayProblem::Patch {
            path: "b.ips".into(),
            error: PatchError::Sha1Mismatch(HashSubject::Result),
        }));
        assert!(nested.contains("b.ips") && nested.contains("SHA-1"));
    }
}
