# SPDX-FileCopyrightText: The halogenOS Project
# SPDX-License-Identifier: GPL-3.0-only

from __future__ import annotations

import argparse
from dataclasses import dataclass
from decimal import Decimal, InvalidOperation
from enum import Enum
from pathlib import Path
import re
import sys
import xml.etree.ElementTree as ET
from xml.sax.saxutils import quoteattr
import zipfile

SVG_NAMESPACE = "http://www.w3.org/2000/svg"
ICON_NAME_PATTERN = re.compile(r"^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$")
DRAWABLE_NAME_PATTERN = re.compile(r"^[a-z][a-z0-9_]*$")
POINT_NUMBER_PATTERN = re.compile(r"[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?")
POINT_SEPARATOR_PATTERN = re.compile(r"[\s,]+")
ZIP_TIMESTAMP = (1980, 1, 1, 0, 0, 0)
ZIP_FILE_MODE = 0o644 << 16
PAINT_ATTRS = frozenset({"fill", "stroke"})
ZERO = Decimal(0)

EXPECTED_ROOT_ATTRS: dict[str, str] = {
    "viewBox": "0 0 24 24",
    "width": "24",
    "height": "24",
    "fill": "none",
    "stroke": "currentColor",
    "stroke-width": "2",
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
}


class SvgConversionError(ValueError):
    pass


class SvgElement(Enum):
    PATH = "path"
    RECT = "rect"
    CIRCLE = "circle"
    LINE = "line"
    POLYLINE = "polyline"
    POLYGON = "polygon"


class PaintValue(Enum):
    NONE = "none"
    CURRENT_COLOR = "currentColor"


@dataclass(frozen=True)
class IconPart:
    path_data: str
    stroked: bool = True
    filled: bool = False


@dataclass(frozen=True)
class IconDefinition:
    name: str
    constant_name: str
    parts: tuple[IconPart, ...]


def format_number(value: Decimal) -> str:
    if not value.is_finite():
        raise SvgConversionError(f"cannot format non-finite number: {value!r}")
    if value == 0:
        return "0"
    text = format(value, "f")
    if "." in text:
        text = text.rstrip("0").rstrip(".")
    return text


def validate_path_data(text: str, source: Path) -> str:
    if any(ord(ch) < 0x20 or ord(ch) == 0x7F for ch in text):
        raise SvgConversionError(f"{source}: control character in SVG path data")
    return text


def escape_kotlin_string(text: str, source: Path) -> str:
    validated = validate_path_data(text, source)
    return validated.replace("\\", "\\\\").replace('"', '\\"').replace("$", "\\$")


def parse_decimal(raw: str, attr_name: str, source: Path) -> Decimal:
    text = raw.strip()
    if not text or "_" in text:
        raise SvgConversionError(
            f"{source}: invalid numeric value for {attr_name!r}: {raw!r}"
        )
    try:
        value = Decimal(text)
    except InvalidOperation as exc:
        raise SvgConversionError(
            f"{source}: invalid numeric value for {attr_name!r}: {raw!r}"
        ) from exc
    if not value.is_finite():
        raise SvgConversionError(
            f"{source}: non-finite numeric value for {attr_name!r}: {raw!r}"
        )
    return value


def parse_non_negative_decimal(raw: str, attr_name: str, source: Path) -> Decimal:
    value = parse_decimal(raw, attr_name, source)
    if value < 0:
        raise SvgConversionError(
            f"{source}: negative value for {attr_name!r}: {raw!r}"
        )
    return value


def split_svg_tag(tag: str, source: Path) -> str:
    if tag.startswith("{"):
        namespace, _, local = tag[1:].partition("}")
        if namespace != SVG_NAMESPACE:
            raise SvgConversionError(f"{source}: unsupported XML namespace {namespace!r}")
        return local
    return tag


def require_attributes(
    attrib: dict[str, str],
    element_name: str,
    required: set[str],
    optional: set[str] | frozenset[str],
    source: Path,
) -> None:
    allowed = required | optional
    unexpected = sorted(set(attrib) - allowed)
    if unexpected:
        raise SvgConversionError(
            f"{source}: unexpected attributes on <{element_name}>: {', '.join(unexpected)}"
        )
    missing = sorted(required - set(attrib))
    if missing:
        raise SvgConversionError(
            f"{source}: missing required attributes on <{element_name}>: {', '.join(missing)}"
        )


def parse_paint_style(
    attrib: dict[str, str],
    element_name: str,
    source: Path,
) -> tuple[bool, bool]:
    stroked = True
    filled = False
    if "stroke" in attrib:
        try:
            stroke = PaintValue(attrib["stroke"])
        except ValueError as exc:
            raise SvgConversionError(
                f"{source}: unsupported <{element_name}> stroke={attrib['stroke']!r}"
            ) from exc
        stroked = stroke is PaintValue.CURRENT_COLOR
    if "fill" in attrib:
        try:
            fill = PaintValue(attrib["fill"])
        except ValueError as exc:
            raise SvgConversionError(
                f"{source}: unsupported <{element_name}> fill={attrib['fill']!r}"
            ) from exc
        filled = fill is PaintValue.CURRENT_COLOR
    if not stroked and not filled:
        raise SvgConversionError(
            f"{source}: <{element_name}> has neither fill nor stroke"
        )
    return stroked, filled


def parse_points(raw: str, element_name: str, source: Path) -> list[tuple[Decimal, Decimal]]:
    text = raw.strip()
    if not text:
        raise SvgConversionError(f"{source}: empty points attribute on <{element_name}>")
    numbers: list[Decimal] = []
    pos = 0
    while pos < len(text):
        match = POINT_NUMBER_PATTERN.match(text, pos)
        if match is None:
            raise SvgConversionError(
                f"{source}: invalid points syntax on <{element_name}> near {text[pos:]!r}"
            )
        numbers.append(parse_decimal(match.group(0), "points", source))
        pos = match.end()
        sep = POINT_SEPARATOR_PATTERN.match(text, pos)
        if sep is not None:
            pos = sep.end()
    if len(numbers) < 4 or len(numbers) % 2 != 0:
        raise SvgConversionError(
            f"{source}: <{element_name}> requires at least 2 (x, y) point pairs"
        )
    return [(numbers[i], numbers[i + 1]) for i in range(0, len(numbers), 2)]


def polyline_to_path_data(
    raw_points: str,
    element_name: str,
    closed: bool,
    source: Path,
) -> str:
    points = parse_points(raw_points, element_name, source)
    first_x, first_y = points[0]
    segments = [f"M{format_number(first_x)} {format_number(first_y)}"]
    segments.extend(f"L{format_number(x)} {format_number(y)}" for x, y in points[1:])
    if closed:
        segments.append("Z")
    return "".join(segments)


def rect_to_path_data(attrib: dict[str, str], source: Path) -> str:
    require_attributes(
        attrib,
        "rect",
        required={"width", "height"},
        optional={"x", "y", "rx", "ry"} | PAINT_ATTRS,
        source=source,
    )
    x = parse_decimal(attrib["x"], "x", source) if "x" in attrib else ZERO
    y = parse_decimal(attrib["y"], "y", source) if "y" in attrib else ZERO
    width = parse_non_negative_decimal(attrib["width"], "width", source)
    height = parse_non_negative_decimal(attrib["height"], "height", source)
    raw_rx = parse_non_negative_decimal(attrib["rx"], "rx", source) if "rx" in attrib else None
    raw_ry = parse_non_negative_decimal(attrib["ry"], "ry", source) if "ry" in attrib else None
    rx = raw_rx if raw_rx is not None else (raw_ry if raw_ry is not None else ZERO)
    ry = raw_ry if raw_ry is not None else (raw_rx if raw_rx is not None else ZERO)
    rx = min(rx, width / 2)
    ry = min(ry, height / 2)
    if rx == 0 or ry == 0:
        return (
            f"M{format_number(x)} {format_number(y)}"
            f"h{format_number(width)}v{format_number(height)}h{format_number(-width)}Z"
        )
    inner_w = width - 2 * rx
    inner_h = height - 2 * ry
    rx_text = format_number(rx)
    ry_text = format_number(ry)
    neg_rx_text = format_number(-rx)
    neg_ry_text = format_number(-ry)
    segments = [f"M{format_number(x + rx)} {format_number(y)}"]
    if inner_w > 0:
        segments.append(f"h{format_number(inner_w)}")
    segments.append(f"a{rx_text} {ry_text} 0 0 1 {rx_text} {ry_text}")
    if inner_h > 0:
        segments.append(f"v{format_number(inner_h)}")
    segments.append(f"a{rx_text} {ry_text} 0 0 1 {neg_rx_text} {ry_text}")
    if inner_w > 0:
        segments.append(f"h{format_number(-inner_w)}")
    segments.append(f"a{rx_text} {ry_text} 0 0 1 {neg_rx_text} {neg_ry_text}")
    if inner_h > 0:
        segments.append(f"v{format_number(-inner_h)}")
    segments.append(f"a{rx_text} {ry_text} 0 0 1 {rx_text} {neg_ry_text}Z")
    return "".join(segments)


def circle_to_path_data(attrib: dict[str, str], source: Path) -> str:
    require_attributes(
        attrib,
        "circle",
        required={"cx", "cy", "r"},
        optional=PAINT_ATTRS,
        source=source,
    )
    cx = parse_decimal(attrib["cx"], "cx", source)
    cy = parse_decimal(attrib["cy"], "cy", source)
    r = parse_non_negative_decimal(attrib["r"], "r", source)
    r_text = format_number(r)
    return (
        f"M{format_number(cx - r)} {format_number(cy)}"
        f"a{r_text} {r_text} 0 1 0 {format_number(2 * r)} 0"
        f"a{r_text} {r_text} 0 1 0 {format_number(-2 * r)} 0Z"
    )


def convert_child(element: ET.Element, source: Path) -> IconPart:
    local_name = split_svg_tag(element.tag, source)
    if len(element) > 0:
        raise SvgConversionError(f"{source}: unexpected nested elements inside <{local_name}>")
    try:
        kind = SvgElement(local_name)
    except ValueError as exc:
        raise SvgConversionError(f"{source}: unsupported SVG element <{local_name}>") from exc

    attrib = element.attrib
    if kind is SvgElement.PATH:
        require_attributes(attrib, "path", required={"d"}, optional=PAINT_ATTRS, source=source)
        path_data = attrib["d"].strip()
        if not path_data:
            raise SvgConversionError(f"{source}: empty <path> d attribute")
        path_data = validate_path_data(path_data, source)
    elif kind is SvgElement.RECT:
        path_data = rect_to_path_data(attrib, source)
    elif kind is SvgElement.CIRCLE:
        path_data = circle_to_path_data(attrib, source)
    elif kind is SvgElement.LINE:
        require_attributes(
            attrib,
            "line",
            required={"x1", "y1", "x2", "y2"},
            optional=PAINT_ATTRS,
            source=source,
        )
        x1 = format_number(parse_decimal(attrib["x1"], "x1", source))
        y1 = format_number(parse_decimal(attrib["y1"], "y1", source))
        x2 = format_number(parse_decimal(attrib["x2"], "x2", source))
        y2 = format_number(parse_decimal(attrib["y2"], "y2", source))
        path_data = f"M{x1} {y1}L{x2} {y2}"
    elif kind is SvgElement.POLYLINE:
        require_attributes(
            attrib, "polyline", required={"points"}, optional=PAINT_ATTRS, source=source
        )
        path_data = polyline_to_path_data(attrib["points"], "polyline", closed=False, source=source)
    else:
        require_attributes(
            attrib, "polygon", required={"points"}, optional=PAINT_ATTRS, source=source
        )
        path_data = polyline_to_path_data(attrib["points"], "polygon", closed=True, source=source)

    stroked, filled = parse_paint_style(attrib, local_name, source)
    return IconPart(path_data=path_data, stroked=stroked, filled=filled)


def validate_root(root: ET.Element, source: Path) -> None:
    if split_svg_tag(root.tag, source) != "svg":
        raise SvgConversionError(f"{source}: root element must be <svg>, got <{root.tag}>")
    if "viewBox" not in root.attrib:
        raise SvgConversionError(f"{source}: <svg> root is missing required viewBox attribute")
    for attr_name, attr_value in sorted(root.attrib.items()):
        expected = EXPECTED_ROOT_ATTRS.get(attr_name)
        if expected is None:
            raise SvgConversionError(f"{source}: unexpected <svg> root attribute {attr_name!r}")
        if attr_value != expected:
            raise SvgConversionError(
                f"{source}: unsupported <svg> root attribute {attr_name}={attr_value!r} "
                f"(expected {expected!r})"
            )


def to_constant_name(icon_name: str) -> str:
    if ICON_NAME_PATTERN.match(icon_name) is None:
        raise SvgConversionError(f"invalid icon name {icon_name!r}")
    return icon_name.replace("-", "_").upper()


def parse_svg_icon(icons_dir: Path, icon_name: str) -> IconDefinition:
    constant_name = to_constant_name(icon_name)
    source = icons_dir / f"{icon_name}.svg"
    if not source.is_file():
        raise SvgConversionError(f"missing SVG icon file: {source}")
    try:
        root = ET.parse(source).getroot()
    except ET.ParseError as exc:
        raise SvgConversionError(f"{source}: XML parse error: {exc}") from exc
    validate_root(root, source)
    parts = tuple(convert_child(child, source) for child in root)
    if not parts:
        raise SvgConversionError(f"{source}: SVG contains no drawable elements")
    return IconDefinition(name=icon_name, constant_name=constant_name, parts=parts)


def format_kotlin_part(part: IconPart, source: Path) -> str:
    escaped = escape_kotlin_string(part.path_data, source)
    args = [f'"{escaped}"']
    if not part.stroked:
        args.append("stroked = false")
    if part.filled:
        args.append("filled = true")
    return f"iconPart({', '.join(args)})"


def render_kotlin(icons: list[IconDefinition], icons_dir: Path) -> str:
    lines = [
        "// Generated by custom_updater_lucide_gen from external/lucide-icons (ISC / MIT).",
        "// Do not edit directly.",
        "",
        "package custom.updater.ui.components",
        "",
        "internal object GeneratedLucideIcons {",
    ]
    for index, icon in enumerate(icons):
        if index > 0:
            lines.append("")
        source = icons_dir / f"{icon.name}.svg"
        lines.append(f"    val {icon.constant_name}: List<IconPart> = listOf(")
        for part in icon.parts:
            lines.append(f"        {format_kotlin_part(part, source)},")
        lines.append("    )")
    lines.append("}")
    lines.append("")
    return "\n".join(lines)


def render_android_vector(icon: IconDefinition) -> str:
    lines = [
        '<?xml version="1.0" encoding="utf-8"?>',
        "<!-- Generated by custom_updater_lucide_gen from external/lucide-icons (ISC / MIT). -->",
        "<!-- Do not edit directly. -->",
        '<vector xmlns:android="http://schemas.android.com/apk/res/android"',
        '    android:width="24dp"',
        '    android:height="24dp"',
        '    android:viewportWidth="24"',
        '    android:viewportHeight="24">',
    ]
    for part in icon.parts:
        attrs = [f"android:pathData={quoteattr(part.path_data)}"]
        if part.filled:
            attrs.append('android:fillColor="#FFFFFFFF"')
        if part.stroked:
            attrs.extend(
                [
                    'android:strokeColor="#FFFFFFFF"',
                    'android:strokeWidth="2"',
                    'android:strokeLineCap="round"',
                    'android:strokeLineJoin="round"',
                ]
            )
        lines.append("    <path")
        for index, attr in enumerate(attrs):
            closing = " />" if index == len(attrs) - 1 else ""
            lines.append(f"        {attr}{closing}")
    lines.append("</vector>")
    lines.append("")
    return "\n".join(lines)


def parse_drawable_spec(spec: str) -> tuple[str, str]:
    drawable_name, sep, icon_name = spec.partition("=")
    if not sep or not drawable_name or not icon_name:
        raise SvgConversionError(
            f"invalid drawable spec {spec!r} (expected <drawable-name>=<icon-name>)"
        )
    if DRAWABLE_NAME_PATTERN.match(drawable_name) is None:
        raise SvgConversionError(f"invalid Android drawable resource name {drawable_name!r}")
    return drawable_name, icon_name


def write_drawable_zip(out_zip: Path, entries: list[tuple[str, str]]) -> None:
    out_zip.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(out_zip, mode="w", compression=zipfile.ZIP_STORED) as archive:
        for entry_path, content in entries:
            info = zipfile.ZipInfo(filename=entry_path, date_time=ZIP_TIMESTAMP)
            info.compress_type = zipfile.ZIP_STORED
            info.external_attr = ZIP_FILE_MODE
            archive.writestr(info, content.encode("utf-8"))


def generate_outputs(
    icons_dir: Path,
    kotlin_out: Path | None,
    icon_names: list[str],
    drawable_zip_out: Path | None,
    drawable_specs: list[str],
) -> None:
    parsed_cache: dict[str, IconDefinition] = {}

    def load_icon(icon_name: str) -> IconDefinition:
        cached = parsed_cache.get(icon_name)
        if cached is not None:
            return cached
        icon = parse_svg_icon(icons_dir, icon_name)
        parsed_cache[icon_name] = icon
        return icon

    kotlin_text: str | None = None
    if kotlin_out is not None:
        seen_constants: set[str] = set()
        icons: list[IconDefinition] = []
        for name in icon_names:
            icon = load_icon(name)
            if icon.constant_name in seen_constants:
                raise SvgConversionError(f"duplicate icon constant {icon.constant_name!r}")
            seen_constants.add(icon.constant_name)
            icons.append(icon)
        kotlin_text = render_kotlin(icons, icons_dir)

    drawable_entries: list[tuple[str, str]] | None = None
    if drawable_zip_out is not None:
        drawable_entries = []
        seen_drawables: set[str] = set()
        for spec in drawable_specs:
            drawable_name, icon_name = parse_drawable_spec(spec)
            if drawable_name in seen_drawables:
                raise SvgConversionError(f"duplicate drawable name {drawable_name!r}")
            seen_drawables.add(drawable_name)
            icon = load_icon(icon_name)
            drawable_entries.append((f"drawable/{drawable_name}.xml", render_android_vector(icon)))

    if kotlin_out is not None and kotlin_text is not None:
        kotlin_out.parent.mkdir(parents=True, exist_ok=True)
        kotlin_out.write_text(kotlin_text, encoding="utf-8")
    if drawable_zip_out is not None and drawable_entries is not None:
        write_drawable_zip(drawable_zip_out, drawable_entries)


def build_arg_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="lucide_gen.py",
        description="Generate Kotlin Compose vectors and Android vector drawables from Lucide SVGs.",
    )
    parser.add_argument(
        "--icons-dir",
        required=True,
        type=Path,
        help="Directory containing Lucide SVG files",
    )
    parser.add_argument(
        "--kotlin-out",
        type=Path,
        help="Output path for GeneratedLucideIcons.kt",
    )
    parser.add_argument(
        "--drawable-zip-out",
        type=Path,
        help="Output path for Android drawable resource ZIP",
    )
    parser.add_argument(
        "--drawable",
        action="append",
        default=[],
        metavar="DRAWABLE=ICON",
        help="Android drawable mapping (<drawable-name>=<icon-name>); may be repeated",
    )
    parser.add_argument(
        "icons",
        nargs="*",
        help="Lucide icon names to emit in GeneratedLucideIcons.kt",
    )
    return parser


def main(argv: list[str]) -> int:
    parser = build_arg_parser()
    try:
        args = parser.parse_args(argv)
        if args.kotlin_out is None and args.drawable_zip_out is None:
            parser.error("at least one of --kotlin-out or --drawable-zip-out is required")
        if args.kotlin_out is not None and not args.icons:
            parser.error("--kotlin-out requires at least one icon name")
        if args.kotlin_out is None and args.icons:
            parser.error("positional icon names require --kotlin-out")
        if args.drawable_zip_out is not None and not args.drawable:
            parser.error("--drawable-zip-out requires at least one --drawable mapping")
        if args.drawable_zip_out is None and args.drawable:
            parser.error("--drawable requires --drawable-zip-out")
    except SystemExit as exc:
        return exc.code if isinstance(exc.code, int) else 2

    try:
        generate_outputs(
            icons_dir=args.icons_dir,
            kotlin_out=args.kotlin_out,
            icon_names=args.icons,
            drawable_zip_out=args.drawable_zip_out,
            drawable_specs=args.drawable,
        )
    except (SvgConversionError, OSError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
