// SPDX-License-Identifier: MPL-2.0
//! W1 public replacement's CPU/coprocessor boundary.
//! Paprium replacement boundary is specified in the `crate::mapper` module header (§Pier Solar and Paprium).
//! Paprium replacement boundary is specified in the `crate::mapper` module header (§Pier Solar and Paprium).
//! Paprium replacement boundary is specified in the `crate::mapper` module header (§Pier Solar and Paprium).

use top_state::{MemBlock, MemClass, MemId, pod_struct};

use crate::Beat;

const SHARED_LEN: usize = 0x2000;
const SDRAM_END: u32 = 0x1_0000;
const COMMAND: u32 = 0x1fea;
const STATUS_LOW: usize = 0x1fe5;
const STATUS_HIGH: usize = 0x1fe6;

#[derive(Clone, Copy)]
pub(crate) struct Paprium {
    pointer: u32,
    overlay: bool,
    pending: Option<u16>,
    servicing: Option<u16>,
}

pod_struct!(Paprium { 1 => pointer: u32, 2 => overlay: bool, 3 => pending: Option<u16>,
    4 => servicing: Option<u16> });

impl Paprium {
    pub(crate) const fn reset() -> Self {
        Self {
            pointer: 0,
            overlay: false,
            pending: None,
            servicing: None,
        }
    }

    pub(crate) fn valid(self) -> bool {
        self.pending != Some(0)
            && self.servicing != Some(0)
            && !(self.pending.is_some() && self.servicing.is_some())
    }

    pub(crate) fn set_pointer(&mut self, address: u32) {
        self.pointer = address;
    }

    pub(crate) fn selects_sdram(self, addr: u32) -> bool {
        self.overlay && (0x2000..SDRAM_END).contains(&addr)
    }

    pub(crate) fn read(
        self,
        addr: u32,
        mem: &Memory,
        flash: impl FnOnce() -> Option<u8>,
    ) -> Option<u8> {
        if addr < 0x2000 {
            return mem.shared.get(addr as usize);
        }
        if self.selects_sdram(addr) {
            let index = self.pointer.wrapping_add(addr & 1);
            return mem.sdram.get(index as usize);
        }
        flash()
    }

    pub(crate) fn read_effect(&mut self, addr: u32) {
        if self.selects_sdram(addr) {
            self.pointer = self.pointer.wrapping_add(2);
        }
    }

    pub(crate) fn write(&mut self, beat: Beat, cpu: bool, mem: &mut Memory) {
        if beat.addr >= 0x2000 {
            return;
        }
        let _ = mem
            .shared
            .set_lane((beat.addr / 2) as usize, beat.data, beat.high(), beat.low());
        if cpu && beat.addr == COMMAND && beat.word() && beat.data != 0 && self.servicing.is_none()
        {
            self.pending = Some(beat.data);
        }
    }

    pub(crate) fn take_command(&mut self, mem: &mut Memory) -> Option<u16> {
        let command = self.pending.take()?;
        self.servicing = Some(command);
        mem.set_busy(true);
        Some(command)
    }

    pub(crate) fn complete(&mut self, response: u16, mem: &mut Memory) -> bool {
        let Some(command) = self.servicing.take() else {
            return false;
        };
        match command.to_be_bytes()[0] {
            0x81 => self.overlay = true,
            0x84 => self.overlay = false,
            _ => {}
        }
        let response = if command == 0x00aa { 0x00ff } else { response };
        let _ = mem.shared.set16(COMMAND as usize, response);
        mem.set_busy(false);
        true
    }
}

pub(crate) struct Memory {
    pub(crate) shared: MemBlock,
    pub(crate) sdram: MemBlock,
}

impl Memory {
    pub(crate) fn new(path: [u8; 4], rom: &[u8], sdram_bytes: u32) -> Self {
        let mut mem = Self {
            shared: MemBlock::new(MemId { path, key: 5 }, MemClass::Volatile, SHARED_LEN),
            sdram: MemBlock::new(
                MemId { path, key: 6 },
                MemClass::Volatile,
                sdram_bytes as usize,
            ),
        };
        mem.seed_shared(rom);
        mem
    }

    pub(crate) fn seed_shared(&mut self, rom: &[u8]) {
        let len = rom.len().min(SHARED_LEN);
        let _ = self.shared.write(0, &rom[..len]);
        let _ = self.shared.fill(len, SHARED_LEN - len, 0);
    }

    fn set_busy(&mut self, busy: bool) {
        for (index, mask) in [(STATUS_LOW, 0x04), (STATUS_HIGH, 0x40)] {
            let value = self.shared.get(index).unwrap_or(0);
            let _ = self
                .shared
                .set(index, (value & !mask) | if busy { mask } else { 0 });
        }
    }
}
