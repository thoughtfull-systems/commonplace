"""Exercise the built clipper, native host and a disposable library in headless Firefox."""
from base64 import b64decode
import http.server
import json
import os
from pathlib import Path
import socket
from subprocess import Popen, check_output, run
import sys
from tempfile import TemporaryDirectory
from threading import Thread
from time import monotonic, sleep
from zipfile import ZipFile

PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII='
ARTICLE = """<!doctype html><html lang="en"><head><title>Reading in winter</title>
<meta name="author" content="Pat Avery">
<meta name="twitter:label1" content="Written by">
<meta name="twitter:data1" content="Taylor Turner">
<meta property="article:published_time" content="2026-11-13T16:45:02Z"><meta property="og:image" content="ORIGIN/photos/cover.png"></head>
<body>
<aside><a rel="author">Related author</a></aside>
<main><article><h1>Reading in winter</h1>
<ul class="elementor-post-info"><li itemprop="author"><a href="/writer">
<span class="elementor-post-info__item--type-author">Taylor Turner</span></a></li></ul>
<img src="/photos/cover.png" width="520" height="332" alt="Winter landscape">
<p>Begin with a long passage of a story in an armchair, with a blanket around your knees.
Bring a cup of coffee, a notebook, and a pen. Write down the questions that spring to mind.</p>
<picture><source srcset="book.png" type="image/png">
<img src="book.jpg" width="260" height="166" alt="Open book"></picture>
<figure><img src="/photos/illustration" width="260" height="166" alt="Coffee cup"></figure>
<p>Follow the <a href="/other">reading guide</a>. It includes titles under $10 and under $20.</p>
<p>One more image: <img src="/photos/illustration" width="260" height="166" alt="Another cup"> in a sentence.</p>
<p>The following missing image should be saved as a link.</p>
<img src="/missing.png" width="260" height="166" alt="Unavailable">
<p>End the reading session by writing a brief reflection, and save the page number for next time.</p>
</article></main></body></html>"""


def make_pdf():
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Resources <<>> >>",
    ]
    pdf = bytearray(b"%PDF-1.4\n")
    offsets = []
    for i, obj in enumerate(objects, 1):
        offsets.append(len(pdf))
        pdf.extend(f"{i} 0 obj\n".encode() + obj + b"\nendobj\n")
    xref = len(pdf)
    pdf.extend(b"xref\n0 4\n0000000000 65535 f \n")
    for offset in offsets:
        pdf.extend(f"{offset:010} 00000 n \n".encode())
    pdf.extend(f"trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode())
    return bytes(pdf)


PDF = make_pdf()


# These fixtures run Defuddle in Firefox without sending requests to YouTube.
VIDEOS = {
    "watch": "https://www.youtube.com/watch?v=Fall_4-21Am&list=other&t=20",
    "loaded": "https://m.youtube.com/watch?v=WinterTime1",
    "short": "https://www.youtube.com/shorts/Fall_4-21Am/",
    "missing": "https://youtu.be/Fall_4-21Am?si=share",
}
VIDEO = """<!doctype html><html lang="en"><head><title>Winter planting - YouTube</title>
<meta property="og:title" content="Winter planting"><meta property="og:url" content="SOURCE">
<script type="application/ld+json">{
  "@type":"VideoObject","name":"Winter planting","url":"SOURCE","description":"A garden in November.",
  "author":{"@type":"Person","name":"Alex Rowe"},"uploadDate":"2026-11-17T08:00:00Z"
}</script></head><body>
<ytd-video-owner-renderer><div id="channel-name"><a href="/@alex">Alex Rowe</a></div></ytd-video-owner-renderer>
<h1>Winter planting</h1>
ROWS
</body></html>"""
TRACK = """
<script>
var ytInitialPlayerResponse = {
  "videoDetails":{"videoId":"Fall_4-21Am"},
  "captions":{"playerCaptionsTracklistRenderer":{"captionTracks":[
    {"languageCode":"en","baseUrl":"https://www.youtube.com/api/timedtext?v=Fall_4-21Am"}
  ]}}
};
</script>"""
SEGMENTS = """
<ytd-engagement-panel-section-list-renderer visibility="ENGAGEMENT_PANEL_VISIBILITY_EXPANDED"
    target-id="engagement-panel-searchable-transcript">
<div id="segments-container">
<ytd-transcript-segment-renderer><span class="segment-timestamp">0:00</span>
<span class="segment-text">Start with germination.</span></ytd-transcript-segment-renderer>
<ytd-transcript-segment-renderer><span class="segment-timestamp">1:02:03</span>
<span class="segment-text">Photoperiod affects the winter harvest.</span></ytd-transcript-segment-renderer>
</div></ytd-engagement-panel-section-list-renderer>"""
# A newer panel appears after expanding the description and clicking its button.
PANEL = """
<div id="description-inline-expander"><button id="expand">More</button></div>
<script>
document.querySelector("#expand").onclick = () => {
  const control = document.createElement("ytd-video-description-transcript-section-renderer");
  const button = document.createElement("button");
  button.textContent = "Show transcript";
  control.append(button);
  button.onclick = () => setTimeout(() => {
    document.body.insertAdjacentHTML("beforeend", `
      <ytd-engagement-panel-section-list-renderer visibility="ENGAGEMENT_PANEL_VISIBILITY_EXPANDED">
      <transcript-segment-view-model><span class="ytwTranscriptSegmentViewModelTimestamp">2:07</span>
      <span class="ytAttributedStringHost">Vernalization takes a cold spell.</span></transcript-segment-view-model>
      </ytd-engagement-panel-section-list-renderer>`);
  }, 120);
  setTimeout(() => document.body.append(control), 120);
}
</script>"""


class Article(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        case = self.path.split("/")[1]
        if case not in VIDEOS:
            self.send_error(404)
            return
        (self.server.root / (case + "-status")).write_bytes(self.rfile.read(int(self.headers["Content-Length"])))
        self.send_response(204)
        self.end_headers()

    def do_GET(self):
        if self.path.lstrip("/") in VIDEOS:
            case = self.path.lstrip("/")
            rows = {"watch": TRACK, "loaded": SEGMENTS, "short": PANEL, "missing": ""}[case]
            page = VIDEO.replace("SOURCE", VIDEOS[case]).replace("ROWS", rows)
            mime, content = "text/html; charset=utf-8", page.encode()
        elif self.path == "/download?id=20":
            mime, content = "application/pdf", PDF
        elif self.path == "/article":
            base = f"http://127.0.0.1:{self.server.server_port}"
            mime, content = "text/html; charset=utf-8", ARTICLE.replace("ORIGIN", base).encode()
        elif self.path == "/photos/illustration":
            self.send_response(302)
            self.send_header("Location", "/cup.png")
            self.end_headers()
            return
        elif self.path in ("/cup.png", "/photos/cover.png", "/photos/book.png"):
            mime, content = "image/png", b64decode(PNG)
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", mime)
        if mime == "application/pdf":
            self.send_header("Content-Disposition", "inline; filename=Guide.pdf; filename*=UTF-8''Field%20Guide.pdf")
        self.send_header("Content-Length", str(len(content)))
        self.end_headers()
        self.wfile.write(content)


# Firefox's built-in Marionette protocol permits temporary extension installation
# without signing, WebDriver dependencies, or modifying a normal Firefox profile.
def drive(profile, url, local, addon, process):
    with socket.create_connection(("127.0.0.1", int((profile / "MarionetteActivePort").read_text()))) as sock:
        sock.settimeout(45)
        with sock.makefile("rb") as stream:
            def read():
                length = bytearray()
                while (byte := stream.read(1)) != b":":
                    if not byte:
                        raise RuntimeError("Firefox closed the connection")
                    length += byte
                return json.loads(stream.read(int(length)))

            def command(name, **args):
                payload = json.dumps([0, 1, name, args]).encode()
                sock.sendall(str(len(payload)).encode() + b":" + payload)
                _, _, error, result = read()
                assert error is None, error
                return result

            read()
            command("WebDriver:NewSession", capabilities={})
            command("Addon:Install", path=str(addon), temporary=True)
            command("WebDriver:Navigate", url=url)
            wait_for(profile.parent / "article-second", process)
            command("WebDriver:Navigate", url=url.replace("/article", "/download?id=20#page=1"))
            wait_for(profile.parent / "pdf-second", process)
            command("WebDriver:Navigate", url=local)
            wait_for(profile.parent / "local-second", process)
            for case in VIDEOS:
                command("WebDriver:Navigate", url=url.replace("/article", "/" + case))
                wait_for(profile.parent / (case + "-status"), process)


def wait_for(file, process):
    deadline = monotonic() + 45
    while not file.exists():
        assert process.poll() is None and monotonic() < deadline, f"Timed out waiting for {file.name}"
        sleep(0.1)


def test(root):
    profile = root / "profile"
    profile.mkdir()
    (profile / "user.js").write_text(
        'user_pref("browser.dom.window.dump.enabled", true);\n'
        'user_pref("devtools.console.stdout.chrome", true);\n'
        'user_pref("marionette.port", 0);\n'
        'user_pref("browser.shell.checkDefaultBrowser", false);\n'
        'user_pref("browser.startup.homepage_override.mstone", "ignore");\n'
        'user_pref("browser.startup.firstrunSkipsHomepage", true);\n'
        'user_pref("browser.tabs.warnOnClose", false);\n'
    )
    build = Path("dist")
    manifest = json.loads((build / "manifest.json").read_text())
    assert set(manifest["permissions"]) == {"activeTab", "nativeMessaging", "scripting"}
    # The automatic test click needs the URL that activeTab normally supplies.
    manifest["permissions"].append("tabs")
    manifest["host_permissions"] = ["http://127.0.0.1/*"]
    addon = root / "clipper.xpi"
    with ZipFile(addon, "w") as archive:
        for file in build.iterdir():
            if file.name == "content.js":
                # Give the extractor a YouTube address while keeping browser traffic local.
                code = file.read_text()
                footer = "CommonplaceClip.capture();"
                assert footer in code
                archive.writestr(file.name, code.replace(footer, """
const fixture = new Map(Object.entries(""" + json.dumps(VIDEOS) + """)).get(location.pathname.slice(1));
if (fixture) globalThis.fetch = async url => {
    if (String(url).includes('/api/timedtext')) {
        return new Response('<transcript><text start="0">Start with germination.</text>' +
            '<text start="3723.1">Photoperiod affects the winter harvest.</text></transcript>');
    }
    throw new TypeError("No external network in transcript tests");
};
CommonplaceClip.capture(fixture);
"""))
            elif file.name == "background.js":
                code = file.read_text().replace("browser.action.onClicked.addListener", "onTestClick")
                archive.writestr(file.name, r"""
function onTestClick(clip) {
    browser.tabs.onUpdated.addListener((id, changes, tab) => {
        if (changes.status !== 'complete' || !tab.url) return;
        if (/\/(watch|loaded|short|missing)$/.test(tab.url)) {
            clip(tab).then(async () => {
                const badge = await browser.action.getBadgeText({tabId:id});
                const title = await browser.action.getTitle({tabId:id});
                await fetch(tab.url + '/status', { method:'POST', body: JSON.stringify({badge,title}) });
            });
        } else if (tab.url.endsWith('/article') || decodeURIComponent(tab.url).includes('/download?id=20') ||
            (tab.url.startsWith('file:') && tab.url.includes('Local%20'))) clip(tab);
    });
}
""" + code)
            elif file.name != "manifest.json":
                archive.write(file, file.name)
        archive.writestr("manifest.json", json.dumps(manifest))
    binary = os.getenv("COMMONPLACE_TEST_CLI")
    library = root / "library"
    env = {**os.environ, "COMMONPLACE_HOME": str(library)}
    env.pop("COMMONPLACE_CLIPPER_TEST_HOST", None)
    if binary:
        binary = str(Path(binary).resolve(strict=True))
        env.pop("DISPLAY", None)
        env.pop("WAYLAND_DISPLAY", None)
        host_path = Path(check_output([sys.executable, "register.py", binary],
                                      env=dict(env, HOME=str(root)), text=True).strip())
        registered = json.loads(host_path.read_text())
        env["COMMONPLACE_CLIPPER_TEST_HOST"] = registered["path"]
        # Use a disposable instance even if Firefox inherits a desktop session.
        def cli(*args):
            return json.loads(check_output([binary, "--json", *args], env=env))
        cli("status")

    # Drop the first response to verify the identical retry.
    host = root / "host"
    host.write_text(f"""#!{sys.executable}
import json, os, pathlib, struct, subprocess, sys
path = pathlib.Path(__file__).parent
reader = sys.stdin.buffer
size, = struct.unpack('=I', reader.read(4))
request = reader.read(size)
payload = json.loads(request)
if payload["type"] == "import-local-pdf":
    kind = "local"
else:
    sources = {{v:k for k,v in {VIDEOS!r}.items()}}
    kind = "pdf" if "pdf" in payload else sources.get(payload["clip"]["url"], "article")
program = os.getenv("COMMONPLACE_CLIPPER_TEST_HOST")
if program:
    env = dict(os.environ, COMMONPLACE_HOME=str(path / "library"))
    frame = struct.pack("=I", size) + request
    result = subprocess.check_output([program], env=env, input=frame)
    (path / (kind + "-reply")).write_bytes(result[4:])
else:
    data = json.dumps({{'ok':True,'clip':{{'note':'saved','space':'default','images':['image']}}}}).encode()
    result = struct.pack('=I',len(data))+data
if not (path / (kind + "-first")).exists():
    (path / (kind + "-first")).write_bytes(request)
else:
    (path / (kind + "-second")).write_bytes(request)
    sys.stdout.buffer.write(result)
""")
    host.chmod(0o700)
    gecko = manifest["browser_specific_settings"]["gecko"]["id"]
    name = "systems.thoughtfull.commonplace" + (".dev" if "-dev@" in gecko else "")
    if binary:
        assert registered["name"] == name and registered["allowed_extensions"] == [gecko]
    else:
        hosts = root / ".mozilla" / "native-messaging-hosts"
        hosts.mkdir(parents=True)
        host_path = hosts / f"{name}.json"
        registered = {
            "type": "stdio", "name": name, "description": "Test clipper",
            "allowed_extensions": [gecko],
        }
    host_path.write_text(json.dumps({**registered, "path": str(host)}))
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Article) as server:
        server.root = root
        Thread(target=server.serve_forever, daemon=True).start()
        url = f"http://127.0.0.1:{server.server_port}/article"
        with Popen([os.getenv("FIREFOX", "firefox"), "--headless", "--no-remote", "--profile", profile, "--marionette", "about:blank"],
                   env={**env, "HOME": str(root), "XDG_CONFIG_HOME": str(root / ".config")}) as process:
            try:
                wait_for(profile / "MarionetteActivePort", process)
                local = root / "Local #1 – 25%.PDF"
                local.write_bytes(PDF)
                address = local.as_uri() + "#page=1"
                drive(profile, url, address, addon, process)
                request = json.loads((root / "article-second").read_bytes())
                assert request == json.loads((root / "article-first").read_bytes())
                clip = request["clip"]
                assert request["type"] == "import-web-clip" and request["capture-id"]
                assert clip["title"] == "Reading in winter" and clip["url"] == url
                assert clip["authors"] == ["Taylor Turner"] and clip["published-on"] == "2026-11-13"
                assert request["images"] == [{"data": PNG}] * 3, "Missing cover or inline image"
                body = clip["body"]
                assert [x for x in body if isinstance(x, dict)] == [
                    {"image": 0, "alt": "Winter landscape"},
                    {"image": 1, "alt": "Open book"},
                    {"image": 2, "alt": "Coffee cup"}, {"image": 2, "alt": "Another cup"}]
                markdown = "".join(x for x in body if isinstance(x, str))
                assert "/missing.png" in markdown and "/other" in markdown and r"\$10" in markdown
                if binary:
                    reply = json.loads((root / "article-reply").read_bytes())
                    assert reply["ok"], reply
                    note = cli("get", reply["clip"]["note"])
                    cover, book, image = reply["clip"]["images"]
                    assert note["body"].count("![[" + cover) == 1
                    assert note["body"].count("![[" + book) == 1
                    assert note["kind"] == "article" and note["source-url"] == url
                    assert note["body"].count("![[" + image) == 2
                    assert note["authors"] == clip["authors"] and note["published-on"] == clip["published-on"]
                    assert len(cli("list", "--kind", "article")["notes"]) >= 1 and cli("inbox")["notes"] == []
                    assert Path(cli("open-file", image)["path"]).read_bytes() == b64decode(PNG)
                pdf = json.loads((root / "pdf-second").read_bytes())
                assert pdf == json.loads((root / "pdf-first").read_bytes())
                assert pdf["capture-id"] != request["capture-id"]
                source = url.replace("/article", "/download?id=20#page=1")
                assert pdf["clip"] == {"url": source, "title": "Field Guide.pdf"}, pdf["clip"]
                assert b64decode(pdf["pdf"]) == PDF
                assert "images" not in pdf and "body" not in pdf["clip"]
                if binary:
                    reply = json.loads((root / "pdf-reply").read_bytes())
                    assert reply["ok"], reply
                    key = reply["clip"]["note"]
                    note = cli("get", key)
                    assert note["kind"] == "file" and note["file-mime"] == "application/pdf"
                    assert note["file-name"] == "Field Guide.pdf" and note["source-url"] == source
                    assert note["file-available"] and note["file-size"] == len(PDF)
                    assert not note["inbox"] and note["space"] == reply["clip"]["space"]
                    assert cli("inbox")["notes"] == []
                    assert Path(cli("open-file", key)["path"]).read_bytes() == PDF
                capture = json.loads((root / "local-second").read_bytes())
                assert capture == json.loads((root / "local-first").read_bytes())
                assert capture["capture-id"] and capture["capture-id"] != pdf["capture-id"]
                assert capture == {"type": "import-local-pdf", "url": address, "capture-id": capture["capture-id"]}
                if binary:
                    reply = json.loads((root / "local-reply").read_bytes())
                    assert reply["ok"], reply
                    key = reply["clip"]["note"]
                    local.unlink()
                    note = cli("get", key)
                    assert note["kind"] == "file" and note["file-mime"] == "application/pdf"
                    assert note["file-name"] == local.name and note["body"] == local.name
                    assert not note.get("source-url") and str(root) not in json.dumps(note)
                    assert not note["inbox"] and note["space"] == reply["clip"]["space"]
                    assert len(cli("list")["notes"]) == 3 + len(VIDEOS) and cli("inbox")["notes"] == []
                    assert Path(cli("open-file", key)["path"]).read_bytes() == PDF
                for case, address in VIDEOS.items():
                    badge = json.loads((root / (case + "-status")).read_bytes())
                    assert badge["badge"] in ("✓", "!"), badge
                    message = json.loads((root / (case + "-second")).read_bytes())
                    assert message == json.loads((root / (case + "-first")).read_bytes())
                    clip = message["clip"]
                    markdown = "".join(part for part in clip["body"] if isinstance(part, str))
                    assert clip["url"] == address and clip["title"] == "Winter planting", clip
                    assert clip["authors"] == ["Alex Rowe"] and clip["published-on"] == "2026-11-17"
                    assert "A garden in November." in markdown
                    if case == "missing":
                        assert badge["badge"] == "!" and "without a transcript" in badge["title"], badge
                        assert "Transcript unavailable" in markdown and "&t=" not in markdown
                    else:
                        assert badge["badge"] == "✓" and "## Transcript" in markdown, badge
                        if case == "short":
                            assert "[2:07](https://www.youtube.com/watch?v=Fall_4-21Am&t=127)" in markdown, markdown
                            assert markdown.count("Vernalization takes a cold spell.") == 1
                        else:
                            key = "WinterTime1" if case == "loaded" else "Fall_4-21Am"
                            watch = f"https://www.youtube.com/watch?v={key}"
                            assert f"[0:00]({watch}&t=0)" in markdown, markdown
                            assert f"[1:02:03]({watch}&t=3723)" in markdown, markdown
                            assert markdown.count("Photoperiod affects the winter harvest.") == 1
                    if binary:
                        reply = json.loads((root / (case + "-reply")).read_bytes())
                        assert reply["ok"], reply
                        note = cli("get", reply["clip"]["note"])
                        assert note["kind"] == "article" and note["source-url"] == address
                        assert not note["inbox"] and markdown in note["body"]
                        assert note["authors"] == clip["authors"] and note["published-on"] == clip["published-on"]
                        if case == "short":
                            match, = cli("search", "Vernalization")["notes"]
                            assert match["id"] == note["id"]
            finally:
                process.terminate()
                if binary:
                    run([binary, "stop"], env=env, check=True)
                server.shutdown()


with TemporaryDirectory() as tmp:
    test(Path(tmp))
