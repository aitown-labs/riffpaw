"""Optional offline JSON Schema test. Install jsonschema in an isolated environment."""
import json
from pathlib import Path
from jsonschema import Draft202012Validator

root = Path(__file__).resolve().parents[1]
schema = json.loads((root / "docs/job.schema.json").read_text())
Draft202012Validator.check_schema(schema)
validator = Draft202012Validator(schema)
jobs = sorted((root / "examples").glob("*.json"))
jobs.append(root / "docs/assets/edit.json")
for path in jobs:
    validator.validate(json.loads(path.read_text()))
    print("valid", path.name)
for bad in [
    {"schema_version": 2}, {"goal": {"duration_ms": 0}}, {"speech_guard": True},
    {"keep_ms": [[0, 100]], "transcript": {"srt": "a.srt"}},
    {"transcript": {"srt": "a.srt", "keep_only": []}},
    {"transcript": {"srt": "a.srt", "drop": [2, 2]}},
    {"master": {}, "output": "x.mp4"}, {"unrecognized": True}
]:
    if validator.is_valid({"input": "i.wav", "output": "o.wav", **bad}):
        raise AssertionError(bad)
print("rejected 8 invalid jobs")
