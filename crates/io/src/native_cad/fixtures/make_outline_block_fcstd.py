# Writes outline_block.FCStd: block.FCStd (a 10 x 20 x 30 mm box called "Block") with three objects
# of one 10 mm line each beside it, clear of the box, from x = 50 to 60:
# - "Line", labelled "Outline": a shown Part::Feature, the one an import names as left out;
# - "Line001", labelled "Hidden line": a Part::Feature the window hides (GuiDocument.xml);
# - "Sketch", labelled "Profile": a shown sketch that stores its shape, which is no loose object.
# Plain Python, no FreeCAD, from this directory: `python make_outline_block_fcstd.py`.
import zipfile

# A line as FreeCAD's B-rep text: two vertices (the far one first) and the edge between them.
VERTEX = "Ve\n1.0000000000000000e-07\n{} {} 0\n0 0\n\n0101101\n*\n"


def line(y):
    return (
        "\nCASCADE Topology V1, (c) Matra-Datavision\nLocations 0\nCurve2ds 0\nCurves 1\n"
        f"1 50 {y} 0 1 0 0 \n"
        "Polygon3D 0\nPolygonOnTriangulations 0\nSurfaces 0\nTriangulations 0\n\nTShapes 3\n"
        + VERTEX.format(60, y)
        + VERTEX.format(50, y)
        + "Ed\n 1.0000000000000000e-07 1 1 0\n1  1 0 0 10\n0\n\n0101000\n-3 0 +2 0 *\n\n+1 0 "
    )


# (name, type, label, the line's y, shown)
OBJECTS = [
    ("Line", "Part::Feature", "Outline", 0, True),
    ("Line001", "Part::Feature", "Hidden line", 5, False),
    ("Sketch", "Sketcher::SketchObject", "Profile", 10, True),
]


def flag(shown):
    return "true" if shown else "false"


def data(name, label, shown):
    return f"""        <Object name="{name}">
            <Properties Count="3" TransientCount="0">
                <Property name="Label" type="App::PropertyString">
                    <String value="{label}"/>
                </Property>
                <Property name="Shape" type="Part::PropertyPartShape">
                    <Part file="{name}.Shape.brp"/>
                </Property>
                <Property name="Visibility" type="App::PropertyBool">
                    <Bool value="{flag(shown)}"/>
                </Property>
            </Properties>
        </Object>
"""


def view(name, shown):
    return f"""        <ViewProvider name="{name}" expanded="0">
            <Properties Count="1" TransientCount="0">
                <Property name="Visibility" type="App::PropertyBool" status="1">
                    <Bool value="{flag(shown)}"/>
                </Property>
            </Properties>
        </ViewProvider>
"""


def put(text, old, new):
    assert text.count(old) == 1, old
    return text.replace(old, new)


def add(out, name, data):
    # A fixed date, so the same script writes the same file.
    info = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
    info.compress_type = zipfile.ZIP_DEFLATED
    out.writestr(info, data)


with zipfile.ZipFile("block.FCStd") as block:
    document = block.read("Document.xml").decode("utf-8")
    shape = block.read("Block.Shape.brp")

count = 1 + len(OBJECTS)
document = put(document, '<Objects Count="1"', f'<Objects Count="{count}"')
document = put(
    document,
    '<ObjectDeps Name="Block" Count="0"/>',
    '<ObjectDeps Name="Block" Count="0"/>'
    + "".join(f'\n        <ObjectDeps Name="{n}" Count="0"/>' for n, *_ in OBJECTS),
)
document = put(
    document,
    'name="Block" id="3262" />',
    'name="Block" id="3262" />'
    + "".join(f'\n        <Object type="{t}" name="{n}" id="{3263 + i}" />' for i, (n, t, *_) in enumerate(OBJECTS)),
)
document = put(document, '<ObjectData Count="1">', f'<ObjectData Count="{count}">')
added = "".join(data(n, label, shown) for n, _, label, _, shown in OBJECTS)
document = put(document, "    </ObjectData>", added + "    </ObjectData>")

shown_of = [("Block", True)] + [(n, shown) for n, *_, shown in OBJECTS]
window = (
    "<?xml version='1.0' encoding='utf-8'?>\n<Document SchemaVersion=\"1\">\n"
    f'    <ViewProviderData Count="{count}">\n'
    + "".join(view(n, shown) for n, shown in shown_of)
    + "    </ViewProviderData>\n</Document>\n"
)

with zipfile.ZipFile("outline_block.FCStd", "w") as out:
    add(out, "Document.xml", document.encode("utf-8"))
    add(out, "Block.Shape.brp", shape)
    for name, _, _, y, _ in OBJECTS:
        add(out, f"{name}.Shape.brp", line(y).encode("ascii"))
    add(out, "GuiDocument.xml", window.encode("utf-8"))
