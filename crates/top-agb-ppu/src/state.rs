// SPDX-License-Identifier: MPL-2.0
//! GBAV scalar layouts and its three independently paged video memories.

use top_state::{
    MemBlock, MemClass, MemId, StateError, Stateful,
    file::{self, Schema},
    pod_struct,
};

use crate::{
    AgbPpu, WIDTH,
    affine::AffineBg,
    compose::Composition,
    memory::{OAM_LEN, PALETTE_LEN, VRAM_LEN},
    obj::{ObjEngine, ObjPixel},
    text::TextBg,
    timing::{LINE_CYCLES, RESET_CYCLE},
};

#[derive(Clone, Copy)]
pub(super) struct AgbPpuStateV1 {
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

pod_struct!(AgbPpuStateV1 {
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

impl Default for AgbPpuStateV1 {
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
            objects: ObjEngine::IDLE,
            obj_display: [ObjPixel::default(); WIDTH],
            obj_next: [ObjPixel::default(); WIDTH],
            top_color: 0,
            even_color: 0,
        }
    }
}

/// In-flight raster and fetch state. Video RAM is visited via `Stateful`.
#[derive(Clone, Copy)]
pub struct AgbPpuState {
    pub(super) base: AgbPpuStateV1,
    pub(super) affine: [AffineBg; 2],
    pub(super) compose: Composition,
    pub(super) capture_armed: bool,
    pub(super) reset_at: u64,
}

pod_struct!(AgbPpuState {
    1 => base: AgbPpuStateV1,
    2 => affine: [AffineBg; 2],
    3 => compose: Composition,
    4 => capture_armed: bool,
    5 => reset_at: u64,
});

const V1_SCHEMA: Schema<AgbPpuStateV1> = Schema {
    tag: *b"GBAV",
    version: 1,
    previous: None,
};

impl Default for AgbPpuState {
    fn default() -> Self {
        Self::power_on()
    }
}

impl AgbPpuState {
    /// Raster and fetch state of the pre-BIOS reset (note 11).
    #[must_use]
    pub fn power_on() -> Self {
        Self {
            base: AgbPpuStateV1::default(),
            affine: [AffineBg::default(); 2],
            compose: Composition::default(),
            // DMA3 has not armed a capture.
            capture_armed: false,
            // The raster phase counts from master cycle zero.
            reset_at: 0,
        }
    }

    /// Verify the last settled video cycle against the board's next cycle.
    #[must_use]
    pub fn matches_board_cycle(&self, next: top_time::gba::MasterCycle) -> bool {
        self.base.at == next.0.saturating_sub(1)
            || (self.base.at == next.0 && self.reset_at == next.0)
    }

    /// The field arm sampled from DMA3 before bus effects.
    #[must_use]
    pub const fn capture_armed(&self) -> bool {
        self.capture_armed
    }
}

fn migrate_v1(prior: file::Prior<'_>, out: &mut AgbPpuState) -> Result<(), file::Error> {
    let mut base = AgbPpuStateV1::default();
    prior.decode(&V1_SCHEMA, &mut base)?;
    // Version 1 had no affine origin or window/capture history.
    *out = AgbPpuState {
        base,
        ..AgbPpuState::default()
    };
    Ok(())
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
        previous: Some(migrate_v1),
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
    const VERSION: u16 = 2;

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
        let base = &s.base;
        let frame = 228 * u64::from(LINE_CYCLES);
        let reset_phase = 225 * u64::from(LINE_CYCLES) + u64::from(RESET_CYCLE);
        let delta = base
            .at
            .checked_sub(s.reset_at)
            .ok_or(StateError::InvalidScalar)?;
        let phase = (delta % frame + reset_phase) % frame;
        let phase_ok =
            u64::from(base.line) * u64::from(LINE_CYCLES) + u64::from(base.cycle) == phase;
        if phase_ok
            && base.cycle < LINE_CYCLES
            && base.objects.valid()
            && base.text.iter().all(TextBg::valid)
            && base.regs[8..16].iter().all(|scroll| *scroll < 512)
            && base.pending_irq < 8
            && base.busy < 16
            && s.affine.iter().all(AffineBg::valid)
            && s.compose.valid()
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
