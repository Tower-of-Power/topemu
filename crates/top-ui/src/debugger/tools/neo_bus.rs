// SPDX-License-Identifier: MPL-2.0
//! The Neo Geo family "Bus / IRQ" page (T-NEO-DBG2): per-master waits, 68000 interrupt
//! latencies, the 68000 to Z80 mailbox and the watchdog. The collector keeps the
//! records; this module only lays them out. One page serves every board of the family,
//! so it names nothing of a particular board: the view's profile says what the board has.
use egui::{Grid, Ui};
use top_host_api::{
    NeoBusProfile, NeoBusView, NeoDma, NeoDmaMode, NeoDmaOutcome, NeoDmaSource, NeoDmaTarget,
    NeoIrqOutcome, NeoMailboxKind, NeoMasterWaits, NeoWaitCause, NeoWatchdogKind, SourceId,
    WorkspaceCommand as Action, neo_irq_names, observe,
};

/// Newest rows each list shows.
const SHOWN: usize = 24;

/// The capture switch and, once the session has answered, the records.
pub(super) fn panel(ui: &mut Ui, on: bool, view: Option<&NeoBusView>) -> Option<Action> {
    let command = super::tracking(ui, on, Action::NeoBus, Action::ClearNeoBus);
    if let Some(view) = view {
        show(ui, view);
    } else if on {
        ui.label("Reading session…");
    }
    command
}

fn show(ui: &mut Ui, view: &NeoBusView) {
    if let Some(profile) = view.profile {
        ui.weak(format!(
            "{} · epoch {} · times are board ticks",
            profile.board, view.epoch
        ));
    }
    warnings(ui, view);
    waits(ui, view);
    ui.separator();
    interrupts(ui, view);
    ui.separator();
    mailbox(ui, view);
    ui.separator();
    watchdog(ui, view);
    if view.profile.is_some_and(|profile| profile.dma_hold) {
        ui.separator();
        cd_dma(ui, view);
    }
}

fn warnings(ui: &mut Ui, view: &NeoBusView) {
    if view.gaps != 0 {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!(
                "{} gap(s) in observation. Intervals that crossed one are missing or have no latency.",
                view.gaps
            ),
        );
    }
    let evicted = view.dropped_waits
        + view.dropped_irqs
        + view.dropped_mailbox
        + view.dropped_watchdog
        + view.dropped_dma;
    if evicted != 0 {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("History evicted {evicted} record(s). Totals include them."),
        );
    }
}

fn waits(ui: &mut Ui, view: &NeoBusView) {
    ui.strong("Waits attributed to each master");
    let profile = view.profile;
    Grid::new("neo wait totals").striped(true).show(ui, |ui| {
        for heading in ["Master", "DMA hold", "Sound-bus hold", "Waits"] {
            ui.strong(heading);
        }
        ui.end_row();
        for (name, waits) in [("68000", view.totals.m68k), ("Z80", view.totals.z80)] {
            wait_row(ui, name, waits, profile);
        }
    });
    if let Some(since) = view.snapshot.sound_bus_held_since {
        ui.monospace(format!("The Z80's bus has been held since {}", since.edge));
    }
    ui.weak("A wait is the time from a cycle's request to its grant.");
    ui.label("Newest first");
    for wait in view.waits.iter().rev().take(SHOWN) {
        ui.monospace(format!(
            "{:>12}  {:<5} +{} ticks  {}  ({} → {})",
            wait.at.edge,
            cpu(wait.source),
            wait.wait_ticks,
            cause(wait.cause),
            wait.request_edge,
            wait.grant_edge,
        ));
    }
}

fn wait_row(ui: &mut Ui, name: &str, waits: NeoMasterWaits, profile: Option<NeoBusProfile>) {
    ui.label(name);
    let cell = |ui: &mut Ui, ticks: u64, has: bool| {
        if has {
            ui.monospace(ticks.to_string());
        } else {
            ui.weak("none on this board");
        }
    };
    cell(ui, waits.dma_hold_ticks, profile.is_none_or(|p| p.dma_hold));
    cell(
        ui,
        waits.sound_bus_hold_ticks,
        profile.is_none_or(|p| p.sound_bus_request),
    );
    ui.monospace(waits.waits.to_string());
    ui.end_row();
}

fn interrupts(ui: &mut Ui, view: &NeoBusView) {
    let t = view.totals;
    ui.strong("68000 interrupts");
    ui.monospace(format!(
        "{} asserted · {} accepted · {} withdrawn · {} preempted · {} acknowledges unmatched",
        t.irqs_asserted,
        t.irqs_accepted,
        t.irqs_withdrawn,
        t.irqs_preempted,
        t.irq_accepts_unmatched
    ));
    match view.snapshot.pending_irq {
        Some(pending) => ui.monospace(format!(
            "Pending now: level {} ({}) since {}",
            pending.level,
            sources(pending.sources),
            pending.asserted_at.edge
        )),
        None => ui.weak("Nothing pending at this cut"),
    };
    ui.weak(
        "Latency runs from the interrupt pins to the acknowledge and includes any masked time.",
    );
    for irq in view.irqs.iter().rev().take(SHOWN) {
        let vector = irq
            .vector
            .map_or(String::new(), |vector| format!(" vector ${vector:02x}"));
        ui.monospace(format!(
            "{:>12}  L{} {:<22} {} ticks  {}{vector}",
            irq.asserted_at.edge,
            irq.level,
            sources(irq.sources),
            irq.latency_ticks,
            outcome(irq.outcome),
        ));
    }
}

fn mailbox(ui: &mut Ui, view: &NeoBusView) {
    let t = view.totals;
    ui.strong("68000 → Z80 mailbox");
    ui.monospace(format!(
        "commands: {} posted · {} read · {} dropped · {} polls · {} NMIs",
        t.commands_posted, t.commands_read, t.commands_dropped, t.command_polls, t.nmis_raised
    ));
    ui.monospace(format!(
        "replies:  {} posted · {} read · {} dropped · {} polls",
        t.replies_posted, t.replies_read, t.replies_dropped, t.reply_polls
    ));
    let snapshot = &view.snapshot;
    ui.horizontal_wrapped(|ui| {
        match snapshot.unread_command {
            Some((value, at)) => {
                ui.monospace(format!("Unread command ${value:02x} since {}", at.edge))
            }
            None => ui.weak("No unread command"),
        };
        match snapshot.unread_reply {
            Some((value, at)) => {
                ui.monospace(format!("Unread reply ${value:02x} since {}", at.edge))
            }
            None => ui.weak("No unread reply"),
        };
        match snapshot.nmi_enabled {
            Some(on) => ui.monospace(format!(
                "Z80 NMI {}",
                if on { "enabled" } else { "disabled" }
            )),
            None => ui.weak("Z80 NMI gate unknown"),
        };
    });
    ui.weak("A dropped value was overwritten before it was read. A poll found nothing new.");
    for record in view.mailbox.iter().rev().take(SHOWN) {
        ui.monospace(format!("{:>12}  {}", record.at.edge, mail(record.kind)));
    }
}

fn watchdog(ui: &mut Ui, view: &NeoBusView) {
    let t = view.totals;
    ui.strong("Watchdog");
    let period = view.profile.map_or(0, |p| p.watchdog_period_ticks);
    ui.monospace(format!(
        "{} kicks · {} resets · longest gap {} ticks{}",
        t.watchdog_kicks,
        t.watchdog_resets,
        t.longest_kick_gap_ticks,
        if period == 0 {
            String::new()
        } else {
            format!(" of a {period}-tick period")
        }
    ));
    match view.snapshot.watchdog_armed {
        Some(true) => ui.monospace(format!(
            "Armed · last kick {}",
            view.snapshot
                .last_kick
                .map_or_else(|| "not seen".to_owned(), |at| at.edge.to_string())
        )),
        Some(false) => ui.monospace("Disarmed"),
        None => ui.weak("Arming not observed"),
    };
    for record in view.watchdog.iter().rev().take(SHOWN) {
        ui.monospace(format!("{:>12}  {}", record.at.edge, dog(record.kind)));
    }
}

/// The Neo Geo CD's program DMA: who owns the main bus, the contention it caused and where
/// each transfer's words came from and went (T-NGCD-DMA).
fn cd_dma(ui: &mut Ui, view: &NeoBusView) {
    let t = view.totals.dma;
    ui.strong("CD program DMA");
    match view.snapshot.dma_hold_until {
        Some(until) => ui.monospace(format!(
            "Main bus: held by the program DMA until {}",
            until.edge
        )),
        None => ui.monospace("Main bus: owned by the 68000 at this cut"),
    };
    ui.monospace(format!(
        "{} transfers ({} from the decoder) · {} words stored · {} start(s) stored nothing",
        t.transfers, t.from_decoder, t.stored_words, t.rejected
    ));
    ui.monospace(format!(
        "bus held {} ticks (longest {}) · the 68000 lost {} ticks in {} contended hold(s)",
        t.hold_ticks, t.longest_hold_ticks, t.parked_ticks, t.contended
    ));
    ui.monospace(format!(
        "{} sectors buffered · {} decoder transfer(s) not attributed to a sector",
        t.sectors_buffered, t.unattributed
    ));
    ui.weak(
        "A sector is the one the decoder buffered at the address the transfer read. It is \
         unknown when the panel did not see that sector arrive.",
    );
    ui.label("Newest first");
    for record in view.dma.iter().rev().take(SHOWN) {
        ui.monospace(dma_row(record));
    }
}

fn dma_row(record: &NeoDma) -> String {
    let what = match record.outcome {
        NeoDmaOutcome::Applied => format!("{} → {}", dma_source(record), dma_destination(record)),
        NeoDmaOutcome::Unarmed => "stored nothing: no decoder transfer was armed".to_owned(),
        NeoDmaOutcome::Unsupported => {
            "stored nothing: the program or an address did not resolve".to_owned()
        }
        NeoDmaOutcome::ZeroCount => "stored nothing: zero count".to_owned(),
    };
    let words = if record.words == record.programmed {
        format!("{} words", record.words)
    } else {
        format!("{} of {} words", record.words, record.programmed)
    };
    let hold = match record.parked_ticks {
        _ if record.outcome != NeoDmaOutcome::Applied => String::new(),
        Some(lost) => format!(" · held {} ticks, 68000 lost {lost}", record.hold_ticks),
        None => format!(" · held {} ticks", record.hold_ticks),
    };
    format!(
        "{:>12}  {:<14} {what} · {words}{hold}",
        record.at.edge,
        record.mode.map_or("unknown mode", dma_mode),
    )
}

fn dma_source(record: &NeoDma) -> String {
    match record.source {
        NeoDmaSource::Generated => "generated".to_owned(),
        NeoDmaSource::Memory { address } => format!("RAM ${address:06x}"),
        NeoDmaSource::Decoder { dac, .. } => {
            let sector = match (record.source_lba, record.source_last_lba) {
                (Some(first), Some(last)) if first == last => format!("sector {first}"),
                (Some(first), Some(last)) => format!("sectors {first}-{last}"),
                (Some(first), None) => format!("sector {first}, then unknown"),
                (None, Some(last)) => format!("unknown, then sector {last}"),
                (None, None) => "sector unknown".to_owned(),
            };
            format!("decoder ${dac:04x} ({sector})")
        }
    }
}

fn dma_destination(record: &NeoDma) -> String {
    format!(
        "${:06x} {}",
        record.destination & 0xff_ffff,
        record.target.map_or("", dma_target)
    )
}

const fn dma_mode(mode: NeoDmaMode) -> &'static str {
    match mode {
        NeoDmaMode::Fill => "fill",
        NeoDmaMode::Copy => "copy",
        NeoDmaMode::Expand => "expand",
        NeoDmaMode::DecoderCopy => "decoder copy",
        NeoDmaMode::DecoderExpand => "decoder expand",
        NeoDmaMode::AddressWords => "address words",
        NeoDmaMode::AddressBytes => "address bytes",
        _ => "other mode",
    }
}

const fn dma_target(target: NeoDmaTarget) -> &'static str {
    match target {
        NeoDmaTarget::Program => "(program RAM)",
        NeoDmaTarget::Palette => "(palette)",
        NeoDmaTarget::Sprite => "(sprite window)",
        NeoDmaTarget::Pcm => "(PCM window)",
        NeoDmaTarget::Fix => "(fix window)",
        NeoDmaTarget::SoundRam => "(Z80 RAM window)",
        _ => "(other store)",
    }
}

fn cpu(source: SourceId) -> &'static str {
    match u16::try_from(source.0).ok() {
        Some(observe::SOURCE_M68000) => "68000",
        Some(observe::SOURCE_Z80) => "Z80",
        _ => "Unknown CPU",
    }
}

fn cause(cause: NeoWaitCause) -> &'static str {
    match cause {
        NeoWaitCause::DmaHold => "DMA hold",
        NeoWaitCause::SoundBusHold => "sound-bus hold",
    }
}

fn sources(mask: u8) -> String {
    let names = neo_irq_names(mask);
    if names.is_empty() {
        "no request".to_owned()
    } else {
        names.join(" + ")
    }
}

const fn outcome(outcome: NeoIrqOutcome) -> &'static str {
    match outcome {
        NeoIrqOutcome::Accepted => "accepted",
        NeoIrqOutcome::Withdrawn => "withdrawn",
        NeoIrqOutcome::Preempted => "preempted",
    }
}

fn delay(ticks: Option<u64>) -> String {
    ticks.map_or_else(String::new, |ticks| format!(" after {ticks} ticks"))
}

fn mail(kind: NeoMailboxKind) -> String {
    match kind {
        NeoMailboxKind::CommandPosted {
            value,
            nmi,
            dropped,
        } => format!(
            "command ${value:02x} posted{}{}",
            if nmi { " · NMI" } else { "" },
            if dropped {
                " · replaced an unread command"
            } else {
                ""
            }
        ),
        NeoMailboxKind::CommandRead { value, delay_ticks } => {
            format!("command ${value:02x} read{}", delay(delay_ticks))
        }
        NeoMailboxKind::ReplyPosted { value, dropped } => format!(
            "reply ${value:02x} posted{}",
            if dropped {
                " · replaced an unread reply"
            } else {
                ""
            }
        ),
        NeoMailboxKind::ReplyRead { value, delay_ticks } => {
            format!("reply ${value:02x} read{}", delay(delay_ticks))
        }
        NeoMailboxKind::NmiGate { enabled } => {
            format!("Z80 NMI {}", if enabled { "enabled" } else { "disabled" })
        }
    }
}

fn dog(kind: NeoWatchdogKind) -> String {
    match kind {
        NeoWatchdogKind::Kick { gap_ticks } => match gap_ticks {
            Some(gap) => format!("kick, {gap} ticks after the previous"),
            None => "kick".to_owned(),
        },
        NeoWatchdogKind::Armed => "armed".to_owned(),
        NeoWatchdogKind::Disarmed => "disarmed".to_owned(),
        NeoWatchdogKind::Reset => "expired: board reset".to_owned(),
    }
}
