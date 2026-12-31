"""Exercise the embedded Wx tools page in offline Chromium using synthetic IPC."""
from pathlib import Path
import json
import io
import base64
import random
from PIL import Image
import re
from urllib.parse import urlsplit

from playwright.sync_api import expect, sync_playwright


PANEL = Path(__file__).resolve().parents[1] / "optimization/engine/desktop/src/wx_panel/index.html"
PANEL_URL = "http://wx.localhost/index.html"
GATE = {"url": "pet/petcard2/petcard2manufactory", "cls": "mmo.petcard2manufactory.Petcard2ManufactoryMain"}
ASSETS = PANEL.parents[2] / "assets/battle-assistant"
SUMMONER = {"id": "summoner", "name": "召唤师",
            "url": "activityres/activity250516/newzhaohuanshi/newzhaohuanshi_code",
            "cls": "mmo.activity250516.newzhaohuanshi.panel.NZHS_MainPl"}
WORKSHOP_TEXT = '#send={"id":1,"cmd":"fixtureCommand","param":{}} | #time=0.5 | #wait'


class Fixture:
    def __init__(self):
        self.session = "fixture-one"
        self.retaining = False
        self.intercepting = False
        self.packet_rows = []
        self.capturing = False
        self.capture_rows = []
        self.workshop = {"state": "idle", "results": []}
        self.morph = {"revision": 4, "stage": "ready", "enabled": False, "enemy": False,
                      "rules": [{"remark": "初始测试", "originalId": "5336", "backpackId": "6044",
                                 "fightId": "/", "spskiId": "/"}]}
        self.battle = None
        self.display = {"battleInputNormalFps": True}
        self.spine_forced_off = False
        self.auto = False
        self.background = False
        self.theme = 0
        self.applied_theme = 0
        self.theme_status = "Applied"
        self.bitmap_upscale = "easu"
        self.rcas_sharpness = "off"
        self.reject_render = None
        self.window_scale = 1.5
        self.frame_rate = 60
        self.patch_mismatches = []
        self.plans = []
        self.session_events = 0
        self.calls = []
        self.errors = []
        self.posters = ["aoqi:7600", "aoqi:7600@static"]
        self.last_request = 0

    def request(self, message):
        try:
            return self.reply(message)
        except Exception as exc:
            self.errors.append(str(exc))
            raise

    def reply(self, message):
        command = message["command"]
        args = message["payload"]
        self.calls.append((command, args, message["sessionId"]))
        assert message["protocolVersion"] == 1 and message["bridgeGeneration"] == 3
        request = int(message["requestId"].removeprefix("ui-"))
        assert request > self.last_request
        self.last_request = request
        if command == "app.snapshot":
            assert message["sessionId"] is None
            capabilities = ["packets.page", "packets.retain.set", "packets.export", "packets.intercept.set",
                            "packets.clear", "battle.snapshot", "battle.details", "panel_capture.toggle",
                            "panel_capture.clear", "panel_capture.list", "morph.rules.read",
                            "morph.rules.replace", "morph.restore", "morph.models.list", "morph.models.openDir", "morph.models.importPoster"]
            capabilities += ["render.upscale.set", "render.rcas.set", "window.scale.set", "session.frameRate.set", "settings.read", "settings.patch", "background.read", "background.choose",
                             "background.clear", "battle.auto.read", "battle.auto.set"]
            capabilities += ["workshop.validate", "workshop.start", "workshop.status", "workshop.stop",
                             "workshop.readOwnBag", "game.panels", "game.panel.open", "theme.read", "theme.apply",
                             "lineups.read", "lineups.template", "lineups.inspect", "lineups.refresh", "lineups.save", "lineups.restore"]
            return {"hasMovie": True, "playing": True, "sessionId": self.session, "targetFps": self.frame_rate,
                    "bitmapUpscale": self.bitmap_upscale, "rcasSharpness": self.rcas_sharpness,
                    "windowScale": self.window_scale, "fullscreen": False,
                    "patchVersionMismatches": self.patch_mismatches,
                    "workshopRunning": self.workshop["state"] == "running",
                    "viewport": {"width": int(960 * self.window_scale), "height": int(560 * self.window_scale)}, "coreBuild": "offline",
                    "capabilities": {key: {"available": True} for key in capabilities}}
        assert message["sessionId"] == self.session
        if command == self.reject_render:
            self.reject_render = None
            return {"fixtureError": "设置写入失败"}
        if command == "render.upscale.set":
            assert args["mode"] in ("off", "pixel", "easu")
            self.bitmap_upscale = args["mode"]
            return {"bitmapUpscale": self.bitmap_upscale}
        if command == "render.rcas.set":
            assert args["preset"] in ("off", "low", "medium")
            self.rcas_sharpness = args["preset"]
            return {"rcasSharpness": self.rcas_sharpness}
        if command == "window.scale.set":
            assert args["scale"] in (1.25, 1.5, 1.75)
            self.window_scale = args["scale"]
            return {"windowScale": self.window_scale,
                    "viewport": {"width": int(960 * self.window_scale), "height": int(560 * self.window_scale)}}
        if command == "session.frameRate.set":
            assert args["targetFps"] in (60, 90, 120)
            self.frame_rate = args["targetFps"]
            return {"targetFps": self.frame_rate}
        if command == "panel_capture.toggle":
            self.capturing = args["enabled"]
        if command == "panel_capture.clear":
            self.capture_rows = []
        if command.startswith("panel_capture."):
            return {"enabled": self.capturing, "rows": self.capture_rows, "dropped": 0}
        if command in ("morph.rules.replace", "morph.restore"):
            assert args["expectedRevision"] == self.morph["revision"]
            self.morph["revision"] += 1
            if command == "morph.restore":
                self.morph["enabled"] = False
            else:
                self.morph.update({k: args[k] for k in ("enabled", "enemy", "rules")})
        if command in ("morph.models.list", "morph.models.importPoster"):
            installed = {}
            if command.endswith("importPoster"):
                assert len(args["pngBase64"]) > 512*1024
                with Image.open(io.BytesIO(base64.b64decode(args["pngBase64"], validate=True))) as image:
                    assert image.format == "PNG" and image.getpixel((0, 0)) == (20, 40, 60, 255)
                self.posters.append(args["target"])
                installed = {"installed": args["target"]}
            return {"root": "models", **installed, "models": [
                {"source": "aoqi", "id": "6592", "name": "逆时空女皮", "backpack": ["aoqi:6592"],
                 "poster": self.posters, "battle": ["aoqi:6592", "aoqi:6592@plan-a", "aoqi:6592@scene"]},
                {"source": "custom", "id": "my_pet", "name": "我的模型", "backpack": ["custom:my_pet"], "battle": []}]}
        if command == "morph.models.openDir":
            return {"root": "models", "opened": True}
        if command.startswith("morph."):
            return self.morph.copy()
        if command == "workshop.validate":
            if args["text"] == '#send={"id":13,"cmd":"1212","param":{}}|':
                return {"steps": [{"line": 1, "kind": "message", "id": 13, "cmd": "1212", "fields": 0}], "canReadOwnBag": True}
            if args["text"].lstrip().startswith("#send="):
                item = json.loads(args["text"].strip().removesuffix("|").removeprefix("#send="))
                return {"steps": [{"line": 1, "kind": "message", "id": item["id"],
                                   "cmd": item["cmd"], "fields": 0}]}
            assert args["text"] == "#time = 0.5 | #wait"
            return {"steps": [{"line": 1, "kind": "delay", "seconds": 0.5}, {"line": 1, "kind": "wait"}]}
        if command == "workshop.start":
            assert args["text"] == WORKSHOP_TEXT
            rounds = args.get("rounds", 1)
            self.workshop = {"state": "running", "step": 2, "sent": 1, "round": 1, "rounds": rounds,
                             "completedRounds": 0, "waiting": "delay", "results": [
                {"line": 1, "kind": "message", "id": 1, "cmd": "fixtureCommand", "status": "sent"},
                {"line": 1, "kind": "delay", "seconds": 0.5, "status": "delaying"},
                {"line": 1, "kind": "wait", "status": "pending"},
            ]}
        if command == "workshop.stop":
            self.workshop.update(state="stopped", waiting=None)
        if command in ("workshop.start", "workshop.status", "workshop.stop"):
            return self.workshop
        if command == "game.panels":
            return {"panels": [SUMMONER]}
        if command == "game.panel.open":
            assert args in (GATE, {"id": "summoner"}, {k: SUMMONER[k] for k in ("url", "cls")})
            return {"status": "requested"}
        if command.startswith("theme."):
            if command == "theme.apply":
                self.theme = args["themeId"]
            return {"status": self.theme_status, "themeId": self.theme, "appliedThemeId": self.applied_theme}
        if command.startswith("lineups.") or command == "workshop.readOwnBag":
            if command == "lineups.template":
                if args["action"] == "save":
                    self.template = args["name"]
                else:
                    if args["action"] == "choose":
                        assert args["choices"] == [82] and args["token"] == "preview-1"
                    selected = args.get("choices", [81])[0]
                    self.preview = {"name": self.template, "token": "preview-1", "blocked": int(not selected),
                        "rows": [{"race": 17, "selected": selected, "equipment": [21,32], "suggested": 81, "gearMatch": True, "options": [{"id": 81,"text":"第一只"},{"id":82,"text":"第二只"}],
                        "cards":[1,0,0,0,0], "keys":None, "goals":[None,{"ti":12,"rws":[{"id":2,"lv":6}]*2,"ss":False,"sws":[]}],
                        "notes":["魂卡数量满足"] if selected else []}]}
            if command == "lineups.inspect":
                self.scan = args["mode"]
            if command in ("lineups.read", "lineups.template", "lineups.inspect") and getattr(self, "scan", "") == "all":
                state = {"stage": "ready", "canSave": True, "inspectionId": 1, "plans": self.plans,
                         "current": {"pets": [{"petId": 80, "raceId": 17, "name": "背包亚比"}]}}
                if hasattr(self,"template"):
                    state["templates"] = [self.template]
                    state["preview"] = getattr(self, "preview", None)
                    state["targeted"] = bool(state["preview"])
                if args.get("report"):
                    state["inspection"] = {"stores": [{"name": name, "pages": 1, "count": 1,
                        "rows": [{"petId": 81, "raceId": 18, "name": "仓库亚比"}]}
                        for name in ["普通", "精英", "GQ", "展示"]], "tt": {"80": "9;12;1:6#1:6|"},
                        "items": [{"ui": 9, "ti": 12, "pi": 80, "ri": 17, "rws": [{"id": 1, "lv": 6}]*2,
                                   "sws": [{"id": 4, "lv": 2}], "ss": True, "akt": 28}]}
                return state
            if command == "lineups.save":
                self.scan = ""
                self.plans.append(args["name"])
            if command == "lineups.restore":
                assert args == {"name": "双槽", "section": "order"}
            return {"plans": self.plans, "canSave": True, "sections": ["order"],
                    "stage": "ready", "message": "顺序已回读" if command.endswith("restore") else "",
                    "current": {"pets": [{"petId": 80, "raceId": 17, "name": "背包亚比"}]}}
        if command in ("settings.read", "settings.patch"):
            if command == "settings.patch":
                self.display.update(args["values"])
            return {"stage": "ready", "revision": len(self.display), "values": self.display,
                    "spineForcedOff": self.spine_forced_off}
        if command.startswith("background."):
            if command != "background.read":
                self.background = command == "background.choose"
            return {"stage": "ready", "configured": self.background}
        if command.startswith("battle.auto."):
            if command == "battle.auto.set":
                self.auto = args["enabled"]
            return {"status": "ready" if command.endswith("read") else "applied", "enabled": self.auto}
        if command == "packets.intercept.set":
            self.intercepting = args["enabled"]
            return {"enabled": self.intercepting}
        if command == "packets.clear":
            self.packet_rows = []
            return {"cleared": True}
        if command == "packets.page":
            return {
                "rows": self.packet_rows,
                "oldestSeq": 1, "newestSeq": len(self.packet_rows), "nextAfter": None,
                "interceptEnabled": self.intercepting,
                "gap": False, "droppedRows": 0, "droppedChunks": 0, "gaps": 0, "retaining": self.retaining,
                "logFile": "logs/fixture.jsonl" if self.retaining else None, "logError": None, "droppedLogRows": 0,
            }
        if command == "packets.retain.set":
            self.retaining = args["enabled"]
            return {"requested": self.retaining}
        if command == "packets.export":
            item = next(row for row in self.packet_rows if row["seq"] == args["seq"])
            return {"seq": item["seq"], "text": "#send=" + json.dumps(item["data"]) + "|"}
        if command == "battle.snapshot":
            details = self.battle or {"state": "unknown", "battleUniqueId": None,
                                      "selfPmmId": None, "lastCommand": None, "enemy": None}
            return {"state": details["state"], "battleId": 1, "switches": 0, "source": "offline",
                    "updatedMs": 1800000000000, "details": details}
        raise AssertionError(f"Unexpected panel command: {command}")


BRIDGE = """
window.wxGeneration = 3;
const startInterval = window.setInterval;
window.setInterval = (callback, delay, ...args) => {
  if (delay === 1000) window.fixturePoll = callback;
  return startInterval(callback, delay, ...args);
};
window.fixturePosted = 0;
Object.defineProperty(navigator, "clipboard", {value: {
  async writeText(text) { window.fixtureClipboard = text; }
}});
window.ipc = { postMessage(raw) {
  window.fixturePosted += 1;
  const msg = JSON.parse(raw);
  window.fixtureRequest(msg).then(result => {
    const deliver = () => window.wxReceive({protocolVersion: 1, bridgeGeneration: 3,
      kind: "response", requestId: msg.requestId, ok: !result?.fixtureError, result,
      error: result?.fixtureError ? {message: result.fixtureError} : undefined});
    if (window.holdNext === msg.command) {
      window.holdNext = null;
      window.heldReply = deliver;
    } else {
      deliver();
    }
  });
}};
"""


def switch_session(page, fixture, session):
    fixture.session = session
    fixture.session_events += 1
    fixture.retaining = fixture.intercepting = fixture.capturing = False
    fixture.packet_rows = []
    fixture.capture_rows = []
    fixture.workshop = {"state": "idle", "results": []}
    page.evaluate("""([seq,id]) => window.wxReceive({protocolVersion:1, kind:'event', bridgeGeneration:3,
       seq, event:'session.changed', sessionId:id, payload:{sessionId:id}})""", [fixture.session_events, session])
    expect(page.locator("#session")).to_have_text(session)


def packets(page, fixture):
    page.locator("[data-tab=messages]").click()
    page.locator("#messages-tab-capture").click()
    toggle = page.locator("#packet-intercept")
    toggle.click()
    expect(toggle).to_have_text("停止拦截")
    assert fixture.intercepting
    fixture.packet_rows = [
        {"seq": 1, "direction": "send", "data": {"cmd": "checkNickName", "id": 1, "param": None},
         "exportable": True, "decoded": True},
        {"seq": 2, "direction": "recv", "data": {"cmd": "not-a-visible-recv"}, "exportable": False},
    ]
    rows = page.locator("#packet-rows")
    row = rows.get_by_role("row").filter(has_text="checkNickName")
    expect(row).to_contain_text("send")
    expect(rows).not_to_contain_text("not-a-visible-recv")
    row.get_by_role("checkbox").check()
    page.locator("#packet-copy").click()
    page.wait_for_function('typeof window.fixtureClipboard === "string"')
    assert json.loads(page.evaluate("window.fixtureClipboard")) == fixture.packet_rows[0]["data"]
    page.locator("#packet-insert").click()
    page.locator("#messages-tab-send").click()
    text = page.locator("#workshop-text")
    page.wait_for_function('document.querySelector("#workshop-text").value.includes("checkNickName")')
    page.locator("#workshop-validate").click()
    expect(page.locator("#workshop-steps")).to_contain_text("checkNickName")
    page.locator("#messages-tab-capture").click()
    page.locator("#packet-retain").click()
    expect(page.locator("#packet-status")).to_contain_text("fixture.jsonl")
    expect(page.locator("#packet-status")).to_contain_text("未脱敏的 TCP 原始收包")
    assert fixture.retaining
    toggle.click()
    expect(toggle).to_have_text("开始拦截")
    assert not fixture.intercepting
    page.locator("#packet-clear").click()
    expect(rows).not_to_contain_text("checkNickName")
    assert fixture.retaining
    page.locator("#packet-clear-text").click()
    expect(text).to_have_value("")

    toggle.click()
    expect(toggle).to_have_text("停止拦截")
    fixture.packet_rows = [
        {"seq": 3, "direction": "send", "data": {"cmd": "checkNickName", "id": 1, "param": None},
         "exportable": True, "decoded": True},
    ]
    row.get_by_role("checkbox").check()
    page.evaluate("window.holdNext = 'packets.export'")
    page.locator("#packet-insert").click()
    page.wait_for_function("typeof window.heldReply === 'function'")
    switch_session(page, fixture, "fixture-two")
    page.evaluate("window.heldReply()")
    expect(rows).not_to_contain_text("checkNickName")
    expect(text).to_have_value("")


def workshop_files(page, fixture):
    editor = page.locator("#workshop-text")
    load = page.locator("#workshop-import")
    save = page.locator("#workshop-export")
    run = page.locator("#workshop-run").bounding_box()
    assert load.bounding_box()["y"] >= run["y"] + run["height"]
    assert load.bounding_box()["y"] == save.bounding_box()["y"]
    before = [call for call in fixture.calls if call[0].startswith("workshop.")]
    editor.fill("")
    expect(save).to_be_disabled()
    content = '  #send={"id":1,"cmd":"中文","param":{}}|\n#wait  \n'
    for encoding in ("utf-8-sig", "gbk", "utf-16"):
        editor.fill("old")
        with page.expect_file_chooser() as chosen:
            load.click()
        chosen.value.set_files({"name": "测试.TXT", "mimeType": "text/plain",
                                "buffer": content.replace("\n", "\r\n").encode(encoding)})
        expect(editor).to_have_value(content)
    expect(page.locator("#workshop-steps")).to_be_empty()
    expect(page.locator("#workshop-status")).to_be_empty()
    page.evaluate("""() => {
        window.showSaveFilePicker = async options => ({
            createWritable: async () => ({
                write: async text => window.saved = [options.suggestedName, text],
                close: async () => window.saved.push("closed")
            })
        });
    }""")
    editor.fill(content + "  ")
    save.click()
    assert page.evaluate("window.saved") == ["发包脚本.txt", content + "  ", "closed"]
    page.evaluate("""() => {window.showSaveFilePicker = async () => {throw new DOMException("", "AbortError")}}""")
    save.click()
    expect(page.locator("#notice")).to_be_hidden()
    page.locator("#workshop-file").set_input_files({"name": "bad.txt", "mimeType": "text/plain", "buffer": b"x\0y"})
    expect(page.locator("#notice")).to_contain_text("纯文本")
    expect(editor).to_have_value(content + "  ")
    assert [call for call in fixture.calls if call[0].startswith("workshop.")] == before


def workshop(page, fixture):
    text = page.locator("#workshop-text")
    result = page.locator("#workshop-status")
    steps = page.locator("#workshop-steps")
    run = page.locator("#workshop-run")
    stop = page.locator("#workshop-stop")
    page.evaluate("""() => {
        const rows = document.getElementById('packet-rows');
        const scan = rows.querySelectorAll.bind(rows);
        window.fixturePacketScans = 0;
        rows.querySelectorAll = (...args) => { window.fixturePacketScans++; return scan(...args); };
    }""")
    text.fill(WORKSHOP_TEXT)
    text.press("ArrowLeft")
    assert page.evaluate("window.fixturePacketScans") == 0
    page.wait_for_function("() => !busy")
    assert page.evaluate("""() => {
      const before = window.fixturePosted;
      window.fixturePoll();
      return window.fixturePosted === before;
    }""")

    rounds = page.locator("#workshop-rounds")
    interval = page.locator("#workshop-interval")
    assert page.evaluate("""() => {
      const r = document.getElementById('workshop-rounds').getBoundingClientRect();
      const iv = document.getElementById('workshop-interval').getBoundingClientRect();
      const btn = document.getElementById('workshop-run').getBoundingClientRect();
      return r.right <= iv.left && iv.right <= btn.left;
    }"""), "Rounds and interval inputs should be to the left of Send button"
    rounds.fill("3")
    interval.fill("1.5")

    before_panels = sum(command == "game.panels" for command, _, _ in fixture.calls)
    await_refresh = "async () => { await refresh(); await refresh(); }"
    page.evaluate(await_refresh)
    assert sum(command == "game.panels" for command, _, _ in fixture.calls) == before_panels

    run.click()
    expect(result).to_have_text("正在执行 · 已完成 0/3 轮")
    expect(steps).to_be_empty()
    expect(page.locator("#workshop-validate")).to_be_hidden()
    expect(page.locator("#workshop-import")).to_be_disabled()
    expect(text).to_be_disabled()
    expect(rounds).to_be_disabled()
    expect(interval).to_be_disabled()
    assert fixture.calls[-1][0] == "workshop.start" and fixture.calls[-1][1]["rounds"] == 3 and fixture.calls[-1][1]["roundInterval"] == 1.5
    expect(page.locator("#packet-clear-text")).to_be_disabled()
    page.evaluate("window.wxVisible(false)")
    page.wait_for_function("() => !busy && workshopStatusRequest === null")
    fixture.last_request = 0
    page.reload()
    page.locator("[data-tab=messages]").click()
    page.locator("#messages-tab-send").click()
    expect(result).to_have_text("正在执行 · 已完成 0/3 轮")
    expect(text).to_be_disabled()
    fixture.workshop.update(step=4, round=2, waiting="round", completedRounds=2)
    expect(result).to_have_text("正在执行 · 已完成 2/3 轮")
    fixture.workshop.update(step=3, round=3, waiting="battle")
    fixture.workshop["results"][1]["status"] = "done"
    fixture.workshop["results"][2]["status"] = "waiting"
    page.evaluate("async () => await readWorkshopStatus()")
    expect(result).to_have_text("正在执行 · 已完成 2/3 轮")
    expect(steps).to_be_empty()
    fixture.workshop.update(state="finished", step=4, waiting=None, completedRounds=3)
    fixture.workshop["results"][2]["status"] = "done"
    expect(result).to_have_text("执行完成 · 已完成 3/3 轮")
    expect(steps).to_be_empty()
    expect(page.locator("#workshop-validate")).to_be_visible()
    expect(page.locator("#workshop-import")).to_be_enabled()
    expect(text).to_be_enabled()
    expect(rounds).to_be_enabled()
    expect(interval).to_be_enabled()
    before_status = sum(command == "workshop.status" for command, _, _ in fixture.calls)
    page.evaluate(await_refresh)
    assert sum(command == "workshop.status" for command, _, _ in fixture.calls) == before_status

    text.fill(WORKSHOP_TEXT)
    run.click()
    expect(result).to_have_text("正在执行")
    stop.click()
    expect(result).to_have_text("已停止")
    expect(stop).to_be_hidden()

    run.click()
    expect(result).to_have_text("正在执行")
    page.evaluate("window.holdNext = 'workshop.status'; window.heldReply = null")
    page.wait_for_function("() => typeof window.heldReply === 'function'")
    switch_session(page, fixture, "fixture-workshop-next")
    page.evaluate("window.heldReply()")
    expect(result).to_have_text("")
    expect(steps).to_have_text("")
    expect(stop).to_be_hidden()
    expect(text).to_be_enabled()
    assert sum(command == "workshop.start" for command, _, _ in fixture.calls) == 3
    page.evaluate("delete document.getElementById('packet-rows').querySelectorAll")


def capture(page, fixture):
    page.locator("[data-tab=capture]").click()
    page.locator("#record").click()
    expect(page.locator("#record")).to_have_text("暂停采集")
    assert fixture.capturing
    fixture.capture_rows = [{"seq": 1, "timeMs": 1800000000000, **SUMMONER}]
    row = page.locator("#capture-rows").get_by_role("row").filter(has_text=SUMMONER["url"])
    expect(row).to_contain_text(SUMMONER["cls"])
    row.click()
    page.locator("#capture-copy").click()
    page.wait_for_function('typeof window.fixtureClipboard === "string"')
    assert page.evaluate("window.fixtureClipboard") == f'{SUMMONER["url"]}\t{SUMMONER["cls"]}'
    page.locator("#capture-fill").click()
    expect(page.locator("#game-panel-url")).to_have_value(SUMMONER["url"])
    expect(page.locator("#game-panel-cls")).to_have_value(SUMMONER["cls"])
    page.locator("#game-panel-open").click()
    expect(page.locator("#game-panel-status")).to_contain_text("已受理")
    page.locator("[data-tab=capture]").click()
    fixture.capture_rows.append({"seq": 2, "timeMs": 1800000001000, **GATE})
    page.locator("#capture-rows").get_by_role("row").filter(has_text=GATE["url"]).click()
    page.locator("#capture-open").click()
    page.locator("#capture-fill").click()
    expect(page.locator("#game-panel-url")).to_have_value(GATE["url"])
    expect(page.locator("#game-panel-cls")).to_have_value(GATE["cls"])
    page.locator("#game-panel-open").click()
    expect(page.locator("#game-panel-status")).to_contain_text("已受理")
    assert sum(c == "game.panel.open" and args == GATE for c, args, _ in fixture.calls) == 2
    page.locator("[data-tab=capture]").click()
    page.locator("#record").click()
    expect(page.locator("#record")).to_have_text("开始采集")
    assert not fixture.capturing
    expect(row).to_be_visible()
    page.locator("#capture-clear").click()
    expect(row).to_have_count(0)


def morph(page, fixture):
    page.locator("[data-tab=morph]").click()
    expect(page.get_by_role("heading", name="应用状态")).to_have_count(0)
    original = page.locator("#morph-rows").get_by_role("row").filter(has_text="初始测试")
    expect(original).to_contain_text("6044")
    search = page.locator("#morph-search")
    search.fill("未知内容")
    expect(original).to_have_count(0)
    search.fill("6044")
    expect(original).to_be_visible()
    search.clear()
    page.locator("#m-remark").fill("新规则")
    page.locator("#m-originalId").fill("5000")
    page.locator("#m-backpackId").fill("aola:6044")
    page.locator("#morph-add").click()
    expect(page.locator("#morph-rows")).to_contain_text("新规则")
    page.locator("#morph-enabled").check()
    page.locator("#morph-save").click()
    expect(page.locator("#morph-save")).to_be_disabled()
    assert fixture.morph["enabled"] and len(fixture.morph["rules"]) == 2
    page.locator("#morph-restore").click()
    expect(page.locator("#morph-enabled")).not_to_be_checked()
    assert not fixture.morph["enabled"] and len(fixture.morph["rules"]) == 2
    assert fixture.morph["rules"][1]["backpackId"] == "6044"
    expect(page.locator("#morph-models-summary")).to_contain_text("2 个模型")
    expect(page.locator('#morph-backpack-options option[value="custom:my_pet"]')).to_have_count(1)
    expect(page.locator('#morph-fight-options option[value="aoqi:6592@scene"]')).to_have_count(1)
    expect(page.locator('#morph-poster-options option[value="aoqi:7600"]')).to_have_count(1)
    page.locator("#poster-import summary").click()
    file = io.BytesIO()
    # Exercise image imports larger than the ordinary 512 KiB IPC envelope.
    image = Image.frombytes("RGB",(512,512),random.Random(7600).randbytes(512*512*3))
    image.putpixel((0,0),(20,40,60))
    image.save(file, format="WEBP", lossless=True)
    page.locator("#poster-file").set_input_files({"name":"poster.webp","mimeType":"image/webp","buffer":file.getvalue()})
    page.locator("#poster-target").fill("custom:paint")
    page.locator("#poster-install").click()
    expect(page.locator("#m-spskiId")).to_have_value("custom:paint")
    expect(page.locator('#morph-poster-options option[value="custom:paint"]')).to_have_count(1)
    for value, expected in [("aola:6045","6045"),("aoqi:7600","aoqi:7600"),("aoqi:7600@static","aoqi:7600@static")]:
        assert page.evaluate("v => formRule({originalId:1,spskiId:v}).spskiId",value) == expected
    page.locator("#m-originalId").fill("5512")
    page.locator("#m-spskiId").fill("../bad")
    page.locator("#morph-add").click()
    expect(page.locator("#notice")).to_contain_text("模型引用无效")
    page.locator("#m-spskiId").fill("aoqi:7600@static")
    reads = sum(cmd == "morph.models.list" for cmd, _, _ in fixture.calls)
    page.locator("#morph-models-refresh").click()
    page.locator("#morph-models-open").click()
    assert sum(cmd == "morph.models.list" for cmd, _, _ in fixture.calls) > reads
    assert any(cmd == "morph.models.openDir" for cmd, _, _ in fixture.calls)
    page.locator("#m-originalId").fill("5512")
    page.locator("#m-backpackId").fill("../bad")
    page.locator("#morph-add").click()
    expect(page.locator("#notice")).to_contain_text("模型引用无效")
    page.locator("#m-backpackId").fill("aoqi:6592")
    page.locator("#m-fightId").fill("aoqi:6592@scene")
    page.locator("#morph-add").click()
    page.locator("#morph-save").click()
    expect(page.locator("#morph-save")).to_be_disabled()
    assert any(row["originalId"] == "5512" and row["backpackId"] == "aoqi:6592"
               and row["fightId"] == "aoqi:6592@scene" and row["spskiId"] == "aoqi:7600@static" for row in fixture.morph["rules"])
    assert page.locator("#morph .table-scroll, #morph .morph-entry-scroll").evaluate_all(
        "els => els.every(el => el.scrollWidth <= el.clientWidth)"
    ), "Morph table and form should fit at 800px with a namespaced target"
    page.locator("#morph-import").click()
    page.locator("#morph-json").fill('{"skins":[{"originalId":5099,"fightId":6000,"remark":"旧配置"}]}')
    page.locator("#morph-import-apply").click()
    imported = page.locator("#morph-rows").get_by_role("row").filter(has_text="旧配置")
    expect(imported).to_contain_text("6000")
    imported.click()
    page.locator("#morph-remove").click()
    expect(imported).to_have_count(0)


def enemy_pet(slot, name, hp, abilities):
    return {
        "uqi": 87 + slot, "slotId": slot, "raceId": 124891, "viewId": 124891, "name": name,
        "level": 100, "currentHp": hp, "maximumHp": 701,
        "abilities": [{"name": stat, "total": total} for stat, total in abilities.items()],
        "skills": [{"id": 88, "name": "离线招式", "pp": 13, "cd": 2}],
    }


def opponent(owner, pets):
    return {"state": "active", "battleUniqueId": f"fixture-{owner}", "selfPmmId": 700,
            "lastCommand": "2401", "enemy": {"pmmId": owner, "pets": pets}}


def assert_enemy_grid_fits(enemy):
    assert enemy.evaluate("""grid => {
      const columns = getComputedStyle(grid).gridTemplateColumns.split(" ");
      const rects = [...grid.children].map(card => card.getBoundingClientRect());
      const root = document.documentElement;
      return columns.length === 6 && rects.length === 6 &&
        rects.every((rect, index) => rect.top === rects[0].top &&
          Math.abs(rect.width - rects[0].width) < 1 &&
          (index === 0 || rect.left >= rects[index - 1].right)) &&
        grid.scrollWidth <= grid.clientWidth && root.scrollWidth <= root.clientWidth;
    }"""), f"Six enemy cards must fit at viewport {enemy.page.viewport_size}"


def battle(page, fixture):
    enemy = page.locator("#enemy-pets")
    cards = enemy.locator(".enemy-pet")
    summary = page.locator("#enemy-summary")
    rows = summary.locator(".enemy-summary-row")
    first = enemy_pet(1, "离线敌宠甲", 234, {"攻击": 300, "特攻": 220, "防御": 100, "特防": 180, "速度": 215})
    first["loadout"] = {
        "equipment": {"state": "known", "items": [{"id": 10227, "details": "夹具装备详情"}, {"id": 0}]},
        "soul-card": {"state": "known", "items": [{"id": 1}, {"id": 0}]},
        "soul-artifact": {"state": "invalid", "items": []},
        "crystal-key": {"state": "notProvided", "items": []},
    }
    second = enemy_pet(2, "离线敌宠乙", 413, {"攻击": 180, "特攻": 90, "防御": 170, "特防": 240})
    fixture.battle = opponent(-101, [first, second])
    page.locator("[data-tab=battle]").click()
    enemy_button = page.locator("#battle-enemy")
    own_button = page.locator("#battle-own")
    expect(enemy_button).to_have_attribute("aria-pressed", "true")
    own_button.click()
    expect(enemy).to_have_text("等待可识别的己方阵容")
    enemy_button.click()
    expect(page.locator("#battle")).not_to_contain_text("战斗记录")
    page.locator("#battle-attributes").click()
    expect(cards).to_have_count(2)
    for text in ("离线敌宠甲", "Lv.100 · 槽1", "HP: 234/701", "离线招式 13/2"):
        expect(cards.first).to_contain_text(text)
    for text in ("普攻: 300", "特攻: 220", "普防: 100", "特防: 180", "速度: 215"):
        expect(rows.first).to_contain_text(text)
    for group in (enemy, summary):
        expect(group.locator(".top-atk")).to_have_text([re.compile("离线敌宠甲")])
        expect(group.locator(".top-def")).to_have_text([re.compile("离线敌宠乙")])
    page.wait_for_function("""() => document.querySelector('#enemy-pets .enemy-avatar')?.naturalWidth > 0""")

    fixture.battle = opponent(-101, [
        first, second,
        enemy_pet(3, "离线敌宠丙", 390, {"普攻": 210, "特攻": 310, "普防": 265, "特防": 145}),
        enemy_pet(4, "长名字换行检查离线敌宠丁", 398, {"攻击": 490, "特攻": 15, "防御": 340, "特防": 30}),
        enemy_pet(5, "离线敌宠戊", 320, {"普攻": 0}),
        enemy_pet(6, "离线敌宠己", None, {}),
    ])
    expect(cards).to_have_count(6)
    expect(rows).to_have_count(6)
    expect(enemy).to_have_class("enemy-grid")
    assert_enemy_grid_fits(enemy)
    for group in (enemy, summary):
        expect(group.locator(".top-atk")).to_have_count(2)
        expect(group.locator(".top-def")).to_have_count(2)
        both = group.locator(".top-atk.top-def")
        expect(both).to_contain_text("离线敌宠丙")
        expect(both).to_have_css("border-top-color", "rgb(220, 38, 38)")
        expect(both).to_have_css("box-shadow", re.compile(r"rgb\(37, 99, 235\).*inset"))
    expect(rows.nth(4)).to_contain_text("普攻: 0")
    expect(rows.nth(5)).to_contain_text("普攻: —")

    # Leave room for the window frame at 125% display scaling (800x1000 physical pixels).
    viewport = page.viewport_size
    page.set_viewport_size({"width": 624, "height": 760})
    assert_enemy_grid_fits(enemy)
    roster = fixture.battle["enemy"]["pets"]
    summons = [enemy_pet(8, "召唤甲", 101, {}), enemy_pet(9, "召唤乙", 202, {})]
    own = enemy_pet(0, "己方首发", 530, {"攻击": 11, "特攻": 12})
    own["loadout"] = first["loadout"]
    ally = enemy_pet(3, "己方召唤", 271, {"攻击": 16, "特攻": 21})
    fixture.battle = {**opponent(-101, roster + summons), "own": {"pmmId": 700, "pets": [own, ally]}}
    expect(cards).to_have_count(8)
    expect(rows).to_have_count(8)
    expect(cards.first).to_contain_text("HP: 234/701")
    expect(cards.nth(6)).to_contain_text("召唤甲")
    expect(cards.last).to_contain_text("HP: 202/701")
    assert enemy.evaluate("""grid => grid.children[6].offsetTop > grid.children[0].offsetTop &&
      grid.scrollWidth <= grid.clientWidth""")
    own_button.click()
    expect(own_button).to_have_attribute("aria-pressed", "true")
    expect(enemy_button).to_have_attribute("aria-pressed", "false")
    expect(cards).to_have_count(2)
    expect(rows).to_have_count(2)
    expect(cards.first).to_contain_text("HP: 530/701")
    expect(summary.locator(".top-atk")).to_contain_text("己方召唤")
    expect(enemy).not_to_contain_text("离线敌宠")
    fixture.battle = {**fixture.battle, "own": {"pmmId": 700, "pets": [{**own, "currentHp": 310}]}}
    expect(cards).to_have_count(1)
    expect(cards.first).to_contain_text("HP: 310/701")
    page.locator("#battle-config").click()
    expect(cards.first.locator(".enemy-config-row img")).to_have_count(2)
    expect(summary).to_have_count(0)
    enemy_button.click()
    expect(page.locator("#battle-config")).to_have_attribute("aria-pressed", "true")
    expect(cards).to_have_count(8)
    expect(cards.last).to_contain_text("召唤乙")
    fixture.battle = opponent(-101, roster)
    expect(cards).to_have_count(6)
    assert_enemy_grid_fits(enemy)
    expect(summary).to_have_count(0)
    expect(enemy.locator(".top-atk.top-def")).to_contain_text("离线敌宠丙")
    for text in ("装备", "魂卡", "魂器", "晶钥", "#0", "#10227", "离线招式"):
        expect(enemy).not_to_contain_text(text)
    config = cards.first.locator(".enemy-config-row")
    expect(config.locator("img")).to_have_count(2)
    icon = config.locator('img[src$="/equipment/10227.png"]')
    expect(icon).to_have_attribute("title", "装备 · 鹿鸣仙风王者战剑LV3\n夹具装备详情")
    expect(icon).to_have_attribute("alt", "鹿鸣仙风王者战剑LV3")
    expect(config.locator('img[src$="/soul-card/1.png"]')).to_have_attribute("title", re.compile(r"^魂卡 · .+"))
    expect(cards.nth(1).locator(".enemy-config-row")).to_have_text("暂无配置")
    page.wait_for_function("""() => document.querySelector('#enemy-pets .enemy-config-row img')?.naturalWidth > 0""")
    page.set_viewport_size(viewport)

    own_button.click()
    fixture.battle = {"state": "ended", "own": None, "enemy": None}
    expect(enemy).to_have_text("战斗已结束")
    fixture.battle = opponent(701, [enemy_pet(1, "换局敌宠", 413, {})])
    switch_session(page, fixture, "fixture-pvp")
    expect(enemy_button).to_have_attribute("aria-pressed", "true")
    page.locator("#battle-attributes").click()
    expect(enemy).to_contain_text("换局敌宠")
    expect(enemy).to_contain_text("HP: 413/701")
    expect(enemy).not_to_contain_text("离线敌宠甲")
    expect(page.locator("#battle .top-atk, #battle .top-def")).to_have_count(0)

    fixture.battle = None
    switch_session(page, fixture, "fixture-spectator")
    expect(enemy).to_have_text("等待可识别的敌方阵容")
    expect(enemy).not_to_have_class(re.compile(r"\benemy-grid\b"))
    expect(summary).to_have_count(0)


def local_file(route):
    url = urlsplit(route.request.url)
    if route.request.url == PANEL_URL:
        return route.fulfill(path=PANEL, content_type="text/html; charset=utf-8")
    if url.netloc == "wx.localhost":
        if url.path == "/battle-assets/names.json":
            return route.fulfill(path=ASSETS / "names.json", content_type="application/json")
        if url.path in {"/battle-assets/pet/124891.png", "/battle-assets/equipment/10227.png",
                        "/battle-assets/soul-card/1.png"}:
            return route.fulfill(path=ASSETS / url.path.removeprefix("/battle-assets/"), content_type="image/png")
    return route.abort()


def presentation(page, fixture):
    page.locator("[data-tab=settings]").click()
    expect(page.get_by_role("checkbox", name="隐藏公告")).to_have_count(0)
    expect(page.get_by_role("checkbox", name="跳过万域之潮出招演出")).to_have_count(0)
    damage = page.locator("#setting-hideBattleDamage")
    healing = page.locator("#setting-hideBattleHealing")
    attack = page.get_by_role("checkbox", name="跳过出手动画")
    replacement = page.get_by_role("checkbox", name="跳过替换动画及替换特效")
    normal_fps = page.get_by_role("checkbox", name="选技能时恢复原版帧率（防回合倒计时过快）")
    spine = page.get_by_role("checkbox", name="启用 H5 原生高清模型 (Spine)")
    expect(spine).not_to_be_checked()
    spine.check()
    assert fixture.display["enableH5NativeSpine"] is True
    fixture.spine_forced_off = True
    expect(spine).to_be_disabled()
    expect(spine).not_to_be_checked()
    fixture.spine_forced_off = False
    expect(spine).to_be_checked()
    spine.uncheck()
    backpack_effects = page.get_by_role("checkbox", name="背包列表精简特效")
    expect(backpack_effects).not_to_be_checked()
    backpack_effects.check()
    expect(backpack_effects).to_be_checked()
    assert fixture.display["simplifyBackpackListEffects"] is True
    expect(normal_fps).to_be_checked()
    normal_fps.uncheck()
    expect(normal_fps).not_to_be_checked()
    expect(normal_fps).to_be_enabled()
    assert fixture.display["battleInputNormalFps"] is False
    damage.check()
    expect(damage).to_be_checked()
    expect(healing).not_to_be_checked()
    healing.check()
    attack.check()
    expect(attack).to_be_checked()
    expect(replacement).not_to_be_checked()
    replacement.check()
    expect(replacement).to_be_checked()
    expect(attack).to_be_checked()
    attack.uncheck()
    expect(attack).not_to_be_checked()
    expect(replacement).to_be_checked()
    expect(damage).to_be_checked()
    auto = page.locator("#native-auto")
    auto.check()
    expect(page.locator("#auto-status")).to_contain_text("已开启")
    page.locator("#background-choose").click()
    expect(page.locator("#background-status")).to_contain_text("960×560")
    page.locator("#background-clear").click()
    expect(page.locator("#background-status")).to_have_text("使用游戏背景")
    assert fixture.display == {"battleInputNormalFps": False, "hideBattleDamage": True,
                               "hideBattleHealing": True, "skipBattleAnimations": False,
                               "skipPetSwitchAnimations": True, "simplifyBackpackListEffects": True,
                               "enableH5NativeSpine": False}


def theme_persistence(page, fixture):
    chooser = page.locator("#theme-choice")
    apply = page.locator("#theme-apply")
    status = page.locator("#theme-status")
    fixture.theme_status = "WaitingBattleEnd"
    chooser.select_option("10")
    apply.click()
    expect(status).to_contain_text("待战斗结束")
    assert fixture.theme == 10

    page.evaluate("window.wxVisible(false)")
    page.wait_for_function("() => !busy")
    fixture.theme_status = "NotReady"
    fixture.last_request = 0
    page.reload()
    page.locator("[data-tab=settings]").click()
    expect(status).to_contain_text("等待游戏控制栏")
    expect(chooser).to_have_value("10")

    switch_session(page, fixture, "fixture-theme-next")
    expect(status).to_contain_text("等待游戏控制栏")
    expect(chooser).to_have_value("10")
    fixture.applied_theme = 10
    fixture.theme_status = "Applied"
    expect(status).to_contain_text("当前主题 10")
    expect(chooser).to_have_value("10")

    fixture.theme_status = "NotReady"
    chooser.select_option("0")
    apply.click()
    expect(status).to_contain_text("等待游戏控制栏")
    switch_session(page, fixture, "fixture-theme-default")
    expect(status).to_contain_text("等待游戏控制栏")
    expect(chooser).to_have_value("0")
    assert [args["themeId"] for cmd, args, _ in fixture.calls if cmd == "theme.apply"] == [10, 0]


def render_enhancement(page, fixture):
    bitmap, rcas = page.locator("#bitmap-upscale"), page.locator("#rcas-sharpness")
    status = page.locator("#render-enhance-status")
    expect(bitmap).to_have_value("easu")
    expect(rcas).to_have_value("off")
    page.evaluate("window.holdNext = 'render.upscale.set'; window.heldReply = null")
    bitmap.select_option("pixel")
    page.wait_for_function("typeof window.heldReply === 'function' && !window.holdNext")
    expect(bitmap).to_be_disabled()
    expect(rcas).to_be_disabled()
    page.evaluate("window.heldReply()")
    expect(status).to_have_text("已保存")
    expect(bitmap).to_have_value("pixel")
    assert fixture.bitmap_upscale == "pixel"
    bitmap.select_option("off")
    expect(bitmap).to_be_enabled()
    assert fixture.bitmap_upscale == "off"
    for preset in ("low", "medium"):
        rcas.select_option(preset)
        expect(rcas).to_be_enabled()
        assert fixture.rcas_sharpness == preset
    for control, cmd, rejected, previous in [
        (bitmap, "render.upscale.set", "easu", "off"),
        (rcas, "render.rcas.set", "low", "medium"),
    ]:
        fixture.reject_render = cmd
        control.select_option(rejected)
        expect(control).to_have_value(previous)
        expect(status).to_have_text("设置写入失败")
    assert (fixture.bitmap_upscale, fixture.rcas_sharpness) == ("off", "medium")
    assert page.locator("#settings").evaluate("el => el.scrollWidth <= el.clientWidth")
    assert page.evaluate("innerWidth === 800 && innerHeight === 1000 && document.documentElement.scrollWidth <= innerWidth")


def main():
    fixture = Fixture()
    with sync_playwright() as runtime:
        browser = runtime.chromium.launch(channel="msedge", headless=True,
                                          args=["--disable-background-networking", "--no-proxy-server", "--disable-gpu"])
        context = browser.new_context(offline=True, locale="zh-CN", viewport={"width": 800, "height": 1000})
        context.route("**/*", local_file)
        context.expose_function("fixtureRequest", fixture.request)
        context.add_init_script(BRIDGE)
        page = context.new_page()
        page.on("pageerror", lambda error: fixture.errors.append(str(error)))
        page.goto(PANEL_URL)
        expect(page.locator("#session")).to_have_text("fixture-one")
        patch_note = page.locator("#patch-version-note")
        expect(patch_note).to_be_hidden()
        fixture.patch_mismatches = [{"resource": "battle", "officialVersion": "261127000000000",
                                     "localVersion": "261112849126071"}]
        expect(patch_note).to_contain_text("检测到官方 petfightnew 已更新至 261127000000000")
        fixture.patch_mismatches = [{"resource": "traitUpgrade", "officialVersion": "20261231001",
                                     "localVersion": "20261230001"}]
        expect(patch_note).to_contain_text("检测到官方 petcard2levelup 已更新至 20261231001")
        fixture.patch_mismatches = [{"resource": "traitBag", "officialVersion": "20261231002",
                                     "localVersion": "20261230001"}]
        expect(patch_note).to_contain_text("检测到官方 petcard2package 已更新至 20261231002")
        expect(patch_note).to_contain_text("sync-weekly-swfs.ps1")
        fixture.patch_mismatches = []
        expect(patch_note).to_be_hidden()
        capture(page, fixture)
        morph(page, fixture)
        packets(page, fixture)
        battle(page, fixture)
        presentation(page, fixture)
        render_enhancement(page, fixture)
        scale = page.locator("#window-scale")
        expect(scale).to_have_value("1.5")
        assert page.locator("#settings").evaluate("el => el.scrollWidth <= el.clientWidth")
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
        scale.select_option("1.75")
        expect(page.locator("#window-scale-status")).to_contain_text("1680 × 980")
        expect(scale).to_have_value("1.75")
        assert fixture.window_scale == 1.75
        for rate in (120, 90, 60):
            page.locator("#frame-rate").select_option(str(rate))
            expect(page.locator("#frame-rate-status")).to_have_text(f"当前播放目标 {rate} FPS")
            assert fixture.frame_rate == rate
        theme_persistence(page, fixture)
        page.locator("[data-tab=messages]").click()
        page.locator("#messages-tab-send").click()
        page.get_by_role("button", name="召唤师").click()
        expect(page.locator("#game-panel-status")).to_contain_text("已受理")
        page.locator("#workshop-text").fill("#time = 0.5 | #wait")
        page.locator("#workshop-validate").click()
        expect(page.locator("#workshop-status")).to_have_text("校验通过")
        expect(page.locator("#workshop-steps")).to_contain_text("等待 0.5 秒")
        expect(page.locator("#workshop-steps")).to_contain_text("等待退场")
        workshop_files(page, fixture)
        expect(page.locator("#own-bag-action")).to_be_hidden()
        page.locator("#workshop-text").fill('#send={"id":13,"cmd":"1212","param":{}}|')
        page.locator("#workshop-validate").click()
        page.locator("#own-bag-read").click()
        expect(page.locator("#own-bag-status")).to_contain_text("已核对当前背包，共 1 只")
        assert not any(cmd == "workshop.start" for cmd, _, _ in fixture.calls)
        assert not any(cmd == "workshop.status" for cmd, _, _ in fixture.calls)
        workshop(page, fixture)
        page.locator("[data-tab=lineups]").click()
        expect(page.locator("#lineup-pets")).to_contain_text("个体 80")
        page.locator("#lineup-read").click()
        expect(page.locator("#lineup-read")).to_be_enabled()
        assert any(cmd == "lineups.refresh" for cmd, _, _ in fixture.calls)
        start = len(fixture.calls)
        page.locator("#scan-all").click()
        expect(page.locator("#scan-summary")).to_contain_text("去重后 2 只")
        expect(page.locator("#scan-summary")).to_contain_text("背包一致 1 件")
        page.locator("#scan-search").fill("仓库亚比")
        expect(page.locator("#scan-list")).to_contain_text("普通 / 精英 / GQ / 展示")
        page.locator("#scan-search").fill("")
        page.locator("#scan-kind").select_option("魂器")
        expect(page.locator("#scan-list")).to_contain_text("1:Lv.6 / 1:Lv.6")
        expect(page.locator("#scan-list")).to_contain_text("4:Lv.2")
        page.locator("#lineup-name").fill("跨号")
        page.locator("#template-save").click()
        expect(page.locator("#templates")).to_have_value("跨号")
        page.locator("#template-preview").click()
        expect(page.locator("#template-rows")).to_contain_text("2×6/2×6")
        expect(page.locator("#template-rows")).to_contain_text("推荐个体 81 · 装备一致")
        expect(page.locator("#template-rows select")).to_have_value("81")
        expect(page.locator("#scan-report")).to_be_hidden()
        page.locator("#template-rows select").select_option("82")
        expect(page.locator("#template-rows select")).to_have_value("82")
        expect(page.locator("#template-rows")).to_contain_text("魂卡数量满足")
        expect(page.locator("#template-summary")).to_contain_text("0 个需处理")
        assert not any(c in ("lineups.save", "lineups.restore") for c, _, _ in fixture.calls[start:])
        page.locator("#lineup-name").fill("双槽")
        page.locator("#lineup-save").click()
        page.locator("#lineup-restore").click()
        expect(page.locator("#lineup-status")).to_have_text("顺序已回读")
        assert not fixture.errors, fixture.errors
        browser.close()
    print("PASS panel capture, morph rules, message tabs, workshop, enemy slots, render enhancement, themes and lineups")


if __name__ == "__main__":
    main()
