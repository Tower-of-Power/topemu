// SPDX-License-Identifier: MPL-2.0
//! `MediaInfo.json` schema and serialization per `crates/top-content/src/mmi/mod.rs` notes 1-4.

use serde::Serialize;

/// Root `MediaInfo.json` document.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MediaInfoJson {
    /// Human-readable title of the disc set.
    pub name: String,
    /// Optional catalog identifier label.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub catalog_id: Option<String>,
    /// Target system selector (e.g. `"MegaLD"`).
    pub system: String,
    /// Region code hint (e.g. `"U"`, `"J"`).
    pub region_code: String,
    /// Ordered list of media entries (sides).
    pub media: Vec<MediumJson>,
}

/// One medium (disc side) inside `MediaInfo.json`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MediumJson {
    /// Selection key, unique per side.
    pub name: String,
    /// Medium type (`"LD"` for `LaserDisc`).
    #[serde(rename = "type")]
    pub medium_type: String,
    /// Disc format ending in `"CAV"` or `"CLV"` for LD (e.g. `"NTSC-CAV"`).
    pub format: String,
    /// Numeric ordering sequence number.
    pub sequence_no: u32,
    /// Numeric volume number.
    pub volume_no: u32,
    /// Numeric side number within the volume.
    pub side_no: u32,
    /// Descriptive physical disc type.
    pub physical_type: String,
    /// Descriptive master reference identifier.
    pub master_reference: String,
    /// Streams belonging to this side.
    pub streams: Vec<StreamJson>,
}

/// One stream entry inside a medium's `streams` array.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StreamJson {
    /// Stream name (`"DigitalAudio"` is required for `Redbook`).
    pub name: String,
    /// Stream type (`"RawVideo"`, `"RawAudio"`, `"Redbook"`).
    #[serde(rename = "type")]
    pub stream_type: String,
    /// Archive member path for this stream.
    pub file: String,
    /// Descriptive / container format label.
    pub format: String,
    /// Optional channel count (e.g. `2` for stereo audio streams).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channels: Option<u32>,
    /// Video lead-in picture count (`RawVideo` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frames_in_lead_in_region: Option<u32>,
    /// Video active picture count (`RawVideo` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frames_in_active_region: Option<u32>,
    /// Video lead-out picture count (`RawVideo` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frames_in_lead_out_region: Option<u32>,
}

impl MediaInfoJson {
    /// Serializes the manifest to pretty-printed UTF-8 JSON bytes.
    ///
    /// # Panics
    ///
    /// Panics only if `serde_json` fails on plain string/integer structs (unreachable).
    #[must_use]
    pub fn to_json_bytes(&self) -> Vec<u8> {
        let mut s = serde_json::to_string_pretty(self).expect("MediaInfoJson serialization");
        s.push('\n');
        s.into_bytes()
    }

    /// Serializes with an injected duplicate top-level `"system"` key for
    /// negative testing (`crates/top-content/src/mmi/mod.rs` notes 13-15).
    ///
    /// # Panics
    ///
    /// Panics only if `serde_json` fails on plain string/integer structs (unreachable).
    #[must_use]
    pub fn to_json_bytes_with_duplicate_key(&self) -> Vec<u8> {
        let pretty = serde_json::to_string_pretty(self).expect("MediaInfoJson serialization");
        // Insert a duplicate "system" field right after the opening brace.
        let dup = format!("{{\n  \"system\": {:?},", self.system);
        let replaced = pretty.replacen('{', &dup, 1);
        format!("{replaced}\n").into_bytes()
    }
}
