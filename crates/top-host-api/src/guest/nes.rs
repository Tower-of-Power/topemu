// SPDX-License-Identifier: MPL-2.0
//! NES explanations for the shared guest notice and Copy prompt.

use alloc::{format, string::String};
use core::fmt::Write;

use super::{
    GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Kind, GuestNotice, PromptContext,
};

pub(super) fn notice(diagnostic: &GuestDiagnostic) -> GuestNotice {
    let (title, explanation, fix) = guidance(diagnostic);
    let at = diagnostic.address;
    let mut body = if let GuestDetail::Nes {
        value, line, dot, ..
    } = diagnostic.detail
    {
        format!("TopEmu observed ${value:02X} at ${at:04X} on scanline {line}, dot {dot}. ")
    } else {
        format!("TopEmu observed the access at ${at:04X}. ")
    };
    let _ = write!(body, "{explanation} {fix}");
    GuestNotice { title, body }
}

fn guidance(diagnostic: &GuestDiagnostic) -> (&'static str, &'static str, &'static str) {
    match diagnostic.kind {
        Kind::NesPpuWriteWhileRendering => (
            "PPU address or data written during rendering",
            "The PPU is using its address and data path for rendering. The write can disrupt scrolling or corrupt video memory.",
            "Set PPUADDR and transfer PPUDATA during VBlank or forced blanking.",
        ),
        Kind::NesPpuWriteDuringWarmUp => (
            "PPU write during warm-up",
            "This PPU register ignores writes briefly after reset, including changes to the address/scroll write toggle.",
            "Wait for PPU warm-up before writing PPUCTRL, PPUMASK, PPUSCROLL or PPUADDR.",
        ),
        Kind::NesUninitialisedRam => (
            "Work RAM read before initialisation",
            "The program consumed an internal RAM byte that it has never written since power-on. Its real power-on value can vary.",
            "Initialise the byte before the instruction or DMA that uses it.",
        ),
        Kind::NesDmcControllerRead => (
            "Controller poll exposed to DMC DMA",
            "An RP2A03 DMC sample fetch can clock an extra controller bit. TopEmu saw a serial read during DMC activity without a matching repeat acquisition within 512 CPU cycles.",
            "Re-latch and compare repeated reads until they agree, or use a verified DMC-safe timing routine.",
        ),
        Kind::NesUnstableOpcode => (
            "Unstable undocumented 6502 opcode",
            "This opcode can depend on the CPU part, bus activity or DMA timing.",
            "Replace it with documented instructions that produce the intended result.",
        ),
        Kind::NesNmiEnabledInVblank => (
            "NMI enabled while the VBlank flag is set",
            "Setting PPUCTRL bit 7 while PPUSTATUS bit 7 is set can immediately pull NMI low.",
            "Enable NMI before VBlank or read PPUSTATUS to clear the flag before enabling it.",
        ),
        Kind::NesMmc3InvertedPatternTables => (
            "MMC3 IRQ armed with inverted pattern tables",
            "An enabled MMC3-family IRQ saw background fetches at $1000 and 8×8 sprite fetches at $0000. That arrangement alters the A12 transitions the scanline counter uses.",
            "Use background patterns at $0000 and sprite patterns at $1000 for normal scanline timing.",
        ),
        Kind::NesSpriteZeroMiss => (
            "Sprite-zero wait saw no hit",
            "A visible frame ended with no sprite-zero hit after repeated BIT/BVC polling of PPUSTATUS bit 6.",
            "Check that enabled, unclipped sprite-zero and background pixels overlap before x=255, and bound the wait.",
        ),
        Kind::NesBatteryRamWriteBlocked => (
            "Battery RAM write blocked by the mapper",
            battery_gate(diagnostic.detail),
            "Select and enable writable PRG-RAM before storing save bytes.",
        ),
        Kind::NesOamWriteWhileRendering => (
            "Sprite memory written during rendering",
            match diagnostic.address {
                0x4014 => {
                    "The PPU is using sprite memory to draw, so the bytes of this OAM DMA that arrive while rendering are lost and move OAMADDR."
                }
                address if address & 7 == 3 => {
                    "Changing OAMADDR while the PPU uses sprite memory can copy or corrupt a row of sprites on real hardware."
                }
                _ => {
                    "The PPU is using sprite memory to draw, so the byte is lost and OAMADDR moves by four."
                }
            },
            "Update sprites during VBlank or forced blanking.",
        ),
        Kind::NesRenderingOffInEvaluation => (
            "Rendering turned off during sprite evaluation",
            "The PPU was choosing the sprites of the next line. Stopping it there can corrupt a row of sprite memory on real hardware.",
            "Turn rendering off during VBlank, or in horizontal blanking after dot 256.",
        ),
        _ => unreachable!("NES guidance requires an NES diagnostic"),
    }
}

fn battery_gate(detail: GuestDetail) -> &'static str {
    match detail {
        GuestDetail::Nes {
            mapper: Some("MMC3/MMC6"),
            ..
        } => {
            "The MMC3/MMC6 RAM protection gate rejected the write. Check the board's $A001 protection bits and the MMC6 bank-select enable."
        }
        GuestDetail::Nes {
            mapper: Some("MMC1"),
            ..
        } => {
            "The MMC1 RAM gate rejected the write. Check the serial PRG register at $E000 and the board's CHR-controlled RAM pins."
        }
        GuestDetail::Nes {
            mapper: Some("FME-7"),
            ..
        } => "The FME-7 $6000 window needs both RAM select and RAM enable set in command $08.",
        GuestDetail::Nes {
            mapper: Some("VRC2/4"),
            ..
        } => {
            "The VRC cartridge WRAM gate rejected the write. Check the board's PRG control wiring."
        }
        _ => "The mapper gate rejected this write to battery-backed memory.",
    }
}

pub(super) fn prompt(diagnostic: &GuestDiagnostic, context: &PromptContext<'_>) -> String {
    let notice = notice(diagnostic);
    let mut text = format!(
        "I am developing an NES or Famicom game. TopEmu reported {}.\nRule: {}\nCPU: {}\nNES tick: {}\n",
        notice.title,
        diagnostic.kind.id(),
        diagnostic.cpu.name(),
        diagnostic.at,
    );
    if let Some(sha1) = context.rom_sha1 {
        let _ = writeln!(text, "ROM SHA-1: {sha1}");
    }
    if let GuestDetail::Nes { pc: Some(pc), .. } = diagnostic.detail {
        let _ = writeln!(
            text,
            "Instruction: {}.",
            context.at(diagnostic.cpu, u32::from(pc))
        );
    }
    let _ = write!(
        text,
        "\n{}\n\nPlease help me verify this observation on the target hardware and correct the code if needed.",
        notice.body
    );
    text
}
