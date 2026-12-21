// SPDX-License-Identifier: MPL-2.0
//! GBAV v1 scalar layout and its three independently paged video memories.

use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, file::Schema, pod_struct};

use crate::{
    AgbPpu, WIDTH,
    memory::{OAM_LEN, PALETTE_LEN, VRAM_LEN},
    obj::{ObjEngine, ObjPixel},
    text::TextBg,
    timing::{LINE_CYCLES, RESET_CYCLE},
};

/// In-flight raster and fetch state. Video RAM is visited via `Stateful`.
#[derive(Clone, Copy)]
pub struct AgbPpuState {
    pub(super) at: u64,
    pub(super) line: u8,
    pub(super) cycle: u16,
    pub(super) regs: [u16; 43],
    pub(super) display_samples: [u16; 3],
    pub(super) pending_irq: u16,
    pub(super) busy: u8,
    pub(super) bg_data: u16,
    pub(super) text: [TextBg; 4],
    pub(super) objects: ObjEngine,
    pub(super) obj_display: [ObjPixel; WIDTH],
    pub(super) obj_next: [ObjPixel; WIDTH],
    pub(super) top_color: u16,
    pub(super) even_color: u16,
}

pod_struct!(AgbPpuState {
    1 => at: u64,
    2 => line: u8 => 0..228,
    3 => cycle: u16 => 0..1232,
    4 => regs: [u16; 43],
    5 => display_samples: [u16; 3],
    6 => pending_irq: u16 => 0..8,
    7 => busy: u8 => 0..16,
    8 => bg_data: u16,
    9 => text: [TextBg; 4],
    10 => objects: ObjEngine,
    11 => obj_display: [ObjPixel; WIDTH],
    12 => obj_next: [ObjPixel; WIDTH],
    13 => top_color: u16,
    14 => even_color: u16,
});

impl Default for AgbPpuState {
    fn default() -> Self {
        let mut regs = [0; 43];
        regs[2] = 3;
        for offset in [0x20, 0x26, 0x30, 0x36] {
            regs[offset / 2] = 0x0100;
        }
        Self {
            at: 0,
            line: 225,
            cycle: RESET_CYCLE,
            regs,
            display_samples: [0; 3],
            pending_irq: 0,
            busy: 0,
            bg_data: 0,
            text: [TextBg::default(); 4],
            objects: ObjEngine::default(),
            obj_display: [ObjPixel::default(); WIDTH],
            obj_next: [ObjPixel::default(); WIDTH],
            top_color: 0,
            even_color: 0,
        }
    }
}

impl Default for AgbPpu {
    fn default() -> Self {
        Self::new()
    }
}

impl AgbPpu {
    /// File schema for boards composing this device's scalar state.
    pub const SCHEMA: Schema<AgbPpuState> = Schema {
        tag: Self::CHUNK,
        version: Self::VERSION,
        previous: None,
    };

    /// Cold pre-BIOS reset at master cycle zero, as specified in note 11.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: AgbPpuState::default(),
            palette: video_ram(1, PALETTE_LEN),
            vram: video_ram(2, VRAM_LEN),
            oam: video_ram(3, OAM_LEN),
        }
    }
}

fn video_ram(key: u8, len: usize) -> MemBlock {
    MemBlock::new(
        MemId {
            path: *b"GBAV",
            key,
        },
        MemClass::Volatile,
        len,
    )
}

impl Stateful for AgbPpu {
    type Scalars = AgbPpuState;
    type Config = ();
    const CHUNK: [u8; 4] = *b"GBAV";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &()
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.state = *src;
    }

    fn validate(s: &Self::Scalars, (): &Self::Config) -> Result<(), StateError> {
        let frame = 228 * u64::from(LINE_CYCLES);
        let reset_phase = 225 * u64::from(LINE_CYCLES) + u64::from(RESET_CYCLE);
        let phase = (s.at % frame + reset_phase) % frame;
        let phase_ok = u64::from(s.line) * u64::from(LINE_CYCLES) + u64::from(s.cycle) == phase;
        if phase_ok
            && s.cycle < LINE_CYCLES
            && s.objects.valid()
            && s.text.iter().all(TextBg::valid)
            && s.regs[8..16].iter().all(|scroll| *scroll < 512)
            && s.pending_irq < 8
            && s.busy < 16
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.palette);
        f(&self.vram);
        f(&self.oam);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.palette);
        f(&mut self.vram);
        f(&mut self.oam);
    }
}
