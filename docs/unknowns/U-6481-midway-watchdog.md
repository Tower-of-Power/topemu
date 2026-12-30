---
system: arcade
component: "Cabinet watchdog"
question: "What are the watchdog periods, accepted feed sequence and reset domains?"
impact: medium
filed_from: "[Midway MK hardware study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6481 — Cabinet watchdog

## Question

What are the watchdog periods, accepted feed sequence and reset domains?

## Why it matters

A false reset disrupts boot. A missing reset can leave the cabinet stuck.

## What the references say

Midway MK hardware study, lines 166–170,260,341 (single-source). The study identifies the three feed ports but gives no calibrated timeout.

## How it could be settled

Time expiry after stopping each feed and observe reset pins and RAM retention.

## Current implementation choice

Accept a measured period in master ticks. Leave expiry unarmed without one. A Y clock transition or the T or Wolf feed write renews it. Reset board logic while retaining RAM and pins.
