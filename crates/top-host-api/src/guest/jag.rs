// SPDX-License-Identifier: MPL-2.0
use alloc::{format, string::String};
use core::fmt::Write;

use super::{
    GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Kind, GuestNotice, PromptContext,
};

pub(super) fn notice(diagnostic: &GuestDiagnostic) -> GuestNotice {
    let (title, rule, source) = match diagnostic.kind {
        Kind::JagExternalBranch => (
            "Branch from external memory",
            "A taken JUMP or JR from an external stream can leave invalid prefetched words. Move the branch into the core's local SRAM.",
            "JRISC note 7 (Atari Tom/Jerry #15)",
        ),
        Kind::JagSlotBranch => (
            "Branch in a taken delay slot",
            "Back-to-back branches in a taken pair have unspecified redirects. Move the second branch out of the slot.",
            "JRISC note 7",
        ),
        Kind::JagSlotMove => (
            "MOVEI or MOVE PC in a taken delay slot",
            "MOVEI can fetch the wrong literal, and MOVE PC can see an unreliable address. Move the instruction out of the slot.",
            "JRISC note 7",
        ),
        Kind::JagStepMovei => (
            "External MOVEI in single-step mode",
            "Single-stepping into an external MOVEI can empty the prefetch queue. Step through a copy in local SRAM.",
            "JRISC note 7 (Atari Tom/Jerry #14)",
        ),
        Kind::JagOperandAlignment => (
            "Misaligned RISC operand",
            "Use the documented natural alignment for word, long and phrase operands.",
            "JRISC note 8",
        ),
        Kind::JagIndexedStore => (
            "Indexed store read an unfinished result",
            "The indexed store has no readiness check on its late data read. Force a read dependency before the store.",
            "JRISC note 10 (Atari Tom/Jerry #2)",
        ),
        Kind::JagLoadOverwrite => (
            "Overwrite of a pending external load",
            "A write-only instruction can complete before the older load to the same register. Insert a read dependency.",
            "JRISC note 10 (Atari Tom/Jerry #13)",
        ),
        Kind::JagDspDmaStore => (
            "DSP long store to DRAM with DMAEN set",
            "An external DSP operand with FLAGS.DMAEN set can hang the DSP. Clear DMAEN before using external memory.",
            "JRISC note 12",
        ),
        Kind::JagActiveBlitterWrite => (
            "Blitter register write during a blit",
            "Changing transfer settings while a blit owns the engine is undefined. Wait for IDLE before programming the next command.",
            "Blitter note 3 (live B_STOP controls in note 10)",
        ),
        Kind::JagObjectAlignment => (
            "Misaligned active bitmap header",
            "Align fixed headers to 16 bytes and scaled headers to 32 bytes.",
            "Object Processor note 1",
        ),
        Kind::JagObjectNoStop => (
            "Object list ended without STOP",
            "This pass ended via malformed-list handling. Make the traversed list reach a type-4 STOP object.",
            "Object Processor notes 5 and 7",
        ),
        Kind::JagEepromProtected => (
            "EEPROM programming command while protected",
            "The EEPROM ignores programming commands until it receives EWEN. Enable writes before sending the command.",
            "Microwire notes 3 and 4",
        ),
        _ => unreachable!("only Jaguar rules reach the Jaguar formatter"),
    };
    let mut body = format!("{} at ${:06X}.", diagnostic.cpu.name(), diagnostic.address);
    if let GuestDetail::Jag { pc: Some(pc) } = diagnostic.detail
        && pc != diagnostic.address
    {
        let _ = write!(body, " Instruction at ${pc:06X}.");
    }
    let _ = write!(body, " {rule} ({source}.)");
    GuestNotice { title, body }
}

pub(super) fn prompt(diagnostic: &GuestDiagnostic, context: &PromptContext<'_>) -> String {
    let notice = notice(diagnostic);
    let mut text = format!(
        "I am developing an Atari Jaguar game. TopEmu reported {}.\nRule: {}\nReference tick: {}\n",
        notice.title,
        diagnostic.kind.id(),
        diagnostic.at,
    );
    if let GuestDetail::Jag { pc: Some(pc) } = diagnostic.detail {
        let _ = writeln!(text, "Instruction: {}", context.at(diagnostic.cpu, pc));
    }
    if let Some(sha1) = context.rom_sha1 {
        let _ = writeln!(text, "ROM SHA-1: {sha1}");
    }
    let _ = write!(
        text,
        "\n{}\n\nPlease help me verify this observation and adjust the code if needed.",
        notice.body
    );
    text
}
