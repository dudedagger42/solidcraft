# Writes two files from block.FCStd (a 10 x 20 x 30 mm box called "Block"), each with objects of one
# 10 mm line clear of the box, from x = 50 to 60.
#
# outline_block.FCStd, the lines being Part::Feature (no history is rebuilt from it):
# - "Line", labelled "Outline": shown, the one an import names as left out;
# - "Line001": hidden itself (GuiDocument.xml);
# - "Line002": shown, in the hidden App::Part "Part";
# - "Line003": shown, in the shown App::Part "Part002", which the hidden "Part001" holds;
# - "Sketch": a shown sketch that stores its shape, which is no loose object.
#
# draft_block.FCStd, the lines being Draft objects, which are no features, so that the history is
# rebuilt past them:
# - "Line", labelled "Outline";
# - "Wire003", which has no label and is named by its name;
# - "Sketch", which the history brings in.
#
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


def shape(name, kind, label, y, shown=True):
    return {"name": name, "type": kind, "label": label, "y": y, "shown": shown}


def part(name, members, shown):
    return {"name": name, "type": "App::Part", "label": name, "members": members, "shown": shown}


OUTLINE = [
    shape("Line", "Part::Feature", "Outline", 0),
    shape("Line001", "Part::Feature", "Hidden line", 5, shown=False),
    shape("Line002", "Part::Feature", "In hidden part", 15),
    shape("Line003", "Part::Feature", "In part in hidden part", 20),
    shape("Sketch", "Sketcher::SketchObject", "Profile", 10),
    part("Part", ["Line002"], shown=False),
    part("Part001", ["Part002"], shown=False),
    part("Part002", ["Line003"], shown=True),
]

DRAFT = [
    shape("Line", "Part::Part2DObjectPython", "Outline", 0),
    shape("Wire003", "Part::Part2DObjectPython", None, 5),
    shape("Sketch", "Sketcher::SketchObject", "Profile", 10),
]


def flag(shown):
    return "true" if shown else "false"


def prop(name, kind, value):
    return f"""                <Property name="{name}" type="{kind}">
                    {value}
                </Property>
"""


def data(o):
    properties = []
    if o["label"] is not None:
        properties.append(prop("Label", "App::PropertyString", f'<String value="{o["label"]}"/>'))
    if "members" in o:
        links = "".join(f'<Link value="{m}"/>' for m in o["members"])
        properties.append(prop("Group", "App::PropertyLinkList", f'<LinkList count="{len(o["members"])}">{links}</LinkList>'))
    else:
        properties.append(prop("Shape", "Part::PropertyPartShape", f'<Part file="{o["name"]}.Shape.brp"/>'))
    properties.append(prop("Visibility", "App::PropertyBool", f'<Bool value="{flag(o["shown"])}"/>'))
    return (
        f'        <Object name="{o["name"]}">\n'
        f'            <Properties Count="{len(properties)}" TransientCount="0">\n'
        + "".join(properties)
        + "            </Properties>\n        </Object>\n"
    )


def view(name, shown):
    return f"""        <ViewProvider name="{name}" expanded="0">
            <Properties Count="1" TransientCount="0">
                <Property name="Visibility" type="App::PropertyBool" status="1">
                    <Bool value="{flag(shown)}"/>
                </Property>
            </Properties>
        </ViewProvider>
"""


def deps(o):
    members = o.get("members", [])
    open_tag = f'<ObjectDeps Name="{o["name"]}" Count="{len(members)}"'
    if not members:
        return f"\n        {open_tag}/>"
    return f"\n        {open_tag}>" + "".join(f'<Dep Name="{m}"/>' for m in members) + "</ObjectDeps>"


def put(text, old, new):
    assert text.count(old) == 1, old
    return text.replace(old, new)


def add(out, name, data):
    # A fixed date, so the same script writes the same file.
    info = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
    info.compress_type = zipfile.ZIP_DEFLATED
    out.writestr(info, data)


def write(file, objects):
    with zipfile.ZipFile("block.FCStd") as block:
        document = block.read("Document.xml").decode("utf-8")
        box = block.read("Block.Shape.brp")
    count = 1 + len(objects)
    document = put(document, '<Objects Count="1"', f'<Objects Count="{count}"')
    document = put(
        document,
        '<ObjectDeps Name="Block" Count="0"/>',
        '<ObjectDeps Name="Block" Count="0"/>' + "".join(deps(o) for o in objects),
    )
    document = put(
        document,
        'name="Block" id="3262" />',
        'name="Block" id="3262" />'
        + "".join(f'\n        <Object type="{o["type"]}" name="{o["name"]}" id="{3263 + i}" />' for i, o in enumerate(objects)),
    )
    document = put(document, '<ObjectData Count="1">', f'<ObjectData Count="{count}">')
    document = put(document, "    </ObjectData>", "".join(data(o) for o in objects) + "    </ObjectData>")
    window = (
        "<?xml version='1.0' encoding='utf-8'?>\n<Document SchemaVersion=\"1\">\n"
        f'    <ViewProviderData Count="{count}">\n'
        + view("Block", True)
        + "".join(view(o["name"], o["shown"]) for o in objects)
        + "    </ViewProviderData>\n</Document>\n"
    )
    with zipfile.ZipFile(file, "w") as out:
        add(out, "Document.xml", document.encode("utf-8"))
        add(out, "Block.Shape.brp", box)
        for o in objects:
            if "y" in o:
                add(out, f"{o['name']}.Shape.brp", line(o["y"]).encode("ascii"))
        add(out, "GuiDocument.xml", window.encode("utf-8"))


write("outline_block.FCStd", OUTLINE)
write("draft_block.FCStd", DRAFT)
