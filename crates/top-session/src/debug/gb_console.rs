// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color homebrew debug console (`#835`).
//!
//! Opt-in support for the two public Game Boy homebrew debugger conventions:
//!
//! 1. **`ld b,b` (`$40`) source breakpoint**: an architecturally side-effect-free
//!    1-byte register self-load that halts execution before the instruction runs
//!    when `GbConsoleConfig::ld_bb_break` is enabled \[1]\[2].
//! 2. **`ld d,d` (`$52`) debug-message protocol** (`NO$GMB` / `BGB` convention):
//!    a 1-byte register self-load followed by a forward `jr` skipping a tagged
//!    inline or banked-pointer message block \[1]\[2]\[3].
//!
//! ## Message wire format
//!
//! Inline message (`$0000`):
//!
//! | Offset from `ld d,d` | Bytes | Meaning |
//! |---|---|---|
//! | `+0` | `$52` | `ld d,d` trigger opcode |
//! | `+1` | `$18` | `jr +N` opcode |
//! | `+2` | `N` (`$04..=$7F`) | Signed forward jump over header and payload (`N - 4` payload bytes max) |
//! | `+3..=+4` | `$64, $64` | Signature `dw $6464` (`"dd"`) |
//! | `+5..=+6` | `$00, $00` | Message type `$0000` (inline string) |
//! | `+7..+(3+N)` | `bytes` | Inline message bytes (stops at first `$00` NUL or end of `jr` span) |
//!
//! Banked pointer message (`$0001`):
//!
//! | Offset from `ld d,d` | Bytes | Meaning |
//! |---|---|---|
//! | `+0` | `$52` | `ld d,d` trigger opcode |
//! | `+1` | `$18` | `jr +N` opcode |
//! | `+2` | `N` (`$08..=$7F`) | Signed forward jump over header and pointer |
//! | `+3..=+4` | `$64, $64` | Signature `dw $6464` (`"dd"`) |
//! | `+5..=+6` | `$01, $00` | Message type `$0001` (banked pointer to NUL-terminated string) |
//! | `+7..=+8` | `addr_lo, addr_hi` | 16-bit little-endian target address |
//! | `+9..=+10` | `bank_lo, bank_hi` | 16-bit little-endian bank number |
//!
//! ## Format specifiers
//!
//! Case-insensitive `%TOKEN%` tokens inside decoded strings expand from the
//! live side-effect-free machine state at the `ld d,d` instruction start \[1]\[3]:
//!
//! - `%%`: literal `%`.
//! - 8-bit registers (2 uppercase hex digits): `%A%`, `%F%`, `%B%`, `%C%`, `%D%`, `%E%`, `%H%`, `%L%`.
//! - 16-bit registers (4 uppercase hex digits): `%AF%`, `%BC%`, `%DE%`, `%HL%`, `%SP%`, `%PC%`.
//! - `%ALLREGS%`: `AF=XXXX BC=XXXX DE=XXXX HL=XXXX SP=XXXX PC=XXXX`.
//! - Flags & CPU state (`0` or `1`): `%Z%`/`%ZF%`/`%ZERO%`, `%N%`/`%NF%`, `%HF%`, `%CY%`/`%CF%`/`%CARRY%`, `%IME%`.
//! - Active banks (uppercase hex): `%ROMBANK%`, `%SRAMBANK%`/`%XRAMBANK%`, `%WRAMBANK%`, `%VRAMBANK%`.
//! - Beam & deterministic T-cycle counters (`at.edge / 4` base 4.194304 MHz T-cycles \[4]):
//!   `%SCANLINE%`/`%LY%`, `%TOTALCLKS%`, `%LASTCLKS%`, `%ZEROCLKS%`.
//!
//! ## Numbered quirks
//!
//! 1. Both hooks are opt-in and disabled by default (`GbConsoleConfig::OFF`),
//!    preserving the zero-cost `Play` fast path (`GbSharedObserver::is_active() == false`)
//!    and leaving canonical `VID2`/`AUD1` digests and timing bit-identical when enabled.
//! 2. Bare `ld d,d` (`$52`) instructions without a valid `jr +N`, `$64 $64`,
//!    `$0000`/`$0001` header execute silently as ordinary no-ops. `CB`-prefixed
//!    `$40` (`BIT 0, B`) and `$52` (`BIT 2, D`) never trigger homebrew hooks.
//! 3. Inline (`$0000`) messages stop at either the first `$00` byte or the end
//!    of the `jr +N` span (`N - 4 <= 123` bytes), supporting both NUL-terminated
//!    (`GBDK-2020`) and length-delimited (`RGBDS`) macros.
//! 4. Pointer (`$0001`) messages read side-effect-free through `gb_peek_banked`
//!    without changing MBC/VBK/SVBK registers. Reads stay within the addressed
//!    bank window (ROM0 `$0000..=$3FFF`, ROMX `$4000..=$7FFF`, VRAM `$8000..=$9FFF`,
//!    SRAM `$A000..=$BFFF`, WRAM0 `$C000..=$CFFF`, WRAMX `$D000..=$DFFF`, HRAM
//!    `$FF80..=$FFFE`); an unbanked WRAM0 pointer (`bank == 0`) may continue
//!    into active WRAMX up to `$DFFF`. Out-of-range banks stop cleanly.
//! 5. Raw pointer strings and expanded message text are bounded at
//!    [`MAX_MESSAGE_BYTES`] (`4096` bytes); overflow appends
//!    `" … [message truncated]"`. Bytes decode lossily as UTF-8, split at LF
//!    (stripping trailing CR), and retain at most [`MAX_LINES`] (`4096`) lines
//!    with a saturating `dropped` counter. A message whose expanded text is empty
//!    (such as a standalone `"%ZEROCLKS%"` clock reset) emits no console line.
//!
//! ## Known unknowns
//!
//! Full arbitrary `BGB` arithmetic expressions and conditional ternaries
//! (`%expr%true;false;`) inside debug strings are outside this fixed-specifier
//! subset; unrecognized `%...%` sequences are preserved verbatim.
//!
//! ## References
//!
//! 1. `BGB` public manual, "Debug messages" and "Expressions":
//!    <https://bgb.bircd.org/manual.html>
//! 2. `GBDev` wiki / `RGBDS` public debug-message macro conventions:
//!    <https://gbdev.gg8.se/wiki/articles/Debug_Messages>
//! 3. `GBDK-2020` public `<gb/emu_debug.h>` documentation:
//!    <https://gbdk.org/docs/api/emu__debug_8h.html>
//! 4. `crates/top-time/src/lib.rs:832` (`GbTimebase::T_CYCLE = 4`).
//! 5. `crates/top-core/src/gb/debug.rs` (`GbSharedObserver`, `gb_peek_banked`).

use alloc::{collections::VecDeque, format, string::String, vec::Vec};

use top_core::{
    System, Time,
    gb::{CartInspect, Gb, GbBankedAddress, GbDebugExt, GbExt, GbHomebrewHooks, GbMemoryRegion},
};
use top_host_api::{ConsoleLine, ConsoleView, GbConsoleConfig};

/// `StopDetail::Event::kind` tag reported for opt-in `ld b,b` (`$40`) stops.
pub const GB_LD_BB_EVENT_KIND: u16 = 0x0040;
/// `StopDetail::Event::claim` text reported for opt-in `ld b,b` (`$40`) stops.
pub const GB_LD_BB_CLAIM: &str = "ld b,b";

/// Maximum retained console lines before evicting the oldest entries.
pub(crate) const MAX_LINES: usize = 4_096;
/// Maximum raw or formatted bytes per `ld d,d` debug message.
pub(crate) const MAX_MESSAGE_BYTES: usize = 4_096;
/// `DomainId::Gb` ticks per base 4.194304 MHz T-cycle (`GbTimebase::T_CYCLE`).
const TICKS_PER_T_CYCLE: u64 = 4;

/// Session-side Game Boy homebrew debug console state and bounded line log.
#[derive(Default)]
pub(crate) struct GbConsole {
    config: GbConsoleConfig,
    lines: VecDeque<ConsoleLine>,
    dropped: u64,
    zero_clks: u64,
}

impl GbConsole {
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            config: GbConsoleConfig::OFF,
            lines: VecDeque::new(),
            dropped: 0,
            zero_clks: 0,
        }
    }

    #[must_use]
    pub(crate) const fn config(&self) -> GbConsoleConfig {
        self.config
    }

    #[must_use]
    pub(crate) const fn is_enabled(&self) -> bool {
        self.config.any()
    }

    #[must_use]
    pub(crate) const fn hooks(&self) -> GbHomebrewHooks {
        let mut hooks = GbHomebrewHooks::NONE;
        if self.config.ld_bb_break {
            hooks = hooks.union(GbHomebrewHooks::LD_BB_BREAK);
        }
        if self.config.ld_dd_messages {
            hooks = hooks.union(GbHomebrewHooks::LD_DD_MESSAGE);
        }
        hooks
    }

    pub(crate) fn set_config(&mut self, config: GbConsoleConfig) {
        self.config = config;
        if !config.any() {
            self.new_history();
        }
    }

    pub(crate) fn clear(&mut self) {
        self.lines.clear();
        self.dropped = 0;
    }

    pub(crate) fn new_history(&mut self) {
        self.lines.clear();
        self.dropped = 0;
        self.zero_clks = 0;
    }

    pub(crate) fn detach(&mut self) {
        self.config = GbConsoleConfig::OFF;
        self.new_history();
    }

    #[must_use]
    pub(crate) fn view(&self) -> ConsoleView {
        ConsoleView {
            enabled: self.config.any(),
            lines: self.lines.iter().cloned().collect(),
            dropped: self.dropped,
        }
    }

    pub(crate) fn push_line(&mut self, at: Time, text: &str) {
        if self.lines.len() == MAX_LINES {
            self.lines.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.lines.push_back(ConsoleLine {
            at,
            text: text.into(),
        });
    }

    /// Decode and log one structured `ld d,d` (`$52`) message at `banked`
    /// without mutating emulation state or active bank registers.
    pub(crate) fn handle_ld_dd(&mut self, system: &System<Gb>, at: Time, banked: GbBankedAddress) {
        if !self.config.ld_dd_messages {
            return;
        }
        let Some((raw, raw_truncated)) = decode_ld_dd_payload(system, banked) else {
            return;
        };
        if raw.is_empty() && !raw_truncated {
            return;
        }
        let template = String::from_utf8_lossy(&raw);
        let (formatted, expanded_truncated) =
            expand_format(&template, system, at, &mut self.zero_clks);
        let truncated = raw_truncated || expanded_truncated;
        if formatted.is_empty() && !truncated {
            return;
        }
        let mut lines = formatted.split_terminator('\n').peekable();
        if lines.peek().is_none() && truncated {
            self.push_line(at, " … [message truncated]");
            return;
        }
        while let Some(line) = lines.next() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if truncated && lines.peek().is_none() {
                self.push_line(at, &format!("{line} … [message truncated]"));
            } else {
                self.push_line(at, line);
            }
        }
    }
}

fn decode_ld_dd_payload(system: &System<Gb>, banked: GbBankedAddress) -> Option<(Vec<u8>, bool)> {
    if peek_code_byte(system, banked, 0)? != 0x52 {
        return None;
    }
    if peek_code_byte(system, banked, 1)? != 0x18 {
        return None;
    }
    let disp = peek_code_byte(system, banked, 2)?;
    if !(0x04..=0x7f).contains(&disp) {
        return None;
    }
    if peek_code_byte(system, banked, 3)? != 0x64 || peek_code_byte(system, banked, 4)? != 0x64 {
        return None;
    }
    let msg_type = u16::from_le_bytes([
        peek_code_byte(system, banked, 5)?,
        peek_code_byte(system, banked, 6)?,
    ]);
    match msg_type {
        0x0000 => {
            let max_len = usize::from(disp - 4);
            let mut raw = Vec::with_capacity(max_len);
            for offset in 0..u16::from(disp - 4) {
                let Some(byte) = peek_code_byte(system, banked, 7 + offset) else {
                    break;
                };
                if byte == 0 {
                    break;
                }
                raw.push(byte);
            }
            Some((raw, false))
        }
        0x0001 => {
            if disp < 0x08 {
                return None;
            }
            let ptr_addr = u16::from_le_bytes([
                peek_code_byte(system, banked, 7)?,
                peek_code_byte(system, banked, 8)?,
            ]);
            let ptr_bank = u16::from_le_bytes([
                peek_code_byte(system, banked, 9)?,
                peek_code_byte(system, banked, 10)?,
            ]);
            Some(read_banked_cstring(system, ptr_addr, ptr_bank))
        }
        _ => None,
    }
}

fn peek_code_byte(system: &System<Gb>, banked: GbBankedAddress, offset: u16) -> Option<u8> {
    let addr = banked.addr.checked_add(offset)?;
    match banked.region {
        GbMemoryRegion::Boot => {
            if system.gb_banked_address(addr).region == GbMemoryRegion::Boot {
                system.gb_peek_banked(GbMemoryRegion::Boot, 0, addr)
            } else if addr <= 0x3fff {
                system.gb_peek_banked(GbMemoryRegion::Rom0, 0, addr)
            } else {
                None
            }
        }
        GbMemoryRegion::Rom0 => (addr <= 0x3fff)
            .then(|| system.gb_peek_banked(GbMemoryRegion::Rom0, banked.bank, addr))
            .flatten(),
        GbMemoryRegion::RomX => (0x4000..=0x7fff)
            .contains(&addr)
            .then(|| system.gb_peek_banked(GbMemoryRegion::RomX, banked.bank, addr))
            .flatten(),
        GbMemoryRegion::Vram => (0x8000..=0x9fff)
            .contains(&addr)
            .then(|| system.gb_peek_banked(GbMemoryRegion::Vram, banked.bank, addr))
            .flatten(),
        GbMemoryRegion::Sram => (0xa000..=0xbfff)
            .contains(&addr)
            .then(|| system.gb_peek_banked(GbMemoryRegion::Sram, banked.bank, addr))
            .flatten(),
        GbMemoryRegion::Wram0 => match addr {
            0xc000..=0xcfff => system.gb_peek_banked(GbMemoryRegion::Wram0, 0, addr),
            0xd000..=0xdfff => Some(system.gb_peek(addr)),
            _ => None,
        },
        GbMemoryRegion::WramX => (0xd000..=0xdfff)
            .contains(&addr)
            .then(|| system.gb_peek_banked(GbMemoryRegion::WramX, banked.bank, addr))
            .flatten(),
        GbMemoryRegion::Hram => (0xff80..=0xfffe)
            .contains(&addr)
            .then(|| system.gb_peek_banked(GbMemoryRegion::Hram, 0, addr))
            .flatten(),
        GbMemoryRegion::Oam | GbMemoryRegion::Unused | GbMemoryRegion::Io | GbMemoryRegion::Ie => {
            Some(system.gb_peek(addr))
        }
    }
}

fn read_banked_cstring(system: &System<Gb>, start_addr: u16, bank: u16) -> (Vec<u8>, bool) {
    let mut raw = Vec::new();
    let mut cursor = start_addr;
    while raw.len() < MAX_MESSAGE_BYTES {
        let Some(byte) = peek_pointer_byte(system, start_addr, bank, cursor) else {
            return (raw, false);
        };
        if byte == 0 {
            return (raw, false);
        }
        raw.push(byte);
        let Some(next) = cursor.checked_add(1) else {
            return (raw, false);
        };
        cursor = next;
    }
    let truncated = peek_pointer_byte(system, start_addr, bank, cursor).is_some_and(|b| b != 0);
    (raw, truncated)
}

fn peek_pointer_byte(system: &System<Gb>, start_addr: u16, bank: u16, addr: u16) -> Option<u8> {
    match start_addr {
        0x0000..=0x3fff => {
            if addr > 0x3fff {
                return None;
            }
            if bank == 0 && system.gb_banked_address(addr).region == GbMemoryRegion::Boot {
                system.gb_peek_banked(GbMemoryRegion::Boot, 0, addr)
            } else {
                system.gb_peek_banked(GbMemoryRegion::Rom0, bank, addr)
            }
        }
        0x4000..=0x7fff => (0x4000..=0x7fff)
            .contains(&addr)
            .then(|| system.gb_peek_banked(GbMemoryRegion::RomX, bank, addr))
            .flatten(),
        0x8000..=0x9fff => (0x8000..=0x9fff)
            .contains(&addr)
            .then(|| system.gb_peek_banked(GbMemoryRegion::Vram, bank, addr))
            .flatten(),
        0xa000..=0xbfff => (0xa000..=0xbfff)
            .contains(&addr)
            .then(|| system.gb_peek_banked(GbMemoryRegion::Sram, bank, addr))
            .flatten(),
        0xc000..=0xcfff => {
            if bank != 0 {
                return None;
            }
            match addr {
                0xc000..=0xcfff => system.gb_peek_banked(GbMemoryRegion::Wram0, 0, addr),
                0xd000..=0xdfff => Some(system.gb_peek(addr)),
                _ => None,
            }
        }
        0xd000..=0xdfff => {
            if !(0xd000..=0xdfff).contains(&addr) {
                return None;
            }
            if bank == 0 {
                Some(system.gb_peek(addr))
            } else {
                system.gb_peek_banked(GbMemoryRegion::WramX, bank, addr)
            }
        }
        0xff80..=0xfffe => (0xff80..=0xfffe)
            .contains(&addr)
            .then(|| system.gb_peek_banked(GbMemoryRegion::Hram, 0, addr))
            .flatten(),
        _ => Some(system.gb_peek(addr)),
    }
}

fn expand_format(
    template: &str,
    system: &System<Gb>,
    at: Time,
    zero_clks: &mut u64,
) -> (String, bool) {
    let mut out = String::new();
    let mut pos = 0;
    let mut truncated = false;
    while pos < template.len() {
        let rest = &template[pos..];
        let Some(rel_pct) = rest.find('%') else {
            truncated |= push_bounded(&mut out, rest);
            break;
        };
        let pct = pos + rel_pct;
        if rel_pct != 0 {
            truncated |= push_bounded(&mut out, &template[pos..pct]);
        }
        let after_pct = pct + 1;
        if after_pct >= template.len() {
            truncated |= push_bounded(&mut out, "%");
            break;
        }
        if template.as_bytes()[after_pct] == b'%' {
            truncated |= push_bounded(&mut out, "%");
            pos = after_pct + 1;
            continue;
        }
        let Some(rel_end) = template[after_pct..].find('%') else {
            truncated |= push_bounded(&mut out, &template[pct..]);
            break;
        };
        let end = after_pct + rel_end;
        let token = &template[after_pct..end];
        if let Some(expanded) = resolve_specifier(token, system, at, zero_clks) {
            truncated |= push_bounded(&mut out, &expanded);
            pos = end + 1;
        } else {
            truncated |= push_bounded(&mut out, "%");
            pos = after_pct;
        }
    }
    (out, truncated)
}

fn resolve_specifier(
    token: &str,
    system: &System<Gb>,
    at: Time,
    zero_clks: &mut u64,
) -> Option<String> {
    if token.is_empty() || token.len() > 16 || !token.is_ascii() {
        return None;
    }
    let mut upper = [0u8; 16];
    for (dst, &src) in upper.iter_mut().zip(token.as_bytes()) {
        *dst = src.to_ascii_uppercase();
    }
    let key = core::str::from_utf8(&upper[..token.len()]).ok()?;
    let regs = system.gb_registers();
    let total_clks = at.edge / TICKS_PER_T_CYCLE;
    let value = match key {
        "A" => format!("{:02X}", regs.a),
        "F" => format!("{:02X}", regs.f),
        "B" => format!("{:02X}", regs.b),
        "C" => format!("{:02X}", regs.c),
        "D" => format!("{:02X}", regs.d),
        "E" => format!("{:02X}", regs.e),
        "H" => format!("{:02X}", regs.h),
        "L" => format!("{:02X}", regs.l),
        "AF" => format!("{:04X}", u16::from_be_bytes([regs.a, regs.f])),
        "BC" => format!("{:04X}", u16::from_be_bytes([regs.b, regs.c])),
        "DE" => format!("{:04X}", u16::from_be_bytes([regs.d, regs.e])),
        "HL" => format!("{:04X}", u16::from_be_bytes([regs.h, regs.l])),
        "SP" => format!("{:04X}", regs.sp),
        "PC" => format!("{:04X}", regs.pc),
        "ALLREGS" => {
            let af = u16::from_be_bytes([regs.a, regs.f]);
            let bc = u16::from_be_bytes([regs.b, regs.c]);
            let de = u16::from_be_bytes([regs.d, regs.e]);
            let hl = u16::from_be_bytes([regs.h, regs.l]);
            let sp = regs.sp;
            let pc = regs.pc;
            format!("AF={af:04X} BC={bc:04X} DE={de:04X} HL={hl:04X} SP={sp:04X} PC={pc:04X}")
        }
        "Z" | "ZF" | "ZERO" => format!("{}", u8::from((regs.f & 0x80) != 0)),
        "N" | "NF" => format!("{}", u8::from((regs.f & 0x40) != 0)),
        "HF" => format!("{}", u8::from((regs.f & 0x20) != 0)),
        "CY" | "CF" | "CARRY" => format!("{}", u8::from((regs.f & 0x10) != 0)),
        "IME" => format!("{}", u8::from(system.gb_ime())),
        "ROMBANK" => format!("{:02X}", system.gb_cart().active_rom_banks()[1]),
        "SRAMBANK" | "XRAMBANK" => {
            format!("{:02X}", system.gb_cart().active_ram_bank().unwrap_or(0))
        }
        "WRAMBANK" => {
            let bank = if system.gb_profile().is_color() {
                system.gb_board().effective_wram_bank()
            } else {
                1
            };
            format!("{bank:02X}")
        }
        "VRAMBANK" => {
            let bank = if system.gb_profile().is_color() {
                system.gb_ppu().cgb.vbk & 1
            } else {
                0
            };
            format!("{bank:02X}")
        }
        "SCANLINE" | "LY" => format!("{}", system.gb_beam().line),
        "TOTALCLKS" => format!("{total_clks}"),
        "LASTCLKS" => format!("{}", total_clks.saturating_sub(*zero_clks)),
        "ZEROCLKS" => {
            *zero_clks = total_clks;
            String::new()
        }
        _ => return None,
    };
    Some(value)
}

fn push_bounded(out: &mut String, piece: &str) -> bool {
    let remaining = MAX_MESSAGE_BYTES.saturating_sub(out.len());
    if piece.len() <= remaining {
        out.push_str(piece);
        return false;
    }
    let mut take = remaining;
    while take > 0 && !piece.is_char_boundary(take) {
        take -= 1;
    }
    out.push_str(&piece[..take]);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hooks_reflect_opt_in_config_and_disable_clears_history() {
        let mut console = GbConsole::new();
        assert!(!console.is_enabled());
        assert_eq!(console.hooks(), GbHomebrewHooks::NONE);

        console.set_config(GbConsoleConfig {
            ld_bb_break: true,
            ld_dd_messages: false,
        });
        assert!(console.is_enabled());
        assert_eq!(console.hooks(), GbHomebrewHooks::LD_BB_BREAK);

        console.set_config(GbConsoleConfig {
            ld_bb_break: false,
            ld_dd_messages: true,
        });
        assert_eq!(console.hooks(), GbHomebrewHooks::LD_DD_MESSAGE);
        console.push_line(Time::gb(16), "hello");
        assert_eq!(console.view().lines.len(), 1);

        console.set_config(GbConsoleConfig::ALL);
        assert_eq!(
            console.hooks(),
            GbHomebrewHooks::LD_BB_BREAK.union(GbHomebrewHooks::LD_DD_MESSAGE)
        );
        assert_eq!(console.view().lines.len(), 1);

        console.set_config(GbConsoleConfig::OFF);
        assert!(!console.is_enabled());
        assert_eq!(console.hooks(), GbHomebrewHooks::NONE);
        assert!(console.view().lines.is_empty());
    }

    #[test]
    fn bounded_log_evicts_oldest_lines_and_counts_dropped() {
        let mut console = GbConsole::new();
        console.set_config(GbConsoleConfig::ALL);
        for idx in 0..(MAX_LINES + 5) {
            let edge = u64::try_from(idx).unwrap_or(u64::MAX);
            console.push_line(Time::gb(edge), "msg");
        }
        let view = console.view();
        assert_eq!(view.dropped, 5);
        assert_eq!(view.lines.len(), MAX_LINES);
        assert_eq!(view.lines[0].at, Time::gb(5));
        assert_eq!(
            view.lines[MAX_LINES - 1].at,
            Time::gb(u64::try_from(MAX_LINES + 4).unwrap_or(u64::MAX))
        );
        console.clear();
        let cleared = console.view();
        assert!(cleared.enabled);
        assert!(cleared.lines.is_empty());
        assert_eq!(cleared.dropped, 0);
    }

    #[test]
    fn push_bounded_respects_utf8_char_boundaries() {
        let mut out = "a".repeat(MAX_MESSAGE_BYTES - 1);
        assert!(push_bounded(&mut out, "é"));
        assert_eq!(out.len(), MAX_MESSAGE_BYTES - 1);
        assert!(out.is_char_boundary(out.len()));
    }
}
