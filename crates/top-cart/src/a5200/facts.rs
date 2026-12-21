// SPDX-License-Identifier: MPL-2.0
//! The versioned SHA-1 catalogue, read from `fact_table.tsv`.

use super::Scheme;

const TABLE: &str = include_str!("fact_table.tsv");

/// Schema of the embedded table, as named on its first line.
pub const CATALOGUE_SCHEMA: &str = "topemu-a5200-facts/v1";

/// One table row. `None` marks a fact the table records as unknown.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fact {
    pub sha1: &'static str,
    pub payload_bytes: usize,
    pub title: &'static str,
    pub identity_source: &'static str,
    /// `None` for a row whose wiring is unresolved: metadata only.
    pub scheme: Option<Scheme>,
    pub scheme_source: &'static str,
    pub controllers: Option<&'static str>,
    pub controller_source: Option<&'static str>,
    pub model_compatibility: Option<&'static str>,
    pub model_source: Option<&'static str>,
    pub keypad_labels: Option<&'static str>,
    pub label_source: Option<&'static str>,
}

fn lines() -> impl Iterator<Item = &'static str> {
    TABLE
        .lines()
        .filter(|line| !line.starts_with('#') && !line.starts_with("sha1\t"))
}

fn parse(line: &'static str) -> Fact {
    let mut columns = line.split('\t');
    let mut next = || columns.next().expect("complete Atari 5200 fact row");
    let known = |value: &'static str| (value != "NA").then_some(value);
    Fact {
        sha1: next(),
        payload_bytes: next().parse().expect("Atari 5200 payload length"),
        title: next(),
        identity_source: next(),
        scheme: next().parse().ok().and_then(Scheme::from_cart_type),
        scheme_source: next(),
        controllers: known(next()),
        controller_source: known(next()),
        model_compatibility: known(next()),
        model_source: known(next()),
        keypad_labels: known(next()),
        label_source: known(next()),
    }
}

/// Every row of the table.
///
/// # Panics
/// A malformed row in the embedded table is a repository error.
pub fn facts() -> impl Iterator<Item = Fact> {
    lines().map(parse)
}

/// Look up the digest of a complete payload, without its transport header.
#[must_use]
pub fn lookup_sha1(sha1: &str) -> Option<Fact> {
    if sha1.len() != 40 {
        return None;
    }
    lines()
        .find(|line| {
            line.get(..40)
                .is_some_and(|field| field.eq_ignore_ascii_case(sha1))
        })
        .map(parse)
}

#[cfg(test)]
mod tests {
    use super::{CATALOGUE_SCHEMA, TABLE, facts, lookup_sha1};

    #[test]
    fn every_row_parses_and_names_a_size_compatible_scheme() {
        assert_eq!(
            TABLE
                .lines()
                .next()
                .and_then(|line| line.strip_prefix("# schema: ")),
            Some(CATALOGUE_SCHEMA)
        );
        let mut rows = 0;
        for fact in facts() {
            rows += 1;
            match fact.scheme {
                Some(scheme) => assert_eq!(scheme.payload_len(), fact.payload_bytes),
                // Only the 16 KiB wiring is left open (`6|16`, U-1954).
                None => assert_eq!(fact.payload_bytes, 0x4000, "{}", fact.title),
            }
            assert_eq!(lookup_sha1(fact.sha1), Some(fact));
        }
        assert_eq!(rows, 184);
        assert_eq!(lookup_sha1("0000"), None);
    }
}
