// SPDX-License-Identifier: MPL-2.0
use super::*;
use std::time::Instant;
use top_sound_rig::{MdWrite, TimedWrite};

const LONG_PLAYBACK: u64 = CAPACITY as u64 + 512;

fn tone(freq: u8, pal: bool, end: u64) -> EditorGeneration {
    let events = [
        (0, 0x80 | freq),
        (0, 0x03),
        (0, 0x90),
        (173, 0x94),
        (380, 0x91),
    ]
    .into_iter()
    .enumerate()
    .map(|(seq, (sample, value))| TimedWrite {
        tick: sample_tick(sample, pal),
        seq: seq as u64,
        write: MdWrite::PsgWrite { value },
    })
    .collect();
    EditorGeneration::new(Arc::new(EventLog::new(events).unwrap()), pal, end).unwrap()
}

fn direct(generation: &EditorGeneration) -> Vec<[i16; 2]> {
    let mut frames = Vec::new();
    generation
        .events
        .rig()
        .replay_window(0..generation.end_tick, |_, frame| frames.push(frame));
    frames
}

fn wait_for_fill(ring: &Ring, count: usize) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let fill = ring.observed_fill();
        if fill >= count {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "editor audio queue stalled at {fill} frames while waiting for {count}"
        );
        thread::sleep(Duration::from_millis(1));
    }
}

// Fake device just before device gain, resampling, and underrun processing.
fn collect(ring: &Ring, count: usize, pull_size: usize) -> Vec<[i16; 2]> {
    let mut frames = vec![[0; 2]; count];
    for block in frames.chunks_mut(pull_size) {
        wait_for_fill(ring, block.len());
        let gate = ring.gate();
        assert_eq!(ring.pop(gate, block), block.len());
    }
    frames
}

#[test]
fn canonical_pcm_matches_the_direct_rig_at_varied_block_sizes() {
    for pal in [false, true] {
        for block_size in [1, 17, 256, 511] {
            let generation = tone(9, pal, 1_938);
            let expected = direct(&generation);
            let (mut worker, _output) =
                EditorAudio::spawn_with_block_size(MasterVolume::default(), block_size).unwrap();
            worker.set_master_volume(MasterVolume::new(180, true));
            worker.play(generation, 119).unwrap();
            assert!(expected.iter().any(|frame| *frame != [0; 2]));
            assert_eq!(
                collect(&worker.ring, expected.len() - 119, 87),
                expected[119..]
            );
        }
    }
}

#[test]
fn generation_swap_discards_the_pending_audio_and_replays_to_the_new_cursor() {
    let (mut worker, _output) = EditorAudio::spawn(MasterVolume::default()).unwrap();
    worker.play(tone(5, false, LONG_PLAYBACK), 0).unwrap();
    wait_for_fill(&worker.ring, CAPACITY);

    let generation = tone(7, true, 896);
    let expected = direct(&generation);
    worker.play(generation, 173).unwrap();
    assert_eq!(
        collect(&worker.ring, expected.len() - 173, 57),
        expected[173..]
    );
    worker.seek(379).unwrap();
    assert_eq!(
        collect(&worker.ring, expected.len() - 379, 73),
        expected[379..]
    );
}

#[test]
fn stop_flushes_pending_pcm_and_silences_the_device() {
    let (mut worker, mut output) = EditorAudio::spawn(MasterVolume::default()).unwrap();
    worker.play(tone(4, false, LONG_PLAYBACK), 0).unwrap();
    wait_for_fill(&worker.ring, CAPACITY);
    let mut frames = [[0; 2]; 64];
    output.pull(&mut frames);
    assert!(frames.iter().any(|frame| *frame != [0; 2]));

    worker.stop().unwrap();
    assert_eq!(worker.ring.observed_fill(), 0);
    output.pull(&mut frames);
    assert_eq!(frames, [[0; 2]; 64]);
}

#[test]
fn loop_wrap_resets_chip_history_and_disabling_it_drains_the_pending_frames() {
    let (mut worker, mut output) = EditorAudio::spawn(MasterVolume::default()).unwrap();
    let generation = tone(4, false, 113);
    let expected = direct(&generation);
    worker.set_loop(true).unwrap();
    worker.play(generation, 107).unwrap();

    let mut repeated = expected[107..].to_vec();
    repeated.extend(expected.iter().cycle().take(400));
    assert_eq!(collect(&worker.ring, repeated.len(), 51), repeated);

    // End the next loop exactly at the write cursor, with a full queue.
    let generation = tone(4, false, BLOCK_FRAMES as u64);
    let expected = direct(&generation).repeat(CAPACITY / BLOCK_FRAMES);
    worker.play(generation, 0).unwrap();
    wait_for_fill(&worker.ring, CAPACITY);
    worker.set_loop(false).unwrap();
    assert_eq!(collect(&worker.ring, CAPACITY, 73), expected);
    assert_eq!(Ring::mode(worker.ring.gate()), DRAINING);
    let mut frames = [[1; 2]; 5];
    output.pull(&mut frames);
    assert_eq!(frames, [[0; 2]; 5]);
}

#[test]
fn shutdown_joins_without_a_consumer_and_flushes_the_full_ring() {
    let (mut worker, mut output) = EditorAudio::spawn(MasterVolume::default()).unwrap();
    worker.play(tone(4, false, LONG_PLAYBACK), 0).unwrap();
    wait_for_fill(&worker.ring, CAPACITY);

    let ring = worker.ring.clone();
    drop(worker);
    assert_eq!(ring.observed_fill(), 0);
    let mut frames = [[1; 2]; 16];
    output.pull(&mut frames);
    assert_eq!(frames, [[0; 2]; 16]);
}

#[test]
fn song_loop_pcm_matches_offline_across_fractional_wraps() {
    use top_music::{Id, RenderProfile, compiler, format, render};

    let mut song = format::read_song(include_str!(
        "../../../../top-music/tests/fixtures/groove.topsong"
    ))
    .unwrap();
    song.subsongs[0].patterns[9].get_mut(&Id(1)).unwrap()[3].effects[0]
        .as_mut()
        .unwrap()
        .value = 1;
    for profile in [RenderProfile::Ntsc, RenderProfile::Pal] {
        song.render_profile = profile;
        let compiled = compiler::compile(&song, 0, compiler::Options::default()).unwrap();
        let start = compiled.driver.loop_tick().unwrap() as u64 * profile.field_mclk() * 3;
        assert!(start > 0);
        let events = Arc::new(compiled.events);
        let expected = render::Renderer::new(
            &song,
            0,
            render::Options {
                loops: NonZeroU32::new(4).unwrap(),
                ..Default::default()
            },
        )
        .unwrap()
        .render(None)
        .unwrap();
        for block_size in [17, 256, 511] {
            let (mut worker, _output) =
                EditorAudio::spawn_with_block_size(MasterVolume::default(), block_size).unwrap();
            let generation = EditorGeneration::from_ticks(
                events.clone(),
                profile == RenderProfile::Pal,
                compiled.driver.end_time(),
                Some(start),
            )
            .unwrap();
            worker.set_loop(true).unwrap();
            worker.play(generation, 0).unwrap();
            assert!(
                collect(&worker.ring, expected.len(), 631) == expected,
                "{profile:?} block {block_size}"
            );
        }
    }
}

#[test]
fn device_gain_is_applied_after_canonical_pcm() {
    let generation = tone(9, false, LONG_PLAYBACK);
    let mut canonical = direct(&generation);
    canonical.truncate(1024);
    let volume = MasterVolume::new(40, false);
    let expected: Vec<_> = canonical
        .iter()
        .map(|&frame| frame.map(|sample| volume.sample(sample, AudioFamily::MegaDrive)))
        .collect();
    let (mut worker, output) = EditorAudio::spawn(volume).unwrap();
    let mut output = output.without_dc_blocker();
    worker.play(generation, 0).unwrap();
    wait_for_fill(&worker.ring, CAPACITY);
    let mut device = vec![[0; 2]; expected.len()];
    output.pull(&mut device);
    assert_ne!(canonical, expected);
    assert_eq!(device, expected);
}

#[test]
fn hardware_preview_feeds_the_editor_ring_and_stops() {
    let song = top_music::format::read_song(include_str!(
        "../../../../top-music/tests/fixtures/dac.topsong"
    ))
    .unwrap();
    let compiled =
        top_music::compiler::compile(&song, 0, top_music::compiler::Options::default()).unwrap();
    let end = compiled.driver.end_time();
    let rom = top_music::rom::export(&song, 0, None).unwrap();
    let preview = HardwarePreview::new(rom, true, end, None).unwrap();
    let (mut worker, _output) = EditorAudio::spawn(MasterVolume::default()).unwrap();
    worker.play_hardware(preview).unwrap();
    let pcm = collect(&worker.ring, 5_000, 256);
    assert!(pcm.iter().any(|frame| *frame != [0; 2]));
    assert!(worker.take_error().is_none());
    worker.stop().unwrap();
    assert_eq!(worker.frames_delivered(), 0);
    assert_eq!(worker.ring.observed_fill(), 0);
}

#[test]
fn game_gear_transport_matches_the_board_rig() {
    let board = SmsAudioBoard::GameGear;
    let log = Arc::new(
        EventLog::new(
            [
                SmsWrite::GgStereo { value: 0x10 },
                SmsWrite::PsgWrite { value: 0x8e },
                SmsWrite::PsgWrite { value: 0x07 },
                SmsWrite::PsgWrite { value: 0x90 },
            ]
            .into_iter()
            .enumerate()
            .map(|(seq, write)| TimedWrite {
                tick: seq as u64 * 3900,
                seq: seq as u64,
                write,
            })
            .collect(),
        )
        .unwrap(),
    );
    let end = sample_tick_hz(4096, board.ticks_per_second());
    let generation =
        EditorGeneration::from_events(EditorEvents::Sms(log.clone(), board), end, None).unwrap();
    let mut expected = Vec::new();
    SmsRig::new(log.as_ref(), board).render_until(end, |_, pcm| expected.push(pcm));
    assert!(expected.iter().any(|frame| frame[0] != 0));
    assert!(expected.iter().all(|frame| frame[1] == 0));
    let (mut worker, _output) =
        EditorAudio::spawn_with_block_size(MasterVolume::default(), 121).unwrap();
    worker.play(generation, 0).unwrap();
    assert_eq!(collect(&worker.ring, expected.len(), 137), expected);
}
