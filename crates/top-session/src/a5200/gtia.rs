// SPDX-License-Identifier: MPL-2.0
//! GTIA inspector and debug render (`#546`).
//!
//! The render is an observation layer: it keeps the priority inputs of every
//! colour clock and repaints them in fixed colours. It never changes the chip,
//! the picture or the recorded output. The Atari XEGS session shares it.

use alloc::{vec, vec::Vec};
use top_core::a5200::{
    chips::{GtiaInspection, Layer, Signals, size_factor},
    prelude::*,
};
use top_host_api::{
    DebugError, GTIA_LAYERS, GTIA_RENDER_BLANK, GTIA_RENDER_COLOURS, GTIA_RENDER_CONFLICT,
    GtiaColour, GtiaRenderFrame, GtiaRenderOptions, GtiaView,
};

use super::{A5200Session, present};

const _: () = assert!(Layer::COUNT == GTIA_LAYERS);

const WIDTH: usize = 228;
/// Lines of an NTSC field.
pub(super) const HEIGHT: usize = 262;
const UNSEEN: u32 = u32::MAX;
/// The picture window: the displayable colour clocks and lines.
const WINDOW_X: core::ops::Range<usize> = 34..222;
const WINDOW_Y: core::ops::Range<usize> = 8..248;

/// The open field's clocks and the last completed field.
pub(crate) struct Render {
    pub(crate) options: GtiaRenderOptions,
    height: usize,
    log: Vec<(u32, u32)>,
    last: Option<Vec<u32>>,
}

impl Render {
    /// `height` is the number of lines of a field.
    pub(crate) const fn new(options: GtiaRenderOptions, height: usize) -> Self {
        Self {
            options,
            height,
            log: Vec::new(),
            last: None,
        }
    }

    pub(crate) fn record(&mut self, line: u16, x: u8, signals: u32) {
        let (line, x) = (usize::from(line), usize::from(x));
        if line < self.height
            && x < WIDTH
            && self.log.len() < WIDTH * self.height
            && let Ok(index) = u32::try_from(line * WIDTH + x)
        {
            self.log.push((index, signals));
        }
    }

    pub(crate) fn mark(&self) -> usize {
        self.log.len()
    }

    pub(crate) fn rewind(&mut self, mark: usize) {
        self.log.truncate(mark);
    }

    fn grid(&self) -> Vec<u32> {
        let mut grid = vec![UNSEEN; WIDTH * self.height];
        for &(index, signals) in &self.log {
            grid[index as usize] = signals;
        }
        grid
    }

    pub(crate) fn field_done(&mut self) {
        self.last = Some(self.grid());
    }

    pub(crate) fn clear_field(&mut self) {
        self.log.clear();
    }

    pub(crate) fn clear_history(&mut self) {
        self.log.clear();
        self.last = None;
    }

    pub(crate) fn frame(&self) -> Option<GtiaRenderFrame> {
        let open;
        let grid = if let Some(last) = &self.last {
            last
        } else if self.log.is_empty() {
            return None;
        } else {
            open = self.grid();
            &open
        };
        let (columns, lines) = if self.options.raw {
            (0..WIDTH, 0..self.height)
        } else {
            (WINDOW_X, WINDOW_Y)
        };
        let mut pixels = Vec::with_capacity(columns.len() * lines.len());
        for line in lines.clone() {
            pixels.extend(columns.clone().map(|column| {
                let [red, green, blue] = paint(grid[line * WIDTH + column], self.options.visible);
                u32::from_be_bytes([0, red, green, blue])
            }));
        }
        Some(GtiaRenderFrame {
            width: u32::try_from(columns.len()).unwrap_or_default(),
            height: u32::try_from(lines.len()).unwrap_or_default(),
            pixels,
        })
    }
}

fn paint(word: u32, visible: [bool; GTIA_LAYERS]) -> [u8; 3] {
    if word == UNSEEN {
        return GTIA_RENDER_BLANK;
    }
    let signals = Signals::unpack(word);
    if signals.blank {
        return GTIA_RENDER_BLANK;
    }
    signals
        .winner(visible)
        .map_or(GTIA_RENDER_CONFLICT, |layer| {
            GTIA_RENDER_COLOURS[layer as usize]
        })
}

/// The inspector data of one chip. `rgb` is the session's palette.
pub(crate) fn view(chip: &GtiaInspection, rgb: impl Fn(u8) -> u32) -> GtiaView {
    let colours = core::array::from_fn(|i| {
        let value = match i {
            0..4 => chip.player_colours[i],
            4..8 => chip.playfield_colours[i - 4],
            _ => chip.background,
        };
        GtiaColour {
            value,
            rgb: rgb(value),
        }
    });
    GtiaView {
        colours,
        player_x: chip.player_x,
        missile_x: chip.missile_x,
        player_width: chip.player_size.map(size_factor),
        missile_width: core::array::from_fn(|n| size_factor(chip.missile_sizes >> (2 * n))),
        player_graphics: chip.player_graphics,
        missile_graphics: chip.missile_graphics,
        prior: chip.prior,
        vdelay: chip.vdelay,
        gractl: chip.gractl,
        missile_playfield: chip.missile_playfield,
        player_playfield: chip.player_playfield,
        missile_player: chip.missile_player,
        player_player: chip.player_player,
        triggers: chip.triggers,
        console_latch: chip.console_latch,
        console_lines: chip.console_lines,
    }
}

impl A5200Session {
    pub(super) fn gtia_snapshot(&self) -> Result<GtiaView, DebugError> {
        self.admit_debug()?;
        let palette = &self.settings.0.palette;
        Ok(view(&self.system.a5200_gtia().inspect(), |code| {
            present::colour(palette, usize::from(code))
        }))
    }

    pub(super) fn gtia_render_options(&self) -> GtiaRenderOptions {
        self.staging
            .inspect
            .as_ref()
            .and_then(|inspect| inspect.obs.render.as_ref())
            .map_or(GtiaRenderOptions::OFF, |render| render.options)
    }

    pub(super) fn set_gtia_render_options(
        &mut self,
        options: GtiaRenderOptions,
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        if options.enabled {
            match &mut self.debugger().obs.render {
                Some(render) => render.options = options,
                none => *none = Some(Render::new(options, HEIGHT)),
            }
        } else if let Some(inspect) = &mut self.staging.inspect {
            inspect.obs.render = None;
            self.detach_idle_observer();
        }
        Ok(())
    }

    pub(super) fn gtia_frame(&self) -> Result<GtiaRenderFrame, DebugError> {
        self.admit_debug()?;
        self.staging
            .inspect
            .as_ref()
            .and_then(|inspect| inspect.obs.render.as_ref()?.frame())
            .ok_or(DebugError::Unavailable)
    }
}
