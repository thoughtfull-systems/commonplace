"""Three peers with isolated temporary homes, using the real CLI and local UDP."""
from base64 import b64decode
from contextlib import ExitStack
import json
import os
import shutil
from pathlib import Path
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import monotonic, sleep

binary = str(Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/commonplace").resolve())


def wait_for(predicate, timeout=12):
    start = monotonic()
    while monotonic() - start < timeout:
        if predicate():
            return
        sleep(0.12)
    raise TimeoutError(f"Condition not met after {timeout}s: {predicate}")


class Peer:
    def __init__(self, stack):
        self.home = Path(stack.enter_context(TemporaryDirectory()))
        self.env = dict(os.environ, COMMONPLACE_HOME=str(self.home))
        self.env.pop("COMMONPLACE_PORT", None)
        self.process = None
        stack.callback(self.stop)
        self.start()

    def start(self):
        self.process = subprocess.Popen([binary, "serve"], env=self.env)

        def listening():
            if self.process.poll() is not None:
                raise RuntimeError("service exited early")
            return (self.home / "instance.sock").exists()

        wait_for(listening)
        wait_for(lambda: self.call("status")["network"] == "ready")

    def stop(self):
        if self.process and self.process.poll() is None:
            self.process.terminate()
            self.process.wait(timeout=10)

    def call(self, *args, data=None, fail=False):
        result = subprocess.run([binary, "--json", *args], env=self.env,
                                input=data, capture_output=True, text=True, timeout=30)
        if fail:
            assert result.returncode != 0
            return result.stderr
        if result.returncode:
            raise RuntimeError(result.stderr)
        return json.loads(result.stdout)


with TemporaryDirectory() as cold:
    # The first CLI command starts its own background process. The local socket
    # may be available a little before the network is ready to issue invites.
    env = dict(os.environ, COMMONPLACE_HOME=cold)
    for name in ("DISPLAY", "WAYLAND_DISPLAY", "COMMONPLACE_PORT"):
        env.pop(name, None)
    try:
        invite = subprocess.check_output([binary, "invite"], env=env, timeout=25)
        assert invite.startswith(b"commonplace:join/")
    finally:
        subprocess.run([binary, "stop"], env=env, check=True, timeout=10)
        wait_for(lambda: not (Path(cold) / "instance.sock").exists())
    print("A first-run invitation started the local service and waited for the network.")


with ExitStack() as stack:
    desktop, phone, server = (Peer(stack) for _ in range(3))
    private = desktop.call("create-space", "Private")["id"]
    personal = desktop.call("status")["default"]
    desktop.call("default", private)
    secret_note = desktop.call("capture", "Private note")
    desktop.call("default", personal)
    token = desktop.call("invite")["ticket"]
    assert phone.call("join", "-", data=token)["id"] == personal
    assert phone.call("status")["default"] == personal
    assert phone.call("list")["notes"] == []
    server.call("join", "-", data=token, fail=True)
    server.call("join", "-", data=desktop.call("invite")["ticket"])
    print("Paired two devices to one space. Unshared notes stayed private. Ticket replay rejected.")
    desktop.stop()
    note = phone.call("capture", "-", data="# A **new** idea\nA multiline memo 📝")
    assert note["inbox"] and note["title"] == "A new idea"
    assert not server.call("list")["notes"]
    phone.stop()
    phone.start()
    assert phone.call("inbox")["notes"] == [note]
    desktop.start()
    phone.call("sync")
    wait_for(lambda: desktop.call("inbox", "--space", personal)["notes"] == [note], 40)
    print("Offline capture survived restart and reached the desktop.")
    uri = "commonplace:note/" + note["id"]
    update = desktop.call("edit", uri, "--expected", note["version"], "-", data="Edited from CLI\nCafé")
    assert "changed" in desktop.call("edit", uri, "--expected", note["version"], "stale", fail=True)
    desktop.call("process", uri)
    wait_for(lambda: phone.call("get", uri)["body"] == update["body"] and not phone.call("inbox")["notes"])
    wait_for(lambda: server.call("search", "cafe")["notes"] == phone.call("list")["notes"])
    assert phone.call("search", "cafe")["notes"][0]["id"] == note["id"]
    assert server.call("list")["notes"] == phone.call("list")["notes"]
    print("CLI edits, guard, Inbox processing and full-text search verified on synced peers.")
    # The full-copy hub must preserve actual bytes in its independent backup.
    attachment_path = desktop.home / "attachment-input.txt"
    attachment_bytes = b"Offline attachment\x00with bytes"
    attachment_path.write_bytes(attachment_bytes)
    attachment = desktop.call("import", str(attachment_path), "--mime", "text/plain")
    assert not attachment["inbox"]
    desktop.call("sync")
    wait_for(lambda: any(n["id"] == attachment["id"] and n["file-available"]
                         for n in server.call("list", "--kind", "file")["notes"]), 40)
    assert Path(server.call("open-file", attachment["id"])["path"]).read_bytes() == attachment_bytes
    # An unreachable peer must not hold up propagation to other paired peers.
    server.stop()
    desktop.call("sync")
    sleep(0.6)
    for body in ("Another edit", "Last edit"):
        desktop.call("edit", uri, body)
        wait_for(lambda: phone.call("get", uri)["body"] == body, timeout=6)
    print("An offline peer did not delay edits to an online device.")
    phone.call("stop")
    phone.process.wait(timeout=10)
    desktop.stop()
    backup = Path(stack.enter_context(TemporaryDirectory())) / "restored"
    shutil.copytree(server.home, backup, ignore=shutil.ignore_patterns("opened", "instance.sock"))
    server.home = backup
    server.env["COMMONPLACE_HOME"] = str(backup)
    server.start()
    assert server.call("get", uri)["body"] == update["body"]
    assert Path(server.call("open-file", attachment["id"])["path"]).read_bytes() == attachment_bytes
    print("A filesystem backup of the stopped headless peer restored notes and attachments independently.")
    # The hub can carry changes between devices that never overlap online.
    desktop.start()
    server.call("sync")
    wait_for(lambda: server.call("get", uri)["body"] == "Last edit", 40)
    server.call("edit", uri, "Via the hub")
    wait_for(lambda: desktop.call("get", uri)["body"] == "Via the hub")
    server.stop()
    phone.start()
    phone.call("sync")
    wait_for(lambda: phone.call("get", uri)["body"] == "Via the hub", 40)
    print("Peers that were online at different times exchanged updates through a hub.")

    populated = Peer(stack)
    first = populated.call("capture", "Keep this local")
    populated.call("join", "-", data=desktop.call("invite")["ticket"])
    assert populated.call("status")["default"] == first["space"]
    assert populated.call("get", first["id"]) == first
    assert populated.call("get", uri)["body"] == "Via the hub"
    populated.call("unpair", personal, desktop.call("status")["device"])
    assert populated.call("get", uri)["body"] == "Via the hub"
    assert all(not space["peers"] for space in populated.call("status")["spaces"])
    print("Joining kept existing local captures and defaults. Unpairing kept the local copy.")

    # A move syncs independently on the two spaces. One peer has both spaces,
    # the other only the source. The reference is a Markdown link, not a child.
    work = desktop.call("create-space", "Work")["id"]
    phone.call("join", "-", data=desktop.call("invite", work)["ticket"])
    server.start()
    project = desktop.call("convert", uri, "project")["id"]
    task = desktop.call("create", "task", "Finish draft", "--project", project)["id"]
    reference = desktop.call("create", "memo", f"Read [[{project}|the project]]")["id"]
    desktop.call("sync")
    wait_for(lambda: all(len(p.call("list", "--project", project)["notes"]) == 1
                         for p in (phone, server)), 40)
    assert phone.call("execute")["notes"][0]["id"] == project
    desktop.stop()
    phone.call("complete", task)
    phone.call("move", uri, work)
    phone.stop()
    phone.start()
    assert phone.call("get", task)["completed"]
    desktop.start()
    phone.call("sync")
    wait_for(lambda: any(n["id"] == project for n in desktop.call("list", "--space", work)["notes"]), 40)
    wait_for(lambda: all(n["id"] not in (project, task) for n in server.call("list")["notes"]), 40)
    assert desktop.call("get", uri)["space"] == work
    assert desktop.call("get", task)["completed"]
    assert desktop.call("plan")["notes"][0]["id"] == project
    assert desktop.call("backlinks", uri)["notes"][0]["id"] == reference
    assert server.call("get", reference)["space"] == personal
    server.call("get", uri, fail=True)
    print("Offline project move preserved links and completed tasks. A source-only peer lost access.")

    # Share the note's schedule and structured data, keeping filters local.
    desktop.call("save-filter", "Working drafts", "--kind", "memo")
    rated = desktop.call("rate", reference, "fruitful")
    journal = desktop.call("journal", "Garden log", "--prompts", '[{"time":"01:00"}]',
                           "--questions", '[{"type":"text","label":"Seeds"}]')
    series = desktop.call("series", "Order seeds", "--project", project, "--unit", "year",
                          "--mode", "jump")["id"]
    wait_for(lambda: len(phone.call("list", "--series", series)["notes"]) == 1, 40)
    wait_for(lambda: phone.call("get", reference).get("review-on") == rated["review-on"], 40)
    assert not phone.call("filters")["filters"]
    assert phone.call("history", reference)["history"][0]["response"] == "fruitful"
    prompt, = phone.call("prompts", "--now-time", "09:00", "--today", "2032-01-15")["prompts"]
    answers = {journal["questions"][0]["id"]: "Parsnips"}
    entry = phone.call("entry", journal["id"], "--answers", json.dumps(answers),
                       "--prompt", prompt["id"], "--today", "2032-01-15")
    first, = phone.call("list", "--series", series)["notes"]
    phone.call("skip", first["id"], "--comment", "Seeds left over")
    wait_for(lambda: len(desktop.call("list", "--series", series)["notes"]) == 2, 40)
    wait_for(lambda: server.call("search", "Parsnips")["notes"] == [entry], 40)
    assert not server.call("prompts", "--now-time", "10:00", "--today", "2032-01-15")["prompts"]
    assert desktop.call("get", first["id"])["comment"] == "Seeds left over"
    assert desktop.call("list", "--series", series) == phone.call("list", "--series", series)
    print("Reviews, journal answers, prompt status and recurring tasks synced. Filters stayed local.")

    # An article's hidden images must still reach a full-copy peer. After
    # disconnecting, even a new peer process should be able to read the clip.
    cup = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII='
    frame = json.dumps({
        "type": "import-web-clip",
        "clip": {"title": "Travel", "url": "https://example.org/travel",
                 "body": ["Notes on a journey\n\n", {"image": 0, "alt": "Coffee"}]},
        "images": [{"data": cup}],
    }).encode()
    response = subprocess.check_output([binary, "firefox-host"], env=desktop.env,
                                       input=struct.pack("=I", len(frame)) + frame, timeout=25)
    assert int.from_bytes(response[:4], sys.byteorder) == len(response) - 4
    saved = json.loads(response[4:])["clip"]
    article = saved["note"]
    picture, = saved["images"]
    assert saved["space"] == personal and not desktop.call("get", article)["inbox"]
    assert desktop.call("list", "--linked-from", article)["notes"][0]["id"] == picture
    desktop.call("sync")
    wait_for(lambda: any(n["id"] == picture and n["file-available"]
                         for n in server.call("list", "--kind", "file", "--include-owned")["notes"]), 40)
    desktop.stop()
    phone.stop()
    server.stop()
    server.start()
    assert server.call("list", "--kind", "article")["notes"][0]["links"] == [picture]
    assert Path(server.call("open-file", picture)["path"]).read_bytes() == b64decode(cup)
    assert picture not in [n["id"] for n in server.call("list", "--kind", "file")["notes"]]
    print("A full-copy peer reopened a Firefox article and its inline picture offline after restart.")
