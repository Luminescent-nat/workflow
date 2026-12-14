#!/usr/bin/env python3
"""Auto flows 2.1.0 task-room Windows desktop smoke driver.

Drives the REAL desktop app (Tauri + WebView2) over CDP with Python playwright.
Everything goes through the public IPC surface exactly as the UI does — no helper
bypasses app policy. Isolation: temporary APPDATA (app data dir), temporary
WebView2 profile, temporary registered workspace. No writes to user projects.

Model calls in the default mode hit a local loopback fixture (zero cost, real
Claude Code processes). A paid tiny guided run is double opt-in:
  --live AND env AUTOFLOWS_QA_LIVE=1  (Claude Code qwen4-max[1m] via @local only,
  <= 0.50 USD, <= 90k tokens, 1 attempt, <= 90 s per stage).

Usage:
  python -I desktop_smoke.py --exe <path-to-auto-flows.exe> [--scenarios a,b,c]
                             [--idle] [--live] [--keep]

Scenarios: sanity, legacy, automatic, guided, followup, errors, sanitize, delete
Optional:  idle (300 s guided gate timeout, slow), live (paid, double opt-in).
Artifacts stay under %TEMP%/autoflows-qa-*; only this driver and the fixture are
regression sources. Exit code 0 = all executed checks passed.
"""
import argparse
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import uuid
from pathlib import Path

from playwright.sync_api import sync_playwright

HERE = Path(__file__).resolve().parent
FIXTURE = HERE / "fixtures" / "room-provider.mjs"
PROVIDER_KEY = "sk-qa-fixture-secret-9f3c2b"  # fake key; must never persist in evidence
ROOM_EVENT_KEYS = {"seq", "node_id", "kind", "text", "at", "delivery"}
ROOM_KEYS = {"events", "can_send", "waiting_node", "gates", "assignments", "stopping"}
KINDS = {"activity", "output", "user", "decision"}
DELIVERY = {"queued", "included", "unused", None}
TERMINAL = ("passed", "failed", "budget_exceeded", "interrupted")


def same_path(a, b):
    """Exact Windows path equality (case-insensitive, separator/`.`-normalized)."""
    return os.path.normcase(os.path.normpath(str(a))) == os.path.normcase(os.path.normpath(str(b)))


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Qa:
    def __init__(self, exe: Path, keep: bool):
        self.exe = exe
        self.keep = keep
        self.root = Path(tempfile.gettempdir()) / f"autoflows-qa-{uuid.uuid4().hex[:8]}"
        # 临时 APPDATA 根；AUTOFLOWS_DATA_DIR 是最终数据根（后端不再追加 auto-flows），fail-closed。
        self.appdata = self.root / "appdata"
        self.data_dir = self.appdata / "auto-flows"
        self.project = self.root / "project"
        self.fixture_dir = self.root / "fixture"
        self.results = []  # (scenario, name, ok, detail)
        self.app = None
        self.fixture = None
        self.page = None
        self.pw = None
        self.browser = None
        self.port = None
        self.room_supported = None
        self.room_blocker_err = ""

    # ---------- infrastructure ----------
    def setup(self):
        for d in (self.data_dir, self.fixture_dir):
            d.mkdir(parents=True)
        for n in ("alpha", "beta", "gamma"):
            (self.project / n).mkdir(parents=True)
        (self.project / "verify.cjs").write_text(
            "const fs=require('fs'),a=require('assert/strict');"
            "for(const d of ['alpha','beta','gamma'])"
            "a.ok(fs.readFileSync(d+'/delivery.txt','utf8').startsWith('ready:'),d);",
            encoding="utf-8",
        )
        self.fixture = subprocess.Popen(
            ["node", str(FIXTURE), str(self.fixture_dir), str(self.project)],
            stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
        )
        for _ in range(150):
            pf = self.fixture_dir / "port"
            if pf.exists():
                self.port = int(pf.read_text())
                break
            time.sleep(0.1)
        if self.port is None:
            raise RuntimeError("fixture server did not start: " + self.fixture.stderr.read().decode(errors="replace"))
        cdp = free_port()
        env = os.environ.copy()
        # 不把宿主 CLI 会话（Claude Code/Codex 等）的环境变量带入被测应用：
        # messaging socket/token、ANTHROPIC_*、CLAUDE_CONFIG_DIR 会改变 CLI 行为，
        # 并可能经 @local 配置快照进入运行证据。后端会按节点自行注入所需变量。
        for key in list(env):
            if key.upper().startswith(("ANTHROPIC_", "CLAUDE", "CODEX_", "KIMI_", "OPENAI_")):
                env.pop(key, None)
        env["APPDATA"] = str(self.appdata)
        env["LOCALAPPDATA"] = str(self.root / "localappdata")
        env["AUTOFLOWS_DATA_DIR"] = str(self.data_dir)
        env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = f"--remote-debugging-port={cdp}"
        env["WEBVIEW2_USER_DATA_FOLDER"] = str(self.root / "webview2")
        env.pop("AUTOFLOWS_LIVE_TEAM", None)
        self.app = subprocess.Popen([str(self.exe)], env=env,
                                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.pw = sync_playwright().start()
        deadline = time.time() + 60
        last_err = None
        while time.time() < deadline:
            try:
                self.browser = self.pw.chromium.connect_over_cdp(f"http://127.0.0.1:{cdp}")
                for ctx in self.browser.contexts:
                    for pg in ctx.pages:
                        try:
                            if pg.evaluate("!!window.__TAURI_INTERNALS__"):
                                self.page = pg
                                break
                        except Exception:
                            continue
                    if self.page:
                        break
                if self.page:
                    break
                self.browser.close()
            except Exception as e:  # noqa: BLE001 - retry until app window is up
                last_err = e
            time.sleep(0.5)
        if not self.page:
            raise RuntimeError(f"CDP page not reachable: {last_err}")
        # WebView2 先注入 IPC 再导航；about:blank 的 null origin 会被 Tauri 拒绝。
        info = None
        deadline = time.time() + 60
        while time.time() < deadline:
            try:
                if self.page.url not in ("about:blank", ""):
                    info = self.ok("app_info")
                    break
            except Exception:
                pass
            time.sleep(0.5)
        if info is None:
            raise RuntimeError("app_info 在导航完成后仍不可达")
        # 任何用户数据写入（含 seed_legacy）之前硬 fail-closed：必须精确等于本临时根。
        if not same_path(info["data_dir"], self.data_dir):
            raise RuntimeError(
                f"隔离失败（fail closed），拒绝写入真实用户数据: "
                f"app_info.data_dir={info['data_dir']} 期望={self.data_dir}")
        self.seed_legacy()
        self.register()

    def teardown(self):
        # 只关闭本驱动拥有的 app/fixture 进程树；不触碰用户既有进程。
        owned = [(name, proc) for name, proc in (("app", self.app), ("fixture", self.fixture)) if proc]
        for _, proc in owned:
            if proc.poll() is None:
                subprocess.run(["taskkill", "/T", "/F", "/PID", str(proc.pid)],
                               capture_output=True)
        for name, proc in owned:
            try:
                proc.wait(timeout=10)
            except Exception:
                pass
            if proc.poll() is None:
                print(f"  [cleanup] 警告：自有 {name} 进程 pid {proc.pid} 仍在运行")
        try:
            if self.browser:
                self.browser.close()
        except Exception:
            pass
        try:
            if self.pw:
                self.pw.stop()
        except Exception:
            pass
        if self.keep:
            print(f"[keep] artifacts: {self.root}")
        else:
            shutil.rmtree(self.root, ignore_errors=True)

    def invoke(self, cmd, args=None):
        res = self.page.evaluate(
            """async ([cmd, args]) => {
                try { return { ok: await window.__TAURI_INTERNALS__.invoke(cmd, args ?? {}) }; }
                catch (e) { return { err: String(e && e.message ? e.message : e) }; }
            }""",
            [cmd, args or {}],
        )
        return res

    def ok(self, cmd, args=None):
        res = self.invoke(cmd, args)
        if "err" in res:
            raise AssertionError(f"IPC {cmd} failed: {res['err']}")
        return res["ok"]

    def check(self, scenario, name, cond, detail=""):
        self.results.append((scenario, name, bool(cond), str(detail)[:400]))
        mark = "PASS" if cond else "FAIL"
        print(f"  [{mark}] {scenario}: {name}" + (f" :: {str(detail)[:200]}" if not cond else ""))
        return bool(cond)

    # ---------- fixtures / helpers ----------
    def seed_legacy(self):
        run_dir = self.data_dir / "deliveries" / "legacy-0001"
        run_dir.mkdir(parents=True)
        agent = {"tool": "claude", "provider_id": "old", "model": None, "instructions": "",
                 "input_price_per_million": 0, "output_price_per_million": 0}
        legacy = {
            "id": "legacy-0001", "title": "旧记录", "objective": "旧目标",
            "workspace_id": "old-ws", "workspace_path": str(self.project),
            "acceptance_criteria": ["旧标准"], "verification_command": None,
            "leader": agent, "worker": agent, "reviewer": agent,
            "budget": {"max_tokens": None, "max_cost_usd": None, "max_attempts": 1, "stage_timeout_secs": 60},
            "status": "passed", "current_attempt": 1,
            "created_at": "2026-01-01T00:00:00+08:00", "updated_at": "2026-01-01T00:01:00+08:00",
            "started_at": "2026-01-01T00:00:00+08:00", "finished_at": "2026-01-01T00:01:00+08:00",
            "plan": None, "attempts": [],
            "usage": {"input_tokens": 0, "output_tokens": 0, "total_tokens": 0,
                      "reported": False, "breakdown_reported": False, "reported_cost_usd": None},
            "estimated_cost_usd": None, "usage_complete": False, "cost_complete": False,
            "error": None, "initial_head": None, "final_head": None,
            "initial_diff": "", "final_diff": "",
        }  # note: no interaction field, no room.json sidecar — pre-2.1.0 history
        (run_dir / "run.json").write_text(json.dumps(legacy, ensure_ascii=False), encoding="utf-8")

    def register(self):
        self.ok("upsert_provider", {"provider": {
            "id": "qa-claude", "tool": "claude", "name": "QA loopback",
            "base_url": f"http://127.0.0.1:{self.port}", "key": PROVIDER_KEY,
            "model": None, "wire_api": None, "active": False,
        }})
        self.ok("upsert_workspace", {"workspace": {
            "id": "qa-ws", "name": "QA temp project", "project_path": str(self.project),
            "tool": "claude", "provider_id": None, "claude_provider_id": "qa-claude",
            "codex_provider_id": None, "kimi_provider_id": None, "model": None,
        }})

    def design(self, provider="qa-claude", model="fixture-model"):
        def node(nid, role, directory):
            return {"id": nid, "name": nid, "role": role, "x": 0, "y": 0,
                    "directory": directory, "external": None,
                    "agent": {"tool": "claude", "provider_id": provider, "model": model,
                              "instructions": "", "input_price_per_million": 0,
                              "output_price_per_million": 0}}
        return {
            "nodes": [node("chief", "leader", ""), node("alpha", "worker", "alpha"),
                      node("beta", "worker", "beta"), node("gamma", "worker", "gamma"),
                      node("audit", "reviewer", "")],
            "edges": [{"from": "chief", "to": "alpha"}, {"from": "chief", "to": "beta"},
                      {"from": "alpha", "to": "gamma"}, {"from": "beta", "to": "gamma"},
                      {"from": "gamma", "to": "audit"}],
            "verification_command": "node verify.cjs",
            "budget": {"max_tokens": 90_000, "max_cost_usd": 0.5,
                       "max_attempts": 1, "stage_timeout_secs": 90},
        }

    def publish(self, tag, interaction=None, provider="qa-claude", model="fixture-model"):
        args = {"workspaceId": "qa-ws",
                "objective": f"{tag} 在各自目录写 delivery.txt，内容以 ready: 开头并带上收到的标记。不要修改 verify.cjs。",
                "design": self.design(provider, model)}
        if interaction is not None:
            args["interaction"] = interaction
        return self.ok("publish_team_task", args)

    def run_file(self, run_id):
        # Use the same reader as the UI: a Python read handle can block atomic
        # replacement of an active run.json on Windows.
        return next((r for r in self.ok("list_delivery_runs") if r["id"] == run_id), None)

    def room(self, run_id):
        return self.ok("task_room", {"runId": run_id})

    def wait_terminal(self, run_id, timeout=200):
        deadline = time.time() + timeout
        while time.time() < deadline:
            run = self.run_file(run_id)
            if run and run["status"] in ("passed", "failed", "budget_exceeded", "interrupted"):
                return run
            time.sleep(0.4)
        raise AssertionError(f"run {run_id} not terminal within {timeout}s; status={run and run['status']}")

    def wait_room(self, run_id, pred, timeout=90):
        deadline = time.time() + timeout
        room = None
        while time.time() < deadline:
            room = self.room(run_id)
            if pred(room):
                return room
            run = self.run_file(run_id)
            if run and run["status"] in ("passed", "failed", "budget_exceeded", "interrupted"):
                raise AssertionError(f"run ended ({run['status']}: {run.get('error')}) before room condition")
            time.sleep(0.3)
        raise AssertionError(f"room condition not met within {timeout}s; last={json.dumps(room, ensure_ascii=False)[:300]}")

    def requests(self, tag=None):
        p = self.fixture_dir / "requests.jsonl"
        if not p.exists():
            return []
        out = []
        for line in p.read_text(encoding="utf-8").splitlines():
            if line.strip():
                e = json.loads(line)
                if tag is None or e.get("tag") == tag:
                    out.append(e)
        return out

    def prompt_file(self, tag, node):
        p = self.fixture_dir / f"prompt-{tag}-{node}.txt"
        return p.read_text(encoding="utf-8") if p.exists() else ""

    def sidecar_text(self, run_id):
        p = self.data_dir / "deliveries" / run_id / "room.json"
        return p.read_text(encoding="utf-8") if p.exists() else ""

    def send(self, run_id, node, text, client_id=None):
        return self.ok("send_task_message", {"runId": run_id, "nodeId": node,
                                             "text": text, "clientId": client_id or uuid.uuid4().hex})

    def user_events(self, room, text):
        return [e for e in room["events"] if e["kind"] in ("user", "decision") and text in e["text"]]

    def check_room_shape(self, scenario, room):
        self.check(scenario, "Room 快照字段精确", set(room.keys()) == ROOM_KEYS, room.keys())
        seqs = [e["seq"] for e in room["events"]]
        self.check(scenario, "事件字段精确且 seq 单调", all(set(e.keys()) == ROOM_EVENT_KEYS for e in room["events"])
                   and all(a < b for a, b in zip(seqs, seqs[1:])), seqs)
        self.check(scenario, "kind/delivery 取值在契约内",
                   all(e["kind"] in KINDS and e["delivery"] in DELIVERY for e in room["events"]))

    def screenshot_task_room(self, rid, path):
        """真实 Tauri WebView 中渲染的任务室截图；数据全部来自临时测试运行。

        QA 经直接 IPC 注册工作区/发布任务，React Query 初次读到的是空列表，
        空闲 UI 不会自行失效缓存。因此必须重载真实 WebView，并显式导航到
        '#/?run=<rid>' 让 fresh mount 从真实后端重新拉取；只断言真实事件，
        不填充 mock，也不对空白/已删除运行截图。
        """
        run = self.run_file(rid)
        if run is None or run["status"] not in TERMINAL:
            raise AssertionError(f"run {rid} 不存在或非终态（可能已被 delete 场景删除），拒绝空白截图")
        if not self.room(rid)["events"]:
            raise AssertionError(f"run {rid} 任务室无真实事件，拒绝空白截图")
        label = run.get("title") or run["objective"]
        tag = (run["objective"].split() or [""])[0]
        ws = run["workspace_id"]
        # 项目选择沿用 UI 自己的持久化键（qa-ws）；先设 hash 再重载，
        # 保证 TaskRoom fresh mount 时 selectedId 直接来自 URL 的 run 参数。
        self.page.evaluate(
            """([ws, rid]) => {
                localStorage.setItem('studio.workspace', ws);
                window.location.hash = '#/?run=' + rid;
            }""",
            [ws, rid],
        )
        self.page.reload(wait_until="domcontentloaded")
        deadline = time.time() + 30
        while True:
            try:
                if self.page.evaluate("!!window.__TAURI_INTERNALS__"):
                    self.ok("app_info")
                    break
            except Exception:  # noqa: BLE001 - 重载期间导航上下文可能暂不可用
                pass
            if time.time() >= deadline:
                raise AssertionError("重载后 Tauri IPC 在 30s 内不可达")
            time.sleep(0.3)
        # 等待从真实后端重新拉取的任务列表渲染（而非旧的空缓存）。
        self.page.wait_for_selector("select.desk-tasks", timeout=20000)
        project = self.page.locator(".room-project-select select")
        if project.input_value() != ws:
            project.select_option(ws)
        tasks = self.page.locator("select.desk-tasks")
        tasks.select_option(rid)
        if tasks.input_value() != rid:
            raise AssertionError(f"选中的任务不是 {rid}（tag={tag}）")
        self.page.locator(".desk-tabs button").first.click()
        self.page.wait_for_selector(".room-run-title h2", timeout=20000)
        heading = (self.page.text_content(".room-run-title h2") or "").strip()
        if heading != label.strip():
            raise AssertionError(f"任务室标题与真实运行不一致: {heading!r} != {label!r}")
        self.page.wait_for_selector(".room-event", state="attached", timeout=20000)
        self.page.wait_for_timeout(300)
        if self.page.locator("button.room-member-all.is-selected").count() != 1:
            raise AssertionError("公共时间线未选中，事件计数断言不成立")
        room = self.room(rid)  # 真实后端快照；终态运行事件稳定
        expected = [e["text"] for e in sorted(room["events"], key=lambda e: e["seq"])]
        dom = self.page.locator(".room-event .room-event-content p").all_text_contents()
        if dom != expected:
            raise AssertionError(f"渲染事件与真实快照不一致: dom={len(dom)} backend={len(expected)}")
        self.page.wait_for_timeout(800)  # 让交付标记与布局稳定
        path.parent.mkdir(parents=True, exist_ok=True)
        self.page.screenshot(path=str(path))

    # ---------- scenarios ----------
    def s_sanity(self):
        info = self.ok("app_info")
        self.check("sanity", "数据目录精确等于临时 AUTOFLOWS_DATA_DIR",
                   same_path(info["data_dir"], self.data_dir), info["data_dir"])
        self.check("sanity", "候选版本 2.1.0", info["version"] == "2.1.0", info["version"])
        probe = self.invoke("task_room", {"runId": "legacy-0001"})
        self.room_supported = "ok" in probe
        self.room_blocker_err = probe.get("err", "")
        if not self.room_supported:
            print(f"  [BLOCKER] task_room IPC 不可用（候选缺少后端修复，需重建）: {probe.get('err')}")
        self.check("sanity", "task_room IPC 已注册", self.room_supported, probe.get("err", ""))

    def s_legacy(self):
        runs = self.ok("list_delivery_runs")
        legacy = next((r for r in runs if r["id"] == "legacy-0001"), None)
        self.check("legacy", "旧记录仍可列出", legacy is not None)
        if legacy:
            self.check("legacy", "旧记录 interaction 缺省 automatic",
                       legacy.get("interaction", "automatic") == "automatic", legacy.get("interaction"))
        room = self.room("legacy-0001")
        self.check("legacy", "无 sidecar 返回空只读快照",
                   room == {"events": [], "can_send": False, "waiting_node": None, "gates": [], "assignments": {}, "stopping": False}, room)
        r1 = self.invoke("send_task_message", {"runId": "legacy-0001", "nodeId": "alpha",
                                               "text": "x", "clientId": "c1"})
        r2 = self.invoke("continue_task", {"runId": "legacy-0001", "nodeId": "alpha"})
        self.check("legacy", "旧记录发送/继续被拒绝（标准错误字符串）",
                   r1.get("err") == "该运行不是团队任务，没有任务室"
                   and r2.get("err") == "该运行不是团队任务，没有任务室",
                   (r1.get("err"), r2.get("err")))

    def s_automatic(self):
        tag = "RUN_AUTO1"
        run = self.publish(tag)  # omitted interaction -> automatic
        rid = run["id"]
        self.check("automatic", "省略 interaction 缺省 automatic",
                   run.get("interaction", "automatic") == "automatic", run.get("interaction"))
        self.send(rid, "alpha", "USER_MSG_ALPHA1 只给 alpha", "auto-a1")
        self.send(rid, "beta", "USER_MSG_BETA1 只给 beta", "auto-b1")
        self.send(rid, "gamma", "USER_MSG_GAMMA1 只给 gamma", "auto-g1")
        # late message after all workers finished -> must stay unused at terminal
        self.wait_room(rid, lambda r: (self.run_file(rid) or {}).get("status") == "reviewing", timeout=150)
        self.send(rid, "alpha", "USER_MSG_LATE 终态前未消费", "auto-late")
        final = self.wait_terminal(rid)
        self.check("automatic", "运行真实通过（验证+Reviewer）", final["status"] == "passed",
                   (final["status"], final.get("error")))
        room = self.room(rid)
        self.check_room_shape("automatic", room)
        self.check("automatic", "终态 can_send=false 且无等待节点",
                   room["can_send"] is False and room["waiting_node"] is None, room["can_send"])
        for marker, node in (("USER_MSG_ALPHA1", "alpha"), ("USER_MSG_BETA1", "beta"),
                             ("USER_MSG_GAMMA1", "gamma")):
            ev = self.user_events(room, marker)
            self.check("automatic", f"{marker} 实际纳入 prompt 后 included",
                       len(ev) == 1 and ev[0]["delivery"] == "included" and ev[0]["node_id"] == node,
                       ev)
        late = self.user_events(room, "USER_MSG_LATE")
        self.check("automatic", "终态未消费消息保留 unused",
                   len(late) == 1 and late[0]["delivery"] == "unused", late)
        pa, pb, pg = (self.prompt_file(tag, n) for n in ("alpha", "beta", "gamma"))
        self.check("automatic", "发给 alpha 的消息进入 alpha 实际 prompt", "USER_MSG_ALPHA1" in pa)
        self.check("automatic", "发给 alpha 的消息不进入 beta CLI 输入",
                   "USER_MSG_ALPHA1" not in pb and "USER_MSG_BETA1" in pb)
        self.check("automatic", "gamma 收到自己的消息", "USER_MSG_GAMMA1" in pg)
        self.check("automatic", "迟到消息未进入任何后续 prompt", "USER_MSG_LATE" not in pa)
        da = (self.project / "alpha" / "delivery.txt").read_text(encoding="utf-8")
        self.check("automatic", "消息真实进入 worker 行为（文件内容）", "USER_MSG_ALPHA1" in da, da)
        r = self.invoke("send_task_message", {"runId": rid, "nodeId": "alpha", "text": "x", "clientId": "post"})
        self.check("automatic", "终态后发送被拒绝", "err" in r, r.get("err", ""))
        return rid

    def s_guided(self):
        tag = "RUN_GUID1"
        run = self.publish(tag, interaction="guided")
        rid = run["id"]
        self.check("guided", "guided 交互写入运行", run.get("interaction") == "guided", run.get("interaction"))
        room = self.wait_room(rid, lambda r: r["waiting_node"] is not None)
        w1 = room["waiting_node"]
        w2 = "beta" if w1 == "alpha" else "alpha"
        self.check("guided", "就绪工人首次调用前暂停", w1 in ("alpha", "beta"), room)
        self.check("guided", "等待期间 can_send=true", room["can_send"] is True)
        n0 = len(self.requests(tag))
        time.sleep(3)
        self.check("guided", "暂停期间无供应商调用", len(self.requests(tag)) == n0,
                   (n0, len(self.requests(tag))))
        again = self.room(rid)
        self.check("guided", "刷新后回到同一等待问题", again["waiting_node"] == w1, again["waiting_node"])
        self.send(rid, w1, "DECISION_G1 按契约实现", "dup-1")
        self.send(rid, w1, "DECISION_G1 按契约实现", "dup-1")
        room = self.room(rid)
        self.check("guided", "clientId 幂等：重复点击只有一条消息",
                   len(self.user_events(room, "DECISION_G1")) == 1,
                   self.user_events(room, "DECISION_G1"))
        # answering the waiting worker sends + resumes it; the sibling stays gated
        deadline = time.time() + 90
        while time.time() < deadline and self.room(rid)["waiting_node"] != w2:
            time.sleep(0.3)
        room = self.room(rid)
        self.check("guided", "回复只唤醒对应工人，兄弟工人仍独立设门",
                   room["waiting_node"] == w2 and not self.prompt_file(tag, w2),
                   (room["waiting_node"], bool(self.prompt_file(tag, w2))))
        self.ok("continue_task", {"runId": rid, "nodeId": w2})  # explicit skip/continue
        room = self.wait_room(rid, lambda r: r["waiting_node"] == "gamma", timeout=120)
        self.check("guided", "下游工人在依赖成功后单独设门", room["waiting_node"] == "gamma")
        self.send(rid, "gamma", "DECISION_GAMMA 汇总交接", "g-dec")
        final = self.wait_terminal(rid)
        self.check("guided", "引导运行真实通过", final["status"] == "passed",
                   (final["status"], final.get("error")))
        room = self.room(rid)
        self.check_room_shape("guided", room)
        g1 = self.user_events(room, "DECISION_G1")
        self.check("guided", "门回复消息真实消费 included",
                   len(g1) == 1 and g1[0]["delivery"] == "included" and g1[0]["kind"] == "user", g1)
        self.check("guided", "门解决记录为 decision 事件",
                   any(e["kind"] == "decision" for e in room["events"]))
        pg = self.prompt_file(tag, "gamma")
        # fixture 对非 worker 按角色命名 prompt 文件（prompt-<tag>-reviewer.txt），
        # 不是设计节点 id "audit"；同时交叉核对 run.json 里真实 Reviewer 证据。
        pr = self.prompt_file(tag, "reviewer")
        review_prompt = ((final.get("attempts") or [{}])[-1].get("review") or {}).get("prompt", "")
        self.check("guided", "工人决定随交接进入下游 prompt",
                   "DECISION_G1" in pg and "DECISION_GAMMA" in pg, pg[-300:])
        self.check("guided", "Reviewer 证据真实存在（run.attempts.review.prompt + fixture prompt）",
                   bool(review_prompt) and bool(pr), (len(review_prompt), len(pr)))
        self.check("guided", "工人决定进入 Reviewer 输入（fixture 与运行证据一致）",
                   "DECISION_G1" in pr and "DECISION_GAMMA" in pr
                   and "DECISION_G1" in review_prompt and "DECISION_GAMMA" in review_prompt,
                   pr[-300:])
        bad = self.invoke("continue_task", {"runId": rid, "nodeId": "alpha"})
        self.check("guided", "终态后 continue 被拒绝", "err" in bad, bad.get("err", ""))
        return rid

    def s_followup(self):
        tag = "RUN_FUP1"
        (self.fixture_dir / "hold-alpha").write_text("1")
        try:
            run = self.publish(tag)  # automatic; mid-turn follow-up on Claude worker
            rid = run["id"]
            deadline = time.time() + 120
            while time.time() < deadline and not any(
                    e["role"] == "worker" and e["node"] == "alpha" for e in self.requests(tag)):
                time.sleep(0.3)
            self.check("followup", "alpha 首次调用已真实启动",
                       any(e["role"] == "worker" and e["node"] == "alpha" for e in self.requests(tag)))
            self.send(rid, "alpha", "FOLLOWUP_A1 运行中补充要求", "fup-1")
            (self.fixture_dir / "release-alpha").write_text("1")
            final = self.wait_terminal(rid, timeout=240)
            self.check("followup", "续问后运行真实通过", final["status"] == "passed",
                       (final["status"], final.get("error")))
            reqs = self.requests(tag)
            conts = [e for e in reqs if e["role"] == "worker" and e["node"] == "alpha" and e["continuation"]]
            self.check("followup", "恰好一次有界续问（无失控循环）", len(conts) == 1, len(conts))
            if conts:
                first_worker = next(e for e in reqs if e["role"] == "worker" and e["node"] == "alpha")
                gamma_first = next((e for e in reqs if e["role"] == "worker" and e["node"] == "gamma"), None)
                reviewer = next((e for e in reqs if e["role"] == "reviewer"), None)
                self.check("followup", "续问发生在下游与 Reviewer 之前",
                           (gamma_first is None or conts[0]["at"] < gamma_first["at"])
                           and (reviewer is None or conts[0]["at"] < reviewer["at"]))
                hist = json.dumps(conts[0]["messages"], ensure_ascii=False)
                native = "JOB_alpha" in hist and conts[0]["n_messages"] > first_worker["n_messages"]
                runtext = json.dumps(final, ensure_ascii=False) + self.sidecar_text(rid)
                labeled = ("上下文" in runtext or "contextual" in runtext.lower()) and "FOLLOWUP_A1" in runtext
                self.check("followup", "同一原生会话(--resume)或明确标记的上下文后续",
                           native or labeled, ("native" if native else "labeled" if labeled else "neither"))
            room = self.room(rid)
            ev = self.user_events(room, "FOLLOWUP_A1")
            self.check("followup", "续问消息真实消费 included（未消费则 unused，不得虚报）",
                       len(ev) == 1 and ev[0]["delivery"] in ("included", "unused"), ev)
            self.check("followup", "续问消费时必须 included",
                       not conts or (ev and ev[0]["delivery"] == "included"), ev)
            evid = json.dumps(final.get("attempts", []), ensure_ascii=False)
            self.check("followup", "续问留有独立证据并计入用量",
                       "FOLLOWUP_A1" in evid and final["usage"]["total_tokens"] > 0,
                       final["usage"])
            pg = self.prompt_file(tag, "gamma")
            pr = self.prompt_file(tag, "reviewer")  # fixture 按角色命名，非设计节点 id "audit"
            review_prompt = ((final.get("attempts") or [{}])[-1].get("review") or {}).get("prompt", "")
            self.check("followup", "续问结果并入下游/审核输入",
                       "FOLLOWUP_A1" in pg or "FOLLOWUP_A1" in pr or "FOLLOWUP_A1" in review_prompt)
            return rid
        finally:
            (self.fixture_dir / "hold-alpha").unlink(missing_ok=True)
            (self.fixture_dir / "release-alpha").unlink(missing_ok=True)

    def s_errors(self):
        r = self.invoke("task_room", {"runId": "no-such-run"})
        self.check("errors", "未知 runId 返回标准错误", "err" in r and r["err"], r)
        r = self.invoke("publish_team_task", {"workspaceId": "qa-ws", "objective": "RUN_BADINTER",
                                              "design": self.design(), "interaction": "semi"})
        self.check("errors", "非法 interaction 被拒绝（仅 automatic/decisions/guided）", "err" in r and r["err"], r)
        run = self.publish("RUN_ERR1")
        rid = run["id"]
        r = self.invoke("send_task_message", {"runId": rid, "nodeId": "ghost", "text": "x", "clientId": "e1"})
        self.check("errors", "未知 nodeId 被拒绝", "err" in r and r["err"], r)
        r = self.invoke("send_task_message", {"runId": rid, "nodeId": "alpha", "text": "   ", "clientId": "e2"})
        self.check("errors", "空消息被拒绝", "err" in r and r["err"], r)
        r = self.invoke("send_task_message", {"runId": rid, "nodeId": "alpha", "text": "x" * 200_000, "clientId": "e3"})
        self.check("errors", "超长消息被拒绝（>2000 字）", "err" in r and r["err"], r)
        self.check("errors", "sidecar 保持有界", len(self.sidecar_text(rid)) < 2_000_000)
        r = self.invoke("continue_task", {"runId": rid, "nodeId": "alpha"})
        self.check("errors", "自动模式无门可继续时拒绝", "err" in r and r["err"], r)
        self.wait_terminal(rid)

    def s_sanitize(self, rid):
        runtext = json.dumps(self.run_file(rid), ensure_ascii=False)
        side = self.sidecar_text(rid)
        self.check("sanitize", "run.json 不含供应商密钥", PROVIDER_KEY not in runtext)
        self.check("sanitize", "任务室 sidecar 不含密钥", PROVIDER_KEY not in side)
        if side:
            try:
                data = json.loads(side)
                events = data.get("events", data if isinstance(data, list) else [])
                self.check("sanitize", "sidecar 只持久化允许的结构化字段",
                           all(set(e.keys()) <= ROOM_EVENT_KEYS for e in events),
                           [set(e.keys()) for e in events][:3])
            except json.JSONDecodeError:
                self.check("sanitize", "sidecar 可解析", False, side[:120])
        out = self.root / "export"
        out.mkdir(exist_ok=True)
        self.ok("export_delivery", {"id": rid, "outDir": str(out)})
        leaked = [p.name for p in out.iterdir() if PROVIDER_KEY in p.read_text(encoding="utf-8", errors="replace")]
        self.check("sanitize", "导出不含密钥", not leaked, leaked)

    def s_delete(self, rid):
        self.ok("delete_delivery", {"id": rid})
        gone = not (self.data_dir / "deliveries" / rid).exists()
        self.check("delete", "终态删除一并移除任务室 sidecar", gone)

    def s_idle(self):
        tag = "RUN_IDLE1"
        run = self.publish(tag, interaction="guided")
        rid = run["id"]
        room = self.wait_room(rid, lambda r: r["waiting_node"] is not None)
        w1 = room["waiting_node"]
        n0 = len(self.requests(tag))
        t0 = time.time()
        print(f"  [idle] 等待首个引导门（{w1}）空闲超时（文档值 300s，允许 120–900s）…")
        # 零调用断言只覆盖该门的等待窗口：多波设计中，首波超时后工人会合法执行，
        # 同时下一波的门在等待——全局断言会把合法执行误判为暂停期调用。
        # 结束信号必须是 room.rs wait_gate 为 w1 发出的超时 decision 事件
        # （node_id=w1，文本「空闲等待超时（N 秒），自动继续执行」）；waiting_node
        # 变化可能观察到的是另一道门，不能作为 w1 超时的证据。
        # 每轮先读请求计数、后读 room 快照：快照仍未见超时决定时，窗口内出现新调用
        # 才是真违规——消除“超时恰好在两次读取之间触发”的竞态。
        elapsed = None
        timeout_ev = None
        violations = []
        deadline = t0 + 920  # 有界截止：覆盖文档上限 900s + 轮询余量（文档值 300s）
        while time.time() < deadline:
            run_now = self.run_file(rid)
            if run_now and run_now["status"] in TERMINAL:
                break
            n = len(self.requests(tag))
            room = self.room(rid)
            timeout_ev = next((e for e in room["events"]
                               if e["kind"] == "decision" and e["node_id"] == w1
                               and e["text"].startswith("空闲等待超时")), None)
            if timeout_ev is not None:
                elapsed = time.time() - t0
                break
            if room["waiting_node"] != w1:
                break  # 门未经超时决定即消失：异常路径，由下方决定断言诚实判失败
            if n != n0:
                violations.append((n0, n))
            time.sleep(2)
        self.check("idle", f"首个门 {w1} 等待全程无供应商调用", not violations, violations[:3])
        self.check("idle", "空闲门以 wait_gate 对 w1 的超时 decision 事件结束",
                   timeout_ev is not None, timeout_ev)
        secs = None
        if timeout_ev is not None:
            m = re.search(r"空闲等待超时（(\d+) 秒）", timeout_ev["text"])
            secs = int(m.group(1)) if m else None
        self.check("idle", "决定文本与 wait_gate 输出精确一致且秒数在 120–900",
                   secs is not None and 120 <= secs <= 900
                   and timeout_ev["text"] == f"空闲等待超时（{secs} 秒），自动继续执行",
                   timeout_ev and timeout_ev["text"])
        self.check("idle", "实测空闲等待与决定秒数一致（有界轮询误差）",
                   elapsed is not None and secs is not None and abs(elapsed - secs) <= 30,
                   (elapsed, secs))
        if elapsed is not None:
            print(f"  [idle] 实际空闲等待 {elapsed:.0f}s（决定文本 {secs}s，文档 300s）")
        # 其余门显式继续，避免再等满多个 300s；运行仍须诚实到达终态。
        # 同波门共享同一截止时刻，可能在读取与 continue 之间合法自动超时：
        # 仅容忍标准“无等待门”错误，其余错误照常失败。
        deadline = time.time() + 240
        while time.time() < deadline:
            run_now = self.run_file(rid)
            if run_now and run_now["status"] in TERMINAL:
                break
            w = self.room(rid)["waiting_node"]
            if w:
                r = self.invoke("continue_task", {"runId": rid, "nodeId": w})
                if "err" in r and r["err"] != "该节点当前没有等待中的确认门":
                    raise AssertionError(f"continue_task({w}) 失败: {r['err']}")
            time.sleep(1)
        final = self.wait_terminal(rid, timeout=240)
        self.check("idle", "超时后运行诚实结束", final["status"] in ("passed", "failed", "budget_exceeded"),
                   (final["status"], final.get("error")))

    def s_live(self):
        if os.environ.get("AUTOFLOWS_QA_LIVE") != "1":
            print("  [live] 跳过：需要 AUTOFLOWS_QA_LIVE=1 双重确认")
            return
        tag = "RUN_LIVE1"
        d = self.design(provider="@local", model="qwen4-max[1m]")
        d["nodes"] = [n for n in d["nodes"] if n["id"] in ("chief", "alpha", "audit")]
        d["edges"] = [{"from": "chief", "to": "alpha"}, {"from": "alpha", "to": "audit"}]
        d["verification_command"] = "node -e \"require('assert/strict').ok(require('fs').readFileSync('alpha/status.md','utf8').includes('ready'))\""
        d["budget"] = {"max_tokens": 90_000, "max_cost_usd": 0.5, "max_attempts": 1, "stage_timeout_secs": 90}
        run = self.ok("publish_team_task", {
            "workspaceId": "qa-ws",
            "objective": f"{tag} 在 alpha 目录写 status.md，唯一一行 ready。不要修改其他文件。",
            "design": d, "interaction": "guided",
        })
        rid = run["id"]
        room = self.wait_room(rid, lambda r: r["waiting_node"] == "alpha", timeout=150)
        self.check("live", "真实引导门到达", room["waiting_node"] == "alpha")
        self.send(rid, "alpha", "DECISION_LIVE 文件内容必须是小写 ready", "live-1")
        final = self.wait_terminal(rid, timeout=300)
        self.check("live", "真实微型运行结束且状态诚实",
                   final["status"] in ("passed", "failed", "budget_exceeded"), final["status"])
        print(f"  [live] status={final['status']} tokens={final['usage']['total_tokens']} "
              f"known_usd={final['estimated_cost_usd']} cost_complete={final['cost_complete']}")
        self.check("live", "费用与 Token 在 scoped 预算内",
                   final["usage"]["total_tokens"] <= 90_000
                   and (final["estimated_cost_usd"] is None or final["estimated_cost_usd"] <= 0.5))
        room = self.room(rid)
        ev = self.user_events(room, "DECISION_LIVE")
        self.check("live", "真实决定送达状态诚实", ev and ev[0]["delivery"] in ("included", "unused"), ev)
        self.check("live", "live 未走回环 fixture（真实本机 Claude @local）",
                   len(self.requests(tag)) == 0, len(self.requests(tag)))


def main():
    try:
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
        sys.stderr.reconfigure(encoding="utf-8", errors="replace")
    except Exception:
        pass
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", required=True)
    ap.add_argument("--scenarios", default="sanity,legacy,automatic,guided,followup,errors,sanitize,delete")
    ap.add_argument("--idle", action="store_true", help="run the 300s guided idle-timeout scenario")
    ap.add_argument("--live", action="store_true", help="paid tiny guided run; also needs AUTOFLOWS_QA_LIVE=1")
    ap.add_argument("--keep", action="store_true", help="keep temp artifacts for debugging")
    ap.add_argument("--screenshot", metavar="PNG",
                    help="capture the rendered task room (real Tauri WebView, test-only data)")
    args = ap.parse_args()
    exe = Path(args.exe).resolve()
    if not exe.is_file():
        print(f"exe not found: {exe}")
        return 2
    qa = Qa(exe, args.keep)
    auto_rid = guid_rid = fup_rid = None
    try:
        try:
            qa.setup()
        except Exception as e:  # noqa: BLE001 - fail closed, no user-data mutation
            print(f"[BLOCKER]  setup 失败（fail closed，未写入用户数据）: {e!r}")
            return 2
        print(f"[qa] temp root: {qa.root}")
        print(f"[qa] app pid {qa.app.pid}, fixture port {qa.port}")
        wanted = [s.strip() for s in args.scenarios.split(",") if s.strip()]
        if args.idle:
            wanted.append("idle")
        if args.live:
            wanted.append("live")
        for s in wanted:
            print(f"[scenario] {s}")
            if s != "sanity" and qa.room_supported is False:
                # 不允许静默跳过：任务室 IPC 缺失 = 候选缺少后端修复，逐场景记 FAIL。
                qa.check(s, "任务室 IPC 缺失：候选缺少后端修复，需重建", False,
                         qa.room_blocker_err or "task_room 未注册")
                continue
            try:
                if s == "sanity":
                    qa.s_sanity()
                elif s == "legacy":
                    qa.s_legacy()
                elif s == "automatic":
                    auto_rid = qa.s_automatic()
                elif s == "guided":
                    guid_rid = qa.s_guided()
                elif s == "followup":
                    fup_rid = qa.s_followup()
                elif s == "errors":
                    qa.s_errors()
                elif s == "sanitize":
                    if auto_rid or guid_rid:
                        qa.s_sanitize(auto_rid or guid_rid)
                    else:
                        qa.check(s, "无可检查运行（automatic/guided 未成功）", False)
                elif s == "delete":
                    if auto_rid or guid_rid:
                        qa.s_delete(auto_rid or guid_rid)
                    else:
                        qa.check(s, "无可检查运行（automatic/guided 未成功）", False)
                elif s == "idle":
                    qa.s_idle()
                elif s == "live":
                    qa.s_live()
                else:
                    print(f"  unknown scenario {s}")
            except AssertionError as e:
                qa.check(s, "场景执行", False, e)
            except Exception as e:  # noqa: BLE001 - report and continue
                qa.check(s, "场景异常", False, repr(e))
        if args.screenshot:
            rid = guid_rid or auto_rid
            if rid:
                try:
                    qa.screenshot_task_room(rid, Path(args.screenshot))
                    print(f"[screenshot] 已保存: {args.screenshot}")
                except Exception as e:  # noqa: BLE001
                    qa.check("screenshot", "任务室截图", False, repr(e))
            else:
                qa.check("screenshot", "任务室截图需要成功的 automatic/guided 运行", False)
    finally:
        qa.teardown()
    fails = [r for r in qa.results if not r[2]]
    print(f"\n==== smoke summary: {len(qa.results) - len(fails)}/{len(qa.results)} checks passed ====")
    for sc, name, ok, detail in fails:
        print(f"  FAIL {sc}: {name} :: {detail}")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
