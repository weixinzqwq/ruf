"""Bake Spine 3.7 poses with a local WebGL runtime and an isolated browser."""

from dataclasses import dataclass
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import math
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import tempfile
import threading
import time
import zlib


HERE = Path(__file__).resolve().parent
MAX_PIXELS = 64 * 1024 * 1024
FRAME_TIMEOUT = 120


class MissingSpineInput(ValueError):
    """The requested model group has no complete source assets."""


@dataclass(frozen=True)
class SpineInput:
    pet_id: int
    group: str
    skeleton: dict
    atlas: str
    pages: dict[str, tuple[Path, bool]]
    animations: dict[str, str]
    fps: float
    events: dict[str, list]


def read_spine(path):
    data = json.loads(Path(path).read_text(encoding="utf-8-sig"))
    header = data.get("skeleton") if isinstance(data, dict) else None
    version = header.get("spine") if isinstance(header, dict) else None
    if not isinstance(version, str) or not re.fullmatch(r"3\.7\.[0-9]+", version):
        raise ValueError(f"Expected Spine 3.7 data in {path}, got {version!r}")
    if not isinstance(data.get("animations"), dict):
        raise ValueError(f"Invalid animations in {path}")
    return data


def animation_frames(spine, group):
    """Map SWF action numbers to the corresponding Spine animation names."""
    animations = spine.get("animations", {})
    if group == "backpack":
        return {"0": "0"} if "0" in animations else {}
    if group not in ("battle-1", "battle-2"):
        raise ValueError(f"Unknown model group: {group}")
    face = group[-1]
    return {
        name[2:]: name for name in animations
        if re.fullmatch(rf"{face}_[1-9][0-9]*", name)
    }


def load_input(directory, pet_id, group):
    directory = Path(directory)
    stem = f"petmovie{pet_id}" if group == "backpack" else f"pet{pet_id}"
    skeleton_path = directory / f"{stem}.json"
    atlas_path = directory / f"{stem}.atlas"
    for path in (skeleton_path, atlas_path):
        if not path.is_file():
            raise MissingSpineInput(f"missing {path}")

    skeleton = read_spine(skeleton_path)
    animations = animation_frames(skeleton, group)
    if not animations:
        raise MissingSpineInput(f"{skeleton_path} has no {group} animation")
    fps = float(skeleton["skeleton"].get("fps", 25))
    if not math.isfinite(fps) or not 0 < fps <= 240:
        raise ValueError(f"Invalid Spine FPS in {skeleton_path}")

    # Pass optional pma metadata to the texture uploader. Spine 3.7 expects
    # the region list immediately after the atlas page's repeat field.
    pages = {}
    atlas_blocks = []
    text = atlas_path.read_text(encoding="utf-8-sig").strip()
    for block in re.split(r"\n[ \t]*\n+", text):
        name, *lines = block.splitlines()
        name = name.strip()
        if not re.fullmatch(r"[\w.-]+\.png", name, re.IGNORECASE) or name in pages:
            raise ValueError(f"Invalid atlas page {name!r} in {atlas_path}")
        page_path = directory / name
        if not page_path.is_file():
            raise MissingSpineInput(f"missing {page_path}")
        pma = any(re.fullmatch(r"\s*pma:\s*true\s*", line, re.IGNORECASE) for line in lines)
        pages[name] = (page_path, pma)
        atlas_blocks.append("\n".join([name, *(line for line in lines if not line.strip().lower().startswith("pma:"))]))

    events = {}
    for name in animations.values():
        events[name] = []
        if group == "backpack":
            continue
        for event in skeleton["animations"][name].get("events", []):
            timestamp = float(event.get("time", 0))
            label = event["name"]
            if (not math.isfinite(timestamp) or timestamp < 0 or not isinstance(label, str)
                    or not re.fullmatch(r"[^,;:#\r\n]+", label)):
                raise ValueError(f"Invalid event in {name}: {event!r}")
            events[name].append({"time": timestamp, "name": label})
    return SpineInput(pet_id, group, skeleton, "\n\n".join(atlas_blocks), pages, animations, fps, events)


def runtime_path(override=None):
    configured = override or os.environ.get("SPINE_WEBGL_37")
    if configured:
        path = Path(configured)
        if path.is_file():
            return path.resolve()
        raise FileNotFoundError(f"Spine 3.7 WebGL runtime not found: {path}")
    for path in (
        HERE / "vendor" / "spine-webgl-3.7.js",
        HERE.parents[2] / "build" / "spine-swf" / "runtime" / "spine-webgl-3.7.js",
    ):
        if path.is_file():
            return path
    raise FileNotFoundError("Supply the official Spine 3.7 spine-webgl.js via --runtime or SPINE_WEBGL_37")


def browser_path(override=None):
    if override:
        path = Path(override)
        if path.is_file():
            return path.resolve()
        raise FileNotFoundError(f"Edge/Chrome executable not found: {path}")
    for name in ("chrome", "msedge", "chromium", "google-chrome"):
        executable = shutil.which(name)
        if executable:
            return Path(executable)
    for suffix in ("Google/Chrome/Application/chrome.exe", "Microsoft/Edge/Application/msedge.exe"):
        for variable in ("ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"):
            if base := os.environ.get(variable):
                path = Path(base) / suffix
                if path.is_file():
                    return path
    raise FileNotFoundError("Edge or Chrome not found. Specify the executable with --browser")


def save_frame(path, compressed, width, height, ssaa):
    from PIL import Image
    import numpy as np

    size = width * height * ssaa * ssaa * 4
    decoder = zlib.decompressobj()
    pixels = decoder.decompress(compressed, size + 1)
    if len(pixels) != size or not decoder.eof or decoder.unused_data:
        raise ValueError("Invalid compressed WebGL frame")
    # RGBa is Pillow's premultiplied mode. Flip WebGL's bottom-up rows on read.
    frame = Image.frombytes("RGBa", (width * ssaa, height * ssaa), pixels, "raw", "RGBa", 0, -1)
    del pixels
    frame = frame.resize((width, height), Image.Resampling.LANCZOS)
    rgb = np.asarray(frame)
    # Raise coverage where additive RGB exceeds alpha to preserve its baked
    # contribution over black in the final source-over bitmap.
    alpha = rgb.max(axis=2)
    bounds = Image.fromarray(alpha).getbbox()
    if bounds is None:
        Image.new("RGBA", (1, 1)).save(path)
        return 0, 0
    left, top, right, bottom = bounds
    if left == 0 or top == 0 or right == width or bottom == height:
        raise ValueError("Rendered frame touches the capture boundary")
    left, top, right, bottom = left - 1, top - 1, right + 1, bottom + 1
    alpha = alpha[top:bottom, left:right].astype(np.uint16)
    premultiplied = rgb[top:bottom, left:right, :3].astype(np.uint16)
    rgba = np.empty((bottom - top, right - left, 4), dtype=np.uint8)
    rgba[:, :, :3] = (premultiplied * 255 + alpha[:, :, None] // 2) // np.maximum(1, alpha[:, :, None])
    rgba[:, :, 3] = alpha
    Image.fromarray(rgba).save(path)
    return left, top


def render_frames(spine_input, preset, ssaa, work_dir, *, runtime=None, browser=None, frame_limit=None):
    """Return a packed-frame manifest using PNG paths relative to its directory."""
    scale = float(preset["scale"])
    offset_x, offset_y = float(preset.get("offset_x", 0)), float(preset.get("offset_y", 0))
    if ssaa not in (2, 4) or not all(map(math.isfinite, (scale, offset_x, offset_y))) or scale <= 0:
        raise ValueError("Expected 2x or 4x SSAA, positive scale and finite offsets")
    if frame_limit is not None and frame_limit < 1:
        raise ValueError("frame_limit must be positive")
    runtime = runtime_path(runtime)
    browser = browser_path(browser)
    work_dir = Path(work_dir).resolve()
    work_dir.mkdir(parents=True, exist_ok=True)
    inputs = {
        "": ("text/html; charset=utf-8", (HERE / "renderer.html").read_bytes()),
        "spine-webgl.js": ("text/javascript", runtime.read_bytes()),
        "atlas": ("text/plain; charset=utf-8", spine_input.atlas.encode()),
        "skeleton": ("application/json", json.dumps(spine_input.skeleton).encode()),
        "job": ("application/json", json.dumps({
            "group": spine_input.group,
            "pages": [{"name": name, "premultiplied": pma} for name, (_, pma) in spine_input.pages.items()],
            "animations": spine_input.animations,
            "events": spine_input.events,
            "fps": spine_input.fps,
            "scale": scale,
            "ssaa": ssaa,
            "frameLimit": frame_limit,
            "maxPixels": MAX_PIXELS,
        }).encode()),
    }
    for index, (path, _) in enumerate(spine_input.pages.values()):
        inputs[f"page/{index}"] = ("image/png", path.read_bytes())
    manifest = {"pet_id": spine_input.pet_id, "group": spine_input.group,
                "animations": {action: [] for action in spine_input.animations}}
    route = f"/{secrets.token_urlsafe(18)}/"
    state = {"activity": time.monotonic(), "done": False, "error": None}

    class FrameHandler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            resource = inputs.get(self.path.removeprefix(route)) if self.path.startswith(route) else None
            if resource is None:
                self.send_error(404)
                return
            mime, body = resource
            self.send_response(200)
            self.send_header("Content-Type", mime)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Content-Security-Policy", "default-src 'none'; script-src 'self' 'unsafe-inline'; "
                             "connect-src 'self'; img-src 'self'; frame-ancestors 'none'; base-uri 'none'")
            self.end_headers()
            self.wfile.write(body)

        def do_POST(self):
            path = self.path
            state["activity"] = time.monotonic()
            try:
                if path == route + "frame":
                    action, index, x, y, width, height, event = json.loads(self.headers["X-Spine-Frame"])
                    frames = manifest["animations"][action]
                    if (index != len(frames) or not all(type(n) is int for n in (index, x, y, width, height))
                            or width < 1 or height < 1 or width * height * ssaa * ssaa > MAX_PIXELS):
                        raise ValueError("Invalid frame coordinates or sequence")
                    length = int(self.headers["Content-Length"])
                    if not 0 < length <= 4 * MAX_PIXELS + 1024 * 1024:
                        raise ValueError("Invalid frame upload size")
                    name = f"{action}-{index:04}.png"
                    dx, dy = save_frame(work_dir / name, self.rfile.read(length), width, height, ssaa)
                    frame = {"path": name, "offset_x": x + dx + offset_x, "offset_y": y + dy + offset_y}
                    if event is not None:
                        frame["event"] = event
                    frames.append(frame)
                elif path == route + "error":
                    length = min(16384, int(self.headers["Content-Length"]))
                    message = self.rfile.read(length).decode(errors="replace")
                    state["error"] = state["error"] or message
                elif path == route + "done":
                    if not all(manifest["animations"].values()):
                        raise ValueError("Spine renderer returned an incomplete group")
                    state["done"] = True
                else:
                    self.send_error(404)
                    return
                self.send_response(204)
                self.end_headers()
            except (ImportError, KeyError, ValueError, TypeError, OSError, zlib.error) as error:
                state["error"] = str(error)
                self.send_error(400)
            finally:
                state["activity"] = time.monotonic()

    with tempfile.TemporaryDirectory(prefix="spine-browser-", ignore_cleanup_errors=True) as profile:
        with ThreadingHTTPServer(("127.0.0.1", 0), FrameHandler) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                base = f"http://127.0.0.1:{server.server_port}{route}"
                log_path = work_dir / "browser.log"
                with log_path.open("wb") as log, subprocess.Popen([
                    str(browser), "--headless=new", "--enable-webgl", "--use-gl=angle",
                    "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--disable-background-networking",
                    "--disable-background-mode", "--disable-component-update", "--disable-crash-reporter",
                    "--no-first-run", "--no-proxy-server", "--enable-logging=stderr",
                    "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
                    f"--user-data-dir={profile}", base,
                ], stdout=log, stderr=log, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0)) as process:
                    try:
                        while not state["done"] and state["error"] is None:
                            if process.poll() is not None:
                                raise RuntimeError(f"Browser exited early. See {log_path}")
                            if time.monotonic() - state["activity"] > FRAME_TIMEOUT:
                                raise RuntimeError(f"Spine browser did not finish the current frame. See {log_path}")
                            time.sleep(0.05)
                    finally:
                        if process.poll() is None:
                            process.terminate()
                            try:
                                process.wait(timeout=5)
                            except subprocess.TimeoutExpired:
                                process.kill()
            finally:
                server.shutdown()
                thread.join()
    if state["error"] is not None:
        raise ValueError(f"Spine WebGL rendering failed: {state['error']}")
    destination = work_dir / "frames_manifest.json"
    destination.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    return destination
