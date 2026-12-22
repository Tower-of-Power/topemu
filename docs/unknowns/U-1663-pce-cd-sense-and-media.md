---
system: pce
component: "Drive sense and media"
question: "Which status and sense values do each mechanism and System Card see during a tray change, missing disc, bad CDB, invalid LBA or unreadable sector?"
impact: medium
impact_note: "firmware error and disc-change paths."
filed_from: "[PC Engine CD-ROM² interface specification](../../crates/top-core/src/pce/cd.rs) (#493)"
---
# U-1663: CD sense, media change and unsupported requests

## Question

Which status and sense values do each mechanism and System Card see during a tray change, missing disc, bad CDB, invalid LBA or unreadable sector?

## Why it matters

A wrong length or check-condition status can stall the BIOS error path or alter its retry policy.

## What the references say

Mednafen pce implements REQUEST SENSE and carries NEC-style status and sense. Mesen2 omits REQUEST SENSE, accepts some invalid requests with Good and leaves some unrecognized TOC modes waiting. The revisions and source locations are listed in the [CD interface specification](../../crates/top-core/src/pce/cd.rs).

## How it could be settled

Log CDBs and bus replies from firmware during eject/reinsert and from synthetic malformed requests, including repeated sense, short allocation and an audio-track data read.

## Current implementation choice

Use Mednafen for missing-media and sense paths. Keep the primary profile for known ready-media and invalid-command paths it models.

A host tray transition aborts the active command, returns the bus to idle, and clears queued subcode and held CD-DA samples. Keep the free-running sample clock, IRQ mask, fader and RAM. Closing on a disc or switching the selected disc with the tray closed sets the one-shot medium-change condition. Selecting the current tray and disc again has no effect.
