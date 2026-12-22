// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance notices for committed board outcomes.

use alloc::{format, string::String};
use core::fmt::Write;

use super::{
    GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Kind, GuestNotice, PromptContext,
};

pub(super) fn notice(diagnostic: &GuestDiagnostic) -> GuestNotice {
    let (title, rule, fix) = match diagnostic.kind {
        Kind::GbaOamByteWrite => (
            "Byte write to OAM",
            "OAM ignores byte writes.",
            "Write an aligned halfword or word to OAM.",
        ),
        Kind::GbaObjVramByteWrite => (
            "Byte write to OBJ VRAM",
            "The OBJ region of video RAM ignores byte writes.",
            "Use an aligned halfword or word store for sprite graphics.",
        ),
        Kind::GbaBgVramByteWrite => (
            "Byte duplicated in BG VRAM",
            "The same byte was driven into both lanes of the containing halfword.",
            "Pack two pixels or tile bytes into an aligned halfword before storing.",
        ),
        Kind::GbaPaletteByteWrite => (
            "Byte duplicated in palette RAM",
            "A palette byte store replaces both bytes of the containing colour entry.",
            "Pack the colour into an aligned halfword store.",
        ),
        Kind::GbaWideSram => (
            "Wide access to SRAM",
            "The SRAM bus transfers one byte even when the CPU requests 16 or 32 bits.",
            "Read or write each address with a byte operation.",
        ),
        Kind::GbaProtectedBiosRead => (
            "Protected BIOS read",
            "A data read from outside the BIOS returns the protected BIOS latch instead of the addressed bytes.",
            "Use the documented software interrupt interface for BIOS services.",
        ),
        Kind::GbaDmaBiosRead => (
            "DMA source in BIOS",
            "DMA cannot read the BIOS. This read used the DMA data latch.",
            "Copy from a readable WRAM or Game Pak source.",
        ),
        Kind::GbaEepromDmaLength => (
            "EEPROM command length mismatch",
            "The DMA burst length does not match the wired chip's address width.",
            "Use 9/73 halfwords for a 512-byte chip or 17/81 for an 8-KiB chip, or correct the cartridge configuration.",
        ),
        Kind::GbaMissingSaveMarker => (
            "Save chip has no SDK marker",
            "The selected save hardware cannot be inferred from an SDK marker in this image.",
            "For a portable release, retain the matching save-library marker or ship explicit board metadata.",
        ),
        Kind::GbaUninitialisedRam => (
            "WRAM read before initialization",
            "The running program read a WRAM byte that had not been written since cartridge boot.",
            "Initialize variables and buffers before their first read.",
        ),
        Kind::GbaMisalignedWord => (
            "Misaligned ARM word transfer",
            "The ARM7TDMI word access reached the aligned bus address. Word loads rotate the fetched value, and word stores use the aligned address.",
            "Align 32-bit data or assemble the value with byte accesses.",
        ),
        Kind::GbaPrefetchSensitiveWait => (
            "Timer equality wait depends on polling timing",
            "This timer loop saw its exact compare value with Game Pak prefetch enabled and skipped it between reads with prefetch disabled.",
            "Use an elapsed-time comparison or a timer interrupt instead of polling for equality.",
        ),
        _ => unreachable!("GBA notice requires a GBA diagnostic"),
    };
    GuestNotice {
        title,
        body: format!("{rule} {fix}"),
    }
}

pub(super) fn prompt(diagnostic: &GuestDiagnostic, context: &PromptContext<'_>) -> String {
    let notice = notice(diagnostic);
    let mut text = format!(
        "I am developing a Game Boy Advance game. TopEmu reported {}.\nRule: {}\nAddress: 0x{:08X}\nReference tick: {}\n",
        notice.title,
        diagnostic.kind.id(),
        diagnostic.address,
        diagnostic.at
    );
    if let Some(sha1) = context.rom_sha1 {
        let _ = writeln!(text, "ROM SHA-1: {sha1}");
    }
    if let GuestDetail::Gba {
        pc,
        value,
        width,
        dma,
    } = diagnostic.detail
    {
        if let Some(pc) = pc {
            let _ = writeln!(text, "Instruction: {}", context.at(diagnostic.cpu, pc));
        }
        if let Some(channel) = dma {
            let _ = writeln!(text, "DMA channel: {channel}");
        }
        let _ = writeln!(
            text,
            "Requested width: {} bits. Observed value: 0x{value:08X}.",
            u16::from(width) * 8
        );
    }
    let _ = write!(
        text,
        "\n{}\n\nPlease help me verify this observation and adjust my code.",
        notice.body
    );
    text
}
