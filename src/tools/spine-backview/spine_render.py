"""Spine 3.8 default skin, normal bone inheritance, region/mesh CPU renderer.
Coordinates passed to rasterize are Spine world pixels with Y flipped for Pillow.
"""

import json
import math
import re
from dataclasses import dataclass
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont


@dataclass
class Region:
    image: Image.Image  # upright, trimmed rectangle
    orig: tuple
    offset: tuple  # from lower left of original
    page: str
    rotation: int

    def box(self):
        w, h = self.image.size
        x, bottom = self.offset
        y = self.orig[1] - bottom - h
        return x, y, x + w, y + h

    def original(self):
        result = Image.new("RGBA", self.orig)
        result.paste(self.image, self.box()[:2])
        return result


def atlas_regions(path):
    sections = re.split(r"\n\s*\n", path.read_text(encoding="utf-8-sig").strip())
    regions = {}
    for section in sections:
        lines = iter(s.strip() for s in section.splitlines())
        page = next(lines)
        if page != Path(page).name or "/" in page or "\\" in page:
            raise ValueError(f"Invalid page name: {page}")
        with Image.open(path.parent / page) as im:
            image = im.convert("RGBA")
        fields = {}
        entries = {None: fields}
        for line in lines:
            if ":" in line:
                key, value = line.split(":", 1)
                fields[key] = value.strip()
            else:
                fields = {}
                entries[line] = fields
        header = entries.pop(None)
        if header.get("pma") == "true":
            image = Image.frombytes("RGBa", image.size, image.tobytes()).convert("RGBA")
        for name, fields in entries.items():
            pairs = {
                k: tuple(map(int, fields[k].split(",")))
                for k in ("xy", "size", "orig", "offset")
                if k in fields
            }
            x, y = pairs["xy"]
            w, h = pairs["size"]
            rotate = fields.get("rotate", "false")
            angle = {"true": 90, "false": 0}.get(rotate)
            if angle is None:
                angle = int(rotate)
            pw, ph = (h, w) if angle in (90, 270) else (w, h)
            if not (0 <= x <= image.width - pw and 0 <= y <= image.height - ph):
                raise ValueError(f"Atlas rectangle outside page: {name}")
            tile = image.crop((x, y, x + pw, y + ph))
            if angle:
                tile = tile.transpose(
                    {
                        90: Image.Transpose.ROTATE_270,
                        180: Image.Transpose.ROTATE_180,
                        270: Image.Transpose.ROTATE_90,
                    }[angle]
                )
            if name in regions:
                raise ValueError(f"Duplicate atlas region: {name}")
            regions[name] = Region(
                tile,
                pairs.get("orig", (w, h)),
                pairs.get("offset", (0, 0)),
                page,
                angle,
            )
    return regions


def decode_order(setup, offsets):
    # asset.rs walks setup indices, places moved slots, then backfills unused
    # destinations from the end with the remaining slots in setup order.
    result = [None] * len(setup)
    unchanged = []
    index = {slot: i for i, slot in enumerate(setup)}
    cursor = 0
    for entry in offsets:
        i = index.get(entry["slot"])
        if i is None:
            continue
        dest = i + entry.get("offset", 0)
        if i < cursor or not 0 <= dest < len(setup) or result[dest] is not None:
            raise ValueError(f"Invalid drawOrder offset: {entry}")
        unchanged.extend(setup[cursor:i])
        result[dest] = setup[i]
        cursor = i + 1
    unchanged.extend(setup[cursor:])
    for i in reversed(range(len(result))):
        if result[i] is None:
            result[i] = unchanged.pop()
    return result


def interval(keys, time):
    for i in reversed(range(len(keys))):
        if keys[i].get("time", 0) <= time:
            return i
    return -1


def curve_fraction(key, t):
    curve = key.get("curve", "linear")
    if curve == "linear":
        return t
    if curve == "stepped":
        return 0
    x1, y1, x2, y2 = (
        curve
        if isinstance(curve, list)
        else (curve, key.get("c2", 0), key.get("c3", 1), key.get("c4", 1))
    )
    px = py = 0
    for i in range(1, 11):
        u = i / 10
        a, b = 3 * (1 - u) ** 2 * u, 3 * (1 - u) * u * u
        x, y = a * x1 + b * x2 + u**3, a * y1 + b * y2 + u**3
        if x >= t:
            return py + (y - py) * (t - px) / max(x - px, 1e-12)
        px, py = x, y
    return 1


def sample(keys, time, values, angle=False):
    i = interval(keys, time)
    if i < 0:
        return None
    k = keys[i]
    start = np.array(values(k), dtype=float)
    if i + 1 == len(keys):
        return start
    end = keys[i + 1]
    elapsed = (time - k.get("time", 0)) / (end["time"] - k.get("time", 0))
    delta = np.array(values(end)) - start
    if angle:
        delta = (delta + 180) % 360 - 180
    return start + curve_fraction(k, elapsed) * delta


def color(text):
    return np.frombuffer(bytes.fromhex(text), np.uint8).astype(float) / 255


def affine(x, y, angle, sx=1, sy=1, shx=0, shy=0):
    a, b = math.radians(angle + shx), math.radians(angle + 90 + shy)
    return np.array(
        [
            [math.cos(a) * sx, math.cos(b) * sy, x],
            [math.sin(a) * sx, math.sin(b) * sy, y],
            [0, 0, 1],
        ]
    )


def transform(matrix, points):
    return points @ matrix[:2, :2].T + matrix[:2, 2]


def region_key(name, att):
    return att.get("path", att.get("name", name))


class Skeleton:
    def __init__(self, src):
        src = Path(src)
        self.file = src if src.is_file() else src / (src.name + ".json")
        self.data = json.loads(self.file.read_bytes())
        self.regions = atlas_regions(self.file.with_suffix(".atlas"))
        self.slots = {s["name"]: s for s in self.data["slots"]}
        self.order = list(self.slots)
        self.skin = next(
            s["attachments"] for s in self.data["skins"] if s["name"] == "default"
        )
        self.indices = {b["name"]: i for i, b in enumerate(self.data["bones"])}
        if any(self.data.get(k) for k in ("ik", "transform", "path")):
            raise ValueError("This renderer requires an unconstrained skeleton")
        self.textures = {}

    def world(self, timelines, time):
        world = []
        for bone in self.data["bones"]:
            if bone.get("transform", "normal") != "normal":
                raise ValueError("Unsupported inheritance: " + bone["name"])
            tracks = timelines.get(bone["name"], {})
            x, y = bone.get("x", 0), bone.get("y", 0)
            r = bone.get("rotation", 0)
            sx, sy = bone.get("scaleX", 1), bone.get("scaleY", 1)
            shx, shy = bone.get("shearX", 0), bone.get("shearY", 0)
            for typ, keys in tracks.items():
                default = int(typ == "scale")
                values = (
                    (lambda k: [k.get("angle", 0)])
                    if typ == "rotate"
                    else (lambda k, d=default: [k.get("x", d), k.get("y", d)])
                )
                v = sample(keys, time, values, typ == "rotate")
                if v is None:
                    continue
                if typ == "rotate":
                    r += v[0]
                elif typ == "translate":
                    x, y = x + v[0], y + v[1]
                elif typ == "scale":
                    sx, sy = sx * v[0], sy * v[1]
                elif typ == "shear":
                    shx, shy = shx + v[0], shy + v[1]
                else:
                    raise ValueError(f"Unsupported bone track {typ}")
            m = affine(x, y, r, sx, sy, shx, shy)
            world.append(
                world[self.indices[bone["parent"]]] @ m if "parent" in bone else m
            )
        return world

    def geometry(self, att, region, matrix, world):
        w, h = region.image.size
        if att.get("type", "region") == "region":
            aw, ah = att.get("width", region.orig[0]), att.get("height", region.orig[1])
            x, y = np.array(region.offset) / region.orig - 0.5
            dx, dy = np.array([w, h]) / region.orig
            points = np.array([[x, y], [x, y + dy], [x + dx, y + dy], [x + dx, y]]) * [
                aw,
                ah,
            ]
            m = affine(
                att.get("x", 0),
                att.get("y", 0),
                att.get("rotation", 0),
                att.get("scaleX", 1),
                att.get("scaleY", 1),
            )
            return (
                transform(matrix @ m, points),
                np.array([[0, h], [0, 0], [w, 0], [w, h]]),
                [(0, 1, 2), (0, 2, 3)],
            )
        if att["type"] != "mesh":
            raise ValueError("Unsupported attachment: " + att["type"])
        uv = np.array(att["uvs"]).reshape(-1, 2) * region.orig - region.box()[:2]
        raw = att["vertices"]
        if len(raw) == uv.size:
            points = transform(matrix, np.array(raw).reshape(-1, 2))
        else:
            cursor = 0
            points = np.zeros_like(uv)
            for p in points:
                count = raw[cursor]
                cursor += 1
                for _ in range(count):
                    bi, x, y, weight = raw[cursor : cursor + 4]
                    cursor += 4
                    p += (world[bi][:2] @ (x, y, 1)) * weight
            if cursor != len(raw):
                raise ValueError("Invalid weighted vertex count")
        return points, uv, np.array(att["triangles"]).reshape(-1, 3)

    def layers(self, anim_name, time, scale=1):
        anim = self.data["animations"][anim_name]
        if anim.get("deform"):
            raise ValueError(
                "FFD timelines are outside this renderer's supported subset"
            )
        world = self.world(anim.get("bones", {}), time)
        keys = anim.get("drawOrder", anim.get("draworder", []))
        idx = interval(keys, time)
        order = (
            decode_order(self.order, keys[idx].get("offsets", []))
            if idx >= 0
            else self.order
        )
        for slot_name in order:
            s = self.slots[slot_name]
            tracks = anim.get("slots", {}).get(slot_name, {})
            keys = tracks.get("attachment", [])
            idx = interval(keys, time)
            name = keys[idx].get("name") if idx >= 0 else s.get("attachment")
            if name is None:
                continue
            att = self.skin[slot_name][name]
            key = region_key(name, att)
            tint = sample(tracks.get("color", []), time, lambda k: color(k["color"]))
            if "twoColor" in tracks:
                if any(k["dark"] != "000000" for k in tracks["twoColor"]):
                    raise ValueError("Nonblack two-color tint unsupported")
                light = sample(tracks["twoColor"], time, lambda k: color(k["light"]))
                if light is not None:
                    tint = light
            if tint is None:
                tint = color(s.get("color", "ffffffff"))
            tint = tint * color(att.get("color", "ffffffff"))
            if tint[3] <= 0:
                continue
            region = self.regions[key]
            verts, uv, tris = self.geometry(
                att, region, world[self.indices[s["bone"]]], world
            )
            if key not in self.textures:
                texture = np.asarray(region.image).astype(np.float32) / 255
                texture[:, :, :3] *= texture[:, :, 3:4]
                self.textures[key] = texture
            xy, pixels = rasterize(
                verts * [scale, -scale], uv, tris, self.textures[key]
            )
            pixels *= [*(tint[:3] * tint[3]), tint[3]]
            yield slot_name, xy, pixels, s.get("blend", "normal")


def rasterize(points, uv, tris, texture):
    lower = np.floor(points.min(axis=0)).astype(int)
    pts = points - lower
    w, h = np.maximum(1, np.ceil(pts.max(axis=0)).astype(int))
    out = np.zeros((h, w, 4), np.float32)
    for tri in tris:
        ids = list(tri)
        a, b, c = pts[ids]
        ab, ac = b - a, c - a
        det = ab[0] * ac[1] - ab[1] * ac[0]
        if abs(det) < 1e-9:
            continue
        x0, y0 = np.floor(pts[ids].min(axis=0)).astype(int)
        x1, y1 = np.ceil(pts[ids].max(axis=0)).astype(int)
        yy, xx = np.mgrid[y0:y1, x0:x1]
        dx, dy = xx + 0.5 - a[0], yy + 0.5 - a[1]
        v, z = (dx * ac[1] - dy * ac[0]) / det, (ab[0] * dy - ab[1] * dx) / det
        inside = (v >= -1e-9) & (z >= -1e-9) & (v + z <= 1 + 1e-9)
        if not inside.any():
            continue
        u0, u1, u2 = uv[ids]
        tex = u0 + v[inside, None] * (u1 - u0) + z[inside, None] * (u2 - u0) - 0.5
        tx, ty = np.clip(tex, [0, 0], [texture.shape[1] - 1, texture.shape[0] - 1]).T
        ix, iy = tx.astype(int), ty.astype(int)
        jx, jy = (
            np.minimum(ix + 1, texture.shape[1] - 1),
            np.minimum(iy + 1, texture.shape[0] - 1),
        )
        fx, fy = (tx - ix)[:, None], (ty - iy)[:, None]
        out[yy[inside], xx[inside]] = (1 - fy) * (
            (1 - fx) * texture[iy, ix] + fx * texture[iy, jx]
        ) + fy * ((1 - fx) * texture[jy, ix] + fx * texture[jy, jx])
    return tuple(map(int, lower)), out


def compose(layers):
    if not layers:
        return Image.new("RGBA", (1, 1)), (0, 0)
    left = min(x for _, (x, y), _, _ in layers)
    top = min(y for _, (x, y), _, _ in layers)
    w = max(x + p.shape[1] for _, (x, y), p, _ in layers) - left
    h = max(y + p.shape[0] for _, (x, y), p, _ in layers) - top
    canvas = np.zeros((h, w, 4), np.float32)
    for _, (x, y), src, blend in layers:
        x, y = x - left, y - top
        dst = canvas[y : y + src.shape[0], x : x + src.shape[1]]
        if blend == "normal":
            dst[:] = src + dst * (1 - src[:, :, 3:4])
        elif blend == "additive":
            np.minimum(dst + src, 1, out=dst)
        else:
            raise ValueError("Unsupported blend: " + blend)
    alpha = canvas[:, :, 3:4]
    np.divide(canvas[:, :, :3], alpha, out=canvas[:, :, :3], where=alpha > 0)
    return Image.fromarray(np.clip(canvas * 255 + 0.5, 0, 255).astype(np.uint8)), (
        left,
        top,
    )


def font(size):
    for name in ("DejaVuSans.ttf", "arial.ttf"):
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            pass
    return ImageFont.load_default(size=size)


def frame_sheet(model, frames, path, columns=2):
    """One-to-one scale between panels, shared world origin for the sampled poses."""
    rendered = []
    for title, anim, time in frames:
        im, (x, y) = compose(list(model.layers(anim, time, scale=2)))
        box = im.getbbox()
        if box:
            rendered.append((title, im.crop(box), x + box[0], y + box[1]))
        else:
            rendered.append((title, Image.new("RGBA", (1, 1)), 0, 0))
    left = min(x for _, _, x, _ in rendered)
    top = min(y for _, _, _, y in rendered)
    w = max(235, max(x + im.width for _, im, x, _ in rendered) - left + 36)
    h = max(y + im.height for _, im, _, y in rendered) - top + 72
    sheet = Image.new(
        "RGB", (columns * w, math.ceil(len(frames) / columns) * h), "#253443"
    )
    draw = ImageDraw.Draw(sheet)
    for i, (title, im, x, y) in enumerate(rendered):
        xx, yy = i % columns * w, i // columns * h
        draw.rectangle((xx + 1, yy + 1, xx + w - 2, yy + h - 2), outline="#516476")
        draw.text((xx + 16, yy + 12), title, font=font(17), fill="white")
        sheet.paste(im, (xx + 18 + x - left, yy + 48 + y - top), im)
    sheet.save(path)
