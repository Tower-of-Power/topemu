// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::{
    Play, RunOutcome, System, Time,
    av::{AudioSink, PcmBatch, audio_digest},
    tdo::{AUDIO_RATE, ROM_LEN, Tdo, TdoConfig, TdoFirmware, TdoProfile, prelude::*},
};
use top_host_api::{TdoAudioChannelControl, TdoAudioMeter, TdoAudioMixControl, TdoAudioSignal};

use super::{measure, tdo_audio_view};

fn synthetic_system() -> System<Tdo> {
    let clio = 0x0340_0000;
    let madam = 0x0330_0000;
    let mut arm: Vec<u32> = vec![
        0xe51f_f004, // ldr pc, [pc, #-4]
        0x0300_0008, // Execute from permanent ROM mapping.
    ];
    let mut store = |address, value| {
        arm.extend([
            0xe59f_0008, // ldr r0, [pc, #8]
            0xe59f_1008, // ldr r1, [pc, #8]
            0xe580_1000, // str r1, [r0]
            0xea00_0001, // b past both literals
            address,
            value,
        ]);
    };
    for offset in [0, 4, 8] {
        store(0x0400 + offset, 0x2000_2000);
    }
    store(madam + 0x04c0, 0x0400); // EI12 current address.
    store(madam + 0x04c4, 8); // Three words, then end of data.
    store(clio + 0x0050, 1 << 28); // EI12 end-of-loop IRQ mode.
    store(clio + 0x0304, (1 << 12) | (1 << 17)); // Enable EI12 and idle EO1.
    store(clio + 0x17d0, 0x5a5a); // Host semaphore.

    // Synthetic DSPP program in packed N-memory words.
    for (offset, word) in [
        (0x00, 0x9900_80f0), // Pop empty EI0 into I[0x100].
        (0x04, 0x9bfe_e200), // DAC left = +4096.
        (0x08, 0x9bff_fe00), // DAC right = -4096.
        (0x0c, 0x9bf3_c300), // Push +768 into EO3.
        (0x10, 0x9bfd_c008), // Set EO3 flush.
        (0x14, 0x8380_8380), // Sleep until the next frame.
    ] {
        store(clio + 0x1800 + offset, word);
    }
    store(clio + 0x0024, 0xc002_0f0f); // Enable 44,100 Hz digital output.
    store(clio + 0x17fc, 1); // Run DSPP.
    arm.push(0xeaff_fffe); // b .

    let mut rom = vec![0; ROM_LEN];
    for (bytes, word) in rom.chunks_exact_mut(4).zip(arm) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let firmware = TdoFirmware::synthetic(rom.into_boxed_slice(), None).unwrap();
    System::tdo_power_on(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        firmware,
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Pcm {
    first: Option<u64>,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, AUDIO_RATE);
        let first = *self.first.get_or_insert(batch.first);
        assert_eq!(
            batch.first,
            first + u64::try_from(self.frames.len()).unwrap()
        );
        self.frames.extend_from_slice(batch.frames);
    }
}

fn positional(system: &System<Tdo>) -> Vec<u8> {
    let mut bytes = vec![0; system.tdo_positional_len()];
    system
        .tdo_save_positional(&mut bytes, &mut system.state_scratch())
        .unwrap();
    bytes
}

#[test]
fn observing_and_toggling_controls_preserves_canonical_state_and_audio() {
    let mut observed = synthetic_system();
    let mut baseline = synthetic_system();
    let mut observed_pcm = Pcm::default();
    let mut baseline_pcm = Pcm::default();
    let mut observed_slot = observed.slot();
    let mut baseline_slot = baseline.slot();
    let period = u64::from(observed.tdo_timebase().cdda_pair());
    let mut mix = TdoAudioMixControl::default();

    // Leave time for the ARM upload, FIFO overflow and steady-state DAC output.
    for frame in 1..=24 {
        let target = Time::tdo(frame * period);
        assert_eq!(
            observed.tdo_run_until_audio(&mut Play, target, &mut observed_slot, &mut observed_pcm),
            RunOutcome::Reached(target)
        );
        assert_eq!(
            baseline.tdo_run_until_audio(&mut Play, target, &mut baseline_slot, &mut baseline_pcm),
            RunOutcome::Reached(target)
        );
        mix.ei[12].solo = frame & 1 != 0;
        mix.eo[3].solo = frame & 2 != 0;
        mix.eo[3].muted = frame & 4 != 0;
        mix.dac[0].muted = frame & 8 != 0;
        let _ = tdo_audio_view(&observed).monitor(&mix);
        assert!(
            positional(&observed) == positional(&baseline),
            "frame {frame}"
        );
    }

    assert!(baseline_pcm.frames.contains(&[4096, -4096]));
    assert_eq!(
        audio_digest(observed_pcm.first.unwrap(), &observed_pcm.frames).unwrap(),
        audio_digest(baseline_pcm.first.unwrap(), &baseline_pcm.frames).unwrap(),
    );
    assert_eq!(observed_pcm, baseline_pcm);
}

#[test]
fn snapshot_reads_live_fifos_and_projects_dac_and_fifo_monitoring() {
    let mut system = synthetic_system();
    let end = Time::tdo(24 * u64::from(system.tdo_timebase().cdda_pair()));
    let mut slot = system.slot();
    assert_eq!(
        system.tdo_run_until_audio(&mut Play, end, &mut slot, &mut Pcm::default()),
        RunOutcome::Reached(end)
    );
    let snapshot = tdo_audio_view(&system);
    assert_eq!(snapshot.cut, end);
    assert!(snapshot.dspp.running && snapshot.dspp.sleeping);
    assert!(!snapshot.dspp.overrun);
    assert_eq!(snapshot.dspp.nr, 0x8380);
    assert_eq!(snapshot.dspp.semaphore, 0x0008_5a5a);
    assert!(snapshot.audout_enabled);
    assert!(snapshot.ei[0].underflow);
    assert_eq!(snapshot.ei[12].fill, 6);
    assert!(snapshot.ei[12].end_of_dma && snapshot.ei[12].dma_eol_mode);
    assert!(!snapshot.ei[12].dma.enabled);
    assert!(snapshot.eo[1].dma.enabled);
    assert_eq!(snapshot.eo[3].fill, 8);
    assert!(snapshot.eo[3].overflow && snapshot.eo[3].flush && snapshot.eo[3].dma.requested);

    let mut mix = TdoAudioMixControl::default();
    let full = snapshot.monitor(&mix);
    assert_eq!(full.stereo, [4096, -4096]);
    assert_eq!(
        full.ei[12].signal.meter,
        TdoAudioMeter {
            peak: 8192,
            rms: 8192
        }
    );
    assert_eq!(
        full.eo[3].signal.meter,
        TdoAudioMeter {
            peak: 768,
            rms: 768
        }
    );

    mix.dac[1].muted = true;
    assert_eq!(snapshot.monitor(&mix).stereo, [4096, 0]);
    mix.dac[0].solo = true;
    mix.ei[12].solo = true;
    mix.eo[3].solo = true;
    mix.ei[12].muted = true;
    let projected = snapshot.monitor(&mix);
    assert_eq!(projected.stereo, [4864, 768]);
    assert_eq!(projected.ei[12].signal, TdoAudioSignal::default());
    assert!(!projected.ei[12].audible && !projected.dac[1].audible);
    assert_eq!(projected.eo[3], full.eo[3]);

    mix.ei[12].muted = false;
    assert_eq!(snapshot.monitor(&mix).stereo, [13_056, 8960]);
}

#[test]
fn every_channel_respects_all_mute_and_solo_combinations() {
    let cases = [(false, false), (true, false), (false, true), (true, true)];
    let mut snapshot = tdo_audio_view(&synthetic_system());
    let signal = TdoAudioSignal {
        sample: i16::MIN,
        meter: TdoAudioMeter {
            peak: 32_768,
            rms: 32_768,
        },
    };
    for channel in &mut snapshot.ei {
        channel.signal = signal;
    }
    for channel in &mut snapshot.eo {
        channel.signal = signal;
    }
    snapshot.dac.fill(signal);

    for index in 0..19 {
        for (muted, solo) in cases {
            let mut mix = TdoAudioMixControl::default();
            *mix.ei
                .iter_mut()
                .chain(&mut mix.eo)
                .chain(&mut mix.dac)
                .nth(index)
                .unwrap() = TdoAudioChannelControl { muted, solo };
            let monitor = snapshot.monitor(&mix);
            for (other, channel) in monitor
                .ei
                .iter()
                .chain(&monitor.eo)
                .chain(&monitor.dac)
                .enumerate()
            {
                let audible = if other == index { !muted } else { !solo };
                assert_eq!(channel.audible, audible);
                assert_eq!(
                    channel.signal,
                    if audible {
                        signal
                    } else {
                        TdoAudioSignal::default()
                    }
                );
            }
        }
    }

    let mut mix = TdoAudioMixControl::default();
    mix.ei.fill(TdoAudioChannelControl {
        muted: false,
        solo: true,
    });
    assert_eq!(snapshot.monitor(&mix).stereo, [i16::MIN; 2]);
}

#[test]
fn meters_use_integer_pcm_magnitudes_and_floor_rms() {
    assert_eq!(measure(core::iter::empty()), TdoAudioMeter::default());
    assert_eq!(
        measure([i16::MIN, 0].into_iter()),
        TdoAudioMeter {
            peak: 32_768,
            rms: 23_170
        },
    );
    assert_eq!(
        measure([i16::MIN; 8].into_iter()),
        TdoAudioMeter {
            peak: 32_768,
            rms: 32_768
        },
    );
}
