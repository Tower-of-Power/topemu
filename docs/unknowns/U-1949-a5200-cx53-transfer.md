# U-1949 — 5200 CX53 motion transfer and conditioning

## Question

What gain, time response and calibration voltage does the CX53 deliver under changing
speed and direction, including supply toggles during a scan?

## Why it matters

Trak-Ball detection and slow movement depend on the stationary count and how quickly
motion affects POT readings.

## What the references say

Atari FD100127, June 1983 ECN #0036, p. 7-5 describes optical encoder signals,
fixed-width pulses, integration into the POT ramps and the calibration gate (official).
Altirra 4.40 (`src/Altirra/source/inputcontroller.cpp:1182-1203,1284-1304`) approximates
this with a nominal center and bounded relative motion. Real gain and time constants are
unknown.

## How it could be settled

Feed known quadrature pulse trains into a CX53 and capture the POT ramp, POT counts and
calibration gating on each console variant.

## Current implementation choice

Use the Altirra center and target range through the same POKEY charge model as the
stick. Use the center target while calibration gates out motion.
