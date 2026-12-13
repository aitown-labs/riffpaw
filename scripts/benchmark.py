"""Offline, reproducible comparison on an exact, frame-aligned edit.

All three methods export and verify the same 14-second video and SRT.
The direct reference is deliberately given precomputed cuts and uses quiet logs.
Command bytes are diagnostic only. No model, token estimate or network is used.
"""
import argparse
import json
import platform
from pathlib import Path
import statistics
import subprocess
import tempfile
import time


def encode(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode()


def stamp(ms):
    return f"00:00:{ms // 1000:02},{ms % 1000:03}"


def srt(cues):
    return "\n".join(f"{i}\n{stamp(start)} --> {stamp(end)}\n{text}\n"
                     for i, (start, end, text) in enumerate(cues, 1))


def fixture(d):
    subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i",
                    "testsrc2=size=640x360:rate=30:duration=24", "-f", "lavfi", "-i",
                    "sine=frequency=440:sample_rate=48000:duration=24",
                    "-c:v", "libx264", "-preset", "veryfast", "-c:a", "aac", "take.mp4"],
                   cwd=d, check=True)
    (d / "take.srt").write_bytes(srt([(0, 2000, "Restart"), (2000, 6000, "Intro"),
                                      (6000, 14000, "Outtake"), (14000, 24000, "Outro")]).encode())


def run(d, binary, method):
    calls = wire = 0
    job = {"input": "take.mp4", "output": "out.mp4",
           "transcript": {"srt": "take.srt", "drop": [1, 3], "subtitles": "out.srt"}}
    expected = srt([(0, 4000, "Intro"), (4000, 14000, "Outro")])

    def call(*args, stdin=b""):
        nonlocal calls, wire
        p = subprocess.run(args, input=stdin, cwd=d, capture_output=True, check=True)
        calls += 1
        wire += len(encode([Path(args[0]).name, *args[1:]])) + len(stdin) + len(p.stdout) + len(p.stderr)
        return json.loads(p.stdout) if p.stdout else None

    start = time.perf_counter()
    if method == "direct_known_cuts":
        graph = ("[0:v]trim=start=2:end=6,setpts=PTS-STARTPTS[v0];"
                 "[0:a]atrim=start=2:end=6,asetpts=PTS-STARTPTS[a0];"
                 "[0:v]trim=start=14:end=24,setpts=PTS-STARTPTS[v1];"
                 "[0:a]atrim=start=14:end=24,asetpts=PTS-STARTPTS[a1];"
                 "[v0][a0][v1][a1]concat=n=2:v=1:a=1[v][a]")
        call("ffmpeg", "-nostdin", "-v", "error", "-i", "take.mp4", "-filter_complex", graph,
             "-map", "[v]", "-map", "[a]", "-c:v", "libx264", "-c:a", "aac", "out.mp4")
        # The direct reference gets the known answer for this fixed SRT.
        (d / "out.srt").write_bytes(expected.encode())
        call("ffmpeg", "-v", "error", "-xerror", "-i", "out.mp4", "-f", "null", "-")
        call("ffprobe", "-v", "error", "-show_entries", "stream=duration", "-of", "json", "out.mp4")
    else:
        prefix = [binary] + (["--brief"] if method == "harness_brief" else [])
        plan = call(*prefix, "harness", "plan", "-", stdin=encode(job))
        if plan["keep_ms"] != [[2000, 6000], [14000, 24000]]:
            raise ValueError("Wrong source intervals")
        result = call(*prefix, "harness", "run", "-", plan["plan_id"], stdin=encode(job))
        if result["status"] != "verified":
            raise ValueError("Verification failed")
    elapsed = time.perf_counter() - start

    # Common acceptance checks are outside the timed region.
    streams = json.loads(subprocess.check_output(
        ["ffprobe", "-v", "error", "-show_entries", "stream=duration,codec_type,nb_frames",
         "-of", "json", "out.mp4"], cwd=d))["streams"]
    durations = {s["codec_type"]: float(s["duration"]) for s in streams}
    if set(durations) != {"video", "audio"} or any(abs(v-14) > 1/30 for v in durations.values()):
        raise ValueError(durations)
    if (d / "out.srt").read_text(encoding="utf-8").strip() != expected.strip():
        raise ValueError("Unexpected SRT")
    return {"ms": round(elapsed*1000, 1), "external_calls": calls, "command_io_bytes": wire,
            "track_duration_gap_ms": round(abs(durations["audio"]-durations["video"])*1000, 3)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--repeat", type=int, choices=range(1, 11), default=3)
    args = parser.parse_args()
    binary = str(args.binary.resolve(strict=True))
    results = {k: [] for k in ("harness", "harness_brief", "direct_known_cuts")}
    with tempfile.TemporaryDirectory(prefix="riffpaw-benchmark-") as tmp:
        base = Path(tmp)
        fixture(base)
        for i in range(args.repeat):
            order = list(results)
            for method in order[i % 3:] + order[:i % 3]:
                d = base / f"{method}-{i}"
                d.mkdir()
                for name in ("take.mp4", "take.srt"):
                    (d / name).write_bytes((base / name).read_bytes())
                results[method].append(run(d, binary, method))
        print(json.dumps({"os": platform.system(), "arch": platform.machine(),
                          "version": json.loads(subprocess.check_output([binary, "--version"]))["version"],
                          "ffmpeg": subprocess.check_output(["ffmpeg", "-version"]).splitlines()[0].decode(),
                          "median_ms": {k: statistics.median(row["ms"] for row in rows)
                                        for k, rows in results.items()}, "runs": results}, indent=2))


if __name__ == "__main__":
    main()
