"""Make an offline, local CLI bundle from this checkout. Never upload artifacts."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
os.chdir(ROOT)
EXE = ".exe" if os.name == "nt" else ""


def clean_revision():
    root = subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).rstrip("\n")
    if Path(root).resolve() != ROOT:
        raise SystemExit("Package from the root of a dedicated Git checkout")
    if subprocess.check_output(["git", "status", "--porcelain", "--untracked-files=all"]):
        raise SystemExit("Packaging requires a clean Git checkout")
    return subprocess.check_output(["git", "rev-parse", "--verify", "HEAD"], text=True).strip()


revision = clean_revision()
tracked = set(subprocess.check_output(["git", "ls-files", "-z"]).split(b"\0"))
for path in [".tools", ".tools/cargo", ".tools/rustup", "target", "target/tmp", "output"]:
    if Path(path).is_symlink():
        raise SystemExit(f"Refusing symlinked directory {path}")
os.environ.update(CARGO_HOME=str(ROOT / ".tools/cargo"), CARGO_TARGET_DIR=str(ROOT / "target"),
                  TMPDIR=str(ROOT / "target/tmp"), CARGO_NET_OFFLINE="true")
if (ROOT / ".tools/cargo/bin" / ("cargo" + EXE)).is_file() and (ROOT / ".tools/rustup").is_dir():
    os.environ.update(RUSTUP_HOME=str(ROOT / ".tools/rustup"),
                      PATH=str(ROOT / ".tools/cargo/bin") + os.pathsep + os.environ["PATH"])
Path("target/tmp").mkdir(parents=True, exist_ok=True)
Path("output").mkdir(exist_ok=True)
os.environ["CARGO_ENCODED_RUSTFLAGS"] = f"--remap-path-prefix={ROOT}=/riffpaw"
subprocess.run(["cargo", "build", "--release", "--workspace", "--locked", "--offline"], check=True)
meta = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version=1", "--offline", "--locked"]))
version = next(p["version"] for p in meta["packages"] if p["name"] == "riffpaw")
target = next(s.split(": ")[1] for s in subprocess.check_output(["rustc", "-vV"], text=True).splitlines() if s.startswith("host: "))
prefix = f"riffpaw-{version}-{target}"
archive = Path("output") / (prefix + ".zip")
digest = Path(str(archive) + ".sha256")
if archive.exists() or digest.exists():
    raise SystemExit("Package exists. Choose a fresh checkout or retain the existing artifact.")
files = {}
for binary in ("riffpaw", "riffpaw-audio"):
    path = ROOT / "target/release" / (binary + EXE)
    info = json.loads(subprocess.check_output([path, "--version"]))
    if (info["name"], info["version"]) != (binary, version):
        raise SystemExit("Binary version mismatch")
    files["bin/" + path.name] = path
for name in ("README.md","LICENSE","CHANGELOG.md","QUICKSTART.md"):
    files[name] = Path(name)
for pattern in (
    "scripts/install.py", "scripts/benchmark.py", "docs/*.md", "docs/*.json", "docs/index.html", "docs/assets/*",
    "examples/*.json", "examples/*.srt", "examples/*.sh",
):
    for file in sorted(ROOT.glob(pattern)):
        name = file.relative_to(ROOT).as_posix()
        if os.fsencode(name) in tracked:
            files[name] = file

notices = ["RiffPaw dependencies from Cargo.lock. Includes build, test and platform-specific crates.",
           "FFmpeg and ffprobe are separate programs and are not bundled.",
           "A shared copy of the Apache 2.0 license applies to Apache-licensed crates without a packaged license file."]
apache = None
for pkg in sorted(meta["packages"], key=lambda p: (p["name"],p["version"])):
    if not pkg["source"]:
        continue
    folder = Path(pkg["manifest_path"]).parent
    label = pkg["name"] + "-" + pkg["version"]
    notices.append(f"{label}   {pkg['license']}   https://crates.io/crates/{pkg['name']}/{pkg['version']}")
    found = False
    for f in sorted(folder.iterdir()):
        if f.is_file() and f.name.lower().startswith(("license","copying","copyright","notice")):
            files[f"licenses/{label}/{f.name}"] = f
            found = True
            if f.name == "LICENSE-APACHE":
                apache = f
    if not found and "Apache-2.0" not in (pkg["license"] or ""):
        raise SystemExit("Missing license for " + label)
if not apache:
    raise SystemExit("No Apache license found")
files["licenses/Apache-2.0.txt"] = apache
payload = {"THIRD-PARTY.txt": ("\n".join(notices)+"\n").encode()}
for name, path in files.items():
    if path.is_symlink() or not path.is_file():
        raise SystemExit("Expected a regular file for " + name)
    payload[name] = path.read_bytes()
    if os.fsencode(Path.home()) in payload[name] or os.fsencode(ROOT) in payload[name]:
        raise SystemExit("Local path in " + name)
if revision != clean_revision():
    raise SystemExit("Checkout changed during packaging")


def check_bundle(candidate):
    """Exercise only the executables and fixtures in the freshly built ZIP."""
    with tempfile.TemporaryDirectory(dir=ROOT / "target/tmp", prefix="试听 ") as tmp:
        root = Path(tmp) / prefix
        with zipfile.ZipFile(candidate) as z:
            z.extractall(tmp)
            for program in ("riffpaw", "riffpaw-audio"):
                tool = root / "bin" / (program + EXE)
                if os.name != "nt":
                    mode = z.getinfo(prefix + "/bin/" + tool.name).external_attr >> 16
                    tool.chmod(mode & 0o777)
                reply = json.loads(subprocess.check_output([tool, "--version"], cwd=root))
                if (reply["name"], reply["version"]) != (program, version):
                    raise SystemExit("Unexpected executable in archive")
        combined = root / "bin" / ("riffpaw" + EXE)
        guide = json.loads(subprocess.check_output([combined, "guide"], cwd=root))
        if set(guide["jobs"]) != {"cut", "cut_with_srt", "hum", "loudness"}:
            raise SystemExit("Incomplete agent guide")
        if {i["kind"] for i in guide["intents"]} != {"excerpt","montage","shorten","dehum","podcast"}:
            raise SystemExit("Missing edit intents")
        demo = json.loads(subprocess.check_output([combined, "demo"], cwd=root))
        if demo["status"] != "verified" or demo["frames"] != 288000:
            raise SystemExit("Bundled harness demo failed")
        job = root / "docs/assets/edit.json"
        audio = root / "bin" / ("riffpaw-audio" + EXE)
        for action, status in (("plan", "planned"), ("render", "rendered"), ("verify", "verified")):
            result = json.loads(subprocess.check_output([audio, action, job], cwd=root))
            if result["status"] != status or result["keep_ms"] != [[0, 4000], [6000, 8000]]:
                raise SystemExit("Bundled edit differs from the reference plan")
        if not {"pcm_samples", "subtitles"}.issubset(result["verified"]):
            raise SystemExit("Bundled edit verification is incomplete")
        if (job.parent / "cut.wav").read_bytes() != (job.parent / "after.wav").read_bytes():
            raise SystemExit("Bundled WAV differs from the reference recording")
    print("Verified both CLIs, WAV samples and retimed captions in the extracted ZIP")


with tempfile.TemporaryDirectory(dir=ROOT / "target/tmp") as staging:
    candidate = Path(staging) / archive.name
    with zipfile.ZipFile(candidate, "x", compression=zipfile.ZIP_DEFLATED) as z:
        for name, data in sorted(payload.items()):
            entry = zipfile.ZipInfo(prefix + "/" + name)
            entry.external_attr = (0o100755 if name.startswith("bin/") or name.endswith(".sh") else 0o100644) << 16
            entry.create_system = 3
            z.writestr(entry, data, compress_type=zipfile.ZIP_DEFLATED)
    check_bundle(candidate)
    if revision != clean_revision():
        raise SystemExit("Checkout changed during package verification")
    with archive.open("xb") as f:
        f.write(candidate.read_bytes())
with digest.open("x") as f:
    f.write(f"{hashlib.sha256(archive.read_bytes()).hexdigest()}  {archive.name}\n")
with tempfile.TemporaryDirectory(dir=ROOT / "target/tmp", prefix="Setup ") as tmp:
    dest = Path(tmp) / "local"
    command = [sys.executable, "-I", "scripts/install.py", "--dest", dest, "--archive", archive]
    result = json.loads(subprocess.check_output(command))
    config = json.loads(Path(result["read_only_mcp_config"]).read_text(encoding="utf-8"))
    server = config["mcpServers"]["riffpaw"]
    if result["status"] != "verified" or not Path(server["command"]).samefile(dest / "bin" / ("riffpaw" + EXE)):
        raise SystemExit("Portable installation failed")
    if (len(server["args"]) != 3 or server["args"][:2] != ["mcp", "--root"]
            or not Path(server["args"][2]).samefile(dest / "media")):
        raise SystemExit("Unexpected MCP root or render permission")
    if (dest / archive.name).read_bytes() != archive.read_bytes():
        raise SystemExit("Retained ZIP with dependency licenses differs from package")
    for name in payload:
        if not name.startswith("licenses/") and (dest / name).read_bytes() != payload[name]:
            raise SystemExit("Installed file differs from package: " + name)
    if sorted(p.name for p in (dest / "media").iterdir()) != ["edit.json", "riff.srt", "riff.wav"]:
        raise SystemExit("Unexpected demo media")
    plan = json.loads(subprocess.check_output([server["command"], "plan", "docs/assets/edit.json"], cwd=dest))
    if plan["expected_ms"] != 6000:
        raise SystemExit("Installed demo paths are broken")
    if subprocess.run(command, capture_output=True).returncode == 0:
        raise SystemExit("Installer would overwrite an existing folder")
    damaged = Path(tmp) / archive.name
    damaged.write_bytes(b"damaged")
    Path(str(damaged) + ".sha256").write_bytes(digest.read_bytes())
    command[-1] = damaged
    command[-3] = Path(tmp) / "invalid"
    if subprocess.run(command, capture_output=True).returncode == 0 or command[-3].exists():
        raise SystemExit("Installer accepted a damaged archive")
    print("Verified local install, read-only MCP config, collision and digest rejection")
print(digest.read_text().strip())
