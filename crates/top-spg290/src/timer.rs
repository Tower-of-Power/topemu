// SPDX-License-Identifier: MPL-2.0
//! Counter, capture, compare and watchdog state in source-clock units.

const ENABLE: u32 = 1 << 31;
const IRQ: u32 = 1 << 27;
const FLAG: u32 = 1 << 26;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Timer {
    pub(crate) ctrl: u32,
    pub(crate) mode: u32,
    pub(crate) preload: u32,
    pub(crate) compare: u32,
    pub(crate) count: u32,
    pub(crate) pin: bool,
    pub(crate) out: bool,
}

impl Timer {
    pub(super) fn read(&self, offset: u32) -> Option<u32> {
        Some(match offset {
            0 => self.ctrl,
            4 => self.mode,
            8 => self.preload,
            12 => self.compare,
            16 => self.count,
            _ => return None,
        })
    }

    pub(super) fn write(&mut self, offset: u32, value: u32, driven: u32) -> bool {
        match offset {
            0 => {
                if self.ctrl & ENABLE == 0 && value & ENABLE != 0 {
                    self.reload();
                }
                self.ctrl = (value & (ENABLE | IRQ)) | (self.ctrl & FLAG & !driven);
            }
            4 => self.mode = value & 0xce00_0000,
            8 => self.preload = value & 0xffff,
            12 => self.compare = value & 0xffff,
            _ => return false,
        }
        true
    }

    pub(super) fn irq(&self) -> bool {
        self.ctrl & (IRQ | FLAG) == IRQ | FLAG
    }

    pub(super) fn capture(&mut self, level: bool, running: bool) {
        if running
            && self.ctrl & ENABLE != 0
            && self.mode >> 30 == 1
            && self.pin != level
            && level == (self.mode & (1 << 27) != 0)
        {
            self.compare = self.count;
            self.ctrl |= FLAG;
        }
        self.pin = level;
    }

    pub(super) fn input(&self) -> bool {
        self.pin
    }

    pub(super) fn reset(&mut self) {
        *self = Self {
            pin: self.pin,
            ..Self::default()
        };
    }

    pub(super) fn output(&self) -> bool {
        self.out
    }

    fn reload(&mut self) {
        self.count = self.preload;
        self.out = match self.mode >> 30 {
            2 => self.mode & (1 << 26) != 0,
            3 => (self.mode & (1 << 25) != 0) ^ (self.compare != self.preload),
            _ => false,
        };
    }

    pub(super) fn tick(&mut self) {
        if self.ctrl & ENABLE == 0 {
            return;
        }
        let mode = self.mode >> 30;
        if self.count == 0xffff {
            self.reload();
            if matches!(mode, 0 | 3) {
                self.ctrl |= FLAG;
            }
        } else {
            self.count += 1;
        }
        if mode == 2 {
            let hit = self.count == self.compare;
            self.out = hit ^ (self.mode & (1 << 26) != 0);
            if hit {
                self.ctrl |= FLAG;
            }
        } else if mode == 3 && self.count == self.compare {
            self.out = self.mode & (1 << 25) != 0;
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Watchdog {
    pub(crate) enabled: bool,
    pub(crate) period: u32,
    pub(crate) count: u32,
}

impl Watchdog {
    pub(super) fn read(&self, offset: u32) -> u32 {
        match offset {
            0 => u32::from(self.enabled) << 31,
            4 => self.period,
            _ => 0,
        }
    }

    pub(super) fn write(&mut self, offset: u32, value: u32) -> bool {
        match offset {
            0 => {
                self.enabled = value & ENABLE != 0;
                if !self.enabled {
                    self.count = 0;
                }
            }
            4 => self.period = value,
            _ if value & 0xf000_000f == 0xa000_0005 => self.count = 0,
            _ => return true,
        }
        false
    }

    pub(super) fn expired(&mut self) -> bool {
        if !self.enabled {
            return false;
        }
        self.count = self.count.wrapping_add(1);
        self.count == self.period
    }
}
