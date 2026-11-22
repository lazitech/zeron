#!/usr/bin/env python3
"""Deterministic app-server peer for native Codex goal integration tests."""

import json
import os
import sys
import threading
import time

if "--version" in sys.argv:
    print("codex-cli 0.166.0")
    sys.exit(0)

scenario = os.environ.get("FAKE_GOAL_SCENARIO", "empty")
lock = threading.RLock()
thread_id = "goal-thread"
goal = None
current_turn = None
settings_seen = False
if scenario in ("existing", "resume"):
    goal = {"threadId": thread_id, "objective": "existing objective", "status": "paused",
            "createdAt": 1, "updatedAt": 1, "tokensUsed": 0, "timeUsedSeconds": 0,
            "tokenBudget": None}


def emit(value):
    with lock:
        print(json.dumps(value), flush=True)


def notify(method, params):
    emit({"method": method, "params": params})


def result(rid, value):
    emit({"id": rid, "result": value})


def error(rid, message, code=-32602):
    emit({"id": rid, "error": {"code": code, "message": message}})


def update():
    notify("thread/goal/updated", {"threadId": thread_id, "goal": goal, "turnId": current_turn})


def started(turn_id, text):
    global current_turn
    with lock:
        current_turn = turn_id
        notify("turn/started", {"threadId": thread_id, "turn": {"id": turn_id, "status": "inProgress"}})
        if scenario == "hold":
            notify("item/started", {"threadId": thread_id, "turnId": turn_id,
                                    "item": {"id": "in-flight", "type": "commandExecution", "command": "long task"}})
        notify("item/agentMessage/delta", {"threadId": thread_id, "turnId": turn_id,
                                            "itemId": "item-" + turn_id, "delta": text})


def completed(status="completed"):
    global current_turn
    with lock:
        if current_turn is None:
            return
        turn_id, current_turn = current_turn, None
        if scenario == "hold":
            notify("item/completed", {"threadId": thread_id, "turnId": turn_id,
                                      "item": {"id": "in-flight", "type": "commandExecution", "command": "long task", "status": "completed", "exitCode": 0}})
        notify("turn/completed", {"threadId": thread_id, "turn": {"id": turn_id, "status": status}})


def run_sequence():
    started("goal-turn-1", "first goal turn")
    time.sleep(0.15)
    completed()
    time.sleep(0.25)
    with lock:
        if goal is None or goal["status"] != "active":
            return
    started("goal-turn-2", "second goal turn")
    time.sleep(0.15)
    completed()
    with lock:
        if goal is not None and goal["status"] == "active":
            goal["status"] = "complete"
            goal["tokensUsed"] = 12345
            goal["timeUsedSeconds"] = 67
            update()


for line in sys.stdin:
    try:
        message = json.loads(line)
        method, rid, params = message.get("method"), message.get("id"), message.get("params", {})
        if method == "initialized":
            continue
        if method == "initialize":
            result(rid, {"userAgent": "fake-codex-goals"})
        elif method == "account/read":
            result(rid, {"account": None, "requiresOpenaiAuth": False})
        elif method in ("thread/start", "thread/resume"):
            result(rid, {"thread": {"id": thread_id}, "model": "gpt-5.6-sol", "reasoningEffort": "ultra"})
        elif method == "thread/settings/update":
            if (params.get("threadId") != thread_id or params.get("model") != "gpt-5.6-sol"
                    or params.get("effort") != "ultra" or params.get("serviceTier") != "priority"
                    or params.get("sandboxPolicy", {}).get("type") != "workspaceWrite"):
                error(rid, "incorrect goal settings: " + json.dumps(params))
                continue
            settings_seen = True
            result(rid, {})
        elif method.startswith("thread/goal/") and scenario == "unsupported":
            error(rid, "unknown method: " + method, -32601)
        elif method.startswith("thread/goal/") and scenario == "disabled":
            error(rid, "goals feature is disabled")
        elif method == "thread/goal/get":
            result(rid, {"goal": goal})
        elif method == "thread/goal/set":
            if params.get("threadId") != thread_id or params.get("origin") != "user":
                error(rid, "goal mutation requires threadId and user origin")
                continue
            status = params.get("status")
            if status == "active" and not settings_seen:
                error(rid, "goal activation requires thread/settings/update first")
                continue
            if params.get("objective"):
                goal = {"threadId": thread_id, "objective": params["objective"], "status": status,
                        "createdAt": 1, "updatedAt": 1, "tokensUsed": 0,
                        "timeUsedSeconds": 0, "tokenBudget": None}
            elif goal is not None:
                goal["status"] = status
            else:
                error(rid, "no existing goal")
                continue
            result(rid, {"goal": goal})
            update()
            if status == "active":
                if scenario == "sequence":
                    threading.Thread(target=run_sequence, daemon=True).start()
                else:
                    started("goal-turn-1", "working")
            elif status == "paused" and current_turn and scenario in ("hold", "resume"):
                threading.Timer(0.35, completed).start()
        elif method == "thread/goal/clear":
            if params.get("origin") != "user":
                error(rid, "goal clear requires user origin")
                continue
            goal = None
            result(rid, {"cleared": True})
            notify("thread/goal/cleared", {"threadId": thread_id})
            if current_turn and scenario == "hold":
                threading.Timer(0.35, completed).start()
        elif method == "turn/interrupt":
            if goal is not None and goal["status"] == "active":
                error(rid, "goal must be paused before interrupt")
                continue
            result(rid, {})
            if scenario == "stop":
                notify("item/agentMessage/delta", {"threadId": thread_id, "turnId": current_turn,
                                                    "itemId": "stop-proof", "delta": "goal paused before interrupt"})
            completed("interrupted")
        elif method == "turn/start":
            error(rid, "goal must not be sent as a normal user turn")
        elif rid is not None:
            error(rid, "unexpected method: " + str(method), -32601)
    except Exception as exc:
        print("fake goal server: " + repr(exc), file=sys.stderr, flush=True)
        raise
