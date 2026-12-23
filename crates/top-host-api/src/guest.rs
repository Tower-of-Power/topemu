// SPDX-License-Identifier: MPL-2.0
//! Guest diagnostics for frontends: a short notice and a self-contained
//! prompt a developer can paste into an AI assistant (frontend.md,
//! "Guest diagnostics"). The wording is shared by every frontend.
//!
//! Hardware references are listed with each diagnostic kind.
mod a7800;
mod gba;
mod jag;
mod nes;
mod ngp;

use alloc::{format, string::String};
use core::fmt::Write;

pub use top_bus::guest::{
    A7800Evidence, GbaGuestFact, GbaMemoryWatch, GuestAccess, GuestCause, GuestCpu, GuestDetail,
    GuestDiagnostic, GuestDiagnosticKind, GuestLatch, LynxEepromViolation, LynxEvidence,
    LynxRamReader, SnesFaultSource,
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
        let width = match cpu {
            GuestCpu::M6507
            | GuestCpu::Sm83
            | GuestCpu::M65SC02
            | GuestCpu::Spc700
            | GuestCpu::Rp2a03
            | GuestCpu::Rp2a07
            | GuestCpu::Sally
            | GuestCpu::MariaDma => 4,
            GuestCpu::Arm60 | GuestCpu::Arm7Tdmi | GuestCpu::MadamCel | GuestCpu::V810 => 8,
            GuestCpu::Dspp => 3,
            GuestCpu::M68000
            | GuestCpu::Z80
            | GuestCpu::VdpDma
            | GuestCpu::W65C816
            | GuestCpu::JagGpu
            | GuestCpu::JagDsp
            | GuestCpu::JagOp
            | GuestCpu::JagBlitter
            | GuestCpu::Tlcs900h => 6,
        };
        (self.symbol)(cpu, address).map_or_else(
            || format!("${address:0width$X}"),
            |label| format!("${address:0width$X} ({label})"),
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
    if d.kind.is_gba() {
        return gba::notice(d);
    }
    if d.kind.is_tdo() {
        return tdo_notice(d);
    }
    if d.kind.is_a7800() {
        return a7800::notice(d);
    }
    if d.kind.is_pcfx() {
        return pcfx_notice(d);
    }
    if d.kind.is_a5200() {
        return GuestNotice {
            title: d.kind.id(),
            body: a5200_facts(d),
        };
    }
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
        kind if kind.is_jag() => return jag::notice(d),
        kind if kind.is_snes() => return snes_notice(d),
        kind if kind.is_nes() => return nes::notice(d),
        kind if kind.is_ngp() => return ngp::notice(d),
        kind if kind.is_lynx() => return lynx_notice(d),
        kind if kind.is_gb() => return gb_notice(d, &|address| format!("${address:04X}")),
        _ => return a2600_notice(d, &|address| format!("${address:04X}")),
    };
    GuestNotice { title, body }
}

// The debugger translates the rule and its evidence. Other consumers get a
// stable rule ID and raw values from the shared, locale-independent API.
fn a5200_facts(d: &GuestDiagnostic) -> String {
    let mut facts = format!("Atari 5200 · ${:04X} · {}", d.address, d.at);
    if let GuestDetail::A5200 {
        pc,
        value,
        frame,
        line,
        slot,
    } = d.detail
    {
        let _ = write!(facts, " · ${value:02X} · ({frame}, {line}, {slot})");
        if let Some(pc) = pc {
            let _ = write!(facts, " · SALLY ${pc:04X}");
        }
    }
    facts
}

fn pcfx_notice(d: &GuestDiagnostic) -> GuestNotice {
    if let GuestDetail::PcfxUnanswered { pc, io } = d.detail {
        let verb = if d.access == GuestAccess::Write {
            "wrote to"
        } else {
            "read"
        };
        let place = if io { "I/O port" } else { "address" };
        let mut body = pc.map_or_else(
            || String::from("The V810"),
            |pc| format!("The V810 instruction at ${pc:08X}"),
        );
        let _ = write!(
            body,
            " {verb} {place} ${:08X}, where no device of the PC-FX answers. An emulator \
             returns a fixed value for such a read and ignores such a write, and a real \
             console can behave differently. Fix: check the pointer or the port number, and \
             the access width.",
            d.address,
        );
        return GuestNotice {
            title: "Access that no device answers",
            body,
        };
    }
    let code = match d.detail {
        GuestDetail::PcfxFatal { code } => code,
        _ => 0,
    };
    GuestNotice {
        title: "V810 fatal exception",
        body: format!(
            "A synchronous exception (code ${code:04X}) at ${:08X} occurred while PSW.NP was set.              The V810 enters fatal HALT until reset. Inspect the faulting instruction and the              nested exception handler.",
            d.address,
        ),
    }
}

#[allow(clippy::too_many_lines)] // Flat table covering all eight Atari Lynx guest diagnostics.
fn lynx_notice(d: &GuestDiagnostic) -> GuestNotice {
    use LynxEvidence as E;
    let address = d.address;
    let (title, body) = match d.detail {
        GuestDetail::Lynx { evidence, .. } => match evidence {
            E::Sleep => (
                "CPU asleep with no wake source",
                String::from(
                    "CPUSLEEP was active with no timer or UART IRQ enabled and Suzy idle. Enable a wake source or avoid sleeping at this point.",
                ),
            ),
            E::Draw {
                base,
                collision,
                value,
            } => {
                let register = if collision { "COLLBAS" } else { "VIDBAS" };
                (
                    "Suzy write outside its draw buffer",
                    format!(
                        "Suzy wrote ${value:02X} to ${address:04X} outside the 8,160-byte buffer declared by {register}=${base:04X}. Place the entire buffer below the end of physical DRAM."
                    ),
                )
            }
            E::Eeprom { reason, remaining } => {
                let problem = match reason {
                    LynxEepromViolation::CommandAborted => "CS fell before the command finished",
                    LynxEepromViolation::WriteAborted => {
                        "CS fell before the write payload finished"
                    }
                    LynxEepromViolation::WriteProtected => {
                        "a write or erase completed while write protection was enabled"
                    }
                    LynxEepromViolation::BusyStart => {
                        "a start bit arrived while the device was busy"
                    }
                };
                (
                    "EEPROM protocol violation",
                    format!(
                        "On the ${address:04X} bus cycle, {problem} ({remaining} bits pending before the cycle). Check CS framing, issue EWEN before writing, and poll Ready before starting another command."
                    ),
                )
            }
            E::Stack { before, after } => (
                "Page-one stack wrapped",
                format!(
                    "The stack access at ${address:04X} moved S from ${before:02X} to ${after:02X}. Check stack depth and match pushes, calls and interrupts with their corresponding returns or pulls."
                ),
            ),
            E::Math {
                status,
                remaining,
                value,
            } => (
                "Suzy math result read while busy",
                format!(
                    "The CPU read ${value:02X} from ${address:04X} with SPRSYS=${status:02X} and {remaining} math ticks remaining. Wait for SPRSYS.7 to clear before reading the result."
                ),
            ),
            E::Scb {
                first,
                count,
                repeated,
            } => {
                let condition = if repeated {
                    "revisited a descriptor at"
                } else {
                    "exceeded 1,024 descriptors at"
                };
                (
                    "Long or looping Suzy SCB chain",
                    format!(
                        "The SPRGO run starting at ${first:04X} {condition} ${address:04X} on entry {count}. Check the SCBNEXT pointers and the terminating link."
                    ),
                )
            }
            E::Ram { source, value } => {
                let reader = match source {
                    LynxRamReader::Cpu => "The 65SC02",
                    LynxRamReader::Suzy => "Suzy",
                    LynxRamReader::Lcd => "LCD DMA",
                };
                (
                    "DRAM read before initialisation",
                    format!(
                        "{reader} read ${value:02X} from physical DRAM ${address:04X} before its first write after power-on. Initialise that byte before use."
                    ),
                )
            }
            E::Uart { status } => (
                "ComLynx receive overrun",
                format!(
                    "The receive pipeline lost a byte and raised SERCTL.3 (SERCTL=${status:02X}). Drain SERDAT earlier or pace incoming bytes, and handle overruns when they occur."
                ),
            ),
        },
        _ => (
            "Atari Lynx guest diagnostic",
            format!("TopEmu recorded a finding at ${address:04X}."),
        ),
    };
    GuestNotice { title, body }
}

#[allow(clippy::too_many_lines)] // Keep each diagnostic and its wording together.
fn snes_notice(d: &GuestDiagnostic) -> GuestNotice {
    use GuestDiagnosticKind as Kind;
    let port = d.address;
    let (title, body) = match (d.kind, d.detail) {
        (
            kind,
            GuestDetail::SnesPpu {
                source,
                v,
                h,
                h_clock,
                requested,
                actual,
            },
        ) => {
            let when = format!(
                "{source} wrote to ${port:04X} at V={v}, H={h} (master clock {h_clock} on the line)."
            );
            match (kind, actual) {
                (Kind::SnesVramBlocked, _) => (
                    "SNES VRAM write blocked",
                    format!(
                        "{when} Force blank was off before VBlank, so the write to VRAM byte ${requested:04X} was blocked. Move the write to VBlank or force blank."
                    ),
                ),
                (Kind::SnesCgramRedirect, Some(actual)) => (
                    "SNES CGRAM write redirected",
                    format!(
                        "{when} The byte pair requested at CGRAM byte ${requested:03X} landed at CGRAM bytes ${actual:03X}–${:03X}. Move the write outside the palette fetch interval.",
                        actual + 1
                    ),
                ),
                (Kind::SnesOamRedirect, Some(actual)) => (
                    "SNES OAM write redirected",
                    format!(
                        "{when} The write requested at OAM byte ${requested:03X} landed at OAM high-table byte ${actual:03X}. Move the write to VBlank or force blank."
                    ),
                ),
                _ => ("SNES PPU port access", when),
            }
        }
        (
            Kind::SnesWramDmaConflict,
            GuestDetail::SnesDma {
                source, reverse, ..
            },
        ) => {
            let outcome = if reverse {
                format!(
                    "The read from WMDATA ($2180) was suppressed and invalid bus data (modeled as $FF) was written to WRAM at ${port:06X}."
                )
            } else {
                format!(
                    "The read from WRAM at ${port:06X} completed, but the write to WMDATA ($2180) was suppressed."
                )
            };
            (
                "SNES DMA uses WRAM on both buses",
                format!(
                    "{source} tried to transfer between WRAM and WMDATA. {outcome} WMADD did not advance. Use a CPU copy for WRAM-to-WRAM transfers."
                ),
            )
        }
        (
            Kind::SnesDmaRevision,
            GuestDetail::SnesDma {
                source,
                board: Some(board),
                ..
            },
        ) => {
            if port == 0x420b {
                (
                    "S-CPU-A rejected DMA",
                    format!(
                        "On {board}, a prior HDMA write to INIDISP ($2100) with BBAD=$00 caused this MDMAEN write to transfer zero bytes and leave DAS unchanged. Use the two-register HDMA workaround with BBAD=$FF."
                    ),
                )
            } else {
                (
                    "S-CPU Rev 1 DMA collision",
                    format!(
                        "On {board}, the final byte of {source} coincided with the HDMA request and the DMA sequencer latched a CPU halt. Schedule general-purpose DMA away from HDMA request boundaries."
                    ),
                )
            }
        }
        (
            Kind::SnesDmaForbidden,
            GuestDetail::SnesDma {
                source, reverse, ..
            },
        ) => {
            let outcome = if reverse {
                "The write was dropped."
            } else {
                "The read did not happen and the last value on the bus was used."
            };
            (
                "SNES DMA address out of reach",
                format!(
                    "{source} used ${port:06X} on the A bus, where the DMA cannot reach the PPU and APU ports or its own registers. {outcome} Put ROM, WRAM or cartridge RAM on the A bus, and the port in BBAD."
                ),
            )
        }
        (
            Kind::SnesMathBusy,
            GuestDetail::SnesMath {
                dividing,
                remaining,
            },
        ) => {
            let (name, cycles) = if dividing {
                ("divide", 16)
            } else {
                ("multiply", 8)
            };
            if d.access == GuestAccess::Write {
                (
                    "SNES arithmetic started too early",
                    format!(
                        "${port:04X} was written before the {name} already running had finished. The new operation did not start, and RDMPY ($4216) was overwritten. Wait {cycles} CPU cycles after starting a {name}."
                    ),
                )
            } else {
                (
                    "SNES arithmetic result read too early",
                    format!(
                        "${port:04X} was read with {remaining} CPU cycles of the {name} left, so it returned a partial result. Wait {cycles} CPU cycles after starting a {name}."
                    ),
                )
            }
        }
        (Kind::SnesManualJoyRead, _) => (
            "SNES manual joypad read during auto-read",
            format!(
                "A manual read of ${port:04X} occurred while HVBJOY.0 was set. It clocked the same serial port used by the auto-reader and can shift the remaining result bits. Wait until auto-read finishes before a manual read."
            ),
        ),
        (Kind::SnesUninitialised, GuestDetail::SnesStorage { memory, source }) => (
            "SNES access to uninitialised storage",
            format!(
                "{} used {memory} at ${port:04X} before it was initialised. Initialise that storage before the access.",
                if d.cpu == GuestCpu::Spc700 {
                    String::from("SPC700")
                } else {
                    format!("{source}")
                }
            ),
        ),
        (Kind::SnesEchoCodeOverlap, _) => (
            "Possible SPC700 echo overwrite of code",
            format!(
                "An S-DSP echo write reached ARAM byte ${port:04X}, previously fetched as SPC700 code. If this overlap is unintended, move the echo buffer or disable echo writes before they reach the code."
            ),
        ),
        _ => (
            "SNES guest diagnostic",
            format!("Observed a guest access at ${port:04X}."),
        ),
    };
    GuestNotice { title, body }
}

/// The notice of a Game Boy / Game Boy Color rule. `label` names an SM83 address.
#[allow(clippy::too_many_lines)] // One arm per rule keeps the wording next to its kind.
fn gb_notice(d: &GuestDiagnostic, label: &dyn Fn(u32) -> String) -> GuestNotice {
    use GuestDiagnosticKind as Kind;
    let at = label(d.address);
    let writer = writer_pc(d).map_or_else(|| String::from("the program"), label);
    let (title, body) = match d.kind {
        Kind::GbVramWriteInMode3 => (
            "VRAM written during PPU mode 3",
            format!(
                "The instruction at {writer} wrote VRAM at {at} while the PPU was drawing in \
                 mode 3. On real Game Boy hardware, CPU writes to VRAM during mode 3 are ignored. \
                 Fix: wait for STAT mode 0, 1 or 2 (or run the transfer in VBlank or HBlank) \
                 before writing VRAM."
            ),
        ),
        Kind::GbOamWriteInLockedMode => (
            "OAM written while locked by the PPU",
            format!(
                "The instruction at {writer} wrote OAM at {at} while the PPU held OAM in mode 2 \
                 or mode 3. Real hardware drops CPU OAM writes in those modes. Fix: update OAM \
                 during VBlank or HBlank, or use OAM DMA ($FF46) from a shadow buffer."
            ),
        ),
        Kind::GbLcdOffOutsideVblank => (
            "LCD switched off outside VBlank",
            format!(
                "The instruction at {writer} cleared LCDC bit 7 while the PPU was outside VBlank. \
                 Nintendo documentation warns that disabling the LCD during active display can \
                 damage monochrome panels and produces a visible bar. Fix: wait until LY reaches \
                 144 (mode 1 VBlank) before clearing LCDC bit 7."
            ),
        ),
        Kind::GbDmaBusConflict => (
            "CPU accessed a bus owned by active DMA",
            format!(
                "The SM83 accessed {at} while an active DMA held that bus. Real Game Boy models \
                 contend or substitute data on the shared bus during OAM DMA. Fix: run the OAM \
                 DMA wait loop from HRAM ($FF80-$FFFE) and keep accesses off the source bus \
                 until DMA finishes."
            ),
        ),
        Kind::GbOamCorruption => (
            "16-bit register operation triggered DMG OAM corruption",
            format!(
                "The instruction at {writer} drove the 16-bit IDU with an address in $FE00-$FEFF \
                 during mode 2 on monochrome hardware. On DMG and Pocket silicon, that glitches \
                 the OAM rows currently being scanned. Fix: avoid 16-bit INC/DEC and stack \
                 operations with values in $FE00-$FEFF while the LCD is in mode 2."
            ),
        ),
        Kind::GbHaltBug => (
            "HALT executed with IME clear and a pending interrupt",
            format!(
                "The HALT instruction at {at} ran with IME=0 while an enabled interrupt was \
                 already pending in IF. On real hardware the CPU fails to increment PC after the \
                 next opcode fetch, reading the following byte twice. Fix: clear pending IF bits \
                 or add a NOP after HALT whenever IME is disabled."
            ),
        ),
        Kind::GbSramDisabledAccess => (
            "Cartridge SRAM accessed while disabled",
            format!(
                "The instruction at {writer} accessed cartridge RAM at {at} without enabling the \
                 mapper's RAM gate first. Real cartridges ignore writes and return open bus on \
                 reads while SRAM is disabled. Fix: open the mapper's RAM gate before accessing \
                 $A000-$BFFF, and disable it again afterwards."
            ),
        ),
        Kind::GbSramLeftEnabled => (
            "Cartridge SRAM left enabled",
            format!(
                "Cartridge SRAM stayed enabled across a frame boundary after the mapper \
                 write at {writer}. This exposes battery-backed saves to stray writes or power-off. \
                 Fix: close the mapper's RAM gate as soon as the save read or write completes."
            ),
        ),
        Kind::GbInvalidSpeedSwitch => (
            "CGB speed switch attempted without full setup",
            format!(
                "The STOP instruction at {at} attempted a CGB speed switch without the required \
                 KEY1, IE and JOYP setup. Real CGB hardware can hang or fail to switch speed \
                 when those registers are misconfigured. Fix: clear IE, deselect both \
                 button groups in P1 ($FF00 = $30), arm KEY1 bit 0 and execute STOP."
            ),
        ),
        Kind::GbStopOnDmg => (
            "STOP instruction executed on monochrome hardware",
            format!(
                "The program executed STOP at {at} on a DMG/MGB console. Real monochrome \
                 hardware can halt the oscillator and blank the LCD until a joypad line goes low \
                 with quirky resume timing. Fix: use HALT for idle loops on DMG and guard CGB \
                 speed-switch STOP behind a colour-hardware check."
            ),
        ),
        Kind::GbCgbPaletteInMode3 => (
            "CGB palette RAM accessed during mode 3",
            format!(
                "The instruction at {writer} accessed CGB palette data at {at} during PPU mode \
                 3. Real CGB hardware blocks BGPD/OBPD reads and writes in mode 3 while still \
                 advancing auto-increment index ports. Fix: update BGPD and OBPD during VBlank, \
                 HBlank or mode 2."
            ),
        ),
        Kind::GbOpenBusRst38 => (
            "CPU executed $FF (RST $38) from open bus",
            format!(
                "The SM83 sampled $FF from the undriven cartridge bus at {at}, executing RST \
                 $38. This can happen when execution reaches absent or disabled cartridge RAM. \
                 Fix: trace the jump or call that reached {at} and keep execution in mapped memory."
            ),
        ),
        Kind::GbIllegalOpcode => (
            "SM83 executed an illegal locking opcode",
            format!(
                "The SM83 fetched an unimplemented opcode at {at} and locked up. On real Game \
                 Boy hardware, only a power cycle or reset recovers from that state. Fix: find \
                 the jump, return or bank mismatch that sent execution into data at {at}."
            ),
        ),
        Kind::GbUninitialisedRam => (
            "WRAM or HRAM read before first write",
            format!(
                "The instruction at {writer} read {at} before the program wrote that byte after \
                 power-on. Real Game Boy RAM powers up with console-dependent contents, so \
                 uninitialised reads behave differently across units. Fix: zero WRAM and HRAM at \
                 start-up and initialise every variable before reading it."
            ),
        ),
        Kind::GbBankOutOfRange => (
            "Cartridge access beyond declared ROM or RAM size",
            format!(
                "The instruction at {writer} accessed a bank beyond the cartridge's declared \
                 capacity at {at}. Real mappers wrap or ignore upper bank bits depending on PCB \
                 wiring. Fix: keep bank indices within the ROM/RAM size declared in $0148/$0149."
            ),
        ),
        Kind::GbBadHeaderChecksum => (
            "Cartridge header checksum fails official boot ROM check",
            format!(
                "The header checksum at {at} does not match bytes $0134-$014C. Official Game Boy \
                 and Game Boy Color boot ROMs freeze before entering $0100 when this checksum is \
                 wrong. Fix: run rgbfix (or your build tool's header fixer) to recompute $014D."
            ),
        ),
        _ => unreachable!("Game Boy notice requires a Game Boy diagnostic"),
    };
    GuestNotice { title, body }
}

/// The notice of an Atari 2600 rule. `label` names a 6507 address.
#[allow(clippy::too_many_lines)] // One arm per rule keeps the wording next to its kind.
fn a2600_notice(d: &GuestDiagnostic, label: &dyn Fn(u32) -> String) -> GuestNotice {
    use GuestDiagnosticKind as Kind;
    let at = label(d.address);
    let writer = writer_pc(d).map_or_else(|| String::from("the program"), label);
    let (title, body) = match d.kind {
        Kind::A2600FieldLines => {
            let (lines, previous, pal) = match d.detail {
                GuestDetail::FieldLines {
                    lines,
                    previous,
                    pal,
                } => (lines, previous, pal),
                _ => (u16::try_from(d.address).unwrap_or(u16::MAX), 0, false),
            };
            let varied = if previous != 0 && previous != lines {
                format!(" after a frame of {previous}")
            } else {
                String::new()
            };
            let colour = if pal && lines % 2 == 1 {
                " On a 50 Hz set an odd count also makes the colour drop out."
            } else {
                ""
            };
            (
                "Unusual number of lines per frame",
                format!(
                    "The game drew a frame of {lines} lines{varied}. Televisions expect 262 \
                     lines (60 Hz) or 312 lines (50 Hz) and the same count every frame, and \
                     other counts make the picture roll or shift.{colour} Fix: count the \
                     lines of the vertical sync, blank, picture and overscan so that every \
                     frame adds up to the same 262 or 312."
                ),
            )
        }
        Kind::A2600VsyncLength => (
            "VSYNC did not last three lines",
            format!(
                "The game held VSYNC for {} lines, starting with the write at {writer}. A \
                 television expects a pulse of three lines and may lose sync or roll for \
                 any other length. Fix: write VSYNC with bit 1 set, wait three lines with \
                 WSYNC, then clear it.",
                d.address
            ),
        ),
        Kind::A2600UndrivenBits => (
            "Program relies on undriven TIA bits",
            format!(
                "The instruction at {at} used bits D5-D0 of a TIA register that the read at \
                 {writer} returned. The TIA drives only D7 and D6 on a read. The other six \
                 bits are whatever the data bus held last, so they differ between consoles \
                 and with the instruction before. Fix: test only bit 7 or 6 (`BIT` followed \
                 by `BMI` or `BVS`) or mask the value with `AND #$C0` before comparing, \
                 branching on or storing it."
            ),
        ),
        Kind::A2600UninitialisedRam => {
            let ram = if d.address & 0x1000 != 0 {
                "cartridge RAM"
            } else {
                "RAM"
            };
            (
                "RAM read before it was written",
                format!(
                    "The instruction at {writer} read {ram} at ${:04X} before the program \
                     wrote that byte since power-on. Console RAM powers up with unpredictable \
                     contents, so the game can behave differently on each console. Fix: clear \
                     RAM at start-up (for example store zero from $FF down to $80 and set the \
                     stack pointer in the same loop) and give every variable a value before \
                     reading it.",
                    d.address & 0x1fff
                ),
            )
        }
        Kind::A2600DummyBankSwitch => {
            let how = if d.detail == GuestDetail::IndexedCycle {
                "an indexed access"
            } else {
                "a dummy cycle"
            };
            (
                "Bank switched by a dummy or indexed access",
                format!(
                    "The instruction at {writer} switched the cartridge bank through ${:04X} \
                     with {how}, which the program does not ask for. Real hardware switches \
                     on any access to the address, so the bank changes wherever the extra \
                     read or the index lands. Fix: keep code and tables away from the \
                     bank-switch addresses, or use an absolute access to switch on purpose.",
                    d.address & 0x1fff
                ),
            )
        }
        Kind::A2600Jam => (
            "The 6507 executed a halting opcode",
            format!(
                "The 6507 executed the KIL opcode ${:02X} at {at} and has halted: only a \
                 reset runs it again. This usually means the program jumped into data or \
                 past the end of a routine. Fix: find the jump, branch or return that \
                 reached this address and correct it.",
                d.cause.map_or(0, |cause| cause.value & 0xff)
            ),
        ),
        Kind::A2600StackOverflow => (
            "Stack ran out of RAM",
            format!(
                "The instruction at {at} pushed with the stack pointer at $80, so the next \
                 push lands in the TIA mirror at $0100-$017F, and the stack has already \
                 grown over the variables below it. Fix: set the stack pointer to $FF at \
                 start-up (`LDX #$FF`, `TXS`), cut the call depth and keep variables away \
                 from the bottom of the stack."
            ),
        ),
        Kind::A2600TimerWrapRead => (
            "INTIM read as the timer wraps",
            format!(
                "The instruction at {at} read INTIM in the cycle in which the timer counted \
                 past zero. That read returns $FF and leaves the timer flag set, one cycle \
                 earlier it returns $00 and one later $FE, so the value depends on exact \
                 timing. Fix: wait on bit 7 of TIMINT, or compare INTIM with a margin (it \
                 goes negative after the wrap) instead of testing the exact count."
            ),
        ),
        Kind::A2600HmoveRace => {
            let register = match d.detail {
                GuestDetail::Register(register) => register & 0x3f,
                _ => 0x24,
            };
            let register = match register {
                0x20 => "HMP0",
                0x21 => "HMP1",
                0x22 => "HMM0",
                0x23 => "HMM1",
                _ => "HMBL",
            };
            (
                "Motion value written right after HMOVE",
                format!(
                    "The game wrote {register} at {at} within 24 CPU cycles of the HMOVE \
                     at {writer}. While the pulses of an HMOVE are running, a new motion value \
                     can leave an object stuck or moved too far, and consoles differ in \
                     the details. Fix: wait at least 24 CPU cycles after HMOVE before \
                     changing any HMxx register."
                ),
            )
        }
        _ => unreachable!("Atari 2600 notice requires an Atari 2600 diagnostic"),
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

fn tdo_notice(d: &GuestDiagnostic) -> GuestNotice {
    use GuestDiagnosticKind as Kind;
    let (title, rule) = match d.kind {
        Kind::TdoCelRange => (
            "CEL fetch outside fitted RAM",
            "MADAM resolves CCB pointers in the physical RAM map. Put the complete CCB, its active next CCB, source data and loaded PLUT in fitted DRAM or VRAM.",
        ),
        Kind::TdoUnalignedWord => (
            "Unaligned ARM60 word read",
            "ARM60 reads the aligned word and rotates it right by eight bits per byte of misalignment for LDR and SWP. Align the address or assemble the value with byte reads.",
        ),
        Kind::TdoRomWrite => (
            "Write to 3DO ROM",
            "The read-only ROM aperture raises MADAM ROMW and ARM60 Data Abort. Put writable data in RAM.",
        ),
        Kind::TdoSportSerial => (
            "SPORT access during serial clocks",
            "SPORT Function 0 raises SPSC and ARM60 Data Abort while VRAM serial clocks are active. Schedule the transfer in a legal blanking interval.",
        ),
        Kind::TdoSportRange => (
            "SPORT page outside declared VRAM",
            "This SPORT transfer sets MADAM PRIV_SPORT_RANGE. Select a page within the board's declared VRAM for this function.",
        ),
        Kind::TdoDsppUnderrun => (
            "DSPP input FIFO underrun",
            "An empty EI pop repeats the last sample and latches underflow. Prime and refill the selected FIFO before consuming samples.",
        ),
        Kind::TdoDsppOverrun => (
            "DSPP output FIFO overrun",
            "Writing a full EO FIFO latches overflow. Drain it through DMA before pushing further samples.",
        ),
        Kind::TdoByteMmio => (
            "Byte write to word-only 3DO hardware",
            "MADAM raises BITE and ARM60 Data Abort on a byte store to MADAM, CLIO or SPORT. Use a word store with the register's documented bit layout.",
        ),
        Kind::TdoUserMmio => (
            "Unprivileged 3DO hardware access",
            "MADAM raises HARDU and ARM60 Data Abort for an unprivileged access to MADAM, CLIO or SPORT. Route the access through a privileged handler.",
        ),
        Kind::TdoPbusRewrite => (
            "PBUS descriptor rewritten during DMA",
            "DMA Errata #6 prohibits rewriting this channel-8 descriptor during its active frame. TopEmu applies the new descriptor to later beats. Wait for completion or cancel before reprogramming the descriptor.",
        ),
        Kind::TdoBadDecode => (
            "Access to an unclaimed 3DO address",
            "TopEmu returns the $BADA_CCE5 pattern on unclaimed reads and drops writes. Real hardware can abort accesses outside the declared RAM range. Check the address and the board's live memory configuration.",
        ),
        _ => unreachable!("3DO notice requires a 3DO diagnostic"),
    };
    let address = if d.cpu == GuestCpu::Dspp {
        format!("${:03X}", d.address)
    } else {
        format!("${:08X}", d.address)
    };
    let verb = match d.access {
        GuestAccess::Fetch => "fetch",
        GuestAccess::Read => "read",
        GuestAccess::Write => "write",
        GuestAccess::Exception => "exception",
    };
    let mut body = format!("{} {verb} at {address}.", d.cpu.name());
    if let GuestDetail::TdoCcb { ccb } = d.detail {
        let _ = write!(body, " CCB at ${ccb:08X}.");
    }
    let _ = write!(body, " {rule}");
    GuestNotice { title, body }
}

/// An English prompt that stands on its own: platform, ROM, symptom,
/// offending addresses, the hardware rule, why some emulators accept it,
/// and the fix pattern.
#[must_use]
#[allow(clippy::too_many_lines)] // Single Copy-prompt formatter across all supported system families.
pub fn prompt(d: &GuestDiagnostic, context: &PromptContext<'_>) -> String {
    if d.kind.is_gba() {
        return gba::prompt(d, context);
    }
    if d.kind.is_a5200() {
        let mut text = format!("{}\n{}", d.kind.id(), a5200_facts(d));
        if let GuestDetail::A5200 { pc: Some(pc), .. } = d.detail {
            let _ = write!(text, "\n{}", context.at(d.cpu, u32::from(pc)));
        }
        if let Some(sha1) = context.rom_sha1 {
            let _ = write!(text, "\nSHA-1 {sha1}");
        }
        return text;
    }
    if let GuestDetail::PcfxUnanswered { pc, .. } = d.detail {
        let notice = pcfx_notice(d);
        let mut text = format!(
            "I am developing a PC-FX game. TopEmu reported: {}.\nRule: {}\nReference tick: {}\n",
            notice.title,
            d.kind.id(),
            d.at,
        );
        if let Some(pc) = pc {
            let _ = writeln!(text, "V810 instruction: {}", context.at(d.cpu, pc));
        }
        let _ = write!(
            text,
            "\n{}\n\nPlease help me find where this address comes from and fix it.",
            notice.body
        );
        return text;
    }
    if d.kind == GuestDiagnosticKind::PcfxFatalException {
        let notice = pcfx_notice(d);
        return format!(
            "I am developing a PC-FX game. TopEmu reported {} at V810 address {}              (reference tick {}). {} See the NEC V810 Architecture Manual, Exceptions.              Please help me identify the exception and fix its cause.",
            notice.title,
            context.at(d.cpu, d.address),
            d.at,
            notice.body,
        );
    }
    if d.kind.is_nes() {
        return nes::prompt(d, context);
    }
    if d.kind.is_ngp() {
        return ngp::prompt(d, context);
    }
    if d.kind.is_a7800() {
        return a7800::prompt(d, context);
    }
    if d.kind.is_jag() {
        return jag::prompt(d, context);
    }
    if d.kind.is_tdo() {
        let notice = tdo_notice(d);
        let mut text = format!(
            "I am developing a 3DO game. TopEmu reported {}.\nRule: {}\nMaster tick: {}\n",
            notice.title,
            d.kind.id(),
            d.at,
        );
        if let Some(sha1) = context.rom_sha1 {
            let _ = writeln!(text, "ROM SHA-1: {sha1}");
        }
        if let GuestDetail::TdoArm { pc, value } = d.detail {
            if let Some(pc) = pc {
                let _ = writeln!(
                    text,
                    "ARM60 instruction: {}",
                    context.at(GuestCpu::Arm60, pc)
                );
            }
            let _ = writeln!(text, "Observed value: ${value:08X}");
        }
        let _ = write!(
            text,
            "\n{}\n\nPlease help me verify this observation and adjust the code if needed.",
            notice.body
        );
        return text;
    }
    if d.kind.is_lynx() {
        let notice = lynx_notice(d);
        let mut text = format!(
            "I am developing an Atari Lynx game. TopEmu reported {}.\nRule: {}\nAddress: ${:04X}\nMaster tick: {}\n",
            notice.title,
            d.kind.id(),
            d.address,
            d.at,
        );
        if let Some(sha1) = context.rom_sha1 {
            let _ = writeln!(text, "ROM SHA-1: {sha1}");
        }
        if let GuestDetail::Lynx { pc: Some(pc), .. } = d.detail {
            let _ = writeln!(
                text,
                "Last CPU instruction: {}.",
                context.at(d.cpu, u32::from(pc))
            );
        }
        let _ = write!(
            text,
            "\n{}\n\nPlease help me verify this observation and adjust the code if needed.",
            notice.body
        );
        return text;
    }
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
    if d.kind.is_a2600() {
        let mut text = String::from(
            "I am developing an Atari 2600 game and want help checking this hardware \
             issue.\n\nPlatform: Atari 2600 (VCS) cartridge.\n",
        );
        if let Some(sha1) = context.rom_sha1 {
            let _ = writeln!(text, "ROM SHA-1: {sha1}");
        }
        let notice = a2600_notice(d, &|address| context.at(GuestCpu::M6507, address));
        let _ = write!(
            text,
            "\nTopEmu observed this while running my game. {}\n\n\
             Please find the relevant code and show me how to correct it.",
            notice.body
        );
        return text;
    }
    if d.kind.is_snes() {
        let notice = snes_notice(d);
        let mut text = format!(
            "I am developing a Super NES game. TopEmu reported {}.\n",
            notice.title
        );
        if let Some(sha1) = context.rom_sha1 {
            let _ = writeln!(text, "ROM SHA-1: {sha1}");
        }
        if let Some(pc) = writer_pc(d) {
            let _ = writeln!(text, "Instruction: {}.", context.at(d.cpu, pc));
        }
        let _ = write!(
            text,
            "\n{}\n\nPlease help me verify this observation and adjust the code if needed.",
            notice.body
        );
        return text;
    }
    if d.kind.is_gb() {
        let mut text = String::from(
            "I am developing a Game Boy game and want help checking this hardware \
             issue.\n\nPlatform: Game Boy / Game Boy Color cartridge.\n",
        );
        if let Some(sha1) = context.rom_sha1 {
            let _ = writeln!(text, "ROM SHA-1: {sha1}");
        }
        let notice = gb_notice(d, &|address| context.at(GuestCpu::Sm83, address));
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
    #[test]
    fn tdo_guest_prompts_explain_the_observed_rule_and_its_context() {
        use GuestDiagnosticKind as Kind;
        let context = PromptContext {
            rom_sha1: None,
            symbol: &|cpu, _| (cpu == GuestCpu::Arm60).then(|| "start".into()),
        };
        for (kind, evidence) in [
            (Kind::TdoUnalignedWord, "rotates it right"),
            (Kind::TdoRomWrite, "ROMW"),
            (Kind::TdoSportSerial, "SPSC"),
            (Kind::TdoSportRange, "PRIV_SPORT_RANGE"),
            (Kind::TdoByteMmio, "BITE"),
            (Kind::TdoUserMmio, "HARDU"),
            (Kind::TdoPbusRewrite, "Errata #6"),
            (Kind::TdoBadDecode, "$BADA_CCE5"),
        ] {
            let mut d = diagnostic(kind, 0x0330_0570, None);
            d.cpu = GuestCpu::Arm60;
            d.detail = GuestDetail::TdoArm {
                pc: Some(0x0300_1000),
                value: 1,
            };
            assert!(notice(&d).body.contains(evidence));
            let text = prompt(&d, &context);
            assert!(text.contains(kind.id()));
            assert!(text.contains(evidence));
            assert!(text.contains("$03300570"));
            assert!(text.contains("$03001000 (start)"));
            assert!(text.contains("Observed value: $00000001"));
        }
    }

    #[test]
    fn tdo_guest_prompts_format_cel_and_dspp_evidence() {
        use GuestDiagnosticKind as Kind;

        let cel = GuestDiagnostic {
            cpu: GuestCpu::MadamCel,
            cause: None,
            detail: GuestDetail::TdoCcb { ccb: 0x0000_0200 },
            ..diagnostic(Kind::TdoCelRange, 0x0030_0000, None)
        };
        let text = prompt(&cel, &NO_CONTEXT);
        assert!(text.contains(cel.kind.id()));
        assert!(text.contains("MADAM CEL fetch at $00300000."));
        assert!(text.contains("CCB at $00000200."));
        assert!(text.contains("fitted DRAM or VRAM"));

        for (kind, address, access, location, evidence) in [
            (
                Kind::TdoDsppUnderrun,
                0x0F0,
                GuestAccess::Read,
                "DSPP read at $0F0.",
                "empty EI pop",
            ),
            (
                Kind::TdoDsppOverrun,
                0x3F0,
                GuestAccess::Write,
                "DSPP write at $3F0.",
                "full EO FIFO",
            ),
        ] {
            let dspp = GuestDiagnostic {
                cpu: GuestCpu::Dspp,
                access,
                cause: None,
                detail: GuestDetail::None,
                ..diagnostic(kind, address, None)
            };
            let text = prompt(&dspp, &NO_CONTEXT);
            assert!(text.contains(kind.id()));
            assert!(text.contains(location));
            assert!(text.contains(evidence));
        }
    }

    const A2600: [GuestDiagnosticKind; 9] = [
        GuestDiagnosticKind::A2600FieldLines,
        GuestDiagnosticKind::A2600VsyncLength,
        GuestDiagnosticKind::A2600UndrivenBits,
        GuestDiagnosticKind::A2600UninitialisedRam,
        GuestDiagnosticKind::A2600DummyBankSwitch,
        GuestDiagnosticKind::A2600Jam,
        GuestDiagnosticKind::A2600StackOverflow,
        GuestDiagnosticKind::A2600TimerWrapRead,
        GuestDiagnosticKind::A2600HmoveRace,
    ];

    #[test]
    fn every_atari_2600_kind_has_a_short_notice_and_a_prompt_with_labels() {
        let symbol = |cpu: GuestCpu, address: u32| {
            assert_eq!(cpu, GuestCpu::M6507);
            (address == 0xf123).then(|| String::from("kernel+0x4"))
        };
        for kind in A2600 {
            assert!(kind.is_a2600() && !kind.is_md(), "{kind:?}");
            let mut d = diagnostic(kind, 0xf123, Some(0xf123));
            d.cpu = GuestCpu::M6507;
            if kind == GuestDiagnosticKind::A2600HmoveRace {
                d.detail = GuestDetail::Register(0x22);
            }
            let notice = notice(&d);
            let sentences = notice.body.matches(". ").count() + 1;
            assert!((2..=4).contains(&sentences), "{kind:?}: {}", notice.body);
            assert!(notice.body.contains("Fix: ") && !notice.title.is_empty());
            // A notice has no symbols, and a 6507 address has four digits.
            assert!(notice.body.contains("$F123") || kind == GuestDiagnosticKind::A2600FieldLines);
            let text = prompt(
                &d,
                &PromptContext {
                    rom_sha1: Some("da39a3ee5e6b4b0d3255bfef95601890afd80709"),
                    symbol: &symbol,
                },
            );
            for needle in [
                "Platform: Atari 2600 (VCS) cartridge",
                "ROM SHA-1: da39a3ee5e6b4b0d3255bfef95601890afd80709",
                "Fix: ",
            ] {
                assert!(text.contains(needle), "{kind:?} lacks {needle:?}:\n{text}");
            }
            assert!(
                text.contains("$F123 (kernel+0x4)") || kind == GuestDiagnosticKind::A2600FieldLines,
                "{kind:?}:\n{text}"
            );
        }
    }

    #[test]
    fn the_field_lines_notice_says_when_an_odd_count_loses_the_colour() {
        let mut d = diagnostic(GuestDiagnosticKind::A2600FieldLines, 313, None);
        d.cpu = GuestCpu::M6507;
        d.detail = GuestDetail::FieldLines {
            lines: 313,
            previous: 312,
            pal: true,
        };
        let body = notice(&d).body;
        assert!(body.contains("313 lines after a frame of 312"), "{body}");
        assert!(body.contains("colour"), "{body}");
        d.detail = GuestDetail::FieldLines {
            lines: 263,
            previous: 0,
            pal: false,
        };
        assert!(!notice(&d).body.contains("colour"));
    }

    const GB: [GuestDiagnosticKind; 16] = [
        GuestDiagnosticKind::GbVramWriteInMode3,
        GuestDiagnosticKind::GbOamWriteInLockedMode,
        GuestDiagnosticKind::GbLcdOffOutsideVblank,
        GuestDiagnosticKind::GbDmaBusConflict,
        GuestDiagnosticKind::GbOamCorruption,
        GuestDiagnosticKind::GbHaltBug,
        GuestDiagnosticKind::GbSramDisabledAccess,
        GuestDiagnosticKind::GbSramLeftEnabled,
        GuestDiagnosticKind::GbInvalidSpeedSwitch,
        GuestDiagnosticKind::GbStopOnDmg,
        GuestDiagnosticKind::GbCgbPaletteInMode3,
        GuestDiagnosticKind::GbOpenBusRst38,
        GuestDiagnosticKind::GbIllegalOpcode,
        GuestDiagnosticKind::GbUninitialisedRam,
        GuestDiagnosticKind::GbBankOutOfRange,
        GuestDiagnosticKind::GbBadHeaderChecksum,
    ];

    #[test]
    fn every_gb_kind_has_a_short_notice_and_a_prompt_with_labels() {
        let symbol = |cpu: GuestCpu, address: u32| {
            assert_eq!(cpu, GuestCpu::Sm83);
            (address == 0x4123).then(|| String::from("draw_row+0x4"))
        };
        for kind in GB {
            assert!(
                kind.is_gb() && !kind.is_md() && !kind.is_a2600(),
                "{kind:?}"
            );
            let mut d = diagnostic(kind, 0x4123, Some(0x4123));
            d.cpu = GuestCpu::Sm83;
            let notice = notice(&d);
            let sentences = notice.body.matches(". ").count() + 1;
            assert!((2..=4).contains(&sentences), "{kind:?}: {}", notice.body);
            assert!(notice.body.contains("Fix: ") && !notice.title.is_empty());
            assert!(
                notice.body.is_ascii() && notice.title.is_ascii(),
                "{kind:?}"
            );
            assert!(notice.body.contains("$4123"), "{kind:?}: {}", notice.body);
            let text = prompt(
                &d,
                &PromptContext {
                    rom_sha1: Some("da39a3ee5e6b4b0d3255bfef95601890afd80709"),
                    symbol: &symbol,
                },
            );
            assert!(text.is_ascii(), "{kind:?}");
            for needle in [
                "Platform: Game Boy / Game Boy Color cartridge.",
                "ROM SHA-1: da39a3ee5e6b4b0d3255bfef95601890afd80709",
                "$4123 (draw_row+0x4)",
                "Fix: ",
            ] {
                assert!(text.contains(needle), "{kind:?} lacks {needle:?}:\n{text}");
            }
        }
    }
}
