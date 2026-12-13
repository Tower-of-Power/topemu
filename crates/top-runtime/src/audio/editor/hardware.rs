// SPDX-License-Identifier: MPL-2.0
//! Standalone `TopSound` ROM playback on the MD Exact table.

use std::{io, num::NonZeroU64};

use top_core::{
    Apply, Board, CycleKind, Event, Exec, Flow, Inspect, Md, MdMachine, MdOutput, Observer,
    ProbeEvent, Rewind, RunOutcome, Silent, Slot, System, TableKind, Time,
    av::{AudioSink, PcmBatch},
};

use super::{first_sample, sample_tick, ticks_per_second};

/// A standalone cartridge and the compiled song window it contains.
pub struct HardwarePreview(pub(super) Box<HardwarePlayback>);

struct Cartridge {
    rom: Box<[u8]>,
    pal: bool,
    end: u64,
    loop_tick: Option<u64>,
}

impl HardwarePreview {
    /// Boot a ROM and prepare its timing in MD reference ticks.
    ///
    /// # Errors
    /// The song window must be nonempty and contain its loop point.
    /// Returns an error if the cartridge cannot boot.
    pub fn new(rom: Vec<u8>, pal: bool, end: u64, loop_tick: Option<u64>) -> io::Result<Self> {
        if end == 0 || loop_tick.is_some_and(|start| start >= end) {
            return Err(io::Error::other("Invalid hardware preview window"));
        }
        let source = Cartridge {
            rom: rom.into(),
            pal,
            end,
            loop_tick,
        };
        Ok(Self(Box::new(HardwarePlayback::new(source)?)))
    }
}

impl Cartridge {
    fn boot(&self) -> io::Result<System<Md>> {
        let board = Board {
            pal: self.pal,
            tmss: self.pal,
            version: u8::from(self.pal),
            ..Board::EARLY_NTSC
        };
        System::<Md>::power_on(
            board,
            self.rom.as_ref().into(),
            Box::new([]),
            NonZeroU64::MIN,
        )
        .map_err(|error| io::Error::other(format!("Could not boot preview ROM: {error:?}")))
    }
}

#[derive(Default)]
struct SongStart(Option<u64>);

impl Rewind for SongStart {
    type Mark = Option<u64>;

    fn mark(&mut self) -> Self::Mark {
        self.0
    }

    fn rewind(&mut self, to: &Self::Mark) {
        self.0 = *to;
    }
}

impl Observer for SongStart {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        if self.0.is_none()
            && master == 1
            && let Event::Cycle {
                addr: 0x1ff0,
                effect,
                kind: CycleKind::Write,
                ..
            } = *event
        {
            self.0 = Some(effect);
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

#[derive(Default)]
struct Block {
    first: u64,
    pcm: Vec<[i16; 2]>,
}

impl AudioSink for Block {
    fn push(&mut self, batch: PcmBatch<'_>) {
        if self.pcm.is_empty() {
            self.first = batch.first;
        }
        self.pcm.extend_from_slice(batch.frames);
    }
}

pub(super) struct HardwarePlayback {
    source: Cartridge,
    md: System<Md>,
    slot: Slot<MdMachine>,
    epoch: Option<u64>,
    output: MdOutput,
    block: Block,
    end: Option<u64>,
}

impl HardwarePlayback {
    fn new(source: Cartridge) -> io::Result<Self> {
        let md = source.boot()?;
        Ok(Self {
            source,
            slot: md.slot(),
            md,
            epoch: None,
            output: MdOutput::default(),
            block: Block::default(),
            end: None,
        })
    }

    pub(super) fn restart(&mut self) -> io::Result<()> {
        self.md = self.source.boot()?;
        self.slot = self.md.slot();
        self.epoch = None;
        self.end = None;
        Ok(())
    }

    pub(super) fn at_end(&self) -> bool {
        self.end == Some(self.md.cut().edge)
    }

    fn run_chunk<X: Exec>(&mut self, exec: &mut X, cut: Time) -> io::Result<()>
    where
        X::Obs: Rewind,
        <X::Obs as Observer>::Reason: std::fmt::Debug,
    {
        let outcome = self.md.run_with_output(
            exec,
            cut,
            &mut self.slot,
            &mut self.output,
            &mut (),
            &mut self.block,
        );
        if matches!(outcome, RunOutcome::Reached(at) if at == cut) {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "Hardware preview stopped: {outcome:?}"
            )))
        }
    }

    pub(super) fn render(
        &mut self,
        limit: usize,
        mut emit: impl FnMut([i16; 2]),
    ) -> io::Result<()> {
        if self.at_end() {
            if let Some(start) = self.source.loop_tick {
                self.end = Some(self.md.cut().edge + self.source.end - start);
            } else {
                self.restart()?;
            }
        }
        let pal = self.source.pal;
        let next = first_sample(self.md.cut().edge, pal);
        let target = sample_tick(next + limit as u64, pal);
        let cut = Time::md(self.end.map_or(target, |end| target.min(end)));
        self.block.pcm.clear();
        if self.epoch.is_some() {
            self.run_chunk(&mut Inspect::trace(Silent, TableKind::Exact), cut)?;
        } else {
            let mut inspect = Inspect::trace(SongStart::default(), TableKind::Exact);
            self.run_chunk(&mut inspect, cut)?;
            self.epoch = inspect.obs.0;
        }
        if let Some(epoch) = self.epoch {
            let end = *self.end.get_or_insert(epoch + self.source.end);
            let skip = first_sample(epoch, pal).saturating_sub(self.block.first);
            let total = first_sample(end, pal).saturating_sub(self.block.first);
            for &pcm in self
                .block
                .pcm
                .iter()
                .take(usize::try_from(total).unwrap_or(usize::MAX))
                .skip(usize::try_from(skip).unwrap_or(usize::MAX))
            {
                emit(pcm);
            }
        } else if cut.edge > ticks_per_second(pal) / 4 {
            return Err(io::Error::other("The preview ROM did not start playing"));
        }
        Ok(())
    }
}
