// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 chip inspectors: the TIA's objects and collisions, its two audio
//! channels, and the RIOT. Every value comes from one owned snapshot taken at
//! the cut where the machine stopped, in the encoding the program wrote.
// A pitch converts to a note name and an offset in cents. The values are
// bounded by the audio rate, so the conversions never overflow or truncate.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use crate::design::text;
use egui::{Grid, Ui};
use top_host_api::{
    A2600Ball, A2600Channel, A2600Debug, A2600Missile, A2600Object, A2600Player, A2600Riot,
    A2600Sound, A2600Source, A2600Tia, A2600Waveform,
};

fn header(ui: &mut Ui, labels: &[&str]) {
    for label in labels {
        ui.label(text::label(*label));
    }
    ui.end_row();
}

fn on_off(on: bool) -> &'static str {
    if on { "On" } else { "Off" }
}

fn yes_no(yes: bool) -> &'static str {
    if yes { "Yes" } else { "No" }
}

fn bits(value: u8) -> String {
    format!("%{value:08b}")
}

fn motion(object: A2600Object) -> String {
    format!("${:X} ({:+})", object.motion, object.motion_left())
}

fn pending(object: A2600Object) -> &'static str {
    if object.moving { "Pending" } else { "Idle" }
}

fn object_row(ui: &mut Ui, name: &str, object: A2600Object) {
    ui.label(name);
    ui.monospace(object.counter.to_string());
    ui.monospace(object.to_decode.to_string());
    ui.monospace(motion(object));
    ui.label(pending(object));
    ui.label(yes_no(object.drawing));
    ui.end_row();
}

fn position(ui: &mut Ui, tia: &A2600Tia) {
    ui.label(text::title("Position and motion"));
    Grid::new("a2600 position").striped(true).show(ui, |ui| {
        header(
            ui,
            &[
                "Object",
                "Counter",
                "To decode",
                "HM",
                "HMOVE motion",
                "Drawing",
            ],
        );
        object_row(ui, "P0", tia.players[0].object);
        object_row(ui, "P1", tia.players[1].object);
        object_row(ui, "M0", tia.missiles[0].object);
        object_row(ui, "M1", tia.missiles[1].object);
        object_row(ui, "BL", tia.ball.object);
    });
    ui.weak(
        "Counter is 0 to 159 and runs in the picture. To decode counts ticks to the next \
         copy start. HM is the register nibble, then the move in clocks: positive is left.",
    );
}

fn player_row(ui: &mut Ui, name: &str, nusiz: u8, player: &A2600Player) {
    ui.label(name);
    ui.monospace(format!("${nusiz:02X}"));
    ui.label(player.pattern_name());
    ui.monospace(player.scale.to_string());
    ui.monospace(player.bit.to_string());
    ui.monospace(bits(player.graphics));
    ui.monospace(bits(player.delayed_graphics));
    ui.label(on_off(player.delayed));
    ui.label(on_off(player.reflect));
    ui.end_row();
}

fn players(ui: &mut Ui, tia: &A2600Tia) {
    ui.label(text::title("Players"));
    Grid::new("a2600 players").striped(true).show(ui, |ui| {
        header(
            ui,
            &[
                "Player",
                "NUSIZ",
                "Pattern",
                "Scale",
                "Next bit",
                "GRP",
                "Delayed GRP",
                "VDEL",
                "Reflect",
            ],
        );
        player_row(ui, "P0", tia.nusiz[0], &tia.players[0]);
        player_row(ui, "P1", tia.nusiz[1], &tia.players[1]);
    });
}

fn missile_row(ui: &mut Ui, name: &str, nusiz: u8, missile: A2600Missile, player: &str) {
    ui.label(name);
    ui.monospace(format!("${nusiz:02X}"));
    ui.monospace(missile.width.to_string());
    ui.label(on_off(missile.enabled));
    ui.label(if missile.locked {
        format!("Locked to {player}")
    } else {
        "Free".to_owned()
    });
    ui.end_row();
}

fn missiles(ui: &mut Ui, tia: &A2600Tia) {
    ui.label(text::title("Missiles"));
    Grid::new("a2600 missiles").striped(true).show(ui, |ui| {
        header(ui, &["Missile", "NUSIZ", "Width", "Enable", "RESMP"]);
        missile_row(ui, "M0", tia.nusiz[0], tia.missiles[0], "P0");
        missile_row(ui, "M1", tia.nusiz[1], tia.missiles[1], "P1");
    });
}

fn ball(ui: &mut Ui, tia: &A2600Tia) {
    let ball: A2600Ball = tia.ball;
    ui.label(text::title("Ball"));
    Grid::new("a2600 ball").striped(true).show(ui, |ui| {
        header(ui, &["CTRLPF", "Width", "Enable", "Delayed enable", "VDEL"]);
        ui.monospace(format!("${:02X}", tia.control));
        ui.monospace(ball.width.to_string());
        ui.label(on_off(ball.enabled));
        ui.label(on_off(ball.delayed_enabled));
        ui.label(on_off(ball.delayed));
        ui.end_row();
    });
}

fn playfield(ui: &mut Ui, tia: &A2600Tia) {
    ui.label(text::title("Playfield and colours"));
    let [p0, p1, p2] = tia.playfield;
    ui.monospace(format!(
        "PF0 {}  PF1 {}  PF2 {}",
        bits(p0),
        bits(p1),
        bits(p2)
    ));
    let control = tia.control;
    ui.monospace(format!(
        "CTRLPF ${control:02X} · reflect {} · score {} · priority {}",
        on_off(control & 1 != 0),
        on_off(control & 2 != 0),
        on_off(control & 4 != 0),
    ));
    let [c0, c1, cf, cb] = tia.colours;
    ui.monospace(format!(
        "COLUP0 ${c0:02X}  COLUP1 ${c1:02X}  COLUPF ${cf:02X}  COLUBK ${cb:02X}"
    ));
}

fn motion_state(ui: &mut Ui, tia: &A2600Tia) {
    ui.label(text::title("HMOVE"));
    ui.monospace(format!(
        "Compare step {} of 16 · accepted on this line: {}",
        tia.hmove_step,
        yes_no(tia.hmove_on_line),
    ));
    let queued: Vec<String> = tia
        .queued
        .iter()
        .flatten()
        .map(|write| {
            format!(
                "${:02X} = ${:02X} in {} clock{}",
                write.register,
                write.data,
                write.clocks,
                if write.clocks == 1 { "" } else { "s" },
            )
        })
        .collect();
    if queued.is_empty() {
        ui.weak("No register write is in flight.");
    } else {
        ui.monospace(format!("In flight: {}", queued.join(" · ")));
    }
}

/// The object inspector: positions, motion, graphics, colours and playfield.
pub(super) fn objects(ui: &mut Ui, view: &A2600Debug) {
    let tia = &view.tia;
    position(ui, tia);
    ui.separator();
    players(ui, tia);
    missiles(ui, tia);
    ball(ui, tia);
    ui.separator();
    playfield(ui, tia);
    ui.separator();
    motion_state(ui, tia);
}

/// The collision matrix: which of the fifteen latches are set.
pub(super) fn collisions(ui: &mut Ui, view: &A2600Debug) {
    let latches = view.tia.collisions;
    ui.label(text::title("Collision latches"));
    ui.weak(format!(
        "{} of 15 latches set. A write to CXCLR clears them.",
        latches.count()
    ));
    Grid::new("a2600 collisions").striped(true).show(ui, |ui| {
        ui.label("");
        for source in A2600Source::ALL {
            ui.label(text::label(source.label()));
        }
        ui.end_row();
        for row in A2600Source::ALL {
            ui.label(text::label(row.label()));
            for column in A2600Source::ALL {
                if row == column {
                    ui.label("–");
                } else if latches.hit(row, column) {
                    ui.label("Hit");
                } else {
                    ui.label("·");
                }
            }
            ui.end_row();
        }
    });
    ui.separator();
    ui.label(text::title("Registers"));
    let names = [
        "CXM0P", "CXM1P", "CXP0FB", "CXP1FB", "CXM0FB", "CXM1FB", "CXBLPF", "CXPPMM",
    ];
    ui.horizontal_wrapped(|ui| {
        for (name, value) in names.iter().zip(latches.registers) {
            ui.monospace(format!("{name} ${value:02X}"));
        }
    });
}

const NOTES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// The equal-tempered note nearest a pitch in hertz, with the offset in
/// cents, at concert pitch A4 = 440 Hz.
pub(super) fn note(hertz: f64) -> String {
    let semitones = 12. * (hertz / 440.).log2() + 69.;
    let nearest = semitones.round();
    let cents = ((semitones - nearest) * 100.).round() as i32;
    let number = nearest as i32;
    format!(
        "{}{} {:+} cents",
        NOTES[number.rem_euclid(12) as usize],
        number.div_euclid(12) - 1,
        cents
    )
}

fn waveform(channel: A2600Channel) -> String {
    match channel.waveform() {
        A2600Waveform::Constant => "Constant level".to_owned(),
        A2600Waveform::Tone { shifts } => format!("Tone, {shifts} shifts per cycle"),
        A2600Waveform::Noise { shifts } => format!("Noise, repeats in {shifts}"),
    }
}

fn pitch(channel: A2600Channel, sound: &A2600Sound) -> String {
    let Some(millihertz) = channel.pitch_millihertz(sound.shift_millihertz) else {
        return "None".to_owned();
    };
    let hertz = millihertz as f64 / 1000.;
    if hertz < 1. {
        return format!("{hertz:.3} Hz");
    }
    // A noise sequence has no single note, so only the repeat rate is shown.
    match channel.waveform() {
        A2600Waveform::Tone { .. } => format!("{hertz:.1} Hz · {}", note(hertz)),
        _ => format!("{hertz:.1} Hz repeat"),
    }
}

/// Both audio channels with their mode, divider, volume and resulting pitch.
pub(super) fn sound(ui: &mut Ui, view: &A2600Debug) {
    ui.label(text::title("Audio channels"));
    sound_channels(ui, &view.sound, |_, _| {});
    ui.weak(
        "Pitch is the nominal rate of the waveform's repeat, from AUDF and the output shift \
         rate. A noise setting repeats at that rate but has no single note.",
    );
}

pub(super) fn sound_channels(
    ui: &mut Ui,
    sound: &A2600Sound,
    mut controls: impl FnMut(&mut Ui, usize),
) {
    Grid::new("a2600 sound").striped(true).show(ui, |ui| {
        header(
            ui,
            &[
                "Channel", "AUDC", "AUDF", "AUDV", "Waveform", "Pitch", "Divider", "Shift 4",
                "Shift 5", "Output",
            ],
        );
        for (index, channel) in sound.channels.into_iter().enumerate() {
            ui.label(format!("Channel {index}"));
            ui.monospace(format!("${:X}", channel.control));
            ui.monospace(format!("${:02X}", channel.frequency));
            ui.monospace(format!("${:X}", channel.volume));
            ui.label(waveform(channel));
            ui.label(pitch(channel, sound));
            ui.monospace(channel.divider.to_string());
            ui.monospace(format!("{:04b}", channel.shift4));
            ui.monospace(format!("{:05b}", channel.shift5));
            ui.label(if channel.output { "High" } else { "Low" });
            controls(ui, index);
            ui.end_row();
        }
    });
    ui.monospace(format!(
        "Audio phase {} of 228 · last averages {} and {}",
        sound.phase, sound.stems[0], sound.stems[1],
    ));
}

fn port_row(ui: &mut Ui, name: &str, latch: u8, direction: u8, pins: u8, read: u8) {
    ui.label(name);
    ui.monospace(bits(latch));
    ui.monospace(bits(direction));
    ui.monospace(bits(pins));
    ui.monospace(bits(read));
    ui.end_row();
}

fn switches(ui: &mut Ui, riot: &A2600Riot) {
    let switches = riot.switches();
    ui.label(text::title("Console switches"));
    Grid::new("a2600 switches").striped(true).show(ui, |ui| {
        let held = |held: bool| if held { "Held" } else { "Released" };
        ui.label("Game reset");
        ui.label(held(switches.reset));
        ui.end_row();
        ui.label("Game select");
        ui.label(held(switches.select));
        ui.end_row();
        ui.label("TV type");
        ui.label(if switches.colour {
            "Colour"
        } else {
            "Black and white"
        });
        ui.end_row();
        ui.label("Left difficulty");
        ui.label(if switches.left_a { "A" } else { "B" });
        ui.end_row();
        ui.label("Right difficulty");
        ui.label(if switches.right_a { "A" } else { "B" });
        ui.end_row();
    });
}

/// The RIOT: interval timer, edge detector, ports and console switches.
pub(super) fn riot(ui: &mut Ui, view: &A2600Debug) {
    let riot = &view.riot;
    ui.label(text::title("Interval timer"));
    ui.monospace(format!(
        "INTIM ${:02X} ({}) · counts every {} cycle{} · next count in {}",
        riot.timer,
        riot.timer,
        riot.interval,
        if riot.interval == 1 { "" } else { "s" },
        riot.remaining,
    ));
    ui.monospace(format!(
        "Timer flag {} · edge flag {} · PA7 detects a {} edge",
        on_off(riot.timer_flag),
        on_off(riot.edge_flag),
        if riot.rising_edge {
            "rising"
        } else {
            "falling"
        },
    ));
    ui.weak("This view reads no register, so no flag clears.");
    ui.separator();
    ui.label(text::title("Ports"));
    Grid::new("a2600 ports").striped(true).show(ui, |ui| {
        header(ui, &["Port", "Latch", "Direction", "Pins", "Read"]);
        port_row(
            ui,
            "SWCHA",
            riot.swcha_latch,
            riot.swacnt,
            riot.controller_pins,
            riot.swcha,
        );
        port_row(
            ui,
            "SWCHB",
            riot.swchb_latch,
            riot.swbcnt,
            riot.switch_pins,
            riot.swchb,
        );
    });
    ui.weak("A direction bit set makes that pin an output.");
    ui.separator();
    switches(ui, riot);
}
