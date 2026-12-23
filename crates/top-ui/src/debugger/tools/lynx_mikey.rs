// SPDX-License-Identifier: MPL-2.0
//! The Atari Lynx Mikey panel: the eight timers with their clock chain, the
//! interrupt latches, the LCD scan-out position, the UART and the I/O pins.
//! The snapshot comes from the probe; this module only prints it.
use egui::Ui;
use top_host_api::{
    FamilyCommand, LynxCommand, LynxMikeyPin, LynxMikeyView, LynxTimerClock, LynxTimerNode,
    LynxTimerRow, WorkspaceCommand,
};

fn node(node: LynxTimerNode) -> String {
    match node {
        LynxTimerNode::Timer(number) => format!("timer {number}"),
        LynxTimerNode::Audio(number) => format!("audio {number}"),
    }
}

fn clock(clock: LynxTimerClock) -> String {
    match clock {
        LynxTimerClock::Prescaler { period_ticks } => format!("every {period_ticks} ticks"),
        LynxTimerClock::Linked {
            source: Some(source),
        } => format!("after {}", node(source)),
        LynxTimerClock::Linked { source: None } => "linked, no source".to_owned(),
    }
}

fn timer_flags(row: &LynxTimerRow) -> String {
    [
        (row.done, "done"),
        (row.borrow_in, "borrow in"),
        (row.borrow_out, "borrow out"),
        (row.last_clock, "last clock"),
        (row.irq_enabled, "IRQ on"),
        (row.irq_pending, "IRQ pending"),
    ]
    .into_iter()
    .filter_map(|(set, name)| set.then_some(name))
    .collect::<Vec<_>>()
    .join(" · ")
}

const fn pin(pin: LynxMikeyPin) -> &'static str {
    match pin {
        LynxMikeyPin::ExternalPower => "EXTPW",
        LynxMikeyPin::CartAddressData => "CART AD",
        LynxMikeyPin::NoExp => "NOEXP",
        LynxMikeyPin::Rest => "REST",
        LynxMikeyPin::Audin => "AUDIN",
    }
}

const fn yes(flag: bool) -> &'static str {
    if flag { "yes" } else { "no" }
}

pub(super) fn show(ui: &mut Ui, view: Option<&LynxMikeyView>) -> Option<WorkspaceCommand> {
    let Some(view) = view else {
        ui.label("Mikey is unavailable at this cut.");
        return None;
    };
    // The history is present exactly while the session keeps it.
    let kept = view.history.is_some();
    let mut command = None;
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(if kept {
                "Stop history"
            } else {
                "Keep history"
            })
            .clicked()
        {
            command = Some(WorkspaceCommand::Family(FamilyCommand::Lynx(
                LynxCommand::MikeyHistory(!kept),
            )));
        }
        ui.weak(if kept {
            "Stopping drops the kept timer clocks and palette writes."
        } else {
            "Keeps the timer clocks and the palette writes with the line and pixel they took effect at."
        });
    });
    egui::ScrollArea::both()
        .id_salt("lynx-mikey")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            timers(ui, view);
            ui.add_space(8.);
            interrupts_and_lcd(ui, view);
            ui.add_space(8.);
            serial_and_pins(ui, view);
            if let Some(history) = &view.history {
                ui.add_space(8.);
                ui.strong("History");
                ui.monospace(format!(
                    "{} timer ticks kept, {} dropped · {} palette changes kept, {} dropped",
                    history.timer_ticks.len(),
                    history.dropped_timer_ticks,
                    history.palette_changes.len(),
                    history.dropped_palette_changes
                ));
                for change in history.palette_changes.iter().rev().take(16) {
                    ui.monospace(format!(
                        "line {:3}  pixel {:3}  pen {:X}  ${:03X} -> ${:03X}",
                        change.line, change.pixel, change.index, change.old_gbr, change.new_gbr
                    ));
                }
            }
        });
    command
}

fn timers(ui: &mut Ui, view: &LynxMikeyView) {
    ui.strong("Timers");
    ui.weak(format!(
        "Prescaler phase {}. A linked timer counts the borrows of the timer before it.",
        view.prescaler_phase
    ));
    ui.monospace(" #  BKUP  CNT   CTLA  CTLB  Queued  Clock               Flags");
    for (number, row) in view.timers.iter().enumerate() {
        ui.monospace(format!(
            "{number:>2}  ${:02X}   ${:02X}   ${:02X}   ${:02X}   {:>6}  {:<18}  {}",
            row.bkup,
            row.cnt,
            row.ctla,
            row.ctlb,
            row.queued_links,
            clock(row.clock),
            timer_flags(row)
        ));
    }
}

fn interrupts_and_lcd(ui: &mut Ui, view: &LynxMikeyView) {
    let irq = &view.interrupts;
    ui.strong("Interrupts");
    ui.monospace(format!(
        "INTSET ${:02X}   INTRST ${:02X}   timer mask ${:02X}   effective mask ${:02X}   IRQ line asserted: {}",
        irq.intset,
        irq.intrst,
        irq.timer_mask,
        irq.effective_mask,
        yes(irq.irq_asserted)
    ));
    ui.add_space(8.);
    let lcd = &view.lcd;
    ui.strong("LCD");
    ui.monospace(format!(
        "DISPCTL ${:02X}   PBKUP ${:02X}   DISPADR ${:04X}   latched ${:04X}   DMA at ${:04X}",
        lcd.dispctl, lcd.pbkup, lcd.dispadr, lcd.latched_dispadr, lcd.dma_address
    ));
    ui.monospace(format!(
        "line {}   pixel {}   burst group {}   {} ticks into the line   {} visible lines",
        lcd.line, lcd.pixel, lcd.burst_group, lcd.line_ticks_elapsed, lcd.visible_lines
    ));
    ui.monospace(format!(
        "in the visible area: {}   rest: {}   blanked: {}",
        yes(lcd.visible),
        yes(lcd.rest),
        yes(lcd.blanked)
    ));
}

fn serial_and_pins(ui: &mut Ui, view: &LynxMikeyView) {
    let uart = &view.uart;
    ui.strong("UART");
    ui.monospace(format!(
        "SERCTL ${:02X}   control ${:02X}   SERDAT ${:02X}   divider {}   turbo: {}",
        uart.serctl,
        uart.control,
        uart.serdat,
        uart.divider,
        yes(uart.turbo)
    ));
    let hold = uart
        .tx_hold
        .map_or_else(|| "empty".to_owned(), |byte| format!("${byte:02X}"));
    ui.monospace(format!(
        "transmitting: {}   holding {hold}   received bytes waiting: {}   IRQ level: {}",
        yes(uart.tx_busy),
        uart.rx_len,
        yes(uart.irq_level)
    ));
    ui.monospace(format!(
        "overrun: {}   parity error: {}   framing error: {}",
        yes(uart.overrun),
        yes(uart.parity_error),
        yes(uart.framing_error)
    ));
    ui.add_space(8.);
    let gpio = &view.gpio;
    ui.strong("I/O pins");
    ui.monospace(format!(
        "IODIR ${:02X}   IODAT latch ${:02X}   IODAT as read ${:02X}",
        gpio.iodir, gpio.iodat, gpio.resolved_iodat
    ));
    for state in &gpio.pins {
        ui.monospace(format!(
            "{:<8} {}   {}",
            pin(state.pin),
            if state.output { "output" } else { "input " },
            if state.high { "high" } else { "low" }
        ));
    }
}
