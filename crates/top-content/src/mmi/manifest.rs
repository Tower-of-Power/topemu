// SPDX-License-Identifier: MPL-2.0
//! MediaInfo.json and the Mega LD profile in crates/top-content/src/mmi/mod.rs notes 1-4.

use std::collections::BTreeSet;
use std::fmt;

use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use super::{DiscFormat, ErrorKind, MmiError, VideoRegions};

pub(super) struct Manifest {
    pub system: super::LdSystem,
    pub name: String,
    pub catalog_id: Option<String>,
    pub region_code: Option<String>,
    pub sides: Vec<Medium>,
}

pub(super) struct Medium {
    pub name: String,
    pub sequence_no: u32,
    pub volume_no: u32,
    pub side_no: u32,
    pub format: DiscFormat,
    pub video: String,
    pub audio: String,
    pub cue: String,
    pub video_channels: Option<u32>,
    pub regions: VideoRegions,
}

pub(super) fn parse(bytes: &[u8]) -> Result<Manifest, MmiError> {
    let StrictJson(value) = serde_json::from_slice(bytes).map_err(manifest_error)?;
    let root = object(&value, "root")?;
    let system = match string(root, "system")? {
        "MegaLD" => super::LdSystem::MegaLd,
        "LDROM2" => super::LdSystem::LdRom2,
        "LD" => super::LdSystem::Generic,
        other => return Err(manifest_error(format!("unsupported LD system {other:?}"))),
    };
    let media = array(root, "media")?;
    if media.is_empty() {
        return Err(manifest_error("media must list at least one LD side"));
    }
    let mut sequences = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut sides = Vec::new();
    for (index, medium) in media.iter().enumerate() {
        let medium = object(medium, "media entry")
            .map_err(|error| error.context(format!("media[{index}]")))?;
        let name =
            string(medium, "name").map_err(|error| error.context(format!("media[{index}]")))?;
        let side =
            parse_side(name, medium).map_err(|error| error.context(format!("side {name:?}")))?;
        if !names.insert(name) || !sequences.insert(side.sequence_no) {
            return Err(manifest_error(format!(
                "ambiguous side {name:?} or sequenceNo {}",
                side.sequence_no
            )));
        }
        sides.push(side);
    }
    sides.sort_unstable_by_key(|side| side.sequence_no);
    Ok(Manifest {
        system,
        name: string(root, "name")?.to_owned(),
        catalog_id: optional_string(root, "catalogId")?,
        region_code: optional_string(root, "regionCode")?,
        sides,
    })
}

fn parse_side(name: &str, medium: &Map<String, Value>) -> Result<Medium, MmiError> {
    let kind = string(medium, "type")?;
    if kind != "LD" {
        return Err(manifest_error(format!(
            "expected medium type LD, got {kind:?}"
        )));
    }
    let declared_format = string(medium, "format")?.trim();
    let format = if declared_format.ends_with("CAV") {
        DiscFormat::Cav
    } else if declared_format.ends_with("CLV") {
        DiscFormat::Clv
    } else {
        return Err(manifest_error(format!(
            "format must end in CAV or CLV, got {declared_format:?}"
        )));
    };
    let sequence_no = int(medium, "sequenceNo", i32::MAX as u32)?;
    let volume_no = int(medium, "volumeNo", i32::MAX as u32)?;
    let side_no = int(medium, "sideNo", i32::MAX as u32)?;
    let mut video = None;
    let mut audio = None;
    let mut cue = None;
    let mut video_channels = None;
    let mut regions = VideoRegions::default();
    for stream in array(medium, "streams")? {
        let stream = object(stream, "stream entry")?;
        let kind = string(stream, "type")?;
        let (role, expected_format) = match kind {
            "RawVideo" => (&mut video, "QON"),
            "RawAudio" => (&mut audio, "PCM"),
            "Redbook" => (&mut cue, "CUE"),
            _ => return Err(stream_error(format!("unknown stream type {kind:?}"))),
        };
        if role.is_some() {
            return Err(stream_error(format!("multiple {kind} streams")));
        }
        if let Some(value) = stream.get("format")
            && value.as_str() != Some(expected_format)
        {
            return Err(stream_error(format!(
                "{kind} format: expected {expected_format}, got {value}"
            )));
        }
        if let Some(value) = stream.get("channels") {
            let channels = match (kind, value.as_u64()) {
                ("RawVideo", Some(3)) => 3,
                ("RawVideo", Some(4)) => 4,
                ("RawAudio" | "Redbook", Some(2)) => 2,
                _ => {
                    return Err(stream_error(format!(
                        "{kind} channels: expected {}, got {value}",
                        if kind == "RawVideo" { "3 or 4" } else { "2" }
                    )));
                }
            };
            if kind == "RawVideo" {
                video_channels = Some(channels);
            }
        }
        if kind == "RawVideo" {
            regions = VideoRegions {
                lead_in: int(stream, "framesInLeadInRegion", u32::MAX)?,
                active: int(stream, "framesInActiveRegion", u32::MAX)?,
                lead_out: int(stream, "framesInLeadOutRegion", u32::MAX)?,
            };
            if regions.active == 0 || regions.total().is_none() {
                return Err(manifest_error(format!(
                    "invalid RawVideo region counts {regions:?}: active count must be positive and sum must fit u32"
                )));
            }
        }
        if kind == "Redbook" && stream.get("name").and_then(Value::as_str) != Some("DigitalAudio") {
            return Err(stream_error("Redbook stream name must be DigitalAudio"));
        }
        *role = Some(
            string(stream, "file")
                .map_err(|error| error.context(kind))?
                .to_owned(),
        );
    }
    Ok(Medium {
        name: name.to_owned(),
        sequence_no,
        volume_no,
        side_no,
        format,
        video_channels,
        regions,
        video: video.ok_or_else(|| stream_error("missing RawVideo stream"))?,
        audio: audio.ok_or_else(|| stream_error("missing RawAudio stream"))?,
        cue: cue.ok_or_else(|| stream_error("missing Redbook stream"))?,
    })
}

fn object<'a>(value: &'a Value, context: &str) -> Result<&'a Map<String, Value>, MmiError> {
    value
        .as_object()
        .ok_or_else(|| manifest_error(format!("{context} must be an object")))
}

fn array<'a>(map: &'a Map<String, Value>, key: &str) -> Result<&'a [Value], MmiError> {
    map.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| manifest_error(format!("{key} must be an array")))
}

fn string<'a>(map: &'a Map<String, Value>, key: &str) -> Result<&'a str, MmiError> {
    map.get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .ok_or_else(|| manifest_error(format!("{key} must be a nonempty string")))
}

fn optional_string(map: &Map<String, Value>, key: &str) -> Result<Option<String>, MmiError> {
    map.get(key)
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| manifest_error(format!("{key} must be a string")))
        })
        .transpose()
}

fn int(map: &Map<String, Value>, key: &str, max: u32) -> Result<u32, MmiError> {
    map.get(key)
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value <= max)
        .ok_or_else(|| {
            manifest_error(format!(
                "{key}: expected unsigned integer token 0..={max}, got {}",
                map.get(key)
                    .map_or_else(|| "missing".into(), Value::to_string)
            ))
        })
}

fn manifest_error(error: impl fmt::Display) -> MmiError {
    MmiError::new(ErrorKind::ManifestSide, error.to_string())
}

fn stream_error(error: impl Into<String>) -> MmiError {
    MmiError::new(ErrorKind::UnsupportedStream, error)
}

// serde_json's Value visitor silently replaces an existing object key.
// This visitor retains its numeric token distinctions and rejects replacement
// throughout the JSON, including ignored descriptive fields.
struct StrictJson(Value);

impl<'de> Deserialize<'de> for StrictJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(StrictVisitor).map(Self)
    }
}

struct StrictVisitor;

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = Value;

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("a JSON value without duplicate object keys")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Value, A::Error> {
        let mut map = Map::new();
        while let Some((key, StrictJson(value))) = access.next_entry::<String, StrictJson>()? {
            if map.contains_key(&key) {
                return Err(de::Error::custom(format_args!("duplicate key {key:?}")));
            }
            map.insert(key, value);
        }
        Ok(Value::Object(map))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut access: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(StrictJson(value)) = access.next_element()? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Value, E> {
        Ok(value.into())
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<Value, E> {
        Ok(value.into())
    }
}
