# Changes

## 1.1.0

- Install the CLI from a platform ZIP or the pinned Python installer. Use `riffpaw demo` to check an offline edit. Windows x64 support remains experimental.
- Use the local MCP server for discovery, previews and planning. Export requires explicit opt-in and approval of the latest plan.
- Use `riffpaw guide` for structured jobs and `harness apply` for an authorized, verified export. Review clipped captions, speech warnings and WAV loudness decisions in the receipt.
- Existing v1 edit jobs remain supported. After upgrading, regenerate plans and update the MCP executable path. See the [upgrade guide](docs/harness.md#upgrading-to-110).
- Editing behavior matches Preview 6. The installer, version metadata and documentation now point to the stable release.

## 1.1.0-preview.6

- Use `harness apply` for a single authorized CLI call with planning, rendering and verification. Plan warnings require review.
- Describe an excerpt, montage, duration goal, mains hum cleanup or podcast master with `intent`. CLI and MCP share the decision receipt. MCP export still requires approval.
- Inspect gain-only projections before limiting. Detect a dominant 50 or 60 Hz tone on native WAV or supply its frequency explicitly.

## 1.1.0-preview.5

- Start with `riffpaw guide` for four compact JSON recipes. Brief plans omit neutral gain and summarize original dynamics when automatic limiting is active.
- Cut one continuous interval and retime a transcript with `transcript.window_ms`. Keep gaps and report clipped cue IDs.
- Suppress stable 50 or 60 Hz hum in native WAV. Opt in to measured automatic limiting on loudness conflicts. Existing manual limiter settings keep their original release.

## 1.1.0-preview.4

- Test limiter settings for native WAV peak conflicts during planning. Offer a field-level patch only after measuring the predicted 16-bit samples at the original loudness and ceiling.
- Identify original caption positions and source intervals to audition at both ends of a pause edit.
- Install documentation and examples alongside the CLI while keeping MCP scoped to the demo media.

## 1.1.0-preview.3

- Review likely speech loss and leading pauses before export. Check short detector overlaps at explicitly dropped outer cues and report any release of protection.
- Sample exact SRT cue positions in CLI and MCP contact sheets. Return matching source timestamps or fail without publishing a sheet.
- Add an optional portable installer for the three release targets with SHA-256 verification, a demo and a read-only MCP snippet.

## 1.1.0-preview.2

- List media, sample a JPEG contact sheet, find shots, detect speech, analyze WAV, meter loudness and verify existing edits through read-only MCP tools. Export still requires explicit opt-in.
- Simplify MCP tool schemas while enforcing job rules in Rust. Use `brief` for short receipts with the same plan ID.
- Reuse pause and speech detections within one harness run. Add optional edge trimming and explicit permission to delete selected speech.
- Include a repeatable local benchmark with a fixed FFmpeg reference.

## 1.1.0-preview.1

- Try an embedded WAV edit with `riffpaw demo` on macOS arm64, Linux x64 and Windows x64.
- Use `harness plan` and `harness run` to review edits, detect changed inputs and verify exports.
- Connect a local stdio MCP client with `mcp-config`. Export tools require explicit opt-in.
- Exercise the extracted ZIP on each platform. Include SHA-256 checksums and dependency notices.

## 1.0.0

- Establish the v1 CLI job and response contract for local editing. Both executables expose a version and JSON Schema.
- Import numbered UTF-8 SRT or timed JSON cues. Remove specified lines, keep a selection, protect important lines and remove exact adjacent repeats. Map captions through explicit deletions and pause-based duration goals.
- Verify existing exports with the original job. Native WAV verification compares processed PCM samples. FFmpeg verification checks streams and decodes the media. Requested sidecars must match.
- Include an offline regression workflow, local packaging script and examples. The package contains both command-line tools. FFmpeg is external.

### Migration from the prototype

Existing unversioned jobs default to schema version 1. Jobs can declare `"schema_version": 1`. Paths in a job file resolve relative to that file. Jobs on stdin use the working directory. The commands are `riffpaw` and `riffpaw-audio`. Keep original recordings and job files for verification. A JSON job or SRT file can be at most 8 MiB. Use a fresh destination for each render.
