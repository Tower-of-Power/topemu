// SPDX-License-Identifier: MPL-2.0
//! Strict v1 TOML loaders and atomic replacement for projects and instruments.
use crate::{
    ENGINE, Effect, Expansion, Id, Instrument, InstrumentFile, MacroTarget, Note, Row, SCHEMA,
    Sample, SampleLoop, Song, Subsong, System,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de, ser};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::Path;

const FILE_MAX: usize = 16 * 1024 * 1024;
const SAMPLE_MAX: usize = 1024 * 1024;
const SAMPLE_TOTAL: usize = 8 * SAMPLE_MAX;
const ENCODED_MAX: usize = SAMPLE_MAX.div_ceil(3) * 4;
const NOTES: [&str; 12] = [
    "C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-",
];

#[derive(Debug)]
pub struct Error(String, Option<RowLocation>);

/// Pattern address for a validation error, before order traversal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RowLocation {
    pub subsong: usize,
    pub channel: usize,
    pub pattern: Id,
    pub row: usize,
}

impl Error {
    #[must_use]
    pub const fn row(&self) -> Option<RowLocation> {
        self.1
    }
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

fn error(reason: impl fmt::Display) -> Error {
    Error(reason.to_string(), None)
}

fn require(condition: bool, path: impl fmt::Display, reason: &str) -> Result<(), Error> {
    if condition {
        Ok(())
    } else {
        Err(error(format_args!("{path}: {reason}")))
    }
}

fn hex(field: &str) -> Option<u8> {
    (field.len() == 2
        && field
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b)))
    .then(|| u8::from_str_radix(field, 16).ok())
    .flatten()
}

impl Serialize for Id {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("{:02X}", self.0))
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let field = String::deserialize(deserializer)?;
        hex(&field)
            .map(Self)
            .ok_or_else(|| de::Error::custom("expected a two-digit uppercase hexadecimal ID"))
    }
}

fn column(field: &str) -> Result<Option<u8>, &'static str> {
    if field == ".." {
        Ok(None)
    } else {
        hex(field).map(Some).ok_or("invalid byte column")
    }
}

fn parse_row(line: &str) -> Result<Row, &'static str> {
    let mut fields = line.split(' ');
    let note = match fields.next() {
        Some("...") => Note::Empty,
        Some("OFF") => Note::Off,
        Some(field) if field.len() == 3 && field.is_ascii() => {
            let pitch = NOTES
                .iter()
                .position(|name| *name == &field[..2])
                .ok_or("invalid note")?;
            let octave = field.as_bytes()[2];
            if !octave.is_ascii_digit() {
                return Err("invalid octave");
            }
            Note::Pitch((octave - b'0') * 12 + u8::try_from(pitch).expect("twelve notes"))
        }
        _ => return Err("invalid note"),
    };
    let instrument = column(fields.next().ok_or("missing instrument column")?)?.map(Id);
    let volume = column(fields.next().ok_or("missing volume column")?)?;
    let mut effects = Vec::new();
    for field in fields {
        if effects.len() == 4 {
            return Err("more than four effect columns");
        }
        let effect = match field {
            "..." => None,
            _ if field.is_ascii() && (3..=4).contains(&field.len()) => {
                let (command, value) = field.split_at(field.len() - 2);
                let command = if command.len() == 1 {
                    hex(&format!("0{command}"))
                } else {
                    hex(command)
                }
                .ok_or("invalid effect command")?;
                Some(Effect {
                    command,
                    value: hex(value).ok_or("invalid effect argument")?,
                })
            }
            _ => return Err("invalid effect column"),
        };
        effects.push(effect);
    }
    if effects.is_empty() {
        return Err("missing effect column");
    }
    Ok(Row {
        note,
        instrument,
        volume,
        effects,
    })
}

impl<'de> Deserialize<'de> for Row {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        parse_row(&String::deserialize(deserializer)?).map_err(de::Error::custom)
    }
}

impl Serialize for Row {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use fmt::Write as _;
        let mut line = match self.note {
            Note::Empty => "...".to_owned(),
            Note::Off => "OFF".to_owned(),
            Note::Pitch(note @ 0..=119) => {
                format!("{}{}", NOTES[usize::from(note % 12)], note / 12)
            }
            Note::Pitch(_) => return Err(ser::Error::custom("invalid note")),
        };
        for byte in [self.instrument.map(|id| id.0), self.volume] {
            match byte {
                Some(byte) => write!(line, " {byte:02X}").expect("write to string"),
                None => line.push_str(" .."),
            }
        }
        for effect in &self.effects {
            match effect {
                Some(Effect { command, value }) => {
                    let width = if *command == 9 { 2 } else { 1 };
                    write!(line, " {command:0width$X}{value:02X}").expect("write to string");
                }
                None => line.push_str(" ..."),
            }
        }
        serializer.serialize_str(&line)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SampleFields {
    codec: Codec,
    rate: u32,
    data: String,
    sha256: String,
    #[serde(rename = "loop", default, skip_serializing_if = "Option::is_none")]
    loop_bounds: Option<SampleLoop>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Codec {
    U8,
}

impl<'de> Deserialize<'de> for Sample {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let fields = SampleFields::deserialize(deserializer)?;
        let length = decoded_length(&fields.data)
            .ok_or_else(|| de::Error::custom("invalid sample length"))?;
        let mut pcm = vec![0; length];
        let written = STANDARD
            .decode_slice(&fields.data, &mut pcm)
            .map_err(de::Error::custom)?;
        if written != length || STANDARD.encode(&pcm) != fields.data {
            return Err(de::Error::custom("noncanonical base64 sample"));
        }
        if format!("{:x}", Sha256::digest(&pcm)) != fields.sha256 {
            return Err(de::Error::custom(
                "sample SHA-256 mismatch (expected lowercase hex)",
            ));
        }
        Ok(Self {
            rate: fields.rate,
            pcm,
            loop_bounds: fields.loop_bounds,
        })
    }
}

impl Serialize for Sample {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        SampleFields {
            codec: Codec::U8,
            rate: self.rate,
            data: STANDARD.encode(&self.pcm),
            sha256: format!("{:x}", Sha256::digest(&self.pcm)),
            loop_bounds: self.loop_bounds,
        }
        .serialize(serializer)
    }
}

fn decoded_length(data: &str) -> Option<usize> {
    let len = data.len();
    let padding = data
        .as_bytes()
        .iter()
        .rev()
        .take_while(|&&b| b == b'=')
        .take(3)
        .count();
    if len == 0 || len > ENCODED_MAX || len % 4 != 0 || padding > 2 {
        return None;
    }
    let decoded = len / 4 * 3 - padding;
    (decoded <= SAMPLE_MAX).then_some(decoded)
}

fn prepare(input: &str) -> Result<toml::Value, Error> {
    require(input.len() <= FILE_MAX, "file", "exceeds 16 MiB")?;
    let mut value: toml::Value = toml::from_str(input).map_err(error)?;
    let mut version = value
        .get("version")
        .and_then(toml::Value::as_integer)
        .ok_or_else(|| error("version: expected an integer"))?;
    require(
        (1..=i64::from(SCHEMA)).contains(&version),
        "version",
        "unsupported schema",
    )?;
    // Upgrade the raw document before decoding and validating it as the current schema.
    while version < i64::from(SCHEMA) {
        version = migrate(version, &mut value)?;
    }
    if let Some(samples) = value.get("samples").and_then(toml::Value::as_table) {
        let mut total = 0;
        for (id, sample) in samples {
            let length = sample
                .get("data")
                .and_then(toml::Value::as_str)
                .and_then(decoded_length)
                .ok_or_else(|| error(format_args!("samples.{id}.data: invalid sample length")))?;
            total += length;
            require(total <= SAMPLE_TOTAL, "samples", "exceeds 8 MiB decoded")?;
        }
    }
    Ok(value)
}

fn migrate(version: i64, value: &mut toml::Value) -> Result<i64, Error> {
    if version == 1 {
        require(
            value.get("target").and_then(toml::Value::as_str) == Some("md"),
            "target",
            "schema 1 supports only md",
        )?;
    }
    if version < 3 {
        require(
            value.get("expansion").is_none() && value.get("pwm_rate").is_none(),
            "expansion",
            "expansion settings require schema 3",
        )?;
    }
    if version < 4 {
        require(
            value.get("target").and_then(toml::Value::as_str) != Some("ngcd"),
            "target",
            "Neo Geo CD requires schema 4",
        )?;
    }
    if version < 5 {
        require(
            value.get("target").and_then(toml::Value::as_str) != Some("a2600"),
            "target",
            "Atari 2600 requires schema 5",
        )?;
    }
    if version < 6 {
        require(
            value.get("target").and_then(toml::Value::as_str) != Some("ngp"),
            "target",
            "Neo Geo Pocket requires schema 6",
        )?;
    }
    if version < 7 {
        require(
            value.get("target").and_then(toml::Value::as_str) != Some("neogeo"),
            "target",
            "Neo Geo cartridge requires schema 7",
        )?;
    }
    if version < 8 {
        require(
            value.get("target").and_then(toml::Value::as_str) != Some("lynx"),
            "target",
            "Atari Lynx requires schema 8",
        )?;
    }
    if version < 9 {
        require(
            value.get("target").and_then(toml::Value::as_str) != Some("gb"),
            "target",
            "Game Boy requires schema 9",
        )?;
    }
    if version < 10 {
        require(
            value.get("target").and_then(toml::Value::as_str) != Some("a7800"),
            "target",
            "Atari 7800 requires schema 10",
        )?;
    }
    value["version"] = toml::Value::Integer(version + 1);
    Ok(version + 1)
}

/// Parse and validate a project.
///
/// # Errors
/// Returns a diagnostic for invalid TOML, schema or song data.
pub fn read_song(input: &str) -> Result<Song, Error> {
    let song: Song = prepare(input)?.try_into().map_err(error)?;
    validate_song(&song)?;
    Ok(song)
}

/// Parse and validate an instrument exchange file.
///
/// # Errors
/// Returns a diagnostic for invalid TOML, schema or instrument data.
pub fn read_instrument(input: &str) -> Result<InstrumentFile, Error> {
    let file: InstrumentFile = prepare(input)?.try_into().map_err(error)?;
    validate_instrument_file(&file)?;
    Ok(file)
}

/// Read a project without allocating more than the file-size limit.
///
/// # Errors
/// Returns an error for I/O, invalid UTF-8 or invalid project data.
pub fn load_song(path: &Path) -> Result<Song, Error> {
    read_path(path, read_song)
}

/// Read an instrument without allocating more than the file-size limit.
///
/// # Errors
/// Returns an error for I/O, invalid UTF-8 or invalid instrument data.
pub fn load_instrument(path: &Path) -> Result<InstrumentFile, Error> {
    read_path(path, read_instrument)
}

fn read_path<T>(path: &Path, parse: fn(&str) -> Result<T, Error>) -> Result<T, Error> {
    parse(&read_bounded(File::open(path).map_err(error)?)?)
}

fn read_bounded(file: impl Read) -> Result<String, Error> {
    let mut bytes = Vec::new();
    file.take(FILE_MAX as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(error)?;
    require(bytes.len() <= FILE_MAX, "file", "exceeds 16 MiB")?;
    String::from_utf8(bytes).map_err(error)
}

/// Write, re-read and validate a same-directory replacement before publishing it.
///
/// # Errors
/// Returns an error for invalid project data or an unsuccessful write, sync or rename.
pub fn save_song(path: &Path, song: &Song) -> Result<(), Error> {
    validate_song(song)?;
    save(path, song, read_song)
}

/// Write, re-read and validate a same-directory replacement before publishing it.
///
/// # Errors
/// Returns an error for invalid instrument data or an unsuccessful write, sync or rename.
pub fn save_instrument(path: &Path, file: &InstrumentFile) -> Result<(), Error> {
    validate_instrument_file(file)?;
    save(path, file, read_instrument)
}

fn save<T: Serialize>(
    path: &Path,
    value: &T,
    parse: fn(&str) -> Result<T, Error>,
) -> Result<(), Error> {
    let encoded = toml::to_string_pretty(value).map_err(error)?;
    require(encoded.len() <= FILE_MAX, "file", "exceeds 16 MiB")?;
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(directory).map_err(error)?;
    file.write_all(encoded.as_bytes()).map_err(error)?;
    file.as_file_mut().rewind().map_err(error)?;
    parse(&read_bounded(file.as_file_mut())?)?;
    match std::fs::metadata(path) {
        Ok(existing) => file
            .as_file()
            .set_permissions(existing.permissions())
            .map_err(error)?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(error(err)),
    }
    file.as_file().sync_all().map_err(error)?;
    file.persist(path).map_err(error)?;
    #[cfg(unix)]
    std::fs::File::open(directory)
        .and_then(|dir| dir.sync_all())
        .map_err(error)?;
    Ok(())
}

fn header(version: u32, engine: u32, ext: &toml::Table) -> Result<(), Error> {
    require(version == SCHEMA, "version", "unsupported schema")?;
    require(engine == ENGINE, "engine", "unsupported tracker semantics")?;
    for (name, value) in ext {
        require(
            value.is_table(),
            format_args!("ext.{name}"),
            "namespace must be a table",
        )?;
    }
    Ok(())
}

fn validate_samples(samples: &BTreeMap<Id, Sample>) -> Result<(), Error> {
    let mut total = 0;
    for (Id(id), sample) in samples {
        let path = format_args!("samples.{id:02X}");
        require(
            (1..=SAMPLE_MAX).contains(&sample.pcm.len()),
            path,
            "decoded length must be 1..=1 MiB",
        )?;
        require(
            (1000..=48_000).contains(&sample.rate),
            path,
            "rate must be 1000..=48000 Hz",
        )?;
        if let Some(bounds) = sample.loop_bounds {
            require(
                bounds.start < bounds.end && bounds.end as usize <= sample.pcm.len(),
                path,
                "invalid half-open loop",
            )?;
        }
        total += sample.pcm.len();
        require(total <= SAMPLE_TOTAL, "samples", "exceeds 8 MiB decoded")?;
    }
    Ok(())
}

fn validate_instrument(
    i: &Instrument,
    samples: &BTreeMap<Id, Sample>,
    path: fmt::Arguments<'_>,
) -> Result<(), Error> {
    let (fm, macros, vol_max, noise_max) = match i {
        Instrument::Ym2413(opll) => {
            return require(
                opll.volume <= 15
                    && (opll.preset == 0 && opll.custom.is_some()
                        || (1..=15).contains(&opll.preset) && opll.custom.is_none()),
                path,
                "YM2413 expects preset 1–15 or preset 0 with eight custom bytes, and volume 0–15",
            );
        }
        Instrument::Rhythm(drum) => {
            return require(drum.volume <= 15, path, "rhythm volume exceeds 15");
        }
        Instrument::Dac(dac)
        | Instrument::Pcm(dac)
        | Instrument::Pwm(dac)
        | Instrument::AdpcmA(dac)
        | Instrument::AdpcmB(dac) => {
            return require(
                dac.root_note <= 119 && samples.contains_key(&dac.sample),
                path,
                "invalid root note or missing sample",
            );
        }
        Instrument::Psg(psg) => {
            require(psg.volume <= 15, path, "PSG volume exceeds 15")?;
            (false, &psg.macros, 15, 7)
        }
        Instrument::Tia(tia) | Instrument::Pokey(tia) => {
            require(
                tia.waveform <= 15 && tia.volume <= 15,
                path,
                "Atari waveform and volume must be 0–15",
            )?;
            (false, &tia.macros, 15, 15)
        }
        Instrument::Lynx(lynx) => {
            require(
                lynx.feedback <= 0x1ff && lynx.shift_init <= 0xfff && lynx.volume <= 127,
                path,
                "Lynx feedback must be 0–511, shift_init 0–4095 and volume 0–127",
            )?;
            (false, &lynx.macros, 127, 511)
        }
        Instrument::Gb(gb) => {
            require(
                gb.duty <= 3 && gb.volume <= 15 && gb.env_pace <= 7 && gb.sweep <= 0x7F,
                path,
                "Game Boy duty (0–3), volume (0–15), env_pace (0–7) or sweep (0–127) out of range",
            )?;
            (false, &gb.macros, 15, 15)
        }
        Instrument::Fm(fm) => {
            validate_fm_instrument(fm, path)?;
            (true, &fm.macros, 0, 7)
        }
    };
    for (&target, lane) in macros {
        let range = match target {
            MacroTarget::Arp => -119..=119,
            MacroTarget::Pitch => -3072..=3072,
            MacroTarget::Volume if !fm => 0..=vol_max,
            MacroTarget::Noise if !fm => 0..=noise_max,
            t if fm && MacroTarget::TL.contains(&t) => 0..=127,
            _ => return Err(error(format_args!("{path}: unsupported macro {target:?}"))),
        };
        require(
            (1..=256).contains(&lane.values.len())
                && lane.values.iter().all(|value| range.contains(value))
                && lane
                    .loop_start
                    .is_none_or(|start| usize::from(start) < lane.values.len()),
            path,
            "macro values or loop out of range",
        )?;
    }
    Ok(())
}

fn validate_fm_instrument(fm: &crate::FmInstrument, path: fmt::Arguments<'_>) -> Result<(), Error> {
    require(
        fm.algorithm <= 7 && fm.feedback <= 7 && fm.ams <= 3 && fm.fms <= 7,
        path,
        "FM channel field out of range",
    )?;
    for op in fm.operators {
        require(
            op.detune <= 7
                && op.multiplier <= 15
                && op.tl <= 127
                && op.rate_scale <= 3
                && op.attack <= 31
                && op.decay <= 31
                && op.sustain_rate <= 31
                && op.sustain_level <= 15
                && op.release <= 15
                && op.ssg_eg <= 15,
            path,
            "FM operator field out of range",
        )?;
    }
    Ok(())
}

fn validate_instrument_file(file: &InstrumentFile) -> Result<(), Error> {
    header(file.version, file.engine, &file.ext)?;
    validate_target(file.target, file.render_profile)?;
    require(
        (file.target == System::Md
            && matches!(file.instrument, Instrument::Pcm(_) | Instrument::Pwm(_)))
            || (0..file.target.channel_names().len())
                .any(|ch| file.target.compatible(&file.instrument, ch)),
        "instrument",
        "incompatible with target",
    )?;
    validate_samples(&file.samples)?;
    validate_instrument(&file.instrument, &file.samples, format_args!("instrument"))
}

/// Validate an editable project before saving or compiling it.
///
/// # Errors
/// Returns the first invalid field or unresolved reference.
pub fn validate_song(song: &Song) -> Result<(), Error> {
    header(song.version, song.engine, &song.ext)?;
    validate_target(song.target, song.render_profile)?;
    validate_samples(&song.samples)?;
    require(
        song.expansion.is_none() || song.target == System::Md,
        "expansion",
        "expansions require a Mega Drive project",
    )?;
    require(
        song.pwm_rate.is_none_or(|rate| {
            song.expansion == Expansion::X32 && (8_000..=48_000).contains(&rate)
        }),
        "pwm_rate",
        "32X output rate must be 8000–48000 Hz",
    )?;
    let channels = song.channel_names().len();
    for (Id(id), instrument) in &song.instruments {
        require(
            (0..channels).any(|ch| song.compatible(instrument, ch)),
            format_args!("instruments.{id:02X}"),
            "incompatible with target",
        )?;
        validate_instrument(
            instrument,
            &song.samples,
            format_args!("instruments.{id:02X}"),
        )?;
    }
    require(
        (1..=32).contains(&song.subsongs.len()),
        "subsongs",
        "expected 1..=32 subsongs",
    )?;
    for (index, sub) in song.subsongs.iter().enumerate() {
        let path = format_args!("subsongs[{index}]");
        require(
            (1..=256).contains(&sub.orders.len()) && sub.speed > 0,
            path,
            "expected 1..=256 orders and nonzero speed",
        )?;
        require(
            sub.patterns.len() == channels
                && sub.orders.iter().all(|order| order.len() == channels),
            path,
            "channel count does not match target",
        )?;
        for speeds in sub.grooves.values() {
            require(
                (1..=16).contains(&speeds.len()) && !speeds.contains(&0),
                path,
                "expected 1..=16 nonzero groove speeds",
            )?;
        }
        for (channel, patterns) in sub.patterns.iter().enumerate() {
            for (Id(id), rows) in patterns {
                require(
                    (1..=256).contains(&rows.len()),
                    format_args!("{path}.patterns[{channel}].{id:02X}"),
                    "expected 1..=256 rows",
                )?;
                for (row, fields) in rows.iter().enumerate() {
                    let pos = format_args!("{path}.patterns[{channel}].{id:02X}[{row}]");
                    validate_row(song, sub, channel, fields, pos).map_err(|mut error| {
                        error.1 = Some(RowLocation {
                            subsong: index,
                            channel,
                            pattern: Id(*id),
                            row,
                        });
                        error
                    })?;
                }
            }
        }
        for (order, ids) in sub.orders.iter().enumerate() {
            for (channel, id) in ids.iter().enumerate() {
                require(
                    sub.patterns[channel].contains_key(id),
                    format_args!("{path}.orders[{order}][{channel}]"),
                    "missing pattern ID",
                )?;
            }
        }
    }
    Ok(())
}

/// Check a candidate tracker row against the project's instruments and arrangement.
/// # Errors
/// Returns an error for an invalid position or row field.
pub fn validate_tracker_row(
    song: &Song,
    subsong: usize,
    channel: usize,
    row: &Row,
) -> Result<(), Error> {
    let sub = song
        .subsongs
        .get(subsong)
        .ok_or_else(|| error("subsong out of range"))?;
    require(
        channel < song.channel_names().len(),
        "tracker row",
        "channel out of range",
    )?;
    validate_row(song, sub, channel, row, format_args!("tracker row"))
}

fn validate_row(
    song: &Song,
    sub: &Subsong,
    channel: usize,
    row: &Row,
    path: fmt::Arguments<'_>,
) -> Result<(), Error> {
    require(
        !matches!(row.note, Note::Pitch(120..=255)),
        path,
        "note out of range",
    )?;
    require(
        row.instrument.is_none_or(|id| {
            song.instruments
                .get(&id)
                .is_some_and(|i| song.compatible(i, channel))
        }),
        path,
        "missing or incompatible instrument",
    )?;
    require(
        row.volume
            .is_none_or(|volume| volume <= song.volume_max(channel)),
        path,
        "volume out of range",
    )?;
    require(
        (1..=4).contains(&row.effects.len()),
        path,
        "expected 1..=4 effect columns",
    )?;
    for (column, field) in row.effects.iter().enumerate() {
        if let Some(effect) = field {
            require(
                valid_effect(*effect, sub, song.target, channel),
                format_args!("{path} effect[{column}]"),
                "unknown effect or out-of-range argument/channel",
            )?;
        }
    }
    Ok(())
}

fn valid_effect(effect: Effect, sub: &Subsong, target: System, channel: usize) -> bool {
    let Effect { command, value } = effect;
    if matches!(target, System::Ngcd | System::NeoGeo) {
        return match command {
            9 => sub.grooves.contains_key(&Id(value)),
            0xB => usize::from(value) < sub.orders.len(),
            0xA | 0xD | 0xEC | 0xED => true,
            0xF => value != 0,
            0..=4 => channel < 7 || (target == System::NeoGeo && channel == 13),
            0x10 => channel < 4 && value >> 4 <= 1 && value & 15 <= 7,
            0x11 | 0x61 => channel < 4 && value <= 7,
            0x12..=0x15 => channel < 4 && value <= 127,
            0x21 => !(4..7).contains(&channel) && value <= 3,
            0x20 => (4..7).contains(&channel) && value <= 3,
            0x22 => (4..7).contains(&channel) && value <= 31,
            _ => false,
        };
    }
    if matches!(target, System::A2600 | System::A7800) {
        if command == 0x20 {
            return target == System::A7800 && channel == 2;
        }
        return match command {
            9 => sub.grooves.contains_key(&Id(value)),
            0xB => usize::from(value) < sub.orders.len(),
            0xA | 0xD | 0xEC | 0xED | 0..=4 => true,
            0xF => value != 0,
            _ => false,
        };
    }
    if target == System::Lynx {
        return match command {
            9 => sub.grooves.contains_key(&Id(value)),
            0xB => usize::from(value) < sub.orders.len(),
            0xA | 0xD | 0xEC | 0xED | 0..=4 | 8 => true,
            0xF => value != 0,
            0x21 => value <= 3,
            _ => false,
        };
    }
    if target == System::Ngp {
        return match command {
            9 => sub.grooves.contains_key(&Id(value)),
            0xB => usize::from(value) < sub.orders.len(),
            0xA | 0xD | 0xEC | 0xED => true,
            0..=4 => channel < 4,
            0xF => value != 0,
            0x20 => channel == 3 && value >> 4 <= 3 && value & 15 <= 1,
            0x21 => channel < 4 && value <= 3,
            _ => false,
        };
    }
    if target == System::Gb {
        return match command {
            9 => sub.grooves.contains_key(&Id(value)),
            0xB => usize::from(value) < sub.orders.len(),
            0..=4 | 0xA | 0xD | 0xEC | 0xED => true,
            0xF => value != 0,
            0x20 => {
                if channel < 2 {
                    value <= 3
                } else {
                    // CH4: high nibble 0..=7 sets optional divisor override (0 = auto);
                    // low nibble is strictly 0 (15-bit) or 1 (7-bit) so undocumented
                    // bits 1..=3 are rejected even though the compiler reads bit 0.
                    channel == 3 && value >> 4 <= 7 && value & 15 <= 1
                }
            }
            0x21 => channel < 4 && value <= 3,
            0x22 => value >> 4 <= 7 && value & 15 <= 7,
            _ => false,
        };
    }
    let md = target == System::Md;
    if md && channel >= crate::CHANNELS && !matches!(command, 9 | 0xB | 0xD | 0xF | 0xEC | 0xED) {
        return false;
    }
    match command {
        0..=4 => target != System::SmsFmRhythm || channel < 10,
        0xA | 0xD | 0xEC | 0xED => true,
        9 => sub.grooves.contains_key(&Id(value)),
        0xB => usize::from(value) < sub.orders.len(),
        0xF => value != 0,
        0x10 => md && channel < 6 && value >> 4 <= 1 && value & 15 <= 7,
        0x11 | 0x61 => md && channel < 6 && value <= 7,
        0x12..=0x15 => md && channel < 6 && value <= 127,
        0x17 => md && channel == 5 && value <= 1,
        0x18 => md && channel == 2 && value <= 1,
        0x20 => channel == if md { 9 } else { 3 } && value >> 4 <= 3 && value & 15 <= 1,
        0x21 => target == System::Gg && channel < 4 && value <= 3,
        _ => false,
    }
}

fn validate_target(target: System, profile: crate::RenderProfile) -> Result<(), Error> {
    require(
        profile.matches_target(target),
        "render_profile",
        "incompatible with target",
    )
}
