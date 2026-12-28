// SPDX-License-Identifier: MPL-2.0
//! JSON-RPC 2.0, one message per line.

use std::io::{self, BufRead, Write};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Map, Value, json};

use crate::{Result, Server, args, server::Output, tools};

const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Use libretro.cores to discover local libraries and session.open with \
system libretro, core and rom to run a trusted core in process. \
Open a non-canonical MAME reference with session.open, system mame, trusted executable path, \
rompath, driver, speakers and optional bindings. Read mapped RAM with mem.read or one integer \
with cpu.registers. Open a trusted local TPB1 executable with session.open and system native, \
inspect declared features with session.info, native.inspect and mem.spaces, and close it with \
session.close. Open a game with session.load_rom (pass `name` to hold multiple \
sessions open side by side for port comparisons), advance it with run.step_frames / run.step_until \
/ run.step / compare.step, align scrolling scenes with compare.find_frame, and read video, audio \
and memory state between runs. Time moves only inside run, input.tap, input.console, and \
compare.step/filmstrip/find_frame calls. A breakpoint that fires is reported in the result as \
breakpoint_hit.";

/// Answer requests until the input ends.
///
/// # Errors
/// Reading or writing the transport failed.
pub fn serve(server: &mut Server, input: impl BufRead, mut output: impl Write) -> io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = server.message(&line) {
            serde_json::to_writer(&mut output, &reply)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
    Ok(())
}

fn failure(id: &Value, code: i32, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message.into()},
    })
}

impl Server {
    /// Answer one line. A notification has no answer.
    pub(crate) fn message(&mut self, line: &str) -> Option<Value> {
        match serde_json::from_str::<Value>(line) {
            Ok(Value::Array(batch)) if !batch.is_empty() => {
                let replies: Vec<Value> = batch
                    .iter()
                    .filter_map(|request| self.request(request))
                    .collect();
                (!replies.is_empty()).then_some(Value::Array(replies))
            }
            Ok(request) => self.request(&request),
            Err(error) => Some(failure(
                &Value::Null,
                -32700,
                format!("The line is not JSON: {error}"),
            )),
        }
    }

    fn request(&mut self, request: &Value) -> Option<Value> {
        let id = request.get("id");
        let Some(method) = request.get("method").and_then(Value::as_str) else {
            // A client's answer to something this server never asks.
            if request.get("result").is_some() || request.get("error").is_some() {
                return None;
            }
            return Some(failure(
                id.unwrap_or(&Value::Null),
                -32600,
                "The request has no method.",
            ));
        };
        let id = id?;
        let empty = Map::new();
        let params = request
            .get("params")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let result = match method {
            "initialize" => {
                let asked = params.get("protocolVersion").and_then(Value::as_str);
                json!({
                    "protocolVersion": asked
                        .filter(|version| VERSIONS.contains(version))
                        .unwrap_or(VERSIONS[0]),
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "topemu", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": INSTRUCTIONS,
                })
            }
            "ping" => json!({}),
            "tools/list" => json!({
                "tools": tools::TOOLS
                    .iter()
                    .map(|tool| json!({
                        "name": tool.name,
                        "description": tool.help,
                        "inputSchema": args::schema(tool.params),
                    }))
                    .collect::<Vec<_>>(),
            }),
            "tools/call" => {
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return Some(failure(id, -32602, "tools/call needs a tool name."));
                };
                let tool = match Self::find(name) {
                    Ok(tool) => tool,
                    Err(error) => return Some(failure(id, -32602, error.0)),
                };
                let arguments = match params.get("arguments") {
                    None | Some(Value::Null) => &empty,
                    Some(Value::Object(arguments)) => arguments,
                    Some(_) => {
                        return Some(failure(id, -32602, "Tool arguments must be an object."));
                    }
                };
                content(self.call(tool, arguments))
            }
            _ => {
                return Some(failure(
                    id,
                    -32601,
                    format!("The method `{method}` is not supported."),
                ));
            }
        };
        Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
    }
}

fn content(result: Result<Output>) -> Value {
    match result {
        Ok(output) => {
            let mut content = vec![json!({"type": "text", "text": output.value.to_string()})];
            if let Some(png) = output.image {
                content.push(json!({
                    "type": "image",
                    "data": STANDARD.encode(png),
                    "mimeType": "image/png",
                }));
            }
            let mut result = json!({"content": content, "isError": false});
            if let Some(meta) = output.meta {
                result["_meta"] = meta;
            }
            result
        }
        Err(error) => json!({
            "content": [{"type": "text", "text": json!({"error": error.0}).to_string()}],
            "isError": true,
        }),
    }
}
