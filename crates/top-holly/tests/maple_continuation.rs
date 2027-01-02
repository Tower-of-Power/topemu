// SPDX-License-Identifier: MPL-2.0
//! Synthetic tests for Holly Maple raw vendor command table walks,
//! multi-buffer continuations across staging boundaries, delayed/pending
//! replies, silence/timeouts and `SB_MDAPRO` reply bounds (NAOMI MIE /
//! Atomiswave M0).

use std::collections::{BTreeMap, VecDeque};

use top_holly::maple::{
    ContinuationPhase, DELAY_UNIT_NS, MapleClock, MapleContinuation, MapleEndpoint, MapleHost,
    MapleMemory, MapleReplyPoll, MapleStepOutcome, NO_RESPONSE, PARITY_ERROR, Pattern, RawHeader,
    SB_MDAPRO, SB_MDEN, SB_MDST, SB_MDSTAR, SB_MDTSEL, SB_MSYS, TIMEOUT_UNIT_NS, xor_checksum,
};
use top_holly::sb::{Interrupts, SB_ISTERR, SB_ISTNRM, normal};

const TABLE: u32 = 0x0C40_0000;
const REPLY_A: u32 = 0x0C80_0000;
const REPLY_B: u32 = 0x0C80_0400;
const LAST: u32 = 1 << 31;
const DONE_BIT: u32 = 1 << normal::MAPLE_DMA_DONE;
const SENTINEL: u32 = 0xDEAD_BEEF;

/// NAOMI MIE vendor Maple command code (`0x86`, single-source).
const MIE_VENDOR_CMD: u8 = 0x86;

struct Ram {
    words: BTreeMap<u32, u32>,
}

impl Ram {
    fn new() -> Self {
        Self {
            words: BTreeMap::new(),
        }
    }

    fn load_words(&mut self, base: u32, words: &[u32]) {
        for (index, &word) in words.iter().enumerate() {
            let offset = u32::try_from(index).expect("index fits in u32") * 4;
            self.words.insert(base.wrapping_add(offset), word);
        }
    }

    fn fill_words(&mut self, base: u32, count: u32, value: u32) {
        for index in 0..count {
            self.words.insert(base.wrapping_add(index * 4), value);
        }
    }

    fn read_slice(&self, base: u32, count: u32) -> Vec<u32> {
        (0..count)
            .map(|index| {
                self.words
                    .get(&base.wrapping_add(index * 4))
                    .copied()
                    .unwrap_or(SENTINEL)
            })
            .collect()
    }
}

impl MapleMemory for Ram {
    fn read_word(&mut self, address: u32) -> u32 {
        self.words.get(&address).copied().unwrap_or(0)
    }

    fn write_word(&mut self, address: u32, value: u32) {
        self.words.insert(address, value);
    }
}

enum ScriptStep {
    PendingUntil(u64),
    Chunk { words: Vec<u32>, is_final: bool },
    Silent,
    ParityError,
}

struct ScriptedEndpoint {
    submitted: Vec<(u8, Vec<u32>)>,
    patterns: Vec<(u8, Pattern)>,
    timeouts: Vec<(u8, u64)>,
    poll_count: u32,
    responses: VecDeque<VecDeque<ScriptStep>>,
    active: VecDeque<ScriptStep>,
}

impl ScriptedEndpoint {
    fn new(responses: Vec<Vec<ScriptStep>>) -> Self {
        Self {
            submitted: Vec::new(),
            patterns: Vec::new(),
            timeouts: Vec::new(),
            poll_count: 0,
            responses: responses.into_iter().map(VecDeque::from).collect(),
            active: VecDeque::new(),
        }
    }
}

impl MapleEndpoint for ScriptedEndpoint {
    fn submit_frame(&mut self, port: u8, words: &[u32], _now: u64) {
        self.submitted.push((port, words.to_vec()));
        self.active = self.responses.pop_front().unwrap_or_default();
    }

    fn poll_reply(&mut self, _port: u8, now: u64, out: &mut [u32]) -> MapleReplyPoll {
        self.poll_count += 1;
        loop {
            match self.active.front() {
                None => return MapleReplyPoll::Silent,
                Some(&ScriptStep::PendingUntil(ready_at)) => {
                    if now < ready_at {
                        return MapleReplyPoll::Pending {
                            retry_at: Some(ready_at),
                        };
                    }
                    self.active.pop_front();
                }
                Some(ScriptStep::Silent) => {
                    self.active.pop_front();
                    return MapleReplyPoll::Silent;
                }
                Some(ScriptStep::ParityError) => {
                    self.active.pop_front();
                    return MapleReplyPoll::ParityError;
                }
                Some(ScriptStep::Chunk { .. }) => {
                    let Some(ScriptStep::Chunk { words, is_final }) = self.active.pop_front()
                    else {
                        unreachable!();
                    };
                    let count = words.len().min(out.len());
                    out[..count].copy_from_slice(&words[..count]);
                    return MapleReplyPoll::Chunk {
                        words: count,
                        is_final,
                    };
                }
            }
        }
    }

    fn line_pattern(&mut self, port: u8, pattern: Pattern, _now: u64) {
        self.patterns.push((port, pattern));
    }

    fn on_timeout(&mut self, port: u8, now: u64) {
        self.timeouts.push((port, now));
    }
}

fn started_host(table: u32, mdapro: u32) -> (MapleHost, Interrupts) {
    let mut host = MapleHost::default();
    let mut irq = Interrupts::default();
    host.write(SB_MDAPRO, mdapro, &mut irq);
    host.write(SB_MDSTAR, table, &mut irq);
    host.write(SB_MDEN, 1, &mut irq);
    host.write(SB_MDST, 1, &mut irq);
    (host, irq)
}

const fn clk(now: u64, timeout_ticks: u64) -> MapleClock {
    MapleClock { now, timeout_ticks }
}

#[test]
fn raw_header_roundtrip_and_xor_checksum() {
    let req_hdr = RawHeader {
        command: MIE_VENDOR_CMD,
        recipient: 0x20,
        sender: 0x00,
        payload_words: 1,
    };
    assert_eq!(RawHeader::from_word(req_hdr.to_word()), req_hdr);
    assert_eq!(req_hdr.port(), 0);
    assert_eq!(
        req_hdr.reply(0x08, 2),
        RawHeader {
            command: 0x08,
            recipient: 0x00,
            sender: 0x20,
            payload_words: 2,
        }
    );
    let frame = [req_hdr.to_word(), 0x0000_0015, 0xCAFE_BABE];
    let expected = [0x86u8, 0x20, 0x00, 0x01, 0x15, 0xBE, 0xBA, 0xFE, 0xCA]
        .into_iter()
        .fold(0u8, |acc, byte| acc ^ byte);
    assert_eq!(xor_checksum(&frame), expected);
}

#[test]
fn raw_vendor_command_table_walk_preserves_descriptor_length() {
    let req1 = RawHeader {
        command: MIE_VENDOR_CMD,
        recipient: 0x20,
        sender: 0x00,
        payload_words: 1,
    };
    let req2 = RawHeader {
        command: MIE_VENDOR_CMD,
        recipient: 0x60,
        sender: 0x40,
        payload_words: 1,
    };
    // Descriptor sends 3 words on entry 1 even though header payload_words == 1.
    let frame1 = [req1.to_word(), 0x0000_0015, 0xCAFE_BABE];
    let frame2 = [req2.to_word(), 0x0000_0031];

    let mut ram = Ram::new();
    ram.load_words(
        TABLE,
        &[
            0x0000_0002,
            REPLY_A,
            frame1[0],
            frame1[1],
            frame1[2],
            0x0000_0300,
            LAST | 0x0001_0001,
            REPLY_B,
            frame2[0],
            frame2[1],
        ],
    );

    let reply1 = vec![req1.reply(0x08, 2).to_word(), 0x1122_3344, 0x5566_7788];
    let reply2 = vec![req2.reply(0x08, 1).to_word(), 0x0000_000F];
    let mut endpoint = ScriptedEndpoint::new(vec![
        vec![ScriptStep::Chunk {
            words: reply1.clone(),
            is_final: true,
        }],
        vec![ScriptStep::Chunk {
            words: reply2.clone(),
            is_final: true,
        }],
    ]);

    let (mut host, mut irq) = started_host(TABLE, 0x6155_407F);
    let mut cont = MapleContinuation::default();
    let clock = clk(1_000, 500);

    assert_eq!(
        cont.step(&mut host, &mut endpoint, &mut ram, &mut irq, clock),
        MapleStepOutcome::Completed {
            port: 0,
            total_words: 3,
        }
    );
    assert_eq!(irq.read(SB_ISTNRM), Some(0));
    assert_eq!(
        cont.step(&mut host, &mut endpoint, &mut ram, &mut irq, clock),
        MapleStepOutcome::LinePattern {
            port: 0,
            pattern: Pattern::Reset,
        }
    );
    assert_eq!(
        cont.step(&mut host, &mut endpoint, &mut ram, &mut irq, clock),
        MapleStepOutcome::Completed {
            port: 1,
            total_words: 2,
        }
    );
    assert_eq!(irq.read(SB_ISTNRM), Some(DONE_BIT));
    assert!(!host.busy());
    assert_eq!(
        cont.step(&mut host, &mut endpoint, &mut ram, &mut irq, clock),
        MapleStepOutcome::Idle
    );
    assert_eq!(
        endpoint.submitted,
        vec![(0, frame1.to_vec()), (1, frame2.to_vec())]
    );
    assert_eq!(endpoint.patterns, vec![(0, Pattern::Reset)]);
    assert_eq!(ram.read_slice(REPLY_A, 3), reply1);
    assert_eq!(ram.read_slice(REPLY_B, 2), reply2);
}

/// Each part comes within the timeout of `30` after the one before. The whole
/// reply takes longer.
#[test]
fn multi_buffer_continuation_across_32_byte_staging_boundaries() {
    let req_hdr = RawHeader {
        command: MIE_VENDOR_CMD,
        recipient: 0x20,
        sender: 0x00,
        payload_words: 1,
    };
    let mut ram = Ram::new();
    ram.load_words(
        TABLE,
        &[LAST | 0x0000_0001, REPLY_A, req_hdr.to_word(), 0x15],
    );
    ram.fill_words(REPLY_A, 24, SENTINEL);

    let full_reply: Vec<u32> = (0u32..20).map(|i| 0xA000_0000 | i).collect();
    let mut ep = ScriptedEndpoint::new(vec![vec![
        ScriptStep::PendingUntil(1_020),
        ScriptStep::Chunk {
            words: full_reply[0..8].to_vec(),
            is_final: false,
        },
        ScriptStep::PendingUntil(1_040),
        ScriptStep::Chunk {
            words: full_reply[8..16].to_vec(),
            is_final: false,
        },
        ScriptStep::PendingUntil(1_060),
        ScriptStep::Chunk {
            words: full_reply[16..20].to_vec(),
            is_final: true,
        },
    ]]);

    let (mut host, mut irq) = started_host(TABLE, 0x6155_407F);
    let mut cont = MapleContinuation::default();
    let pending = |retry, deadline| MapleStepOutcome::Pending {
        port: 0,
        retry_at: Some(retry),
        deadline,
    };
    let chunk = |chunk_words, total_words, deadline| MapleStepOutcome::ChunkReceived {
        port: 0,
        chunk_words,
        total_words,
        deadline,
    };

    // Pending before first 32-byte staging window: zero RAM writes.
    for tick in [1_000, 1_010] {
        assert_eq!(
            cont.step(&mut host, &mut ep, &mut ram, &mut irq, clk(tick, 30)),
            pending(1_020, 1_030)
        );
    }
    assert_eq!(cont.phase(), ContinuationPhase::AwaitingReply);
    assert_eq!(
        (cont.port(), cont.received_words(), cont.deadline()),
        (0, 0, 1_030)
    );
    assert_eq!(cont.next_poll_at(), Some(1_020));
    assert!(cont.is_valid() && host.busy() && host.active());
    assert_eq!(ram.read_slice(REPLY_A, 20), vec![SENTINEL; 20]);

    // Chunk 1 (8 words), pending gap, chunk 2 (8 words), final chunk 3 (4 words).
    assert_eq!(
        cont.step(&mut host, &mut ep, &mut ram, &mut irq, clk(1_020, 30)),
        chunk(8, 8, 1_050)
    );
    assert_eq!(ram.read_slice(REPLY_A, 8), full_reply[0..8]);
    assert_eq!(ram.read_slice(REPLY_A + 32, 12), vec![SENTINEL; 12]);
    assert_eq!(
        cont.step(&mut host, &mut ep, &mut ram, &mut irq, clk(1_025, 30)),
        pending(1_040, 1_050)
    );
    assert_eq!(
        cont.step(&mut host, &mut ep, &mut ram, &mut irq, clk(1_040, 30)),
        chunk(8, 16, 1_070)
    );
    assert!(host.busy() && irq.read(SB_ISTNRM) == Some(0));
    assert_eq!(
        cont.step(&mut host, &mut ep, &mut ram, &mut irq, clk(1_060, 30)),
        MapleStepOutcome::Completed {
            port: 0,
            total_words: 20,
        }
    );
    assert_eq!(
        (cont.phase(), cont.next_poll_at()),
        (ContinuationPhase::Idle, None)
    );
    assert!(cont.is_valid() && !host.busy());
    assert_eq!(irq.read(SB_ISTNRM), Some(DONE_BIT));
    assert_eq!(ram.read_slice(REPLY_A, 20), full_reply);
    assert_eq!(ram.read_slice(REPLY_A + 80, 4), vec![SENTINEL; 4]);
}

#[test]
fn delayed_reply_before_deadline_succeeds_and_past_deadline_times_out() {
    let mut ram = Ram::new();
    ram.load_words(TABLE, &[LAST, REPLY_A, 0x0000_2086]);

    // Succeeds 1 tick before deadline.
    ram.fill_words(REPLY_A, 4, SENTINEL);
    let mut fast = ScriptedEndpoint::new(vec![vec![
        ScriptStep::PendingUntil(1_099),
        ScriptStep::Chunk {
            words: vec![0x0020_0008, 0x1234_5678],
            is_final: true,
        },
    ]]);
    let (mut host, mut irq) = started_host(TABLE, 0x6155_407F);
    let mut cont = MapleContinuation::default();
    assert!(matches!(
        cont.step(&mut host, &mut fast, &mut ram, &mut irq, clk(1_000, 100)),
        MapleStepOutcome::Pending { .. }
    ));
    assert_eq!(
        cont.step(&mut host, &mut fast, &mut ram, &mut irq, clk(1_099, 100)),
        MapleStepOutcome::Completed {
            port: 0,
            total_words: 2,
        }
    );
    assert!(fast.timeouts.is_empty());
    assert_eq!(ram.read_slice(REPLY_A, 2), vec![0x0020_0008, 0x1234_5678]);

    // Stays pending past deadline -> NO_RESPONSE + on_timeout.
    ram.fill_words(REPLY_A, 4, SENTINEL);
    let mut slow = ScriptedEndpoint::new(vec![vec![ScriptStep::PendingUntil(2_000)]]);
    let (mut host, mut irq) = started_host(TABLE, 0x6155_407F);
    assert!(matches!(
        cont.step(&mut host, &mut slow, &mut ram, &mut irq, clk(1_000, 100)),
        MapleStepOutcome::Pending { .. }
    ));
    assert_eq!(cont.next_poll_at(), Some(1_100));
    assert_eq!(
        cont.step(&mut host, &mut slow, &mut ram, &mut irq, clk(1_100, 100)),
        MapleStepOutcome::TimedOut { port: 0 }
    );
    assert_eq!(slow.timeouts, vec![(0, 1_100)]);
    assert_eq!(ram.read_slice(REPLY_A, 1), vec![NO_RESPONSE]);
    assert_eq!(irq.read(SB_ISTNRM), Some(DONE_BIT));
    assert!(!host.busy());
}

#[test]
fn mid_continuation_stall_times_out_cleanly() {
    let mut ram = Ram::new();
    ram.load_words(TABLE, &[LAST, REPLY_A, 0x0000_2086]);
    ram.fill_words(REPLY_A, 4, SENTINEL);

    let mut half_stalled = ScriptedEndpoint::new(vec![vec![
        ScriptStep::Chunk {
            words: vec![0x0020_0008, 0xAAAA_BBBB],
            is_final: false,
        },
        ScriptStep::PendingUntil(5_000),
    ]]);
    let (mut host, mut irq) = started_host(TABLE, 0x6155_407F);
    let mut cont = MapleContinuation::default();
    assert_eq!(
        cont.step(
            &mut host,
            &mut half_stalled,
            &mut ram,
            &mut irq,
            clk(1_000, 100),
        ),
        MapleStepOutcome::ChunkReceived {
            port: 0,
            chunk_words: 2,
            total_words: 2,
            deadline: 1_100,
        }
    );
    assert_eq!(
        cont.step(
            &mut host,
            &mut half_stalled,
            &mut ram,
            &mut irq,
            clk(1_100, 100),
        ),
        MapleStepOutcome::TimedOut { port: 0 }
    );
    assert_eq!(half_stalled.timeouts, vec![(0, 1_100)]);
    assert_eq!(ram.read_slice(REPLY_A, 1), vec![NO_RESPONSE]);
    assert!(!host.busy());
}

#[test]
fn silent_endpoint_waits_for_timeout_without_repolling() {
    let mut ram = Ram::new();
    ram.load_words(TABLE, &[LAST, REPLY_A, 0x0000_2086]);
    ram.fill_words(REPLY_A, 2, SENTINEL);

    let mut endpoint = ScriptedEndpoint::new(vec![vec![ScriptStep::Silent]]);
    let (mut host, mut irq) = started_host(TABLE, 0x6155_407F);
    let mut cont = MapleContinuation::default();

    assert_eq!(
        cont.step(&mut host, &mut endpoint, &mut ram, &mut irq, clk(500, 200)),
        MapleStepOutcome::Pending {
            port: 0,
            retry_at: Some(700),
            deadline: 700,
        }
    );
    assert_eq!(cont.phase(), ContinuationPhase::WaitingSilence);
    assert_eq!((cont.next_poll_at(), endpoint.poll_count), (Some(700), 1));

    // Polling before deadline must not re-poll or write NO_RESPONSE early.
    for tick in [550, 699] {
        assert_eq!(
            cont.step(&mut host, &mut endpoint, &mut ram, &mut irq, clk(tick, 200)),
            MapleStepOutcome::Pending {
                port: 0,
                retry_at: Some(700),
                deadline: 700,
            }
        );
        assert_eq!(endpoint.poll_count, 1);
        assert_eq!(ram.read_slice(REPLY_A, 1), vec![SENTINEL]);
    }

    assert_eq!(
        cont.step(&mut host, &mut endpoint, &mut ram, &mut irq, clk(700, 200)),
        MapleStepOutcome::TimedOut { port: 0 }
    );
    assert_eq!(endpoint.poll_count, 1);
    assert_eq!(endpoint.timeouts, vec![(0, 700)]);
    assert_eq!(ram.read_slice(REPLY_A, 1), vec![NO_RESPONSE]);
    assert_eq!(irq.read(SB_ISTNRM), Some(DONE_BIT));
}

#[test]
fn parity_error_writes_parity_word_and_continues_table() {
    let mut ram = Ram::new();
    ram.load_words(
        TABLE,
        &[
            0x0000_0000,
            REPLY_A,
            0x0000_2086,
            LAST | 0x0001_0000,
            REPLY_B,
            0x0040_6086,
        ],
    );

    let mut endpoint = ScriptedEndpoint::new(vec![
        vec![ScriptStep::ParityError],
        vec![ScriptStep::Chunk {
            words: vec![0x0060_4007],
            is_final: true,
        }],
    ]);
    let (mut host, mut irq) = started_host(TABLE, 0x6155_407F);
    let mut cont = MapleContinuation::default();
    let clock = clk(100, 50);

    assert_eq!(
        cont.step(&mut host, &mut endpoint, &mut ram, &mut irq, clock),
        MapleStepOutcome::ParityError { port: 0 }
    );
    assert_eq!(ram.read_slice(REPLY_A, 1), vec![PARITY_ERROR]);
    assert_eq!(irq.read(SB_ISTNRM), Some(0));

    assert_eq!(
        cont.step(&mut host, &mut endpoint, &mut ram, &mut irq, clock),
        MapleStepOutcome::Completed {
            port: 1,
            total_words: 1,
        }
    );
    assert_eq!(ram.read_slice(REPLY_B, 1), vec![0x0060_4007]);
    assert_eq!(irq.read(SB_ISTNRM), Some(DONE_BIT));
}

#[test]
fn mdapro_bounds_clamp_reply_writes_across_mib_edge() {
    let table = 0x0C00_0000;
    let reply_edge = 0x0C0F_FFE0; // 8 words inside MiB 0x40, then 0x0C10_0000 outside.
    let mut ram = Ram::new();
    ram.load_words(table, &[LAST, reply_edge, 0x0000_2086]);
    ram.fill_words(reply_edge, 12, SENTINEL);

    let reply_words: Vec<u32> = (0u32..12).map(|i| 0x5500_0000 | i).collect();
    let mut endpoint = ScriptedEndpoint::new(vec![vec![
        ScriptStep::Chunk {
            words: reply_words[0..6].to_vec(),
            is_final: false,
        },
        ScriptStep::Chunk {
            words: reply_words[6..12].to_vec(),
            is_final: true,
        },
    ]]);

    let (mut host, mut irq) = started_host(table, 0x6155_4040);
    assert!(host.permits_address(0x0C0F_FFFC));
    assert!(!host.permits_address(0x0C10_0000));

    let mut cont = MapleContinuation::default();
    let clock = clk(10, 100);
    assert_eq!(
        cont.step(&mut host, &mut endpoint, &mut ram, &mut irq, clock),
        MapleStepOutcome::ChunkReceived {
            port: 0,
            chunk_words: 6,
            total_words: 6,
            deadline: 110,
        }
    );
    assert_eq!(
        cont.step(&mut host, &mut endpoint, &mut ram, &mut irq, clock),
        MapleStepOutcome::Completed {
            port: 0,
            total_words: 12,
        }
    );

    assert_eq!(ram.read_slice(reply_edge, 8), reply_words[0..8]);
    assert_eq!(ram.read_slice(0x0C10_0000, 4), vec![SENTINEL; 4]);
    assert_eq!(irq.read(SB_ISTERR), Some(0));
    assert_eq!(irq.read(SB_ISTNRM), Some(DONE_BIT));
}

#[test]
fn abort_mid_continuation_finishes_active_frame_without_done_irq() {
    let mut ram = Ram::new();
    ram.load_words(
        TABLE,
        &[
            0x0000_0000,
            REPLY_A,
            0x0000_2086,
            LAST,
            REPLY_B,
            0x0000_2086,
        ],
    );
    ram.fill_words(REPLY_B, 2, SENTINEL);

    let mut endpoint = ScriptedEndpoint::new(vec![
        vec![
            ScriptStep::PendingUntil(200),
            ScriptStep::Chunk {
                words: vec![0x0020_0007],
                is_final: true,
            },
        ],
        vec![ScriptStep::Chunk {
            words: vec![0x0020_0008],
            is_final: true,
        }],
    ]);

    let (mut host, mut irq) = started_host(TABLE, 0x6155_407F);
    let mut cont = MapleContinuation::default();
    assert!(matches!(
        cont.step(&mut host, &mut endpoint, &mut ram, &mut irq, clk(100, 300)),
        MapleStepOutcome::Pending { .. }
    ));

    host.write(SB_MDEN, 0, &mut irq);
    assert!(host.busy());
    assert_eq!(
        cont.step(&mut host, &mut endpoint, &mut ram, &mut irq, clk(200, 300)),
        MapleStepOutcome::Completed {
            port: 0,
            total_words: 1,
        }
    );
    assert!(!host.busy());
    assert_eq!(endpoint.submitted.len(), 1);
    assert_eq!(ram.read_slice(REPLY_A, 1), vec![0x0020_0007]);
    assert_eq!(ram.read_slice(REPLY_B, 1), vec![SENTINEL]);
    assert_eq!(
        (irq.read(SB_ISTNRM), irq.read(SB_ISTERR)),
        (Some(0), Some(0))
    );
}

#[test]
fn vblank_delay_reports_waiting_delay_until_delay_over() {
    let mut ram = Ram::new();
    ram.load_words(TABLE, &[LAST, REPLY_A, 0x0000_2086]);
    let mut endpoint = ScriptedEndpoint::new(vec![vec![ScriptStep::Chunk {
        words: vec![0x0020_0007],
        is_final: true,
    }]]);

    let mut host = MapleHost::default();
    let mut irq = Interrupts::default();
    host.write(SB_MDAPRO, 0x6155_407F, &mut irq);
    host.write(SB_MDSTAR, TABLE, &mut irq);
    host.write(SB_MSYS, 0x3A98_0002, &mut irq);
    host.write(SB_MDTSEL, 1, &mut irq);
    host.write(SB_MDEN, 1, &mut irq);

    assert_eq!(host.timeout_ns(), 0x3A98 * u64::from(TIMEOUT_UNIT_NS));
    assert_eq!(host.delay_ns(), 2 * u64::from(DELAY_UNIT_NS));
    assert!(host.vblank_out(&mut irq));

    let mut cont = MapleContinuation::default();
    let clock = clk(10, 100);
    assert_eq!(
        cont.step(&mut host, &mut endpoint, &mut ram, &mut irq, clock),
        MapleStepOutcome::WaitingDelay
    );
    assert!(endpoint.submitted.is_empty());

    host.delay_over(&mut irq);
    assert_eq!(
        cont.step(&mut host, &mut endpoint, &mut ram, &mut irq, clock),
        MapleStepOutcome::Completed {
            port: 0,
            total_words: 1,
        }
    );
    assert_eq!(irq.read(SB_ISTNRM), Some(DONE_BIT));
}

#[test]
fn scheduler_loop_drains_back_to_back_chunks_without_timeout() {
    let mut ram = Ram::new();
    ram.load_words(TABLE, &[LAST, REPLY_A, 0x0000_2086]);
    ram.fill_words(REPLY_A, 4, SENTINEL);

    let mut ep = ScriptedEndpoint::new(vec![vec![
        ScriptStep::Chunk {
            words: vec![0x1111_0001],
            is_final: false,
        },
        ScriptStep::Chunk {
            words: vec![0x2222_0002],
            is_final: false,
        },
        ScriptStep::Chunk {
            words: vec![0x3333_0003],
            is_final: true,
        },
    ]]);
    let (mut host, mut irq) = started_host(TABLE, 0x6155_407F);
    let mut cont = MapleContinuation::default();

    let mut now = 1_000;
    assert_eq!(
        cont.step(&mut host, &mut ep, &mut ram, &mut irq, clk(now, 300)),
        MapleStepOutcome::ChunkReceived {
            port: 0,
            chunk_words: 1,
            total_words: 1,
            deadline: 1_300,
        }
    );
    // next_poll_at stays at `now` for immediate drain, not `deadline`.
    now = cont.next_poll_at().expect("chunk 2 due immediately");
    assert_eq!(now, 1_000);
    assert_eq!(
        cont.step(&mut host, &mut ep, &mut ram, &mut irq, clk(now, 300)),
        MapleStepOutcome::ChunkReceived {
            port: 0,
            chunk_words: 1,
            total_words: 2,
            deadline: 1_300,
        }
    );
    now = cont.next_poll_at().expect("chunk 3 due immediately");
    assert_eq!(now, 1_000);
    assert_eq!(
        cont.step(&mut host, &mut ep, &mut ram, &mut irq, clk(now, 300)),
        MapleStepOutcome::Completed {
            port: 0,
            total_words: 3,
        }
    );
    assert_eq!(cont.next_poll_at(), None);
    assert!(ep.timeouts.is_empty());
    assert_eq!(
        ram.read_slice(REPLY_A, 3),
        vec![0x1111_0001, 0x2222_0002, 0x3333_0003]
    );
    assert_eq!(irq.read(SB_ISTNRM), Some(DONE_BIT));
}

#[test]
fn retry_at_skips_early_repoll_and_enforces_deadline() {
    let mut ram = Ram::new();
    ram.load_words(TABLE, &[LAST, REPLY_A, 0x0000_2086]);
    ram.fill_words(REPLY_A, 2, SENTINEL);

    let mut ep = ScriptedEndpoint::new(vec![vec![
        ScriptStep::PendingUntil(1_020),
        ScriptStep::Chunk {
            words: vec![0x0020_0007],
            is_final: true,
        },
    ]]);
    let (mut host, mut irq) = started_host(TABLE, 0x6155_407F);
    let mut cont = MapleContinuation::default();

    assert_eq!(
        cont.step(&mut host, &mut ep, &mut ram, &mut irq, clk(1_000, 15)),
        MapleStepOutcome::Pending {
            port: 0,
            retry_at: Some(1_020),
            deadline: 1_015,
        }
    );
    assert_eq!(ep.poll_count, 1);

    // Stepping before retry_at must not re-poll the endpoint.
    assert_eq!(
        cont.step(&mut host, &mut ep, &mut ram, &mut irq, clk(1_010, 15)),
        MapleStepOutcome::Pending {
            port: 0,
            retry_at: Some(1_020),
            deadline: 1_015,
        }
    );
    assert_eq!(ep.poll_count, 1);

    // Deadline at 1_015 still fires even though retry_at is 1_020.
    assert_eq!(cont.next_poll_at(), Some(1_015));
    assert_eq!(
        cont.step(&mut host, &mut ep, &mut ram, &mut irq, clk(1_015, 15)),
        MapleStepOutcome::TimedOut { port: 0 }
    );
    assert_eq!(ep.poll_count, 1);
    assert_eq!(ep.timeouts, vec![(0, 1_015)]);
    assert_eq!(ram.read_slice(REPLY_A, 1), vec![NO_RESPONSE]);
}

#[test]
fn late_final_chunk_at_or_after_deadline_is_rejected_without_payload_write() {
    let mut ram = Ram::new();
    ram.load_words(TABLE, &[LAST, REPLY_A, 0x0000_2086]);
    ram.fill_words(REPLY_A, 4, SENTINEL);

    // Reply becomes ready exactly at the deadline (1_100) and must be rejected.
    let mut late = ScriptedEndpoint::new(vec![vec![
        ScriptStep::PendingUntil(1_100),
        ScriptStep::Chunk {
            words: vec![0x0020_0008, 0x9999_8888],
            is_final: true,
        },
    ]]);
    let (mut host, mut irq) = started_host(TABLE, 0x6155_407F);
    let mut cont = MapleContinuation::default();

    assert!(matches!(
        cont.step(&mut host, &mut late, &mut ram, &mut irq, clk(1_000, 100)),
        MapleStepOutcome::Pending { .. }
    ));
    assert_eq!(
        cont.step(&mut host, &mut late, &mut ram, &mut irq, clk(1_100, 100)),
        MapleStepOutcome::TimedOut { port: 0 }
    );
    assert_eq!(late.poll_count, 1);
    assert_eq!(late.timeouts, vec![(0, 1_100)]);
    assert_eq!(ram.read_slice(REPLY_A, 2), vec![NO_RESPONSE, SENTINEL]);
    assert_eq!(irq.read(SB_ISTNRM), Some(DONE_BIT));
}
