# Writes storey.FCStd and linked_storey.FCStd in plain Python (no FreeCAD): the objects a FreeCAD
# BIM file holds for walls in a storey (`App::GeometryPython`, its members in `Group`), cut down
# to boxes. A storey or building stores all its members' shapes together as its own shape.
# storey: WallA (10 x 10 x 10 mm) and WallB (10 x 10 x 20 mm, 20 mm along x) in the folder Walls,
# that in the storey Ground, Ground in the building House, and Spare, a storey with a 10 x 10 x 5 mm shape and no members.
# linked_storey: the same walls in Ground with no folder, and a link that shows Ground again 50 mm along y.
# Run from this directory: `python make_storey_fcstd.py`.
import zipfile


def boxes(solids):
    """The BREP text of a compound of boxes, each (x, height), 10 x 10 mm in plan from y = 0."""
    curves, surfaces = [], []

    def uses(count, of):
        return "".join(f"{side}{count - i} 0 " for side, i in of) + "*"

    made = []
    for x, h in solids:
        corners = [(x + a, b, c) for c in (0, h) for a, b in ((0, 0), (10, 0), (10, 10), (0, 10))]
        first = len(made)
        for p in corners:
            made.append(("Ve\n1e-07\n%d %d %d\n0 0\n\n0101101\n" % p, []))
        # Edges: four below, four above, four up, each from its first corner to its second.
        ends = [(i, (i + 1) % 4) for i in range(4)] + [(4 + i, 4 + (i + 1) % 4) for i in range(4)] + [(i, i + 4) for i in range(4)]
        for a, b in ends:
            p, q = corners[a], corners[b]
            length = sum(abs(s - t) for s, t in zip(p, q))
            d = [(t - s) // length for s, t in zip(p, q)]
            curves.append("1 %d %d %d %d %d %d" % (*p, *d))
            text = f"Ed\n 1e-07 1 1 0\n1  {len(curves)} 0 0 {length}\n0\n\n0101000\n"
            made.append((text, [("+", first + a), ("-", first + b)]))
        edge = first + 8
        # Faces: each wire runs anticlockwise about the face's outward normal.
        faces = [
            ((x, 0, 0), (0, 0, -1), (1, 0, 0), [("-", 3), ("-", 2), ("-", 1), ("-", 0)]),
            ((x, 0, h), (0, 0, 1), (1, 0, 0), [("+", 4), ("+", 5), ("+", 6), ("+", 7)]),
        ]
        normals = [(0, -1, 0), (1, 0, 0), (0, 1, 0), (-1, 0, 0)]
        for i, n in enumerate(normals):
            faces.append((corners[i], n, (0, 0, 1), [("+", i), ("+", 8 + (i + 1) % 4), ("-", 4 + i), ("-", 8 + i)]))
        sides = []
        for at, n, u, loop in faces:
            v = (n[1] * u[2] - n[2] * u[1], n[2] * u[0] - n[0] * u[2], n[0] * u[1] - n[1] * u[0])
            surfaces.append("1 " + " ".join(str(c) for c in (*at, *n, *u, *v)))
            made.append(("Wi\n\n0101100\n", [(s, edge + e) for s, e in loop]))
            made.append((f"Fa\n0  1e-07 {len(surfaces)} 0\n\n0101000\n", [("+", len(made) - 1)]))
            sides.append(("+", len(made) - 1))
        made.append(("Sh\n\n0101100\n", sides))
        made.append(("So\n\n0100000\n", [("+", len(made) - 1)]))
    tops = [("+", i) for i, (text, _) in enumerate(made) if text.startswith("So")]
    made.append(("Co\n\n1100000\n", tops))
    shapes = [text + uses(len(made), of) for text, of in made]
    return "\n".join(
        ["", "CASCADE Topology V1, (c) Matra-Datavision", "Locations 0", "Curve2ds 0", f"Curves {len(curves)}", *curves]
        + ["Polygon3D 0", "PolygonOnTriangulations 0", f"Surfaces {len(surfaces)}", *surfaces]
        + ["Triangulations 0", "", f"TShapes {len(shapes)}", *shapes, "", "+1 0 ", ""]
    )


def prop(name, kind, value):
    return f'<Property name="{name}" type="{kind}">{value}</Property>'


def write(file, objects):
    """`objects`: (name, type, its boxes or None, its members or None, more properties)."""
    declared, data, entries = "", "", []
    for i, (name, kind, solids, members, more) in enumerate(objects, 1):
        props = [prop("Label", "App::PropertyString", f'<String value="{name}"/>'), *more]
        if solids:
            entries.append((f"{name}.Shape.brp", boxes(solids)))
            props.append(prop("Shape", "Part::PropertyPartShape", f'<Part file="{name}.Shape.brp"/>'))
        if members is not None:
            links = "".join(f'<Link value="{m}"/>' for m in members)
            props.append(prop("Group", "App::PropertyLinkList", f'<LinkList count="{len(members)}">{links}</LinkList>'))
        declared += f'<Object type="{kind}" name="{name}" id="{i}"/>\n'
        data += f'<Object name="{name}"><Properties Count="{len(props)}">\n' + "\n".join(props) + "\n</Properties></Object>\n"
    document = (
        "<?xml version='1.0' encoding='utf-8'?>\n"
        '<Document SchemaVersion="4" ProgramVersion="0.21" FileVersion="1">\n<Properties Count="0"></Properties>\n'
        f'<Objects Count="{len(objects)}">\n{declared}</Objects>\n<ObjectData Count="{len(objects)}">\n{data}</ObjectData>\n</Document>\n'
    )
    with zipfile.ZipFile(file, "w") as z:
        for name, text in [("Document.xml", document), *entries]:
            z.writestr(zipfile.ZipInfo(name), text, zipfile.ZIP_DEFLATED)


WALL, STOREY = "Part::Feature", "App::GeometryPython"
A, B = (0, 10), (20, 20)
walls = [("WallA", WALL, [A], None, []), ("WallB", WALL, [B], None, [])]
folder = ("Walls", "App::DocumentObjectGroup", None, ["WallA", "WallB"], [])
write("storey.FCStd", [*walls, folder, ("Ground", STOREY, [A, B], ["Walls"], []), ("House", STOREY, [A, B], ["Ground"], []), ("Spare", STOREY, [(60, 5)], [], [])])
link = [
    prop("LinkedObject", "App::PropertyXLink", '<XLink file="" stamp="" name="Ground"/>'),
    prop("LinkPlacement", "App::PropertyPlacement", '<PropertyPlacement Px="0" Py="50" Pz="0" Q0="0" Q1="0" Q2="0" Q3="1" A="0" Ox="0" Oy="0" Oz="1"/>'),
]
write("linked_storey.FCStd", [*walls, ("Ground", STOREY, [A, B], ["WallA", "WallB"], []), ("Link", "App::Link", None, None, link)])
