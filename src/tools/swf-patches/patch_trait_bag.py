"""Extend Petcard2Package's original grid, keeping its filters and item handlers."""
import argparse
from copy import deepcopy
from pathlib import Path
import struct
import xml.etree.ElementTree as ET

from observe_skin_motion import iter_tags, unpack_swf
from roundtrip import jpexs


COLUMNS, ROWS = 10, 6
SCALE = 0.94
MAIN = "mmo.pet.petcard2package.Petcard2Package"


def layout(root):
    tags = root.find("tags")
    symbols, = tags.findall("item[@type='SymbolClassTag']")
    ids = {name.text: key.text for key, name in zip(symbols.find("tags"), symbols.find("names"))}
    sprites = {tag.get("spriteId"): tag.find("subTags") for tag in tags if tag.get("type") == "DefineSpriteTag"}
    panel = sprites[ids[MAIN]]
    controls = {obj.get("name"): obj for obj in panel if obj.get("name")}
    grid_id = controls["ct"].get("characterId")
    grid = sprites[grid_id]
    slots = list(grid)[:-1]
    if ([slot.get("name") for slot in slots] != [f"s{i}" for i in range(12)]
            or grid[-1].get("type") != "ShowFrameTag" or len({s.get("characterId") for s in slots}) != 1):
        raise ValueError("Unexpected original trait bag slots")
    for i, slot in enumerate(slots):
        pos = slot.find("matrix")
        if (int(pos.get("translateX")), int(pos.get("translateY"))) != (1307 + i % 4 * 1284, 2539 + i // 4 * 1350):
            raise ValueError("Trait bag slot spacing changed")

    # The original slot origins are bottom-centred. Scale their parent so icons,
    # names, click targets and menus inherit exactly the same transform.
    dx = round((COLUMNS * SCALE - 4) * 1284)
    dy = round((ROWS * SCALE - 3) * 1350)
    for slot in slots:
        grid.remove(slot)
    for i in range(COLUMNS * ROWS):
        slot = deepcopy(slots[0])
        slot.attrib.update(name=f"s{i}", depth=str(i + 1))
        slot.find("matrix").attrib.update(translateX=str(1307 + (i % COLUMNS) * 1284),
                                          translateY=str(2539 + (i // COLUMNS) * 1350))
        grid.insert(i, slot)

    frame, inset, title = [obj for obj in panel if obj.find("matrix") is not None and not obj.get("name")]
    for obj, width, height in ((frame, 6499, 6499), (inset, 5400, 4659)):
        obj.find("matrix").attrib.update(hasScale="true", scaleX=str(1 + dx / width), scaleY=str(1 + dy / height))
    # Keep the top-left corner of the first cell fixed when scaling the container.
    controls["ct"].find("matrix").attrib.update(hasScale="true", scaleX=str(SCALE), scaleY=str(SCALE),
                                                translateX=str(round(630 * (1 - SCALE))),
                                                translateY=str(round(1478 * (1 - SCALE))))
    for obj in [title, *(o for o in controls.values() if o is not controls["ct"])]:
        matrix = obj.find("matrix")
        name = obj.get("name")
        matrix.set("translateX", str(int(matrix.get("translateX")) + (dx if name == "btnclose" else dx // 2)))
        if name in ("btnDec", "btnAdd", "txtValue"):
            matrix.set("translateY", str(int(matrix.get("translateY")) + dy))

    # The blue page counter backing and the title share one vector shape.
    shape, = [tag for tag in tags if tag.get("shapeId") == title.get("characterId")]
    footer, = shape.findall(".//item[@stateMoveTo='true'][@moveDeltaY='5596']")
    footer.set("moveDeltaY", str(5596 + dy))
    for bounds in (shape.find("shapeBounds"), shape.find("edgeBounds")):
        bounds.set("Ymax", str(int(bounds.get("Ymax")) + dy))

    abc, = root.findall(".//abc")
    strings = abc.find("constants/constant_string")
    names = abc.find("constants/constant_multiname")

    def name_of(obj):
        return strings[int(names[int(obj.get("name_index"))].get("name_index"))].text

    index, = [i for i, cls in enumerate(abc.find("instance_info")) if name_of(cls) == "Petcard2Package"]
    cls = abc.find("class_info")[index]
    field, = [t for t in cls.find("static_traits/traits") if name_of(t) == "perPage"]
    ints = abc.find("constants/constant_int")
    if field.get("value_kind") != "3" or ints[int(field.get("value_index"))].text != "12":
        raise ValueError("Unexpected perPage constant")
    field.set("value_index", str(len(ints)))
    ET.SubElement(ints, "item").text = str(COLUMNS * ROWS)
    # The class initializer explicitly writes perPage again with pushbyte 12.
    init, = [b for b in abc.find("bodies") if b.get("method_info") == cls.get("cinit_index")]
    code = bytes.fromhex(init.get("codeBytes"))
    key = int(field.get("name_index"))
    qname = bytes([key]) if key < 128 else bytes([128 | (key & 127), key >> 7])
    if code != b"\xd0\x30\x5e" + qname + b"\x24\x0c\x68" + qname + b"\x47":
        raise ValueError("Unexpected perPage initializer")
    code = bytearray(code)
    code[4 + len(qname)] = COLUMNS * ROWS
    init.set("codeBytes", code.hex())
    return {int(ids[MAIN]), int(grid_id), int(title.get("characterId"))}


def build(source, work):
    work.mkdir(parents=True)
    original = source.read_bytes()
    body = unpack_swf(original)
    xml = work / "bag.xml"
    jpexs(work, "export", "-swf2xml", source, xml)
    tree = ET.parse(xml)
    changed = layout(tree.getroot())
    tree.write(work / "grid.xml", encoding="utf-8", xml_declaration=True)
    jpexs(work, "import", "-xml2swf", work / "grid.xml", work / "grid.swf")
    rebuilt = unpack_swf((work / "grid.swf").read_bytes())
    # Keep all unrelated tags, including fonts and buttons, byte-for-byte.
    out = bytearray(body)
    count = 0
    for old, new in reversed(list(zip(iter_tags(body), iter_tags(rebuilt), strict=True))):
        kind, pos, data, raw = old
        if kind != new[0] or (kind in (39, 83) and data[:2] != new[2][:2]):
            raise ValueError("FFDec changed tag order")
        if kind == 82 or (kind in (39, 83) and int.from_bytes(data[:2], "little") in changed):
            out[pos:pos + len(raw)] = new[3]
            count += 1
    if count != 4:
        raise ValueError("Expected two sprites, one shape and one ABC")
    (work / "trait-bag.fws.swf").write_bytes(b"FWS" + original[3:4] + struct.pack("<I", len(out) + 8) + out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--weekly-source", type=Path, required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    args = parser.parse_args()
    build(args.weekly_source.resolve(strict=True), args.output_dir.resolve())
