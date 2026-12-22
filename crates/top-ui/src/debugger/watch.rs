// SPDX-License-Identifier: MPL-2.0
//! Native memory and I/O watchpoint controls.

use core::num::NonZeroU32;
use egui::{Button, TextEdit, Ui};
use top_host_api::{
    AccessFilter, AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugCpu, Probe, Rule,
    RuleAction, RuleOptions, RuleSelector,
};

use super::{Command, WatchEditor, access_name, access_timing, last_address, parse_address};

#[derive(Default)]
pub(super) struct NativeFilters {
    condition: String,
    lanes: String,
    status: Option<u32>,
    every: u32,
    once: bool,
    mpr: bool,
}

impl WatchEditor {
    pub(super) fn show_native(
        &mut self,
        ui: &mut Ui,
        cpu: &DebugCpu,
        ports: AddressSpace,
        port_mask: u64,
    ) -> Option<Command> {
        let pce = cpu.name == top_host_api::PCE_CPU_NAME;
        egui::CollapsingHeader::new(if pce {
            "CPU access rules"
        } else {
            "Memory and I/O rules"
        })
        .id_salt("native access rules")
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if pce {
                    if ui
                        .selectable_label(!self.port && !self.native.mpr, "Logical")
                        .clicked()
                    {
                        self.port = false;
                        self.native.mpr = false;
                    }
                    if ui.selectable_label(self.port, "Physical").clicked() {
                        self.port = true;
                        self.native.mpr = false;
                    }
                    if ui.selectable_label(self.native.mpr, "MPR page").clicked() {
                        self.port = false;
                        self.native.mpr = true;
                    }
                } else {
                    ui.selectable_value(&mut self.port, false, "Memory");
                    if ui.selectable_value(&mut self.port, true, "I/O").clicked()
                        && self.kind == AccessKind::Execute
                    {
                        self.kind = AccessKind::Read;
                    }
                }
                ui.selectable_value(&mut self.kind, AccessKind::Read, "Read");
                ui.selectable_value(&mut self.kind, AccessKind::Write, "Write");
                if pce || !self.port {
                    ui.selectable_value(&mut self.kind, AccessKind::Execute, "Execute");
                }
                if self.kind != AccessKind::Execute {
                    ui.selectable_value(&mut self.phase, AccessPhase::Pre, "Before");
                    ui.selectable_value(&mut self.phase, AccessPhase::Post, "After");
                }
            });
            let execute = self.kind == AccessKind::Execute;
            let post = !execute && self.phase == AccessPhase::Post;
            let has_value = post || self.kind == AccessKind::Write || pce && execute;
            ui.horizontal_wrapped(|ui| {
                let hint = if pce && self.port {
                    "Bank:offset"
                } else if pce && self.native.mpr {
                    "0–7"
                } else {
                    "$address"
                };
                hex_field(ui, "Address", &mut self.address, hint);
                hex_field(ui, "Through", &mut self.end, "Optional");
                if has_value {
                    hex_field(ui, "Value", &mut self.value, "Optional");
                }
                if !execute {
                    hex_field(ui, "Lane mask", &mut self.native.lanes, "Any");
                }
                if post {
                    let description = match self.native.status {
                        Some(0) => "OK",
                        Some(1) => "Bus error",
                        Some(2) => "Open bus",
                        _ => "Any",
                    };
                    egui::ComboBox::new("native status", "Status")
                        .selected_text(description)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.native.status, None, "Any");
                            ui.selectable_value(&mut self.native.status, Some(0), "OK");
                            if !pce {
                                ui.selectable_value(&mut self.native.status, Some(1), "Bus error");
                            }
                            ui.selectable_value(&mut self.native.status, Some(2), "Open bus");
                        });
                }
            });
            ui.horizontal(|ui| {
                let label = ui.label("Condition");
                ui.add(TextEdit::singleline(&mut self.native.condition).hint_text("Optional"))
                    .labelled_by(label.id);
            });
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.action, RuleAction::Stop, "Stop");
                ui.selectable_value(&mut self.action, RuleAction::Mark, "Mark");
                let label = ui.label("Every Nth match");
                self.native.every = self.native.every.max(1);
                ui.add(egui::DragValue::new(&mut self.native.every).range(1..=u32::MAX))
                    .labelled_by(label.id);
                ui.checkbox(&mut self.native.once, "Once");
                let rule = self.native_rule(cpu, ports, port_mask);
                if ui
                    .add_enabled(rule.is_some(), Button::new("Add rule"))
                    .clicked()
                {
                    return rule.map(Command::SetRule);
                }
                None
            })
            .inner
        })
        .body_returned
        .flatten()
    }

    fn native_rule(&self, cpu: &DebugCpu, ports: AddressSpace, port_mask: u64) -> Option<Rule> {
        let pce = cpu.name == top_host_api::PCE_CPU_NAME;
        let (space, limit) = if pce && self.native.mpr {
            (top_host_api::PCE_MPR_SPACE, 7)
        } else if self.port {
            (ports, port_mask)
        } else {
            (cpu.space, last_address(cpu))
        };
        let address = |text: &str| {
            if pce && self.port && text.contains(':') {
                top_host_api::parse_pce_bank_address(text)
                    .map(|address| u64::from(address.physical()))
            } else {
                parse_address(text)
            }
        };
        let start = address(&self.address)?;
        let end = if self.end.trim().is_empty() {
            start
        } else {
            address(&self.end)?
        };
        if start > end || end > limit {
            return None;
        }
        let execute = self.kind == AccessKind::Execute;
        let phase = if execute {
            AccessPhase::Pre
        } else {
            self.phase
        };
        let value =
            if phase == AccessPhase::Post || self.kind == AccessKind::Write || pce && execute {
                optional_hex(&self.value).ok()?
            } else {
                None
            };
        let lanes = if execute {
            0
        } else {
            optional_hex(&self.native.lanes).ok()?.unwrap_or(0)
        };
        let (max_lanes, max_value) = if pce {
            (1, 0xff)
        } else {
            (0xf, u64::from(u32::MAX))
        };
        if lanes > max_lanes || value.is_some_and(|value| value > max_value) {
            return None;
        }
        let condition = self.native.condition.trim();
        Some(Rule {
            source: cpu.source,
            selector: RuleSelector::ConditionalAccess {
                access: AccessFilter {
                    space: AccessSpace::Architectural(space),
                    addresses: start..=end,
                    kind: self.kind,
                    lanes: u8::try_from(lanes).ok()?,
                    phase,
                    value,
                    status: self
                        .native
                        .status
                        .filter(|&status| phase == AccessPhase::Post && (!pce || status != 1)),
                },
                options: RuleOptions {
                    condition: (!condition.is_empty()).then(|| condition.to_owned()),
                    action: self.action,
                    every: NonZeroU32::new(self.native.every).filter(|n| n.get() > 1),
                    once: self.native.once,
                },
            },
        })
    }
}

fn hex_field(ui: &mut Ui, name: &str, value: &mut String, hint: &str) {
    let label = ui.label(name);
    ui.add(
        TextEdit::singleline(value)
            .hint_text(hint)
            .desired_width(80.),
    )
    .labelled_by(label.id);
}

fn optional_hex(text: &str) -> Result<Option<u64>, ()> {
    if text.trim().is_empty() {
        Ok(None)
    } else {
        parse_address(text).map(Some).ok_or(())
    }
}

pub(super) fn describe_native(
    probe: &dyn Probe,
    access: &AccessFilter,
    options: &RuleOptions,
) -> String {
    use core::fmt::Write as _;
    let label = access_name(probe, access.space);
    let timing = access_timing(access.kind, access.phase);
    let start = access.addresses.start();
    let end = access.addresses.end();
    let mut description = format!("{:?} {label} ${start:X}", options.action);
    if end != start {
        let _ = write!(description, "–${end:X}");
    }
    let _ = write!(description, " · {timing}");
    if let Some(value) = access.value {
        let _ = write!(description, " · value ${value:X}");
    }
    if access.lanes != 0 {
        let _ = write!(description, " · lanes ${:X}", access.lanes);
    }
    if let Some(status) = access.status {
        let _ = write!(description, " · status {status}");
    }
    if let Some(condition) = &options.condition {
        let _ = write!(description, " if {condition}");
    }
    if let Some(every) = options.every {
        let _ = write!(description, " every {every}");
    }
    if options.once {
        description.push_str(" once");
    }
    description
}
