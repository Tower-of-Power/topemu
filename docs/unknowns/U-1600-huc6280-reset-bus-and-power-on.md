---
system: pce
component: "HuC6280 CPU"
question: "What bus cycles are visible around /RESET, and which unspecified registers retain a value after a warm reset?"
impact: low
impact_note: "reset traces and cold-start diagnostics."
filed_from: "[HuC6280 specification](../../crates/top-huc6280/src/lib.rs) (issue #472)"
---
# U-1600 — HuC6280 reset bus and power on

## Question

What bus cycles are visible around /RESET, and which unspecified registers retain a value after a warm reset?

## Why it matters

A cycle-stepped power-on trace and software that inspects uninitialized state can tell reset models apart.

## What the references say

Hudson HB-8 and HB-18 define the valid reset fields, minimum reset pulse and vector addresses (official). MacDonald records cold startup on TurboGrafx-16 (hardware observations). Mesen2 initializes the deterministic baseline with zeros and obtains PC by two reads during construction (single-source).

Source revisions and locations are in the [HuC6280 specification](../../crates/top-huc6280/src/lib.rs).

## How it could be settled

Capture /RESET, address, data and read/write pins across cold power-on and a controlled warm reset on several HuC6280 and HuC6280A boards. Seed registers first for the warm reset.

## Current implementation choice

Use the deterministic startup and two vector reads in note 1.
