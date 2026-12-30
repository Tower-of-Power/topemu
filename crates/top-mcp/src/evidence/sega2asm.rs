// SPDX-License-Identifier: MPL-2.0
//! Native MD supplement for the frozen v2 export. Only capture touches the probe.

use serde_json::{Value, json};
use top_host_api::{
    DebugError, MdDmaProvenance, Probe, Time,
    evidence::{ProducerId, StoreId},
};
use top_probe::sega2asm::Project;

use super::{Filter, Frozen, MAX_FILE, MAX_INLINE, Projection};
use crate::{Result, ToolError, server::Output};

// Native MD dictionary, crates/top-session/src/debug/md_evidence.rs:24-37.
// Only a successful md_edge_cut establishes this namespace.
const MAIN: ProducerId = ProducerId(1);
const PROGRAM: StoreId = StoreId(2);

#[derive(PartialEq)]
pub(super) struct Capture {
    dma: Option<MdDmaProvenance>,
}

pub(super) fn capture(probe: &dyn Probe, cut: Time) -> Result<Capture> {
    let md = probe.md_ext().ok_or(DebugError::Unsupported)?;
    let dma = match md.md_dma_provenance() {
        Ok(history) if history.cut == cut => Some(history),
        Ok(_) | Err(DebugError::Unsupported | DebugError::Unavailable) => None,
        Err(error) => return Err(error.into()),
    };
    Ok(Capture { dma })
}

pub(super) fn export(
    frozen: &Frozen,
    projection: &Projection,
    filter: &Filter,
    snapshot: &Value,
    file: bool,
) -> Result<(Output, Option<Vec<u8>>)> {
    let capture = frozen.data.md.as_ref().ok_or_else(|| {
        ToolError::new("sega2asm requires stand-alone Mega Drive capture with edges:true.")
    })?;
    if filter.producer.is_some_and(|p| p != MAIN)
        || filter.store.is_some_and(|s| s != PROGRAM)
        || filter.window.is_some()
        || filter.evidence.is_some()
    {
        return Err(ToolError::new(
            "sega2asm requires the full main 68000 cartridge image.",
        ));
    }
    let image = frozen
        .data
        .images
        .iter()
        .find(|image| {
            image.store == PROGRAM && filter.generation.is_none_or(|g| g == image.generation)
        })
        .ok_or_else(|| ToolError::new("No frozen Mega Drive cartridge image."))?;
    let claims = projection.claims.iter().filter_map(|&(at, flags, ..)| {
        (at.producer == MAIN && at.store == PROGRAM && at.generation == image.generation)
            .then_some((at.start, flags))
    });
    let analysis = frozen.analysis.as_ref();
    let project = Project {
        image,
        cpu: MAIN,
        analysis: analysis.map(|graph| &graph.result),
        dma: capture.dma.as_ref(),
    };
    let yaml = project.yaml(claims).map_err(ToolError::new)?;
    if yaml.len() > MAX_FILE {
        return Err(ToolError::new("sega2asm project exceeds the file budget."));
    }
    let mut report = json!({
        "schema":"topemu.sega2asm/1", "snapshot":snapshot,
        "analysis_revision":analysis.map_or(0, |graph| graph.revision).to_string(),
        "producer":MAIN.0, "store":image.store.0, "generation":image.generation.to_string(),
        "bytes":yaml.len().to_string(), "dma_available":capture.dma.is_some(),
    });
    let bytes = if file {
        Some(yaml.into_bytes())
    } else {
        if yaml.len() > MAX_INLINE {
            return Err(too_large());
        }
        report["yaml"] = yaml.into();
        None
    };
    if report.to_string().len() > MAX_INLINE {
        return Err(too_large());
    }
    Ok((report.into(), bytes))
}

fn too_large() -> ToolError {
    ToolError::new("sega2asm exceeds the inline budget. Supply path for the full YAML file.")
}
