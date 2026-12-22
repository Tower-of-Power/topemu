// SPDX-License-Identifier: MPL-2.0
//! Canonical Aurora scalar state. Texture, display and Z use volatile blocks.

use top_state::{file::Schema, pod_struct};

use crate::{
    command::Parser, fifo::Fifo, pixel::PixelState, regs::Registers, sprite::SpriteState,
    transform::Transform,
};

/// Aurora scalar chunk. Texture, display and Z RAM are volatile memory blocks.
pub const CHUNK: [u8; 4] = *b"AURA";
/// Initial Aurora state format.
pub const VERSION: u16 = 1;
/// Canonical file schema for the complete Aurora scalar continuation.
pub const SCHEMA: Schema<AuroraState> = Schema {
    tag: CHUNK,
    version: VERSION,
    previous: None,
};

/// Scalar continuation of the host, transformation, pixel and sprite engines.
#[derive(Clone, Copy, Default)]
pub struct AuroraState {
    pub(crate) front: FrontState,
    pub(crate) pixel: PixelState,
    pub(crate) sprite: SpriteState,
}

pod_struct!(AuroraState {
    1 => front: FrontState,
    2 => pixel: PixelState,
    3 => sprite: SpriteState,
});

impl AuroraState {
    /// IRQ level in a saved continuation.
    #[must_use]
    pub const fn irq_line(&self) -> bool {
        self.front.regs.irq_status & self.front.regs.irq_mask & !1 != 0
    }

    /// # Errors
    /// Refuses inconsistent engine continuations.
    pub fn validate(&self) -> Result<(), top_state::StateError> {
        self.front.validate()?;
        self.pixel.validate()?;
        self.sprite.validate()
    }
}

/// Scalar continuation of the Aurora host interface, TE and device timeline.
#[derive(Clone, Copy, Default)]
pub(crate) struct FrontState {
    pub(crate) regs: Registers,
    pub(crate) fifo: Fifo,
    pub(crate) parser: Parser,
    pub(crate) te: Transform,
    pub(crate) macro_dma: MacroDma,
    pub(crate) timing: Timing,
}

pod_struct!(FrontState {
    1 => regs: Registers,
    2 => fifo: Fifo,
    3 => parser: Parser,
    4 => te: Transform,
    5 => macro_dma: MacroDma,
    6 => timing: Timing,
});

impl FrontState {
    /// Check cross-field invariants that the scalar decoder cannot express.
    ///
    /// # Errors
    /// Rejects an inconsistent command parser continuation.
    pub fn validate(&self) -> Result<(), top_state::StateError> {
        if self.parser.valid() {
            Ok(())
        } else {
            Err(top_state::StateError::InvalidScalar)
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct MacroDma {
    pub address: u32,
    pub words: u16,
    pub active: bool,
    pub pending: bool,
}

pod_struct!(MacroDma {
    1 => address: u32 => 0..0x20_0000,
    2 => words: u16 => 0..0x8000,
    3 => active: bool,
    4 => pending: bool,
});

#[derive(Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Live engine, interrupt and video signals latch independently"
)]
pub(crate) struct Timing {
    pub recovery: u8,
    pub hold_latched: bool,
    pub frame_stopped: bool,
    pub te_cycles: u32,
    pub pixel_cycles: u32,
    pub sprite_cycles: u32,
    pub clear_cycles: u32,
    pub clear_pending: bool,
    pub facets_issued: u8,
    pub facet_ready: bool,
    pub rasterizer_busy: bool,
    pub pending_readback: Option<u16>,
    pub sprite_done: bool,
    pub rhit_delay: u8,
    pub irq_set: u16,
    pub irq_override: bool,
    pub hsync: bool,
    pub vsync: bool,
    pub hblank: bool,
    pub vblank: bool,
    pub raster: u16,
    pub dot: u16,
    pub h_latched: u16,
    pub v_latched: u16,
    pub frame_blank_count: u8,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            recovery: 0,
            hold_latched: false,
            frame_stopped: false,
            te_cycles: 0,
            pixel_cycles: 0,
            sprite_cycles: 0,
            clear_cycles: 0,
            clear_pending: false,
            facets_issued: 0,
            facet_ready: false,
            rasterizer_busy: false,
            pending_readback: None,
            sprite_done: false,
            rhit_delay: 0,
            irq_set: 0,
            irq_override: false,
            hsync: false,
            vsync: false,
            hblank: true,
            vblank: true,
            raster: 0,
            dot: 0,
            h_latched: Registers::HBL_RESET,
            v_latched: Registers::VBL_RESET,
            frame_blank_count: 0,
        }
    }
}

pod_struct!(Timing {
    1 => recovery: u8 => 0..11,
    2 => hold_latched: bool,
    3 => frame_stopped: bool,
    4 => te_cycles: u32,
    5 => pixel_cycles: u32,
    6 => sprite_cycles: u32,
    7 => clear_cycles: u32,
    8 => facets_issued: u8,
    9 => facet_ready: bool,
    10 => rasterizer_busy: bool,
    11 => pending_readback: Option<u16>,
    12 => sprite_done: bool,
    13 => rhit_delay: u8 => 0..4,
    14 => irq_set: u16,
    15 => irq_override: bool,
    16 => hsync: bool,
    17 => vsync: bool,
    18 => hblank: bool,
    19 => vblank: bool,
    20 => raster: u16 => 0..512,
    21 => dot: u16,
    22 => h_latched: u16,
    23 => v_latched: u16,
    24 => frame_blank_count: u8 => 0..65,
    25 => clear_pending: bool,
});
