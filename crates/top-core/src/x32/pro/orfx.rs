// SPDX-License-Identifier: MPL-2.0
//! ORFX cartridge renderer and ORDBG monitor.
//!
//! # Used in
//! `OutRun` 32X on the `Mega EverDrive PRO`, kit 14.
//!
//! # Overview
//! The guest submits work by reading logical cartridge addresses. The renderer
//! keeps a private copy of the graphics region and two output buffers.
//!
//! # Register / port map
//! ```text
//! 380000–3BFFFF  alternating command pages
//! 3C0000–3D17FF  shown picture
//! 3D2000–3D21FF  shown palette
//! 3D2400–3D25FF  row offsets
//! 3D3000          status words
//! 3D3C00–3D3DFF  command synchronization
//! 3D3E00–3D3FFF  activation sequence
//! 3E0000–3EFFFF  independent ORDBG monitor
//! ```
//!
//! # Behaviour and quirks
//! 1. Both keys use the logical byte address before SSF mapping \[1] (B125–161, D13–109).
//! 2. CHECK validates a batch before exposing it to rendering \[1] (M103–182).
//! 3. Draw clocks are estimated at 50 MHz. Effects are immediately visible
//!    and busy has its own emulated-time deadline \[1] (B257–281, M384–476).
//!
//! # Known unknowns
//! Bus-edge timing on physical hardware has not been measured.
//!
//! # References
//! 1. [ORFX kit 14 behavioural spec](../../../../../docs/specs/pro-orfx.md),
//!    single-source, including the register and drawing contracts.

mod command;
mod monitor;
mod render;

use command::{Action, Stream};
use monitor::Monitor;
use render::{Picture, Scene};

const ENABLE: [u32; 3] = [0x3d_3e1e, 0x3d_3eb0, 0x3d_3fc2];

#[derive(Default)]
struct Renderer {
    buffers: [Picture; 2],
    visible: usize,
    stream: Stream,
    busy_until: u64,
    draws: u16,
    sum: u32,
    sum_info: u16,
}

pub(super) struct Board {
    active: bool,
    key: usize,
    scene: Scene,
    renderer: Renderer,
    draw_time: u16,
    monitor: Monitor,
    now: u64,
    banks: [u8; 8],
    controls: u8,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            active: false,
            key: 0,
            scene: Scene::default(),
            renderer: Renderer::default(),
            draw_time: 0,
            monitor: Monitor::new(255), // Cart::new immediately asserts reset.
            now: 0,
            banks: super::IDENTITY_MAP,
            controls: 0,
        }
    }
}

impl Board {
    pub(super) fn write(&mut self, offset: u32, data: u16, at_us: u64, banks: [u8; 8]) {
        self.monitor.access(offset, banks, Some(data), at_us);
    }

    pub(super) fn reset(&mut self) {
        self.key = 0;
        self.active = false;
        self.monitor.reset();
    }

    pub(super) fn read(
        &mut self,
        offset: u32,
        ram: &[u8],
        at_us: u64,
        banks: [u8; 8],
        controls: u8,
    ) -> Option<u16> {
        self.now = at_us;
        if (0x3e_0000..=0x3e_ffff).contains(&offset) {
            self.banks = banks;
            self.controls = controls;
            self.monitor.command(low(offset), at_us);
            return self.peek(offset);
        }
        if (0x3d_3e00..=0x3d_3fff).contains(&offset) {
            self.key = advance(self.key, offset, ENABLE);
            if self.key == 3 {
                self.key = 0;
                self.active = true;
                self.renderer = Renderer::default();
                self.scene.clear();
            }
        }
        if !self.active || !(0x38_0000..0x3e_0000).contains(&offset) {
            self.monitor.access(offset, banks, None, at_us);
            return None;
        }
        match offset {
            0x38_0000..=0x3b_ffff => {
                if let Some(action) = self.renderer.stream.submit(offset, &mut self.scene) {
                    self.execute(action, ram);
                }
            }
            0x3d_3c00..=0x3d_3dff => self.renderer.stream.sync(),
            _ => {}
        }
        self.peek(offset)
    }

    fn execute(&mut self, action: Action, ram: &[u8]) {
        let r = &mut self.renderer;
        let duration = match action {
            Action::Show(buffer) => {
                r.visible = buffer;
                return;
            }
            Action::Load => {
                self.scene.load(ram);
                20_000
            }
            Action::Sum(page) => {
                r.sum = self.scene.sum(page);
                r.sum_info =
                    (u16::try_from(page).unwrap() << 11) | (r.sum_info.wrapping_add(1) & 2047);
                if page & 16 == 0 { 300 } else { 137_600 }
            }
            Action::Draw(buffer, rle) => {
                let clocks = r.buffers[buffer].draw(&self.scene, rle);
                r.draws = r.draws.wrapping_add(1);
                self.draw_time = u16::try_from((clocks / 1000) & 0xffff).unwrap();
                clocks / 50
            }
        };
        r.busy_until = self.now.saturating_add(duration);
    }

    pub(super) fn peek(&self, offset: u32) -> Option<u16> {
        if (0x3e_0000..=0x3e_ffff).contains(&offset) {
            return self
                .monitor
                .peek(low(offset), self.now, self.banks, self.controls);
        }
        if !self.active {
            return None;
        }
        let picture = &self.renderer.buffers[self.renderer.visible];
        let index = usize::from(low(offset) >> 1) & 255;
        match offset {
            0x3c_0000..=0x3d_17ff => Some(picture.payload[((offset - 0x3c_0000) / 2) as usize]),
            0x3d_2000..=0x3d_21ff => Some(picture.palette[index]),
            0x3d_2400..=0x3d_25ff => Some(picture.table[index]),
            0x3d_3000..=0x3d_302f => Some(self.status(index)),
            0x38_0000..=0x3d_ffff => Some(0),
            _ => None,
        }
    }

    fn status(&self, index: usize) -> u16 {
        let r = &self.renderer;
        let busy = u16::from(r.busy_until > self.now);
        match index {
            0 => 0x4f52,
            1 => 0x4658,
            2 => 0xec | busy | (u16::try_from(r.visible).unwrap() << 4) | r.stream.status(),
            3 => r.draws,
            4 => self.draw_time,
            5 => r.buffers[r.visible].slots,
            6 => r.buffers[r.visible].overflow,
            7 => r.stream.checks,
            8 => busy << 13,
            11 => r.stream.duplicates,
            12 => r.stream.failures,
            13 => r.stream.accepted,
            16 => low(r.sum >> 16),
            17 => low(r.sum),
            18 => r.sum_info,
            _ => 0,
        }
    }
}

fn low(value: u32) -> u16 {
    u16::try_from(value & 0xffff).unwrap()
}

fn advance(pos: usize, offset: u32, sequence: [u32; 3]) -> usize {
    if sequence[pos] == offset {
        pos + 1
    } else {
        usize::from(offset == sequence[0])
    }
}

#[cfg(test)]
mod tests;
