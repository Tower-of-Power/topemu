// SPDX-License-Identifier: MPL-2.0
//! Opaque in-process cuts for board bring-up. Chip scalars use their
//! `top_state` codecs. Immutable attachments are shared, never encoded.
//! There is no Arcade file chunk or global identity assignment here.

use crate::{Board, Disk, Inputs, Profile, ide::Task, sound::PERIOD, video::Video};
use alloc::{boxed::Box, sync::Arc, vec::Vec};
use top_audio::StereoBox;
use top_state::{MemId, Put, StateError, Stateful};

struct Wire(Vec<u8>);

impl Put for Wire {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

struct Chip {
    scalars: Wire,
    blocks: Vec<(MemId, Box<[u8]>)>,
}

impl Chip {
    fn capture<S: Stateful>(chip: &S, seed: &mut S::Scalars) -> Self {
        chip.save_scalars(seed);
        Self::from_scalars(chip, seed)
    }

    fn from_scalars<S: Stateful>(chip: &S, seed: &S::Scalars) -> Self {
        let mut scalars = Wire(Vec::with_capacity(chip.positional_scalar_len()));
        chip.put_positional(seed, &mut scalars);
        let mut blocks = Vec::new();
        chip.blocks(|block| blocks.push((block.id(), block.bytes().into())));
        Self { scalars, blocks }
    }

    fn decode<S: Stateful>(&self, chip: &S, out: &mut S::Scalars) -> Result<(), StateError> {
        let mut bytes = &self.scalars.0[..];
        chip.get_positional(out, &mut bytes)?;
        S::validate(out, chip.config())?;
        let mut saved = self.blocks.iter();
        let mut valid = bytes.is_empty();
        chip.blocks(|block| {
            valid &= saved
                .next()
                .is_some_and(|(id, data)| *id == block.id() && data.len() == block.len());
        });
        if !valid || saved.next().is_some() {
            return Err(StateError::Layout);
        }
        Ok(())
    }

    fn apply<S: Stateful>(&self, chip: &mut S, decoded: &S::Scalars) {
        let mut saved = self.blocks.iter();
        chip.blocks_mut(|block| {
            if let Some((_, data)) = saved.next() {
                let written = block.write(0, data);
                debug_assert!(written);
            }
        });
        chip.load_scalars(decoded);
    }
}

pub struct Checkpoint {
    profile: Profile,
    boot: Arc<[u8]>,
    audio: Arc<[u8]>,
    disk: Disk,
    tick: u64,
    sampled: u8,
    cpu: Chip,
    dsp: Chip,
    dcs: Chip,
    sram: Box<[u8]>,
    dram: Box<[u8]>,
    video: Video,
    task: Task,
    overlay: Box<[u8]>,
    inputs: Inputs,
    coin: u32,
    data: u16,
    strobe: u32,
    mixer: StereoBox,
}

impl Board {
    #[must_use]
    pub fn checkpoint(&self) -> Checkpoint {
        let bus = &self.bus;
        let sound = &bus.sound;
        Checkpoint {
            profile: bus.profile,
            boot: bus.boot.clone(),
            audio: sound.rom.clone(),
            disk: bus.ide.disk.clone(),
            tick: bus.tick,
            sampled: self.sampled,
            cpu: Chip::from_scalars(self.cpu.as_ref(), self.cpu.as_ref()),
            dsp: Chip::capture(&sound.dsp, &mut top_adsp21xx::State::power_on()),
            dcs: Chip::capture(&sound.dcs, &mut top_dcs::State::power_on()),
            sram: bus.sram.clone(),
            dram: bus.dram.clone(),
            video: bus.video.clone(),
            task: bus.ide.task.clone(),
            overlay: self.overlay().into(),
            inputs: bus.inputs,
            coin: bus.coin,
            data: sound.data,
            strobe: sound.strobe,
            mixer: sound.mixer,
        }
    }

    /// # Errors
    /// Rejects different boards, media, geometry, overlay limits or invalid
    /// chip state before changing the running cabinet.
    pub fn restore(&mut self, saved: &Checkpoint) -> Result<(), StateError> {
        let bus = &mut self.bus;
        let sound = &mut bus.sound;
        if saved.profile != bus.profile
            || saved.boot != bus.boot
            || saved.audio != sound.rom
            || saved.disk != bus.ide.disk
        {
            return Err(StateError::Identity);
        }
        if !saved.mixer.valid_at(saved.tick, PERIOD) {
            return Err(StateError::InvalidScalar);
        }
        let mut cpu = self.cpu.clone();
        let mut dsp = top_adsp21xx::State::power_on();
        let mut dcs = top_dcs::State::power_on();
        saved.cpu.decode(self.cpu.as_ref(), cpu.as_mut())?;
        saved.dsp.decode(&sound.dsp, &mut dsp)?;
        saved.dcs.decode(&sound.dcs, &mut dcs)?;
        bus.ide
            .overlay
            .load(&saved.overlay)
            .map_err(|_| StateError::InvalidScalar)?;

        self.cpu = cpu;
        saved.dsp.apply(&mut sound.dsp, &dsp);
        saved.dcs.apply(&mut sound.dcs, &dcs);
        bus.sram.copy_from_slice(&saved.sram);
        bus.dram.copy_from_slice(&saved.dram);
        bus.video.clone_from(&saved.video);
        bus.ide.task.clone_from(&saved.task);
        bus.inputs = saved.inputs;
        bus.coin = saved.coin;
        sound.data = saved.data;
        sound.strobe = saved.strobe;
        sound.mixer = saved.mixer;
        self.sampled = saved.sampled;
        bus.tick = saved.tick;
        Ok(())
    }
}
