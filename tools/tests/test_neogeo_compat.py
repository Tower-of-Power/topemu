# SPDX-License-Identifier: MPL-2.0
"""Unit and freshness tests for tools/neogeo_compat.py (F-NG-COMPAT, #962)."""

import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
TOOL = ROOT / "tools" / "neogeo_compat.py"
SPEC = importlib.util.spec_from_file_location("neogeo_compat", TOOL)
COMPAT = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(COMPAT)

SOURCE_REV = "a" * 40
EVIDENCE = "b" * 64
REGION_SHA = "c" * 64


def sample_recipes(row2_support="runnable", row2_status="supported", row2_evidence=EVIDENCE):
    return "\n".join([
        "# format recipes 2",
        f"# input\tmame-softlist\t{SOURCE_REV}\tsha1:{'d' * 40}\tsoftware list neogeo",
        "\t".join([
            "R", "neogeo.alpha_1.r1", "alpha_1", "", "", "listed-only", "standard",
            "0", "", "", "", "", "bad-dump",
            f"draft;mame-softlist@{SOURCE_REV}", "identified-by-catalogue", "-",
        ]),
        "\t".join([
            "R", "neogeo.beta.r1", "beta", "", "", row2_support, "standard",
            "0", "", "", "", "", "",
            f"reviewed:test:2026-12-19;mame-softlist@{SOURCE_REV}", row2_status, row2_evidence,
        ]),
    ]) + "\n"


def sample_matrix(row2_status="supported", row2_oracle="mame-0.289",
                  row2_content="pass", row2_boot="pass", row2_device="n/a",
                  row2_evidence=EVIDENCE):
    return "\n".join([
        "# header",
        "\t".join([
            "neogeo.alpha_1.r1", "alpha_1", SOURCE_REV, "-",
            "unrun", "unrun", "unrun", "identified-by-catalogue", "-", "-", "TODO:unrun",
        ]),
        "\t".join([
            "neogeo.beta.r1", "beta", SOURCE_REV, row2_oracle,
            row2_content, row2_boot, row2_device, row2_status, row2_evidence,
            f"P={REGION_SHA}", "ok",
        ]),
    ]) + "\n"


def sample_inventory():
    return "\n".join([
        f"S\tmame-softlist\t{SOURCE_REV}\talpha_1\t\t\tAlpha | [One] & <Two>\t1991\tSNK",
        f"S\tmame-arcade\t{SOURCE_REV}\tbeta\t\tneogeo\tBeta Arcade\t1992\tSNK",
    ]) + "\n"


class NeoGeoCompatTest(unittest.TestCase):
    def test_committed_outputs_are_up_to_date_and_consistent(self):
        rc = COMPAT.main(["check"])
        self.assertEqual(rc, 0)
        labels = json.loads((ROOT / "docs/compatibility/neo-geo-labels.json").read_text(encoding="utf-8"))
        self.assertEqual(labels["system"], "neogeo")
        self.assertEqual(labels["app_system_id"], "snk.neogeo")
        self.assertEqual(labels["games_label"], "sys:neogeo")
        self.assertEqual(labels["issue_title_prefix"], "NEO")
        sup = labels["summary"]["supported"]
        ident = labels["summary"]["identified_by_catalogue"]
        total = labels["summary"]["total_rows"]
        self.assertEqual(sup + ident, total)
        self.assertEqual(total, len(labels["rows"]))
        self.assertTrue(labels["rows"])
        for row in labels["rows"]:
            self.assertEqual(row["games_label"], "sys:neogeo")
            if row["qual_status"] == "supported":
                self.assertEqual(row["qual_label"], "supported")
                self.assertEqual(row["games_state_ceiling"], "state:loads")
                self.assertIsInstance(row["evidence_sha256"], str)
                self.assertIsNotNone(COMPAT.HEX_SHA256.fullmatch(row["evidence_sha256"]))
            else:
                self.assertEqual(row["qual_status"], "identified-by-catalogue")
                self.assertEqual(row["qual_label"], "identified by catalogue")
                self.assertEqual(row["games_state_ceiling"], "state:untested")
                self.assertIsNone(row["evidence_sha256"])
        self.assertEqual(sum(1 for r in labels["rows"] if r["qual_status"] == "supported"), sup)

        md = (ROOT / "docs/compatibility/neo-geo.md").read_text(encoding="utf-8")
        self.assertIn("| `neogeo.bbb2_dm1.r1` | `bbb2_dm1` |", md)
        self.assertIn(f"**{sup} / {total} supported** ({ident} identified by catalogue)", md)
        self.assertIn("`sys:neogeo`", md)

    def test_generate_and_check_mixed_statuses_and_determinism(self):
        with tempfile.TemporaryDirectory(prefix="top-neogeo-compat-") as work:
            root = Path(work)
            recipes = root / "recipes.tsv"
            matrix = root / "matrix.tsv"
            inventory = root / "inventory.tsv"
            out_md = root / "neo-geo.md"
            out_json = root / "neo-geo-labels.json"
            recipes.write_text(sample_recipes(), encoding="utf-8")
            matrix.write_text(sample_matrix(), encoding="utf-8")
            inventory.write_text(sample_inventory(), encoding="utf-8")

            argv = [
                "--recipes", str(recipes),
                "--matrix", str(matrix),
                "--inventory", str(inventory),
                "--output", str(out_md),
                "--labels-output", str(out_json),
            ]
            self.assertEqual(COMPAT.main(["generate", *argv]), 0)
            md1 = out_md.read_text(encoding="utf-8")
            js1 = out_json.read_text(encoding="utf-8")
            self.assertEqual(COMPAT.main(["generate", *argv]), 0)
            self.assertEqual(md1, out_md.read_text(encoding="utf-8"))
            self.assertEqual(js1, out_json.read_text(encoding="utf-8"))
            self.assertEqual(COMPAT.main(["check", *argv]), 0)

            self.assertIn("**1 / 2 supported** (1 identified by catalogue)", md1)
            self.assertIn("`neogeo.alpha_1.r1`", md1)
            self.assertIn("Alpha &#124; &#91;One&#93; &amp; &lt;Two&gt;", md1)
            self.assertIn(f"`{EVIDENCE[:12]}`", md1)
            self.assertIn("Beta Arcade", md1)

            data = json.loads(js1)
            self.assertEqual(data["summary"]["supported"], 1)
            self.assertEqual(data["summary"]["identified_by_catalogue"], 1)
            by_id = {row["recipe_id"]: row for row in data["rows"]}
            self.assertEqual(by_id["neogeo.alpha_1.r1"]["games_state_ceiling"], "state:untested")
            self.assertEqual(by_id["neogeo.beta.r1"]["games_state_ceiling"], "state:loads")
            self.assertEqual(by_id["neogeo.beta.r1"]["evidence_sha256"], EVIDENCE)

            # Mutate output and confirm `check` fails.
            out_md.write_text(md1 + "stale\n", encoding="utf-8")
            self.assertEqual(COMPAT.main(["check", *argv]), 1)

    def test_qual_json_input_matches_tsv(self):
        with tempfile.TemporaryDirectory(prefix="top-neogeo-compat-") as work:
            root = Path(work)
            recipes = root / "recipes.tsv"
            matrix = root / "matrix.tsv"
            qual_json = root / "qual.json"
            inventory = root / "inventory.tsv"
            recipes.write_text(sample_recipes(), encoding="utf-8")
            matrix.write_text(sample_matrix(), encoding="utf-8")
            inventory.write_text(sample_inventory(), encoding="utf-8")
            qual_json.write_text(json.dumps([
                {
                    "recipe_id": "neogeo.alpha_1.r1",
                    "set": "alpha_1",
                    "source_rev": SOURCE_REV,
                    "oracle_rev": None,
                    "content_check": "unrun",
                    "boot_check": "unrun",
                    "device_check": "unrun",
                    "status": "identified-by-catalogue",
                    "evidence_sha256": None,
                    "region_hashes": {},
                    "detail": "TODO:unrun",
                },
                {
                    "recipe_id": "neogeo.beta.r1",
                    "set": "beta",
                    "source_rev": SOURCE_REV,
                    "oracle_rev": "mame-0.289",
                    "content_check": "pass",
                    "boot_check": "pass",
                    "device_check": "n/a",
                    "status": "supported",
                    "evidence_sha256": EVIDENCE,
                    "region_hashes": {"P": REGION_SHA},
                    "detail": "ok",
                },
            ]), encoding="utf-8")

            md_tsv = root / "tsv.md"
            js_tsv = root / "tsv.json"
            md_json = root / "json.md"
            js_json = root / "json.json"
            self.assertEqual(COMPAT.main([
                "generate", "--recipes", str(recipes), "--matrix", str(matrix),
                "--inventory", str(inventory), "--output", str(md_tsv), "--labels-output", str(js_tsv),
            ]), 0)
            self.assertEqual(COMPAT.main([
                "generate", "--recipes", str(recipes), "--qual-json", str(qual_json),
                "--inventory", str(inventory), "--output", str(md_json), "--labels-output", str(js_json),
            ]), 0)
            self.assertEqual(md_tsv.read_text(encoding="utf-8"), md_json.read_text(encoding="utf-8"))
            self.assertEqual(js_tsv.read_text(encoding="utf-8"), js_json.read_text(encoding="utf-8"))

    def test_rejects_drift_and_invalid_promotions(self):
        # Status drift between recipes.tsv and matrix
        recipes, _ = COMPAT.parse_recipes(sample_recipes())
        mismatched = COMPAT.parse_qual_matrix_tsv(
            sample_matrix(row2_status="identified-by-catalogue", row2_evidence="-")
        )
        with self.assertRaisesRegex(COMPAT.CompatError, "status mismatch"):
            COMPAT.merge_rows(recipes, mismatched, {})

        # Missing mame-softlist revision pin in recipe provenance
        unpinned, _ = COMPAT.parse_recipes(
            sample_recipes().replace(f"draft;mame-softlist@{SOURCE_REV}", "draft")
        )
        with self.assertRaisesRegex(COMPAT.CompatError, "missing pinned mame-softlist revision"):
            COMPAT.merge_rows(unpinned, COMPAT.parse_qual_matrix_tsv(sample_matrix()), {})

        # Supported without runnable support level in recipes.tsv
        with self.assertRaisesRegex(COMPAT.CompatError, "cannot be supported while support is"):
            COMPAT.parse_recipes(sample_recipes(row2_support="listed-only"))

        # Supported without pinned oracle_rev
        with self.assertRaisesRegex(COMPAT.CompatError, "without passing checks"):
            COMPAT.parse_qual_matrix_tsv(sample_matrix(row2_oracle="-"))

        # Supported with failing device check
        with self.assertRaisesRegex(COMPAT.CompatError, "without passing checks"):
            COMPAT.parse_qual_matrix_tsv(sample_matrix(row2_device="fail"))

        # Bad format version
        with self.assertRaisesRegex(COMPAT.CompatError, "expected format version '2'"):
            COMPAT.parse_recipes("# format recipes 1\n")

        # Non-string field in JSON input
        with self.assertRaisesRegex(COMPAT.CompatError, "must be a string"):
            COMPAT.parse_qual_json(json.dumps([{
                "recipe_id": 123,
                "set": "alpha_1",
                "source_rev": SOURCE_REV,
                "oracle_rev": None,
                "content_check": "unrun",
                "boot_check": "unrun",
                "device_check": "unrun",
                "status": "identified-by-catalogue",
                "evidence_sha256": None,
                "region_hashes": {},
                "detail": "TODO:unrun",
            }]))


if __name__ == "__main__":
    unittest.main()
