"""Register a locally built Commonplace executable with Firefox on Linux."""
import json
from pathlib import Path
import shlex
import subprocess
import sys


def register(program, home):
    program = Path(program).resolve(strict=True)
    version = subprocess.check_output([program, "--version"], text=True).strip()
    if not version.startswith("Commonplace ") or not version.endswith(("(commonplace-next)", "(commonplace-next-dev)")):
        raise ValueError(f"Unexpected Commonplace version: {version}")
    dev = version.endswith("-dev)")
    name = "systems.thoughtfull.commonplace" + (".dev" if dev else "")
    extension = "web-clipper" + ("-dev" if dev else "") + "@commonplace.thoughtfull.systems"
    hosts = home / ".mozilla" / "native-messaging-hosts"
    hosts.mkdir(mode=0o700, parents=True, exist_ok=True)
    wrapper = hosts / name
    wrapper.write_text(f"#!/bin/sh\nexec {shlex.quote(str(program))} firefox-host\n")
    wrapper.chmod(0o700)
    path = hosts / f"{name}.json"
    path.write_text(json.dumps({
        "type": "stdio", "name": name, "description": "Commonplace Web Clipper",
        "allowed_extensions": [extension], "path": str(wrapper),
    }, indent=2) + "\n")
    return path


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("Usage: python3 firefox/register.py /path/to/commonplace")
    print(register(sys.argv[1], Path.home()))
