// SPDX-License-Identifier: MPL-2.0
use std::{collections::BTreeMap, fs::File, ops::RangeInclusive, path::Path, time::Instant};

use egui::{Align2, DragValue, Frame, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use toml::Value;
use top_music::{
    DacInstrument, FM_CARRIERS, FmInstrument, Id, Instrument, Macro, MacroTarget, Operator, Sample,
    SampleLoop, System, format, wav_import,
};

use super::{
    Action, Music,
    history::{EditorMetadata, Patch},
};
use crate::design::{self, Button, DARK, Toggle, space, text};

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
    pub(super) fn effect_slots(&self) -> Vec<usize> {
        let saved = self
            .song()
            .ext
            .get("editor")
            .and_then(|v| v.get("effect_columns"))
            .and_then(Value::as_array);
        (0..self.song().channel_names().len())
            .map(|ch| {
                saved
                    .and_then(|cols| cols.get(ch))
                    .and_then(Value::as_integer)
                    .and_then(|count| usize::try_from(count).ok())
                    .filter(|n| (1..=4).contains(n))
                    .unwrap_or(1)
            })
            .collect()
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
                    .into_iter()
                    .map(|n| Value::Integer(i64::try_from(n).unwrap()))
                    .collect(),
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
                            self.expansion_controls(ui, now);
                            self.instrument_controls(ui, now);
                        });
                }
            })
            .response;
        self.inspector.area = self.inspector.expanded.then_some(response.rect);
    }

    fn expansion_controls(&mut self, ui: &mut Ui, now: Instant) {
        use top_music::{DEFAULT_PWM_RATE, Expansion};

        if self.song().expansion == Expansion::X32 {
            let previous = self.song().pwm_rate.unwrap_or(DEFAULT_PWM_RATE);
            let mut rate = previous;
            egui::ComboBox::from_id_salt("pwm-output-rate")
                .selected_text(format!("{rate} Hz"))
                .show_ui(ui, |ui| {
                    for hz in [8_000, 11_025, 16_000, 22_050, 32_000, 44_100, 48_000] {
                        ui.selectable_value(&mut rate, hz, format!("{hz} Hz"));
                    }
                })
                .response
                .on_hover_text("32X PWM output rate");
            if rate != previous {
                let mut change = super::history::Change::PwmRate(Some(rate));
                change.swap(&mut self.project.song);
                self.record_change(change, self.cursor, false, now);
            }
        }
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
                    self.song().channel_names()[self.audition_channel(id)]
                ))
                .small(),
            )
            .on_hover_text("Focus here and play with the Z–M / Q–P keys");
        if audition.clicked() {
            audition.request_focus();
        }
        let patch = self.song().instruments[&id].clone();
        if matches!(patch, Instrument::Ym2413(_))
            && ui
                .add(Button::ghost("Duplicate instrument").small())
                .clicked()
        {
            if let Some(new) = (0..=u8::MAX)
                .map(Id)
                .find(|id| !self.song().instruments.contains_key(id))
            {
                self.commit_patch(
                    Patch {
                        instrument: Some((new, Some(patch))),
                        ..Patch::default()
                    },
                    false,
                    now,
                );
                self.instrument = Some(new);
            } else {
                self.status("All instrument IDs are in use");
            }
            return;
        }
        self.edit_instrument(ui, id, patch, now);
    }

    fn edit_instrument(&mut self, ui: &mut Ui, id: Id, mut patch: Instrument, now: Instant) {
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
            Instrument::Tia(tia) => atari_controls(ui, tia, &mut releases, "AUDV volume"),
            Instrument::Pokey(patch) => {
                atari_controls(ui, patch, &mut releases, "AUDC bits 3–0 volume");
            }
            Instrument::Lynx(lynx) => lynx_controls(ui, lynx, &mut releases),
            Instrument::Gb(gb) => gb_controls(ui, gb, &mut releases),
            Instrument::Ym2413(patch) => opll_controls(ui, patch),
            Instrument::Rhythm(patch) => {
                ui.horizontal(|ui| {
                    ui.label("Rhythm volume");
                    number(ui, &mut patch.volume, 0..=15, "Rhythm volume");
                });
            }
            Instrument::Dac(dac)
            | Instrument::Pcm(dac)
            | Instrument::Pwm(dac)
            | Instrument::AdpcmA(dac)
            | Instrument::AdpcmB(dac) => {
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
        let previous = instrument.and_then(|id| song.instruments.get(&id));
        let existing = previous.and_then(Instrument::sample_patch);
        let id = match instrument {
            Some(id) if existing.is_some() => id,
            _ => next(&|id| song.instruments.contains_key(&id))?,
        };
        let private = existing.filter(|dac| {
            song.instruments
                .values()
                .filter(|patch| {
                    patch
                        .sample_patch()
                        .is_some_and(|other| other.sample == dac.sample)
                })
                .count()
                == 1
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
        let replacement = match previous {
            Some(Instrument::Dac(_)) => Instrument::Dac(dac),
            Some(Instrument::AdpcmA(_)) => Instrument::AdpcmA(dac),
            Some(Instrument::AdpcmB(_)) => Instrument::AdpcmB(dac),
            _ if song.target == System::Ngcd => Instrument::AdpcmA(dac),
            _ if song.target == System::NeoGeo => {
                if self.cursor.channel == 13 {
                    Instrument::AdpcmB(dac)
                } else {
                    Instrument::AdpcmA(dac)
                }
            }
            _ => match song.expansion {
                top_music::Expansion::None => Instrument::Dac(dac),
                top_music::Expansion::MegaCd => Instrument::Pcm(dac),
                top_music::Expansion::X32 => Instrument::Pwm(dac),
            },
        };
        let mut change = super::history::Change::Patch(Box::new(Patch {
            instrument: Some((id, Some(replacement))),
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
                .desired_width(ui.available_width()),
        );
        ui.ctx()
            .accesskit_node_builder(name_id, |node| node.set_label("Instrument name"));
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
            ui.horizontal_wrapped(|ui| fm_parameters(ui, fm));
        }
    });
}

fn atari_controls(
    ui: &mut Ui,
    tia: &mut top_music::TiaInstrument,
    releases: &mut Value,
    volume_label: &str,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label("AUDC waveform");
        number(ui, &mut tia.waveform, 0..=15, "Atari waveform");
        ui.label(volume_label);
        number(ui, &mut tia.volume, 0..=15, "Atari volume");
    });
    lane(
        ui,
        &mut tia.macros,
        releases,
        MacroTarget::Volume,
        "Volume",
        0..=15,
    );
    pitch_lanes(ui, &mut tia.macros, releases);
    // The lane replaces AUDC on every tick, the one way to change waveform
    // inside a note.
    lane(
        ui,
        &mut tia.macros,
        releases,
        MacroTarget::Noise,
        "Waveform",
        0..=15,
    );
}

fn lynx_controls(ui: &mut Ui, lynx: &mut top_music::LynxInstrument, releases: &mut Value) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Feedback");
        number(ui, &mut lynx.feedback, 0..=511, "Lynx LFSR feedback");
        ui.label("Seed");
        number(ui, &mut lynx.shift_init, 0..=4095, "Lynx LFSR seed");
        ui.add(Toggle::new(&mut lynx.integrate, "Integrate"));
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Volume");
        number(ui, &mut lynx.volume, 0..=127, "Lynx volume");
        let mut left = lynx.pan >> 4;
        let mut right = lynx.pan & 0x0f;
        ui.label("Pan L");
        number(ui, &mut left, 0..=15, "Lynx left attenuation");
        ui.label("Pan R");
        number(ui, &mut right, 0..=15, "Lynx right attenuation");
        lynx.pan = (left << 4) | right;
    });
    lane(
        ui,
        &mut lynx.macros,
        releases,
        MacroTarget::Volume,
        "Volume",
        0..=127,
    );
    pitch_lanes(ui, &mut lynx.macros, releases);
    lane(
        ui,
        &mut lynx.macros,
        releases,
        MacroTarget::Noise,
        "Feedback",
        0..=511,
    );
}

fn gb_controls(ui: &mut Ui, gb: &mut top_music::GbInstrument, releases: &mut Value) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Duty");
        number(ui, &mut gb.duty, 0..=3, "GB duty");
        ui.label("Volume");
        number(ui, &mut gb.volume, 0..=15, "GB volume");
        ui.label("Env pace");
        number(ui, &mut gb.env_pace, 0..=7, "GB envelope pace");
        ui.label("Sweep");
        number(ui, &mut gb.sweep, 0..=127, "GB CH1 sweep");
    });
    ui.horizontal_wrapped(|ui| {
        ui.add(Toggle::new(&mut gb.env_up, "Env up"));
        ui.add(Toggle::new(&mut gb.noise_short, "7-bit noise"));
    });
    lane(
        ui,
        &mut gb.macros,
        releases,
        MacroTarget::Volume,
        "Volume",
        0..=15,
    );
    pitch_lanes(ui, &mut gb.macros, releases);
    lane(
        ui,
        &mut gb.macros,
        releases,
        MacroTarget::Noise,
        "Duty / Noise",
        0..=15,
    );
}

fn opll_controls(ui: &mut Ui, patch: &mut top_music::Ym2413Instrument) {
    ui.horizontal(|ui| {
        ui.label("Preset");
        number(ui, &mut patch.preset, 0..=15, "YM2413 preset");
        ui.label("Volume");
        number(ui, &mut patch.volume, 0..=15, "YM2413 volume");
    });
    if patch.preset == 0 {
        let bytes = patch
            .custom
            .get_or_insert([1, 1, 16, 0, 0xf4, 0xf4, 0x24, 0x24]);
        ui.label("Shared custom patch");
        for (reg, byte) in bytes.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("Register ${reg:02X}"));
                number(ui, byte, 0..=255, "Custom patch byte");
            });
        }
    } else {
        patch.custom = None;
    }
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
    routing(ui, fm.algorithm, fm.feedback, carriers);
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

fn routing(ui: &mut Ui, algorithm: u8, feedback: u8, carriers: u8) {
    // Musical operator order, from crates/top-opn2/src/synthesis.rs (route_modulation).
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
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 120.), Sense::hover());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Image,
            ui.is_enabled(),
            format!("Algorithm {algorithm}, feedback {feedback}"),
        )
    });
    let nodes = [0.125, 0.375, 0.625, 0.875]
        .map(|fraction| pos2(rect.left() + fraction * rect.width(), rect.top() + 63.));
    let painter = ui.painter();
    painter.rect_filled(rect, 4, DARK.sunken);
    let output_y = rect.bottom() - 23.;
    let wire = Stroke::new(1.5, DARK.muted);
    let output = Stroke::new(2., DARK.accent_text);
    for &(from, to) in ROUTES[usize::from(algorithm)] {
        let a = nodes[from] - vec2(0., 12.);
        let b = nodes[to] - vec2(0., 12.);
        let y = a.y - 7. - (b.x - a.x) / rect.width() * 23.;
        painter.add(egui::Shape::line(vec![a, pos2(a.x, y), pos2(b.x, y)], wire));
        painter.arrow(pos2(b.x, y), vec2(0., b.y - y), wire);
    }
    if feedback > 0 {
        let a = nodes[0] - vec2(14., 0.);
        let x = rect.left() + 3.;
        let y = rect.top() + 16.;
        painter.add(egui::Shape::line(
            vec![a, pos2(x, a.y), pos2(x, y), pos2(nodes[0].x, y)],
            output,
        ));
        painter.arrow(pos2(nodes[0].x, y), vec2(0., a.y - y - 12.), output);
    }
    painter.hline(rect.left() + 9. ..=rect.right() - 9., output_y, output);
    painter.text(
        pos2(rect.center().x, output_y + 11.),
        Align2::CENTER_CENTER,
        "Output",
        text::regular(text::XS),
        DARK.accent_text,
    );
    for (i, pos) in nodes.into_iter().enumerate() {
        let carrier = carriers & (1 << i) != 0;
        if carrier {
            painter.vline(pos.x, pos.y + 12. ..=output_y, output);
        }
        let background = if carrier {
            DARK.accent_subtle
        } else {
            DARK.raised
        };
        let ink = if carrier { DARK.accent_text } else { DARK.text };
        painter.rect_filled(Rect::from_center_size(pos, vec2(30., 24.)), 4, background);
        painter.text(
            pos,
            Align2::CENTER_CENTER,
            format!("OP{}", i + 1),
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

fn lane(
    ui: &mut Ui,
    macros: &mut BTreeMap<MacroTarget, Macro>,
    releases: &mut Value,
    target: MacroTarget,
    label: &str,
    range: RangeInclusive<i16>,
) {
    // The target, not the visible label, keys the lane: labels get translated.
    ui.push_id(("macro lane", format!("{target:?}")), |ui| {
        let key = format!("{target:?}").to_ascii_lowercase();
        let mut active = macros.contains_key(&target);
        ui.add(Toggle::new(&mut active, label));
        if !active {
            if macros.remove(&target).is_some() {
                table(releases).remove(&key);
            }
            return;
        }
        let lane = macros.entry(target).or_insert_with(|| Macro {
            values: vec![0],
            loop_start: None,
        });
        let id = ui.make_persistent_id("macro editor");
        let mut editor = ui
            .data_mut(|data| data.get_temp::<MacroEditor>(id))
            .unwrap_or_default();
        let mut len = lane.values.len();
        let mut release = releases
            .get(&key)
            .and_then(Value::as_integer)
            .and_then(|index| u16::try_from(index).ok());
        ui.horizontal_wrapped(|ui| {
            ui.label("Steps");
            number(ui, &mut len, 1..=256, &format!("{label} length"));
            lane.values.resize(len, *lane.values.last().unwrap());
            let last = u16::try_from(len - 1).unwrap();
            editor.step = editor.step.min(last);
            marker(ui, "Loop", &mut lane.loop_start, editor.step, last);
            marker(ui, "Release", &mut release, editor.step, last);
        });
        if let Some(release) = release {
            table(releases).insert(key, Value::Integer(i64::from(release)));
        } else {
            table(releases).remove(&key);
        }
        editor.show(ui, label, lane, range, release);
        ui.data_mut(|data| data.insert_temp(id, editor));
        ui.add_space(space::XS);
    });
}

fn marker(ui: &mut Ui, label: &str, marker: &mut Option<u16>, step: u16, last: u16) {
    *marker = marker.map(|index| index.min(last));
    let state = marker.map_or_else(|| "none".into(), |index| (index + 1).to_string());
    ui.menu_button(format!("{label} · {state}"), |ui| {
        if ui.button(format!("Set at step {}", step + 1)).clicked() {
            *marker = Some(step);
            ui.close();
        }
        if ui.button("none").clicked() {
            *marker = None;
            ui.close();
        }
    });
}

#[derive(Clone, Default)]
struct MacroEditor {
    step: u16,
    entry: Option<String>,
}

impl MacroEditor {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn show(
        &mut self,
        ui: &mut Ui,
        label: &str,
        lane: &mut Macro,
        range: RangeInclusive<i16>,
        release: Option<u16>,
    ) {
        use egui::{Key, Modifiers};
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 64.), Sense::click_and_drag());
        let last = u16::try_from(lane.values.len() - 1).unwrap();
        let width = rect.width() / f32::from(last + 1);
        let min = f32::from(*range.start());
        let max = f32::from(*range.end());
        let y = |value| egui::remap(f32::from(value), min..=max, rect.bottom()..=rect.top());
        let x = |step| rect.left() + f32::from(step) * width;
        if (response.clicked() || response.dragged() || response.drag_stopped())
            && let Some(pos) = response.interact_pointer_pos()
        {
            response.request_focus();
            self.step = (((pos.x - rect.left()) / width) as u16).min(last);
            lane.values[usize::from(self.step)] =
                egui::remap_clamp(pos.y, rect.top()..=rect.bottom(), max..=min).round() as i16;
        }
        let mut entering = false;
        if response.has_focus() && self.entry.is_none() {
            ui.memory_mut(|mem| {
                mem.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..egui::EventFilter::default()
                    },
                );
            });
            let key = |key| {
                ui.ctx()
                    .input_mut(|input| input.consume_key(Modifiers::NONE, key))
            };
            let step = i16::from(key(Key::ArrowRight)) - i16::from(key(Key::ArrowLeft));
            self.step = self.step.saturating_add_signed(step).min(last);
            let value = &mut lane.values[usize::from(self.step)];
            let change = i16::from(key(Key::ArrowUp)) - i16::from(key(Key::ArrowDown));
            *value = (*value + change).clamp(*range.start(), *range.end());
            if step != 0 || change != 0 {
                ui.memory_mut(|mem| mem.move_focus(egui::FocusDirection::None));
            }
            if key(Key::Enter) {
                self.entry = Some(value.to_string());
                entering = true;
            }
        }
        let value = lane.values[usize::from(self.step)];
        response.widget_info(|| {
            egui::WidgetInfo::slider(
                ui.is_enabled(),
                f64::from(value),
                format!("{label} step {} of {}", self.step + 1, last + 1),
            )
        });
        response.clone().on_hover_text(
            "Left/Right selects a step. Up/Down changes its value. Enter opens numeric entry.",
        );
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 2, DARK.sunken);
        if *range.start() < 0 {
            painter.hline(rect.x_range(), y(0), Stroke::new(1., DARK.muted));
        }
        for (i, &value) in (0..=last).zip(&lane.values) {
            let color = if i == self.step {
                DARK.accent_text
            } else {
                DARK.accent
            };
            let bar = Rect::from_two_pos(
                pos2(x(i), y(0)),
                pos2(x(i) + (width - 1.).max(1.), y(value)),
            );
            painter.rect_filled(bar.expand2(vec2(0., 0.5)), 0, color);
        }
        for (step, color) in [
            (lane.loop_start, DARK.success_text),
            (release, DARK.warning_text),
        ] {
            if let Some(step) = step {
                let x = x(step) + width / 2.;
                painter.vline(x, rect.y_range(), Stroke::new(1., color));
                painter.circle_filled(pos2(x, rect.top() + 3.), 3., color);
            }
        }
        if response.has_focus() {
            let bar = rect.with_min_x(x(self.step)).with_max_x(x(self.step + 1));
            design::focus_ring_at(ui, bar, 0);
        }
        self.number_entry(
            ui,
            label,
            &response,
            &mut lane.values[usize::from(self.step)],
            range,
            entering,
        );
    }

    fn number_entry(
        &mut self,
        ui: &mut Ui,
        label: &str,
        response: &Response,
        value: &mut i16,
        range: RangeInclusive<i16>,
        entering: bool,
    ) {
        if let Some(mut draft) = self.entry.take() {
            let id = response.id.with("number");
            let enter = !entering && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let cancel = ui.input(|input| input.key_pressed(egui::Key::Escape));
            let mut input = egui::TextEdit::singleline(&mut draft)
                .id(id)
                .desired_width(72.)
                .show(ui);
            ui.ctx().accesskit_node_builder(id, |node| {
                node.set_label(format!("{label} value for step {}", self.step + 1));
            });
            if entering {
                input.response.request_focus();
                input
                    .state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::select_all_str(&draft)));
                input.state.store(ui.ctx(), id);
            }
            if (!entering && input.response.lost_focus()) || enter || cancel {
                if !cancel && let Ok(parsed) = draft.parse::<i16>() {
                    *value = parsed.clamp(*range.start(), *range.end());
                }
                if enter || cancel {
                    response.request_focus();
                }
            } else {
                self.entry = Some(draft);
            }
        }
    }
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
