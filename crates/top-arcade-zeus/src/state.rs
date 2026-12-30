// SPDX-License-Identifier: MPL-2.0
//! Private positional checkpoint. The Arcade adapter owns public identity
//! and chunk registration in the next wave. Immutable inputs stay outside.
use crate::{Board, board::Clocks, bus::Latches, zeus1::VideoState};
use alloc::vec::Vec;
use top_adsp21xx::Adsp21xx;
use top_dcs::DcsBoard;
use top_pic16c5x::Pic16c5x;
use top_state::{MemBlock, Pod, Put, StateError, Stateful};
use top_tms320c3x::Tms320c3x;

#[derive(Clone, Copy, Pod)]
struct Scalars {
    #[id(1)]
    identity: [u64; 4],
    #[id(2)]
    phase: Clocks,
    #[id(3)]
    latches: Latches,
    #[id(4)]
    cpu: top_tms320c3x::Scalars,
    #[id(5)]
    video: VideoState,
    #[id(6)]
    dsp: top_adsp21xx::State,
    #[id(7)]
    sound: top_dcs::State,
    #[id(8)]
    first: Option<i16>,
    #[id(9)]
    pic: top_pic16c5x::State,
}

struct Buffer(Vec<u8>);
impl Put for Buffer {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

impl Board {
    fn scalars(&self) -> Scalars {
        let mut dsp = top_adsp21xx::State::power_on();
        let mut sound = top_dcs::State::power_on();
        self.bus.sound.cpu.save_scalars(&mut dsp);
        self.bus.sound.dcs.save_scalars(&mut sound);
        Scalars {
            identity: self.identity,
            phase: self.phase,
            latches: self.bus.latches,
            cpu: self.cpu.scalars(),
            video: self.bus.video.s,
            dsp,
            sound,
            first: self.bus.sound.first,
            pic: *self.bus.pic.state(),
        }
    }

    fn blocks(&self, mut visit: impl FnMut(&MemBlock)) {
        visit(&self.bus.ram);
        visit(&self.bus.fast);
        visit(&self.bus.cmos);
        for bank in &self.bus.video.wave.banks {
            visit(bank);
        }
        self.bus.sound.cpu.blocks(&mut visit);
        self.bus.sound.dcs.blocks(visit);
    }

    fn block_bytes(&self) -> usize {
        let mut total = 0;
        self.blocks(|block| total += block.len());
        total
    }

    #[must_use]
    pub fn checkpoint(&self) -> Vec<u8> {
        let mut bytes = Buffer(Vec::with_capacity(Scalars::WIRE_LEN + self.block_bytes()));
        self.scalars().put(&mut bytes);
        self.blocks(|block| bytes.put(block.bytes()));
        bytes.0
    }

    /// # Errors
    /// Rejects a different attachment, length or invalid continuation
    /// before writing any live scalar or memory block.
    pub fn restore(&mut self, mut bytes: &[u8]) -> Result<(), StateError> {
        let mut cut = self.scalars();
        cut.get(&mut bytes)?;
        if cut.identity != self.identity {
            return Err(StateError::Identity);
        }
        if bytes.len() != self.block_bytes() {
            return Err(StateError::Layout);
        }
        let timeout = self.bus.config.watchdog_ticks;
        if !cut.phase.valid()
            || !cut.video.valid()
            || (timeout != 0 && cut.latches.elapsed >= timeout)
        {
            return Err(StateError::InvalidScalar);
        }
        Tms320c3x::validate(&cut.cpu, self.cpu.config())?;
        Adsp21xx::validate(&cut.dsp, self.bus.sound.cpu.config())?;
        DcsBoard::validate(&cut.sound, self.bus.sound.dcs.config())?;
        Pic16c5x::validate(&cut.pic, self.bus.pic.config())?;
        self.phase = cut.phase;
        self.bus.latches = cut.latches;
        self.cpu.load_scalars(&cut.cpu);
        self.bus.video.s = cut.video;
        self.bus.sound.cpu.load_scalars(&cut.dsp);
        self.bus.sound.dcs.load_scalars(&cut.sound);
        self.bus.sound.first = cut.first;
        self.bus.pic.load_scalars(&cut.pic);
        let mut load = |block: &mut MemBlock| {
            let (data, tail) = bytes.split_at(block.len());
            let ok = block.write(0, data);
            debug_assert!(ok);
            bytes = tail;
        };
        load(&mut self.bus.ram);
        load(&mut self.bus.fast);
        load(&mut self.bus.cmos);
        for bank in &mut self.bus.video.wave.banks {
            load(bank);
        }
        self.bus.sound.cpu.blocks_mut(&mut load);
        self.bus.sound.dcs.blocks_mut(load);
        Ok(())
    }
}
