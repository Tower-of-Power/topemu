// SPDX-License-Identifier: MPL-2.0
//! The sound chip (VSU) and board hardware (timer, game pad, link port, wait
//! control and interrupt lines) for the debugger panels.

use top_core::vb::{
    VirtualBoyExt, button,
    debug::{
        board::map::Interrupt,
        vsu::{NOISE_TAPS, Vsu, amplitude},
    },
    machine::Machine,
};
use top_host_api::{
    DebugError, VbHardwareView, VbLinkView, VbPadView, VbSoundChannelView, VbSoundView,
    VbSweepView, VbTimerView,
};

use super::VbSession;

pub(super) fn sound(chip: &Vsu) -> VbSoundView {
    let state = chip.state();
    let channels = core::array::from_fn(|index| {
        let ch = &state.channels[index];
        let sample = chip.channel_sample(index);
        let levels = ch.levels();
        let outputs =
            levels.map(|level| u16::from(sample) * u16::from(amplitude(level, ch.envelope)));
        VbSoundChannelView {
            control: ch.control,
            level: ch.level,
            written_frequency: ch.written_frequency,
            frequency: ch.frequency,
            envelope0: ch.envelope0,
            envelope1: ch.envelope1,
            wave: ch.wave,
            envelope: ch.envelope,
            step: ch.step,
            divider: ch.divider,
            interval_clocks: ch.interval_clocks,
            envelope_clocks: ch.envelope_clocks,
            sample,
            outputs,
        }
    });
    let sweep = VbSweepView {
        slow_clock: state.sweep.slow_clock,
        interval: state.sweep.interval,
        rise: state.sweep.rise,
        shift: state.sweep.shift,
        position: state.sweep.position,
        frame: state.sweep.frame,
        clocks: state.sweep.clocks,
        next: state.sweep.next,
    };
    let noise_tap = NOISE_TAPS[usize::from(state.channels[5].function())];
    VbSoundView {
        channels,
        sweep,
        waves: state.waves,
        modulation: state.modulation,
        noise: state.noise,
        noise_tap,
        sample_phase: state.sample_phase,
        output: chip.output(),
    }
}

pub(super) fn hardware(machine: &Machine) -> VbHardwareView {
    let board = &machine.parts().board;
    let timer = board.timer;
    let pad = board.pad;
    let link = board.link;
    let held = machine.buttons();
    let requests = machine.requests().lines;
    let interrupts = [
        Interrupt::Pad,
        Interrupt::Timer,
        Interrupt::Pak,
        Interrupt::Link,
        Interrupt::Vip,
    ]
    .map(|source| requests & (1 << source.level()) != 0);

    VbHardwareView {
        timer: VbTimerView {
            counter: timer.counter(),
            reload: timer.reload(),
            control: timer.read_control(),
            tick: timer.tick(),
            clocks_to_tick: timer.clocks_to_tick(),
            interrupt: timer.interrupt(),
        },
        pad: VbPadView {
            held: held | button::SIGNATURE,
            data: pad.data(),
            control: pad.read_control(),
            clocks_to_end: pad.clocks_to_end(),
            latched: pad.latched(),
            shifted: pad.shifted(),
            interrupt: pad.interrupt(),
            low_battery: held & button::LOW_BATTERY != 0,
        },
        link: VbLinkView {
            control: link.read_control(),
            auxiliary: link.read_auxiliary(),
            transmit: link.read_transmit(),
            receive: link.read_receive(),
            busy: link.is_busy(),
            clocks_to_end: link.clocks_to_end(),
            exchange_interrupt: link.exchange_interrupt(),
            signal_interrupt: link.signal_interrupt(),
        },
        wait_control: board.wait.read(),
        interrupts,
    }
}

pub(super) fn set_low_battery(session: &mut VbSession, low: bool) -> Result<(), DebugError> {
    let buttons = session.machine().buttons();
    let next = if low {
        buttons | button::LOW_BATTERY
    } else {
        buttons & !button::LOW_BATTERY
    };
    session
        .system
        .vb_set_buttons(next)
        .map_err(|_| DebugError::Refused)
}

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, vec};
    use core::num::NonZeroU64;

    use top_core::vb::debug::vsu::Vsu;
    use top_host_api::{
        CoreSession, DeviceInput, DevicePath, FamilyCommand, HostEvent, HostEventKind, Probe,
        VbCommand, VbProbeExt,
    };

    use super::*;

    fn boot() -> VbSession {
        let mut rom = vec![0; 0x400];
        // Endless branch to self at the reset vector.
        rom[0x3f0..0x3f2].copy_from_slice(&0x8000_u16.to_le_bytes());
        VbSession::boot(Box::from(rom), None, NonZeroU64::MIN).unwrap()
    }

    #[test]
    fn sound_view_reads_channels_tables_and_mix() {
        let mut chip = Vsu::new();
        // Write wave table 0 step 0 = 40 while all channels are disabled.
        chip.write(0x000, 40);
        // Write modulation table step 0 = -5 while channel 5 is disabled.
        chip.write(0x280, (-5_i8).to_le_bytes()[0]);
        // Configure channel 1 (index 0): wave 0, level L=15 R=7, freq 0x234, env 15, enable.
        chip.write(0x404, 0xf7);
        chip.write(0x408, 0x34);
        chip.write(0x40c, 0x02);
        chip.write(0x410, 0xf0);
        chip.write(0x418, 0x00);
        chip.write(0x400, 0x80);
        // Configure channel 5 sweep.
        chip.write(0x51c, 0x9b); // slow, interval 1, rise, shift 3
        // Configure channel 6 noise tap 2 (bit 13).
        chip.write(0x554, 0x20);

        let view = sound(&chip);
        assert_eq!(view.waves[0][0], 40);
        assert_eq!(view.modulation[0], -5);
        assert!(view.channels[0].enabled());
        assert_eq!(view.channels[0].levels(), [15, 7]);
        assert_eq!(view.channels[0].frequency, 0x234);
        assert_eq!(view.channels[0].sample, 40);
        assert_eq!(view.channels[0].outputs, [40 * 29, 40 * 14]);
        assert_eq!(view.output, [(40 * 29) >> 4, (40 * 14) >> 4]);
        assert!(view.sweep.slow_clock);
        assert_eq!(view.sweep.interval, 1);
        assert!(view.sweep.rise);
        assert_eq!(view.sweep.shift, 3);
        assert_eq!(view.noise_tap, 13);
    }

    #[test]
    fn hardware_view_and_low_battery_switch_round_trip() {
        let mut session = boot();
        let before = session.vb_hardware().unwrap();
        assert!(!before.pad.low_battery);
        assert_eq!(before.pad.held, button::SIGNATURE);
        assert_eq!(before.timer.counter, 0xffff);
        assert_eq!(before.timer.reload, 0);
        assert_eq!(before.rom_waits(), 2);
        assert_eq!(before.expansion_waits(), 2);
        assert_eq!(before.interrupts, [false; 5]);

        // Toggle low battery via FamilyCommand and verify it survives controller input.
        FamilyCommand::Vb(VbCommand::SetLowBattery(true))
            .apply(&mut session)
            .unwrap();
        assert!(session.vb_hardware().unwrap().pad.low_battery);
        assert_eq!(
            session.vb_hardware().unwrap().pad.held,
            button::SIGNATURE | button::LOW_BATTERY
        );

        session
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Device {
                    path: DevicePath::port(0),
                    input: DeviceInput {
                        actions: 1 << 8, // A
                        ..DeviceInput::default()
                    },
                },
            })
            .unwrap();
        let after_pad = session.vb_hardware().unwrap();
        assert!(after_pad.pad.low_battery);
        assert_eq!(
            after_pad.pad.held,
            button::SIGNATURE | button::LOW_BATTERY | button::A
        );

        // Clearing low battery leaves the held A button intact.
        FamilyCommand::Vb(VbCommand::SetLowBattery(false))
            .apply(&mut session)
            .unwrap();
        let cleared = session.vb_hardware().unwrap();
        assert!(!cleared.pad.low_battery);
        assert_eq!(cleared.pad.held, button::SIGNATURE | button::A);

        // Sound view is also accessible via Probe::vb_ext.
        let sound = session.vb_ext().unwrap().vb_sound().unwrap();
        assert_eq!(sound.output, [0, 0]);
    }
}
