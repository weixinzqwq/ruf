"""Describe the exact allowed overlay on an already optimized, uncompressed game movie."""
from pathlib import Path
from observe_skin_motion import iter_tags
from skin_recipe import recipe_edits

RECIPES = Path(__file__).resolve().parents[2] / "optimization/engine/frontend-utils/src/backends/navigator"
BACKPACK_HELPER_TAG_NAME = b"aola/tools/WxBackpackMorph/smooth-v1"


def contract(baseline, candidate, edit_window=512):
    def tags(movie):
        return list(iter_tags(movie[8:]))

    base_tags = tags(baseline)
    changes = []
    old = 0
    first_tag = base_tags[0][1] + 8
    if baseline[:first_tag] != candidate[:first_tag]:
        changes.append((0,baseline[:first_tag],candidate[:first_tag]))
    for kind, offset, payload, raw in tags(candidate):
        old_kind, old_offset, old_payload, old_raw = base_tags[old]
        at = old_offset + 8
        if kind == 82 and payload[4:payload.index(0, 4)] in (
            BACKPACK_HELPER_TAG_NAME, b"aola.tools.WxLineup",
            b"aola.tools.WxBattleEffects", b"aola.tools.WxBattleBackground", b"aola.tools.WxNativeAuto"
        ):
            changes.append((at, b"", raw))
            continue
        if kind != old_kind:
            raise ValueError("Unexpected tag order in model overlay")
        old += 1
        if raw != old_raw:
            if kind != 82 or old_payload[4:old_payload.index(0, 4)] != payload[4:payload.index(0, 4)]:
                raise ValueError("Unexpected change outside existing game ABC")
            try:
                edits = recipe_edits(old_raw, raw)
            except ValueError:
                if edit_window == 512:
                    raise
                # A series of adjacent poster hooks can outgrow the legacy 512-byte search window.
                edits = recipe_edits(old_raw, raw, window=edit_window)
            changes.extend((at + pos, before, after) for pos, before, after in edits)
    if old != len(base_tags):
        raise ValueError("Missing original SWF tag")
    rebuilt = bytearray()
    cursor = 0
    for pos, before, after in changes:
        if pos < cursor or baseline[pos:pos+len(before)] != before:
            raise ValueError("Invalid overlay ranges")
        rebuilt.extend(baseline[cursor:pos]); rebuilt.extend(after); cursor=pos+len(before)
    rebuilt.extend(baseline[cursor:])
    if rebuilt != candidate:
        raise ValueError("Overlay did not reproduce candidate")
    return changes


def model_table(baseline, candidate, edit_window=512):
    changes=contract(baseline,candidate,edit_window)
    lines=["// Generated from the checked model overlay; offsets refer to the optimized FWS.",
           "#[rustfmt::skip]", "pub(super) const EDITS: &[(usize, usize, &[u8])] = &["]
    for position,before,after in changes:
        literal=",".join(str(b) for b in after)
        lines.append(f"    ({position}, {len(before)}, &[{literal}]),")
    return "\n".join([*lines,"];", ""])


def verify_recipe(baseline, candidate, name, emit):
    text=model_table(baseline,candidate)
    path=RECIPES / f"aola_wx_{name}.rs"
    if emit:
        path.write_text(text,encoding="ascii")
    elif text!=path.read_text(encoding="ascii"):
        raise ValueError("Model overlay differs from the reviewed profile")
