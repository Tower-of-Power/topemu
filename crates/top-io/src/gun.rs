// SPDX-License-Identifier: MPL-2.0
use top_state::{pod_enum, pod_struct};

use crate::{GunInput, GunTiming, NEVER, TH, TL, TR, deadline, nibble::Pins};

#[derive(Clone, Copy)]
struct Pointer {
    x: u16,
    y: u16,
    offscreen: bool,
    buttons: u8,
}

pod_struct!(Pointer { 1 => x: u16, 2 => y: u16, 3 => offscreen: bool, 4 => buttons: u8 });

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Acquisition {
    Disabled = 0,
    Reset = 1,
    Armed = 2,
}

pod_enum!(Acquisition: u8 { Disabled = 0, Reset = 1, Armed = 2 });

#[derive(Clone, Copy)]
struct MenacerCommand {
    tr: bool,
    long: bool,
    reset_at: u64,
    button_mode: bool,
    count: u8,
}

pod_struct!(MenacerCommand {
    1 => tr: bool, 2 => long: bool, 3 => reset_at: u64, 4 => button_mode: bool,
    5 => count: u8 => 0..9,
});

#[derive(Clone, Copy)]
pub(crate) struct Guns {
    pointers: [Pointer; 2],
    selected: bool,
    acquisition: Acquisition,
    menacer: MenacerCommand,
    pulse_start: u64,
    pulse_end: u64,
    low: bool,
}

pod_struct!(Guns {
    1 => pointers: [Pointer; 2], 2 => selected: bool, 3 => acquisition: Acquisition,
    4 => menacer: MenacerCommand, 5 => pulse_start: u64,
    6 => pulse_end: u64, 7 => low: bool,
});

impl Guns {
    pub(crate) const fn power() -> Self {
        Self {
            pointers: [Pointer {
                x: 0,
                y: 0,
                offscreen: true,
                buttons: 0,
            }; 2],
            selected: false,
            acquisition: Acquisition::Disabled,
            menacer: MenacerCommand {
                tr: true,
                long: false,
                reset_at: 0,
                button_mode: false,
                count: 0,
            },
            pulse_start: NEVER,
            pulse_end: NEVER,
            low: false,
        }
    }

    pub(crate) fn input(&mut self, secondary: bool, input: GunInput) {
        self.pointers[usize::from(secondary)] = Pointer {
            x: input.x,
            y: input.y,
            offscreen: input.offscreen,
            buttons: input.buttons,
        };
    }

    pub(crate) fn menacer_command(&mut self, console: Pins, at: u64, timing: GunTiming) {
        let tr = console.level(TR);
        if self.menacer.tr && !tr {
            self.menacer.reset_at = at;
            self.menacer.long = console.level(TL);
        }
        if !self.menacer.tr && tr {
            let elapsed = at.saturating_sub(self.menacer.reset_at);
            if self.menacer.long && elapsed >= u64::from(timing.long_reset) {
                self.menacer.button_mode = true;
            } else if !self.menacer.long && elapsed >= u64::from(timing.short_reset) {
                self.menacer.button_mode = false;
                self.menacer.count = 0;
            }
        }
        self.menacer.tr = tr;
    }

    pub(crate) fn justifier_command(&mut self, console: Pins) {
        if console.mask & (TR | TL) != TR | TL {
            self.acquisition = Acquisition::Disabled;
            return;
        }
        // io.md J1 (single-source): selection and enable are post-write
        // levels, including when TR changes on the write that drops TL.
        self.selected = console.level(TR);
        self.acquisition = if console.level(TL) {
            Acquisition::Reset
        } else {
            Acquisition::Armed
        };
    }

    pub(crate) fn target(&self, menacer: bool, y: u16, timing: GunTiming) -> Option<u16> {
        let pointer = self.pointers[usize::from(!menacer && self.selected)];
        let lo = if menacer {
            pointer.y.saturating_sub(timing.menacer_lead)
        } else {
            pointer.y
        };
        let receptive = if menacer {
            !self.menacer.button_mode && self.menacer.tr && self.menacer.count < 8
        } else {
            self.acquisition == Acquisition::Armed
        };
        (receptive && !pointer.offscreen && (lo..=pointer.y).contains(&y)).then_some(pointer.x)
    }

    pub(crate) fn detect(&mut self, menacer: bool, at: u64, timing: GunTiming) {
        if menacer {
            self.menacer.count += 1;
            if self.menacer.count != 8 {
                return;
            }
        }
        if timing.width != 0 && self.pulse_end == NEVER {
            let start = deadline(at, timing.transport);
            let end = deadline(start, timing.width);
            if end != NEVER {
                self.pulse_start = start;
                self.pulse_end = end;
            }
        }
    }

    pub(crate) fn next(self) -> u64 {
        self.pulse_start.min(self.pulse_end)
    }

    pub(crate) fn tick(&mut self, at: u64) {
        if self.pulse_start == at {
            self.low = true;
            self.pulse_start = NEVER;
        }
        if self.pulse_end == at {
            self.low = false;
            self.pulse_end = NEVER;
        }
    }

    pub(crate) fn menacer_pins(self) -> Pins {
        let th = if self.low { 0 } else { TH };
        Pins::new(0x7f, th | self.pointers[0].buttons & 15)
    }

    pub(crate) fn justifier_pins(self, console: Pins) -> Pins {
        let th = if self.low { 0 } else { TH };
        let keys = if console.mask & (TH | TL | TR) == TH && console.level(TH) {
            0
        } else {
            !self.pointers[usize::from(self.selected)].buttons & 3
        };
        Pins::new(0x7f, th | TR | TL | keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // io.md V1–V12, J1/J2: single-source level-gate evidence, not a
    // measurement of a Konami PCB. Different aims expose wrong selection.
    fn vector(commands: &[(u8, u8)], selected: bool, armed: bool) {
        let mut guns = Guns::power();
        let timing = GunTiming {
            transport: 0,
            width: 37,
            short_reset: 0,
            long_reset: 0,
            menacer_lead: 7,
        };
        for (secondary, x) in [(false, 10), (true, 20)] {
            guns.input(
                secondary,
                GunInput {
                    x,
                    y: 30,
                    offscreen: false,
                    buttons: 0,
                },
            );
        }
        for &(mask, data) in commands {
            guns.justifier_command(Pins::new(mask, data));
        }
        assert_eq!(guns.selected, selected);
        assert_eq!(guns.acquisition == Acquisition::Armed, armed);
        assert_eq!(
            guns.target(false, 30, timing),
            armed.then_some(if selected { 20 } else { 10 })
        );
        assert_eq!(guns.target(false, 31, timing), None);
    }

    macro_rules! vectors {
        ($($name:ident: $writes:expr, $selected:expr, $armed:expr;)*) => { $(
            #[test]
            fn $name() { vector($writes, $selected, $armed); }
        )* };
    }
    vectors! {
        v1_le1_blue_single_source: &[(0x30, 0x10), (0x30, 0x00)], false, true;
        v2_le1_pink_single_source: &[(0x30, 0x30), (0x30, 0x20)], true, true;
        v3_le2_blue_single_source: &[(0x30, 0x10), (0x30, 0x30), (0x30, 0x00)], false, true;
        v4_le2_pink_single_source: &[(0x30, 0x10), (0x30, 0x30), (0x30, 0x20)], true, true;
        v5_select_during_reset_single_source: &[(0x30, 0x10), (0x30, 0x30)], true, false;
        v6_select_and_enable_together_single_source: &[(0x30, 0x10), (0x30, 0x30), (0x30, 0x00)], false, true;
        v7_select_while_enabled_single_source: &[(0x30, 0x10), (0x30, 0x00), (0x30, 0x20)], true, true;
        v8_disable_single_source: &[(0x30, 0x10), (0x30, 0x00), (0x30, 0x10)], false, false;
        v9_release_drivers_single_source: &[(0x30, 0x30), (0x30, 0x20), (0x00, 0x20)], true, false;
        v11_enable_without_reset_single_source: &[(0x30, 0x00)], false, true;
        v12_drive_existing_latch_single_source: &[(0x00, 0x00), (0x30, 0x00)], false, true;
    }

    #[test]
    fn v10_identification_single_source() {
        vector(&[(TH, TH), (TH, 0)], false, false);
        let mut guns = Guns::power();
        for (data, keys) in [(TH, 0), (0, 3)] {
            let console = Pins::new(TH, data);
            guns.justifier_command(console);
            assert_eq!(guns.justifier_pins(console).high & 0x3f, TR | TL | keys);
        }
    }
}
