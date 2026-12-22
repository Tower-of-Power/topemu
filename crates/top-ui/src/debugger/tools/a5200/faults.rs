// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 notices with localized Copy prompt text and optional source context.

use egui::Ui;
use top_host_api::{
    GuestFaultsView, Probe, WorkspaceCommand as Action,
    guest::{GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Kind},
};
use top_i18n::t;

use super::super::{guest_faults::notice_row, lynx_events};

pub(in crate::debugger::tools) struct Row {
    finding: GuestDiagnostic,
    source: Option<lynx_events::SelectedSource>,
}

pub(in crate::debugger::tools) fn rows(probe: &dyn Probe, view: GuestFaultsView) -> Vec<Row> {
    view.found
        .into_iter()
        .map(|finding| {
            let source = match finding.detail {
                GuestDetail::A5200 { pc: Some(pc), .. } => lynx_events::capture_selected(probe, pc),
                _ => None,
            };
            Row { finding, source }
        })
        .collect()
}

pub(in crate::debugger::tools) fn show(
    ui: &mut Ui,
    on: bool,
    ram_armed: bool,
    rows: &[Row],
) -> Option<Action> {
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(if on {
                t!("debug-a5200-fault-stop")
            } else {
                t!("debug-a5200-fault-start")
            })
            .clicked()
        {
            action = Some(Action::A5200Faults(!on));
        }
        if on && ui.button(t!("debug-a5200-fault-clear")).clicked() {
            action = Some(Action::ClearA5200Faults);
        }
    });
    if on && !ram_armed {
        ui.weak(t!("debug-a5200-fault-cold"));
    }
    if on && rows.is_empty() {
        ui.label(t!("debug-a5200-fault-empty"));
    }
    for row in rows {
        row.show(ui);
    }
    action
}

impl Row {
    fn show(&self, ui: &mut Ui) {
        let d = self.finding;
        let GuestDetail::A5200 {
            pc,
            value,
            frame,
            line,
            slot,
        } = d.detail
        else {
            return;
        };
        let key = match d.kind {
            Kind::A5200ListWrap => "debug-a5200-fault-list",
            Kind::A5200ScreenWrap => "debug-a5200-fault-screen",
            Kind::A5200BaseBits => "debug-a5200-fault-base",
            Kind::A5200DliOverlap => "debug-a5200-fault-dli",
            Kind::A5200VbiOverrun => "debug-a5200-fault-vbi",
            Kind::A5200UnwrittenVector => "debug-a5200-fault-vector",
            Kind::A5200IrqStorm => "debug-a5200-fault-irq",
            Kind::A5200EarlyPot => "debug-a5200-fault-pot",
            Kind::A5200UninitialisedRam => "debug-a5200-fault-ram",
            Kind::A5200StackOverflow => "debug-a5200-fault-stack",
            Kind::A5200Jam => "debug-a5200-fault-jam",
            Kind::A5200HotspotWrite => "debug-a5200-fault-hotspot",
            _ => return,
        };
        let observation = d.kind.is_a5200_observation();
        let title = if observation {
            t!("debug-a5200-observation")
        } else {
            t!("debug-a5200-fault")
        };
        let body = t!(key);
        let facts = t!(
            "debug-a5200-fault-facts",
            address = format!("${:04X}", d.address),
            frame = frame.to_string(),
            line = line.to_string(),
            slot = slot.to_string(),
        );
        let notice = if d.access == top_host_api::guest::GuestAccess::Exception
            && d.kind != Kind::A5200IrqStorm
        {
            format!("{body}\n{facts}")
        } else {
            let evidence = t!("debug-a5200-fault-value", value = format!("${value:02X}"));
            format!("{body}\n{facts} · {evidence}")
        };
        notice_row(ui, &title, &notice, &t!("debug-a5200-copy-prompt"), || {
            let request = if observation {
                t!("debug-a5200-prompt-observation")
            } else {
                t!("debug-a5200-prompt-fault")
            };
            let mut prompt = format!(
                "Atari 5200\n{title}\n{notice}\n{} · {}\n",
                d.kind.id(),
                d.at
            );
            if let Some(pc) = pc {
                let mut label = format!("${pc:04X}");
                if let Some((symbol, offset)) = self
                    .source
                    .as_ref()
                    .and_then(|source| source.symbol.as_ref())
                {
                    use std::fmt::Write as _;
                    let _ = write!(label, " ({symbol}+{offset:#x})");
                }
                prompt.push_str(&t!("debug-a5200-fault-pc", pc = label));
                prompt.push('\n');
            }
            if let Some((file, line, _)) = self
                .source
                .as_ref()
                .and_then(|source| source.source_line.as_ref())
            {
                use std::fmt::Write as _;
                let _ = writeln!(prompt, "{file}:{line}");
            }
            prompt.push_str(&request);
            prompt
        });
    }
}
