// SPDX-License-Identifier: MPL-2.0
//! Neo Geo Pocket hardware viewers and the BIOS system-call log.
//!
//! Every number is copied at the cut. The raster page shows the line in progress and the
//! values that line latched; earlier lines are not retained. Mute only changes the preview
//! on this page.
use crate::design::text;
use egui::{Grid, Ui};
use top_host_api::{
    NgpBiosCall, NgpBiosForm, NgpBiosLogView, NgpChip, NgpFlashBusy, NgpFlashChip, NgpFlashPhase,
    NgpHaltMode, NgpHardwareView, NgpMixControl, NgpMixSource, NgpVoice, ngp_bios_signature,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Page {
    #[default]
    Raster,
    Graphics,
    Peripherals,
    Sound,
    Flash,
}

pub(super) fn hardware(
    ui: &mut Ui,
    view: &NgpHardwareView,
    page: &mut Page,
    mix: &mut NgpMixControl,
) {
    ui.horizontal_wrapped(|ui| {
        for (next, name) in [
            (Page::Raster, "Raster"),
            (Page::Graphics, "Graphics"),
            (Page::Peripherals, "Peripherals"),
            (Page::Sound, "Sound"),
            (Page::Flash, "Flash"),
        ] {
            ui.selectable_value(page, next, name);
        }
    });
    ui.separator();
    match *page {
        Page::Raster => raster(ui, view),
        Page::Graphics => graphics(ui, view),
        Page::Peripherals => peripherals(ui, view),
        Page::Sound => sound(ui, view, mix),
        Page::Flash => flash(ui, view),
    }
}

pub(super) fn bios(ui: &mut Ui, view: &NgpBiosLogView) {
    ui.label(text::title("BIOS calls"));
    ui.label(format!(
        "{} calls · {} dropped",
        view.calls.len(),
        view.dropped
    ));
    if view.calls.is_empty() {
        ui.label("Run or step to record system calls.");
        return;
    }
    ui.weak("Arguments are bank 3 at the call. Results are bank 3 at the return.");
    for call in view.calls.iter().rev().take(64) {
        ui.monospace(call_line(call));
    }
}

fn raster(ui: &mut Ui, view: &NgpHardwareView) {
    let raster = &view.video.raster;
    ui.label(text::title("Raster"));
    ui.label(format!(
        "Line {} of {} · {} pixels drawn",
        raster.line, raster.terminal, raster.rendered
    ));
    ui.label(format!(
        "H counter ${:02X} · status ${:02X} · control ${:02X}",
        raster.h_counter, raster.status, raster.control
    ));
    ui.label(format!(
        "VINT {} · HINT {} · VBlank {} · HBlank {} · drawing {}",
        on(raster.vint_enabled()),
        on(raster.hint_enabled()),
        on(raster.vblank()),
        on(raster.hblank_pin),
        on(raster.drawing),
    ));
    let latched = &raster.latched;
    ui.label(text::label("Latched for this line"));
    ui.monospace(format!(
        "Window origin {:3},{:3}  size {:3},{:3}",
        latched.window_origin[0],
        latched.window_origin[1],
        latched.window_size[0],
        latched.window_size[1]
    ));
    ui.monospace(format!(
        "Scroll {:3},{:3}  {:3},{:3} · sprites {:3},{:3} · plane 2 {}",
        latched.scroll[0],
        latched.scroll[1],
        latched.scroll[2],
        latched.scroll[3],
        latched.sprite_offset[0],
        latched.sprite_offset[1],
        if latched.plane2_front {
            "in front"
        } else {
            "behind"
        }
    ));
    ui.weak("This line only. Earlier lines are not kept.");
}

fn graphics(ui: &mut Ui, view: &NgpHardwareView) {
    let video = &view.video;
    let chip = match video.chip {
        NgpChip::K1ge => "K1GE",
        NgpChip::K2ge => "K2GE",
    };
    ui.label(text::title(format!("{chip} graphics")));
    if video.chip == NgpChip::K2ge {
        ui.label(format!(
            "Palettes {}",
            if video.compatibility {
                "K1GE compatible"
            } else {
                "native colour"
            }
        ));
    }
    let window = video.window.rect();
    ui.label(match window {
        Some(rect) => format!(
            "Window {},{} – {},{}",
            rect.left, rect.top, rect.right, rect.bottom
        ),
        None => "Window clips the whole picture".into(),
    });
    ui.label(format!(
        "Outside index {} · negative {} · background {} index {}",
        video.outside.index,
        on(video.outside.negative),
        if video.background.enabled {
            "on"
        } else {
            "off"
        },
        video.background.index
    ));
    for (index, plane) in video.planes.iter().enumerate() {
        ui.monospace(format!(
            "Plane {} scroll {:3},{:3} · {} map entries",
            index + 1,
            plane.scroll[0],
            plane.scroll[1],
            plane.map.len()
        ));
    }
    let shown = video
        .sprites
        .iter()
        .filter(|sprite| sprite.on_screen())
        .count();
    ui.label(format!(
        "{} sprites on screen of {}",
        shown,
        video.sprites.len()
    ));
    Grid::new("ngp sprites").striped(true).show(ui, |ui| {
        for label in ["#", "Tile", "X", "Y", "Depth"] {
            ui.label(text::label(label));
        }
        ui.end_row();
        for sprite in video
            .sprites
            .iter()
            .filter(|sprite| sprite.on_screen())
            .take(16)
        {
            ui.monospace(sprite.index.to_string());
            ui.monospace(format!("${:03X}", sprite.tile));
            ui.monospace(sprite.position[0].to_string());
            ui.monospace(sprite.position[1].to_string());
            ui.monospace(sprite.depth.to_string());
            ui.end_row();
        }
    });
}

fn peripherals(ui: &mut Ui, view: &NgpHardwareView) {
    let mcu = &view.mcu;
    ui.label(text::title("TMP95C061"));
    let divisor = mcu
        .gear_divisor()
        .map_or_else(|| "reserved".into(), |divisor| format!("÷{divisor}"));
    ui.label(format!("Gear {} {}", mcu.gear & 7, divisor));
    ui.label(format!(
        "HALT {} · clocks {} · watchdog {}{}",
        halt(mcu.halt_mode()),
        if mcu.gated { "gated" } else { "running" },
        if mcu.watchdog_enabled() {
            "enabled"
        } else {
            "off"
        },
        if mcu.watchdog_running {
            " · counting"
        } else {
            ""
        }
    ));
    let timers = &mcu.timers;
    ui.label(format!(
        "Prescaler {} · T0 {} T1 {} T2 {} T3 {} T4 {} T5 {}",
        on(timers.prescaler_running()),
        on(timers.enabled(0)),
        on(timers.enabled(1)),
        on(timers.enabled(2)),
        on(timers.enabled(3)),
        on(timers.enabled(4)),
        on(timers.enabled(5)),
    ));
    ui.monospace(format!(
        "T0/T1 ${:02X}/{:02X}  T2/T3 ${:02X}/{:02X}  T4 ${:04X}  T5 ${:04X}",
        timers.pairs[0].count[0],
        timers.pairs[0].count[1],
        timers.pairs[1].count[0],
        timers.pairs[1].count[1],
        timers.wide[0].count,
        timers.wide[1].count
    ));
    let armed = mcu.dma.iter().filter(|channel| channel.armed()).count();
    ui.label(format!("{armed} micro-DMA channels armed"));
    for channel in mcu.dma.iter().filter(|channel| channel.armed()) {
        let trigger = channel.trigger().map_or("unassigned", |info| info.name);
        ui.monospace(format!(
            "DMA{} ${:06X} → ${:06X} × {} · {trigger}",
            channel.channel, channel.source, channel.destination, channel.count
        ));
    }
    let rtc = &mcu.rtc;
    match rtc.fields() {
        Some(calendar) => {
            ui.label(format!(
                "RTC {:02}-{:02}-{:02} {:02}:{:02}:{:02} · clock {} · alarm {}",
                calendar.year,
                calendar.month,
                calendar.day,
                calendar.hour,
                calendar.minute,
                calendar.second,
                on(rtc.running()),
                on(rtc.alarm_armed()),
            ));
        }
        None => {
            ui.label(format!(
                "RTC registers are not valid BCD · clock {} · alarm {}",
                on(rtc.running()),
                on(rtc.alarm_armed())
            ));
        }
    }
    let next = mcu.irq.next().map(|next| {
        let name = top_host_api::NGP_IRQ_SOURCES
            .get(usize::from(next.index))
            .map_or("?", |info| info.name);
        if next.via_dma {
            format!("{name} via DMA")
        } else {
            name.into()
        }
    });
    ui.label(format!(
        "Next interrupt {}",
        next.as_deref().unwrap_or("none")
    ));
    let pending = mcu
        .irq
        .rows()
        .into_iter()
        .filter(|row| row.pending)
        .map(|row| row.info.name)
        .collect::<Vec<_>>();
    ui.label(if pending.is_empty() {
        "No interrupt pending".into()
    } else {
        format!("Pending {}", pending.join(", "))
    });
}

fn sound(ui: &mut Ui, view: &NgpHardwareView, mix: &mut NgpMixControl) {
    let sound = &view.sound;
    ui.label(text::title("T6W28"));
    ui.label(if sound.psg_selected {
        "Output follows the PSG"
    } else {
        "Output follows the DACs"
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(text::label("Preview"));
        for (source, name) in [
            (NgpMixSource::Voice(NgpVoice::Tone0), "Tone 1"),
            (NgpMixSource::Voice(NgpVoice::Tone1), "Tone 2"),
            (NgpMixSource::Voice(NgpVoice::Tone2), "Tone 3"),
            (NgpMixSource::Voice(NgpVoice::Noise), "Noise"),
            (NgpMixSource::Dac, "DAC"),
        ] {
            let mut heard = mix.audible(source);
            if ui.checkbox(&mut heard, name).changed() {
                *mix = mix.with_muted(source, !heard);
            }
        }
    });
    let [left, right] = sound.mixed_q24(*mix);
    ui.monospace(format!("Mixed  L {}   R {}", percent(left), percent(right)));
    ui.weak("Mute changes this preview only.");
    for voice in &sound.voices {
        ui.monospace(format!(
            "{:<6} period {:4}  count {:4}  {}  L {:2}  R {:2}",
            voice_name(voice.voice),
            voice.period,
            voice.countdown,
            if voice.gate { "high" } else { "low" },
            voice.attenuation[0],
            voice.attenuation[1]
        ));
    }
    ui.monospace(format!(
        "Noise {} rate {} · LFSR ${:04X}",
        if sound.noise_white() {
            "white"
        } else {
            "periodic"
        },
        sound.noise_rate(),
        sound.lfsr
    ));
    ui.monospace(format!(
        "DAC  L ${:02X}  R ${:02X}",
        sound.dac[0], sound.dac[1]
    ));
}

fn flash(ui: &mut Ui, view: &NgpHardwareView) {
    ui.label(text::title("Cartridge flash"));
    if view.flash.chips.iter().all(Option::is_none) {
        ui.label("No flash chip is fitted.");
        return;
    }
    for chip in view.flash.chips.iter().flatten() {
        chip_line(ui, chip);
    }
}

fn chip_line(ui: &mut Ui, chip: &NgpFlashChip) {
    ui.label(text::label(format!("Chip select {}", chip.select)));
    ui.label(format!(
        "{} Mbit at ${:06X} · manufacturer ${:02X} device ${:02X}",
        chip.megabits, chip.base, chip.manufacturer, chip.device
    ));
    ui.label(format!(
        "{} · {} · {} dirty · {} protected",
        if chip.writable {
            "Writable"
        } else {
            "Read only"
        },
        phase(chip.phase),
        chip.dirty_blocks(),
        chip.protected_blocks()
    ));
    ui.label(busy(chip));
}

fn call_line(call: &NgpBiosCall) -> String {
    let name = call.name.unwrap_or("unnamed");
    let form = match call.form {
        NgpBiosForm::Swi => "SWI",
        NgpBiosForm::Call => "CALL",
    };
    let signature = ngp_bios_signature(call.id);
    let args = fields(&call.arguments);
    let result = match &call.returned {
        Some(returned) => format!(" → {}", fields(&returned.outputs)),
        None if signature.outputs.is_empty() => String::new(),
        None => " → …".into(),
    };
    format!(
        "${:06X}  {form} ${:02X} {name}  {args}{result}",
        call.pc, call.id
    )
}

fn fields(values: &[top_host_api::NgpBiosValue]) -> String {
    if values.is_empty() {
        return "—".into();
    }
    values
        .iter()
        .map(|value| format!("{}=${:X}", value.name, value.value))
        .collect::<Vec<_>>()
        .join(" ")
}

fn busy(chip: &NgpFlashChip) -> String {
    match chip.busy {
        NgpFlashBusy::Idle if chip.stalled => {
            "Program stalled: the byte needs an erase first".into()
        }
        NgpFlashBusy::Idle => "Idle".into(),
        NgpFlashBusy::Program { offset, data } => {
            format!("Programming ${:06X} with ${data:02X}", chip.base + offset)
        }
        NgpFlashBusy::Erase { block } => format!("Erasing block {block}"),
    }
}

fn phase(phase: NgpFlashPhase) -> &'static str {
    match phase {
        NgpFlashPhase::Array => "array",
        NgpFlashPhase::Unlocked1 => "unlock 1",
        NgpFlashPhase::Unlocked2 => "unlock 2",
        NgpFlashPhase::Program => "program",
        NgpFlashPhase::EraseSetup => "erase setup",
        NgpFlashPhase::EraseUnlocked1 => "erase unlock 1",
        NgpFlashPhase::EraseConfirm => "erase confirm",
    }
}

fn halt(mode: NgpHaltMode) -> &'static str {
    match mode {
        NgpHaltMode::Run => "RUN",
        NgpHaltMode::Stop => "STOP",
        NgpHaltMode::Idle => "IDLE",
        NgpHaltMode::Unspecified => "unspecified",
    }
}

fn voice_name(voice: NgpVoice) -> &'static str {
    match voice {
        NgpVoice::Tone0 => "Tone 1",
        NgpVoice::Tone1 => "Tone 2",
        NgpVoice::Tone2 => "Tone 3",
        NgpVoice::Noise => "Noise",
    }
}

fn percent(q24: u32) -> String {
    let percent = u64::from(q24) * 100 / (1 << 24);
    format!("{percent}%")
}

fn on(value: bool) -> &'static str {
    if value { "on" } else { "off" }
}
