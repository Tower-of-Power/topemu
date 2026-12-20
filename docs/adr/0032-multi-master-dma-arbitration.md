# ADR-0032 · Multi-master DMA arbitration

## Context

ADR-0002 and ADR-0004 define CPU transactions. A DMA engine may already
have a grant when a CPU issues, or become ready during the tick that
publishes device data. A queue of predicted winners would need invalidation
across reset, media changes and other same-tick effects.

## Decision

Use the single-domain helpers in `top_bus::arbitration`. Each composition
lists typed `DmaChannel` keys and accounting masters in service order.
Fold absolute wakeups into `Deadline` and service the channels again in
that order against live state. The earliest tick selects when to run.
It does not select a winner or filter which devices may run.

For 3DO this list defines ADR-0026 step 4, PBUS then XBUS. A future MADAM
grant priority in step 6 is a separate policy. PBUS advances the wire,
commits a due beat and checks for a new grant. Its observed RAM writes
produce an Apply and probe. XBUS advances independently of ARM ownership
and retains its own cycle counter, event and probe.

Project the board and device scalars into a temporary `SharedBus` for a
resource with one CPU and at most one outstanding DMA grant. A held grant
wakes at its raw effect tick. Otherwise an ARM swap lock or an ineligible
device supplies no deadline. PBUS requires a request and no pending serial
edge. Wake eligible DMA at the later of cursor and CPU end, even after CPU
retirement. Grant only when due with an inactive CPU and no held grant.
Replay existing CPU grants before testing for denial. Keep the CPU retry
tick until reissue even if the DMA effect has already committed. Reset
transitions retain precedence. All persistent fields stay in the board,
CPU and device images.

## Registration and compatibility

Use `exec::register_masters!` in stable identity order. The macro derives
dense IDs and the Exact table count together. The 32X last-slot expression
and 32X CD ID arrays remain local alternatives. Deriving both from one list
avoids maintaining a separate last slot or ID array.

Appending a master preserves earlier numbers but changes the Exact masks
and table fingerprint in machine identity. Treat it as an identity change
with epoch, schema.lock and standalone identity handling. Sharing a master
across channels leaves masks unchanged. Review behaviour policy separately
when timing changes. This migration retains ARM 0, PBUS 1, XBUS 2 and the
existing policy and wire layout.

The eight mask bits limit independent masters. One possible allocation
adds SPORT, VDL, CEL and one DSPP master with 17 distinct channel keys,
using seven slots total. Actual grouping requires hardware evidence.
Independent simultaneous grants, fairness, cross-domain ordering and
device-specific priority remain composition decisions. Other families
can use the deadline and descriptor helpers independently.
