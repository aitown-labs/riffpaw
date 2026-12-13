"""Measure complete CLI calls on a deterministic fixture and compare decoded PCM."""
import json
import statistics
import subprocess
import tempfile
import time
import wave
from pathlib import Path

BIN = Path(__file__).resolve().parents[1] / "target/release/riffpaw"
REPEATS = 9


def run(directory, seconds):
    source = directory / "input.wav"
    # Alternating full seconds of a square wave and silence, ending with signal.
    with wave.open(str(source), "wb") as wav:
        wav.setparams((1, 2, 48000, 0, "NONE", ""))
        tone = (b"\x00\x20" * 60 + b"\x00\xe0" * 60) * 400
        quiet = bytes(96000)
        for index in range(seconds):
            wav.writeframes(quiet if index % 4 in (1, 2) else tone)

    times = {"rust": [], "ffmpeg": []}
    job = {"input": str(source), "shorten_pauses": {"min_ms": 800, "pad_ms": 120, "threshold_db": -40}}
    for trial in range(REPEATS + 1):
        outputs = []
        order = list(times) if trial % 2 else list(reversed(times))
        for backend in order:
            output = directory / (backend + ".wav")
            cmd = [str(BIN)] + (["--ffmpeg"] if backend == "ffmpeg" else []) + ["render", "-"]
            body = json.dumps(dict(job, output=str(output))).encode()
            start = time.perf_counter_ns()
            proc = subprocess.run(cmd, input=body, capture_output=True)
            elapsed = (time.perf_counter_ns() - start) / 1e6
            reply = json.loads(proc.stdout)
            if proc.returncode or reply["backend"] != backend:
                raise RuntimeError(reply)
            if trial:
                times[backend].append(elapsed)
            with wave.open(str(output), "rb") as wav:
                outputs.append((reply["keep_ms"], wav.getparams(), wav.readframes(wav.getnframes())))
            output.unlink()
        if outputs[0] != outputs[1] or outputs[0][1].nframes != seconds // 4 * 107520:
            raise RuntimeError("Mismatched cuts, WAV format, frame count or samples")
    return {"input_seconds": seconds, "trials_per_backend": REPEATS, "pcm_equal": True,
            "median_ms": {name: round(statistics.median(values), 2) for name, values in times.items()}}


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        for length in (4, 60):
            print(json.dumps(run(Path(folder), length)), flush=True)
