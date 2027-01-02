# 32X CD C4.2 differential

## Which edges coincide

**`line` covers the line-end tie.** Main finishes the command write at MD
tick 48,837,600, exactly 4,760 lines of 10,260 ticks. The bus effect and
the line cut share that edge. In `tie`, the first Main poll forces Sub
synchronization on the gate timer expiry. The `early` and `late` polls move
that synchronization four CD oscillator ticks to either side.

In `hold`, the recorder tracks the VDP's bus-hold transitions alongside the
ordered trace. The diagnostic lists the MD tick of every offer made while
the hold was active. Offers between the command and DMA start count toward
the pre-poll total only.

## Timing expectations

The [test](../../crates/top-core/tests/support/x32cd_differential.rs)
measures from Main's command to Sub's first accept in each machine's own
clock domain. The recorded Play interval in units of 1/176 MD tick is
`567 × Sub edge − 176 × Main edge`. The eight expectations come from the
first two entries of each recorded Play tuple in `same_line_differential`,
the command and accept edges. For `same`, the interval is
`567 × 15,140,764 − 176 × 48,777,120 = 40,068`. The 14-clock `control`
reuses the `same` disc.

Those tuples were recorded when an SH-2 ran for 10 clocks before its peer in
Fastest. With the turn of 200 clocks, `same_line_fixture_only` measures 44,436
for `same`, about 25 MD ticks more. The tuples, the other seven expectations
and the offer counts have to be recorded again with the captures below before
`same_line_differential` can pass.

The interpreter recording is pinned separately by
[trace digest](../../testroms/32xcd/ares.sha256). The differential uses that
recording to express the expected and observed intervals as signed
ares-minus-Play differences. Zero is a valid result. These are regression
measurements for the two schedules, with no claim about hardware timing.

## Reproduction

The normal CI shards run `same_line_fixture_only` with the pinned assemblers.
It saves at line 4,678, advances in 25-line steps through the transfer,
checks stage counts and the handoff, then repeats those cuts with hooks
off and compares the state hash. The two recovery tests separately compare
committed SH work after a device stop with a clean run to the same cut.

The [interpreter comparison](../../testroms/32xcd/README.md#reproduce-the-interpreter-capture)
also needs the pinned headless build with GDB symbols and seven local
captures. Those stay outside the repository and CI. The capture supplies
the reference raster cuts, mailbox polls and word streams.
