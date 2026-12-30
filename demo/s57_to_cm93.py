#!/usr/bin/env python3
"""Convert S-57 charts to CM93 files, for a demo chart that may be shared.

    python3 demo/s57_to_cm93.py <output directory> <chart.000>=<scale letter> ...

Needs GDAL's Python bindings. Covers the objects and attributes listed below,
which is most of what a chart shows; it is not a complete converter.
"""

import math
import re
import struct
import sys
from pathlib import Path

from osgeo import ogr

# CM93's number for each S-57 class that it has too.
CLASSES = {
    "ACHBRT": 3, "ACHARE": 4, "BCNLAT": 7, "BCNSPP": 9, "BRIDGE": 11, "BUISGL": 13,
    "BUAARE": 14, "BOYLAT": 18, "BOYSAW": 19, "BOYSPP": 20, "CBLOHD": 21, "CBLSUB": 22,
    "CBLARE": 23, "CTNARE": 29, "CHIMNY": 33, "CGUSTA": 34, "COALNE": 35, "DAMCON": 41,
    "DEPARE": 44, "DEPCNT": 45, "DMPGRD": 52, "FOGSIG": 67, "FORSTC": 68, "LAKARE": 79,
    "LNDARE": 81, "LNDELV": 82, "LNDRGN": 83, "LIGHTS": 86, "MORFAC": 96, "OBSTRN": 99,
    "PILPNT": 103, "PILBOP": 104, "PIPARE": 108, "PONTON": 109, "PRCARE": 110,
    "PYLONS": 112, "RDOSTA": 120, "RECTRC": 125, "RESARE": 128, "RIVERS": 129,
    "SEAARE": 136, "SBDARE": 138, "SLCONS": 139, "SLOTOP": 144, "SOUNDG": 147,
    "TOPMAR": 157, "TOWERS": 158, "TSSBND": 160, "TSSLPT": 162, "UWTROC": 168,
    "WATTUR": 171, "WEDKLP": 172, "WRECKS": 176, "_texto": 198, "_m_sor": 217,
}  # fmt: skip

# CM93's number and type for each attribute.
ATTRIBUTES = {
    "CATACH": (3, "aLIST"), "CATBUA": (5, "aBYTE"), "CATFOG": (17, "aBYTE"),
    "CATLAM": (24, "aBYTE"), "CATLIT": (25, "aBYTE"), "CATMOR": (29, "aBYTE"),
    "CATPIL": (34, "aBYTE"), "CATREA": (43, "aLIST"), "CATSLC": (46, "aBYTE"),
    "CATSPM": (51, "aBYTE"), "CATTOW": (52, "aBYTE"), "CATTSS": (53, "aBYTE"),
    "CATWRK": (57, "aBYTE"), "LITCHR": (58, "aBYTE"), "COLOUR": (59, "aLIST"),
    "COLMAR": (60, "aBYTE"), "COLPAT": (61, "aBYTE"), "CONDTN": (63, "aBYTE"),
    "CONVIS": (65, "aBYTE"), "DRVAL1": (66, "aFLOAT"), "DRVAL2": (67, "aFLOAT"),
    "EXPSOU": (69, "aBYTE"), "SIGGRP": (72, "aSTRING"), "HEIGHT": (73, "aFLOAT"),
    "OBJNAM": (80, "aSTRING"), "NATSUR": (82, "aLIST"), "ORIENT": (85, "aFLOAT"),
    "SIGPER": (86, "aWORD10"), "QUASOU": (92, "aBYTE"), "SECTR1": (100, "aWORD10"),
    "SECTR2": (101, "aWORD10"), "BCNSHP": (103, "aBYTE"), "BUISHP": (104, "aBYTE"),
    "BOYSHP": (105, "aBYTE"), "TOPSHP": (106, "aBYTE"), "TRAFIC": (112, "aBYTE"),
    "VALDCO": (113, "aFLOAT"), "VALNMR": (115, "aWORD10"), "VALSOU": (116, "aWORD10"),
    "VERCLR": (117, "aFLOAT"), "WATLEV": (124, "aBYTE"), "_texta": (139, "aCMPLX"),
}  # fmt: skip

# The colours of a navigational mark are one code in CM93.
COLMAR = {
    "4": 1, "2": 2, "3": 3, "6": 4, "1": 5, "11": 6, "2,6": 7, "2,6,2": 8, "6,2": 9,
    "6,2,6": 10, "3,1": 11, "4,3,4": 12, "3,4,3": 13, "2,3,2": 14, "6,3,6": 15,
    "4,3": 16, "3,4": 17, "4,1": 18,
}  # fmt: skip

# Areas whose name CM93 charts as a separate text.
NAMED_BY_TEXT = {"BUAARE", "SEAARE", "LNDRGN", "LNDARE"}

RADIUS = 6378388.0
POINT, LINE, AREA, SOUNDINGS = 1, 2, 4, 8


def mercator(lon, lat):
    y = math.log(math.tan(math.pi / 4 + math.radians(lat) / 2))
    return RADIUS * math.radians(lon), RADIUS * y


def codes(value):
    """The numbers of a list attribute, which GDAL gives as text or as a list."""
    parts = value if isinstance(value, list) else str(value).split(",")
    return [int(p) for p in parts if str(p).strip()]


def encode(name, value):
    number, kind = ATTRIBUTES[name]
    if kind == "aBYTE":
        data = bytes([codes(value)[0]])
    elif kind == "aFLOAT":
        data = struct.pack("<f", float(value))
    elif kind == "aWORD10":
        data = struct.pack("<H", max(0, round(float(value) * 10)))
    elif kind == "aLIST":
        data = bytes([len(codes(value)), *codes(value)])
    else:
        # Three bytes of layout come before a chart text.
        data = bytes(3 if kind == "aCMPLX" else 0) + str(value).encode("ascii", "ignore") + b"\0"
    return bytes([number]) + data


class Cell:
    def __init__(self, west, south, east, north):
        self.degrees = west, south, east, north
        self.metres = *mercator(west, south), *mercator(east, north)
        self.lines, self.points, self.soundings, self.features = [], [], [], []
        self.attribute_bytes = 0

    def grid(self, point):
        """A place on the cell's 16-bit grid."""
        x, y = mercator(point[0], point[1])
        west, south, east, north = self.metres
        scaled = (x - west) / (east - west), (y - south) / (north - south)
        return tuple(min(65535, max(0, round(v * 65535))) for v in scaled)

    def line(self, points):
        """Store a line or ring; None if it is too small for the grid."""
        line = []
        for point in map(self.grid, points):
            if not line or line[-1] != point:
                line.append(point)
        if len(line) < 2 or (line[0] == line[-1] and len(line) < 4):
            return None
        self.lines.append(line)
        return len(self.lines) - 1

    def add(self, name, geometry, refs, attributes):
        data = b"".join(encode(k, v) for k, v in attributes.items())
        # The declared length counts four bytes that are not there.
        head = struct.pack("<BBH", CLASSES[name], geometry | 0x80, len(refs) + 5 + len(data))
        self.features.append(head + refs + bytes([len(attributes)]) + data)
        self.attribute_bytes += len(data)

    def add_shape(self, name, shape, attributes):
        kind = shape.GetGeometryName()
        if kind == "POINT":
            self.points.append(self.grid(shape.GetPoint_2D()))
            self.add(name, POINT, struct.pack("<H", len(self.points) - 1), attributes)
        elif kind in ("LINESTRING", "POLYGON"):
            # An area is its outline, then the rings cut out of it.
            rings = [shape] if kind == "LINESTRING" else list(shape)
            stored = [self.line(ring.GetPoints()) for ring in rings]
            if stored[0] is None:
                return
            stored = [s for s in stored if s is not None]
            refs = struct.pack(f"<H{len(stored)}H", len(stored), *stored)
            self.add(name, LINE if kind == "LINESTRING" else AREA, refs, attributes)
        else:
            for part in shape:
                self.add_shape(name, part, attributes)

    def to_bytes(self):
        if self.soundings:
            self.add("SOUNDG", SOUNDINGS, struct.pack("<H", 0), {})
        geometry = b"".join(
            struct.pack("<H", len(line)) + b"".join(struct.pack("<HH", *p) for p in line)
            for line in self.lines
        )
        if self.soundings:
            geometry += struct.pack("<H", len(self.soundings))
            geometry += b"".join(struct.pack("<HHH", *s) for s in self.soundings)
        geometry += b"".join(struct.pack("<HH", *p) for p in self.points)
        features = b"".join(self.features)
        # Counts that cm93-charts-server does not read are left at zero.
        header = struct.pack(
            "<8dHi8xHi4xH4xH24xi4x",
            *self.degrees,
            *self.metres,
            len(self.lines),
            sum(map(len, self.lines)),
            bool(self.soundings),
            len(self.soundings),
            len(self.points),
            len(self.features),
            self.attribute_bytes,
        )
        sizes = struct.pack("<Hii", 10 + len(header), len(geometry), len(features))
        return sizes + header + geometry + features


def convert(path):
    source = ogr.Open(str(path))
    cell = Cell(*(source.GetLayerByName("M_COVR").GetExtent()[i] for i in (0, 2, 1, 3)))
    texts = set()
    for layer in source:
        for feature in layer:
            name, shape = layer.GetName(), feature.GetGeometryRef()
            values = {k: v for k, v in feature.items().items() if v not in (None, "", [])}
            if name == "LNDMRK":
                # CM93 has a class for each kind of landmark; keep two of them.
                kind = codes(values.get("CATLMK", "0"))[0]
                name = {3: "CHIMNY", 17: "TOWERS"}.get(kind)
            if name == "M_COVR" and codes(values["CATCOV"]) == [1]:
                # Where the chart has data, which the conversion to S-101 needs.
                name, values = "_m_sor", {}
            if name not in CLASSES or shape is None:
                continue
            if name == "SOUNDG":
                for place in shape:
                    depth = max(0, round(place.GetZ() * 10))
                    cell.soundings.append((*cell.grid(place.GetPoint_2D()), depth))
                continue

            attributes = {k: v for k, v in values.items() if k in ATTRIBUTES}
            if name.startswith(("BOY", "BCN", "TOPMAR")) and "COLOUR" in attributes:
                colours = ",".join(map(str, codes(attributes.pop("COLOUR"))))
                if colours in COLMAR:
                    attributes["COLMAR"] = COLMAR[colours]
            if name.startswith(("BOY", "BCN")) and "OBJNAM" in attributes:
                # "Narragansett Bay Lighted Buoy 11": CM93 has the "11" only.
                number = re.search(r"(?:Buoy|Beacon|Daybeacon|Light) (\w{1,4})$", values["OBJNAM"])
                if number:
                    attributes["OBJNAM"] = number[1]
            cell.add_shape(name, shape, attributes)

            text = values.get("OBJNAM")
            if name in NAMED_BY_TEXT and text and text not in texts:
                texts.add(text)
                cell.add_shape("_texto", shape.PointOnSurface(), {"_texta": text})
    return cell.to_bytes()


def obfuscation_table():
    """CM93 files are stored with every byte replaced through a table."""
    rust = Path(__file__).parent.parent / "crates/cm93-decode/src/xor.rs"
    table = rust.read_text().split("const TABLE0")[1].split("= [")[1].split("]")[0]
    return bytes(int(v, 16) ^ 8 for v in re.findall(r"0x\w\w", table))


def main():
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    ogr.UseExceptions()
    target = Path(sys.argv[1])
    rows = "".join(f"{name}|{number}|\n" for name, number in CLASSES.items())
    (target / "CM93OBJ.DIC").write_text(rows)
    rows = "".join(f"{name}|{n}|{kind}\n" for name, (n, kind) in ATTRIBUTES.items())
    (target / "CM93ATTR.DIC").write_text(rows)
    table = obfuscation_table()
    for argument in sys.argv[2:]:
        chart, _, scale = argument.rpartition("=")
        out = target / f"{Path(chart).stem}.{scale}"
        out.write_bytes(convert(chart).translate(table))
        print(out)


main()
