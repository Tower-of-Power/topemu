// SPDX-License-Identifier: MPL-2.0
//! Bounded Neo Geo sound-command history.

use super::{
    Args, DebugError, FamilyCommand, Output, Result, Server, ToolError, WorkspaceCommand,
    Ym2610Command,
};
use serde_json::{Value, json};
use top_host_api::{
    MAX_YM2610_PROVENANCE, MAX_YM2610_PROVENANCE_PAGE, Ym2610AdpcmAction as Action,
    Ym2610AdpcmEvent as Voice, Ym2610Epoch, Ym2610ProvenancePage as Page,
    Ym2610ProvenanceQuery as Query, Ym2610ProvenanceRow as Row, Ym2610SampleReads,
    Ym2610SampleRequest, Ym2610SoundEvent as Event, evidence::OccurrenceId,
};

fn byte(args: &Args, name: &str) -> Result<Option<u8>> {
    args.int(name)
        .map(|value| {
            u8::try_from(value).map_err(|_| ToolError(format!("`{name}` must be from 0 to 255.")))
        })
        .transpose()
}

fn query(args: &Args) -> Result<Query> {
    let bank = byte(args, "bank")?;
    if bank.is_some_and(|b| b > 1) {
        return Err(ToolError::new(
            "Bank must be 0 (port A, ADPCM-B) or 1 (port B, ADPCM-A).",
        ));
    }
    Ok(Query {
        after: args.int("after").unwrap_or(0),
        offset: usize::try_from(args.int("offset").unwrap_or(0))
            .map_err(|_| ToolError::new("Offset is too large."))?,
        limit: usize::try_from(args.count("limit", 128, MAX_YM2610_PROVENANCE_PAGE as u64)?)
            .map_err(|_| ToolError::new("Limit is too large."))?,
        command: byte(args, "command")?,
        epoch: args.int("epoch"),
        bank,
        reg: byte(args, "reg")?,
        writes_only: args.text("action") == Some("writes"),
    })
}

fn epoch(id: Ym2610Epoch) -> Value {
    json!({"sequence": id.sequence, "command": id.command})
}

fn describe(row: &Row, oldest: Option<u64>) -> Value {
    let mut value = match row.event {
        Event::Post { nmi, enabled } => {
            json!({"kind":"command_post","nmi":nmi,"nmi_enabled":enabled})
        }
        Event::Overwritten => json!({"kind":"overwritten"}),
        Event::Clear { port } => json!({"kind":"command_clear","port":port}),
        Event::Gate { enabled } => json!({"kind":"nmi_gate","enabled":enabled}),
        Event::Raised { edge } => json!({"kind":"nmi_raised","edge":edge}),
        Event::Accepted { edge, sample } => {
            json!({"kind":"nmi_accepted","edge":edge,"sample_tick":sample})
        }
        Event::Read { value } => json!({"kind":"command_read","port":0,"value":value}),
        Event::Reply { value } => json!({"kind":"reply_post","port":12,"value":value}),
        Event::ReplyRead { value, reply } => {
            json!({"kind":"reply_read","value":value,"reply_sequence":reply})
        }
        Event::Select { bank, reg } => {
            json!({"kind":"ym_select","port":4 + 2 * bank,"bank":bank,"reg":reg})
        }
        Event::Write { bank, reg, value } => {
            json!({"kind":"ym_write","port":5 + 2 * bank,"bank":bank,"reg":reg,"value":value})
        }
        Event::IgnoredData { bank, value } => {
            json!({"kind":"ignored_data","bank":bank,"value":value})
        }
        Event::UnknownSelection { bank, value } => {
            json!({"kind":"unknown_selection","bank":bank,"value":value})
        }
        Event::Reset => json!({"kind":"reset"}),
        Event::HostCommand { value } => json!({"kind":"host_command","value":value}),
        Event::Gap => json!({"kind":"gap"}),
    };
    value["sequence"] = row.sequence.into();
    value["tick"] = row.tick.into();
    value["epoch"] = json!(row.epoch.map(|e| e.sequence));
    value["command"] = json!(row.epoch.map(|e| e.command));
    value["post_evicted"] = json!(row.epoch.is_some_and(|e| Some(e.sequence) < oldest));
    crate::neo_debug::producer(&mut value, row.producer);
    if let Some(pc) = row.producer {
        let location = pc.mapping.and_then(|m| m.scope.at(u64::from(pc.pc)));
        value["physical_pc"] =
            json!(location.map(top_host_api::evidence::QualifiedLocation::physical_offset));
    }
    value
}

fn installation(id: OccurrenceId) -> Value {
    json!({"store":6, "segment":id.segment.0.to_string(), "generation":id.ordinal.to_string()})
}

fn observed(reads: &Ym2610SampleReads) -> Value {
    let spans: Vec<_> = reads
        .spans
        .iter()
        .flatten()
        .map(|s| json!({"start":s.start, "end":s.end, "pcm":s.generation.map(installation)}))
        .collect();
    json!({
        "bytes":reads.bytes, "unbacked":reads.unbacked, "first_tick":reads.first_tick,
        "last_tick":reads.last_tick, "spans":spans, "omitted":reads.omitted
    })
}

fn requested(sample: &Ym2610SampleRequest) -> Value {
    let spans: Vec<_> = sample
        .spans
        .iter()
        .flatten()
        .map(|s| json!({"start":s.start, "end":s.end}))
        .collect();
    let pcm_start = sample.pcm_start.map(installation);
    json!({
        "start_addr":sample.start_addr, "end_addr":sample.end_addr,
        "spans":spans, "pcm_start":pcm_start
    })
}

fn voice(v: &Voice) -> Value {
    let action = match v.action {
        Action::KeyOn => "key_on",
        Action::Dump => "dump",
        Action::Stop => "stop",
        Action::Reset => "reset",
        Action::DeltaN => "delta_n",
    };
    let rate = v
        .rate
        .map(|r| json!({"numerator":r.numerator,"denominator":r.denominator}));
    json!({
        "channel":v.channel, "action":action, "pan":v.pan, "level":v.level,
        "master_level":v.master_level, "repeat":v.repeat, "delta_n":v.delta_n,
        "nibble_hz":rate, "requested":v.requested.as_ref().map(requested),
        "observed":v.observed.as_ref().map(observed)
    })
}

fn describe_page<R>(
    page: &Page<R>,
    q: &Query,
    key: &str,
    split: fn(&R) -> (&Row, &[Voice]),
) -> Value {
    let s = page.status;
    let mut result = json!({
        "board":page.board_name, "tick":page.cut.edge, "tick_hz":page.tick_hz,
        "available":page.available, "recording":s.recording,
        "start_tick":s.start, "end_tick":s.end, "pre_capture":s.start != 0,
        "capacity":MAX_YM2610_PROVENANCE, "retained":s.retained, "oldest":page.oldest,
        "evicted":s.evicted, "lost":s.lost, "gaps":s.gaps, "unqualified":s.unqualified,
        "truncated":s.evicted != 0 || s.lost != 0,
        "disabled_posts":s.disabled_posts, "unmatched_nmis":s.unmatched_nmis,
        "overwritten":s.overwritten, "unmatched_reads":s.unmatched_reads,
        "unmatched_writes":s.unmatched_writes, "sample_reads":s.sample_reads,
        "unattributed_reads":s.unattributed_reads, "lost_reads":s.lost_reads,
        "pending":s.pending.map(epoch), "active":s.active.map(epoch),
    });
    if q.limit != 0 {
        let end = q.offset.saturating_add(page.rows.len());
        result["offset"] = q.offset.into();
        result["next_offset"] = json!(page.more.then_some(end));
        result["last_sequence"] = json!(page.rows.last().map(|r| split(r).0.sequence));
        result["more"] = page.more.into();
        result[key] = page
            .rows
            .iter()
            .map(|r| {
                let (source, voices) = split(r);
                let mut row = describe(source, page.oldest);
                if !voices.is_empty() {
                    row["engine"] = if matches!(source.event, Event::Write { bank: 1, .. }) {
                        "A"
                    } else {
                        "B"
                    }
                    .into();
                    row["voices"] = voices.iter().map(voice).collect();
                }
                row
            })
            .collect::<Vec<_>>()
            .into();
    }
    result
}

pub(crate) fn provenance(server: &mut Server, args: &Args) -> Result<Output> {
    let action = args.text("action");
    let adpcm = action == Some("adpcm");
    let filter = if matches!(action, Some("events" | "writes" | "adpcm")) {
        query(args)?
    } else {
        if [
            "after", "offset", "limit", "command", "epoch", "bank", "reg",
        ]
        .iter()
        .any(|k| args.has(k))
        {
            return Err(ToolError::new(
                "Only events, writes and adpcm accept filters or paging.",
            ));
        }
        Query::default()
    };
    let command = match action {
        Some("start") => Some(Ym2610Command::Provenance(true)),
        Some("stop") => Some(Ym2610Command::Provenance(false)),
        Some("clear") => Some(Ym2610Command::ClearProvenance),
        Some("status" | "events" | "writes" | "adpcm") => None,
        _ => {
            return Err(ToolError::new(
                "Expected start, status, stop, events, writes, adpcm or clear.",
            ));
        }
    };
    let result = server.session()?.probe(move |probe| {
        if let Some(command) = command {
            WorkspaceCommand::Family(FamilyCommand::Ym2610(command)).apply(probe)?;
        }
        let ym = probe.ym2610_ext().ok_or(DebugError::Unsupported)?;
        if adpcm {
            Ok(describe_page(
                &ym.ym2610_adpcm(&filter)?,
                &filter,
                "adpcm",
                |row| (&row.source, &row.voices),
            ))
        } else {
            let key = if filter.writes_only {
                "writes"
            } else {
                "events"
            };
            Ok(describe_page(
                &ym.ym2610_provenance(&filter)?,
                &filter,
                key,
                |row| (row, &[]),
            ))
        }
    })?;
    Ok(result.into())
}
