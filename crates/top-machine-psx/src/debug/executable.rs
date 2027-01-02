// SPDX-License-Identifier: MPL-2.0
//! PlayStation homebrew executables at a debugger cut (X8).
//!
//! # Used in
//!
//! All retail boards with 2 MiB of main RAM.
//!
//! # Overview
//!
//! A debugger can replace a program in a paused, firmware-backed machine.
//! The next run uses the ordinary CPU and device clocks. A program needing
//! kernel services should be loaded after the firmware has installed them.
//! There is no hook on a BIOS call, disc read or reset.
//!
//! # Register / file map
//!
//! Offsets in the 2048-byte `PS-X EXE` header, little-endian words \[1].
//!
//! | Offset | Meaning |
//! |---|---|
//! | 00h | Eight-byte signature |
//! | 10h, 14h | Entry PC and GP (r28) |
//! | 18h, 1Ch | Destination and byte count of the payload at 800h |
//! | 28h, 2Ch | Start and byte count of zero-initialized storage (BSS) |
//! | 30h, 34h | Stack base and offset for SP and FP (r29 and r30) |
//!
//! # Behaviour and quirks
//!
//! 1. The payload is one contiguous, sector-sized multiple, including any
//!    initialized data. There is no relocation. A zero BSS count disables
//!    clearing. A zero stack base preserves both registers, otherwise use
//!    base plus offset. Community documentation, single-source \[1].
//! 2. Check the current RAM banks before folding mirrors. Each word-aligned
//!    range must fit one physical copy. The entry may use another alias of
//!    the payload. Keep its original segment for the CPU's cache policy.
//!    High confidence for the board and fetch model \[2]\[3].
//! 3. Debugger policy requires a complete file, an entry word outside BSS,
//!    and room for the first stack push if a stack was requested. BSS can
//!    overlap zero padding. Validate all of this before any tracked write.
//! 4. Settle the interrupted program's delayed load, discard any pending
//!    branch and invalidate cached code before entry. Leave the other
//!    registers and devices alone. This is a debugger edit \[3]\[4], with
//!    no simulated caller, return address or arguments.
//!
//! # References
//!
//! 1. psx-spx, "CDROM File Playstation EXE and SYSTEM.CNF",
//!    <https://psx-spx.consoledev.net/cdromfileformats/#filenameexe-general-purpose-executable>.
//! 2. `top-psx/src/map.rs:159-188,229-239`, `memctl.rs:344-367`,
//!    `top-psx/src/board.rs`, `ram_offset` and `locate`.
//! 3. `top-r3000/src/cpu.rs:239-258,288-297,454-488`, instruction pipeline and fetch.
//! 4. `top-core/src/access.rs:146-179`, `top-state/src/memory.rs:159-182`.

use core::ops::Range;

use top_psx::{Access, Region, decode, map::RAM_LEN, translate};
use top_r3000::cop0::{SR_ISC, SR_KUC};
use top_state::StateError;

use crate::Machine;

const SECTOR: usize = 0x800;

struct Image<'a> {
    payload: &'a [u8],
    destination: Range<usize>,
    bss: Range<usize>,
    pc: u32,
    gp: u32,
    stack: Option<u32>,
}

impl<'a> Image<'a> {
    fn parse(machine: &Machine, file: &'a [u8]) -> Option<Self> {
        let (header, payload) = file.split_at_checked(SECTOR)?;
        let word = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
        if !header.starts_with(b"PS-X EXE")
            || payload.is_empty()
            || payload.len() % SECTOR != 0
            || payload.len() != word(0x1c) as usize
        {
            return None;
        }

        let status = machine.cpu.cop0(12)?;
        let limit = machine.board.memory_control().ram_banks().end();
        let ram = |address: u32, length: u32| {
            let Access::Bus { physical, .. } = translate(address) else {
                return None;
            };
            let Region::Ram(start) = decode(physical) else {
                return None;
            };
            let end = start.checked_add(length)?;
            (address.trailing_zeros() >= 2
                && length.trailing_zeros() >= 2
                && end <= RAM_LEN
                && physical.checked_add(length)? <= limit
                && (status & SR_KUC == 0 || address < 0x8000_0000))
                .then_some(start as usize..end as usize)
        };
        let destination = ram(word(0x18), word(0x1c))?;
        let pc = word(0x10);
        let entry = ram(pc, 4)?.start;
        let bss = match word(0x2c) {
            0 => 0..0,
            length => ram(word(0x28), length)?,
        };
        if status & SR_ISC != 0 || !destination.contains(&entry) || bss.contains(&entry) {
            return None;
        }
        let mut overlap = destination.start.max(bss.start)..destination.end.min(bss.end);
        if overlap.any(|at| payload[at - destination.start] != 0) {
            return None;
        }
        let stack = match word(0x30) {
            0 => None,
            base => {
                let sp = base.checked_add(word(0x34))?;
                ram(sp.checked_sub(4)?, 4)?;
                Some(sp)
            }
        };
        Some(Self {
            payload,
            destination,
            bss,
            pc,
            gp: word(0x14),
            stack,
        })
    }
}

impl Machine {
    pub(crate) fn load_executable(&mut self, file: &[u8]) -> Result<bool, StateError> {
        let image = Image::parse(self, file).ok_or(StateError::InvalidScalar)?;
        let ram = &mut self.board.ram;
        let copy = &ram.bytes()[image.destination.clone()] != image.payload;
        let clear = ram.bytes()[image.bss.clone()].iter().any(|&byte| byte != 0);
        if copy {
            assert!(ram.write(image.destination.start, image.payload));
        }
        if clear {
            assert!(ram.fill(image.bss.start, image.bss.len(), 0));
        }
        let before = *self.cpu.snapshot();
        self.cpu.start_program(image.pc);
        self.cpu.set_register(28, image.gp);
        if let Some(sp) = image.stack {
            self.cpu.set_register(29, sp);
            self.cpu.set_register(30, sp);
        }
        Ok(copy || clear || self.cpu.snapshot() != &before)
    }
}
