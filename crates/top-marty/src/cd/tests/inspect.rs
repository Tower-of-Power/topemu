// SPDX-License-Identifier: MPL-2.0
//! DBG5 on a controller with synthetic tracks. The machine has no disc yet.

use super::*;

#[test]
fn marty_dbg5_answer_ring_starts_at_the_next_byte_across_wrap() {
    let mut cd = Drive::new(false);
    for _ in 0..255 {
        answer(&mut cd, 0xa0);
    }
    for command in [0xa0, 0xbf] {
        send(&mut cd, command);
        finish(&mut cd);
    }
    assert_eq!(cd.read(0x04c2), 0);
    let before = cd.cd;
    let view = cd.inspect();
    assert_eq!(view.answers[0], [9, 0, 0]);
    assert_eq!(view.answers[1], [1, 9, 0, 0]);
    let bytes = view.answers.concat();
    assert_eq!(cd.cd, before);
    for byte in bytes {
        assert_eq!(cd.read(0x04c2), byte);
    }
    assert!(cd.inspect().answers.concat().is_empty());
}

#[test]
fn marty_dbg5_sector_window_follows_pio_dma_and_early_terminal_count() {
    for (command, start, end) in [
        (READ_MODE_1, 16, 2064),
        (READ_MODE_2, 16, 2352),
        (READ_RAW, 12, 2352),
    ] {
        let mut cd = Drive::new(true);
        read(&mut cd, command | BOTH, 152, 157);
        let view = cd.inspect();
        assert_eq!(view.drive_command, command | BOTH);
        assert_eq!((view.frame, view.last_frame, view.pickup), (152, 157, 152));
        assert_eq!(view.pickup_at, sector_at(&cd));
        assert!(view.sector.is_none());
        finish(&mut cd);
        let sector = cd.inspect().sector.unwrap();
        assert_eq!(usize::from(sector.offset), start - 12);
        assert_eq!(sector.bytes, &raw(152)[start..end]);
        cd.write(0x04c6, START_PROCESSOR);
        assert_eq!(cd.read(0x04c4), raw(152)[start]);
        let before = cd.cd;
        let rest = cd.inspect().sector.unwrap();
        assert_eq!(usize::from(rest.offset), start - 11);
        assert_eq!(rest.bytes, &raw(152)[start + 1..end]);
        assert_eq!(cd.cd, before);
        assert_eq!(by_processor(&mut cd), raw(152)[start + 1..end]);
        assert!(cd.inspect().sector.is_none());
        finish(&mut cd);
        cd.write(0x04c6, START_DMA);
        assert_eq!(cd.dma_read(true).to_le_bytes(), raw(153)[start..start + 2]);
        // Two more sectors pass while this DMA transfer holds a buffer slot.
        cd.advance(cd.now + 2 * CD_SECTOR);
        let view = cd.inspect();
        assert_eq!((view.frame, view.place), (153, 154));
        assert_eq!(view.sector.unwrap().bytes, &raw(153)[start + 2..end]);
        assert!(cd.dma_request());
        cd.dma_terminal_count();
        let view = cd.inspect();
        assert!(view.sector.is_none());
        assert_eq!((view.frame, view.pickup), (154, 156));
        assert!(!cd.dma_request());
    }
}

#[test]
fn marty_dbg5_seek_and_paused_audio_keep_distinct_positions() {
    let mut cd = audio::mixed();
    read(&mut cd, SEEK | BOTH, 175, 0);
    let arrival = cd.next_event();
    let view = cd.inspect();
    assert_eq!(view.place, 175);
    assert_eq!(view.seek_arrival, arrival);
    send(&mut cd, DRIVE_STATE | BOTH);
    let view = cd.inspect();
    assert_eq!(view.active_command, DRIVE_STATE | BOTH);
    assert_eq!(view.drive_command, SEEK | BOTH);
    assert_eq!(view.answer_at, arrival);
    assert_eq!(view.seek_arrival, arrival);
    finish(&mut cd);
    assert_eq!(cd.inspect().seek_arrival, None);
    let start = audio::play(&mut cd, 330, 340, 1);
    assert!(!cd.inspect().audio.unwrap().loaded);
    cd.advance(start + CD_SECTOR);
    let before = cd.cd;
    let audio = cd.inspect().audio.unwrap();
    assert_eq!((audio.first, audio.frame, audio.end), (330, 331, 340));
    assert!(audio.loaded && audio.repeat && !audio.paused);
    assert_eq!(cd.cd, before);
    answer(&mut cd, PAUSE | WITH_ANSWER);
    let paused = cd.inspect().audio.unwrap();
    assert!(paused.paused && paused.loaded);
    assert_eq!(paused.frame, 331);
    cd.set_disc(false);
    assert!(cd.inspect().audio.is_none());
    assert_eq!(cd.inspect().place, 150);
}
