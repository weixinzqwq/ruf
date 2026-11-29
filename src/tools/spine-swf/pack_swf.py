"""Pack rendered Spine frames into the Flash model shard format."""

import argparse
from io import BytesIO
import json
import lzma
import math
from pathlib import Path
import struct
import zlib

from PIL import Image


MAX_SWF_SIZE = 128 * 1024 * 1024


def read_movie(path):
    """Return the SWF version, packed RECT, fixed-point frame rate and tags."""
    with Path(path).open("rb") as source:
        data = source.read(MAX_SWF_SIZE + 1)
    if not 8 <= len(data) <= MAX_SWF_SIZE:
        raise ValueError(f"Invalid SWF file size: {path}")
    signature = data[:3]
    size, = struct.unpack_from("<I", data, 4)
    if not 16 <= size <= MAX_SWF_SIZE:
        raise ValueError(f"Invalid SWF declared length: {path}")
    if signature == b"FWS":
        body = data[8:]
    elif signature == b"CWS":
        decoder = zlib.decompressobj()
        body = decoder.decompress(data[8:], size + 1)
        if not decoder.eof or decoder.unused_data:
            raise ValueError(f"Invalid zlib SWF stream: {path}")
    elif signature == b"ZWS" and len(data) >= 17:
        compressed_length, props, dictionary = struct.unpack_from("<IBI", data, 8)
        if (compressed_length != len(data) - 17 or props >= 225
                or not 4096 <= dictionary <= MAX_SWF_SIZE):
            raise ValueError(f"Invalid LZMA SWF header: {path}")
        filters = [{"id": lzma.FILTER_LZMA1, "lc": props % 9, "lp": props // 9 % 5,
                    "pb": props // 45, "dict_size": dictionary}]
        decoder = lzma.LZMADecompressor(format=lzma.FORMAT_RAW, filters=filters)
        body = decoder.decompress(data[17:], max_length=size + 1)
        if decoder.unused_data:
            raise ValueError(f"Trailing LZMA SWF data: {path}")
    else:
        raise ValueError(f"Invalid SWF signature: {path}")
    if len(body) + 8 != size or not body:
        raise ValueError(f"SWF length mismatch: {path}")

    rect_end = (5 + 4 * (body[0] >> 3) + 7) // 8
    rate, _ = struct.unpack_from("<HH", body, rect_end)
    pos = rect_end + 4
    tags = []
    while pos < len(body):
        kind, length = divmod(struct.unpack_from("<H", body, pos)[0], 64)
        pos += 2
        if length == 63:
            length, = struct.unpack_from("<I", body, pos)
            pos += 4
        end = pos + length
        if end > len(body):
            raise ValueError(f"Truncated SWF tag: {path}")
        tags.append((kind, body[pos:end]))
        pos = end
        if kind == 0:
            break
    if pos != len(body) or not tags or tags[-1] != (0, b""):
        raise ValueError(f"Invalid SWF End tag: {path}")
    return data[3], body[:rect_end], rate, tags


def symbol_classes(tags):
    symbols = {}
    for kind, payload in tags:
        if kind != 76:
            continue
        count, = struct.unpack_from("<H", payload)
        pos = 2
        for _ in range(count):
            character, = struct.unpack_from("<H", payload, pos)
            end = payload.index(0, pos + 2)
            if character in symbols:
                raise ValueError("Duplicate SymbolClass character ID")
            symbols[character] = payload[pos + 2:end].decode("utf-8")
            pos = end + 1
        if pos != len(payload):
            raise ValueError("Malformed SymbolClass tag")
    return symbols


def u30(value):
    if not 0 <= value < 1 << 30:
        raise ValueError("Value outside ABC u30 range")
    result = bytearray()
    while value >= 128:
        result.append((value & 127) | 128)
        value >>= 7
    result.append(value)
    return bytes(result)


def uints(*values):
    return b"".join(map(u30, values))


class ClassPool:
    """Constant pools for public, package-qualified AVM2 names."""

    def __init__(self):
        self.strings = {"": 0}
        self.namespaces = {}
        self.names = {}

    def name(self, qualified):
        package, _, name = qualified.rpartition(".")
        namespace_text = self.strings.setdefault(package, len(self.strings))
        name_text = self.strings.setdefault(name, len(self.strings))
        namespace = self.namespaces.setdefault(namespace_text, len(self.namespaces) + 1)
        key = (namespace, name_text)
        return self.names.setdefault(key, len(self.names) + 1)

    def encode(self):
        result = bytearray(uints(2, 0, 1, 1, len(self.strings)))  # int zero, no uint or double
        for string in list(self.strings)[1:]:
            data = string.encode("utf-8")
            result += u30(len(data)) + data
        result += u30(len(self.namespaces) + 1)
        for package in self.namespaces:
            result += b"\x16" + u30(package)  # PackageNamespace
        result += uints(1, len(self.names) + 1)  # no namespace sets
        for namespace, name in self.names:
            result += b"\x07" + uints(namespace, name)  # QName
        return bytes(result)


def instruction(opcode, operand):
    return bytes([opcode]) + u30(operand)


def method_body(method, stack, locals_count, outer_scope, scope, code):
    return (uints(method, stack, locals_count, outer_scope, scope, len(code)) + code
            + uints(0, 0))  # no exception handlers or traits


def class_abc(bitmap_names, config=None):
    """Build lazy scripts for BitmapData subclasses and the optional config pair."""
    pool = ClassPool()
    bitmap_base = ("Object", "flash.display.BitmapData")
    class_specs = [(name, bitmap_base, True, None) for name in bitmap_names]
    if config is not None:
        asset = config + "_MovieConfig"
        class_specs.extend([
            (asset, ("Object", "flash.utils.ByteArray", "mx.core.ByteArrayAsset"), False, None),
            (config, ("Object", "flash.events.EventDispatcher", "flash.display.DisplayObject",
                      "flash.display.InteractiveObject", "flash.display.DisplayObjectContainer",
                      "flash.display.Sprite", "flash.display.MovieClip"), False, asset),
        ])

    methods, instances, classes, scripts, bodies = [], [], [], [], []
    for index, (name, bases, bitmap, asset) in enumerate(class_specs):
        name_id = pool.name(name)
        base_ids = [pool.name(base) for base in bases]
        scope = len(base_ids) + 1  # script scope and all base scopes captured by newclass
        initializer = 3 * index
        constructor = initializer + 1
        script = initializer + 2

        methods.append(uints(0, 0, 0, 0))  # cinit
        if bitmap:
            int_type = pool.name("int")
            # HAS_OPTIONAL, two int parameters, both defaulting to integer constant zero.
            methods.append(uints(2, 0, int_type, int_type, 0, 8, 2, 1, 3, 1, 3))
        else:
            methods.append(uints(0, 0, 0, 0))
        methods.append(uints(0, 0, 0, 0))  # script init

        # A dynamic class with no interfaces. 6044's config movies expose MovieConfig
        # on the instantiated clip, as the official MovieConfig consumers expect.
        instance = uints(name_id, base_ids[-1], 0, 0, constructor)
        initialize_config = b""
        if asset is not None:
            movie_config = pool.name("MovieConfig")
            instance += uints(1, movie_config, 0, 0, pool.name("Class"), 0)
            initialize_config = (b"\xd0" + instruction(0x60, pool.name(asset))
                                 + instruction(0x68, movie_config))
        else:
            instance += u30(0)
        instances.append(instance)
        classes.append(uints(initializer, 0))
        bodies.append(method_body(initializer, 0, 1, scope, scope, b"\x47"))

        construct_super = b"\xd0\x30\xd0"  # getlocal0; pushscope; getlocal0
        construct_super += b"\xd1\xd2\x49\x02" if bitmap else b"\x49\x00"
        stack = 3 if bitmap else 2 if asset is not None else 1
        bodies.append(method_body(constructor, stack, 3 if bitmap else 1, scope,
                                  scope + 1, construct_super + initialize_config + b"\x47"))

        scripts.append(uints(script, 1, name_id, 4, 0, index))  # Class trait
        init_script = bytearray(b"\xd0\x30\x65\x00")  # scope and target global
        for base in base_ids:
            init_script += instruction(0x60, base) + b"\x30"  # getlex; pushscope
        init_script += instruction(0x60, base_ids[-1]) + instruction(0x58, index)
        init_script += b"\x1d" * len(base_ids)  # popscope
        init_script += instruction(0x68, name_id) + b"\x47"  # initproperty; returnvoid
        bodies.append(method_body(script, 2, 1, 0, scope, init_script))

    return (struct.pack("<HH", 16, 46) + pool.encode() + u30(len(methods)) + b"".join(methods)
            + uints(0, len(instances)) + b"".join(instances) + b"".join(classes)
            + u30(len(scripts)) + b"".join(scripts) + u30(len(bodies)) + b"".join(bodies))


def tag(kind, payload=b""):
    size = len(payload)
    if size < 63:
        return struct.pack("<H", kind << 6 | size) + payload
    return struct.pack("<HI", kind << 6 | 63, size) + payload


def rect(width, height):
    """Pack a stage RECT in twips with its upper left at zero."""
    width *= 20
    height *= 20
    bits = max(width, height).bit_length() + 1
    padding = -(5 + 4 * bits) % 8
    packed = (bits << (4 * bits)) | (width << (2 * bits)) | height
    return (packed << padding).to_bytes((5 + 4 * bits + padding) // 8, "big")


def bitmap_tag(character, path, jpeg):
    with Image.open(path) as image:
        rgba = image.convert("RGBA")
    if not all(0 < dimension <= 0xffff for dimension in rgba.size):
        raise ValueError(f"Invalid SWF bitmap dimensions: {path}")
    if jpeg:
        jpeg_data = BytesIO()
        rgba.convert("RGB").save(jpeg_data, "JPEG", quality=95, subsampling=0)
        rgb = jpeg_data.getvalue()
        alpha = zlib.compress(rgba.getchannel("A").tobytes(), 9)
        return tag(35, struct.pack("<HI", character, len(rgb)) + rgb + alpha)

    # Pillow's RGBa conversion rounds each RGB channel after premultiplication.
    red, green, blue, alpha = rgba.convert("RGBa").split()
    argb = Image.merge("RGBA", (alpha, red, green, blue)).tobytes()
    header = struct.pack("<HBHH", character, 5, *rgba.size)
    return tag(36, header + zlib.compress(argb, 9))


def coord(value):
    if type(value) not in (int, float) or not math.isfinite(value):
        raise ValueError("Frame coordinate must be a finite number")
    return str(value)


def timeline(animations, backpack):
    lines = []
    for action, animation in animations:
        frames = []
        for frame_number, frame in enumerate(animation):
            values = [str(frame_number), coord(frame["offset_x"]), coord(frame["offset_y"])]
            event = frame.get("event")
            if event is not None:
                if (backpack or not isinstance(event, str) or not event
                        or any(char in event for char in ",;#:\0\r\n")):
                    raise ValueError(f"Invalid event for action {action} frame {frame_number}")
                values.append(event)
            frames.append(",".join(values))
        lines.append(";".join(frames) if backpack else f"{action}:" + ";".join(frames))
    return (lines[0] if backpack else "3$" + "#".join(lines)).encode("utf-8")


def pack_group(manifest_path, out_dir, *, backpack_jpeg3_444=False):
    """Write one group of 4 backpack or 3 same-facing battle shards."""
    manifest_path = Path(manifest_path)
    out_dir = Path(out_dir)
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    pet_id, group = manifest["pet_id"], manifest["group"]
    if type(pet_id) is not int or not 0 < pet_id <= 0xffffffff:
        raise ValueError("pet_id must be a positive u32")
    if group not in ("backpack", "battle-1", "battle-2"):
        raise ValueError(f"Unknown model group {group}")
    backpack = group == "backpack"
    group_size = 4 if backpack else 3
    if backpack:
        package = "mmo.peticon.movie.type0"
        config = f"{package}.PetMovie{pet_id}Config"
        filename = f"petmovie{pet_id}"
        stage = 960, 560
    else:
        face = group[-1]
        package = "mmo.petfight.bitmap"
        config = f"{package}.Pet{pet_id}Config_{face}"
        filename = f"pet{pet_id}_{face}"
        stage = 550, 400

    animations = manifest["animations"]
    if (not isinstance(animations, dict) or not animations
            or any(not key.isascii() or not key.isdecimal() or str(int(key)) != key
                   for key in animations)
            or (backpack and set(animations) != {"0"})
            or any(not isinstance(frames, list) or not frames for frames in animations.values())):
        raise ValueError("Missing or invalid animation data")
    animations = sorted(animations.items(), key=lambda entry: int(entry[0]))
    config_data = timeline(animations, backpack)
    shards = [[] for _ in range(group_size)]
    for action, frames in animations:
        for frame_number, frame in enumerate(frames):
            prefix = f"PetMovie{pet_id}" if backpack else f"{filename}_{action}"
            name = f"{package}.{prefix}_{frame_number}"
            path = manifest_path.parent / frame["path"]
            shards[frame_number % group_size].append((path, name))
    if not all(shards):
        raise ValueError("Animation data would leave one or more shards empty")

    outputs = []
    out_dir.mkdir(parents=True, exist_ok=True)
    for part, frames in enumerate(shards):
        if len(frames) > 0xffff - (2 if part == 0 else 0):
            raise ValueError(f"Too many bitmap symbols in {group} shard {part}")
        movie = bytearray(rect(*stage) + struct.pack("<HH", 24 << 8, 1))
        movie += tag(69, struct.pack("<I", 8))  # ActionScript 3
        symbols = []
        for character, (path, name) in enumerate(frames, start=1):
            movie += bitmap_tag(character, path, backpack and backpack_jpeg3_444)
            symbols.append((character, name))
        if part == 0:
            clip = len(frames) + 1
            data = clip + 1
            movie += tag(39, struct.pack("<HH", clip, 1) + tag(1) + tag(0))
            movie += tag(87, struct.pack("<HI", data, 0) + config_data)
            symbols.extend([(clip, config), (data, config + "_MovieConfig")])
        movie += tag(82, struct.pack("<I", 1) + b"\0"
                     + class_abc([name for _, name in frames], config if part == 0 else None))
        bindings = b"".join(struct.pack("<H", number) + name.encode("utf-8") + b"\0"
                            for number, name in symbols)
        movie += tag(76, struct.pack("<H", len(symbols)) + bindings)
        movie += tag(1) + tag(0)
        if len(movie) + 8 > MAX_SWF_SIZE:
            raise ValueError(f"SWF exceeds size limit for {group} shard {part}")
        output = out_dir / f"{filename}_{part}.swf"
        output.write_bytes(b"CWS\x12" + struct.pack("<I", len(movie) + 8) + zlib.compress(movie))
        outputs.append(output)
    return outputs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--backpack-jpeg3-444", action="store_true")
    args = parser.parse_args()
    for path in pack_group(args.manifest, args.output, backpack_jpeg3_444=args.backpack_jpeg3_444):
        print(path)


if __name__ == "__main__":
    main()
