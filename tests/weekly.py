"""Run the weekly CLI routines against a disposable, unpaired service."""
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import monotonic, sleep

binary = str(Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/commonplace").resolve())


def recurrence(call):
    today = ("--today", "2032-01-30")
    rule = ("--mode", "keep", "--every", "1", "--unit", "month", "--start-on", "2032-01-31")
    dates = call("preview", *rule, "--count", "3", *today)["dates"]
    assert dates == ["2032-01-31", "2032-02-29", "2032-03-31"]
    assert call("preview", *rule, "--count", "3", *today, raw=True).splitlines() == dates
    assert not call("list", "--kind", "series")["notes"]
    project = call("create", "project", "Household")["id"]
    body = "Pay bills\n\n- [x] Check balance"
    series = call("series", "-", *rule, "--project", project, "--scheduled-offset", "-2",
                  "--due-offset", "0", *today, data=body)["id"]
    uri = "commonplace:note/" + series
    first, = call("list", "--series", uri, *today)["notes"]
    assert first["recurrence-on"] == dates[0] and first["due-on"] == dates[0]
    assert first["scheduled-on"] == "2032-01-29" and "[ ]" in first["body"]
    assert first["project"] == project
    assert call("preview", "--id", uri, "--count", "2", *today)["dates"] == dates[1:]
    call("preview", "--id", uri, "--mode", "jump", fail=True)
    assert len(call("list", "--project", project, *today)["notes"]) == 1
    call("edit", uri, "Pay bills online")
    changed = call("update", first["id"], "--scheduled-on", "2032-01-31", *today)
    assert changed["recurrence-on"] == dates[0] and changed["body"] == first["body"]
    done = call("complete", first["id"], "--comment", "Paid early", *today)
    assert done["completed"] and done["comment"] == "Paid early"
    tasks = call("list", "--series", uri, *today)["notes"]
    assert len(tasks) == 2
    second, = [n for n in tasks if not n["completed"]]
    assert second["body"] == "Pay bills online" and second["recurrence-on"] == dates[1]
    assert second["scheduled-on"] == "2032-02-27"
    call("series", "--id", uri, "--due-offset", "-", *today)
    caught_up = call("list", "--series", uri, "--today", "2032-03-29")["notes"]
    assert sorted(n["recurrence-on"] for n in caught_up) == dates
    third, = [n for n in caught_up if n["recurrence-on"] == dates[2]]
    assert not third.get("due-on")
    for mode, expected in (("jump", "2032-02-14"), ("interval", "2032-02-17")):
        series = call("series", "Water plants", "--mode", mode, "--start-on", dates[0],
                      "--every", "1", "--unit", "week", *today)["id"]
        task, = call("list", "--series", series, *today)["notes"]
        assert task["id"] in [n["id"] for n in call("execute", *today)["notes"]]
        skipped = call("skip", task["id"], "--comment", "Rain", "--today", "2032-02-10")
        assert skipped["skipped"] and skipped["comment"] == "Rain"
        later = call("list", "--series", series, "--today", "2032-02-10")["notes"]
        assert sorted(n["recurrence-on"] for n in later) == [dates[0], expected]
    print("Verified Keep, Jump and Interval, month ends, offsets, comments and template edits.")


def journals(call):
    questions = [
        {"type": "prose", "label": "What changed?"},
        {"type": "number", "label": "Hours"},
        {"type": "yes-no", "label": "Outdoors"},
        {"type": "scale", "label": "Energy", "min": 1, "max": 5},
        {"type": "choice", "label": "Sky", "choices": [{"label": "Rain"}, {"label": "Sun"}]},
        {"type": "duration", "label": "Walk"},
        {"type": "time", "label": "Wake"},
        {"type": "text", "label": "Location"},
    ]
    prompts = [{"time": "08:00"}, {"time": "13:00", "until": "16:00"}]
    log = call("journal", "Daybook", "--questions", json.dumps(questions),
               "--prompts", json.dumps(prompts))
    journal = "commonplace:note/" + log["id"]
    work = call("create-space", "Work")["id"]
    call("move", journal, work)
    today = ("--today", "2032-02-12")
    draft = call("draft", journal, *today)
    assert "What changed?" in draft["body"] and "2032-02-12" in draft["body"]
    assert draft["body"] == call("draft", journal, *today, raw=True)
    fields = draft["questions"]
    answers = {fields[i]["id"]: value for i, value in enumerate(
        [7.5, True, 4, fields[4]["choices"][1]["id"], 20, "06:30", "Home"], start=1)}

    def pending(time):
        return call("prompts", "--space", work, *today, "--now-time", time)["prompts"]

    assert not pending("07:59")
    first, = pending("08:01")
    assert first["journal"] == log["id"]
    line = call("prompts", *today, "--now-time", "08:01", raw=True)
    assert line.split("\t")[:2] == [log["id"], first["id"]]
    call("snooze", journal, first["id"], "15", *today, "--now-time", "08:01")
    assert not pending("08:10") and pending("08:17")
    body = draft["body"] + "\nA walk in the sun.\n"
    entry = call("entry", journal, "-", "--prompt", first["id"], "--answers",
                 json.dumps(answers), *today, data=body)
    assert entry["space"] == work and not entry["inbox"]
    assert entry["answers"] == answers and entry["body"] == body
    assert not pending("09:00")
    second, = pending("17:00")
    assert "13:00" <= second["time"] <= "16:00"
    call("skip-prompt", journal, second["id"], *today, "--now-time", "17:00")
    assert not pending("17:01")
    wrong = {fields[3]["id"]: 6}
    call("entry", journal, "--answers", json.dumps(wrong), *today, fail=True)
    answers[fields[1]["id"]] = 8
    call("entry", journal, "--id", entry["id"], "--expected", "stale", "Oops", fail=True)
    updated = call("entry", journal, "--id", entry["id"], "--expected", entry["version"],
                   "--answers", json.dumps(answers), *today)
    assert updated["body"] == body and updated["answers"] == answers
    fields[1]["label"] = "Hours slept"
    call("journal", "--id", journal, "--questions", json.dumps(fields))
    assert call("get", entry["id"])["questions"][1]["label"] == "Hours"
    earlier = call("entry", journal, "--entry-on", "2032-01-11")
    assert earlier["questions"][1]["label"] == "Hours slept"
    for search in (("--journal", journal), ("--kind", "entry")):
        timeline = call("list", *search)["notes"]
        assert [n["id"] for n in timeline] == [entry["id"], earlier["id"]]
    print("Verified prompt windows, snoozing, skipping, typed answers and backdating.")


def review(call):
    today = ("--today", "2032-04-11")
    writing = call("create", "memo", "Writing collection")["id"]
    draft = call("create", "memo", "Orchard draft")["id"]
    captured = call("capture", "Orchard note")["id"]
    call("link", writing, draft)
    call("link", writing, captured)
    assert len(call("list", "--linked-from", writing)["notes"]) == 2
    call("save-filter", "Drafts", "--linked-from", writing, "--kind", "memo")
    assert "Drafts" in [f["name"] for f in call("filters")["filters"]]
    saved = ("--saved", "Drafts")
    call("spaced", *saved, "--kind", "task", fail=True)
    call("session", *saved, *today, fail=True)  # Interactive sessions reject --json.
    due, = call("spaced", *saved, *today)["notes"]
    assert due["id"] == draft and due["review-date"] == today[1]
    skipped = call("session", *saved, *today, raw=True, data="2\n")
    assert "1 of 1" in skipped and today[1] in skipped
    assert not call("history", draft)["history"]
    session = call("session", *saved, *today, raw=True, data="e\nm\n1\n")
    assert "fruitful" in session and "easy" in session
    note = call("get", draft)
    assert "revised" in note["body"] and note["review-on"] > today[1]
    assert not call("spaced", "Orchard", *today)["notes"]
    call("process", captured)
    call("suspend", draft)
    later = ("--today", "2033-04-11")
    only, = call("spaced", *saved, *later)["notes"]
    assert only["id"] == captured
    call("resume", draft)
    assert [n["id"] for n in call("spaced", *saved, *later)["notes"]] == [draft, captured]
    call("rate", draft, "fruitful", *later)
    history = call("history", draft)["history"]
    assert len(history) == 2
    assert {(h["mode"], h["response"]) for h in history} == {
        ("writing", "fruitful"), ("learning", "easy")}
    dated = call("create", "task", "Orchard task", "--due-on", "2033-04-12")["id"]
    assert not call("spaced", "Orchard", "--kind", "task", *later)["notes"]
    result, = call("spaced", "Orchard", "--kind", "task", "--include-dated", *later)["notes"]
    assert result["id"] == dated
    call("delete-filter", "Drafts")
    assert not call("filters")["filters"]
    print("Verified shared review history, local skip, editing, mode changes and saved filters.")


def run(home):
    editor = Path(home) / "test-editor"
    editor.write_text(f"#!{sys.executable}\nimport sys\nwith open(sys.argv[1], 'a') as f:\n    f.write(' revised')\n")
    editor.chmod(0o700)
    env = dict(os.environ, COMMONPLACE_HOME=home, VISUAL=str(editor))
    env.pop("COMMONPLACE_PORT", None)

    def call(*args, data=None, raw=False, fail=False):
        cmd = [binary, *([] if raw else ["--json"]), *args]
        result = subprocess.run(cmd, env=env, input=data, capture_output=True,
                                text=True, timeout=20)
        if fail:
            assert result.returncode != 0, f"Unexpected success for {args}"
            return result.stderr
        if result.returncode:
            raise RuntimeError(f"{args}: {result.stderr}")
        return result.stdout if raw else json.loads(result.stdout)

    with subprocess.Popen([binary, "serve"], env=env) as server:
        try:
            deadline = monotonic() + 15
            while not (Path(home) / "instance.sock").exists():
                if server.poll() is not None or monotonic() > deadline:
                    raise RuntimeError("Local Commonplace service did not start")
                sleep(0.05)
            recurrence(call)
            journals(call)
            review(call)
        finally:
            server.terminate()
            try:
                server.wait(timeout=10)
            except subprocess.TimeoutExpired:
                server.kill()
                raise


with TemporaryDirectory() as home:
    run(home)
