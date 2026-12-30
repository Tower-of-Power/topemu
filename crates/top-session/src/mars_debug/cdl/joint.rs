// SPDX-License-Identifier: MPL-2.0
//! The Exact tower has one journal. Keep the CD producers and stores stable,
//! adding only adapter planes and the two SH views of the optional program.

use super::{
    BASE, BOOT, Capture, History, JOINT, Log, MarsDebugger, NativeSession, PROGRAM, S32xCd, SDRAM,
    STORES, System, Time, VECTOR, cd, md_evidence as md, trace_mask,
};
use alloc::{sync::Arc, vec::Vec};
use core::cell::OnceCell;
use top_host_api::{
    CdlConfig, CdlFlags, DebugError, Probe,
    evidence::{EvidenceCut, EvidencePlane, EvidenceView, PhysicalEvidence, ProducerId, StoreId},
};

impl cd::CdBoard for System<S32xCd> {
    fn compare(&self, a: Time, b: Time) -> core::cmp::Ordering {
        self.debug_cmp(a, b)
    }

    fn rank(&self, master: u8) -> u8 {
        self.debug_md_rank(master)
    }

    fn bytes(&self, store: StoreId) -> Option<&[u8]> {
        self.debug_x32cd_store(store)
    }

    fn writable(&self, store: StoreId) -> bool {
        if store == PROGRAM {
            return self.debug_mars_mapper().is_some_and(md::writable_program);
        }
        store != md::BIOS
            && ![VECTOR, BOOT[0], BOOT[1]]
                .map(S32xCd::adapter_store)
                .contains(&store)
    }
}

impl Log {
    fn joint(system: &System<S32xCd>, config: CdlConfig, edges: bool) -> Result<Self, DebugError> {
        let stores = STORES
            .into_iter()
            .filter(|(id, _)| *id >= SDRAM)
            .map(|(id, name)| (S32xCd::adapter_store(id), name))
            .collect::<Vec<_>>();
        let planes = BASE
            .into_iter()
            .filter_map(|plane| {
                let producer = match plane.producer {
                    md::MAIN | md::SOUND if plane.store < SDRAM => return None,
                    ProducerId(3) => JOINT[5].id,
                    ProducerId(4) => JOINT[6].id,
                    other => other,
                };
                Some(EvidencePlane {
                    producer,
                    store: S32xCd::adapter_store(plane.store),
                })
            })
            .collect::<Vec<_>>();
        Ok(Self {
            config,
            edges,
            sparse: cd::dictionary(system, &JOINT, &stores, &planes)?,
            capture: Some(Capture::new(config, true, edges)),
            history: History::Joint {
                through: Some(system.cut()),
                pins: OnceCell::new(),
            },
        })
    }
}

impl<M: top_state::Stateful> MarsDebugger<M, true> {
    pub(crate) fn unobserved(&mut self, start: Time) {
        self.exec.obs.writers = None;
        if let Some(History::Joint { through, .. }) = self.cdl.as_mut().map(|log| &mut log.history)
        {
            through.get_or_insert(start);
        }
    }

    pub(crate) fn begin_joint_capture(&mut self, system: &System<S32xCd>, retained: bool) {
        let start = system.cut();
        if !retained {
            self.unobserved(start);
            return;
        }
        if self.cdl.as_ref().is_some_and(
            |log| matches!(log.history, History::Joint { through: Some(at), .. } if at != start),
        ) {
            self.reset_cdl();
        }
        self.exec
            .obs
            .writers
            .get_or_insert_with(|| crate::mdcd::WordWriters::new(start));
        self.begin_cdl();
        self.exec.obs.cdc = self.cdc.begin(start);
        self.begin_chains(start, || system.debug_x32cd_frame_queue());
    }

    pub(crate) fn commit_joint_capture(&mut self, system: &System<S32xCd>, retained: bool) {
        if !retained {
            return;
        }
        let disc = system.x32cd_media().1;
        self.cdc
            .retain(system.cut(), disc, self.exec.obs.cdc.take());
        self.commit_chains(system.cut(), system.next_md_tick(), disc);
        let Some(log) = &mut self.cdl else { return };
        let mut capture = self
            .exec
            .obs
            .capture
            .get_mut()
            .take()
            .expect("active capture");
        let History::Joint { through, pins } = &mut log.history else {
            unreachable!()
        };
        *through = Some(system.cut());
        pins.take();
        // Exact has no cooperative peer lead. Discovery and tie probes have
        // rewound, so only the exclusive prefix remains, in native domains.
        capture.run.retain(system, &mut log.sparse, |id| {
            matches!(id, md::CDC | md::STAMP)
                || JOINT[usize::from(id.0 - 1)]
                    .source
                    .is_some_and(|source| log.config.cpus.contains(trace_mask(source)))
        });
        log.capture = Some(capture);
    }

    pub(crate) fn clear_joint_cdl(&mut self) {
        self.reset_cdl();
    }
}

impl NativeSession<S32xCd> {
    pub(crate) fn joint_pins(&self) -> Result<&cd::Pins, DebugError> {
        let log = self.joint_log()?;
        let view = log.view()?;
        let capture = log.capture.as_ref().ok_or(DebugError::Unavailable)?;
        let History::Joint { through, pins } = &log.history else {
            unreachable!()
        };
        if through.is_some_and(|at| at != self.cut()) {
            return Err(DebugError::Unavailable);
        }
        let epoch = self
            .staging
            .debugger
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .cdl_epoch;
        let stores = [
            md::WORK,
            md::ZRAM,
            md::PRG,
            md::WORD,
            S32xCd::adapter_store(SDRAM),
            S32xCd::adapter_store(super::ARRAY[0]),
            S32xCd::adapter_store(super::ARRAY[1]),
        ];
        pins.get_or_init(|| {
            cd::Pins::cd(
                &self.system,
                &crate::debug::md_overlays::Journal {
                    view,
                    private: capture.run.journal.excluded_writes(),
                    write_gaps: capture.run.journal.write_gaps(),
                    sparse: &log.sparse,
                    cut: self.system.cut(),
                    epoch,
                    stores: &stores,
                },
                &capture.run,
                None,
            )
        })
        .as_ref()
        .map_err(|&error| error)
    }

    pub(crate) fn joint_edge_cut(&self) -> Result<top_host_api::MdEdgeCut<'_>, DebugError> {
        self.admit_x32cd_debugger()?;
        self.staging
            .debugger
            .as_ref()
            .ok_or(DebugError::Refused)?
            .edge_cut(self)
    }

    fn joint_log(&self) -> Result<&Log, DebugError> {
        self.admit_x32cd_debugger()?;
        self.staging
            .debugger
            .as_ref()
            .and_then(|debug| debug.cdl.as_ref())
            .ok_or(DebugError::Unavailable)
    }

    pub(crate) fn joint_config(&self) -> Option<CdlConfig> {
        Some(self.joint_log().ok()?.config)
    }

    pub(crate) fn configure_joint_cdl(
        &mut self,
        config: Option<CdlConfig>,
        edges: bool,
    ) -> Result<(), DebugError> {
        self.admit_x32cd_debugger()?;
        if config.is_some_and(|cfg| !cfg.cpus.is_valid_for(self.trace_cpus())) {
            return Err(DebugError::InvalidTarget);
        }
        if !edges && self.joint_config() == config && !self.joint_log().is_ok_and(|log| log.edges) {
            return Ok(());
        }
        let debug = self.staging.debugger.as_mut().unwrap();
        if let Some(config) = config {
            debug.cdl = Some(Log::joint(&self.system, config, edges)?);
            debug.renew_cdl();
        } else {
            // A stopped export retains its lease until a new history starts.
            debug.cdl = None;
        }
        Ok(())
    }

    pub(crate) fn joint_flags(
        &self,
        store: StoreId,
        producer: Option<ProducerId>,
        offset: u64,
        out: &mut [CdlFlags],
    ) -> Result<(), DebugError> {
        self.joint_log()?.sparse.read(store, producer, offset, out)
    }
}

impl PhysicalEvidence for NativeSession<S32xCd> {
    fn read(&self) -> Result<EvidenceView<'_>, DebugError> {
        self.joint_log()?.view()
    }

    fn freeze(&self) -> Result<EvidenceCut<'_>, DebugError> {
        let view = self.joint_log()?.view()?;
        let pins = self.joint_pins()?;
        let access = self
            .staging
            .debugger
            .as_ref()
            .and_then(|debug| debug.access.as_ref())
            .ok_or(DebugError::Unavailable)?;
        Ok(EvidenceCut {
            view,
            cut: self.system.cut(),
            mapping_revision: self.system.debug_epoch(),
            symbol_revision: 0,
            origins: &pins.origins,
            images: &pins.images,
            access: Arc::downgrade(access),
        })
    }
}
