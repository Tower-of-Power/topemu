// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 guest notices and copy prompts. Hardware context comes from
//! ADR-0038 and the MARIA, POKEY and Atari 7800 board module specifications.

use alloc::{format, string::String, vec::Vec};
use core::fmt::Write;

use super::{
    A7800Evidence as Evidence, GuestCpu, GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Kind,
    GuestNotice, PromptContext,
};

fn guidance(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::A7800MariaObjectTruncated => (
            "MARIA cut an object short",
            "The DMA budget ran out partway through an object. Reduce the per-line cost or put essential objects earlier in the display list.",
        ),
        Kind::A7800MariaListOverrun => (
            "MARIA ran out of time before reaching the display-list terminator",
            "The next header could not be admitted within the scanline budget. Check for the zero mode-byte terminator and shorten the list if it is too expensive.",
        ),
        Kind::A7800MariaFetchUnmapped => (
            "MARIA pointer reached non-memory space",
            "Place the display-list list (DLL) and display-list headers in fitted RAM or ROM visible to MARIA. Check both pointer bytes and the cartridge mapping.",
        ),
        Kind::A7800ModeChangeDuringDma => (
            "MARIA mode or DMA enable changed outside VBLANK",
            "The CTRL write took effect during an active scanline. Schedule mode and DMA-enable changes during VBLANK to keep the visible field consistent.",
        ),
        Kind::A7800DliOverlap => (
            "A display-list interrupt overlapped an earlier one",
            "Shorten the NMI handler, return with RTI, or space out DLI-enabled zones.",
        ),
        Kind::A7800LockedInptctrlWrite => (
            "Write resembled an attempt to change locked INPTCTRL",
            "The latch stayed locked and the write went through the TIA decode. Set the BIOS and video selections before locking INPTCTRL. If this is a TIA VBLANK write, check the TIA bit meanings.",
        ),
        Kind::A7800BiosFallback => (
            "The NTSC BIOS selected Atari 2600 fallback",
            "The BIOS did not hand off to the Atari 7800 reset vector. The latch locked with MARIA disabled, selecting the Atari 2600 map. Verify the cartridge image and its Atari 7800 boot metadata.",
        ),
        Kind::A7800HeaderCatalogueConflict => (
            "A78 header and cartridge catalogue disagree",
            "Check the header against the intended board, region and peripherals. Correct the header or use the verified catalogue configuration.",
        ),
        Kind::A7800UninitialisedRam => (
            "Volatile RAM read before initialisation",
            "No write to that physical byte was observed since power-on. Initialise the RAM before consuming it through any alias.",
        ),
        Kind::A7800DummyBankSwitch => (
            "A dummy or indexed access switched cartridge banks",
            "Check which write strobes the instruction generates. Use an intentional store to the mapper's select address and keep other strobes off the selector.",
        ),
        Kind::A7800SallyJam => (
            "Sally executed KIL/JAM",
            "This NMOS 6502 opcode halts instruction execution. Check for an unintended jump into data or replace the opcode with a documented instruction sequence.",
        ),
        Kind::A7800PokeyHeldInInit => (
            "POKEY remained in INIT with audio configured",
            "A clocked output remained configured through a field with SKCTL bits 1–0 clear. INIT holds the slow prescalers and resets noise state. Initialise SKCTL for the fitted chip before using its generators.",
        ),
        _ => (
            "Atari 7800 guest observation",
            "Inspect the retained board evidence.",
        ),
    }
}

fn describe(d: &GuestDiagnostic, evidence: Evidence) -> String {
    let address = d.address;
    match evidence {
        Evidence::DmaBudget {
            request_dot,
            charged_dots,
        } => {
            format!(
                "The DMA request at absolute MARIA dot {request_dot} charged {charged_dots} dots. Last retained display-list or object fetch: ${address:04X}."
            )
        }
        Evidence::DmaPointer { dll, value } => {
            let list = if dll {
                "display-list list (DLL)"
            } else {
                "display list"
            };
            format!(
                "MARIA fetched {list} data at ${address:04X} outside fitted RAM or ROM and received ${value:02X}."
            )
        }
        Evidence::Ctrl {
            old,
            value,
            dma_changed,
        } => {
            let dma = if dma_changed {
                " The effective display DMA enable changed."
            } else {
                ""
            };
            format!(
                "Sally wrote ${value:02X} to CTRL at ${address:04X} (previously ${old:02X}).{dma}"
            )
        }
        Evidence::Dli {
            prior_pending: true,
        } => String::from(
            "MARIA delivered another DLI while the previous NMI was pending or entering.",
        ),
        Evidence::Dli {
            prior_pending: false,
        } => String::from(
            "MARIA delivered another DLI before RTI returned from the previous NMI handler.",
        ),
        Evidence::Inptctrl { old, value } => {
            format!(
                "Sally wrote ${value:02X} to ${address:04X} while INPTCTRL retained ${old:02X}."
            )
        }
        Evidence::Fallback { value } => format!(
            "Code executing from the NTSC BIOS wrote ${value:02X} to the control latch at ${address:04X}, committing the Atari 2600 handoff."
        ),
        Evidence::Header { conflicts } => {
            let fields: Vec<_> = [
                "mapper",
                "cartridge RAM or ROM window",
                "POKEY",
                "IRQ routing",
                "expansion",
                "controller port 1",
                "controller port 2",
                "region",
            ]
            .into_iter()
            .enumerate()
            .filter_map(|(bit, name)| (conflicts & (1 << bit) != 0).then_some(name))
            .collect();
            format!("Resolver conflict fields: {}.", fields.join(", "))
        }
        Evidence::Ram { value } => {
            format!("{} consumed ${value:02X} at ${address:04X}.", d.cpu.name())
        }
        Evidence::Bank { old, new, dummy } => {
            let cycle = if dummy {
                "dummy write"
            } else {
                "indexed write"
            };
            format!(
                "A {cycle} at ${address:04X} changed the selected ROM bank from {old} to {new}."
            )
        }
        Evidence::Jam { opcode } => format!("Opcode ${opcode:02X} at ${address:04X} entered JAM."),
        Evidence::Pokey { chip, audc } => format!(
            "POKEY {} had AUDC ${audc:02X} after a write at ${address:04X}.",
            chip + 1
        ),
    }
}

pub(super) fn notice(d: &GuestDiagnostic) -> GuestNotice {
    let (title, fix) = guidance(d.kind);
    let body = if let GuestDetail::A7800 { evidence, .. } = d.detail {
        format!("{} {fix}", describe(d, evidence))
    } else {
        String::from(fix)
    };
    GuestNotice { title, body }
}

pub(super) fn prompt(d: &GuestDiagnostic, context: &PromptContext<'_>) -> String {
    let notice = notice(d);
    let mut text = format!(
        "I am developing an Atari 7800 cartridge. TopEmu reported {}.\nRule: {}\n",
        notice.title,
        d.kind.id()
    );
    if let Some(sha1) = context.rom_sha1 {
        let _ = writeln!(text, "ROM SHA-1: {sha1}");
    }
    if d.kind != Kind::A7800HeaderCatalogueConflict {
        let _ = writeln!(text, "Source: {}\nReference tick: {}", d.cpu.name(), d.at);
    }
    if let GuestDetail::A7800 { pc: Some(pc), .. } = d.detail {
        let _ = writeln!(
            text,
            "Sally instruction: {}",
            context.at(GuestCpu::Sally, u32::from(pc))
        );
    }
    let _ = write!(
        text,
        "\n{}\n\nPlease help me verify this observation and adjust my code or cartridge configuration.",
        notice.body
    );
    text
}
