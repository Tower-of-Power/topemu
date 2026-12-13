// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::music::{Edit, blank, edit};
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2};
use std::path::PathBuf;
use top_music::{Effect, Id, Row, Song};

struct Headless {
    ctx: Context,
    time: f64,
    nodes: std::collections::BTreeMap<egui::accesskit::NodeId, egui::accesskit::Node>,
}

impl Headless {
    fn new() -> Self {
        let ctx = Context::default();
        crate::install_fonts(&ctx);
        ctx.set_visuals(crate::theme::visuals());
        ctx.enable_accesskit();
        Self {
            ctx,
            time: 0.,
            nodes: std::collections::BTreeMap::new(),
        }
    }

    fn frame(
        &mut self,
        music: &mut Music,
        mods: Modifiers,
        events: Vec<Event>,
    ) -> super::super::grid::LayoutCount {
        self.time += 1. / 60.;
        let mut count = super::super::grid::LayoutCount::default();
        let mut output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1152., 720.))),
                time: Some(self.time),
                focused: true,
                events: std::iter::once(Event::ModifiersChanged(mods))
                    .chain(events)
                    .collect(),
                ..RawInput::default()
            },
            |ui| count = music.show(ui, Instant::now(), 0, false),
        );
        self.nodes
            .extend(output.platform_output.accesskit_update.unwrap().nodes);
        output.textures_delta.clear();
        count
    }

    fn bounds(&self, label: &str) -> (egui::accesskit::NodeId, Rect) {
        let (&id, node) = self
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label))
            .unwrap_or_else(|| {
                panic!(
                    "Missing {label}. Found {:?}",
                    self.nodes
                        .values()
                        .filter_map(egui::accesskit::Node::label)
                        .collect::<Vec<_>>()
                )
            });
        let r = node.bounds().unwrap();
        #[allow(clippy::cast_possible_truncation)]
        (
            id,
            Rect::from_min_max(
                pos2(r.x0 as f32, r.y0 as f32),
                pos2(r.x1 as f32, r.y1 as f32),
            ),
        )
    }

    fn key(&mut self, music: &mut Music, key: Key, mods: Modifiers) {
        let events = [true, false].map(|pressed| Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: mods,
        });
        self.frame(music, mods, events.into());
    }

    fn pointer(&mut self, music: &mut Music, pos: Pos2, pressed: bool, modifiers: Modifiers) {
        self.frame(
            music,
            modifiers,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers,
                },
            ],
        );
    }

    fn click(&mut self, music: &mut Music, pos: Pos2) {
        self.pointer(music, pos, true, Modifiers::NONE);
        self.pointer(music, pos, false, Modifiers::NONE);
    }

    fn drag(&mut self, music: &mut Music, from: Pos2, to: Pos2, modifiers: Modifiers) {
        self.pointer(music, from, true, modifiers);
        self.frame(music, modifiers, vec![Event::PointerMoved(to)]);
        self.pointer(music, to, false, modifiers);
    }

    fn undo_redo(&mut self, music: &mut Music, before: &Song) {
        let after = music.song().clone();
        assert_ne!(&after, before);
        self.key(music, Key::Z, Modifiers::COMMAND);
        assert_eq!(music.song(), before);
        self.key(music, Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
        assert_eq!(music.song(), &after);
    }

    fn switch(&mut self, music: &mut Music) {
        self.key(music, Key::Tab, Modifiers::COMMAND | Modifiers::CTRL);
        self.frame(music, Modifiers::NONE, vec![]);
    }

    fn roll_ready(&mut self, music: &mut Music) {
        self.frame(music, Modifiers::NONE, vec![]);
        self.switch(music);
        assert!(music.roll.active);
    }
}

fn edit_tracker(music: &mut Music, row: usize, edit: Edit) {
    music.cursor.row = row;
    music.edit(edit, false, Instant::now());
}

fn note(pitch: u8) -> Row {
    Row {
        note: Note::Pitch(pitch),
        instrument: Some(Id(0)),
        ..Row::default()
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn pointer_edits_equal_tracker_fields_and_undo_as_one_command() {
    let mut music = Music::new(PathBuf::new());
    let mut tracker = Music::new(PathBuf::new());
    let mut song = blank(24);
    let channel = song.subsongs[0].patterns[0].get_mut(&Id(0)).unwrap();
    let delay = Effect {
        command: 0xED,
        value: 2,
    };
    let speed = Effect {
        command: 0xF,
        value: 4,
    };
    channel[2] = Row {
        volume: Some(64),
        effects: vec![Some(delay), Some(speed)],
        ..note(48)
    };
    channel[5].note = Note::Off;
    channel[5].effects[0] = Some(Effect {
        command: 0xEC,
        value: 1,
    });
    music.project.song = song.clone();
    tracker.project.song = song;
    let mut ui = Headless::new();
    ui.roll_ready(&mut music);
    let (id, start) = ui.bounds("FM1 C-4 row 0x02 length 3");
    ui.frame(&mut music, Modifiers::NONE, vec![]);
    assert_eq!(ui.bounds("FM1 C-4 row 0x02 length 3").0, id);
    let step = (start.width() + 2.) / 3.;

    let before = music.song().clone();
    ui.drag(
        &mut music,
        start.center(),
        start.center() + vec2(6. * step, -KEY_HEIGHT),
        Modifiers::NONE,
    );
    for (row, edit) in [
        (2, Edit::Note(Note::Empty, None)),
        (2, Edit::Instrument(None)),
        (2, Edit::Volume(None)),
        (2, Edit::Effect(0, None)),
        (5, Edit::Note(Note::Empty, None)),
        (8, Edit::Note(Note::Pitch(49), Some(Id(0)))),
        (8, Edit::Volume(Some(64))),
        (8, Edit::Effect(0, Some(delay))),
        (11, Edit::Note(Note::Off, None)),
    ] {
        edit_tracker(&mut tracker, row, edit);
    }
    assert_eq!(music.song(), tracker.song());
    ui.undo_redo(&mut music, &before);

    let before = music.song().clone();
    let edge = ui.bounds("FM1 C#4 row 0x08 length 3").1.right_center() - vec2(2., 0.);
    ui.drag(
        &mut music,
        edge,
        edge + vec2(step * 2., 0.),
        Modifiers::NONE,
    );
    edit_tracker(&mut tracker, 11, Edit::Note(Note::Empty, None));
    edit_tracker(&mut tracker, 13, Edit::Note(Note::Off, None));
    assert_eq!(music.song(), tracker.song());
    ui.undo_redo(&mut music, &before);

    let before = music.song().clone();
    let edge = ui.bounds("FM1 C#4 row 0x08 length 5").1.right_center() - vec2(2., 0.);
    ui.drag(
        &mut music,
        edge,
        edge - vec2(step * 2., 0.),
        Modifiers::NONE,
    );
    edit_tracker(&mut tracker, 13, Edit::Note(Note::Empty, None));
    edit_tracker(&mut tracker, 11, Edit::Note(Note::Off, None));
    assert_eq!(music.song(), tracker.song());
    ui.undo_redo(&mut music, &before);

    let before = music.song().clone();
    let body = ui.bounds("FM1 C#4 row 0x08 length 3").1.center();
    ui.drag(
        &mut music,
        body,
        body - vec2(0., KEY_HEIGHT),
        Modifiers::NONE,
    );
    edit_tracker(&mut tracker, 8, Edit::Note(Note::Pitch(50), Some(Id(0))));
    assert_eq!(music.song(), tracker.song());
    ui.undo_redo(&mut music, &before);

    // Restore the original bar shape and pitch before duplicating it.
    ui.key(&mut music, Key::Z, Modifiers::COMMAND);
    ui.key(&mut music, Key::Z, Modifiers::COMMAND);
    edit_tracker(&mut tracker, 8, Edit::Note(Note::Pitch(49), Some(Id(0))));
    edit_tracker(&mut tracker, 11, Edit::Note(Note::Empty, None));
    edit_tracker(&mut tracker, 13, Edit::Note(Note::Off, None));

    let before = music.song().clone();
    let body = ui.bounds("FM1 C#4 row 0x08 length 5").1.center();
    ui.drag(
        &mut music,
        body,
        body + vec2(step * 6., KEY_HEIGHT),
        Modifiers::ALT,
    );
    for (row, edit) in [
        (14, Edit::Note(Note::Pitch(48), Some(Id(0)))),
        (14, Edit::Volume(Some(64))),
        (14, Edit::Effect(0, Some(delay))),
        (19, Edit::Note(Note::Off, None)),
    ] {
        edit_tracker(&mut tracker, row, edit);
    }
    assert_eq!(music.song(), tracker.song());
    ui.undo_redo(&mut music, &before);

    let before = music.song().clone();
    let velocity = ui.bounds("FM1 row 0x0E velocity 40").1;
    ui.drag(
        &mut music,
        velocity.center(),
        pos2(velocity.center().x, velocity.top() + 2.),
        Modifiers::NONE,
    );
    edit_tracker(&mut tracker, 14, Edit::Volume(Some(127)));
    assert_eq!(music.song(), tracker.song());
    ui.undo_redo(&mut music, &before);

    let before = music.song().clone();
    let note_y = ui.bounds("FM1 C-4 row 0x0E length 5").1.center().y;
    let x = |column| {
        ui.bounds(&format!("FM1 row 0x{column:02X} velocity empty"))
            .1
            .center()
            .x
    };
    let add = pos2(x(3), note_y);
    ui.click(&mut music, add);
    ui.click(&mut music, add);
    edit_tracker(&mut tracker, 3, Edit::Note(Note::Pitch(48), Some(Id(0))));
    assert_eq!(music.song(), tracker.song());
    ui.undo_redo(&mut music, &before);

    let before = music.song().clone();
    let start = ui.bounds("FM1 C-4 row 0x03 length 5").1.left_center() - vec2(3., 1.);
    let end = ui.bounds("FM1 C-4 row 0x0E length 5").1.left_center() + vec2(2., 1.);
    ui.drag(&mut music, start, end, Modifiers::SHIFT);
    assert_eq!(music.song(), &before);
    assert_eq!(music.block.pitch_selection, Some((0, 48..=48)));
    let cursor = music.cursor;
    let block = music.block_bounds();
    ui.switch(&mut music);
    assert!(!music.roll.active);
    assert_eq!(music.cursor, cursor);
    assert_eq!(music.block_bounds(), block);
    ui.switch(&mut music);
    ui.key(&mut music, Key::Delete, Modifiers::NONE);
    for (row, edit) in [
        (3, Edit::Note(Note::Empty, None)),
        (3, Edit::Instrument(None)),
        (14, Edit::Note(Note::Empty, None)),
        (14, Edit::Instrument(None)),
        (14, Edit::Volume(None)),
        (14, Edit::Effect(0, None)),
        (19, Edit::Note(Note::Empty, None)),
    ] {
        edit_tracker(&mut tracker, row, edit);
    }
    assert_eq!(music.song(), tracker.song());
    ui.undo_redo(&mut music, &before);

    let before = music.song().clone();
    let velocity = ui.bounds("FM1 row 0x07 velocity empty").1;
    ui.click(&mut music, pos2(velocity.center().x, velocity.top() + 2.));
    edit_tracker(&mut tracker, 7, Edit::Volume(Some(127)));
    assert_eq!(music.song(), tracker.song());
    ui.undo_redo(&mut music, &before);
}

#[test]
fn delete_after_follow_targets_the_row_onset() {
    let mut music = Music::new(PathBuf::new());
    let channel = music.project.song.subsongs[0].patterns[0]
        .get_mut(&Id(0))
        .unwrap();
    channel[0] = note(48);
    channel[2] = note(52);
    let mut ui = Headless::new();
    ui.roll_ready(&mut music);
    ui.click(
        &mut music,
        ui.bounds("FM1 C-4 row 0x00 length 2").1.center(),
    );
    music.block.anchor = None;
    music.block.pitch_selection = None;
    music.set_playhead(Some(Position {
        row: 2,
        ..Position::default()
    }));
    ui.frame(&mut music, Modifiers::NONE, vec![]);
    assert_eq!(music.roll.pitch, Some(48));
    ui.key(&mut music, Key::Delete, Modifiers::NONE);
    let channel = &music.song().subsongs[0].patterns[0][&Id(0)];
    assert_eq!(channel[0].note, Note::Pitch(48));
    assert_eq!(channel[2].note, Note::Empty);
}

#[test]
fn piano_labels_each_octave() {
    let mut music = Music::new(PathBuf::new());
    let mut ui = Headless::new();
    ui.roll_ready(&mut music);
    for octave in 0..10 {
        music.roll.pitch = Some(12 * octave);
        music.pattern.reveal = true;
        ui.frame(&mut music, Modifiers::NONE, vec![]);
        let name = format!("C-{octave}");
        assert!(
            ui.nodes
                .values()
                .any(|node| node.value() == Some(name.as_str())),
            "missing piano label {name}"
        );
    }
}

#[test]
fn views_virtualize_and_follow_the_shared_cursor() {
    let mut music = Music::new(PathBuf::new());
    music.project.song = blank(256);
    music.project.song.subsongs[0]
        .orders
        .resize(256, vec![Id(0); top_music::CHANNELS]);
    let rows = music.project.song.subsongs[0].patterns[0]
        .get_mut(&Id(0))
        .unwrap();
    for (row, fields) in rows.iter_mut().enumerate() {
        *fields = note(if row.is_multiple_of(2) { 48 } else { 119 });
    }
    music.roll.song = true;
    let mut ui = Headless::new();
    ui.roll_ready(&mut music);
    let count = ui.frame(&mut music, Modifiers::NONE, vec![]);
    assert!((1..50).contains(&count.roll_columns), "{count:?}");
    assert!((1..30).contains(&count.roll_semitones), "{count:?}");
    assert!(
        (1..count.roll_columns).contains(&count.roll_notes),
        "{count:?}"
    );
    let head = Position {
        order: 255,
        row: 253,
        ..Position::default()
    };
    music.set_playhead(Some(head));
    ui.frame(&mut music, Modifiers::NONE, vec![]);
    assert!(music.roll.offset.x > 1_000_000.);
    ui.switch(&mut music);
    assert_eq!(music.cursor, head);
    assert_eq!(music.playhead, Some(head));
}

#[test]
fn cross_order_edits_obey_linked_pattern_policy_and_end_boundaries() {
    for clone in [false, true] {
        let mut music = Music::new(PathBuf::new());
        let mut tracker = Music::new(PathBuf::new());
        let mut song = blank(8);
        let sub = &mut song.subsongs[0];
        sub.orders.resize(3, vec![Id(0); top_music::CHANNELS]);
        let rows = sub.patterns[0].get_mut(&Id(0)).unwrap();
        rows[6] = note(48);
        rows[0].note = Note::Off;
        music.project.song = song.clone();
        tracker.project.song = song;
        music.clone_on_edit = clone;
        tracker.clone_on_edit = clone;
        music.cursor.row = 6;
        let before = music.song().clone();
        // Pattern scope ends the bar at the virtual right edge.
        let span = music.roll_timeline().spans(0, 6..8).next().unwrap();
        assert_eq!(span.end, 8);
        music.roll.song = true;
        let span = music.roll_timeline().spans(0, 6..8).next().unwrap();
        assert_eq!(span.end, 8);
        assert!(music.roll_edit(
            EditNotes::Resize { span, end: 9 },
            music.cursor,
            Instant::now()
        ));
        tracker.cursor.order = 1;
        edit_tracker(&mut tracker, 0, Edit::Note(Note::Empty, None));
        edit_tracker(&mut tracker, 1, Edit::Note(Note::Off, None));
        assert_eq!(music.song(), tracker.song());
        assert_eq!(
            music.song().subsongs[0].orders[0][0] != music.song().subsongs[0].orders[1][0],
            clone
        );
        music.undo(false, Instant::now());
        assert_eq!(music.song(), &before);
    }
}

#[test]
fn occupied_fields_and_neighbors_reject_the_whole_gesture() {
    let mut music = Music::new(PathBuf::new());
    let rows = music.project.song.subsongs[0].patterns[0]
        .get_mut(&Id(0))
        .unwrap();
    rows[0] = note(48);
    rows[0].effects[0] = Some(Effect {
        command: 0xED,
        value: 2,
    });
    rows[2].note = Note::Off;
    rows[4].effects[0] = Some(Effect {
        command: 0xA,
        value: 1,
    });
    rows[5] = note(49);
    let before = music.song().clone();
    let span = music.roll_timeline().spans(0, 0..1).next().unwrap();
    let at = music.cursor;
    assert!(!music.roll_edit(
        EditNotes::Move {
            notes: vec![span],
            columns: 4,
            semitones: 0,
            copy: false
        },
        at,
        Instant::now()
    ));
    assert!(music.status.as_deref().unwrap().contains("effect column"));
    assert!(!music.roll_edit(EditNotes::Resize { span, end: 6 }, at, Instant::now()));
    assert!(music.status.as_deref().unwrap().contains("cross"));
    assert_eq!(music.song(), &before);
}

#[test]
fn song_selection_spans_orders_and_deletes_in_one_undo() {
    let mut music = Music::new(PathBuf::new());
    music.project.song = blank(8);
    let sub = &mut music.project.song.subsongs[0];
    sub.orders.resize(2, vec![Id(0); top_music::CHANNELS]);
    let rows = sub.patterns[0].get_mut(&Id(0)).unwrap();
    rows[1] = note(48);
    rows[6] = note(48);
    music.roll.song = true;
    let before = music.song().clone();
    let mut ui = Headless::new();
    ui.roll_ready(&mut music);
    let bar = ui.bounds("FM1 C-4 row 0x06 length 3").1;
    let start = bar.left_center() + vec2(3., 0.);
    let step = (bar.width() + 2.) / 3.;
    ui.drag(
        &mut music,
        start,
        start + vec2(3. * step, 0.),
        Modifiers::SHIFT,
    );
    assert_eq!(music.cursor.order, 1);
    assert_eq!(music.block_bounds(), (0..=1, 0..=0));
    let selection = music.roll_selection(&music.roll_timeline()).unwrap();
    assert_eq!(selection.rows, 6..=9);
    ui.key(&mut music, Key::Delete, Modifiers::NONE);
    let sub = &music.song().subsongs[0];
    assert_eq!(edit::pattern(sub, 0, 0)[1].note, Note::Pitch(48));
    assert_eq!(edit::pattern(sub, 0, 0)[6].note, Note::Empty);
    assert_eq!(edit::pattern(sub, 1, 0)[1].note, Note::Empty);
    assert_eq!(edit::pattern(sub, 1, 0)[6].note, Note::Pitch(48));
    ui.undo_redo(&mut music, &before);
}
