// SPDX-License-Identifier: MPL-2.0
//! Scripted sessions: a list of tool calls with expected results.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::{Result, Server, ToolError, args::Args, inspect::write_file, server::Output};

const MAX_STEPS: usize = 10_000;

/// Run a script file and return its report. `ok` says whether every step
/// passed.
///
/// # Errors
/// The file cannot be read or is not a script.
pub fn run_file(server: &mut Server, path: &Path) -> Result<Value> {
    run(server, &read(path)?, true)
}

fn read(path: &Path) -> Result<Vec<Value>> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| ToolError(format!("Could not read {}: {error}", path.display())))?;
    let script: Value = serde_json::from_str(&text)
        .map_err(|error| ToolError(format!("{} is not JSON: {error}", path.display())))?;
    match script {
        Value::Array(steps) => Ok(steps),
        Value::Object(mut script) => match script.remove("steps") {
            Some(Value::Array(steps)) => Ok(steps),
            _ => Err(ToolError::new("The script has no `steps` array.")),
        },
        _ => Err(ToolError::new("A script is an object with `steps`.")),
    }
}

fn run(server: &mut Server, steps: &[Value], keep: bool) -> Result<Value> {
    if steps.len() > MAX_STEPS {
        return Err(ToolError(format!(
            "A script may have at most {MAX_STEPS} steps."
        )));
    }
    let mut results: Vec<Value> = Vec::new();
    let mut report = Vec::new();
    let mut ok = true;
    for (index, step) in steps.iter().enumerate() {
        let outcome = one(server, step, &results);
        let mut entry = json!({
            "step": index,
            "name": step.get("name"),
            "tool": step.get("tool"),
            "ok": outcome.is_ok(),
        });
        match outcome {
            Ok(result) => {
                if keep {
                    entry["result"] = result.clone();
                }
                report.push(entry);
                results.push(result);
            }
            Err((error, result)) => {
                entry["error"] = error.0.into();
                if let Some(result) = result {
                    entry["result"] = result;
                }
                report.push(entry);
                ok = false;
                break;
            }
        }
    }
    Ok(json!({
        "ok": ok,
        "steps": steps.len(),
        "completed": results.len(),
        "results": report,
    }))
}

type StepError = (ToolError, Option<Value>);

fn one(
    server: &mut Server,
    step: &Value,
    results: &[Value],
) -> std::result::Result<Value, StepError> {
    let fail = |message: String| (ToolError(message), None);
    let step = step
        .as_object()
        .ok_or_else(|| fail("The step is not an object.".into()))?;
    if let Some(key) = step.keys().find(|key| {
        !["tool", "arguments", "expect", "expect_error", "name"].contains(&key.as_str())
    }) {
        return Err(fail(format!(
            "Unknown key `{key}`. A step has tool, arguments, expect, expect_error and name."
        )));
    }
    let name = step
        .get("tool")
        .and_then(Value::as_str)
        .ok_or_else(|| fail("The step names no tool.".into()))?;
    let tool = Server::find(name).map_err(|error| (error, None))?;
    if tool.name.starts_with("script.") {
        return Err(fail("A script cannot call script tools.".into()));
    }
    let arguments = match step.get("arguments") {
        None => Map::new(),
        Some(Value::Object(arguments)) => arguments
            .iter()
            .map(|(name, value)| Ok((name.clone(), substitute(value, results)?)))
            .collect::<Result<_>>()
            .map_err(|error| (error, None))?,
        Some(_) => return Err(fail("`arguments` is not an object.".into())),
    };
    let result = server.call(tool, &arguments);
    if let Some(want) = step.get("expect_error") {
        let want = want.as_str().unwrap_or_default();
        return match result {
            Ok(output) => Err((
                ToolError::new("The call succeeded, but an error was expected."),
                Some(output.value),
            )),
            Err(error) if error.0.contains(want) => Ok(json!({"error": error.0})),
            Err(error) => Err(fail(format!(
                "Expected an error with `{want}`, got: {}",
                error.0
            ))),
        };
    }
    let value = result.map_err(|error| (error, None))?.value;
    if let Some(want) = step.get("expect") {
        let want = substitute(want, results).map_err(|error| (error, None))?;
        if let Err(difference) = matches(&want, &value, "result") {
            return Err((ToolError(difference), Some(value)));
        }
    }
    Ok(value)
}

/// Replace `${2.handle}` with that value of step 2's result.
fn substitute(value: &Value, results: &[Value]) -> Result<Value> {
    Ok(match value {
        Value::String(text) => {
            let Some(path) = text
                .strip_prefix("${")
                .and_then(|text| text.strip_suffix('}'))
            else {
                return Ok(value.clone());
            };
            let mut parts = path.split('.');
            let first = parts
                .next()
                .and_then(|index| index.parse::<usize>().ok())
                .and_then(|index| results.get(index));
            parts
                .try_fold(first, |at, part| {
                    Some(match at? {
                        Value::Array(items) => items.get(part.parse::<usize>().ok()?),
                        Value::Object(items) => items.get(part),
                        _ => None,
                    })
                })
                .flatten()
                .cloned()
                .ok_or_else(|| ToolError(format!("`{text}` names no earlier result.")))?
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| substitute(item, results))
                .collect::<Result<_>>()?,
        ),
        Value::Object(items) => Value::Object(
            items
                .iter()
                .map(|(name, item)| Ok((name.clone(), substitute(item, results)?)))
                .collect::<Result<_>>()?,
        ),
        _ => value.clone(),
    })
}

/// Every key of an expected object must match. Arrays match item by item, and
/// anything else must be equal.
fn matches(want: &Value, got: &Value, path: &str) -> std::result::Result<(), String> {
    match (want, got) {
        (Value::Object(want), Value::Object(got)) => {
            for (name, want) in want {
                let path = format!("{path}.{name}");
                let got = got.get(name).ok_or_else(|| format!("{path} is missing."))?;
                matches(want, got, &path)?;
            }
            Ok(())
        }
        (Value::Array(want), Value::Array(got)) if want.len() == got.len() => want
            .iter()
            .zip(got)
            .enumerate()
            .try_for_each(|(index, (want, got))| matches(want, got, &format!("{path}.{index}"))),
        _ if want == got => Ok(()),
        _ => Err(format!("{path} is {got}, but {want} was expected.")),
    }
}

pub(crate) fn run_tool(server: &mut Server, args: &Args) -> Result<Output> {
    let steps = match (args.any("steps"), args.text("path")) {
        (Some(Value::Array(steps)), None) => steps.clone(),
        (None, Some(path)) => read(Path::new(path))?,
        _ => {
            return Err(ToolError::new(
                "Give exactly one of `steps`, an array, and `path`.",
            ));
        }
    };
    Ok(run(server, &steps, args.flag("include_results", true))?.into())
}

#[allow(clippy::unnecessary_wraps)] // The registry holds one function type.
pub(crate) fn record_start(server: &mut Server, _: &Args) -> Result<Output> {
    server.recording = Some(Vec::new());
    Ok(json!({"recording": true}).into())
}

pub(crate) fn record_stop(server: &mut Server, args: &Args) -> Result<Output> {
    let steps = server
        .recording
        .take()
        .ok_or_else(|| ToolError::new("Nothing is being recorded."))?;
    let count = steps.len();
    let script = json!({"steps": steps});
    let mut value = json!({"recording": false, "steps": count});
    if let Some(path) = args.text("path") {
        let text =
            serde_json::to_string_pretty(&script).map_err(|error| ToolError(error.to_string()))?;
        if let Err(error) = write_file(path, text.as_bytes()) {
            // Keep the recording, so another path can be tried.
            server.recording = script["steps"].as_array().cloned();
            return Err(error);
        }
        value["path"] = path.into();
    } else {
        value["script"] = script;
    }
    Ok(value.into())
}
