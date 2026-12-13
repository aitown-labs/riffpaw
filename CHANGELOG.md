# Changes

## 1.0.0

- Establish the v1 CLI job and response contract for local editing. Both executables expose a version and JSON Schema.
- Import numbered UTF-8 SRT or timed JSON cues. Remove specified lines, keep a selection, protect important lines and remove exact adjacent repeats. Map captions through explicit deletions and pause-based duration goals.
- Verify existing exports with the original job. Native WAV verification compares processed PCM samples. FFmpeg verification checks streams and decodes the media. Requested sidecars must match.
- Include an offline regression workflow, local packaging script and examples. The package contains both command-line tools. FFmpeg is external.

### Migration from the prototype

Existing unversioned jobs default to schema version 1. Jobs can declare `"schema_version": 1`. Paths in a job file resolve relative to that file. Jobs on stdin use the working directory. The commands are `riffpaw` and `riffpaw-audio`. Keep original recordings and job files for verification. A JSON job or SRT file can be at most 8 MiB. Use a fresh destination for each render.
