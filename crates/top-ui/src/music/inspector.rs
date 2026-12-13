// SPDX-License-Identifier: MPL-2.0
use std::{collections::BTreeMap, fs::File, ops::RangeInclusive, path::Path, time::Instant};

use egui::{Align2, DragValue, Frame, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use toml::Value;
use top_music::{
    DacInstrument, FM_CARRIERS, FmInstrument, Id, Instrument, Macro, MacroTarget, Operator, Sample,
    SampleLoop, format, wav_import,
};

use super::{
    Action, CHANNEL_NAMES, Music,
    history::{EditorMetadata, Patch},
};
use crate::design::{Button, DARK, Toggle, space, text};

pub(super) const TL: [MacroTarget; 4] = MacroTarget::TL;

pub(super) struct Inspector {
    pub expanded: bool,
    pub area: Option<Rect>,
    pub muted: BTreeMap<Id, [bool; 4]>,
}

impl Default for Inspector {
    fn default() -> Self {
        Self {
            expanded: true,
            area: None,
            muted: BTreeMap::new(),
        }
    }
}

impl Inspector {
    pub fn reset_project(&mut self) {
        self.muted.clear();
        self.area = None;
    }
}

fn table(value: &mut Value) -> &mut toml::Table {
    if !value.is_table() {
        *value = Value::Table(toml::Table::new());
    }
    value.as_table_mut().unwrap()
}

fn entry<'a>(parent: &'a mut Value, key: &str) -> &'a mut Value {
    table(parent)
        .entry(key)
        .or_insert_with(|| Value::Table(toml::Table::new()))
}

pub(super) fn instrument_name(song: &top_music::Song, id: Id) -> Option<&str> {
    song.ext
        .get("editor")?
        .get("names")?
        .get(format!("{:02X}", id.0))?
        .as_str()
}

impl Music {
    pub(super) fn effect_slots(&self) -> [usize; top_music::CHANNELS] {
        let saved = self
            .song()
            .ext
            .get("editor")
            .and_then(|v| v.get("effect_columns"))
            .and_then(Value::as_array);
        std::array::from_fn(|ch| {
            saved
                .and_then(|cols| cols.get(ch))
                .and_then(Value::as_integer)
                .and_then(|count| usize::try_from(count).ok())
                .filter(|n| (1..=4).contains(n))
                .unwrap_or(1)
        })
    }

    pub(super) fn set_effect_slots(&mut self, channel: usize, delta: isize, now: Instant) {
        let mut counts = self.effect_slots();
        let count = counts[channel].saturating_add_signed(delta).clamp(1, 4);
        if count == counts[channel] {
            return;
        }
        counts[channel] = count;
        let mut editor = self.editor_metadata();
        table(&mut editor).insert(
            "effect_columns".into(),
            Value::Array(
                counts
                    .map(|n| Value::Integer(i64::try_from(n).unwrap()))
                    .into(),
            ),
        );
        self.commit_patch(
            Patch {
                editor: Some(EditorMetadata(Some(editor))),
                ..Patch::default()
            },
            false,
            now,
        );
        self.clamp_effect_field();
    }

    pub(super) fn clamp_effect_field(&mut self) {
        let max = self.effect_slots()[self.cursor.channel] - 1;
        if let super::Field::Effect(slot) = &mut self.field {
            *slot = (*slot).min(max);
        }
    }

    fn editor_metadata(&self) -> Value {
        self.song()
            .ext
            .get("editor")
            .cloned()
            .unwrap_or_else(|| Value::Table(toml::Table::new()))
    }

    pub(super) fn inspector(&mut self, ui: &mut Ui, now: Instant) {
        let response = Frame::new()
            .fill(DARK.surface)
            .inner_margin(space::MD)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                let toggle = if self.inspector.expanded {
                    "Hide Inspector"
                } else {
                    "Inspector"
                };
                if ui.add(Button::ghost(toggle).small()).clicked() {
                    self.finish_gesture();
                    self.inspector.expanded = !self.inspector.expanded;
                    self.pattern.reveal = true;
                }
                if self.inspector.expanded {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false; 2])
                        .show(ui, |ui| {
                            self.instrument_controls(ui, now);
                        });
                }
            })
            .response;
        self.inspector.area = self.inspector.expanded.then_some(response.rect);
    }

    fn instrument_controls(&mut self, ui: &mut Ui, now: Instant) {
        let Some(id) = self.inspected_instrument() else {
            ui.label("Select an instrument");
            return;
        };
        let audition = ui
            .add(
                Button::ghost(&format!(
                    "Audition · {}",
                    CHANNEL_NAMES[self.cursor.channel]
                ))
                .small(),
            )
            .on_hover_text("Focus here and play with the Z–M / Q–P keys");
        if audition.clicked() {
            audition.request_focus();
        }
        let mut patch = self.song().instruments[&id].clone();
        let mut editor = self.editor_metadata();
        let key = format!("{:02X}", id.0);
        instrument_header(ui, id, &key, &mut patch, &mut editor);
        let mut sample_settings = None;
        let mut releases = editor
            .get("release")
            .and_then(|v| v.get(&key))
            .cloned()
            .unwrap_or_else(|| Value::Table(toml::Table::new()));
        let initial_releases = releases.clone();
        ui.push_id(id.0, |ui| match &mut patch {
            Instrument::Fm(fm) => {
                fm_controls(ui, fm, self.inspector.muted.entry(id).or_default());
                for (i, target) in TL.into_iter().enumerate() {
                    lane(
                        ui,
                        &mut fm.macros,
                        &mut releases,
                        target,
                        &format!("OP{} TL", i + 1),
                        0..=127,
                    );
                }
                pitch_lanes(ui, &mut fm.macros, &mut releases);
            }
            Instrument::Psg(psg) => {
                ui.horizontal(|ui| {
                    ui.label("PSG volume");
                    number(ui, &mut psg.volume, 0..=15, "PSG volume");
                });
                lane(
                    ui,
                    &mut psg.macros,
                    &mut releases,
                    MacroTarget::Volume,
                    "Volume",
                    0..=15,
                );
                pitch_lanes(ui, &mut psg.macros, &mut releases);
                lane(
                    ui,
                    &mut psg.macros,
                    &mut releases,
                    MacroTarget::Noise,
                    "Noise",
                    0..=7,
                );
            }
            Instrument::Dac(dac) => {
                if ui.add(Button::secondary("Import WAV…").small()).clicked() {
                    self.actions.push(Action::ImportWav(Some(id)));
                }
                if let Some(sample) = self.song().samples.get(&dac.sample) {
                    sample_settings = sample_controls(ui, dac, sample);
                }
            }
        });
        if releases != initial_releases {
            table(entry(&mut editor, "release")).insert(key, releases);
        }
        let editor_changed = self.editor_metadata() != editor;
        if editor_changed || patch != self.song().instruments[&id] || sample_settings.is_some() {
            let gesture = ui.ctx().dragged_id().is_some() || ui.ctx().drag_stopped_id().is_some();
            self.commit_patch(
                Patch {
                    instrument: Some((id, Some(patch))),
                    sample_settings,
                    editor: if editor_changed {
                        Some(EditorMetadata(Some(editor)))
                    } else if gesture {
                        Some(EditorMetadata(self.song().ext.get("editor").cloned()))
                    } else {
                        None
                    },
                    ..Patch::default()
                },
                gesture,
                now,
            );
        }
    }

    /// Convert a WAV and attach it to a new or selected DAC instrument.
    ///
    /// # Errors
    /// Returns an error if the WAV or the resulting project is invalid.
    pub fn import_wav(
        &mut self,
        path: &Path,
        instrument: Option<Id>,
        now: Instant,
    ) -> std::io::Result<()> {
        let next = |used: &dyn Fn(Id) -> bool| {
            (0..=u8::MAX)
                .map(Id)
                .find(|id| !used(*id))
                .ok_or_else(|| std::io::Error::other("All IDs are in use"))
        };
        let song = self.song();
        let existing = instrument.and_then(|id| match song.instruments.get(&id) {
            Some(Instrument::Dac(dac)) => Some(*dac),
            _ => None,
        });
        let id = match instrument {
            Some(id) if existing.is_some() => id,
            _ => next(&|id| song.instruments.contains_key(&id))?,
        };
        let private =
            existing.filter(|dac| {
                song.instruments.values().filter(|patch| {
            matches!(patch, Instrument::Dac(other) if other.sample == dac.sample)
        }).count() == 1
            });
        let sample_id = match private {
            Some(dac) => dac.sample,
            None => next(&|id| song.samples.contains_key(&id))?,
        };
        let rate = existing
            .and_then(|dac| song.samples.get(&dac.sample))
            .map(|sample| sample.rate);
        let sample = wav_import::read(File::open(path)?, rate)?;
        let dac = DacInstrument {
            sample: sample_id,
            root_note: existing.map_or(48, |dac| dac.root_note),
        };
        let mut change = super::history::Change::Patch(Box::new(Patch {
            instrument: Some((id, Some(Instrument::Dac(dac)))),
            sample: Some((sample_id, Some(sample))),
            ..Patch::default()
        }));
        change.swap(&mut self.project.song);
        if let Err(error) = format::validate_song(self.song()) {
            change.swap(&mut self.project.song);
            return Err(std::io::Error::other(error));
        }
        self.record_change(change, self.cursor, false, now);
        self.instrument = Some(id);
        self.inspector.expanded = true;
        self.status("WAV imported");
        Ok(())
    }
}

fn instrument_header(ui: &mut Ui, id: Id, key: &str, patch: &mut Instrument, editor: &mut Value) {
    ui.push_id(id.0, |ui| {
        ui.horizontal_wrapped(|ui| {
            let name = editor
                .get("names")
                .and_then(|names| names.get(key))
                .and_then(Value::as_str)
                .unwrap_or_default();
            let name_id = ui.make_persistent_id("instrument name");
            let mut draft = ui
                .data_mut(|d| d.get_temp::<String>(name_id))
                .unwrap_or_else(|| name.into());
            let response = ui.add(
                egui::TextEdit::singleline(&mut draft)
                    .id(name_id)
                    .char_limit(64)
                    .hint_text(format!("Instrument {key}"))
                    .desired_width(if matches!(patch, Instrument::Fm(_)) {
                        88.
                    } else {
                        ui.available_width()
                    }),
            );
            if response.lost_focus() {
                ui.data_mut(|d| d.remove::<String>(name_id));
                if draft != name {
                    let names = table(entry(editor, "names"));
                    if draft.trim().is_empty() {
                        names.remove(key);
                    } else {
                        names.insert(key.to_owned(), Value::String(draft));
                    }
                }
            } else if response.changed() {
                ui.data_mut(|d| d.insert_temp(name_id, draft));
            }
            if let Instrument::Fm(fm) = patch {
                fm_parameters(ui, fm);
            }
        })
    });
}

fn number<N: egui::emath::Numeric>(
    ui: &mut Ui,
    value: &mut N,
    range: RangeInclusive<N>,
    label: &str,
) -> Response {
    let response = ui.add(
        DragValue::new(value)
            .range(range)
            .update_while_editing(false),
    );
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, ui.is_enabled(), label));
    response
}

fn fm_parameters(ui: &mut Ui, fm: &mut FmInstrument) {
    ui.spacing_mut().interact_size.x = 24.;
    for (label, value, max) in [
        ("ALG", &mut fm.algorithm, 7),
        ("FB", &mut fm.feedback, 7),
        ("AMS", &mut fm.ams, 3),
        ("FMS", &mut fm.fms, 7),
    ] {
        ui.label(label);
        number(ui, value, 0..=max, label);
    }
}

fn fm_controls(ui: &mut Ui, fm: &mut FmInstrument, muted: &mut [bool; 4]) {
    type Control = (&'static str, fn(&mut Operator) -> &mut u8, u8);
    let carriers = FM_CARRIERS[usize::from(fm.algorithm)];
    routing(ui, fm.algorithm, carriers);
    let controls: [Control; 10] = [
        ("AR", |op| &mut op.attack, 31),
        ("DR", |op| &mut op.decay, 31),
        ("SR", |op| &mut op.sustain_rate, 31),
        ("RR", |op| &mut op.release, 15),
        ("SL", |op| &mut op.sustain_level, 15),
        ("TL", |op| &mut op.tl, 127),
        ("KS", |op| &mut op.rate_scale, 3),
        ("MUL", |op| &mut op.multiplier, 15),
        ("DT", |op| &mut op.detune, 7),
        ("SSG-EG", |op| &mut op.ssg_eg, 15),
    ];
    egui::Grid::new("operators")
        .min_col_width(48.)
        .spacing([space::SM, 0.])
        .striped(true)
        .show(ui, |ui| {
            ui.label("");
            for i in 1..=4 {
                ui.label(text::label(format!("OP{i}")));
            }
            ui.end_row();
            for (label, field, max) in controls {
                ui.label(label);
                for (i, op) in fm.operators.iter_mut().enumerate() {
                    let carrier = label == "TL" && carriers & (1 << i) != 0;
                    ui.scope(|ui| {
                        if carrier {
                            ui.visuals_mut().override_text_color = Some(DARK.accent_text);
                        }
                        number(ui, field(op), 0..=max, &format!("OP{} {label}", i + 1))
                            .on_hover_text(if carrier {
                                "Carrier total level"
                            } else {
                                label
                            });
                    });
                }
                ui.end_row();
            }
            ui.label("AM");
            for (i, op) in fm.operators.iter_mut().enumerate() {
                let mut am = u8::from(op.am);
                number(ui, &mut am, 0..=1, &format!("OP{} AM", i + 1));
                op.am = am != 0;
            }
            ui.end_row();
            ui.label("Mute");
            for (i, mute) in muted.iter_mut().enumerate() {
                let label = format!("Mute OP{} during audition", i + 1);
                let response = ui.add(Toggle::new(mute, "")).on_hover_text(&label);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *mute, &label)
                });
            }
            ui.end_row();
        });
}

fn routing(ui: &mut Ui, algorithm: u8, carriers: u8) {
    // Musical operator order, from docs/specs/md/ym2612.md, Modulator sources.
    const ROUTES: [&[(usize, usize)]; 8] = [
        &[(0, 1), (1, 2), (2, 3)],
        &[(0, 2), (1, 2), (2, 3)],
        &[(1, 2), (2, 3), (0, 3)],
        &[(0, 1), (1, 3), (2, 3)],
        &[(0, 1), (2, 3)],
        &[(0, 1), (0, 2), (0, 3)],
        &[(0, 1)],
        &[],
    ];
    let (rect, response) = ui.allocate_exact_size(vec2(166., 37.), Sense::hover());
    response.on_hover_text("Operator routing · highlighted operators are carriers");
    let nodes = [0., 1., 2., 3.].map(|i| rect.left_top() + vec2(16. + i * 44., 25.));
    let painter = ui.painter();
    for &(from, to) in ROUTES[usize::from(algorithm)] {
        let height = 13. + 2. * (nodes[to].x - nodes[from].x) / 44.;
        let a = nodes[from] - vec2(0., 9.);
        let b = nodes[to] - vec2(0., 9.);
        painter.add(egui::Shape::line(
            vec![a, a - vec2(0., height - 12.), b - vec2(0., height - 12.), b],
            Stroke::new(1., DARK.muted),
        ));
    }
    for (i, pos) in nodes.into_iter().enumerate() {
        let carrier = carriers & (1 << i) != 0;
        let background = if carrier {
            DARK.accent_subtle
        } else {
            DARK.raised
        };
        let ink = if carrier { DARK.accent_text } else { DARK.text };
        painter.rect_filled(Rect::from_center_size(pos, vec2(23., 18.)), 3, background);
        painter.text(
            pos,
            Align2::CENTER_CENTER,
            i + 1,
            text::semibold(text::SM),
            ink,
        );
    }
}

fn pitch_lanes(ui: &mut Ui, macros: &mut BTreeMap<MacroTarget, Macro>, releases: &mut Value) {
    lane(
        ui,
        macros,
        releases,
        MacroTarget::Arp,
        "Arpeggio",
        -119..=119,
    );
    lane(
        ui,
        macros,
        releases,
        MacroTarget::Pitch,
        "Pitch",
        -3072..=3072,
    );
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn lane(
    ui: &mut Ui,
    macros: &mut BTreeMap<MacroTarget, Macro>,
    releases: &mut Value,
    target: MacroTarget,
    label: &str,
    range: RangeInclusive<i16>,
) {
    ui.push_id(label, |ui| {
        let key = format!("{target:?}").to_ascii_lowercase();
        let mut active = macros.contains_key(&target);
        ui.add(Toggle::new(&mut active, label));
        if !active {
            if macros.remove(&target).is_some() {
                table(releases).remove(&key);
            }
            return;
        }
        let lane = macros.entry(target).or_insert_with(|| Macro { values: vec![0], loop_start: None });
        let id = ui.make_persistent_id("step");
        let mut step = ui.data_mut(|d| d.get_temp::<usize>(id)).unwrap_or(0);
        let mut len = lane.values.len();
        let mut start = lane.loop_start.map_or(-1, i32::from);
        let mut release = releases.get(&key).and_then(Value::as_integer)
            .and_then(|index| i32::try_from(index).ok()).unwrap_or(-1);
        ui.horizontal_wrapped(|ui| {
            ui.label("Steps");
            number(ui, &mut len, 1..=256, &format!("{label} length"));
            lane.values.resize(len, *lane.values.last().unwrap());
            step = step.min(len - 1);
            ui.label("Index");
            number(ui, &mut step, 0..=len - 1, &format!("{label} step"));
            ui.label("Value");
            number(ui, &mut lane.values[step], range.clone(), &format!("{label} value"));
        });
        let last = i32::try_from(len - 1).unwrap();
        ui.horizontal(|ui| {
            ui.label("Loop");
            number(ui, &mut start, -1..=last, &format!("{label} loop")).on_hover_text("−1 disables the loop marker");
            ui.label("Release");
            number(ui, &mut release, -1..=last, &format!("{label} release"))
                .on_hover_text("Editor annotation. Engine v1 stops advancing macros on note-off. −1 hides the marker.");
        });
        start = start.min(last);
        release = release.min(last);
        lane.loop_start = u16::try_from(start).ok();
        if release < 0 {
            table(releases).remove(&key);
        } else {
            table(releases).insert(key, Value::Integer(i64::from(release)));
        }
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 33.), Sense::click_and_drag());
        let width = rect.width() / len as f32;
        let y = |value: i16| egui::remap(f32::from(value), f32::from(*range.start())..=f32::from(*range.end()), rect.bottom()..=rect.top());
        if (response.clicked() || response.dragged() || response.drag_stopped())
            && let Some(pos) = ui.input(|input| input.pointer.interact_pos())
        {
            step = (((pos.x - rect.left()) / width) as usize).min(len - 1);
            let value = egui::remap_clamp(pos.y, rect.top()..=rect.bottom(), f32::from(*range.end())..=f32::from(*range.start()));
            lane.values[step] = value.round() as i16;
        }
        ui.data_mut(|d| d.insert_temp(id, step));
        let painter = ui.painter();
        painter.rect_filled(rect, 2, DARK.sunken);
        painter.hline(rect.x_range(), y(0), Stroke::new(1., DARK.border));
        for (i, value) in lane.values.iter().enumerate() {
            let x = rect.left() + i as f32 * width;
            let color = if i == step { DARK.accent_text } else { DARK.accent };
            let bar = Rect::from_two_pos(pos2(x, y(0)), pos2(x + (width - 1.).max(1.), y(*value)));
            painter.rect_filled(bar.expand2(vec2(0., 0.5)).intersect(rect), 0, color);
        }
        for (index, color) in [(start, DARK.success_text), (release, DARK.warning_text)] {
            if index >= 0 {
                painter.vline(rect.left() + (index as f32 + 0.5) * width, rect.y_range(), Stroke::new(1., color));
            }
        }
        ui.add_space(space::XS);
    });
}

#[allow(clippy::cast_precision_loss)]
fn sample_controls(
    ui: &mut Ui,
    dac: &mut DacInstrument,
    sample: &Sample,
) -> Option<(Id, u32, Option<SampleLoop>)> {
    let len = u32::try_from(sample.pcm.len()).unwrap();
    let mut rate = sample.rate;
    let mut looping = sample.loop_bounds.is_some();
    let mut bounds = sample
        .loop_bounds
        .unwrap_or(SampleLoop { start: 0, end: len });
    ui.label(format!("{len} samples · unsigned 8-bit PCM"));
    ui.horizontal_wrapped(|ui| {
        ui.label("Rate (Hz)");
        number(ui, &mut rate, 1000..=48_000, "Sample rate");
        ui.label("Root note");
        number(ui, &mut dac.root_note, 0..=119, "Root note").on_hover_text(super::grid::note_name(
            top_music::Note::Pitch(dac.root_note),
        ));
    });
    ui.horizontal_wrapped(|ui| {
        ui.add(Toggle::new(&mut looping, "Loop"));
        ui.add_enabled_ui(looping, |ui| {
            ui.label("Start");
            number(ui, &mut bounds.start, 0..=bounds.end - 1, "Loop start");
            ui.label("End");
            number(ui, &mut bounds.end, bounds.start + 1..=len, "Loop end");
        });
    });
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 72.), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 2, DARK.sunken);
    painter.hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1., DARK.border),
    );
    let chunk = sample.pcm.len().div_ceil(160);
    let count = sample.pcm.len().div_ceil(chunk);
    for (i, slice) in sample.pcm.chunks(chunk).enumerate() {
        let x = rect.left() + (i as f32 + 0.5) * rect.width() / count as f32;
        let y = |byte: u8| egui::remap(f32::from(byte), 0. ..=255., rect.bottom()..=rect.top());
        painter.vline(
            x,
            y(*slice.iter().max().unwrap())..=y(*slice.iter().min().unwrap()) + 0.5,
            Stroke::new(1., DARK.accent),
        );
    }
    if looping {
        for index in [bounds.start, bounds.end] {
            let x = rect.left() + index as f32 * rect.width() / len as f32;
            painter.vline(x, rect.y_range(), Stroke::new(1., DARK.success_text));
        }
    }
    let next = looping.then_some(bounds);
    (rate != sample.rate || next != sample.loop_bounds).then_some((dac.sample, rate, next))
}
