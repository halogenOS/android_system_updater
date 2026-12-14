# SPDX-FileCopyrightText: The halogenOS Project
# SPDX-License-Identifier: GPL-3.0-only

from __future__ import annotations

import ast
import contextlib
from decimal import Decimal
import importlib.util
import io
from pathlib import Path
import re
import shlex
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
import zipfile

TOOLS_DIR = Path(__file__).resolve().parent
APP_DIR = TOOLS_DIR.parent
ANDROID_BP = APP_DIR / "Android.bp"
UPDATER_ICONS_KT = APP_DIR / "src" / "custom" / "updater" / "ui" / "components" / "UpdaterIcons.kt"
REPO_ROOT = TOOLS_DIR.parents[3]
LUCIDE_ICONS_DIR = REPO_ROOT / "external" / "lucide-icons" / "icons"


def _load_generator():
    spec = importlib.util.spec_from_file_location(
        "lucide_gen", TOOLS_DIR / "lucide_gen.py"
    )
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


lucide_gen = _load_generator()

SVG_OPEN = (
    '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" '
    'viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" '
    'stroke-linecap="round" stroke-linejoin="round">'
)


def parse_android_bp_lucide_config() -> tuple[tuple[str, ...], tuple[str, ...]]:
    bp_text = ANDROID_BP.read_text(encoding="utf-8")
    block_match = re.search(
        r'genrule\s*\{\s*name:\s*"custom_updater_lucide",(?P<body>.*?)\n\}',
        bp_text,
        re.DOTALL,
    )
    if block_match is None:
        raise AssertionError(f"missing custom_updater_lucide genrule in {ANDROID_BP}")
    cmd_match = re.search(
        r'\bcmd:\s*(?P<expr>"(?:[^"\\]|\\.)*"(?:\s*\+\s*"(?:[^"\\]|\\.)*")*)\s*,',
        block_match.group("body"),
        re.DOTALL,
    )
    if cmd_match is None:
        raise AssertionError(f"missing cmd property in custom_updater_lucide in {ANDROID_BP}")
    cmd_text = "".join(
        ast.literal_eval(literal)
        for literal in re.findall(r'"(?:[^"\\]|\\.)*"', cmd_match.group("expr"))
    )
    marker = "$(location custom_updater_lucide_gen)"
    if marker not in cmd_text:
        raise AssertionError(f"cmd in {ANDROID_BP} does not invoke {marker}")
    raw_args = cmd_text.split(marker, maxsplit=1)[1]
    normalized_args = re.sub(r"\$\([^)]+\)|\$\$\([^)]+\)", "PLACEHOLDER", raw_args)
    parsed = lucide_gen.build_arg_parser().parse_args(shlex.split(normalized_args))
    return tuple(parsed.icons), tuple(parsed.drawable)


class LucideGenTest(unittest.TestCase):
    def _write_svg(self, directory: Path, name: str, body: str) -> Path:
        path = directory / f"{name}.svg"
        path.write_text(body, encoding="utf-8")
        return path

    def _run_main(self, argv: list[str]) -> tuple[int, str]:
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr):
            code = lucide_gen.main(argv)
        return code, stderr.getvalue()

    def test_format_number_preserves_precision_without_scientific_notation(self) -> None:
        self.assertEqual(lucide_gen.format_number(Decimal("123.4567")), "123.4567")
        self.assertEqual(
            lucide_gen.format_number(Decimal("1.12345678901234567890")),
            "1.1234567890123456789",
        )
        self.assertEqual(lucide_gen.format_number(Decimal("0.00001")), "0.00001")
        self.assertEqual(lucide_gen.format_number(Decimal("1E-7")), "0.0000001")
        self.assertEqual(lucide_gen.format_number(Decimal("1E+3")), "1000")
        self.assertEqual(lucide_gen.format_number(Decimal("-0.0")), "0")
        self.assertEqual(lucide_gen.format_number(Decimal("0.000")), "0")
        self.assertEqual(lucide_gen.format_number(Decimal("10.0")), "10")
        self.assertEqual(lucide_gen.format_number(Decimal("100.00")), "100")
        self.assertEqual(lucide_gen.format_number(Decimal("-2.50")), "-2.5")
        self.assertEqual(lucide_gen.format_number(Decimal("0.3") - Decimal("0.1")), "0.2")
        for bad in (Decimal("NaN"), Decimal("Infinity"), Decimal("-Infinity")):
            with self.assertRaises(lucide_gen.SvgConversionError):
                lucide_gen.format_number(bad)

    def test_kotlin_and_drawable_share_converted_primitives_and_paint_flags(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            icons_dir = Path(tmp) / "icons"
            icons_dir.mkdir()
            out_kt = Path(tmp) / "out" / "GeneratedLucideIcons.kt"
            out_zip = Path(tmp) / "out" / "drawables.zip"
            self._write_svg(
                icons_dir,
                "sample-icon",
                "\n".join(
                    [
                        SVG_OPEN,
                        '  <path d="M2 3h4" />',
                        '  <rect width="10" height="6" x="4" y="5" rx="1.5" />',
                        '  <rect width="8" height="4" />',
                        '  <rect width="6" height="6" x="1" y="2" ry="2" />',
                        '  <rect width="6" height="6" x="3" y="4" rx="1" ry="1" />',
                        '  <circle cx="12" cy="12" r="3" />',
                        '  <circle cx="6.5" cy="18.5" r="1" fill="currentColor" />',
                        '  <circle cx="10" cy="10" r="2" fill="currentColor" stroke="none" />',
                        '  <circle cx="14" cy="14" r="2" fill="none" />',
                        '  <line x1="2" y1="4" x2="20" y2="22" />',
                        '  <polyline points="2 4, 8 10 14,16" />',
                        '  <polygon points="12 2 22 20 2 20" />',
                        "</svg>",
                    ]
                ),
            )

            code, stderr = self._run_main(
                [
                    "--icons-dir",
                    str(icons_dir),
                    "--kotlin-out",
                    str(out_kt),
                    "--drawable-zip-out",
                    str(out_zip),
                    "--drawable",
                    "ic_sample=sample-icon",
                    "sample-icon",
                ]
            )
            self.assertEqual(code, 0, stderr)
            self.assertEqual(stderr, "")
            expected_kt = "\n".join(
                [
                    "// Generated by custom_updater_lucide_gen from external/lucide-icons (ISC / MIT).",
                    "// Do not edit directly.",
                    "",
                    "package custom.updater.ui.components",
                    "",
                    "internal object GeneratedLucideIcons {",
                    "    val SAMPLE_ICON: List<IconPart> = listOf(",
                    '        iconPart("M2 3h4"),',
                    '        iconPart("M5.5 5h7a1.5 1.5 0 0 1 1.5 1.5v3a1.5 1.5 0 0 1 -1.5 1.5h-7a1.5 1.5 0 0 1 -1.5 -1.5v-3a1.5 1.5 0 0 1 1.5 -1.5Z"),',
                    '        iconPart("M0 0h8v4h-8Z"),',
                    '        iconPart("M3 2h2a2 2 0 0 1 2 2v2a2 2 0 0 1 -2 2h-2a2 2 0 0 1 -2 -2v-2a2 2 0 0 1 2 -2Z"),',
                    '        iconPart("M4 4h4a1 1 0 0 1 1 1v4a1 1 0 0 1 -1 1h-4a1 1 0 0 1 -1 -1v-4a1 1 0 0 1 1 -1Z"),',
                    '        iconPart("M9 12a3 3 0 1 0 6 0a3 3 0 1 0 -6 0Z"),',
                    '        iconPart("M5.5 18.5a1 1 0 1 0 2 0a1 1 0 1 0 -2 0Z", filled = true),',
                    '        iconPart("M8 10a2 2 0 1 0 4 0a2 2 0 1 0 -4 0Z", stroked = false, filled = true),',
                    '        iconPart("M12 14a2 2 0 1 0 4 0a2 2 0 1 0 -4 0Z"),',
                    '        iconPart("M2 4L20 22"),',
                    '        iconPart("M2 4L8 10L14 16"),',
                    '        iconPart("M12 2L22 20L2 20Z"),',
                    "    )",
                    "}",
                    "",
                ]
            )
            self.assertEqual(out_kt.read_text(encoding="utf-8"), expected_kt)

            with zipfile.ZipFile(out_zip) as archive:
                root = ET.fromstring(archive.read("drawable/ic_sample.xml"))
            android = "{http://schemas.android.com/apk/res/android}"
            paths = list(root)
            self.assertEqual(len(paths), 12)
            # fill="currentColor" inherits root stroke="currentColor"
            filled_and_stroked = paths[6].attrib
            self.assertEqual(filled_and_stroked[f"{android}fillColor"], "#FFFFFFFF")
            self.assertEqual(filled_and_stroked[f"{android}strokeColor"], "#FFFFFFFF")
            self.assertEqual(filled_and_stroked[f"{android}strokeWidth"], "2")
            self.assertEqual(filled_and_stroked[f"{android}strokeLineCap"], "round")
            self.assertEqual(filled_and_stroked[f"{android}strokeLineJoin"], "round")
            # fill="currentColor" stroke="none" omits stroke attributes
            filled_only = paths[7].attrib
            self.assertEqual(filled_only[f"{android}fillColor"], "#FFFFFFFF")
            self.assertNotIn(f"{android}strokeColor", filled_only)
            self.assertNotIn(f"{android}strokeWidth", filled_only)

    def test_filled_current_color_circle_in_real_key_round_svg(self) -> None:
        key_round = LUCIDE_ICONS_DIR / "key-round.svg"
        self.assertTrue(key_round.is_file(), f"expected {key_round}")
        with tempfile.TemporaryDirectory() as tmp:
            out_kt = Path(tmp) / "GeneratedLucideIcons.kt"
            out_zip = Path(tmp) / "drawables.zip"
            code, stderr = self._run_main(
                [
                    "--icons-dir",
                    str(LUCIDE_ICONS_DIR),
                    "--kotlin-out",
                    str(out_kt),
                    "--drawable-zip-out",
                    str(out_zip),
                    "--drawable",
                    "ic_key_round=key-round",
                    "key-round",
                ]
            )
            self.assertEqual(code, 0, stderr)
            kt_text = out_kt.read_text(encoding="utf-8")
            self.assertIn(
                'iconPart("M16 7.5a0.5 0.5 0 1 0 1 0a0.5 0.5 0 1 0 -1 0Z", filled = true),',
                kt_text,
            )
            with zipfile.ZipFile(out_zip) as archive:
                root = ET.fromstring(archive.read("drawable/ic_key_round.xml"))
            android = "{http://schemas.android.com/apk/res/android}"
            paths = list(root)
            self.assertEqual(len(paths), 2)
            circle_attrib = paths[1].attrib
            self.assertEqual(
                circle_attrib[f"{android}pathData"],
                "M16 7.5a0.5 0.5 0 1 0 1 0a0.5 0.5 0 1 0 -1 0Z",
            )
            self.assertEqual(circle_attrib[f"{android}fillColor"], "#FFFFFFFF")
            self.assertEqual(circle_attrib[f"{android}strokeColor"], "#FFFFFFFF")
            self.assertEqual(circle_attrib[f"{android}strokeWidth"], "2")

    def test_rect_clamps_oversized_radius_per_svg_spec(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            icons_dir = Path(tmp) / "icons"
            icons_dir.mkdir()
            out_kt = Path(tmp) / "GeneratedLucideIcons.kt"
            self._write_svg(
                icons_dir,
                "clamped-rect",
                "\n".join(
                    [
                        SVG_OPEN,
                        '  <rect x="4" y="5" width="10" height="6" rx="8" />',
                        '  <rect x="4" y="5" width="10" height="6" rx="4" />',
                        '  <rect x="2" y="2" width="10" height="10" rx="2" ry="4" />',
                        '  <rect x="2" y="2" width="6" height="6" ry="9" />',
                        '  <rect x="1" y="2" width="8" height="4" rx="2" ry="0" />',
                        '  <circle cx="0.3" cy="0.3" r="0.1" />',
                        "</svg>",
                    ]
                ),
            )
            code, stderr = self._run_main(
                [
                    "--icons-dir",
                    str(icons_dir),
                    "--kotlin-out",
                    str(out_kt),
                    "clamped-rect",
                ]
            )
            self.assertEqual(code, 0, stderr)
            expected = "\n".join(
                [
                    "// Generated by custom_updater_lucide_gen from external/lucide-icons (ISC / MIT).",
                    "// Do not edit directly.",
                    "",
                    "package custom.updater.ui.components",
                    "",
                    "internal object GeneratedLucideIcons {",
                    "    val CLAMPED_RECT: List<IconPart> = listOf(",
                    '        iconPart("M9 5a5 3 0 0 1 5 3a5 3 0 0 1 -5 3a5 3 0 0 1 -5 -3a5 3 0 0 1 5 -3Z"),',
                    '        iconPart("M8 5h2a4 3 0 0 1 4 3a4 3 0 0 1 -4 3h-2a4 3 0 0 1 -4 -3a4 3 0 0 1 4 -3Z"),',
                    '        iconPart("M4 2h6a2 4 0 0 1 2 4v2a2 4 0 0 1 -2 4h-6a2 4 0 0 1 -2 -4v-2a2 4 0 0 1 2 -4Z"),',
                    '        iconPart("M5 2a3 3 0 0 1 3 3a3 3 0 0 1 -3 3a3 3 0 0 1 -3 -3a3 3 0 0 1 3 -3Z"),',
                    '        iconPart("M1 2h8v4h-8Z"),',
                    '        iconPart("M0.2 0.3a0.1 0.1 0 1 0 0.2 0a0.1 0.1 0 1 0 -0.2 0Z"),',
                    "    )",
                    "}",
                    "",
                ]
            )
            self.assertEqual(out_kt.read_text(encoding="utf-8"), expected)

    def test_android_bp_config_matches_updater_icons_and_generates_deterministic_outputs(
        self,
    ) -> None:
        self.assertTrue(
            LUCIDE_ICONS_DIR.is_dir(),
            f"expected external/lucide-icons/icons at {LUCIDE_ICONS_DIR}",
        )
        bp_icons, bp_drawables = parse_android_bp_lucide_config()
        self.assertGreater(len(bp_icons), 0)
        self.assertEqual(bp_drawables, ("ic_system_update=download",))

        updater_icons_text = UPDATER_ICONS_KT.read_text(encoding="utf-8")
        kt_constants = re.findall(r"GeneratedLucideIcons\.([A-Z0-9_]+)", updater_icons_text)
        bp_constants = [lucide_gen.to_constant_name(name) for name in bp_icons]
        self.assertEqual(len(bp_constants), len(set(bp_constants)))
        self.assertEqual(set(bp_constants), set(kt_constants))

        with tempfile.TemporaryDirectory() as tmp:
            out_kt_a = Path(tmp) / "a" / "GeneratedLucideIcons.kt"
            out_zip_a = Path(tmp) / "a" / "lucide-drawables.zip"
            out_kt_b = Path(tmp) / "b" / "GeneratedLucideIcons.kt"
            out_zip_b = Path(tmp) / "b" / "lucide-drawables.zip"

            drawable_args = [arg for spec in bp_drawables for arg in ("--drawable", spec)]
            code_a, stderr_a = self._run_main(
                [
                    "--icons-dir",
                    str(LUCIDE_ICONS_DIR),
                    "--kotlin-out",
                    str(out_kt_a),
                    "--drawable-zip-out",
                    str(out_zip_a),
                    *drawable_args,
                    *bp_icons,
                ]
            )
            code_b, stderr_b = self._run_main(
                [
                    "--icons-dir",
                    str(LUCIDE_ICONS_DIR),
                    "--kotlin-out",
                    str(out_kt_b),
                    "--drawable-zip-out",
                    str(out_zip_b),
                    *drawable_args,
                    *bp_icons,
                ]
            )
            self.assertEqual(code_a, 0, stderr_a)
            self.assertEqual(code_b, 0, stderr_b)
            self.assertEqual(stderr_a, "")
            self.assertEqual(stderr_b, "")
            self.assertEqual(out_kt_a.read_bytes(), out_kt_b.read_bytes())
            self.assertEqual(out_zip_a.read_bytes(), out_zip_b.read_bytes())

            kt_output = out_kt_a.read_text(encoding="utf-8")
            self.assertIn("external/lucide-icons (ISC / MIT)", kt_output)
            self.assertIn("package custom.updater.ui.components", kt_output)
            self.assertIn("internal object GeneratedLucideIcons {", kt_output)
            for constant_name in bp_constants:
                self.assertIn(f"val {constant_name}: List<IconPart> = listOf(", kt_output)

            with zipfile.ZipFile(out_zip_a) as archive:
                infos = archive.infolist()
                self.assertEqual([info.filename for info in infos], ["drawable/ic_system_update.xml"])
                self.assertEqual(infos[0].date_time, (1980, 1, 1, 0, 0, 0))
                self.assertEqual(infos[0].compress_type, zipfile.ZIP_STORED)
                xml_text = archive.read("drawable/ic_system_update.xml").decode("utf-8")

            self.assertIn("external/lucide-icons (ISC / MIT)", xml_text)
            root = ET.fromstring(xml_text)
            android = "{http://schemas.android.com/apk/res/android}"
            self.assertEqual(root.tag, "vector")
            self.assertEqual(root.attrib[f"{android}width"], "24dp")
            self.assertEqual(root.attrib[f"{android}height"], "24dp")
            self.assertEqual(root.attrib[f"{android}viewportWidth"], "24")
            self.assertEqual(root.attrib[f"{android}viewportHeight"], "24")
            paths = list(root)
            self.assertEqual(len(paths), 3)
            for path in paths:
                self.assertEqual(path.tag, "path")
                self.assertEqual(path.attrib[f"{android}strokeColor"], "#FFFFFFFF")
                self.assertEqual(path.attrib[f"{android}strokeWidth"], "2")
                self.assertEqual(path.attrib[f"{android}strokeLineCap"], "round")
                self.assertEqual(path.attrib[f"{android}strokeLineJoin"], "round")

    def test_fails_on_missing_svg_file(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            out_kt = Path(tmp) / "out.kt"
            code, stderr = self._run_main(
                ["--icons-dir", tmp, "--kotlin-out", str(out_kt), "does-not-exist"]
            )
            self.assertEqual(code, 1)
            self.assertIn("missing SVG icon file", stderr)
            self.assertFalse(out_kt.exists())

    def test_fails_on_wrong_viewbox(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            icons_dir = Path(tmp)
            self._write_svg(
                icons_dir,
                "bad-viewbox",
                '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M0 0" /></svg>',
            )
            code, stderr = self._run_main(
                ["--icons-dir", tmp, "--kotlin-out", str(icons_dir / "out.kt"), "bad-viewbox"]
            )
            self.assertEqual(code, 1)
            self.assertIn("viewBox", stderr)

    def test_fails_on_missing_viewbox(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            icons_dir = Path(tmp)
            self._write_svg(
                icons_dir,
                "no-viewbox",
                '<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0" /></svg>',
            )
            code, stderr = self._run_main(
                ["--icons-dir", tmp, "--kotlin-out", str(icons_dir / "out.kt"), "no-viewbox"]
            )
            self.assertEqual(code, 1)
            self.assertIn("viewBox", stderr)

    def test_fails_on_unexpected_root_attribute(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            icons_dir = Path(tmp)
            self._write_svg(
                icons_dir,
                "bad-root-attr",
                '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" class="x"><path d="M0 0" /></svg>',
            )
            code, stderr = self._run_main(
                ["--icons-dir", tmp, "--kotlin-out", str(icons_dir / "out.kt"), "bad-root-attr"]
            )
            self.assertEqual(code, 1)
            self.assertIn("unexpected <svg> root attribute", stderr)

    def test_fails_on_negative_or_invalid_numeric_attributes(self) -> None:
        cases = [
            ("neg-rx", '<rect x="2" y="2" width="10" height="10" rx="-1" />', "negative value for 'rx'"),
            ("neg-ry", '<rect x="2" y="2" width="10" height="10" ry="-1" />', "negative value for 'ry'"),
            ("neg-width", '<rect x="2" y="2" width="-10" height="10" />', "negative value for 'width'"),
            ("neg-height", '<rect x="2" y="2" width="10" height="-10" />', "negative value for 'height'"),
            ("nan-x", '<rect x="NaN" y="2" width="10" height="10" />', "non-finite numeric value for 'x'"),
            ("inf-r", '<circle cx="12" cy="12" r="Infinity" />', "non-finite numeric value for 'r'"),
            ("bad-num", '<line x1="12px" y1="0" x2="10" y2="10" />', "invalid numeric value for 'x1'"),
            ("underscore-num", '<line x1="1_0" y1="0" x2="10" y2="10" />', "invalid numeric value for 'x1'"),
        ]
        with tempfile.TemporaryDirectory() as tmp:
            icons_dir = Path(tmp)
            for name, body, expected_error in cases:
                with self.subTest(name=name):
                    self._write_svg(icons_dir, name, f"{SVG_OPEN}{body}</svg>")
                    code, stderr = self._run_main(
                        ["--icons-dir", tmp, "--kotlin-out", str(icons_dir / f"{name}.kt"), name]
                    )
                    self.assertEqual(code, 1)
                    self.assertIn(expected_error, stderr)

    def test_fails_on_unsupported_element(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            icons_dir = Path(tmp)
            self._write_svg(
                icons_dir,
                "bad-elem",
                f'{SVG_OPEN}<ellipse cx="12" cy="12" rx="6" ry="3" /></svg>',
            )
            code, stderr = self._run_main(
                ["--icons-dir", tmp, "--kotlin-out", str(icons_dir / "out.kt"), "bad-elem"]
            )
            self.assertEqual(code, 1)
            self.assertIn("unsupported SVG element <ellipse>", stderr)

    def test_fails_on_unexpected_child_attribute(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            icons_dir = Path(tmp)
            self._write_svg(
                icons_dir,
                "bad-attr",
                f'{SVG_OPEN}<path d="M0 0L24 24" stroke-width="3" /></svg>',
            )
            code, stderr = self._run_main(
                ["--icons-dir", tmp, "--kotlin-out", str(icons_dir / "out.kt"), "bad-attr"]
            )
            self.assertEqual(code, 1)
            self.assertIn("unexpected attributes on <path>", stderr)

    def test_fails_on_unsupported_or_invisible_paint(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            icons_dir = Path(tmp)
            self._write_svg(
                icons_dir,
                "bad-circle",
                f'{SVG_OPEN}<circle cx="12" cy="12" r="4" fill="red" /></svg>',
            )
            code, stderr = self._run_main(
                ["--icons-dir", tmp, "--kotlin-out", str(icons_dir / "out.kt"), "bad-circle"]
            )
            self.assertEqual(code, 1)
            self.assertIn("unsupported <circle> fill", stderr)

            self._write_svg(
                icons_dir,
                "bad-stroke",
                f'{SVG_OPEN}<circle cx="12" cy="12" r="4" stroke="blue" /></svg>',
            )
            code, stderr = self._run_main(
                ["--icons-dir", tmp, "--kotlin-out", str(icons_dir / "out.kt"), "bad-stroke"]
            )
            self.assertEqual(code, 1)
            self.assertIn("unsupported <circle> stroke", stderr)

            self._write_svg(
                icons_dir,
                "invisible-circle",
                f'{SVG_OPEN}<circle cx="12" cy="12" r="4" stroke="none" /></svg>',
            )
            code, stderr = self._run_main(
                ["--icons-dir", tmp, "--kotlin-out", str(icons_dir / "out.kt"), "invisible-circle"]
            )
            self.assertEqual(code, 1)
            self.assertIn("neither fill nor stroke", stderr)

    def test_fails_on_odd_polyline_points(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            icons_dir = Path(tmp)
            self._write_svg(
                icons_dir,
                "bad-poly",
                f'{SVG_OPEN}<polyline points="1 2 3" /></svg>',
            )
            code, stderr = self._run_main(
                ["--icons-dir", tmp, "--kotlin-out", str(icons_dir / "out.kt"), "bad-poly"]
            )
            self.assertEqual(code, 1)
            self.assertIn("<polyline>", stderr)

    def test_fails_on_empty_svg(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            icons_dir = Path(tmp)
            self._write_svg(icons_dir, "empty", f"{SVG_OPEN}</svg>")
            code, stderr = self._run_main(
                ["--icons-dir", tmp, "--kotlin-out", str(icons_dir / "out.kt"), "empty"]
            )
            self.assertEqual(code, 1)
            self.assertIn("no drawable elements", stderr)

    def test_fails_on_invalid_or_duplicate_names(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            icons_dir = Path(tmp)
            self._write_svg(icons_dir, "valid-icon", f'{SVG_OPEN}<path d="M0 0" /></svg>')
            code, stderr = self._run_main(
                ["--icons-dir", tmp, "--kotlin-out", str(icons_dir / "out.kt"), "../escape"]
            )
            self.assertEqual(code, 1)
            self.assertIn("invalid icon name", stderr)

            code, stderr = self._run_main(
                [
                    "--icons-dir",
                    tmp,
                    "--kotlin-out",
                    str(icons_dir / "out.kt"),
                    "valid-icon",
                    "valid-icon",
                ]
            )
            self.assertEqual(code, 1)
            self.assertIn("duplicate icon constant", stderr)

            code, stderr = self._run_main(
                [
                    "--icons-dir",
                    tmp,
                    "--drawable-zip-out",
                    str(icons_dir / "out.zip"),
                    "--drawable",
                    "bad-name=valid-icon",
                ]
            )
            self.assertEqual(code, 1)
            self.assertIn("invalid Android drawable resource name", stderr)

            code, stderr = self._run_main(
                [
                    "--icons-dir",
                    tmp,
                    "--drawable-zip-out",
                    str(icons_dir / "out.zip"),
                    "--drawable",
                    "ic_dup=valid-icon",
                    "--drawable",
                    "ic_dup=valid-icon",
                ]
            )
            self.assertEqual(code, 1)
            self.assertIn("duplicate drawable name", stderr)

    def test_fails_on_invalid_cli_usage(self) -> None:
        code, stderr = self._run_main(["--icons-dir", "dir"])
        self.assertEqual(code, 2)
        self.assertIn("at least one of --kotlin-out or --drawable-zip-out", stderr)

        code, stderr = self._run_main(["--icons-dir", "dir", "--kotlin-out", "out.kt"])
        self.assertEqual(code, 2)
        self.assertIn("--kotlin-out requires at least one icon name", stderr)

        code, stderr = self._run_main(["--icons-dir", "dir", "--drawable-zip-out", "out.zip"])
        self.assertEqual(code, 2)
        self.assertIn("--drawable-zip-out requires at least one --drawable mapping", stderr)


if __name__ == "__main__":
    unittest.main()
