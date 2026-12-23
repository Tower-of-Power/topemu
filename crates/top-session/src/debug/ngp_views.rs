// SPDX-License-Identifier: MPL-2.0
//! The Pocket's hardware viewers (F-NGP-DBG3): the graphics chip, the TMP95C061 peripherals,
//! the sound chip with its DACs, the cartridge flash and the calendar.
//!
//! The core hands over copies of its scalars and borrows its video aperture (see
//! `top_core::ngp::inspect`). This module maps them onto the host-facing types, whose methods
//! decode registers into fields. Taking a view reads nothing through a bus, applies no read
//! strobe and moves no deadline, so it never changes what the machine does.
//!
//! - **Graphics.** Both the registers in the aperture and the values the line in progress
//!   sampled are shown. The sprite chain is resolved from the records and the global offset
//!   in the aperture, with the same rule the renderer applies. The raster counters come from
//!   the side-effect-free peek of `$8008` and `$8010`.
//! - **Peripherals.** The write-only registers (levels, timer compares, micro-DMA selectors)
//!   are shown as the controller holds them, which no register read could return.
//! - **Sound.** Mute and solo live in [`top_host_api::NgpMixControl`] on the host. The view
//!   carries every voice's gated amplitude so a host can preview any mix.
//! - **Flash.** Dirty blocks are those whose bytes differ from the cartridge image as loaded.
//!   Protected blocks are the chip's lock bits.

use top_core::{
    System,
    ngp::{
        Busy, CommandPhase, FlashChip, Model, Ngp, NgpExt, NgpViewExt, SoundSnapshot,
        mcu::view::{McuView, PairView, WideView},
    },
};
use top_host_api::{
    NgpAdc, NgpChip, NgpDmaChannel, NgpFlashBlock, NgpFlashBusy, NgpFlashChip, NgpFlashPhase,
    NgpFlashView, NgpHardwareView, NgpIrq, NgpLatched, NgpMcuView, NgpRaster, NgpRtcView,
    NgpSerial, NgpSoundView, NgpTimerPair, NgpTimerWide, NgpTimers, NgpVideoView, NgpVoice,
    NgpVoiceState,
};

/// The base address of each flash chip select.
const FLASH_BASE: [u32; 2] = [0x20_0000, 0x80_0000];

/// Every viewer at the current cut. `None` only if the graphics aperture is not 16 KiB.
pub(super) fn capture(system: &System<Ngp>) -> Option<NgpHardwareView> {
    Some(NgpHardwareView {
        video: video(system)?,
        mcu: mcu(system),
        sound: sound(&system.ngp_sound_view()),
        flash: NgpFlashView {
            chips: system.ngp_flash_view().map(|chip| chip.map(flash)),
        },
    })
}

fn video(system: &System<Ngp>) -> Option<NgpVideoView> {
    let view = system.ngp_video();
    let r = view.raster;
    let chip = match system.ngp_model() {
        Model::Ngp => NgpChip::K1ge,
        Model::Ngpc => NgpChip::K2ge,
    };
    let raster = NgpRaster {
        line: r.line,
        terminal: r.terminal,
        control: r.control,
        h_counter: system.ngp_peek(0x8008),
        status: system.ngp_peek(0x8010),
        hblank_pin: r.horizontal,
        drawing: r.drawing,
        rendered: r.rendered,
        latched: NgpLatched {
            window_origin: r.window_origin,
            window_size: r.window_size,
            scroll: r.scroll,
            sprite_offset: r.sprite_offset,
            plane2_front: r.priority & 0x80 != 0,
            background: r.background,
            outside: r.outside,
        },
    };
    NgpVideoView::decode(chip, view.aperture, raster)
}

fn mcu(system: &System<Ngp>) -> NgpMcuView {
    let v: McuView = system.ngp_mcu_view();
    let dma = system.ngp_dma_channels();
    let rtc = system.ngp_rtc_view();
    NgpMcuView {
        irq: NgpIrq {
            pending: v.irq.pending,
            levels: v.irq.levels,
            iimc: v.irq.iimc,
            dma_vectors: v.irq.dma_vectors,
            pins: v.irq.pins,
        },
        timers: NgpTimers {
            run: v.timers.run,
            phase: v.timers.phase,
            pairs: v.timers.pairs.map(pair),
            wide: v.timers.wide.map(wide),
            flip_flops: v.timers.control,
            buffers: v.timers.trdc,
            t45_control: v.timers.t45cr,
            inputs: v.timers.inputs,
            z80_irq: v.timers.z80_irq,
        },
        dma: core::array::from_fn(|i| NgpDmaChannel {
            channel: u8::try_from(i).unwrap_or(0),
            source: dma[i].source,
            destination: dma[i].destination,
            count: dma[i].count,
            mode: dma[i].mode,
            selector: v.irq.dma_vectors[i],
        }),
        adc: NgpAdc {
            mode: v.adc.mode,
            channel: v.adc.channel,
            remaining: v.adc.remaining,
            end: v.adc.end,
            results: v.adc.results,
        },
        serial: v.serial.map(|s| NgpSerial {
            control: s.control,
            mode: s.mode,
            baud: s.baud,
            queued: s.queued,
            remaining: s.remaining,
            stop: s.stop,
        }),
        gear: v.gear,
        wdmod: v.wdmod,
        watchdog_running: v.watchdog,
        watchdog_elapsed: v.watchdog_elapsed,
        watchdog_period: v.watchdog_period,
        open_drain: v.open_drain,
        gated: v.gated,
        rtc: NgpRtcView {
            control: rtc.control,
            calendar: rtc.calendar,
            alarm: rtc.alarm,
            alarm_selected: rtc.alarm_selected,
            alarm_line: rtc.alarm_line,
        },
    }
}

fn pair(p: PairView) -> NgpTimerPair {
    NgpTimerPair {
        mode: p.mode,
        count: p.count,
        compare: p.compare,
        buffer: p.buffer,
        suspended: p.suspended,
        output: p.ff,
    }
}

fn wide(w: WideView) -> NgpTimerWide {
    NgpTimerWide {
        mode: w.mode,
        control: w.control,
        count: w.count,
        compare: w.compare,
        buffer: w.buffer,
        capture: w.capture,
        output: w.output,
        ff5: w.ff5,
    }
}

fn sound(s: &SoundSnapshot) -> NgpSoundView {
    let voice = |i: usize, kind: NgpVoice| NgpVoiceState {
        voice: kind,
        period: match i {
            0..=2 => s.tone_periods[i],
            _ => s.noise_period,
        },
        countdown: match i {
            0..=2 => s.tone_countdowns[i],
            _ => s.noise_countdown,
        },
        gate: s.gates[i],
        attenuation: [s.attenuation[0][i], s.attenuation[1][i]],
        level_q24: [s.level_q24[0][i], s.level_q24[1][i]],
    };
    NgpSoundView {
        selection: s.selection,
        voices: [
            voice(0, NgpVoice::Tone0),
            voice(1, NgpVoice::Tone1),
            voice(2, NgpVoice::Tone2),
            voice(3, NgpVoice::Noise),
        ],
        noise_control: s.noise_control,
        lfsr: s.lfsr,
        dac: s.dac,
        dac_q24: s.dac_q24,
        psg_selected: s.psg_selected,
    }
}

fn flash(chip: FlashChip) -> NgpFlashChip {
    let state = chip.state;
    NgpFlashChip {
        select: u8::try_from(chip.select).unwrap_or(0),
        base: FLASH_BASE.get(chip.select).copied().unwrap_or(0),
        megabits: chip.megabits,
        manufacturer: chip.manufacturer,
        device: chip.device,
        writable: chip.writable,
        phase: match state.phase {
            CommandPhase::Array => NgpFlashPhase::Array,
            CommandPhase::Unlocked1 => NgpFlashPhase::Unlocked1,
            CommandPhase::Unlocked2 => NgpFlashPhase::Unlocked2,
            CommandPhase::Program => NgpFlashPhase::Program,
            CommandPhase::EraseSetup => NgpFlashPhase::EraseSetup,
            CommandPhase::EraseUnlocked1 => NgpFlashPhase::EraseUnlocked1,
            CommandPhase::EraseConfirm => NgpFlashPhase::EraseConfirm,
        },
        autoselect: state.autoselect,
        acknowledge: state.acknowledge,
        busy: match state.busy {
            Busy::Idle => NgpFlashBusy::Idle,
            Busy::Program { offset, data } => NgpFlashBusy::Program { offset, data },
            Busy::Erase { block } => NgpFlashBusy::Erase { block },
        },
        deadline: state.deadline,
        stalled: state.stalled,
        blocks: chip
            .blocks
            .into_iter()
            .map(|b| NgpFlashBlock {
                index: b.index,
                start: b.start,
                len: b.len,
                protected: b.protected,
                dirty: b.dirty,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::ngp::{NgpDebugSession, NgpRun, TLCS900H};
    use alloc::{vec, vec::Vec};
    use core::num::NonZeroU64;
    use top_core::{
        System, Time,
        ngp::{BIOS_LEN, Model, NgpExt},
    };
    use top_host_api::{
        DebugError, NgpBiosForm, NgpChip, NgpFlashBusy, NgpFlashPhase, NgpMixControl, NgpProbeExt,
        Probe,
    };

    const START: u32 = 0xff_0000;
    const SWI_HANDLER: u32 = 0xff_0040;
    const END: Time = Time::ngp(65_536);

    /// Writes the registers each viewer shows, then loops.
    const SETUP: &[u8] = &[
        0x47, 0x00, 0x60, 0x00, 0x00, // LD XSP,6000h
        0xf1, 0x32, 0x80, 0x00, 0x12, // LD (8032h),#12h  plane 1 scroll X
        0xf1, 0x33, 0x80, 0x00, 0x34, // LD (8033h),#34h  plane 1 scroll Y
        0xf1, 0x02, 0x80, 0x00, 0x08, // LD (8002h),#08h  window origin X
        0xf0, 0x70, 0x00, 0x34, // LD (70h),#34h    INT0 level 4, INTAD level 3
        0xf0, 0xa1, 0x00, 0x8a, // LD (A1h),#8Ah    left tone 0 period, low bits
        0xf0, 0xa1, 0x00, 0x04, // LD (A1h),#04h    left tone 0 period, high bits
        0xf0, 0xa0, 0x00, 0x93, // LD (A0h),#93h    right attenuation of tone 0
        0xf0, 0xa1, 0x00, 0x9c, // LD (A1h),#9Ch    left attenuation of tone 0
        0xf0, 0xa2, 0x00, 0x80, // LD (A2h),#80h    right DAC
        0xf0, 0xa3, 0x00, 0x20, // LD (A3h),#20h    left DAC
        0x68, 0xfe, // JR T,$
    ];

    /// Calls system call 7 (`VECT_FLASHALLERS`, chip 7) with `SWI 1`.
    const CALLER: &[u8] = &[
        0x47, 0x00, 0x60, 0x00, 0x00, // LD XSP,6000h
        0x17, 0x03, // LDF 3
        0x40, 0x07, 0x07, 0x00, 0x00, // LD XWA,00000707h
        0xf9, // SWI 1
        0x68, 0xfe, // JR T,$
    ];
    /// The handler leaves a status in RA3 and returns.
    const HANDLER: &[u8] = &[
        0x21, 0x77, // LD A,#77h (code 0x21 is the low byte, 0x20 is the second)
        0x07, // RETI
    ];

    fn session(model: Model, program: &[u8]) -> NgpDebugSession {
        let mut bios = vec![0; BIOS_LEN];
        bios[..program.len()].copy_from_slice(program);
        let handler = (SWI_HANDLER & 0xffff) as usize;
        bios[handler..handler + HANDLER.len()].copy_from_slice(HANDLER);
        bios[0xff00..0xff04].copy_from_slice(&START.to_le_bytes());
        // `SWI 1` takes its vector at offset 4.
        bios[0xff04..0xff08].copy_from_slice(&SWI_HANDLER.to_le_bytes());
        let mut cart = vec![0; 0x8_0000];
        cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
        cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
        // The header byte at 0x23 marks a colour game. A monochrome console gets a mono one.
        cart[35] = if model == Model::Ngpc { 16 } else { 0 };
        cart[36..48].copy_from_slice(b"TOPEMU DEBUG");
        NgpDebugSession::new(
            System::ngp_testboot(model, bios.into(), cart.into(), NonZeroU64::MIN).unwrap(),
        )
    }

    fn reached(session: &mut NgpDebugSession, until: Time) {
        let run = session.run_until(until);
        assert!(matches!(run, NgpRun::Reached(_)), "{run:?}");
    }

    #[test]
    fn the_viewers_show_what_the_program_wrote() {
        let mut session = session(Model::Ngpc, SETUP);
        reached(&mut session, END);
        let view = session.ngp_view().unwrap();

        // Graphics: the registers sit in the aperture as stored, and the chip's own defaults
        // show where nothing was written.
        assert_eq!(view.video.chip, NgpChip::K2ge);
        assert_eq!(view.video.planes[0].scroll, [0x12, 0x34]);
        assert_eq!(view.video.planes[1].scroll, [0, 0]);
        assert_eq!(view.video.window.origin, [8, 0]);
        assert_eq!(view.video.window.size, [0xff, 0xff]);
        assert_eq!(view.video.raster.terminal, 198);
        assert_eq!(view.video.sprites.len(), 64);
        assert_eq!(view.video.patterns.len(), 16 * 512);

        // Peripherals: the levels are write-only registers the controller still holds.
        let irq = view.mcu.irq;
        assert_eq!((irq.levels[0], irq.levels[1]), (4, 3));
        assert_eq!((irq.levels[22], irq.levels[23]), (7, 7));
        assert_eq!(view.mcu.dma.map(|c| c.selector), [0; 4]);
        assert!(view.mcu.watchdog_enabled());

        // Sound: the left port owns the tone periods, both ports their attenuation.
        let tone = view.sound.voices[0];
        assert_eq!(tone.period, 0x4a);
        assert_eq!(tone.attenuation, [12, 3]);
        assert_eq!(view.sound.dac, [0x20, 0x80]);
        assert!(view.sound.dac_q24[0] > 0 && view.sound.dac_q24[0] < view.sound.dac_q24[1]);
        // No program selected the PSG, so the mixer is on the DAC path.
        assert!(!view.sound.psg_selected);
        assert_eq!(
            view.sound.mixed_q24(NgpMixControl::default()),
            view.sound.dac_q24
        );

        // Flash: a 4 Mbit cartridge fits one chip at select 0, with all 11 blocks unchanged.
        assert!(view.flash.chips[1].is_none());
        let chip = view.flash.chips[0].clone().expect("a chip at select 0");
        assert_eq!((chip.select, chip.base, chip.megabits), (0, 0x20_0000, 4));
        assert_eq!(chip.blocks.len(), 11);
        assert_eq!((chip.dirty_blocks(), chip.protected_blocks()), (0, 0));
        assert_eq!(chip.phase, NgpFlashPhase::Array);
        assert_eq!(chip.busy, NgpFlashBusy::Idle);
        assert!(chip.writable && !chip.stalled && chip.deadline.is_none());
    }

    #[test]
    fn a_monochrome_console_has_no_colour_palettes() {
        let mut session = session(Model::Ngp, SETUP);
        reached(&mut session, END);
        let video = session.ngp_view().unwrap().video;
        assert_eq!(video.chip, NgpChip::K1ge);
        assert!(!video.compatibility);
        assert!(video.palettes.window.iter().all(|&w| w == 0));
        assert_eq!(video.planes[0].scroll, [0x12, 0x34]);
    }

    #[test]
    fn taking_a_view_changes_nothing() {
        let mut viewed = session(Model::Ngpc, SETUP);
        let mut plain = session(Model::Ngpc, SETUP);
        let half = Time::ngp(20_000);
        reached(&mut viewed, half);
        reached(&mut plain, half);
        for _ in 0..3 {
            viewed.ngp_view().unwrap();
        }
        reached(&mut viewed, END);
        reached(&mut plain, END);
        assert_eq!(viewed.cut(), plain.cut());
        assert_eq!(
            viewed.registers(TLCS900H).unwrap(),
            plain.registers(TLCS900H).unwrap()
        );
        assert_eq!(viewed.ngp_view().unwrap(), plain.ngp_view().unwrap());
    }

    #[test]
    fn the_bios_log_records_a_call_and_its_result() {
        let mut session = session(Model::Ngpc, CALLER);
        assert_eq!(session.ngp_bios_log_tracking(), Some(false));
        assert_eq!(session.ngp_bios_log_view(), Err(DebugError::Unavailable));
        assert_eq!(session.clear_ngp_bios_log(), Err(DebugError::Unavailable));

        session.set_ngp_bios_log(true).unwrap();
        assert_eq!(session.ngp_bios_log_tracking(), Some(true));
        reached(&mut session, END);
        let log = session.ngp_bios_log_view().unwrap();
        assert_eq!(log.calls.len(), 1, "{log:?}");
        let call = &log.calls[0];
        assert_eq!(call.form, NgpBiosForm::Swi);
        assert_eq!(call.pc, START + 0x0c);
        assert_eq!((call.id, call.name), (7, Some("VECT_FLASHALLERS")));
        let args: Vec<_> = call.arguments.iter().map(|v| (v.name, v.value)).collect();
        assert_eq!(args, [("chip", 7)]);
        let returned = call.returned.as_ref().expect("the handler returned");
        assert!(returned.at > call.at);
        let outputs: Vec<_> = returned.outputs.iter().map(|v| (v.name, v.value)).collect();
        assert_eq!(outputs, [("status", 0x77)]);

        // Clearing starts a new epoch with an empty log, and turning it off releases it.
        let epoch = log.epoch;
        session.clear_ngp_bios_log().unwrap();
        let cleared = session.ngp_bios_log_view().unwrap();
        assert!(cleared.calls.is_empty());
        assert_ne!(cleared.epoch, epoch);
        session.set_ngp_bios_log(false).unwrap();
        assert_eq!(session.ngp_bios_log_tracking(), Some(false));
        assert_eq!(session.ngp_bios_log_view(), Err(DebugError::Unavailable));
    }

    #[test]
    fn logging_calls_leaves_the_run_unchanged() {
        let mut logged = session(Model::Ngpc, CALLER);
        let mut plain = session(Model::Ngpc, CALLER);
        logged.set_ngp_bios_log(true).unwrap();
        reached(&mut logged, END);
        reached(&mut plain, END);
        assert_eq!(logged.cut(), plain.cut());
        assert_eq!(
            logged.registers(TLCS900H).unwrap(),
            plain.registers(TLCS900H).unwrap()
        );
    }
}
