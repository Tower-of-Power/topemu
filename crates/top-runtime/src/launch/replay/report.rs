// SPDX-License-Identifier: MPL-2.0
//! What a movie says about itself, read without running it.

use serde::Serialize;
use top_host_api::{
    EnhancementClass, entry_binds,
    wire::{Entry, EntryKind},
};
use top_workbench::{
    BenchMovie, Console, Manifest, Medium, MovieStart, Record, SeatManifest, TaintReason,
};

use super::{cards, first_of_each_file, hex, scheme, target};

/// A movie, for people and tools. Fields are counted from the power-on of the
/// machine, so a movie that starts from a state does not begin at 0.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report<'a> {
    start: Start,
    /// The field after the last one.
    end_field: u64,
    /// How many fields the movie plays.
    fields: u64,
    machines: Vec<Machine<'a>>,
    /// Where a playback is compared with the recording.
    anchors: Vec<AnchorRow>,
    /// Host events in the log.
    events: usize,
    /// Changes of the machine that the log does not hold.
    taint: Vec<TaintRow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rerecords: Option<u64>,
    metadata: Vec<Note<'a>>,
    replay: Replay<'a>,
}

impl Report<'_> {
    /// The system and the game of the first console, by the movie's names.
    #[must_use]
    pub fn title(&self) -> Option<(&str, &str)> {
        let machine = self.machines.first()?;
        Some((machine.system, machine.consoles.first()?.name))
    }

    /// The core key of the first machine.
    #[must_use]
    pub fn core(&self) -> Option<&str> {
        self.machines.first().map(|machine| machine.core)
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Start {
    /// `powerOn`, `state` or `externalState`.
    kind: &'static str,
    field: u64,
    /// Of the state file that is kept outside the movie.
    #[serde(skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Machine<'a> {
    system: &'a str,
    core: &'a str,
    profile: &'a str,
    epoch: u32,
    schema: String,
    consoles: Vec<ConsoleRow<'a>>,
    entries: Vec<EntryRow<'a>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConsoleRow<'a> {
    name: &'a str,
    media: Vec<Image<'a>>,
    firmware: Vec<Image<'a>>,
    /// The saves that the machine started with. The movie holds them.
    saves: Vec<Image<'a>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Image<'a> {
    role: &'a str,
    /// What `digest` is: `SHA-256` of the bytes, or the `fingerprint` that
    /// the family makes.
    scheme: &'static str,
    digest: String,
    size: u64,
}

/// An option, a cheat, a patch or a pack that was active.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct EntryRow<'a> {
    id: &'a str,
    kind: &'static str,
    class: &'static str,
    value: &'a str,
    default: bool,
    /// Whether the playback needs the same value.
    binds: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AnchorRow {
    field: u64,
    /// The state hash of each machine.
    states: Vec<Option<String>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TaintRow {
    field: u64,
    machine: u8,
    reason: &'static str,
}

#[derive(Debug, Serialize)]
struct Note<'a> {
    key: &'a str,
    value: &'a str,
}

/// Whether [`open`](super::open) knows how to start the movie, and what it asks
/// for. The media, the behaviour epoch and the state schema are compared with
/// those of a machine, so only when the movie opens.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Replay<'a> {
    supported: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    /// One file each, in the order to give them. The strips of e-Reader cards
    /// come last. A card file that holds several of them is given once.
    media_files: Vec<Image<'a>>,
}

/// Read a movie without running it.
#[must_use]
pub fn inspect(movie: &BenchMovie) -> Report<'_> {
    let (kind, sha256) = match &movie.start {
        MovieStart::PowerOn { .. } => ("powerOn", None),
        MovieStart::Cut(_) => ("state", None),
        MovieStart::Reference { sha256, .. } => ("externalState", Some(hex(sha256))),
    };
    let first = movie.start.turns();
    let machines = match &movie.manifest {
        Manifest::Bound { seats, .. } => seats.iter().map(machine).collect(),
        _ => Vec::new(),
    };
    let records = movie.log.records();
    Report {
        start: Start {
            kind,
            field: first,
            sha256,
        },
        end_field: movie.end,
        fields: movie.end.saturating_sub(first),
        machines,
        anchors: movie
            .anchors
            .iter()
            .map(|anchor| AnchorRow {
                field: anchor.at.turns,
                states: anchor
                    .seats
                    .iter()
                    .map(|mark| mark.map(|mark| format!("{:016x}", mark.state)))
                    .collect(),
            })
            .collect(),
        events: records
            .iter()
            .filter(|record| !matches!(record, Record::Taint { .. }))
            .count(),
        taint: records.iter().filter_map(taint).collect(),
        rerecords: movie.counters.as_ref().map(|counters| counters.rerecords),
        metadata: movie
            .metadata
            .iter()
            .map(|(key, value)| Note { key, value })
            .collect(),
        replay: replay(movie),
    }
}

fn machine(row: &SeatManifest) -> Machine<'_> {
    Machine {
        system: &row.system,
        core: &row.law.core,
        profile: &row.law.profile,
        epoch: row.law.epoch,
        schema: format!("{:016x}", row.law.schema),
        consoles: row.consoles.iter().map(console).collect(),
        entries: row.entries.iter().map(entry).collect(),
    }
}

fn console(row: &Console) -> ConsoleRow<'_> {
    ConsoleRow {
        name: &row.name,
        media: row.media.iter().map(image).collect(),
        firmware: row.firmware.iter().map(image).collect(),
        saves: row
            .durable
            .iter()
            .map(|save| Image {
                role: &save.role,
                scheme: "SHA-256",
                digest: hex(&save.sha256),
                size: save.bytes.len() as u64,
            })
            .collect(),
    }
}

fn image(medium: &Medium) -> Image<'_> {
    Image {
        role: &medium.role,
        scheme: scheme(medium),
        digest: hex(&medium.digest),
        size: medium.size,
    }
}

fn card(strip: &cards::Strip) -> Image<'static> {
    Image {
        role: cards::STRIP,
        scheme: "SHA-256",
        digest: hex(&strip.id.sha256),
        size: strip.id.len,
    }
}

fn entry(entry: &Entry) -> EntryRow<'_> {
    EntryRow {
        id: &entry.id,
        kind: match entry.kind {
            EntryKind::Option => "option",
            EntryKind::Hack => "hack",
            EntryKind::Cheat => "cheat",
            EntryKind::ContentPatch => "contentPatch",
            EntryKind::Pack => "pack",
            EntryKind::FirmwareAlternative => "firmwareAlternative",
        },
        class: match entry.class {
            EnhancementClass::Content => "content",
            EnhancementClass::Configuration => "configuration",
            EnhancementClass::MachineAltering => "machineAltering",
            EnhancementClass::FinalPresentation => "finalPresentation",
            EnhancementClass::InformedPresentation => "informedPresentation",
        },
        value: &entry.value,
        default: entry.default,
        binds: entry_binds(entry),
    }
}

fn taint(record: &Record) -> Option<TaintRow> {
    let Record::Taint { turn, seat, reason } = record else {
        return None;
    };
    Some(TaintRow {
        field: *turn,
        machine: seat.0,
        reason: match *reason {
            TaintReason::DEBUGGER => "debugger",
            TaintReason::TOOL => "tool",
            _ => "other",
        },
    })
}

fn replay(movie: &BenchMovie) -> Replay<'_> {
    match target(movie) {
        Ok((family, row)) => Replay {
            supported: true,
            reason: None,
            media_files: first_of_each_file(&family.media(row))
                .map(|(_, medium)| image(medium))
                .chain(family.strips(movie).iter().map(card))
                .collect(),
        },
        Err(reason) => Replay {
            supported: false,
            reason: Some(reason),
            media_files: Vec::new(),
        },
    }
}
