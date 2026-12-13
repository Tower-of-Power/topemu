// SPDX-License-Identifier: MPL-2.0
use super::*;
use egui::{Context, Event, Key, Modifiers, RawInput, Rect, pos2};

fn fixture() -> Song {
    format::read_song(include_str!(
        "../../../top-music/tests/fixtures/groove.topsong"
    ))
    .unwrap()
}

fn frame(music: &mut Music, ctx: &Context, events: Vec<Event>) -> grid::LayoutCount {
    let mut count = grid::LayoutCount::default();
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_max(pos2(0., 0.), pos2(1152., 720.))),
            focused: true,
            events,
            ..RawInput::default()
        },
        |ui| count = music.show(ui, Instant::now(), 0, false),
    );
    output.textures_delta.clear();
    count
}

fn press(key: Key, physical_key: Key) -> Vec<Event> {
    [true, false]
        .map(|pressed| Event::Key {
            key,
            physical_key: Some(physical_key),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        })
        .into()
}

#[test]
fn virtualizes_both_256_row_grids_and_reveals_keyboard_destinations() {
    let dir = tempfile::tempdir().unwrap();
    let mut music = Music::new(dir.path().join("backup"));
    music.project.song = blank(256);
    music.project.song.subsongs[0]
        .orders
        .resize(256, [Id(0); 10]);
    let ctx = Context::default();
    crate::install_fonts(&ctx);
    let count = frame(&mut music, &ctx, vec![]);
    assert!((1..40).contains(&count.pattern_rows), "{count:?}");
    assert!((1..15).contains(&count.order_rows), "{count:?}");

    frame(&mut music, &ctx, press(Key::End, Key::End));
    assert_eq!(music.cursor.row, 255);
    assert!(music.pattern.viewport.start > 4_000.);
    frame(&mut music, &ctx, press(Key::PageUp, Key::PageUp));
    assert!((200..255).contains(&music.cursor.row));
    frame(&mut music, &ctx, press(Key::Tab, Key::Tab));
    assert_eq!(music.cursor.channel, 1);
    frame(&mut music, &ctx, press(Key::Home, Key::Home));
    assert_eq!(music.cursor.row, 0);
    frame(&mut music, &ctx, press(Key::ArrowRight, Key::ArrowRight));
    assert_eq!(music.field, Field::Instrument);
}

#[test]
fn uses_physical_notes_auditions_and_clones_only_when_recording() {
    let dir = tempfile::tempdir().unwrap();
    let mut music = Music::new(dir.path().join("backup"));
    music.project.song.subsongs[0].orders.push([Id(0); 10]);
    let ctx = Context::default();
    crate::install_fonts(&ctx);
    frame(&mut music, &ctx, vec![]);
    frame(&mut music, &ctx, press(Key::W, Key::Z));
    assert!(
        music
            .take_actions()
            .contains(&Action::Audition(Note::Pitch(48), 0, Id(0)))
    );
    assert!(!music.project.dirty);
    music.record = true;
    frame(&mut music, &ctx, press(Key::A, Key::Q));
    let sub = &music.song().subsongs[0];
    assert_eq!(sub.orders[0][0], Id(1));
    assert_eq!(sub.orders[1][0], Id(0));
    assert_eq!(sub.patterns[0][&Id(0)][0].note, Note::Empty);
    assert_eq!(sub.patterns[0][&Id(1)][0].note, Note::Pitch(60));
    frame(&mut music, &ctx, press(Key::Equals, Key::Equals));
    assert_eq!(
        music.song().subsongs[0].patterns[0][&Id(1)][1].note,
        Note::Off
    );
    assert!(music.take_actions().contains(&Action::Changed));
}

#[test]
fn save_open_and_recover_named_and_untitled_projects() {
    let dir = tempfile::tempdir().unwrap();
    let named = dir.path().join("fixture.topsong");
    let unsaved = dir.path().join("recovery");
    let now = Instant::now();
    let mut music = Music::new(unsaved.clone());
    music.project.song = fixture();
    music.save_as(named.clone());
    let saved = music.song().clone();
    music.load(None, false, now);
    music.open(named.clone(), now);
    assert_eq!(*music.song(), saved);
    music.project.song.subsongs[0].speed = 8;
    music.changed(now);
    let backup = music.project.backup(Some(&named));
    music.autosave(now, false);
    assert!(!backup.exists());
    music.autosave(now + project::AUTOSAVE_INTERVAL, false);
    assert!(backup.is_file());
    assert_eq!(format::load_song(&named).unwrap(), saved);
    let mut reopen = Music::new(unsaved.clone());
    reopen.open(named.clone(), now);
    assert!(matches!(reopen.prompt, Some(Prompt::Restore(Some(_)))));
    reopen.load(Some(named.clone()), true, now);
    assert_eq!(reopen.song().subsongs[0].speed, 8);
    assert!(reopen.project.dirty);
    reopen.save_as(named);
    assert!(!backup.exists());

    music.load(None, false, now);
    music.project.song.subsongs[0].speed = 5;
    music.changed(now);
    music.autosave(now, true);
    let mut reopen = Music::new(unsaved);
    reopen.check_unsaved_recovery();
    assert!(matches!(reopen.prompt, Some(Prompt::Restore(None))));
    reopen.load(None, true, now);
    assert_eq!(reopen.song().subsongs[0].speed, 5);
}

#[test]
fn edits_hex_fields_and_keeps_shared_patterns_with_edit_all() {
    let dir = tempfile::tempdir().unwrap();
    let mut music = Music::new(dir.path().join("backup"));
    music.project.song.subsongs[0].orders.push([Id(0); 10]);
    music.clone_on_edit = false;
    music.record = true;
    music.step = 0;
    let ctx = Context::default();
    crate::install_fonts(&ctx);
    frame(&mut music, &ctx, vec![]);
    let keys = [
        Key::Z,
        Key::ArrowRight,
        Key::Num0,
        Key::Num0,
        Key::ArrowRight,
        Key::Num4,
        Key::Num0,
        Key::ArrowRight,
        Key::A,
        Key::Num0,
        Key::Num4,
    ];
    for key in keys {
        frame(&mut music, &ctx, press(key, key));
    }
    let sub = &music.song().subsongs[0];
    assert_eq!(sub.orders[0][0], sub.orders[1][0]);
    let row = &sub.patterns[0][&Id(0)][0];
    assert_eq!(row.instrument, Some(Id(0)));
    assert_eq!(row.volume, Some(0x40));
    assert_eq!(
        row.effects,
        vec![Some(Effect {
            command: 0xA,
            value: 4
        })]
    );
    frame(&mut music, &ctx, press(Key::Delete, Key::Delete));
    assert_eq!(
        music.song().subsongs[0].patterns[0][&Id(0)][0].effects,
        vec![None]
    );
}
