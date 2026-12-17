# TLCS-900/H vector disagreement ledger

Copy this entry for a reproducible difference. Use one issue or anchored
entry for each underlying difference and list affected vectors there. Pin
both suites by manifest SHA-256 and preserve their original results.

| Field | Record |
|---|---|
| ID and status | Stable identifier and open, accepted, or resolved. |
| Stimulus | Vector IDs, instruction bytes, identity of matching initial registers and RAM, and prefetch and interrupt context. |
| Producer A | Suite, vector ID, pinned revision and options, file SHA-256, observed value. |
| Producer B | Suite, vector ID, pinned revision and options, file SHA-256, observed value. |
| First difference | Snapshot field, data access, or bus event index and cycle if available. |
| Reproduction | Commands, repeat count, capture scopes, and any minimized stimulus. Reference external firmware by hash. |
| Evidence | Toshiba manual section and page, hardware observation, or other reference with confidence. Cite producer build and path for implementation evidence. |
| Disposition | State the expected comparison result and why. If relying on one producer, give its name, affected vectors and exact fields. Include any mask, exclusion or linked follow-up. |
| Resolution | Link the spec change, producer fix, or hardware test if applicable. Give the revision that resolves the entry. |

The project uses the NGP clean-room reference policy for unresolved behavior
differences. Include an unknown when the needed hardware behavior remains
unsettled. Apparent differences caused by mismatched stimulus, capture
coverage or clock definitions belong in the ledger with that disposition.
See the [clean-room policy](../process/CLEAN-ROOM.md) and
[unknowns process](../unknowns/README.md).
