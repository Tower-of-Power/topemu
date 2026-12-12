# U-0083 — RetroAchievements: Sega CD Word RAM region size and mode switches

- System: `mcd`
- Component: achievements / memory map
- Impact: **low** — affects only sets that read Word RAM

## Question

Why does rcheevos map a 128 KiB Word RAM region for Sega CD when Word RAM is 256 KiB, and how should the mapping behave across 2M/1M Word RAM mode switches?

## Why it matters

RetroAchievements compatibility (E10.1): our memory exposure must match what existing sets expect.

## What the references say

rcheevos Sega CD memory map (128 KiB region, per ADR-0006 §1.3); Mega CD hardware manual (256 KiB Word RAM, 2M/1M modes, official). Not reconciled. Source: `docs/adr/0006-frontend-core-contract-and-video-backends.md` §7 (revision 2).

## How it could be settled

Read rcheevos history/issues for the rationale; test with published Sega CD sets that read Word RAM.

## Current implementation choice

none yet.
