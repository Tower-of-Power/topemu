// SPDX-License-Identifier: MPL-2.0
//! ADR-0085 contract fixtures. No live session or family adapter is involved.

use std::collections::BTreeMap;

use serde_json::{Value, json};

const CDL: &str = include_str!("../../../../docs/tools/cdl-v2.schema.json");
const GRAPH: &str = include_str!("../../../../docs/tools/disassembly-v2.schema.json");

type Check = Result<(), &'static str>;

fn snapshot() -> Value {
    json!({
        "system": "test", "id": "run-1", "cut": {"domain": 0, "edge": "18446744073709551615"},
        "mapping_revision": "4", "symbol_revision": "12",
        "producers": [
            {"id": 7, "name": "left", "kind": "cpu", "isa": "test16", "space": 0, "bytes_per_unit": 2},
            {"id": 9, "name": "right", "kind": "cpu", "isa": "test16", "space": 1, "bytes_per_unit": 2}
        ],
        "stores": [{"id": 2, "name": "shared", "byte_len": "9007199254740996"}],
        "planes": [{"producer": 7, "store": 2}, {"producer": 9, "store": 2}],
        "selected": [{"store": 2, "generation": "8"}, {"store": 2, "generation": "9"}],
        "complete": true, "losses": []
    })
}

fn location(producer: u16) -> Value {
    json!({
        "producer": producer, "store": 2, "generation": "8",
        "start": "9007199254740993", "end": "9007199254740995",
        "logical": {"index": "3", "lane": 1, "mapping_revision": "3"}
    })
}

fn cdl() -> Value {
    json!({
        "schema": "topemu.cdl/2", "snapshot": snapshot(), "filter": {},
        "page": {"offset": "0", "total": "2"}, "losses": [],
        "ranges": [
            {"location": location(7), "kind": "opcode", "evidence": "observed", "hits": "9007199254740993"},
            {"location": location(9), "kind": "read", "evidence": "observed"}
        ]
    })
}

fn graph() -> Value {
    json!({
        "schema": "topemu.disassembly/2", "snapshot": snapshot(), "analysis_revision": "0",
        "filter": {},
        "page": {"offset": "0", "total": "3"}, "losses": [],
        "regions": [
            {"id": "0", "location": location(7), "kind": "code", "evidence": "observed", "label": "entry"},
            {"id": "1", "location": location(9), "kind": "data", "evidence": "observed"}
        ],
        "xrefs": [{
            "from": {"region": "0", "generation": "8"},
            "to": {"region": "1", "generation": "8"},
            "kind": "read", "evidence": "static_reachable"
        }]
    })
}

// Check field shapes against local definitions, including the stricter u64
// bound. dictionaries and check_filter handle the cross-field constraints.
pub(super) fn shape(root: &Value, cdl_schema: &Value, rule: &Value, value: &Value) -> Check {
    if let Some(reference) = rule["$ref"].as_str() {
        let (file, pointer) = reference.split_once('#').unwrap();
        let resource = match file {
            "" => root,
            "cdl-v2.schema.json" => cdl_schema,
            _ => panic!("unexpected schema {file}"),
        };
        return shape(
            resource,
            cdl_schema,
            resource.pointer(pointer).unwrap(),
            value,
        );
    }
    let valid = match rule["type"].as_str() {
        Some("object") => {
            let fields = value.as_object().ok_or("object")?;
            if let Some(required) = rule["required"].as_array() {
                for key in required {
                    if !fields.contains_key(key.as_str().unwrap()) {
                        return Err("missing property");
                    }
                }
            }
            assert_eq!(rule["additionalProperties"], false);
            for (key, field) in fields {
                let child = rule["properties"].get(key).ok_or("unknown property")?;
                shape(root, cdl_schema, child, field)?;
            }
            true
        }
        Some("array") => {
            let values = value.as_array().ok_or("array")?;
            for item in values {
                shape(root, cdl_schema, &rule["items"], item)?;
            }
            values.len() as u64 >= rule["minItems"].as_u64().unwrap_or(0)
                && values.len() as u64 <= rule["maxItems"].as_u64().unwrap_or(u64::MAX)
        }
        Some("integer") => {
            let number = value.as_u64().ok_or("integer")?;
            number >= number_of(&rule["minimum"]) && number <= number_of(&rule["maximum"])
        }
        Some("boolean") => value.is_boolean(),
        Some("string") => {
            let text = value.as_str().ok_or("string")?;
            // ADR-0084 additionally limits names by UTF-8 byte length.
            let bounded = text.len() as u64 >= rule["minLength"].as_u64().unwrap_or(0)
                && text.len() as u64 <= rule["maxLength"].as_u64().unwrap_or(u64::MAX);
            let matched = match rule["pattern"].as_str() {
                Some("^(0|[1-9][0-9]{0,19})$") => {
                    text.parse::<u64>().is_ok_and(|n| n.to_string() == text)
                }
                Some("^[1-9][0-9]{0,19}$") => text
                    .parse::<u64>()
                    .is_ok_and(|n| n > 0 && n.to_string() == text),
                Some("^[0-9a-f]{64}$") => {
                    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                }
                Some(r"^([A-Za-z_$@]|\.[A-Za-z0-9_.$@])[A-Za-z0-9_.$@]*$") => {
                    let word =
                        |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'$' | b'@');
                    text != "."
                        && text.bytes().all(word)
                        && text.starts_with(|c: char| !c.is_ascii_digit())
                }
                Some(r"^[^\u0000-\u001f\u007f-\u009f]+$") => {
                    !text.is_empty() && !text.chars().any(char::is_control)
                }
                None => true,
                Some(other) => panic!("unexpected pattern {other}"),
            };
            bounded && matched
        }
        None if rule.get("const").is_some() => rule["const"] == *value,
        None if rule["enum"].is_array() => rows(&rule["enum"]).contains(value),
        _ => panic!("unexpected schema rule {rule}"),
    };
    if valid { Ok(()) } else { Err("schema") }
}

// The shape pass establishes the types before checking relational constraints.
fn number_of(value: &Value) -> u64 {
    value.as_u64().unwrap()
}

fn decimal(value: &Value) -> u64 {
    value.as_str().unwrap().parse().unwrap()
}

fn rows(value: &Value) -> &[Value] {
    value.as_array().unwrap()
}

fn plane(row: &Value) -> (u64, u64) {
    (number_of(&row["producer"]), number_of(&row["store"]))
}

fn image(row: &Value) -> (u64, u64) {
    (number_of(&row["store"]), decimal(&row["generation"]))
}

fn descriptor<'a>(list: &'a Value, id: &Value) -> Option<&'a Value> {
    rows(list).iter().find(|row| row["id"] == *id)
}

fn dictionaries(header: &Value) -> Check {
    for list in [&header["producers"], &header["stores"]] {
        if !rows(list).is_sorted_by(|a, b| number_of(&a["id"]) < number_of(&b["id"])) {
            return Err("dictionary order");
        }
    }
    for producer in rows(&header["producers"]) {
        if (producer["kind"] == "cpu") != producer.get("isa").is_some() {
            return Err("ISA");
        }
    }
    if !rows(&header["planes"]).is_sorted_by(|a, b| plane(a) < plane(b))
        || !rows(&header["selected"]).is_sorted_by(|a, b| image(a) < image(b))
    {
        return Err("plane or image order");
    }
    for pair in rows(&header["planes"]) {
        descriptor(&header["producers"], &pair["producer"]).ok_or("unknown producer")?;
        descriptor(&header["stores"], &pair["store"]).ok_or("unknown store")?;
    }
    for selected in rows(&header["selected"]) {
        descriptor(&header["stores"], &selected["store"]).ok_or("unknown store")?;
    }
    if header["complete"] != rows(&header["losses"]).is_empty() {
        return Err("completeness");
    }
    Ok(())
}

fn interval(store: &Value, span: &Value) -> Check {
    let start = decimal(&span["start"]);
    let end = decimal(&span["end"]);
    if start >= end || end > decimal(&store["byte_len"]) {
        return Err("interval");
    }
    Ok(())
}

fn check_location(header: &Value, span: &Value) -> Check {
    let producer = descriptor(&header["producers"], &span["producer"]).ok_or("unknown producer")?;
    let store = descriptor(&header["stores"], &span["store"]).ok_or("unknown store")?;
    if !rows(&header["planes"])
        .iter()
        .any(|row| plane(row) == plane(span))
    {
        return Err("unsupported plane");
    }
    if !rows(&header["selected"])
        .iter()
        .any(|row| image(row) == image(span))
    {
        return Err("unselected generation");
    }
    if let Some(alias) = span.get("logical")
        && number_of(&alias["lane"]) >= number_of(&producer["bytes_per_unit"])
    {
        return Err("lane");
    }
    interval(store, span)
}

fn check_filter(header: &Value, filter: &Value) -> Check {
    if let Some(id) = filter.get("producer") {
        descriptor(&header["producers"], id).ok_or("unknown producer")?;
    }
    if filter.get("start").is_some() != filter.get("end").is_some() {
        return Err("partial interval");
    }
    let Some(id) = filter.get("store") else {
        if filter.get("generation").is_some() || filter.get("start").is_some() {
            return Err("missing filter store");
        }
        return Ok(());
    };
    let store = descriptor(&header["stores"], id).ok_or("unknown store")?;
    if filter.get("producer").is_some()
        && !rows(&header["planes"])
            .iter()
            .any(|row| plane(row) == plane(filter))
    {
        return Err("unsupported plane");
    }
    if filter.get("generation").is_some()
        && !rows(&header["selected"])
            .iter()
            .any(|row| image(row) == image(filter))
    {
        return Err("unselected generation");
    }
    if filter.get("start").is_some() {
        interval(store, filter)?;
    }
    Ok(())
}

fn loss_key(loss: &Value) -> (&str, &str) {
    (
        loss["reason"].as_str().unwrap(),
        loss["unit"].as_str().unwrap(),
    )
}

fn row_key(row: &Value) -> impl Ord + '_ {
    let span = &row["location"];
    let alias = span.get("logical").map(|logical| {
        (
            decimal(&logical["mapping_revision"]),
            decimal(&logical["index"]),
            number_of(&logical["lane"]),
        )
    });
    (
        plane(span),
        decimal(&span["generation"]),
        decimal(&span["start"]),
        decimal(&span["end"]),
        alias,
        row["kind"].as_str().unwrap(),
        row["evidence"].as_str().unwrap(),
        row["label"].as_str(),
        row["text"].as_str(),
    )
}

fn xref_key(row: &Value) -> impl Ord + '_ {
    (
        decimal(&row["from"]["region"]),
        decimal(&row["to"]["region"]),
        row["kind"].as_str().unwrap(),
        row["evidence"].as_str().unwrap(),
    )
}

fn check_row(header: &Value, filter: &Value, row: &Value) -> Check {
    if filter
        .get("evidence")
        .is_some_and(|e| *e != row["evidence"])
    {
        return Err("evidence filter");
    }
    if row.get("hits").is_some() && row["evidence"] != "observed" {
        return Err("hits");
    }
    if let Some(span) = row.get("location") {
        check_location(header, span)?;
        for key in ["producer", "store", "generation"] {
            if filter.get(key).is_some_and(|id| *id != span[key]) {
                return Err("location filter");
            }
        }
        if filter.get("start").is_some()
            && (decimal(&span["end"]) <= decimal(&filter["start"])
                || decimal(&span["start"]) >= decimal(&filter["end"]))
        {
            return Err("window filter");
        }
    }
    Ok(())
}

pub(super) fn validate(pages: &[Value]) -> Check {
    let first = pages.first().ok_or("missing page")?;
    let cdl_schema: Value = serde_json::from_str(CDL).unwrap();
    let graph_schema: Value = serde_json::from_str(GRAPH).unwrap();
    let (schema, section) = match first["schema"].as_str() {
        Some("topemu.cdl/2") => (&cdl_schema, "ranges"),
        Some("topemu.disassembly/2") => (&graph_schema, "regions"),
        _ => return Err("version"),
    };
    let header = &first["snapshot"];
    let filter = &first["filter"];
    let mut regions = BTreeMap::new();
    let mut offset = 0;
    let mut previous_row = None;
    let mut previous_xref = None;
    for (index, doc) in pages.iter().enumerate() {
        shape(schema, &cdl_schema, schema, doc)?;
        let page = &doc["page"];
        if index == 0 {
            dictionaries(header)?;
            check_filter(header, filter)?;
            for list in [&header["losses"], &first["losses"]] {
                if !rows(list).is_sorted_by(|a, b| loss_key(a) < loss_key(b)) {
                    return Err("loss report");
                }
            }
        } else if doc["snapshot"] != *header
            || doc["analysis_revision"] != first["analysis_revision"]
            || doc["filter"] != *filter
            || doc["losses"] != first["losses"]
            || page["total"] != first["page"]["total"]
        {
            return Err("changed selection");
        }
        if decimal(&page["offset"]) != offset {
            return Err("page offset");
        }
        for row in rows(&doc[section]) {
            if previous_xref.is_some() {
                return Err("region after xref");
            }
            check_row(header, filter, row)?;
            if previous_row.is_some_and(|last| row_key(last) >= row_key(row)) {
                return Err("row order");
            }
            previous_row = Some(row);
            if let Some(id) = row.get("id") {
                let id = decimal(id);
                if filter.as_object().unwrap().is_empty() && id != regions.len() as u64 {
                    return Err("region sequence");
                }
                if regions
                    .last_key_value()
                    .is_some_and(|(&last, _)| id <= last)
                {
                    return Err("region order");
                }
                regions.insert(id, decimal(&row["location"]["generation"]));
            }
            offset += 1;
        }
        for edge in doc["xrefs"].as_array().into_iter().flatten() {
            if previous_xref.is_some_and(|last| xref_key(last) >= xref_key(edge)) {
                return Err("xref order");
            }
            previous_xref = Some(edge);
            check_row(header, filter, edge)?;
            for end in [&edge["from"], &edge["to"]] {
                let generation = regions.get(&decimal(&end["region"])).ok_or("orphan xref")?;
                if *generation != decimal(&end["generation"]) {
                    return Err("xref generation");
                }
            }
            offset += 1;
        }
        let total = decimal(&page["total"]);
        if index + 1 == pages.len() {
            if offset != total || page.get("next").is_some() {
                return Err("incomplete result");
            }
        } else if page.get("next").map(decimal) != Some(offset)
            || offset <= decimal(&page["offset"])
            || offset >= total
        {
            return Err("invalid continuation");
        }
    }
    Ok(())
}

#[test]
fn two_cpus_share_storage_without_losing_identity_or_precision() {
    validate(&[cdl()]).unwrap();
    validate(&[graph()]).unwrap();
    let mut doc = graph();
    doc["regions"][1]["location"]["generation"] = json!("9");
    doc["xrefs"][0]["to"]["generation"] = json!("9");
    validate(&[doc]).unwrap();
}

#[test]
fn xrefs_require_both_endpoints_in_their_own_generation() {
    for end in ["from", "to"] {
        let mut doc = graph();
        doc["xrefs"][0][end]["region"] = json!("2");
        assert_eq!(validate(&[doc]), Err("orphan xref"));
        let mut doc = graph();
        doc["xrefs"][0][end]["generation"] = json!("9");
        assert_eq!(validate(&[doc]), Err("xref generation"));
    }
}

#[test]
fn physical_intervals_require_a_declared_plane_and_image() {
    for (mut doc, section) in [(cdl(), "ranges"), (graph(), "regions")] {
        for end in ["9007199254740992", "9007199254740993", "9007199254740997"] {
            doc[section][0]["location"]["end"] = json!(end);
            assert_eq!(validate(std::slice::from_ref(&doc)), Err("interval"));
        }
        doc[section][0]["location"] = location(11);
        assert_eq!(
            validate(std::slice::from_ref(&doc)),
            Err("unknown producer")
        );
        doc[section][0]["location"] = location(7);
        doc[section][0]["location"]["generation"] = json!("10");
        assert_eq!(
            validate(std::slice::from_ref(&doc)),
            Err("unselected generation")
        );
        doc[section][0]["location"] = location(7);
        doc["snapshot"]["planes"].as_array_mut().unwrap().remove(0);
        assert_eq!(validate(&[doc]), Err("unsupported plane"));
    }
}

#[test]
fn decimal_fields_and_evidence_are_strict() {
    for bad in [
        json!(1),
        json!("01"),
        json!("+1"),
        json!("1.0"),
        json!("1e2"),
        json!(" 1"),
        json!("-1"),
        json!("18446744073709551616"),
    ] {
        let mut doc = cdl();
        doc["snapshot"]["cut"]["edge"] = bad;
        assert!(validate(&[doc]).is_err());
    }
    let mut doc = cdl();
    doc["ranges"][0]["evidence"] = json!("user");
    assert_eq!(validate(&[doc]), Err("schema"));
    let mut doc = graph();
    doc["xrefs"][0]["hits"] = json!("3");
    assert_eq!(validate(&[doc]), Err("hits"));
}

#[test]
fn pages_join_only_within_the_same_frozen_selection() {
    let mut first = graph();
    let mut last = first.clone();
    first["xrefs"] = json!([]);
    first["page"]["next"] = json!("2");
    last["regions"] = json!([]);
    last["page"]["offset"] = json!("2");
    assert_eq!(
        validate(std::slice::from_ref(&first)),
        Err("incomplete result")
    );
    validate(&[first.clone(), last.clone()]).unwrap();
    let mut revised = last.clone();
    revised["analysis_revision"] = json!("1");
    assert_eq!(
        validate(&[first.clone(), revised]),
        Err("changed selection")
    );
    last["snapshot"]["symbol_revision"] = json!("13");
    assert_eq!(validate(&[first, last]), Err("changed selection"));
}

#[test]
fn filtering_is_distinct_from_capture_loss() {
    let mut doc = cdl();
    doc["filter"] = json!({"producer": 7});
    assert_eq!(validate(std::slice::from_ref(&doc)), Err("location filter"));
    doc["ranges"].as_array_mut().unwrap().truncate(1);
    doc["page"]["total"] = json!("1");
    validate(std::slice::from_ref(&doc)).unwrap();
    doc["snapshot"]["losses"] = json!([{"reason": "overflow", "unit": "fragment", "count": "1"}]);
    assert_eq!(validate(std::slice::from_ref(&doc)), Err("completeness"));
    doc["snapshot"]["complete"] = json!(false);
    validate(&[doc]).unwrap();
}

#[test]
fn ordering_is_numeric_and_word_lanes_are_bounded() {
    let mut doc = cdl();
    doc["ranges"][0]["location"] = location(9);
    doc["ranges"][0]["location"]["start"] = json!("99");
    doc["ranges"][0]["location"]["end"] = json!("100");
    validate(std::slice::from_ref(&doc)).unwrap();
    doc["ranges"].as_array_mut().unwrap().reverse();
    assert_eq!(validate(std::slice::from_ref(&doc)), Err("row order"));
    doc["ranges"][0]["location"]["logical"]["lane"] = json!(2);
    assert_eq!(validate(&[doc]), Err("lane"));
}

#[test]
fn empty_planes_need_an_image_only_for_explicit_generations() {
    let mut doc = cdl();
    doc["snapshot"]["selected"] = json!([]);
    doc["ranges"] = json!([]);
    doc["page"]["total"] = json!("0");
    doc["filter"] = json!({"store": 2});
    validate(std::slice::from_ref(&doc)).unwrap();
    doc["filter"]["producer"] = json!(7);
    doc["snapshot"]["complete"] = json!(false);
    doc["snapshot"]["losses"] = json!([{"reason": "unavailable", "unit": "image"}]);
    validate(std::slice::from_ref(&doc)).unwrap();
    doc["filter"]["generation"] = json!("8");
    assert_eq!(
        validate(std::slice::from_ref(&doc)),
        Err("unselected generation")
    );
    doc["snapshot"]["planes"] = json!([]);
    assert_eq!(validate(&[doc]), Err("unsupported plane"));
}

#[test]
fn only_filtered_graphs_can_have_gaps_in_region_ids() {
    let mut doc = graph();
    doc["regions"].as_array_mut().unwrap().remove(0);
    doc["xrefs"] = json!([]);
    doc["page"]["total"] = json!("1");
    assert_eq!(validate(std::slice::from_ref(&doc)), Err("region sequence"));
    doc["filter"] = json!({"producer": 9});
    validate(&[doc]).unwrap();
}

#[test]
fn positive_quantities_and_filter_dependencies_are_required() {
    for path in ["/snapshot/stores/0/byte_len", "/ranges/0/hits"] {
        let mut doc = cdl();
        *doc.pointer_mut(path).unwrap() = json!("0");
        assert_eq!(validate(&[doc]), Err("schema"));
    }
    let mut doc = cdl();
    doc["losses"] = json!([{"reason": "budget", "unit": "range", "count": "0"}]);
    assert_eq!(validate(&[doc]), Err("schema"));
    for filter in [
        json!({"generation": "8"}),
        json!({"store": 2, "start": "1"}),
        json!({"start": "1", "end": "2"}),
        json!({"store": 2, "start": "1", "end": "2"}),
    ] {
        let mut doc = cdl();
        doc["filter"] = filter;
        assert!(validate(&[doc]).is_err());
    }
}
