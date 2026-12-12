// SPDX-License-Identifier: MPL-2.0
//! Writing settings into the config file as the player left it. Items whose
//! value did not change keep their text, comments and place; changed ones
//! are rewritten where they stand, and new ones go after their neighbours.
use std::collections::BTreeMap;

use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, Value};

/// `document` with the values of `fresh`, keeping the layout of every item
/// whose value is unchanged. The result always reads back as `fresh`: if
/// the merge ever disagrees, it is `fresh` as serialised.
pub(super) fn merge(document: &DocumentMut, fresh: &DocumentMut) -> DocumentMut {
    let mut merged = document.clone();
    merge_table(merged.as_table_mut(), fresh.as_table());
    match merged.to_string().parse::<DocumentMut>() {
        Ok(read) if plain_table(read.as_table()) == plain_table(fresh.as_table()) => read,
        _ => fresh.clone(),
    }
}

/// A value without its layout, to compare what two items mean.
#[derive(Debug, PartialEq)]
enum Plain {
    None,
    String(String),
    Integer(i64),
    Float(u64),
    Boolean(bool),
    Datetime(String),
    Array(Vec<Plain>),
    Table(BTreeMap<String, Plain>),
}

fn plain_item(item: &Item) -> Plain {
    match item {
        Item::None => Plain::None,
        Item::Value(value) => plain_value(value),
        Item::Table(table) => plain_table(table),
        Item::ArrayOfTables(tables) => Plain::Array(tables.iter().map(plain_table).collect()),
    }
}

fn plain_table(table: &Table) -> Plain {
    Plain::Table(
        table
            .iter()
            .map(|(key, item)| (key.to_owned(), plain_item(item)))
            .collect(),
    )
}

fn plain_value(value: &Value) -> Plain {
    match value {
        Value::String(text) => Plain::String(text.value().clone()),
        Value::Integer(number) => Plain::Integer(*number.value()),
        Value::Float(number) => Plain::Float(number.value().to_bits()),
        Value::Boolean(flag) => Plain::Boolean(*flag.value()),
        Value::Datetime(date) => Plain::Datetime(date.value().to_string()),
        Value::Array(values) => Plain::Array(values.iter().map(plain_value).collect()),
        Value::InlineTable(table) => Plain::Table(
            table
                .iter()
                .map(|(key, value)| (key.to_owned(), plain_value(value)))
                .collect(),
        ),
    }
}

fn merge_item(old: &mut Item, new: &Item) {
    if plain_item(old) == plain_item(new) {
        return;
    }
    // The file's form wins: a list the player wrote inline stays inline,
    // and a table written as a section stays a section.
    let new = new.clone();
    match old {
        Item::Table(table) => match new.into_table() {
            Ok(new) => merge_table(table, &new),
            Err(new) => *old = placed(new),
        },
        Item::ArrayOfTables(tables) => match new.into_array_of_tables() {
            Ok(new) => merge_tables(tables, &new),
            Err(new) => *old = placed(new),
        },
        Item::Value(value) => match new.into_value() {
            Ok(new) => merge_value(value, &new),
            Err(new) => *old = placed(new),
        },
        Item::None => *old = placed(new),
    }
}

fn merge_table(old: &mut Table, new: &Table) {
    old.retain(|key, _| new.contains_key(key));
    for (key, item) in new {
        match old.get_mut(key) {
            Some(existing) => merge_item(existing, item),
            None => {
                old.insert(key, placed(item.clone()));
            }
        }
    }
}

/// Rows of an array of tables: a row equal to one already in the file
/// keeps that row's text; another takes the place of the row at its index.
fn merge_tables(old: &mut ArrayOfTables, new: &ArrayOfTables) {
    let mut unused: Vec<Option<Table>> = old.iter().cloned().map(Some).collect();
    let mut rows = ArrayOfTables::new();
    for (index, row) in new.iter().enumerate() {
        let wanted = plain_table(row);
        let same = unused.iter().position(|kept| {
            kept.as_ref()
                .is_some_and(|kept| plain_table(kept) == wanted)
        });
        let table = match same.and_then(|at| unused[at].take()) {
            Some(kept) => kept,
            None => match unused.get_mut(index).and_then(Option::take) {
                Some(mut kept) => {
                    merge_table(&mut kept, row);
                    kept
                }
                None => unplaced(row.clone()),
            },
        };
        rows.push(table);
    }
    *old = rows;
}

fn merge_value(old: &mut Value, new: &Value) {
    if plain_value(old) == plain_value(new) {
        return;
    }
    match (old, new) {
        (Value::InlineTable(old), Value::InlineTable(new)) => {
            old.retain(|key, _| new.contains_key(key));
            for (key, value) in new {
                match old.get_mut(key) {
                    Some(existing) => merge_value(existing, value),
                    None => {
                        old.insert(key, value.clone());
                    }
                }
            }
        }
        (Value::Array(old), Value::Array(new)) if old.len() == new.len() => {
            for (existing, value) in old.iter_mut().zip(new) {
                merge_value(existing, value);
            }
        }
        // An element added or removed: each element equal to one in the
        // file keeps its text, in order, and a new one is laid out like
        // the element before it, so an edit of one library folder leaves
        // the others as written.
        (Value::Array(old), Value::Array(new)) => {
            let mut unused: Vec<Option<Value>> = old.iter().cloned().map(Some).collect();
            let mut merged = old.clone();
            merged.clear();
            for value in new {
                let wanted = plain_value(value);
                let same = unused.iter().position(|kept| {
                    kept.as_ref()
                        .is_some_and(|kept| plain_value(kept) == wanted)
                });
                let value = same.and_then(|at| unused[at].take()).unwrap_or_else(|| {
                    let mut value = value.clone();
                    let like = merged.iter().last().or_else(|| old.iter().next());
                    if let Some(like) = like {
                        *value.decor_mut() = like.decor().clone();
                    }
                    value
                });
                merged.push_formatted(value);
            }
            *old = merged;
        }
        (old, new) => {
            let decor = old.decor().clone();
            *old = new.clone();
            *old.decor_mut() = decor;
        }
    }
}

/// A new item, placed after the item before it instead of where it stood
/// in the document it came from.
fn placed(item: Item) -> Item {
    match item {
        Item::Table(table) => Item::Table(unplaced(table)),
        Item::ArrayOfTables(tables) => {
            Item::ArrayOfTables(tables.into_iter().map(unplaced).collect())
        }
        other => other,
    }
}

fn unplaced(mut table: Table) -> Table {
    table.set_position(None);
    for (_, item) in table.iter_mut() {
        let moved = std::mem::take(item);
        *item = placed(moved);
    }
    table
}
