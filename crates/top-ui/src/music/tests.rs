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
        .resize(256, vec![Id(0); 10]);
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
    music.project.song.subsongs[0].orders.push(vec![Id(0); 10]);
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
    music.autosave(now, false).unwrap();
    assert!(!backup.exists());
    music
        .autosave(now + project::AUTOSAVE_INTERVAL, false)
        .unwrap();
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
    music.autosave(now, true).unwrap();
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
    music.project.song.subsongs[0].orders.push(vec![Id(0); 10]);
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

#[test]
fn history_reverses_cells_clone_on_edit_orders_and_instruments() {
    let dir = tempfile::tempdir().unwrap();
    let mut music = Music::new(dir.path().join("backup"));
    let now = Instant::now();
    let mut states = vec![music.song().clone()];
    macro_rules! command {
        ($edit:expr) => {{
            $edit;
            states.push(music.song().clone());
        }};
    }
    command!(music.reorder(true, now));
    command!(music.edit(Edit::Volume(Some(42)), false, now));
    assert_ne!(
        music.song().subsongs[0].orders[0][0],
        music.song().subsongs[0].orders[1][0]
    );
    command!(music.order_edit(Id(0x71), now));
    command!(music.move_order(-1, now));
    command!(music.reorder(false, now));
    command!(music.set_effect_slots(3, 1, now));
    for level in [20, 35, 40] {
        let Instrument::Fm(mut fm) = music.song().instruments[&Id(0)].clone() else {
            unreachable!()
        };
        fm.operators[3].tl = level;
        music.commit_patch(
            history::Patch {
                instrument: Some((Id(0), Some(Instrument::Fm(fm)))),
                ..history::Patch::default()
            },
            true,
            now,
        );
    }
    music.finish_gesture();
    states.push(music.song().clone());

    for state in states[..states.len() - 1].iter().rev() {
        music.undo(false, now);
        assert_eq!(music.song(), state);
    }
    assert!(!music.project.dirty);
    for state in &states[1..] {
        music.undo(true, now);
        assert_eq!(music.song(), state);
    }
    music.undo(false, now);
    music.edit(Edit::Volume(Some(15)), false, now);
    let branch = music.song().clone();
    music.undo(true, now);
    assert_eq!(music.song(), &branch);
}

#[test]
fn rectangular_mix_transpose_and_interpolation_preserve_other_fields() {
    let mut music = Music::new(PathBuf::new());
    let now = Instant::now();
    let fx = |value| vec![Some(Effect { command: 1, value })];
    let row = |pitch, volume, value| top_music::Row {
        note: Note::Pitch(pitch),
        instrument: Some(Id(0)),
        volume: Some(volume),
        effects: fx(value),
    };
    assert!(music.apply_rows([(0, 0, row(119, 10, 4)), (2, 0, row(0, 30, 12))], now));
    music.cursor.row = 2;
    music.block.anchor = Some((0, 0));
    let before = music.song().clone();
    music.interpolate_block(now);
    let interpolated = music.song().clone();
    assert_eq!(music.cell_row(1, 0).volume, Some(20));
    assert_eq!(music.cell_row(1, 0).effects, fx(8));
    music.undo(false, now);
    assert_eq!(music.song(), &before);
    music.undo(true, now);
    assert_eq!(music.song(), &interpolated);

    music.block.anchor = Some((0, 0));
    music.transpose_block(12, now);
    assert_eq!(music.cell_row(0, 0).note, Note::Pitch(119));
    assert_eq!(music.cell_row(2, 0).note, Note::Pitch(12));
    music.transpose_block(-1, now);
    assert_eq!(music.cell_row(0, 0).note, Note::Pitch(118));
    let transposed = music.song().clone();
    music.copy_block(false, now);
    let text = music.copy_text();
    music.cursor = Position {
        channel: 1,
        ..Position::default()
    };
    music.block.anchor = None;
    music.apply_rows(
        [(
            0,
            1,
            top_music::Row {
                volume: Some(5),
                ..Default::default()
            },
        )],
        now,
    );
    let before_paste = music.song().clone();
    music.paste_block(true, now);
    assert_eq!(music.cell_row(0, 1).volume, Some(5));
    assert_eq!(music.cell_row(0, 1).note, Note::Pitch(118));
    assert_eq!(music.cell_row(1, 1).volume, Some(20));
    assert_eq!(music.cell_row(2, 1).effects, fx(12));
    music.undo(false, now);
    assert_eq!(music.song(), &before_paste);
    music.cursor.channel = 1;
    music.paste_text(&text, now);
    assert_eq!(music.cell_row(0, 1), music.cell_row(0, 0));
    music.record = true;
    music.copy_block(true, now);
    assert_eq!(music.cell_row(0, 1), top_music::Row::default());
    music.undo(false, now);
    assert_eq!(music.cell_row(0, 1), music.cell_row(0, 0));
    assert_eq!(
        music.song().subsongs[0].patterns[0],
        transposed.subsongs[0].patterns[0]
    );
}

#[test]
fn keyboard_extends_selection_and_undoes_with_command() {
    let mut music = Music::new(PathBuf::new());
    let ctx = Context::default();
    crate::install_fonts(&ctx);
    let key = |key, modifiers| {
        vec![Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }]
    };
    frame(&mut music, &ctx, vec![]);
    music.record = true;
    music.step = 0;
    frame(&mut music, &ctx, press(Key::Z, Key::Z));
    frame(&mut music, &ctx, key(Key::ArrowDown, Modifiers::SHIFT));
    frame(&mut music, &ctx, key(Key::ArrowRight, Modifiers::SHIFT));
    assert_eq!(music.block_bounds(), (0..=1, 0..=1));
    frame(
        &mut music,
        &ctx,
        key(Key::ArrowUp, Modifiers::COMMAND | Modifiers::SHIFT),
    );
    assert_eq!(music.cell_row(0, 0).note, Note::Pitch(60));
    frame(&mut music, &ctx, key(Key::Z, Modifiers::COMMAND));
    assert_eq!(music.cell_row(0, 0).note, Note::Pitch(48));
    frame(
        &mut music,
        &ctx,
        key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT),
    );
    assert_eq!(music.cell_row(0, 0).note, Note::Pitch(60));
}

#[test]
fn audition_mutes_a_copy_and_keeps_project_clean() {
    let dir = tempfile::tempdir().unwrap();
    let mut music = Music::new(dir.path().join("recovery"));
    music.project.song = fixture();
    let original = music.song().clone();
    music
        .inspector
        .muted
        .insert(Id(1), [false, false, false, true]);
    let now = Instant::now();
    music.note(Note::Pitch(48), true, now);
    assert_eq!(
        music.take_actions(),
        [Action::Audition(Note::Pitch(48), 0, Id(1))]
    );
    assert!(!music.project.dirty);
    let preview = music.audition(Note::Pitch(48), 0, Id(1)).unwrap();
    let Instrument::Fm(fm) = &preview.instruments[&Id(1)] else {
        unreachable!()
    };
    assert_eq!(fm.operators[3].tl, 127);
    assert!(!fm.macros.contains_key(&top_music::MacroTarget::Tl4));
    let path = dir.path().join("saved.topsong");
    music.save_as(path.clone());
    assert_eq!(format::load_song(&path).unwrap(), original);
    assert_eq!(music.song(), &original);
}

#[test]
fn conflict_and_budget_diagnostics_keep_the_compiler_address() {
    let mut music = Music::new(PathBuf::new());
    music.project.song = fixture();
    let error =
        compiler::compile(music.song(), 0, compiler::Options { host_reserve: 491 }).unwrap_err();
    music.set_diagnostic(Some(&error));
    let diagnostic = music.diagnostic.as_ref().unwrap();
    assert_eq!(diagnostic.position, Some(Position::default()));
    assert!(diagnostic.text.contains("1 available"));
    let at = compiler::Location {
        subsong: 0,
        order: 1,
        row: 3,
        tick: 2,
    };
    let conflict = compiler::Error::Voice {
        at,
        channel: 8,
        reason: "Tone 3 conflict",
    };
    music.set_diagnostic(Some(&conflict));
    let diagnostic = music.diagnostic.as_ref().unwrap();
    assert_eq!(
        diagnostic.position,
        Some(Position {
            subsong: 0,
            order: 1,
            row: 3,
            channel: 8
        })
    );
    assert!(diagnostic.text.contains("Tick 2"));
}

#[test]
fn exit_is_blocked_on_failed_backup_and_stop_obeys_follow() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    std::fs::write(&file, "").unwrap();
    let mut music = Music::new(file.join("recovery"));
    let now = Instant::now();
    music.edit(Edit::Volume(Some(30)), false, now);
    assert!(!music.confirm_exit(now));
    assert!(matches!(music.prompt, Some(Prompt::ExitBlocked(_))));
    assert!(music.project.dirty);
    let origin = Position {
        row: 4,
        ..Position::default()
    };
    music.follow = false;
    music.cursor.row = 10;
    music.started_playback(origin);
    music.stopped_playback();
    assert_eq!(music.cursor, origin);
    music.follow = true;
    music.started_playback(origin);
    let head = Position { row: 11, ..origin };
    music.set_playhead(Some(head));
    music.stopped_playback();
    assert_eq!(music.cursor, head);
}

#[test]
fn wav_import_and_sample_edits_are_reversible() {
    let dir = tempfile::tempdir().unwrap();
    let mut music = Music::new(dir.path().join("backup"));
    let wav = dir.path().join("sample.wav");
    std::fs::write(&wav, b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x04\0\0\0\0\x80\xff\x80").unwrap();
    let original = music.song().clone();
    let now = Instant::now();
    music.import_wav(&wav, None, now).unwrap();
    let imported = music.song().clone();
    let id = music.instrument.unwrap();
    let Instrument::Dac(dac) = imported.instruments[&id] else {
        unreachable!()
    };
    assert_eq!(imported.samples[&dac.sample].pcm, [0, 128, 255, 128]);
    let bounds = top_music::SampleLoop { start: 1, end: 3 };
    music.commit_patch(
        history::Patch {
            sample_settings: Some((dac.sample, 16000, Some(bounds))),
            ..history::Patch::default()
        },
        false,
        now,
    );
    let looped = music.song().clone();
    music.undo(false, now);
    assert_eq!(music.song(), &imported);
    music.undo(false, now);
    assert_eq!(music.song(), &original);
    music.undo(true, now);
    music.undo(true, now);
    assert_eq!(music.song(), &looped);
    music.import_wav(&wav, Some(id), now).unwrap();
    assert_eq!(music.song().samples[&dac.sample].rate, 16000);
    assert_eq!(music.song().samples[&dac.sample].pcm.len(), 8);
}

#[test]
fn pointer_drag_selects_a_rectangle() {
    let mut music = Music::new(PathBuf::new());
    let ctx = Context::default();
    crate::install_fonts(&ctx);
    frame(&mut music, &ctx, vec![]);
    let rect = ctx
        .read_response(music.pattern.focus.unwrap())
        .unwrap()
        .rect;
    let start = rect.center();
    let end = start + egui::vec2(rect.width() * 2., rect.height() * 3.);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(
        &mut music,
        &ctx,
        vec![Event::PointerMoved(start), button(start, true)],
    );
    frame(&mut music, &ctx, vec![Event::PointerMoved(end)]);
    frame(&mut music, &ctx, vec![button(end, false)]);
    assert_eq!(music.block_bounds(), (0..=3, 0..=2));
}

#[test]
fn interpolation_skips_packed_effects_and_keeps_interpolating_bytes() {
    let mut music = Music::new(PathBuf::new());
    let now = Instant::now();
    for (row, packed, byte) in [(0, 7, 4), (2, 0x10, 12)] {
        let fx = |command, value| Some(Effect { command, value });
        let value = top_music::Row {
            volume: Some(byte),
            effects: vec![fx(0x10, packed), fx(1, byte)],
            ..Default::default()
        };
        assert!(music.apply_rows([(row, 0, value)], now));
    }
    music.cursor.row = 2;
    music.block.anchor = Some((0, 0));
    music.interpolate_block(now);
    let cell = music.cell_row(1, 0);
    assert_eq!(cell.volume, Some(8));
    assert_eq!(
        cell.effects,
        [
            None,
            Some(Effect {
                command: 1,
                value: 8
            })
        ]
    );
}

#[test]
fn invalid_linked_row_jumps_to_the_encountered_order() {
    let mut music = Music::new(PathBuf::new());
    let sub = &mut music.project.song.subsongs[0];
    sub.orders.resize(3, vec![Id(0); 10]);
    sub.orders[1][0] = Id(1);
    sub.orders[2][0] = Id(1);
    sub.patterns[0].insert(
        Id(1),
        vec![top_music::Row {
            volume: Some(0x80),
            ..Default::default()
        }],
    );
    sub.patterns[0].get_mut(&Id(0)).unwrap()[0].effects[0] = Some(Effect {
        command: 0xB,
        value: 2,
    });
    let error = compiler::compile(music.song(), 0, compiler::Options::default()).unwrap_err();
    music.set_diagnostic(Some(&error));
    let diagnostic = music.diagnostic.unwrap();
    assert_eq!(diagnostic.position.unwrap().order, 2);
    assert!(diagnostic.highlight_cell);
}

#[test]
fn inspector_auditions_psg_on_a_compatible_channel() {
    let mut music = Music::new(PathBuf::new());
    music.project.song = fixture();
    music.instrument = Some(Id(2));
    music.note(Note::Pitch(48), true, Instant::now());
    assert_eq!(
        music.take_actions(),
        vec![Action::Audition(Note::Pitch(48), 6, Id(2))]
    );
    assert_eq!(music.cursor.channel, 0);
}

#[test]
fn neo_geo_cd_blank_project_validates_auditions_and_imports_wav_as_adpcm_a() {
    let dir = tempfile::tempdir().unwrap();
    let mut music = Music::new(dir.path().join("backup"));
    music.finish_replace(
        Replace::New(System::Ngcd, RenderProfile::NgcdV1, Expansion::None),
        Instant::now(),
    );
    assert_eq!(music.song().target, System::Ngcd);
    assert_eq!(music.song().channel_names().len(), 13);
    // The blank project keeps the FM and PSG instruments and validates.
    assert!(matches!(
        music.song().instruments.get(&Id(0)),
        Some(Instrument::Fm(_))
    ));
    assert!(matches!(
        music.song().instruments.get(&Id(1)),
        Some(Instrument::Psg(_))
    ));
    format::validate_song(music.song()).unwrap();
    compiler::ngcd::compile(music.song(), 0, compiler::Options::default()).unwrap();

    // Auditions land on compatible NGCD channels (FM1 for FM, SSG1 for PSG).
    let _ = music.take_actions();
    music.instrument = Some(Id(1));
    music.note(Note::Pitch(48), true, Instant::now());
    assert_eq!(
        music.take_actions(),
        vec![Action::Audition(Note::Pitch(48), 4, Id(1))]
    );
    let preview = music.audition(Note::Pitch(48), 4, Id(1)).unwrap();
    compiler::ngcd::compile(&preview, 0, compiler::Options::default()).unwrap();
    let preview = music.audition(Note::Pitch(48), 0, Id(0)).unwrap();
    compiler::ngcd::compile(&preview, 0, compiler::Options::default()).unwrap();

    // WAV import creates an ADPCM-A instrument on NGCD.
    let wav = dir.path().join("sample.wav");
    std::fs::write(&wav, b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x04\0\0\0\0\x80\xff\x80").unwrap();
    music.import_wav(&wav, None, Instant::now()).unwrap();
    let id = music.instrument.unwrap();
    assert!(
        matches!(music.song().instruments[&id], Instrument::AdpcmA(_)),
        "NGCD WAV import must create an ADPCM-A instrument"
    );
    format::validate_song(music.song()).unwrap();
    compiler::ngcd::compile(music.song(), 0, compiler::Options::default()).unwrap();
}

#[test]
fn neogeo_cartridge_blank_project_validates_and_imports_adpcm_a_and_b() {
    let dir = tempfile::tempdir().unwrap();
    let mut music = Music::new(dir.path().join("backup"));
    music.finish_replace(
        Replace::New(System::NeoGeo, RenderProfile::NeoGeoMvs, Expansion::None),
        Instant::now(),
    );
    assert_eq!(music.song().target, System::NeoGeo);
    assert_eq!(music.song().channel_names().len(), 14);
    assert_eq!(music.song().channel_names()[13], "ADPCM-B");
    format::validate_song(music.song()).unwrap();
    compiler::neogeo::compile(music.song(), 0, compiler::Options::default()).unwrap();

    // WAV import on a non-ADPCM-B channel creates ADPCM-A; on channel 13 it creates ADPCM-B.
    let wav = dir.path().join("sample.wav");
    std::fs::write(&wav, b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x04\0\0\0\0\x80\xff\x80").unwrap();
    music.cursor.channel = 7;
    music.import_wav(&wav, None, Instant::now()).unwrap();
    let id_a = music.instrument.unwrap();
    assert!(matches!(
        music.song().instruments[&id_a],
        Instrument::AdpcmA(_)
    ));
    music.cursor.channel = 13;
    music.import_wav(&wav, None, Instant::now()).unwrap();
    let id_b = music.instrument.unwrap();
    assert!(matches!(
        music.song().instruments[&id_b],
        Instrument::AdpcmB(_)
    ));
    format::validate_song(music.song()).unwrap();
    compiler::neogeo::compile(music.song(), 0, compiler::Options::default()).unwrap();
}

#[test]
fn atari_2600_blank_project_validates_and_auditions_on_its_two_channels() {
    let dir = tempfile::tempdir().unwrap();
    let mut music = Music::new(dir.path().join("backup"));
    music.finish_replace(
        Replace::New(System::A2600, RenderProfile::A2600Ntsc, Expansion::None),
        Instant::now(),
    );
    assert_eq!(music.song().target, System::A2600);
    assert_eq!(music.song().channel_names().len(), 2);
    // Only TIA waveforms exist, and the blank project validates and compiles.
    assert!(
        music
            .song()
            .instruments
            .values()
            .all(|instrument| matches!(instrument, Instrument::Tia(_)))
    );
    format::validate_song(music.song()).unwrap();
    compiler::tia::compile(music.song(), 0, compiler::Options::default()).unwrap();

    let _ = music.take_actions();
    music.instrument = Some(Id(0));
    music.note(Note::Pitch(48), true, Instant::now());
    assert_eq!(
        music.take_actions(),
        vec![Action::Audition(Note::Pitch(48), 0, Id(0))]
    );
    let preview = music.audition(Note::Pitch(48), 0, Id(0)).unwrap();
    compiler::tia::compile(&preview, 0, compiler::Options::default()).unwrap();
    // The second channel takes the same waveform, but a third does not exist.
    assert!(music.audition(Note::Pitch(48), 1, Id(0)).is_some());
    assert!(music.audition(Note::Pitch(48), 2, Id(0)).is_none());
}

#[test]
fn atari_7800_auditions_pokey_and_tia_on_their_own_columns() {
    let dir = tempfile::tempdir().unwrap();
    let mut music = Music::new(dir.path().join("backup"));
    for profile in [RenderProfile::A7800Ntsc, RenderProfile::A7800Pal] {
        music.finish_replace(
            Replace::New(System::A7800, profile, Expansion::None),
            Instant::now(),
        );
        assert_eq!(music.song().channel_names().len(), 6);
        for channel in 0..6 {
            let (id, wrong) = if channel < 2 { (0, 3) } else { (3, 0) };
            assert!(
                music
                    .audition(Note::Pitch(57), channel, Id(wrong))
                    .is_none()
            );
            let preview = music.audition(Note::Pitch(57), channel, Id(id)).unwrap();
            let compiled =
                compiler::a7800::compile(&preview, 0, compiler::Options::default()).unwrap();
            assert_eq!(compiled.profile, profile);
            assert_eq!(compiled.fields[0].pokey.is_empty(), channel < 2);
            assert_eq!(compiled.fields[0].tia.is_empty(), channel >= 2);
        }
    }
}

#[test]
fn neo_geo_pocket_blank_project_validates_auditions_and_imports_wav_as_dac() {
    let dir = tempfile::tempdir().unwrap();
    let mut music = Music::new(dir.path().join("backup"));
    music.finish_replace(
        Replace::New(System::Ngp, RenderProfile::NgpV1, Expansion::None),
        Instant::now(),
    );
    assert_eq!(music.song().target, System::Ngp);
    assert_eq!(music.song().channel_names().len(), 6);
    assert!(matches!(
        music.song().instruments.get(&Id(1)),
        Some(Instrument::Psg(_))
    ));
    format::validate_song(music.song()).unwrap();
    compiler::ngp::compile(music.song(), 0, compiler::Options::default()).unwrap();

    // Auditions land on compatible Pocket channels (Tone 1 for PSG).
    let _ = music.take_actions();
    music.instrument = Some(Id(1));
    music.note(Note::Pitch(57), true, Instant::now());
    assert_eq!(
        music.take_actions(),
        vec![Action::Audition(Note::Pitch(57), 0, Id(1))]
    );
    let preview = music.audition(Note::Pitch(57), 0, Id(1)).unwrap();
    compiler::ngp::compile(&preview, 0, compiler::Options::default()).unwrap();

    // WAV import creates a DAC instrument compatible with DAC L and DAC R.
    let wav = dir.path().join("sample.wav");
    std::fs::write(&wav, b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x04\0\0\0\0\x80\xff\x80").unwrap();
    music.import_wav(&wav, None, Instant::now()).unwrap();
    let id = music.instrument.unwrap();
    assert!(
        matches!(music.song().instruments[&id], Instrument::Dac(_)),
        "NGP WAV import must create a DAC instrument"
    );
    assert!(music.audition(Note::Pitch(48), 4, id).is_some());
    assert!(music.audition(Note::Pitch(48), 5, id).is_some());
    format::validate_song(music.song()).unwrap();
    compiler::ngp::compile(music.song(), 0, compiler::Options::default()).unwrap();
}

#[test]
fn atari_lynx_blank_project_validates_and_auditions() {
    let dir = tempfile::tempdir().unwrap();
    let mut music = Music::new(dir.path().join("backup"));
    music.finish_replace(
        Replace::New(System::Lynx, RenderProfile::Lynx2V1, Expansion::None),
        Instant::now(),
    );
    assert_eq!(music.song().target, System::Lynx);
    assert_eq!(
        music.song().channel_names(),
        ["AUD0", "AUD1", "AUD2", "AUD3"]
    );
    assert!(
        music
            .song()
            .instruments
            .values()
            .all(|instrument| matches!(instrument, Instrument::Lynx(_)))
    );
    format::validate_song(music.song()).unwrap();
    compiler::lynx::compile(music.song(), 0, compiler::Options::default()).unwrap();

    let _ = music.take_actions();
    music.instrument = Some(Id(0));
    music.note(Note::Pitch(57), true, Instant::now());
    assert_eq!(
        music.take_actions(),
        vec![Action::Audition(Note::Pitch(57), 0, Id(0))]
    );
    let preview = music.audition(Note::Pitch(57), 0, Id(0)).unwrap();
    compiler::lynx::compile(&preview, 0, compiler::Options::default()).unwrap();
    assert!(music.audition(Note::Pitch(57), 3, Id(0)).is_some());
    assert!(music.audition(Note::Pitch(57), 4, Id(0)).is_none());
}

#[test]
fn game_boy_blank_project_validates_and_auditions_on_its_four_channels() {
    let dir = tempfile::tempdir().unwrap();
    let mut music = Music::new(dir.path().join("backup"));
    for profile in [RenderProfile::GbDmg, RenderProfile::GbCgb] {
        music.finish_replace(
            Replace::New(System::Gb, profile, Expansion::None),
            Instant::now(),
        );
        assert_eq!(music.song().target, System::Gb);
        assert_eq!(music.song().render_profile, profile);
        assert_eq!(
            music.song().channel_names(),
            ["Pulse 1", "Pulse 2", "Wave", "Noise"]
        );
        assert_eq!(music.song().instruments.len(), 3);
        assert!(
            music
                .song()
                .instruments
                .values()
                .all(|instrument| matches!(instrument, Instrument::Gb(_)))
        );
        assert!(matches!(
            music.song().instruments.get(&Id(1)),
            Some(Instrument::Gb(gb)) if gb.wave.is_some()
        ));
        format::validate_song(music.song()).unwrap();
        compiler::gb::compile(music.song(), 0, compiler::Options::default()).unwrap();

        let _ = music.take_actions();
        music.instrument = Some(Id(0));
        music.note(Note::Pitch(57), true, Instant::now());
        assert_eq!(
            music.take_actions(),
            vec![Action::Audition(Note::Pitch(57), 0, Id(0))]
        );
        for ch in 0..4 {
            let inst = Id(u8::try_from(ch.min(2)).unwrap());
            let preview = music.audition(Note::Pitch(57), ch, inst).unwrap();
            compiler::gb::compile(&preview, 0, compiler::Options::default()).unwrap();
        }
        assert!(music.audition(Note::Pitch(57), 4, Id(0)).is_none());
    }
}

#[test]
fn eight_bit_layouts_play_from_their_outer_channels() {
    let dir = tempfile::tempdir().unwrap();
    let mut music = Music::new(dir.path().join("backup"));
    let ctx = Context::default();
    for (target, profile, instrument) in [
        (System::Gg, RenderProfile::GgNtsc, Id(1)),
        (System::SmsFm, RenderProfile::SmsFmNtsc, Id(0)),
        (System::SmsFmRhythm, RenderProfile::SmsFmNtsc, Id(2)),
    ] {
        music.finish_replace(
            Replace::New(target, profile, Expansion::None),
            Instant::now(),
        );
        let channels = target.channel_names().len();
        music.cursor.channel = channels - 1;
        music.instrument = Some(instrument);
        music.inspector.expanded = true;
        assert_eq!(music.effect_slots().len(), channels);
        assert!(frame(&mut music, &ctx, vec![]).pattern_rows > 0);
        let audition = music
            .audition(Note::Pitch(52), channels - 1, instrument)
            .unwrap();
        assert_eq!(audition.target, target);
        assert!(compiler::sms::compile(&audition, 0, compiler::Options::default()).is_ok());
    }
}
