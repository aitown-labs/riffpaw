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
window = {"srt":"a.srt","window_ms":[10,2000],"subtitles":"b.srt"}
validator.validate({"input":"a.mp4","output":"b.mp4","transcript":window})
validator.validate({"input":"a.wav","output":"b.wav","master":{"auto_limit":True,"target_lufs":-16,"hum_hz":60}})
for intent in [{"kind":"podcast"}, {"kind":"dehum","hum_hz":60},
               {"kind":"excerpt","range_ms":[5,20],"srt":"a.srt","subtitles":"b.srt"},
               {"kind":"montage","ranges_ms":[[0,300]]}, {"kind":"shorten","duration_ms":1000}]:
    validator.validate({"input":"a.wav","output":"b.wav","intent":intent})
bad_jobs = [
    {"intent":{"kind":"dehum","hum_hz":55}},
    {"intent":{"kind":"dehum","duration_ms":30}},
    {"intent":{"kind":"podcast"},"output":"b.mp4"},
    {"intent":{"kind":"podcast"},"gain_db":1},
    {"intent":{"kind":"podcast"},"master":{}},
    {"intent":{"kind":"excerpt","range_ms":[0,300],"srt":"a.srt"}},
    {"intent":{"kind":"montage"}},
    {"intent":{"kind":"shorten","duration_ms":0}},
    {"intent":{"kind":"other"}},
    {"transcript":window, "trim_edges":True},
    {"transcript":dict(window,drop=[1])},
    {"transcript":dict(window,keep_only=[2])},
    {"transcript":dict(window,dedupe_adjacent=True)},
    {"transcript":window,"goal":{"duration_ms":1000}},
    {"transcript":window,"keep_ms":[[0,500]]},
    {"master":{"hum_hz":55}},
    {"master":{"auto_limit":True}},
    {"master":{"target_lufs":-16,"auto_limit":True,"limiter_dbfs":-4}},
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
