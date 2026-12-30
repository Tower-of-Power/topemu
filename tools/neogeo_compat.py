#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Generate docs/compatibility/neo-geo.md and neo-geo-labels.json from QUAL data.

Consumes the layer-2 recipe catalogue (`crates/top-content/data/neogeo/recipes.tsv`,
format v2, produced by `tools/neogeo_catalogue.py`), the per-row qualification
matrix (`docs/process/neogeo-qual-matrix.tsv` or `--qual-json` exported by
`top-run --neogeo-qualify --qual-rows --format json`), and optionally layer-1
media metadata (`crates/top-content/data/neogeo/inventory.tsv`) for titles,
years and manufacturers.

Standard library only. Deterministic: identical inputs produce identical bytes.
Never writes private paths, ROM bytes or unverified support claims.
"""

import argparse
from collections import Counter
import html
import json
from pathlib import Path
import re
import sys

HEX_SHA1 = re.compile(r"^[0-9a-f]{40}$")
HEX_SHA256 = re.compile(r"^[0-9a-f]{64}$")
SUPPORT_LEVELS = ("runnable", "listed-only", "refused")
CHECK_RESULTS = ("unrun", "pass", "fail", "n/a")
QUAL_STATUSES = ("identified-by-catalogue", "supported")
NORMALIZED_REGIONS = ("P", "S", "M1", "VA", "VB", "C")

QUAL_LABELS = {
    "identified-by-catalogue": "identified by catalogue",
    "supported": "supported",
}
# Per Tower-of-Power/games/README.md, QUAL checks establish boot execution at most,
# never a full playthrough or gameplay confirmation.
GAMES_STATE_CEILING = {
    "identified-by-catalogue": "state:untested",
    "supported": "state:loads",
}

SYSTEM_KEY = "neogeo"
APP_SYSTEM_ID = "snk.neogeo"
GAMES_LABEL = "sys:neogeo"
ISSUE_TITLE_PREFIX = "NEO"
COMPAT_ENDPOINT = "compat/neogeo.json"

DEFAULT_RECIPES = Path("crates/top-content/data/neogeo/recipes.tsv")
DEFAULT_MATRIX = Path("docs/process/neogeo-qual-matrix.tsv")
DEFAULT_INVENTORY = Path("crates/top-content/data/neogeo/inventory.tsv")
DEFAULT_OUTPUT = Path("docs/compatibility/neo-geo.md")
DEFAULT_LABELS_OUTPUT = Path("docs/compatibility/neo-geo-labels.json")


class CompatError(Exception):
    """Invalid or inconsistent catalogue / qualification input."""


def cell(value):
    """Keep arbitrary catalogue strings literal inside a Markdown table cell."""
    value = html.escape(str(value), quote=False)
    for char in "\\`*_[]|":
        value = value.replace(char, f"&#{ord(char)};")
    return value.replace("\n", " ").replace("\r", " ")


def code_cell(value):
    """Render a literal code span inside a Markdown table cell."""
    text = str(value).replace("\n", " ").replace("\r", " ")
    if "`" in text or "|" in text:
        return f"<code>{cell(text)}</code>"
    return f"`{text}`"


def source_rev_from_provenance(provenance):
    if "mame-softlist@" not in provenance:
        return None
    rev = provenance.split("mame-softlist@", 1)[1]
    rev = re.split(r"[; \t]", rev, maxsplit=1)[0]
    return rev if HEX_SHA1.match(rev) else None


def parse_recipes(text):
    """Parse layer-2 `recipes.tsv` (format v2) into recipe dicts and input pins."""
    fmt_version = None
    inputs = []
    recipes = {}
    for line_no, raw in enumerate(text.splitlines(), 1):
        line = raw.rstrip("\r\n")
        if not line:
            continue
        if line.startswith("# format recipes "):
            parts = line.split()
            if len(parts) != 4:
                raise CompatError(f"recipes line {line_no}: malformed format header {line!r}")
            fmt_version = parts[3]
            continue
        if line.startswith("# input\t"):
            cols = line.split("\t")
            if len(cols) >= 4:
                inputs.append((cols[1], cols[2], cols[3], cols[4] if len(cols) > 4 else ""))
            continue
        if line.startswith("#"):
            continue
        cols = line.split("\t")
        tag = cols[0]
        if tag != "R":
            continue
        if len(cols) != 16:
            raise CompatError(
                f"recipes line {line_no}: expected 16 tab-separated columns for R record, got {len(cols)}"
            )
        rid = cols[1]
        if rid in recipes:
            raise CompatError(f"recipes line {line_no}: duplicate recipe id {rid!r}")
        support = cols[5]
        if support not in SUPPORT_LEVELS:
            raise CompatError(f"recipes line {line_no}: unknown support level {support!r}")
        qual_status = cols[14]
        if qual_status not in QUAL_STATUSES:
            raise CompatError(f"recipes line {line_no}: unknown qual_status {qual_status!r}")
        evidence = cols[15]
        if evidence != "-" and not HEX_SHA256.match(evidence):
            raise CompatError(f"recipes line {line_no}: invalid qual_evidence_sha256 {evidence!r}")
        if qual_status == "supported":
            if support != "runnable":
                raise CompatError(
                    f"recipes line {line_no}: {rid!r} cannot be supported while support is {support!r}"
                )
            if not HEX_SHA256.match(evidence):
                raise CompatError(
                    f"recipes line {line_no}: {rid!r} marked supported without valid evidence_sha256"
                )
        transforms = [t for t in cols[10].split(",") if t]
        devices = [d for d in cols[11].split(",") if d]
        notes = [n for n in cols[12].split(",") if n]
        recipes[rid] = {
            "recipe_id": rid,
            "set": cols[2],
            "parent": cols[3],
            "bios": cols[4],
            "support": support,
            "board": cols[6],
            "cart_ram": cols[7],
            "ngh": cols[8],
            "alias_of": cols[9],
            "transforms": transforms,
            "devices": devices,
            "notes": notes,
            "provenance": cols[13],
            "source_rev": source_rev_from_provenance(cols[13]),
            "qual_status": qual_status,
            "qual_evidence_sha256": evidence,
        }
    if fmt_version != "2":
        raise CompatError(f"recipes: expected format version '2', got {fmt_version!r}")
    if not recipes:
        raise CompatError("recipes: no R records found")
    return recipes, inputs


def _validate_qual_row(row, where):
    rid = row["recipe_id"]
    if not rid or not row["set"]:
        raise CompatError(f"{where}: missing recipe_id or set")
    if not HEX_SHA1.match(row["source_rev"]):
        raise CompatError(f"{where}: invalid source_rev {row['source_rev']!r}")
    for field in ("content_check", "boot_check", "device_check"):
        if row[field] not in CHECK_RESULTS:
            raise CompatError(f"{where}: unknown {field} {row[field]!r}")
    if row["status"] not in QUAL_STATUSES:
        raise CompatError(f"{where}: unknown status {row['status']!r}")
    evidence = row["evidence_sha256"]
    if evidence != "-" and not HEX_SHA256.match(evidence):
        raise CompatError(f"{where}: invalid evidence_sha256 {evidence!r}")
    region_hashes = row["region_hashes"]
    if region_hashes != "-":
        for pair in region_hashes.split(","):
            if "=" not in pair:
                raise CompatError(f"{where}: malformed region_hashes entry {pair!r}")
            region, digest = pair.split("=", 1)
            if region not in NORMALIZED_REGIONS or not HEX_SHA256.match(digest):
                raise CompatError(f"{where}: invalid region hash {pair!r}")
    if row["status"] == "supported":
        ok = (
            row["oracle_rev"] != "-"
            and row["content_check"] == "pass"
            and row["boot_check"] == "pass"
            and row["device_check"] in ("pass", "n/a")
            and HEX_SHA256.match(evidence) is not None
        )
        if not ok:
            raise CompatError(
                f"{where}: row {rid!r} marked supported without passing checks, oracle_rev, and evidence_sha256"
            )


def parse_qual_matrix_tsv(text):
    """Parse 11-column `docs/process/neogeo-qual-matrix.tsv`."""
    rows = {}
    for line_no, raw in enumerate(text.splitlines(), 1):
        line = raw.rstrip("\r\n")
        if not line or line.startswith("#"):
            continue
        cols = line.split("\t")
        if len(cols) != 11:
            raise CompatError(
                f"qual matrix line {line_no}: expected 11 tab-separated columns, got {len(cols)}"
            )
        row = {
            "recipe_id": cols[0],
            "set": cols[1],
            "source_rev": cols[2],
            "oracle_rev": cols[3],
            "content_check": cols[4],
            "boot_check": cols[5],
            "device_check": cols[6],
            "status": cols[7],
            "evidence_sha256": cols[8],
            "region_hashes": cols[9],
            "detail": cols[10],
        }
        _validate_qual_row(row, f"qual matrix line {line_no}")
        if row["recipe_id"] in rows:
            raise CompatError(f"qual matrix line {line_no}: duplicate recipe_id {row['recipe_id']!r}")
        rows[row["recipe_id"]] = row
    if not rows:
        raise CompatError("qual matrix: no data rows found")
    return rows


def parse_qual_json(text):
    """Parse JSON exported by `top-run --neogeo-qualify --qual-rows --format json`."""
    try:
        data = json.loads(text)
    except json.JSONDecodeError as error:
        raise CompatError(f"qual json: {error}") from error
    if not isinstance(data, list) or not data:
        raise CompatError("qual json: expected a non-empty JSON array")
    rows = {}
    required = {
        "recipe_id", "set", "source_rev", "oracle_rev", "content_check",
        "boot_check", "device_check", "status", "evidence_sha256",
        "region_hashes", "detail",
    }
    for idx, item in enumerate(data):
        where = f"qual json[{idx}]"
        if not isinstance(item, dict) or not required.issubset(item.keys()):
            raise CompatError(f"{where}: missing required QualRowJson fields")
        if not isinstance(item["region_hashes"], dict):
            raise CompatError(f"{where}: region_hashes must be an object")
        for field in (
            "recipe_id", "set", "source_rev", "content_check",
            "boot_check", "device_check", "status", "detail",
        ):
            if not isinstance(item[field], str):
                raise CompatError(f"{where}: {field} must be a string")
        for field in ("oracle_rev", "evidence_sha256"):
            if item[field] is not None and not isinstance(item[field], str):
                raise CompatError(f"{where}: {field} must be a string or null")
        region_pairs = []
        for region in NORMALIZED_REGIONS:
            if region in item["region_hashes"]:
                digest = item["region_hashes"][region]
                if not isinstance(digest, str):
                    raise CompatError(f"{where}: region_hashes[{region!r}] must be a string")
                region_pairs.append(f"{region}={digest}")
        unknown_regions = set(item["region_hashes"]) - set(NORMALIZED_REGIONS)
        if unknown_regions:
            raise CompatError(f"{where}: unknown region keys {sorted(unknown_regions)!r}")
        row = {
            "recipe_id": item["recipe_id"],
            "set": item["set"],
            "source_rev": item["source_rev"],
            "oracle_rev": "-" if item["oracle_rev"] is None else item["oracle_rev"],
            "content_check": item["content_check"],
            "boot_check": item["boot_check"],
            "device_check": item["device_check"],
            "status": item["status"],
            "evidence_sha256": "-" if item["evidence_sha256"] is None else item["evidence_sha256"],
            "region_hashes": ",".join(region_pairs) if region_pairs else "-",
            "detail": item["detail"],
        }
        _validate_qual_row(row, where)
        if row["recipe_id"] in rows:
            raise CompatError(f"{where}: duplicate recipe_id {row['recipe_id']!r}")
        rows[row["recipe_id"]] = row
    return rows


def parse_inventory_metadata(text):
    """Extract media metadata (title, year, manufacturer) from `inventory.tsv`.

    Prefers `mame-softlist` rows and falls back to `mame-arcade` if absent.
    """
    meta = {}
    for raw in text.splitlines():
        if not raw.startswith("S\t"):
            continue
        cols = raw.split("\t")
        if len(cols) < 9:
            continue
        source, _rev, set_name, _parent, _bios, title, year, manufacturer = cols[1:9]
        if source not in ("mame-softlist", "mame-arcade"):
            continue
        existing = meta.get(set_name)
        if existing is None or (existing["source"] != "mame-softlist" and source == "mame-softlist"):
            meta[set_name] = {
                "source": source,
                "title": title,
                "year": year,
                "manufacturer": manufacturer,
            }
    return meta


def merge_rows(recipes, qual_rows, metadata):
    """Cross-check and merge recipe catalogue entries with QUAL rows."""
    recipe_ids = set(recipes)
    qual_ids = set(qual_rows)
    if recipe_ids != qual_ids:
        missing_in_qual = sorted(recipe_ids - qual_ids)
        extra_in_qual = sorted(qual_ids - recipe_ids)
        parts = []
        if missing_in_qual:
            parts.append(f"missing in qual: {missing_in_qual[:5]}")
        if extra_in_qual:
            parts.append(f"extra in qual: {extra_in_qual[:5]}")
        raise CompatError("recipes/qual mismatch: " + "; ".join(parts))

    merged = []
    for rid in sorted(recipes):
        r = recipes[rid]
        q = qual_rows[rid]
        if r["set"] != q["set"]:
            raise CompatError(
                f"{rid}: set mismatch between recipes ({r['set']!r}) and qual ({q['set']!r})"
            )
        if r["qual_status"] != q["status"]:
            raise CompatError(
                f"{rid}: status mismatch between recipes ({r['qual_status']!r}) and qual ({q['status']!r})"
            )
        if r["qual_evidence_sha256"] != q["evidence_sha256"]:
            raise CompatError(
                f"{rid}: evidence_sha256 mismatch between recipes ({r['qual_evidence_sha256']!r}) and qual ({q['evidence_sha256']!r})"
            )
        if not r["source_rev"]:
            raise CompatError(f"{rid}: recipe provenance is missing pinned mame-softlist revision")
        if r["source_rev"] != q["source_rev"]:
            raise CompatError(
                f"{rid}: source_rev mismatch between recipes ({r['source_rev']!r}) and qual ({q['source_rev']!r})"
            )
        info = metadata.get(r["set"], {})
        merged.append({
            "recipe_id": rid,
            "set": r["set"],
            "parent": r["parent"],
            "bios": r["bios"],
            "title": info.get("title", r["set"]),
            "year": info.get("year", ""),
            "manufacturer": info.get("manufacturer", ""),
            "support": r["support"],
            "board": r["board"],
            "cart_ram": r["cart_ram"],
            "ngh": r["ngh"],
            "transforms": r["transforms"],
            "devices": r["devices"],
            "notes": r["notes"],
            "source_rev": q["source_rev"],
            "oracle_rev": q["oracle_rev"],
            "content_check": q["content_check"],
            "boot_check": q["boot_check"],
            "device_check": q["device_check"],
            "status": q["status"],
            "qual_label": QUAL_LABELS[q["status"]],
            "games_state_ceiling": GAMES_STATE_CEILING[q["status"]],
            "evidence_sha256": q["evidence_sha256"],
            "region_hashes": q["region_hashes"],
            "detail": q["detail"],
        })
    return merged


def summarize(rows):
    """Compute deterministic summary counts across merged rows."""
    return {
        "total_rows": len(rows),
        "supported": sum(1 for r in rows if r["status"] == "supported"),
        "identified_by_catalogue": sum(
            1 for r in rows if r["status"] == "identified-by-catalogue"
        ),
        "content_checks": dict(sorted(Counter(r["content_check"] for r in rows).items())),
        "boot_checks": dict(sorted(Counter(r["boot_check"] for r in rows).items())),
        "device_checks": dict(sorted(Counter(r["device_check"] for r in rows).items())),
        "support_levels": dict(sorted(Counter(r["support"] for r in rows).items())),
        "boards": dict(sorted(Counter(r["board"] for r in rows).items())),
        "notes": dict(sorted(Counter(n for r in rows for n in r["notes"]).items())),
        "source_revs": sorted({r["source_rev"] for r in rows}),
        "oracle_revs": sorted({r["oracle_rev"] for r in rows if r["oracle_rev"] != "-"}),
    }


def _check_counts_row(label, counts):
    values = [str(counts.get(key, 0)) for key in CHECK_RESULTS]
    return f"| {label} | " + " | ".join(values) + " |"


def render_labels_json(rows, summary):
    """Render deterministic machine-readable system labels JSON."""
    payload = {
        "schema_version": 1,
        "system": SYSTEM_KEY,
        "app_system_id": APP_SYSTEM_ID,
        "games_label": GAMES_LABEL,
        "issue_title_prefix": ISSUE_TITLE_PREFIX,
        "compat_endpoint": COMPAT_ENDPOINT,
        "source_revs": summary["source_revs"],
        "oracle_revs": summary["oracle_revs"],
        "label_vocabulary": {
            "identified-by-catalogue": {
                "display": QUAL_LABELS["identified-by-catalogue"],
                "games_state_ceiling": GAMES_STATE_CEILING["identified-by-catalogue"],
            },
            "supported": {
                "display": QUAL_LABELS["supported"],
                "games_state_ceiling": GAMES_STATE_CEILING["supported"],
            },
        },
        "summary": {
            "total_rows": summary["total_rows"],
            "supported": summary["supported"],
            "identified_by_catalogue": summary["identified_by_catalogue"],
            "content_checks": summary["content_checks"],
            "boot_checks": summary["boot_checks"],
            "device_checks": summary["device_checks"],
            "support_levels": summary["support_levels"],
            "boards": summary["boards"],
        },
        "rows": [
            {
                "recipe_id": r["recipe_id"],
                "set": r["set"],
                "qual_status": r["status"],
                "qual_label": r["qual_label"],
                "games_label": GAMES_LABEL,
                "games_state_ceiling": r["games_state_ceiling"],
                "content_check": r["content_check"],
                "boot_check": r["boot_check"],
                "device_check": r["device_check"],
                "oracle_rev": None if r["oracle_rev"] == "-" else r["oracle_rev"],
                "evidence_sha256": None if r["evidence_sha256"] == "-" else r["evidence_sha256"],
            }
            for r in rows
        ],
    }
    return json.dumps(payload, indent=2) + "\n"


def render_markdown(rows, summary):
    """Render `docs/compatibility/neo-geo.md` from merged QUAL data."""
    total = summary["total_rows"]
    supported = summary["supported"]
    identified = summary["identified_by_catalogue"]
    source_revs = ", ".join(f"`{rev}`" for rev in summary["source_revs"])
    oracle_revs = (
        ", ".join(f"`{rev}`" for rev in summary["oracle_revs"])
        if summary["oracle_revs"]
        else "none run yet"
    )
    notes_summary = (
        ", ".join(f"{code_cell(k)} ({v})" for k, v in summary["notes"].items())
        if summary["notes"]
        else "none"
    )

    lines = [
        "# Neo Geo compatibility",
        "",
        "[Compatibility index and legend](README.md)",
        "",
        "> Generated by `tools/neogeo_compat.py` from",
        "> [`crates/top-content/data/neogeo/recipes.tsv`](../../crates/top-content/data/neogeo/recipes.tsv),",
        "> [`docs/process/neogeo-qual-matrix.tsv`](../process/neogeo-qual-matrix.tsv) and",
        "> [`crates/top-content/data/neogeo/inventory.tsv`](../../crates/top-content/data/neogeo/inventory.tsv).",
        "> Do not edit by hand; regenerate after qualification runs.",
        "",
        "Automated sweep: **No sweep yet**.",
        "",
        f"Per-revision qualification (I-NG-QUAL): **{supported} / {total} supported** "
        f"({identified} identified by catalogue).",
        "",
        "Support labels are earned per exact software-list revision (ADR-0021, plan D13),",
        "never per family. Until qualification runs pass all required checks against the",
        "pinned oracle with a recorded evidence SHA-256, every row remains",
        "`identified by catalogue`.",
        "",
        "## What starts",
        "",
        "- **Library and File → Start.** Opens a Neo Geo AES/MVS cartridge set archive",
        "  (merged, split or non-merged with parent and BIOS archives), a bare `.neo`, or",
        "  a prepared image. Identity follows the layer-2 recipe and SHA-1 member lookup",
        "  (`crates/top-content/src/neogeo/catalogue.rs`).",
        "- **Board profiles.** Auto selects MVS with the first available stock Europe BIOS",
        "  in CORPUS0 preference order (`sp-s2.sp1` first), or AES when a recipe declares",
        "  an AES-only set. Explicit board and BIOS choices always win over defaults.",
        "  Select `aes-pal` for 312 lines and a 320×256 picture. Auto keeps NTSC",
        "  timing even with a European BIOS.",
        "  Multi-slot MVS cabinets (`MV-2F`, `MV-4F`, `MV-6F`) and chipset revisions are",
        "  tracked per variant in `docs/process/NEOGEO-QUALIFICATION.md`.",
        "- **Saves and storage.** MVS keeps 64 KiB battery backup RAM and the uPD4990A",
        "  calendar per cabinet instance. Both MVS and AES support removable 2 KiB memory",
        "  cards and per-cartridge battery RAM where declared by the recipe.",
        "",
        "## BIOS",
        "",
        "Stock firmware is matched strictly by SHA-1 ([`crates/top-content/src/firmware/neogeo.rs`](../../crates/top-content/src/firmware/neogeo.rs)).",
        "MVS loads `BIOS`, `SM1`, `SFIX` and `L0`. AES loads `BIOS` and `L0` only (never `SM1`",
        "or `SFIX`). Qualification status for all catalogued firmware images and board variants lives in",
        "[`docs/process/NEOGEO-QUALIFICATION.md`](../process/NEOGEO-QUALIFICATION.md) and",
        "[`docs/process/neogeo-boot-matrix.tsv`](../process/neogeo-boot-matrix.tsv).",
        "",
        "| Role | Reference name | SHA-1 | Rows |",
        "| --- | --- | --- | --- |",
        "| SM1 | `sm1.sm1` | `42f9d7ddd6c0931fd64226a60dc73602b2819dcf` | MVS, MVS-game |",
        "| SFIX | `sfix.sfix` | `fd4a618cdcdbf849374f0a50dd8efe9dbab706c3` | MVS, MVS-game |",
        "| L0 | `000-lo.lo` | `5992277debadeb64d1c1c64b0a92d9293eaf7e4a` | All rows (shared with Neo Geo CD) |",
        "| BIOS (MVS default) | `sp-s2.sp1` | `4f5ed7105b7128794654ce82b51723e16e389543` | MVS (Europe, 1/2/4 slot) |",
        "| BIOS (AES export) | `neo-epo.bin` | `1b3b22092f30c4d1b2c15f04d1670eb1e9fbea07` | AES |",
        "| BIOS (AES Japan) | `neo-po.bin` | `4e4a440cae46f3889d20234aebd7f8d5f522e22c` | AES |",
        "| BIOS (AES dev) | `neodebug.rom` | `081c49aa8cc7dad5939833dc1b18338321ea0a07` | AES-dev (diagnostic) |",
        "",
        "## System labels",
        "",
        "Machine-readable labels JSON: [`neo-geo-labels.json`](neo-geo-labels.json).",
        "",
        "| Field | Value | Notes |",
        "| --- | --- | --- |",
        f"| Games repository label | `{GAMES_LABEL}` | Registered in `Tower-of-Power/games` (`config/labels.json`) |",
        f"| Library system id | `{APP_SYSTEM_ID}` | Matches `crates/top-ui/src/game_list/systems.rs` |",
        f"| Issue title prefix | `[{ISSUE_TITLE_PREFIX}]` | Used by the desktop report action |",
        f"| Compatibility endpoint | `{COMPAT_ENDPOINT}` | Published in `Tower-of-Power/games` |",
        "| `identified-by-catalogue` | `identified by catalogue` | Games-repo state ceiling: `state:untested` |",
        "| `supported` | `supported` | Content, boot and device checks passed; games-repo state ceiling: `state:loads` |",
        "",
        "`supported` in QUAL establishes normalized region hashes, boot reachability and",
        "applicable synthetic device checks. It does **not** prove a full playthrough; higher",
        "`Tower-of-Power/games` states (`intro`, `ingame`, `playable`, `perfect`) require",
        "separate evidence per the games repository policy.",
        "",
        "## Qualification status summary",
        "",
        f"- Catalogue source revision: {source_revs}",
        f"- Oracle revision(s): {oracle_revs}",
        f"- Catalogue flags seen across rows: {notes_summary}",
        "",
        "| Status | Rows |",
        "| --- | ---: |",
        f"| identified by catalogue | {identified} |",
        f"| supported | {supported} |",
        f"| **Total** | **{total}** |",
        "",
        "| Check | `unrun` | `pass` | `fail` | `n/a` |",
        "| --- | ---: | ---: | ---: | ---: |",
        _check_counts_row("Content", summary["content_checks"]),
        _check_counts_row("Boot", summary["boot_checks"]),
        _check_counts_row("Device", summary["device_checks"]),
        "",
        "## Known limits",
        "",
        "- PAL timer-stop duration and sync phases await hardware confirmation",
        "  ([U-2469](../unknowns/U-2469-neogeo-lspc2-pal.md)).",
        "- The two-cabinet link is modelled for Riding Hero and League Bowling, between",
        "  machines of one kind on the multi-machine bench. It is tested with synthetic",
        "  programs only, not with the games. The app has no control for it.",
        "  Thrash Rally cannot be linked",
        "  ([U-2429](../unknowns/U-2429-neogeo-link-mcu-firmware.md)).",
        "- Bootleg sets with custom protections are tracked separately",
        "  ([#972](https://github.com/Tower-of-Power/topemu/issues/972)).",
        "- Performance budget tracking is open",
        "  ([#964](https://github.com/Tower-of-Power/topemu/issues/964)).",
        "- Layer-2 recipe review and corpus-gated qualification runs are pending the",
        "  cleanup pass; see [`docs/process/NEOGEO-QUALIFICATION.md`](../process/NEOGEO-QUALIFICATION.md).",
        "",
        "## How to report",
        "",
        "Emulator bugs (a crash, a wrong picture, a BIOS or recipe the catalogue should",
        "accept) belong on",
        "[this repository's tracker](https://github.com/Tower-of-Power/topemu/issues).",
        "Name the board profile, the build, and the BIOS and cartridge member SHA-1s.",
        "Leave ROMs, BIOS files and private paths out of the report.",
        "",
        "Per-game results belong in",
        "[Tower-of-Power/games](https://github.com/Tower-of-Power/games): one issue",
        f"per system, game and region. Titles are `[{ISSUE_TITLE_PREFIX}] Game` or",
        f"`[{ISSUE_TITLE_PREFIX}] Game (Region)`. Omit `(World)`. Label is `{GAMES_LABEL}`.",
        "Open a",
        "[new game entry](https://github.com/Tower-of-Power/games/issues/new?template=new-game.yml)",
        "or comment on the canonical issue with a",
        "[test report](https://github.com/Tower-of-Power/games/issues/new?template=test-report.yml).",
        f"The library's report action fills the new-game form with `{GAMES_LABEL}`.",
        "List CRC32, MD5, SHA-1 and the file size in bytes for each member dump.",
        "Leave ROMs, BIOS files, dumps and private paths out of the report.",
        "",
        "## Regenerate",
        "",
        "After updating `crates/top-content/data/neogeo/review.tsv`, regenerating",
        "`recipes.tsv` with `tools/neogeo_catalogue.py`, and updating",
        "`docs/process/neogeo-qual-matrix.tsv` from QUAL runs (see",
        "[`docs/process/NEOGEO-QUALIFICATION.md`](../process/NEOGEO-QUALIFICATION.md)):",
        "",
        "```sh",
        "python3 -I tools/neogeo_compat.py generate \\",
        "  --recipes crates/top-content/data/neogeo/recipes.tsv \\",
        "  --matrix docs/process/neogeo-qual-matrix.tsv \\",
        "  --inventory crates/top-content/data/neogeo/inventory.tsv \\",
        "  --output docs/compatibility/neo-geo.md \\",
        "  --labels-output docs/compatibility/neo-geo-labels.json",
        "```",
        "",
        "Use `check` instead of `generate` with the same flags to verify that the",
        "committed files match the inputs (exits `1` when stale). You may also pass",
        "`--qual-json <file>` in place of `--matrix` to consume the JSON output of",
        "`top-run --neogeo-qualify --qual-rows --format json`.",
        "",
        "## Catalogue rows",
        "",
        "| Recipe ID | Set | Title | Year | Status | Content | Boot | Device | Board | Support | Evidence SHA-256 | Notes |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    ]

    for r in rows:
        evidence = f"`{r['evidence_sha256'][:12]}`" if r["evidence_sha256"] != "-" else "—"
        year = cell(r["year"]) if r["year"] else "—"
        notes_text = cell(", ".join(r["notes"])) if r["notes"] else "—"
        lines.append(
            f"| {code_cell(r['recipe_id'])} | {code_cell(r['set'])} | {cell(r['title'])} | "
            f"{year} | {cell(r['qual_label'])} | {code_cell(r['content_check'])} | "
            f"{code_cell(r['boot_check'])} | {code_cell(r['device_check'])} | {code_cell(r['board'])} | "
            f"{code_cell(r['support'])} | {evidence} | {notes_text} |"
        )

    lines += ["", "Owner-verified results: none recorded yet."]
    return "\n".join(lines) + "\n"


def generate_outputs(args):
    recipes, _inputs = parse_recipes(Path(args.recipes).read_text(encoding="utf-8"))
    if args.qual_json is not None:
        qual_rows = parse_qual_json(Path(args.qual_json).read_text(encoding="utf-8"))
    else:
        qual_rows = parse_qual_matrix_tsv(Path(args.matrix).read_text(encoding="utf-8"))
    metadata = {}
    if args.inventory is not None:
        inventory_path = Path(args.inventory)
        if not inventory_path.is_file():
            raise CompatError(f"inventory file not found: {inventory_path}")
        metadata = parse_inventory_metadata(inventory_path.read_text(encoding="utf-8"))
    merged = merge_rows(recipes, qual_rows, metadata)
    summary = summarize(merged)
    return (
        render_markdown(merged, summary),
        render_labels_json(merged, summary),
    )


def command_generate(args):
    markdown, labels_json = generate_outputs(args)
    out = Path(args.output)
    labels_out = Path(args.labels_output)
    out.parent.mkdir(parents=True, exist_ok=True)
    labels_out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(markdown, encoding="utf-8", newline="\n")
    labels_out.write_text(labels_json, encoding="utf-8", newline="\n")
    return 0


def command_check(args):
    markdown, labels_json = generate_outputs(args)
    stale = []
    for path, expected in ((Path(args.output), markdown), (Path(args.labels_output), labels_json)):
        if not path.is_file() or path.read_text(encoding="utf-8") != expected:
            stale.append(str(path))
    if stale:
        print("out of date: " + ", ".join(stale), file=sys.stderr)
        return 1
    return 0


def build_parser():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    for name, handler in (("generate", command_generate), ("check", command_check)):
        p = sub.add_parser(name)
        p.add_argument("--recipes", type=Path, default=DEFAULT_RECIPES)
        source = p.add_mutually_exclusive_group()
        source.add_argument("--matrix", type=Path, default=DEFAULT_MATRIX)
        source.add_argument("--qual-json", type=Path)
        p.add_argument("--inventory", type=Path, default=DEFAULT_INVENTORY)
        p.add_argument("--output", type=Path, default=DEFAULT_OUTPUT)
        p.add_argument("--labels-output", type=Path, default=DEFAULT_LABELS_OUTPUT)
        p.set_defaults(func=handler)
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    try:
        return args.func(args)
    except (CompatError, OSError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
