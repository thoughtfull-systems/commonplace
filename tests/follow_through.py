"""Exercise the CLI against a real local instance with no paired devices."""
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import monotonic, sleep

binary = str(Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/commonplace").resolve())


def run(env):
    def call(*args, data=None, raw=False, fail=False):
        cmd = [binary, *([] if raw else ["--json"]), *args]
        result = subprocess.run(cmd, env=env, input=data, capture_output=True,
                                text=True, timeout=15)
        if fail:
            assert result.returncode != 0, f"Unexpected success for {args}"
            return result.stderr
        if result.returncode:
            raise RuntimeError(f"{args}: {result.stderr}")
        return result.stdout if raw else json.loads(result.stdout)

    def ids(*args):
        return [note["id"] for note in call(*args)["notes"]]

    # A capture keeps its identity as its purpose becomes clearer.
    brief = "# Winter garden\n\nPlan the beds."
    uri = call("capture", "-", data=brief, raw=True).strip()
    assert uri.startswith("commonplace:note/")
    project = uri.split("/", 1)[1]
    assert ids("inbox") == [project]
    reference = call("create", "memo", "Gardening")["id"]
    version = call("get", reference)["version"]
    linked = call("link", reference, uri)
    assert call("link", reference, uri)["body"] == linked["body"]
    call("edit", reference, "--expected", version, "Stale draft", fail=True)
    assert call("show", reference, raw=True) == linked["body"]
    assert call("links", reference, raw=True).strip() == uri
    assert call("links", reference)["links"] == [project]
    task = call("convert", uri, "task")
    assert task["id"] == project and not task["inbox"]
    assert ids("execute") == [project]
    assert ids("backlinks", uri) == [reference]
    assert call("convert", uri, "project")["body"] == brief
    call("convert", uri, "task", fail=True)
    assert ids("search", "wint", "--kind", "project") == [project]
    assert ids("list", "--backlinks", uri) == [reference]
    assert ids("plan") == [project] and not ids("execute")
    call("queue", reference)
    assert reference in ids("plan")
    call("unqueue", reference)
    assert reference not in ids("plan")
    print("Converted a linked capture into a task and then a project. The link survived.")

    one = call("create", "task", "--project", uri, "-", data="Order seeds")["id"]
    two = call("create", "task", "Sow seeds", "--project", uri)["id"]
    members = ids("list", "--project", uri)
    assert set(members) == {one, two}
    call("reorder", members[1], "up")
    assert ids("list", "--project", uri) == members[::-1]
    call("reorder", members[1], "down")
    assert ids("list", "--project", uri) == members
    assert call("show", two, raw=True) == "Sow seeds"
    printed = call("print", two, raw=True)
    assert brief in printed and "Sow seeds" in printed
    assert call("print", two)["project-brief"]["id"] == project
    assert ids("execute") == [project] and not ids("plan")

    # Use a fixed calendar for views so these checks work on any date.
    before = ("--today", "2027-02-01")
    due = ("--today", "2027-02-02")
    call("update", two, "--due-on", "2027-02-02")
    assert ids("execute", *before) == [project]
    assert two in ids("review", *before)
    assert set(ids("execute", *due)) == {project, two}
    call("update", uri, "--status", "maybe", "--scheduled-on", "2027-03-01")
    assert ids("execute", *due) == [two]
    call("update", two, "--scheduled-on", "2027-02-01", "--due-on", "-")
    assert ids("execute", *before) == [two]
    call("requeue", two)
    assert ids("inbox") == [two] and not ids("execute", *before)
    call("process", two)
    call("update", two, "--scheduled-on", "2027-02-30", fail=True)
    call("update", two, "--due-on", "-", "--due-on", "-", fail=True)
    assert ids("execute", *before) == [two]

    call("wait", two, "The seed catalog")
    assert not ids("execute", *before)
    review = call("review", *before)["notes"]
    assert any(n["id"] == two and n["section"] == "Waiting" for n in review)
    assert "The seed catalog" in call("review", *before, raw=True)
    wait = call("wait", two, "--blocked-by", one)
    assert wait["blocked-by"] == one and not wait.get("waiting-for")
    call("wait", one, "--blocked-by", two, fail=True)
    assert not ids("execute", *before)
    call("complete", one)
    assert ids("execute", *before) == [two]
    call("reopen", one)
    assert not ids("execute", *before)
    call("unwait", two)
    assert ids("execute", *before) == [two]
    call("update", two, "--status", "someday")
    sections = {n["id"]: n["section"] for n in call("review", *before)["notes"]}
    assert sections == {project: "Maybe", two: "Someday"}
    call("update", two, "--status", "active")
    call("update", uri, "--status", "active", "--scheduled-on", "-")
    call("complete", one)
    call("complete", two)
    assert ids("plan") == [project]
    assert not call("get", project)["completed"]
    print("Verified ordered tasks, project brief, independent dates, waits and planning.")

    # Only the actual members of a project travel with it.
    personal = call("status")["default"]
    work = call("create-space", "Work")["id"]
    call("move", two, work, fail=True)
    assert call("move", uri, work)["id"] == project
    assert set(ids("list", "--space", work)) == {project, one, two}
    assert ids("list", "--space", personal) == [reference]
    assert ids("backlinks", uri) == [reference]
    assert call("get", uri)["space"] == work
    assert ids("search", "winter", "--space", work) == [project]
    assert ids("search", "winter", "--space", personal) == []
    assert call("capture", "Remember the hose")["space"] == personal
    three = call("create", "task", "Water plants", "--project", uri)
    assert three["space"] == work and not three["inbox"]
    assert ids("execute", "--space", work) == [project]
    template = call("copy", uri)["id"]
    copies = call("list", "--project", template)["notes"]
    assert template != project and len(copies) == 3
    originals = {one, two, three["id"]}
    assert all(n["id"] not in originals and not n["completed"] for n in copies)
    call("update", three["id"], "--project", "-")
    assert call("move", three["id"], personal)["space"] == personal

    for enable, disable, key in (("archive", "unarchive", "archived"),
                                 ("trash", "restore", "trashed")):
        call(enable, one)
        call(enable, uri)
        assert call("get", two)[key]
        assert not call("get", reference)[key]
        if key == "trashed":
            assert set(ids("list", "--view", "trash")) == {project, one, two}
        else:
            assert project in ids("search", "winter")
        call(disable, uri)
        assert call("get", one)[key] and not call("get", two)[key]
        call(disable, one)
    print("Verified offline moves, capture destinations, project copies, archive and Trash.")


with TemporaryDirectory() as home:
    env = dict(os.environ, COMMONPLACE_HOME=home)
    env.pop("COMMONPLACE_PORT", None)
    with subprocess.Popen([binary, "serve"], env=env) as server:
        try:
            deadline = monotonic() + 15
            while not (Path(home) / "instance.sock").exists():
                if server.poll() is not None or monotonic() > deadline:
                    raise RuntimeError("Local Commonplace service did not start")
                sleep(0.05)
            run(env)
        finally:
            server.terminate()
            try:
                server.wait(timeout=10)
            except subprocess.TimeoutExpired:
                server.kill()
                raise
