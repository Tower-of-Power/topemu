// SPDX-License-Identifier: MPL-2.0
use super::{Command, describe, hex, listing_row, mono};
use egui::{Align, Button, CollapsingHeader, Label, RichText, ScrollArea, Ui};
use top_host_api::{
    DebugCpu, Location, Rule, RuleId, RuleSelector, SourceId, SourceRow, SourceView,
};

#[derive(Default)]
pub(super) struct Pane {
    pub(super) interleaved: bool,
    followed: Option<(String, u32, usize)>,
}

impl Pane {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        cpu: &DebugCpu,
        current: Option<&Location>,
        source: &SourceView,
        rules: &[(RuleId, Rule)],
    ) -> Option<Command> {
        CollapsingHeader::new("Source")
            .id_salt("source excerpt")
            .default_open(true)
            .show(ui, |ui| self.excerpt(ui, cpu, current, source, rules))
            .body_returned
            .flatten()
    }

    fn excerpt(
        &mut self,
        ui: &mut Ui,
        cpu: &DebugCpu,
        current: Option<&Location>,
        source: &SourceView,
        rules: &[(RuleId, Rule)],
    ) -> Option<Command> {
        let SourceView::Excerpt {
            file,
            current_line,
            lines,
            diagnostic,
        } = source
        else {
            if let SourceView::Unavailable(message) = source {
                ui.label(message);
            }
            self.followed = None;
            return None;
        };

        ui.horizontal(|ui| {
            ui.checkbox(&mut self.interleaved, "Interleave disassembly");
            let location = format!("{file}:{current_line}");
            ui.add(Label::new(RichText::new(&location).monospace()).truncate())
                .on_hover_text(location);
        });
        if let Some(message) = diagnostic {
            ui.label(message);
        }
        // The runtime's first excerpt after toggling can still have the old
        // layout. Follow again when its disassembly actually arrives.
        let instruction_rows = if self.interleaved {
            lines
                .iter()
                .map(|row| row.listing.len() + usize::from(row.listing_truncated))
                .sum()
        } else {
            0
        };
        let follow = (file.clone(), *current_line, instruction_rows);
        let recenter = self.followed.as_ref() != Some(&follow);
        self.followed = Some(follow);
        let mut command = None;
        ScrollArea::vertical()
            .id_salt("source excerpt")
            .max_height(225.)
            .animated(false)
            .show(ui, |ui| {
                for row in lines {
                    let line = row.line;
                    let here = line == *current_line;
                    let binding = binding(rules, cpu.source, file, line);
                    ui.push_id((file, line), |ui| {
                        ui.horizontal(|ui| {
                            let gutter = ui.add_enabled(
                                row.can_break || binding.is_some(),
                                Button::selectable(
                                    binding.is_some(),
                                    if binding.is_some() { "*" } else { "·" },
                                )
                                .min_size(egui::vec2(20., 0.)),
                            );
                            let action = if binding.is_some() { "Remove" } else { "Set" };
                            let label = format!("{action} breakpoint at {file}:{line}");
                            ui.ctx()
                                .accesskit_node_builder(gutter.id, |node| node.set_label(&label));
                            let clicked = gutter.clicked();
                            gutter.on_hover_text(&label);
                            let mut text =
                                RichText::new(format!("{line:>5}  {}", row.text)).monospace();
                            if here {
                                text = text.strong().color(ui.visuals().warn_fg_color);
                            }
                            let response = ui.add(Label::new(text).truncate());
                            if here {
                                describe(ui, &response, "Current source line");
                                if recenter {
                                    response.scroll_to_me(Some(Align::Center));
                                }
                            }
                            if let Some((_, Some(actual))) = binding
                                && actual != line
                            {
                                ui.weak(format!("Bound to line {actual}"));
                            }
                            if clicked {
                                command = Some(binding.map_or_else(
                                    || set_rule(cpu.source, file, line),
                                    |(id, _)| Command::Clear(id),
                                ));
                            }
                        });
                        if self.interleaved {
                            disassembly(ui, cpu, current, row);
                        }
                    });
                }
            });
        command
    }
}

fn binding(
    rules: &[(RuleId, Rule)],
    source: SourceId,
    file: &str,
    line: u32,
) -> Option<(RuleId, Option<u32>)> {
    rules.iter().find_map(|(id, rule)| {
        if rule.source == source
            && let RuleSelector::SourceLine {
                file: path,
                line: requested,
                bound_line,
            } = &rule.selector
            && path == file
            && (*requested == line || *bound_line == Some(line))
        {
            Some((*id, *bound_line))
        } else {
            None
        }
    })
}

fn disassembly(ui: &mut Ui, cpu: &DebugCpu, current: Option<&Location>, row: &SourceRow) {
    if row.listing.is_empty() && !row.listing_truncated {
        return;
    }
    ui.indent("source instructions", |ui| {
        for instruction in &row.listing {
            let here = current.is_some_and(|location| location.pc == instruction.pc);
            let (job, _) = listing_row(
                ui,
                instruction,
                [0, hex(&instruction.bytes).len()],
                super::listing_address(cpu, instruction.pc),
                here,
                false,
            );
            ui.add(Label::new(job).truncate());
        }
        if row.listing_truncated {
            ui.add(Label::new(mono(ui, "Additional instructions omitted")).truncate());
        }
    });
}

fn set_rule(source: SourceId, file: &str, line: u32) -> Command {
    Command::SetRule(Rule {
        source,
        selector: RuleSelector::SourceLine {
            file: file.into(),
            line,
            bound_line: None,
        },
    })
}

pub(super) fn parse_rule(source: SourceId, text: &str) -> Option<Command> {
    let (file, line) = text.rsplit_once(':')?;
    // Two digits before four is a bank-qualified address, not a file.
    let banked = file.len() == 2 && line.len() == 4 && u8::from_str_radix(file, 16).is_ok();
    if matches!(file, "" | "m68k" | "z80") || banked {
        return None;
    }
    Some(set_rule(source, file, line.parse().ok()?))
}

pub(super) fn rule_label(name: &str, file: &str, line: u32, bound_line: Option<u32>) -> String {
    if let Some(bound) = bound_line
        && bound != line
    {
        format!("{name} {file}:{line} (bound to line {bound})")
    } else {
        format!("{name} {file}:{line}")
    }
}
