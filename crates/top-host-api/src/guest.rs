// SPDX-License-Identifier: MPL-2.0
//! Guest diagnostics for frontends: a short notice and a self-contained
//! prompt a developer can paste into an AI assistant (frontend.md,
//! "Guest diagnostics"). The wording is shared by every frontend.
//!
//! Hardware references are listed with each diagnostic kind.
use alloc::{format, string::String};
use core::fmt::Write;

pub use top_bus::guest::{
    GuestAccess, GuestCause, GuestCpu, GuestDetail, GuestDiagnostic, GuestDiagnosticKind,
};

/// The first message, for every player: no jargon.
pub const PLAYER_TITLE: &str = "Possible game compatibility issue";
pub const PLAYER_BODY: &str =
    "TopEmu spotted something in this game that may cause problems on a real console.";
/// The developer view's offer, below the explanation.
pub const PROMPT_OFFER: &str = "TopEmu can write a prompt that asks your AI assistant to fix it.";

/// The developer view: a short title and 2–4 sentences ending in the fix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestNotice {
    pub title: &'static str,
    pub body: String,
}

/// Facts the core does not know about the running content.
pub struct PromptContext<'a> {
    /// The ROM file's SHA-1 in lowercase hex, when the frontend has it.
    pub rom_sha1: Option<&'a str>,
    /// A label for a CPU address, such as `main_loop+0x10` from a loaded
    /// `.sym`, `.map` or `.elf` sidecar.
    pub symbol: &'a dyn Fn(GuestCpu, u32) -> Option<String>,
}

impl PromptContext<'_> {
    fn at(&self, cpu: GuestCpu, address: u32) -> String {
        let cpu = match cpu {
            GuestCpu::VdpDma => GuestCpu::M68000,
            _ => cpu,
        };
        (self.symbol)(cpu, address).map_or_else(
            || format!("${address:06X}"),
            |label| format!("${address:06X} ({label})"),
        )
    }
}

/// The work-RAM helper pattern shared by the RV rules.
const RV_HELPER: &str = "copy a small position-independent helper into 68000 work RAM \
     ($FF0000+) that saves SR, masks interrupts (`move #0x2700,sr`), sets RV=1 \
     (`move.b #1,0xA15107`), does the work that needs RV, clears RV \
     (`move.b #0,0xA15107`) and restores SR; call it from your ROM code instead of \
     toggling RV there";

/// The fixed and banked high cartridge windows that RV=1 removes.
const fn in_high_window(address: u32) -> bool {
    matches!(address & 0xff_ffff, 0x88_0000..=0x9f_ffff)
}

/// The level an interrupt acknowledge cycle presents on A3-A1.
const fn interrupt_level(acknowledge: u32) -> u32 {
    (acknowledge >> 1) & 7
}

fn writer_pc(d: &GuestDiagnostic) -> Option<u32> {
    d.cause.and_then(|cause| cause.pc)
}

/// The developer-facing explanation: what the game did, why real hardware
/// rejects it, and the fix in one sentence. Frontends add their own line
/// about the prompt.
#[must_use]
pub fn notice(d: &GuestDiagnostic) -> GuestNotice {
    use GuestDiagnosticKind as Kind;
    let at = d.address;
    let (title, body) = match d.kind {
        Kind::X32RvWindowFetch => match writer_pc(d).filter(|&pc| in_high_window(pc)) {
            Some(pc) => (
                "RV set while running from the $88xxxx window",
                format!(
                    "The code at ${pc:06X} set RV=1 while the 68000 was running from the \
                     $88xxxx cartridge window, and the next fetch, at ${at:06X}, read open bus. \
                     On a real 32X, RV=1 unmaps $880000-$9FFFFF, so the game stops there. Fix: \
                     run the RV-set, the work that needs RV and the RV-clear from 68000 work RAM."
                ),
            ),
            None => (
                "Code run from the $88xxxx window while RV was set",
                format!(
                    "The 68000 fetched an instruction from ${at:06X} while RV=1{}. On a real \
                     32X, RV=1 unmaps $880000-$9FFFFF, so that fetch reads open bus and the game \
                     stops there. Fix: clear RV (`move.b #0,0xA15107`) before running code in \
                     the $88xxxx or $9xxxxx windows again.",
                    writer_pc(d)
                        .map_or_else(String::new, |pc| format!(" (set by the code at ${pc:06X})"))
                ),
            ),
        },
        Kind::X32LowRomWithoutRv => (
            "Code run from addresses a 32X does not map",
            format!(
                "The 68000 fetched an instruction from ${at:06X} with RV=0. With the 32X \
                 adapter on, the cartridge does not answer at $000100-$3FFFFF, so on real \
                 hardware that fetch reads open bus. Fix: link the program to run from the \
                 $880000 window (and the banked $900000 window for code past 512 KB)."
            ),
        ),
        Kind::X32DmaSourceUnmapped => {
            let (rv, fix) = if in_high_window(at) {
                (
                    "RV=1",
                    "while RV=1, give the DMA the plain Mega Drive source address (the \
                     cartridge offset)",
                )
            } else {
                (
                    "RV=0",
                    "run the transfer from a work-RAM routine that sets RV=1, uses the plain \
                     Mega Drive source address, waits for the DMA to finish and clears RV",
                )
            };
            (
                "VDP DMA from unmapped cartridge space",
                format!(
                    "A VDP DMA transfer read ${at:06X}, which the 32X adapter does not map while \
                     {rv}, so on real hardware the transfer copies open-bus data into video \
                     memory. Fix: {fix}."
                ),
            )
        }
        Kind::X32InterruptWhileRv => (
            "Interrupt taken while RV was set",
            format!(
                "The 68000 took a level {} interrupt while RV=1{}. The 32X vectors jump into \
                 the $880200 table, which RV=1 unmaps, so on real hardware the handler runs \
                 open-bus data. Fix: mask interrupts (`move #0x2700,sr`) before setting RV and \
                 restore SR after clearing it.",
                interrupt_level(at),
                writer_pc(d)
                    .map_or_else(String::new, |pc| format!(" (set by the code at ${pc:06X})"))
            ),
        ),
        Kind::MdDmaSourceWrap
        | Kind::MdSoundBusDenied
        | Kind::MdTmssVdpLocked
        | Kind::MdVramCopyWithoutCd4 => return md_notice(d, &format!("${at:06X}")),
    };
    GuestNotice { title, body }
}

fn md_notice(d: &GuestDiagnostic, at: &str) -> GuestNotice {
    use GuestDiagnosticKind as Kind;
    let (title, body) = match d.kind {
        Kind::MdDmaSourceWrap => {
            let wrapped = d.address & 0xfe_0000;
            let next = (wrapped + 0x02_0000) & 0xff_ffff;
            (
                "VDP DMA source wraps within its page",
                format!(
                    "The programmed transfer from {at} extends past a 128 KiB source boundary. The VDP reads \
                     ${wrapped:06X} where a linear transfer would read ${next:06X}, which is likely \
                     unintended. Fix: split the transfer at the boundary and program the next \
                     source address for the second DMA."
                ),
            )
        }
        Kind::MdSoundBusDenied => {
            let who = d.cpu.name();
            let (reason, fix) = if d.detail == GuestDetail::SoundResetAsserted {
                (
                    String::from("Z80 RESET was asserted"),
                    "release Z80 RESET and wait for the bus grant",
                )
            } else {
                (
                    format!("the {who} had no sound bus grant"),
                    "assert BUSREQ and poll BUSACK until bit 8 reads zero",
                )
            };
            let action = if d.access == GuestAccess::Write {
                "write to"
            } else {
                "read from"
            };
            (
                if d.cpu == GuestCpu::VdpDma {
                    "VDP DMA access denied by the sound bus"
                } else {
                    "68000 access denied by the sound bus"
                },
                format!(
                    "The {who} attempted to {action} {at} while {reason}. Sound RAM and YM2612 \
                     access require a bus grant with Z80 RESET released. Fix: {fix} before \
                     accessing the sound bus."
                ),
            )
        }
        Kind::MdTmssVdpLocked => (
            "TMSS blocked a VDP access",
            format!(
                "The game accessed {at} while the VDP was locked on an export TMSS board. \
                 Fix: check the hardware version nibble at $A10001 and, if it is nonzero, write \
                 SEGA as the words $5345 and $4741 at $A14000 and $A14002 before using the VDP."
            ),
        ),
        Kind::MdVramCopyWithoutCd4 => (
            "VRAM copy command is missing CD4",
            format!(
                "The {} sent a VRAM copy command at {at} with CD4 clear. A copy needs both CD5 \
                 and CD4 set. Fix: build the command from $000000C0 and insert the destination \
                 address bits.",
                d.cpu.name()
            ),
        ),
        _ => unreachable!("MD notice requires an MD diagnostic"),
    };
    GuestNotice { title, body }
}

/// An English prompt that stands on its own: platform, ROM, symptom,
/// offending addresses, the hardware rule, why some emulators accept it,
/// and the fix pattern.
#[must_use]
pub fn prompt(d: &GuestDiagnostic, context: &PromptContext<'_>) -> String {
    if d.kind.is_md() {
        let mut text = String::from(
            "I am developing a Mega Drive game and want help checking this hardware issue.\n\n\
             Platform: Sega Mega Drive (Genesis) cartridge.\n",
        );
        if let Some(sha1) = context.rom_sha1 {
            let _ = writeln!(text, "ROM SHA-1: {sha1}");
        }
        let notice = md_notice(d, &context.at(d.cpu, d.address));
        let _ = write!(
            text,
            "\nTopEmu observed this while running my game. {}\n\n\
             Please find the relevant code and show me how to correct it.",
            notice.body
        );
        return text;
    }
    let mut text = String::from(
        "I am developing a Sega 32X game and need help fixing a bug that breaks it on real \
         hardware.\n\n",
    );
    text.push_str("Platform: Sega 32X cartridge, 68000 (Mega Drive) side.\n");
    if let Some(sha1) = context.rom_sha1 {
        let _ = writeln!(text, "ROM SHA-1: {sha1}");
    }
    let facts = Facts {
        at: context.at(d.cpu, d.address),
        writer: writer_pc(d).map(|pc| context.at(GuestCpu::M68000, pc)),
    };
    text.push_str(&match d.kind {
        GuestDiagnosticKind::X32RvWindowFetch => rv_window(d, &facts),
        GuestDiagnosticKind::X32LowRomWithoutRv => low_rom(&facts),
        GuestDiagnosticKind::X32DmaSourceUnmapped => dma_source(d, &facts),
        GuestDiagnosticKind::X32InterruptWhileRv => interrupt(d, &facts),
        _ => unreachable!("32X prompt requires a 32X diagnostic"),
    });
    text
}

/// Addresses already formatted for the prompt.
struct Facts {
    at: String,
    writer: Option<String>,
}

fn rv_window(d: &GuestDiagnostic, f: &Facts) -> String {
    let at = &f.at;
    let in_window = writer_pc(d).is_some_and(in_high_window);
    let (cause, fix): (String, &str) = match (&f.writer, in_window) {
        (Some(writer), true) => (
            format!(
                "the instruction at {writer} writes RV=1 (bit 0 of $A15107, as in \
                 `move.b #1,0xA15107`) while the 68000 executes from its high ROM window, so \
                 the very next fetch, at {at}, already reads open bus. The code that would \
                 clear RV again never runs"
            ),
            "Never toggle RV while executing from the $88xxxx/$9xxxxx windows. Copy the \
             RV-set -> (work that needs RV, such as a VDP DMA from ROM) -> RV-clear sequence \
             into 68000 work RAM ($FF0000+) and run it there, with interrupts masked \
             (`move #0x2700,sr`) until RV is back to 0. Then return to the ROM window.",
        ),
        (writer, _) => (
            format!(
                "RV=1 (bit 0 of $A15107) was still set{} when the 68000 fetched an \
                 instruction from {at}, in a window that RV=1 removes",
                writer
                    .as_ref()
                    .map_or_else(String::new, |w| format!(" (the instruction at {w} set it)"))
            ),
            "Clear RV (`move.b #0,0xA15107`) before any jump, return or exception that \
             reaches code in the $88xxxx/$9xxxxx windows, and keep the whole RV=1 section in \
             68000 work RAM ($FF0000+) with interrupts masked (`move #0x2700,sr`).",
        ),
    };
    format!(
        "Symptom: on real hardware and in accurate emulators the 68000 executes open-bus \
         data from {at} on, which usually hangs the game, often with a black screen (for \
         example, the SH-2s wait forever in their start-up handshake).\n\n\
         Root cause: {cause}. With RV=1 the 32X adapter returns the cartridge to the plain \
         Mega Drive map (ROM only at $000000-$3FFFFF); the $880000-$8FFFFF and \
         $900000-$9FFFFF windows are unmapped while it is set.\n\n\
         Hardware rule: never execute from $880000-$9FFFFF while RV=1. RV exists so the Mega \
         Drive VDP DMA can read ROM at its native addresses, and the adapter removes the high \
         windows while it is set. Sega also requires masking 68000 interrupts until RV is 0 \
         again, because the exception vectors jump into that window.\n\n\
         Why some emulators still run it: some emulators (PicoDrive, for example) keep the \
         $88xxxx window mapped while RV=1, which hides the bug. Real hardware and accurate \
         emulators (ares, TopEmu) do not.\n\n\
         Fix: {fix}\n\n\
         Please find every place in my code that writes $A15106/$A15107, apply this pattern, \
         and show me the changed code."
    )
}

fn low_rom(f: &Facts) -> String {
    let at = &f.at;
    format!(
        "Symptom: on real hardware the 68000 executes open-bus data, which usually crashes or \
         hangs the game. The TopEmu emulator caught the 68000 fetching an instruction \
         from {at} with the 32X adapter enabled (ADEN=1) and RV=0.\n\n\
         Root cause: with ADEN=1 and RV=0 the 32X adapter maps cartridge ROM only through \
         $880000-$8FFFFF (the first 512 KB) and the banked $900000-$9FFFFF window (a 1 MB bank \
         selected by BK in $A15105). $000100-$3FFFFF has no cartridge: no ROM mirror and no \
         SRAM. Only the 32X vector ROM answers at $000000-$0000FF. The usual cause is a \
         program linked to run from $000000 like a plain Mega Drive game.\n\n\
         Hardware rule: with the 32X adapter enabled, code runs from $880000 + cartridge \
         offset (or $900000 + offset within the BK bank). The native map at $000000-$3FFFFF \
         exists only while RV=1, which also unmaps the high windows.\n\n\
         Why some emulators still run it: some emulators keep the cartridge visible at \
         $000000-$3FFFFF in every RV state, which hides the bug.\n\n\
         Fix: link .text and .rodata for the $880000 window (VMA = $880000 + cartridge \
         offset, LMA = cartridge offset). For code past 512 KB use the banked $900000 window \
         and set BK first. Data that needs the native map, such as SRAM, goes through a \
         routine that does this: {RV_HELPER}.\n\n\
         Please check my linker script and every absolute ROM address my code jumps to, \
         apply this, and show me the changes."
    )
}

fn dma_source(d: &GuestDiagnostic, f: &Facts) -> String {
    let at = &f.at;
    let (state, fix) = if in_high_window(d.address) {
        (
            "RV=1, which removes the $880000-$9FFFFF windows",
            "While RV=1, program the DMA source as the plain Mega Drive address (the \
             cartridge offset, for example $012340 rather than $892340).",
        )
    } else {
        (
            "RV=0, where nothing answers at $000100-$3FFFFF",
            "Start the transfer from a routine that does this: copy a small \
             position-independent helper into 68000 work RAM ($FF0000+) that saves SR, masks \
             interrupts (`move #0x2700,sr`), sets RV=1, programs the DMA with the plain Mega \
             Drive source address, waits for the DMA to finish, clears RV and restores SR.",
        )
    };
    format!(
        "Symptom: graphics, palettes or scroll data are corrupt on real hardware. The Tower \
         of Power emulator caught a Mega Drive VDP DMA reading {at} while {state}.\n\n\
         Root cause: the VDP DMA source is cartridge space the 32X adapter does not map in \
         its current RV state, so the transfer copies open-bus data. The emulator reports the \
         source address, not the instruction that started the DMA; check the DMA source \
         registers (VDP registers $15-$17) of the transfer that reads it.\n\n\
         Hardware rule: RV=1 is the setting that lets the VDP DMA read cartridge ROM at its \
         plain Mega Drive address, and RV=1 removes the $880000-$9FFFFF windows. Whether a \
         DMA from the $880000 window with RV=0 works on hardware is not settled, so do not \
         rely on it.\n\n\
         Why some emulators still run it: some emulators let the VDP read ROM through any \
         mapping regardless of RV, which hides the bug.\n\n\
         Fix: {fix} DMA from 68000 work RAM needs none of this.\n\n\
         Please find the VDP DMA that reads this address, apply this, and show me the changed \
         code."
    )
}

fn interrupt(d: &GuestDiagnostic, f: &Facts) -> String {
    let level = interrupt_level(d.address);
    let writer = f
        .writer
        .as_ref()
        .map_or_else(|| "my code".into(), |w| format!("the instruction at {w}"));
    format!(
        "Symptom: the game crashes at random on real hardware, typically when a VBlank or \
         HBlank interrupt arrives. The TopEmu emulator caught the 68000 acknowledging \
         a level {level} interrupt while RV=1.\n\n\
         Root cause: {writer} set RV=1 (bit 0 of $A15107) while the 68000 interrupt mask \
         still admitted that interrupt. The 32X vector ROM at $000000-$0000FF sends every \
         exception through the jump table at $880200 and up, and RV=1 unmaps \
         $880000-$9FFFFF, so the handler reads open bus.\n\n\
         Hardware rule: Sega requires masking all 68000 interrupts while RV=1, because the \
         vectors point into the window that RV removes.\n\n\
         Why some emulators still run it: some emulators keep the $88xxxx window mapped while \
         RV=1, so the handler still runs.\n\n\
         Fix: {RV_HELPER}. Keep the masked section short.\n\n\
         Please find every place in my code that writes $A15106/$A15107, apply this pattern, \
         and show me the changed code."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diagnostic(kind: GuestDiagnosticKind, address: u32, pc: Option<u32>) -> GuestDiagnostic {
        GuestDiagnostic {
            kind,
            cpu: GuestCpu::M68000,
            access: GuestAccess::Fetch,
            address,
            at: 900,
            cause: Some(GuestCause {
                pc,
                address: 0xa1_5107,
                value: 1,
                at: 800,
            }),
            detail: GuestDetail::None,
        }
    }

    const ALL: [GuestDiagnosticKind; 4] = [
        GuestDiagnosticKind::X32RvWindowFetch,
        GuestDiagnosticKind::X32LowRomWithoutRv,
        GuestDiagnosticKind::X32DmaSourceUnmapped,
        GuestDiagnosticKind::X32InterruptWhileRv,
    ];

    const NO_CONTEXT: PromptContext<'static> = PromptContext {
        rom_sha1: None,
        symbol: &|_, _| None,
    };

    #[test]
    fn the_prompt_names_rom_addresses_symbols_rule_and_fix() {
        let symbol = |_: GuestCpu, address: u32| {
            (address == 0x88_0850).then(|| String::from("start_mars+0x10"))
        };
        let text = prompt(
            &diagnostic(
                GuestDiagnosticKind::X32RvWindowFetch,
                0x88_085a,
                Some(0x88_0850),
            ),
            &PromptContext {
                rom_sha1: Some("da39a3ee5e6b4b0d3255bfef95601890afd80709"),
                symbol: &symbol,
            },
        );
        for needle in [
            "Platform: Sega 32X cartridge",
            "ROM SHA-1: da39a3ee5e6b4b0d3255bfef95601890afd80709",
            "the instruction at $880850 (start_mars+0x10) writes RV=1",
            "the very next fetch, at $88085A, already reads open bus",
            "never execute from $880000-$9FFFFF while RV=1",
            "PicoDrive",
            "68000 work RAM ($FF0000+)",
        ] {
            assert!(text.contains(needle), "missing {needle:?} in:\n{text}");
        }
    }

    #[test]
    fn every_kind_has_a_short_notice_and_a_complete_prompt() {
        for kind in ALL {
            for address in [0x78, 0x88_0400] {
                let d = diagnostic(kind, address, None);
                let notice = notice(&d);
                let sentences = notice.body.matches(". ").count() + 1;
                assert!((2..=4).contains(&sentences), "{kind:?}: {}", notice.body);
                assert!(notice.body.contains("Fix: "), "{kind:?}");
                let text = prompt(&d, &NO_CONTEXT);
                for needle in [
                    "Platform: Sega 32X cartridge",
                    "Symptom:",
                    "Hardware rule:",
                    "Why some emulators still run it:",
                    "Fix:",
                ] {
                    assert!(text.contains(needle), "{kind:?} lacks {needle:?}");
                }
                assert!(text.is_ascii() && notice.body.is_ascii(), "{kind:?}");
                assert!(!text.contains("ROM SHA-1"));
            }
        }
    }

    #[test]
    fn wording_follows_what_was_observed() {
        // RV set correctly in work RAM, then a later jump into the window:
        // the writer did not run from high ROM.
        let later = diagnostic(
            GuestDiagnosticKind::X32RvWindowFetch,
            0x90_0010,
            Some(0xff_1000),
        );
        let text = prompt(&later, &NO_CONTEXT);
        assert!(text.contains("was still set (the instruction at $FF1000 set it)"));
        assert!(!text.contains("executes from its high ROM window"));
        assert!(notice(&later).title.starts_with("Code run from"));
        assert!(
            prompt(
                &diagnostic(GuestDiagnosticKind::X32RvWindowFetch, 0x88_020a, None),
                &NO_CONTEXT
            )
            .contains("RV=1 (bit 0 of $A15107) was still set when")
        );
        // An acknowledge presents its level on A3-A1.
        let interrupt = diagnostic(
            GuestDiagnosticKind::X32InterruptWhileRv,
            0xff_fff9,
            Some(0x88_0850),
        );
        assert!(
            notice(&interrupt)
                .body
                .starts_with("The 68000 took a level 4 interrupt")
        );
        assert!(prompt(&interrupt, &NO_CONTEXT).contains("the instruction at $880850 set RV=1"));
        // DMA wording names the RV state and never claims every ROM DMA needs RV=1.
        let high = prompt(
            &diagnostic(GuestDiagnosticKind::X32DmaSourceUnmapped, 0x88_0400, None),
            &NO_CONTEXT,
        );
        assert!(high.contains("while RV=1, which removes"));
        assert!(high.contains("is not settled"));
        let low = notice(&diagnostic(
            GuestDiagnosticKind::X32DmaSourceUnmapped,
            0x400,
            None,
        ));
        assert!(low.body.contains("while RV=0"));
    }

    #[test]
    fn md_prompts_describe_the_observation_and_fix() {
        use GuestDiagnosticKind as Kind;
        for (kind, address, text) in [
            (
                Kind::MdDmaSourceWrap,
                0x05_fffe,
                "reads $040000 where a linear transfer would read $060000",
            ),
            (
                Kind::MdSoundBusDenied,
                0xa0_0000,
                "assert BUSREQ and poll BUSACK",
            ),
            (
                Kind::MdTmssVdpLocked,
                0xc0_0004,
                "write SEGA as the words $5345 and $4741",
            ),
            (
                Kind::MdVramCopyWithoutCd4,
                0xc0_0004,
                "build the command from $000000C0",
            ),
        ] {
            let d = diagnostic(kind, address, None);
            let notice = notice(&d);
            let prompt = prompt(&d, &NO_CONTEXT);
            assert!(notice.body.contains(text), "{notice:?}");
            assert!(prompt.contains(text), "{prompt}");
            assert!(prompt.contains("Platform: Sega Mega Drive (Genesis) cartridge."));
        }

        let mut reset = diagnostic(Kind::MdSoundBusDenied, 0xa0_4000, None);
        reset.detail = GuestDetail::SoundResetAsserted;
        reset.access = GuestAccess::Write;
        assert!(
            notice(&reset)
                .body
                .contains("write to $A04000 while Z80 RESET was asserted")
        );
        assert!(
            prompt(&reset, &NO_CONTEXT).contains("release Z80 RESET and wait for the bus grant")
        );

        // A denied VDP DMA source read is attributed to the DMA, not the
        // 68000, in both the notice and the prompt.
        let mut dma = diagnostic(Kind::MdSoundBusDenied, 0xa0_4000, None);
        dma.cpu = GuestCpu::VdpDma;
        dma.access = GuestAccess::Read;
        let dma_notice = notice(&dma);
        assert_eq!(dma_notice.title, "VDP DMA access denied by the sound bus");
        assert!(
            dma_notice
                .body
                .contains("The VDP DMA attempted to read from $A04000")
        );
        assert!(
            dma_notice
                .body
                .contains("the VDP DMA had no sound bus grant")
        );
        assert!(prompt(&dma, &NO_CONTEXT).contains("The VDP DMA attempted to read from $A04000"));
        // The 68000 wording is unchanged for a 68000 access.
        let mut cpu = diagnostic(Kind::MdSoundBusDenied, 0xa0_0000, None);
        cpu.access = GuestAccess::Write;
        assert_eq!(notice(&cpu).title, "68000 access denied by the sound bus");
        assert!(
            notice(&cpu)
                .body
                .contains("The 68000 attempted to write to $A00000")
        );
    }
}
