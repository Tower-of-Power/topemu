// SPDX-License-Identifier: MPL-2.0
//! Neo Geo Pocket explanations for the shared guest notice and Copy prompt.

use alloc::{format, string::String};
use core::fmt::Write;

use super::{GuestDetail, GuestDiagnostic, GuestNotice, PromptContext};

/// The one rule of the family: the watchdog ran out.
pub(super) fn notice(diagnostic: &GuestDiagnostic) -> GuestNotice {
    let mut body = String::from("The program did not write $4E to $6F in time");
    if let GuestDetail::Ngp { pc: Some(pc), .. } = diagnostic.detail {
        let _ = write!(body, "; the CPU was running code at ${pc:06X}");
    }
    body.push_str(". ");
    body.push_str(
        if matches!(diagnostic.detail, GuestDetail::Ngp { reset: true, .. }) {
            "The watchdog reset the console."
        } else {
            "The watchdog interrupted the program."
        },
    );
    if let Some(cause) = diagnostic.cause {
        let _ = write!(
            body,
            " The last write to a watchdog register was ${:02X} to ${:02X}",
            cause.value, cause.address
        );
        if let Some(pc) = cause.pc {
            let _ = write!(body, " by the code at ${pc:06X}");
        }
        body.push('.');
    }
    body.push_str(
        " The exact time limit of a real console is not confirmed, so leave a margin. Fix: \
         write $4E to $6F at least once in every frame, also in long loops and while interrupts \
         are masked.",
    );
    GuestNotice {
        title: "Watchdog not restarted in time",
        body,
    }
}

pub(super) fn prompt(diagnostic: &GuestDiagnostic, context: &PromptContext<'_>) -> String {
    let notice = notice(diagnostic);
    let mut text = format!(
        "I am developing a Neo Geo Pocket game. TopEmu reported: {}.\nRule: {}\nMaster tick: {}\n",
        notice.title,
        diagnostic.kind.id(),
        diagnostic.at,
    );
    if let Some(sha1) = context.rom_sha1 {
        let _ = writeln!(text, "ROM SHA-1: {sha1}");
    }
    if let GuestDetail::Ngp { pc: Some(pc), .. } = diagnostic.detail {
        let _ = writeln!(
            text,
            "{} instruction: {}",
            diagnostic.cpu.name(),
            context.at(diagnostic.cpu, pc)
        );
    }
    let _ = write!(
        text,
        "\n{}\n\nPlease help me verify this observation and adjust the code if needed.",
        notice.body
    );
    text
}

#[cfg(test)]
mod tests {
    use super::super::{GuestAccess, GuestCause, GuestCpu, GuestDiagnosticKind};
    use super::{GuestDetail, GuestDiagnostic, PromptContext};

    #[test]
    fn the_notice_names_the_code_the_result_and_the_last_write() {
        let mut diagnostic = GuestDiagnostic {
            kind: GuestDiagnosticKind::NgpWatchdogExpired,
            cpu: GuestCpu::Tlcs900h,
            access: GuestAccess::Exception,
            address: 0x6f,
            at: 7,
            cause: Some(GuestCause {
                pc: Some(0x20_1234),
                address: 0x6e,
                value: 0x82,
                at: 3,
            }),
            detail: GuestDetail::Ngp {
                pc: Some(0x20_5678),
                reset: true,
            },
        };
        let body = super::super::notice(&diagnostic).body;
        for part in ["$205678", "reset the console", "$82 to $6E", "$201234"] {
            assert!(body.contains(part), "{part}: {body}");
        }
        let context = PromptContext {
            rom_sha1: None,
            symbol: &|_, _| None,
        };
        let prompt = super::super::prompt(&diagnostic, &context);
        assert!(prompt.contains("ngp-watchdog-expired"), "{prompt}");
        diagnostic.detail = GuestDetail::Ngp {
            pc: None,
            reset: false,
        };
        let body = super::super::notice(&diagnostic).body;
        assert!(body.contains("interrupted the program"), "{body}");
    }
}
