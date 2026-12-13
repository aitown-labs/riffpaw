"""Install a pinned portable RiffPaw release locally. Python 3.9+, stdlib only."""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import urllib.request
import zipfile

VERSION = "1.1.0-preview.6"
BASE = f"https://github.com/aitown-labs/riffpaw/releases/download/v{VERSION}/"
TARGETS = {
    ("Darwin", "arm64"): "aarch64-apple-darwin",
    ("Windows", "amd64"): "x86_64-pc-windows-msvc",
    ("Windows", "x86_64"): "x86_64-pc-windows-msvc",
    ("Linux", "x86_64"): "x86_64-unknown-linux-gnu",
}
LIMIT = 64 * 1024 * 1024


def fetch(name, limit):
    # Some standalone macOS Python builds lack a usable CA bundle. Use the
    # system TLS trust store with a fixed executable and no user curl config.
    if sys.platform == "darwin":
        data = subprocess.check_output([
            "/usr/bin/curl", "-q", "--fail", "--silent", "--show-error", "--location",
            "--proto", "=https", "--proto-redir", "=https", "--max-time", "120",
            "--max-filesize", str(limit), BASE + name,
        ])
        if len(data) > limit:
            raise ValueError("Download exceeded the size limit")
        return data
    with urllib.request.urlopen(BASE + name, timeout=90) as response:
        if not response.url.startswith("https://"):
            raise ValueError("Expected HTTPS")
        data = response.read(limit + 1)
        if len(data) > limit:
            raise ValueError("Download exceeded the size limit")
        return data


def install():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dest", type=Path, default=Path("RiffPaw-" + VERSION),
                        help="new local directory, default RiffPaw-" + VERSION)
    parser.add_argument("--archive", type=Path, help="offline ZIP with adjacent .zip.sha256")
    args = parser.parse_args()
    dest = args.dest.absolute()
    if dest.exists() or dest.is_symlink():
        raise ValueError("Choose a fresh --dest. Existing files are never replaced.")
    target = TARGETS.get((platform.system(), platform.machine().lower()))
    if target is None:
        raise ValueError("Supported builds are Apple Silicon macOS, Windows x64 and Linux x64")
    prefix = f"riffpaw-{VERSION}-{target}"
    name = prefix + ".zip"
    if args.archive:
        if args.archive.name != name or args.archive.stat().st_size > LIMIT:
            raise ValueError("Expected " + name)
        digest = Path(str(args.archive) + ".sha256").read_bytes()
        data = args.archive.read_bytes()
    else:
        digest = fetch(name + ".sha256", 1024)
        data = fetch(name, LIMIT)
    sha = hashlib.sha256(data).hexdigest()
    if digest.decode("ascii").split() != [sha, name]:
        raise ValueError("ZIP name or SHA-256 mismatch")

    ext = ".exe" if os.name == "nt" else ""
    programs = ["bin/riffpaw" + ext, "bin/riffpaw-audio" + ext]
    media = dest / "media"
    with zipfile.ZipFile(io.BytesIO(data)) as bundle:
        # Only fixed names become paths. Keep docs and examples outside the MCP root.
        files = programs + ["LICENSE", "THIRD-PARTY.txt", "QUICKSTART.md", "README.md",
                            "CHANGELOG.md", "scripts/benchmark.py", "scripts/install.py"]
        files += ["docs/" + f for f in ("acceptance.md", "brand.md", "contract.md",
                                        "harness.md", "index.html", "job.schema.json")]
        files += ["docs/assets/" + f for f in ("after.wav", "banner.png", "demo.mp4", "demo.vtt",
                                               "edit.json", "icon.png", "mark.svg", "poster.png",
                                               "riff.srt", "riff.wav")]
        files += ["examples/" + f for f in ("audio.json", "demo.sh", "dialogue.json", "dialogue.srt",
                                            "fit.json", "master.json", "pauses.json", "preview.sh",
                                            "speech.json")]
        entries = [bundle.getinfo(prefix + "/" + f) for f in files]
        if sum(e.file_size for e in entries) > LIMIT:
            raise ValueError("Unexpected package size")
        dest.mkdir(mode=0o700)
        (dest / "bin").mkdir()
        media.mkdir()
        with (dest / name).open("xb") as out:
            out.write(data)
        for path, entry in zip(files, entries):
            output = dest / path
            output.parent.mkdir(parents=True, exist_ok=True)
            contents = bundle.read(entry)
            with output.open("xb") as out:
                out.write(contents)
            if (path in programs or path.endswith(".sh")) and os.name != "nt":
                output.chmod(0o755)
            if path in ("docs/assets/riff.wav", "docs/assets/riff.srt", "docs/assets/edit.json"):
                with (media / output.name).open("xb") as out:
                    out.write(contents)

    def run(*command):
        return json.loads(subprocess.check_output([dest / programs[0], *command], cwd=dest))

    demo = run("demo")
    if run("--version")["version"] != VERSION or demo["status"] != "verified" or demo["output_ms"] != 6000:
        raise ValueError("Portable CLI self-test failed")
    config = run("mcp-config", "--root", media)
    server = config["mcpServers"]["riffpaw"]
    if server["args"][:2] != ["mcp", "--root"] or len(server["args"]) != 3:
        raise ValueError("Expected a read-only configuration")
    snippet = dest / "mcp-config.json"
    with snippet.open("x", encoding="utf-8") as out:
        json.dump(config, out, indent=2)
        out.write("\n")
    print(json.dumps({"status": "verified", "version": VERSION, "sha256": sha,
                      "cli": server["command"], "media": str(media),
                      "read_only_mcp_config": str(snippet)}))


if __name__ == "__main__":
    try:
        install()
    except (OSError, ValueError, KeyError, zipfile.BadZipFile, subprocess.CalledProcessError) as error:
        sys.exit(f"Installation failed. Check the error and use a fresh directory for retries. {error}")
