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
validator.validate({"input":"a.wav","output":"b.wav","trim_edges":True,"speech_guard":True,
                    "transcript":{"srt":"a.srt","drop":[1],"allow_speech_edits":True}})
bad_jobs = [
    {"trim_edges": True, "keep_ms":[[1,2]]},
    {"transcript":{"srt":"a.srt","drop":[1],"allow_speech_edits":True}},
    {"speech_guard":True,"trim_edges":True,"transcript":{"srt":"a.srt","allow_speech_edits":True}},
    {"schema_version": 2}, {"goal": {"duration_ms": 0}}, {"speech_guard": True},
    {"keep_ms": [[0, 100]], "transcript": {"srt": "a.srt"}},
    {"transcript": {"srt": "a.srt", "keep_only": []}},
    {"transcript": {"srt": "a.srt", "drop": [2, 2]}},
    {"master": {}, "output": "x.mp4"}, {"unrecognized": True}
]
for bad in bad_jobs:
    if validator.is_valid({"input": "i.wav", "output": "o.wav", **bad}):
        raise AssertionError(bad)
print("rejected",len(bad_jobs),"invalid jobs")
