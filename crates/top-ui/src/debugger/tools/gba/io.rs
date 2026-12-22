// SPDX-License-Identifier: MPL-2.0

use egui::{ScrollArea, Ui};
use top_host_api::{GbaDmaView, GbaIoPanel, GbaTimerView};
use top_i18n::t;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::debugger) enum Page {
    #[default]
    Display,
    Dma(u8),
    Timer(u8),
    Irq,
    GamePak,
    InputSerial,
    Sound,
}

pub(in crate::debugger) fn show(ui: &mut Ui, view: &GbaIoPanel, page: &mut Page) {
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(page, Page::Display, t!("debug-gba-ppu"));
        for channel in 0..4 {
            ui.selectable_value(page, Page::Dma(channel), format!("DMA{channel}"));
        }
        for channel in 0..4 {
            ui.selectable_value(page, Page::Timer(channel), format!("TM{channel}"));
        }
        ui.selectable_value(page, Page::Irq, "IRQ");
        ui.selectable_value(page, Page::GamePak, "WAITCNT");
        ui.selectable_value(page, Page::InputSerial, "KEY / SIO");
        ui.selectable_value(page, Page::Sound, "SOUNDCNT");
    });
    ScrollArea::vertical().show(ui, |ui| match *page {
        Page::Display => display(ui, &view.ppu, view.line),
        Page::Dma(ch) => dma(ui, view.dma[usize::from(ch)], ch, view.dma_owner),
        Page::Timer(ch) => timer(ui, view.timers[usize::from(ch)], ch),
        Page::Irq => {
            const SOURCES: &[(&str, u8, u16)] = &[
                ("VBlank", 0, 1),
                ("HBlank", 1, 1),
                ("VCOUNT", 2, 1),
                ("TM0", 3, 1),
                ("TM1", 4, 1),
                ("TM2", 5, 1),
                ("TM3", 6, 1),
                ("SIO", 7, 1),
                ("DMA0", 8, 1),
                ("DMA1", 9, 1),
                ("DMA2", 10, 1),
                ("DMA3", 11, 1),
                ("KEYPAD", 12, 1),
                ("Game Pak", 13, 1),
            ];
            fields(ui, "IE", view.ie, SOURCES);
            fields(ui, "IF", view.flags, SOURCES);
            fields(ui, "IME", view.ime, &[("IRQ", 0, 1)]);
        }
        Page::GamePak => game_pak(ui, view),
        Page::InputSerial => input_serial(ui, view),
        Page::Sound => sound(ui, view),
    });
}

fn fields(ui: &mut Ui, name: &str, value: u16, fields: &[(&str, u8, u16)]) {
    ui.monospace(format!("{name:<10} ${value:04X}"));
    ui.horizontal_wrapped(|ui| {
        for &(name, shift, mask) in fields {
            let bits = (value >> shift) & mask;
            if name.starts_with("debug-gba-") {
                ui.monospace(format!("{}={bits}", t!(name)));
            } else {
                ui.monospace(format!("{name}={bits}"));
            }
        }
    });
    ui.separator();
}

fn display(ui: &mut Ui, r: &[u16; 43], line: u8) {
    ui.monospace(format!("VCOUNT    {line}"));
    fields(
        ui,
        "DISPCNT",
        r[0],
        &[
            ("debug-gba-mode", 0, 7),
            ("debug-gba-page", 4, 1),
            ("debug-gba-hblank-obj", 5, 1),
            ("debug-gba-obj-layout", 6, 1),
            ("debug-gba-blank", 7, 1),
            ("BG0", 8, 1),
            ("BG1", 9, 1),
            ("BG2", 10, 1),
            ("BG3", 11, 1),
            ("OBJ", 12, 1),
            ("WIN0", 13, 1),
            ("WIN1", 14, 1),
            ("OBJWIN", 15, 1),
        ],
    );
    fields(
        ui,
        "DISPSTAT",
        r[2],
        &[
            ("VBlank", 0, 1),
            ("HBlank", 1, 1),
            ("debug-gba-vcount-match", 2, 1),
            ("VBlank IRQ", 3, 1),
            ("HBlank IRQ", 4, 1),
            ("VCOUNT IRQ", 5, 1),
            ("LYC", 8, 255),
        ],
    );
    for bg in 0..4 {
        fields(
            ui,
            &format!("BG{bg}CNT"),
            r[4 + bg],
            &[
                ("debug-gba-priority", 0, 3),
                ("debug-gba-charblock", 2, 3),
                ("debug-gba-mosaic", 6, 1),
                ("8 bpp", 7, 1),
                ("debug-gba-screenblock", 8, 31),
                ("debug-gba-wrap", 13, 1),
                ("debug-gba-size", 14, 3),
            ],
        );
        ui.monospace(format!(
            "BG{bg}HOFS {} · BG{bg}VOFS {}",
            r[8 + bg * 2],
            r[9 + bg * 2]
        ));
    }
    windows(ui, r);
}

pub(in crate::debugger) fn windows(ui: &mut Ui, r: &[u16; 43]) {
    const BLEND: [&str; 4] = [
        "debug-gba-blend-none",
        "debug-gba-blend-alpha",
        "debug-gba-blend-light",
        "debug-gba-blend-dark",
    ];
    ui.horizontal_wrapped(|ui| {
        for (name, value) in ["WIN0H", "WIN1H", "WIN0V", "WIN1V"]
            .into_iter()
            .zip(&r[32..36])
        {
            let [end, start] = value.to_le_bytes();
            ui.monospace(format!("{name} {start} → {end}"));
        }
    });
    for (name, mask) in ["WIN0", "WIN1", "WINOUT", "OBJWIN"]
        .into_iter()
        .zip(r[36].to_le_bytes().into_iter().chain(r[37].to_le_bytes()))
    {
        fields(
            ui,
            name,
            u16::from(mask),
            &[
                ("BG0", 0, 1),
                ("BG1", 1, 1),
                ("BG2", 2, 1),
                ("BG3", 3, 1),
                ("OBJ", 4, 1),
                ("FX", 5, 1),
            ],
        );
    }
    fields(
        ui,
        "BLDCNT",
        r[40],
        &[
            ("BG0₁", 0, 1),
            ("BG1₁", 1, 1),
            ("BG2₁", 2, 1),
            ("BG3₁", 3, 1),
            ("OBJ₁", 4, 1),
            ("BD₁", 5, 1),
            ("FX", 6, 3),
            ("BG0₂", 8, 1),
            ("BG1₂", 9, 1),
            ("BG2₂", 10, 1),
            ("BG3₂", 11, 1),
            ("OBJ₂", 12, 1),
            ("BD₂", 13, 1),
        ],
    );
    ui.label(t!(BLEND[usize::from((r[40] >> 6) & 3)]));
    let [a, b] = r[41].to_le_bytes().map(|n| (n & 31).min(16));
    let y = (r[42] & 31).min(16);
    ui.monospace(format!("EVA {a}/16 · EVB {b}/16 · EVY {y}/16"));
}

fn dma(ui: &mut Ui, ch: GbaDmaView, index: u8, owner: Option<u8>) {
    ui.monospace(format!(
        "DMA{index}SAD ${:08X} → ${:08X}",
        ch.source, ch.current_source
    ));
    ui.monospace(format!(
        "DMA{index}DAD ${:08X} → ${:08X}",
        ch.destination, ch.current_destination
    ));
    ui.monospace(format!(
        "DMA{index}CNT_L ${:04X} · {} {}",
        ch.count,
        t!("debug-gba-remaining"),
        ch.remaining
    ));
    fields(
        ui,
        &format!("DMA{index}CNT_H"),
        ch.control,
        &[
            ("debug-gba-dst-mode", 5, 3),
            ("debug-gba-src-mode", 7, 3),
            ("debug-gba-repeat", 9, 1),
            ("32 bit", 10, 1),
            ("Game Pak DRQ", 11, 1),
            ("debug-gba-start-timing", 12, 3),
            ("IRQ", 14, 1),
            ("debug-gba-enable", 15, 1),
        ],
    );
    ui.monospace(format!(
        "{} {} · {} {}",
        t!("debug-gba-active"),
        u8::from(owner == Some(index)),
        t!("debug-gba-runnable"),
        u8::from(ch.runnable)
    ));
    if let Some(cycle) = ch.ready {
        ui.monospace(format!("{} {cycle}", t!("debug-gba-ready")));
    }
}

fn timer(ui: &mut Ui, timer: GbaTimerView, index: u8) {
    ui.monospace(format!(
        "TM{index}CNT_L ${:04X} · {} ${:04X}",
        timer.counter,
        t!("debug-gba-reload"),
        timer.reload
    ));
    fields(
        ui,
        &format!("TM{index}CNT_H"),
        u16::from(timer.control),
        &[
            ("debug-gba-prescaler", 0, 3),
            ("debug-gba-cascade", 2, 1),
            ("IRQ", 6, 1),
            ("debug-gba-enable", 7, 1),
        ],
    );
    if timer.control & 4 != 0 && index != 0 {
        ui.monospace(format!("TM{} → TM{index}", index - 1));
    } else {
        ui.monospace(format!(
            "f / {}",
            [1, 64, 256, 1024][usize::from(timer.control & 3)]
        ));
    }
}

fn game_pak(ui: &mut Ui, view: &GbaIoPanel) {
    fields(
        ui,
        "WAITCNT",
        view.waitcnt,
        &[
            ("SRAM", 0, 3),
            ("WS0 N", 2, 3),
            ("WS0 S", 4, 1),
            ("WS1 N", 5, 3),
            ("WS1 S", 7, 1),
            ("WS2 N", 8, 3),
            ("WS2 S", 10, 1),
            ("PHI", 11, 3),
            ("debug-gba-prefetch", 14, 1),
            ("debug-gba-pak-type", 15, 1),
        ],
    );
    let p = view.prefetch;
    ui.label(t!("debug-gba-prefetch"));
    ui.monospace(format!(
        "${:08X} → ${:08X} · {} × {} B",
        p.head, p.fill, p.count, p.width
    ));
    ui.monospace(format!(
        "{} {} · N={}",
        t!("debug-gba-remaining"),
        p.remaining,
        u8::from(p.force_nonsequential)
    ));
}

fn input_serial(ui: &mut Ui, view: &GbaIoPanel) {
    const KEYS: &[(&str, u8, u16)] = &[
        ("A", 0, 1),
        ("B", 1, 1),
        ("SELECT", 2, 1),
        ("START", 3, 1),
        ("→", 4, 1),
        ("←", 5, 1),
        ("↑", 6, 1),
        ("↓", 7, 1),
        ("R", 8, 1),
        ("L", 9, 1),
    ];
    fields(ui, "KEYINPUT", view.keys[0], KEYS);
    fields(ui, "KEYCNT", view.keys[1], KEYS);
    fields(
        ui,
        "KEYCNT",
        view.keys[1],
        &[("IRQ", 14, 1), ("AND", 15, 1)],
    );
    let [sio, rcnt] = view.sio;
    fields(ui, "SIOCNT", sio, &[("MODE", 12, 3), ("IRQ", 14, 1)]);
    match (sio >> 12) & 3 {
        0 | 1 => fields(
            ui,
            "SIOCNT",
            sio,
            &[
                ("SC_INTERNAL", 0, 1),
                ("SC_FAST", 1, 1),
                ("SI", 2, 1),
                ("SO", 3, 1),
                ("START", 7, 1),
            ],
        ),
        2 => fields(
            ui,
            "SIOCNT",
            sio,
            &[
                ("BAUD", 0, 3),
                ("SI", 2, 1),
                ("SD", 3, 1),
                ("ID", 4, 3),
                ("ERROR", 6, 1),
                ("START", 7, 1),
            ],
        ),
        _ => fields(
            ui,
            "SIOCNT",
            sio,
            &[
                ("BAUD", 0, 3),
                ("CTS", 2, 1),
                ("PARITY", 3, 1),
                ("TX", 10, 1),
                ("RX", 11, 1),
            ],
        ),
    }
    fields(
        ui,
        "RCNT",
        rcnt,
        &[
            ("SC", 0, 1),
            ("SD", 1, 1),
            ("SI", 2, 1),
            ("SO", 3, 1),
            ("SC_DIR", 4, 1),
            ("SD_DIR", 5, 1),
            ("SI_DIR", 6, 1),
            ("SO_DIR", 7, 1),
            ("SI_IRQ", 8, 1),
            ("MODE", 14, 3),
        ],
    );
}

fn sound(ui: &mut Ui, view: &GbaIoPanel) {
    let [low, high, status, bias] = view.sound;
    fields(
        ui,
        "SOUNDCNT_L",
        low,
        &[
            ("VOL_R", 0, 7),
            ("VOL_L", 4, 7),
            ("CH_R", 8, 15),
            ("CH_L", 12, 15),
        ],
    );
    fields(
        ui,
        "SOUNDCNT_H",
        high,
        &[
            ("PSG", 0, 3),
            ("FIFO_A_VOL", 2, 1),
            ("FIFO_B_VOL", 3, 1),
            ("A_R", 8, 1),
            ("A_L", 9, 1),
            ("A_TIMER", 10, 1),
            ("B_R", 12, 1),
            ("B_L", 13, 1),
            ("B_TIMER", 14, 1),
        ],
    );
    fields(
        ui,
        "SOUNDCNT_X",
        status,
        &[
            ("CH1", 0, 1),
            ("CH2", 1, 1),
            ("CH3", 2, 1),
            ("CH4", 3, 1),
            ("MASTER", 7, 1),
        ],
    );
    fields(
        ui,
        "SOUNDBIAS",
        bias,
        &[("LEVEL", 1, 511), ("RESOLUTION", 14, 3)],
    );
}
