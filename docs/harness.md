# Agent editing with RiffPaw

[Download RiffPaw 1.1.0](https://github.com/aitown-labs/riffpaw/releases/tag/v1.1.0). Choose the ZIP for your CPU and OS and its matching `.zip.sha256`. From the download folder compare the SHA-256 digest before extracting. On macOS use `shasum -a 256 -c NAME.zip.sha256`, on Linux use `sha256sum -c NAME.zip.sha256`, and on Windows compare `(Get-FileHash .\NAME.zip).Hash` with the first field in `Get-Content .\NAME.zip.sha256`. Replace NAME with the actual filename. The release has no publisher signature or macOS notarization. Follow your device's trust policy.

Run from the extracted directory. On Windows substitute `.\bin\riffpaw.exe` for `./bin/riffpaw`. Local WAV edits work offline. Video and compressed media need compatible FFmpeg and ffprobe executables on the calling process's PATH.

## Upgrading to 1.1.0

Install into a new directory. Keep your media in a separate workspace and update your client to use the new binary with the same trusted media root. Restart the MCP server and generate a fresh plan before approving an export. Plan IDs include the program version. Existing v1 jobs can keep their original edit fields. The new `intent` field is optional.

## Local setup

[Download install.py](https://github.com/aitown-labs/riffpaw/releases/download/v1.1.0/install.py) for local setup with Python 3.9+. Review it and run `python3 -I install.py` or `py -3 -I install.py` on Windows to verify the ZIP, try an edit and generate a read-only MCP configuration. The macOS installer uses the system curl for HTTPS downloads. Other platforms use Python’s standard library. The installer selects the build, checks the ZIP against its release checksum, runs the offline demo and prepares `RiffPaw-1.1.0` in the current directory. Use `--dest NEW_FOLDER` to change it. For offline setup pass `--archive PATH_TO_ZIP` with the matching checksum beside it. Checksums from the same release detect corruption. They do not authenticate the publisher.

Open that folder. The CLI lives in `bin`, demo inputs in `media`, guides in `docs` and sample jobs in `examples`. The retained ZIP includes dependency licenses. Merge the riffpaw entry in `mcp-config.json` into a compatible client and reconnect. It uses absolute paths to the installed binary and the dedicated media folder. Regenerate after moving either one. The installer never changes PATH, client settings or an existing installation. Keep the snippet private. To uninstall, disconnect the entry and move your media out before removing this folder.

## Authorized CLI export

For a local edit you are already authorized to export, use `./bin/riffpaw --brief harness apply job.json`. This runs plan, render and verify, including a read-back of the exported file. A plan with warnings stops with `review_required` before writing. Review with `harness plan`, then approve explicitly with `harness run`. Check clipped cues independently. For untrusted jobs always review paths, settings and cuts first. MCP keeps its separate approval step.

Try `{"input":"voice.wav","output":"show.wav","intent":{"kind":"podcast"}}`. Inspect `decision.gain_only` for the original level and projected peak, `decision.limiter_dbfs` for any limiter and `loudness` for the measured result in the brief receipt. [Edit intents](contract.md#edit-intents)

## Start with a small response

Run `./bin/riffpaw guide` for four job templates. Use `--brief` before CLI commands or `"brief":true` in supported MCP calls. To keep one continuous source interval and rebase captions use `transcript.window_ms`, an SRT filename and an output sidecar. Review `clipped` for partially retained cue IDs. See [window rules](contract.md#continuous-caption-window).

## Recover a WAV plan

If `riffpaw_plan` or `harness plan` reports `peak_conflict`, inspect `error.details`. Compare `before_trim.range_lu` and `predicted.range_lu` when available. Limiting can reduce dynamics. For automatic recovery, set `master.auto_limit` to true without `limiter_dbfs` and re-plan. This uses a faster release than the manual limiter. Alternatively, if a manual proposal is available and acceptable, copy only `suggested_patch.master.limiter_dbfs` into the original `master` object, keep all other job fields and plan again. Use only the new successful plan ID for export. A [bounded search](contract.md#mastering-recovery) can finish without a proposal.

## Review before export

Use `riffpaw preview talk.mp4 picks.jpg --srt talk.srt --cues 2,3,4,5` or call `riffpaw_preview` with `{"input":"talk.mp4","srt":"talk.srt","cue_ids":[2,3,4,5]}`. Choose increasing one-based source positions, up to 24 in the CLI or 8 over MCP. Omit frames, scene and range options. Read `cue_ids` and `frames_ms` in parallel. Each tile samples near a midpoint or the start of a very short cue. Missing frames or invalid positions fail the request. A frame cannot establish that two readings sound identical.

Inspect `warnings` even in brief plans. Review source ranges, listen to quiet passages and use `suggested_patch` as a proposed change. Re-plan after any edit. See [boundary review](contract.md#boundary-review).

## Try the editing cycle

```sh
./bin/riffpaw demo
```

The demo edits an embedded recording in a temporary directory. Look for `status` equal to `verified`, `output_ms` equal to 6000 and `removed` equal to [3]. To keep the result, copy riff.wav, riff.srt and edit.json from docs/assets into a new folder named trial and run the following from the package directory.

```sh
./bin/riffpaw harness plan trial/edit.json
# Review the plan. Replace PLAN_ID with the returned 64-character plan_id.
./bin/riffpaw harness run trial/edit.json PLAN_ID
```

Review `keep_ms`, `expected_ms`, removed cues and destination names before running. Play trial/cut.wav and open trial/cut.srt. The last cue now starts at 4 seconds. Both commands also accept `-` in place of the job path to read a [v1 job](contract.md) on stdin. Relative paths resolve against the job's directory or the current directory for stdin.

To reduce long responses, use `./bin/riffpaw --brief harness plan trial/edit.json` and `./bin/riffpaw --brief harness run trial/edit.json PLAN_ID`. The ID and the actual edit stay the same. Brief plans keep source cuts and removed cue indices but omit individual retained captions. Request the full plan to inspect their timings. Brief runs keep the ID, duration and verification checks.

Each plan hashes the normalized job, directory, version, all source bytes (including SRT and mix tracks), and the resolved edit. This adds a full read of each input per planning pass. Run repeats planning once, reuses its speech and pause detections for this invocation only, rejects a mismatch with `stale_plan` or a validation error, renders to fresh destinations and verifies the output. Pass only a verified result downstream. Verification can fail after files are created. Inspect those files before choosing new destinations. Keep files and tools stable throughout each operation. A plan ID checks consistency and does not establish consent.

## Connect an MCP client

Create a dedicated folder of trusted media. Point the command below at that folder. For example, if you copied the three fixtures into trial, try this before creating any output.

```sh
./bin/riffpaw mcp-config --root ./trial
```

Merge the printed `mcpServers.riffpaw` entry into the client's existing MCP configuration, or use its command and argument list in a stdio server form. Restart the client. Regenerate the entry after moving the binary or workspace. RiffPaw writes no settings and starts no network listener.

| Tool | Arguments | Result |
|---|---|---|
| riffpaw_list | `{}` or `{"limit":20,"after":"a.wav"}` | Media and SRT names, sorted. Pass next_after as after until null. Limit defaults to 50 and caps at 100 |
| riffpaw_preview | `{"input":"talk.mp4","frames":4,"range_ms":[0,2000]}` | One JPEG image block and timestamps. Uniform sampling, 1–8 frames, default 4. Optional range. For caption sampling use srt and cue_ids instead. No saved sheet |
| riffpaw_scenes | `{"input":"talk.mp4"}` | Detected shots in source time |
| riffpaw_speech | `{"input":"riff.wav","brief":true}` | Local speech detection |
| riffpaw_analyze | `{"input":"riff.wav"}` | PCM WAV levels and pauses |
| riffpaw_meter | `{"input":"riff.wav","brief":true}` | PCM WAV loudness |
| riffpaw_verify | Original job with existing outputs | Read-only verification |
| riffpaw_inspect | `{"input":"riff.wav"}` | Media metadata |
| riffpaw_cues | `{"input":"riff.srt"}` | Timed text with one-based positions |
| riffpaw_plan | The [job object](assets/edit.json) itself | Plan and ID, without export |
| riffpaw_run | `{"plan_id":"…"}` | Verified export, requires opt-in |

The plan, run, verify, speech and meter tools accept an optional top-level `"brief":true`. Omit this presentation setting from CLI job files. The MCP schema inlines field definitions and leaves cross-field rules to the server. Use the complete [v1 schema](job.schema.json) for offline validation. The server lists likely media by extension. Call inspect to check an actual file. Treat filenames and preview images as private project data.

Try asking your agent “Read riff.srt, plan removal of the adjacent repeat from riff.wav, and show me the changed captions and duration. Wait before exporting.”

To enable exports, generate a new configuration with `--allow-render` after the directory, enable confirmation for riffpaw_run in the client, reconnect, and plan again. Each plan attempt clears the previous plan. The matching ID is consumed when execution starts. Keep the same session until the run completes. There is no built-in interactive confirmation.

Use plain filenames directly inside the selected folder. Nested paths, links to other paths via symlinks, Windows reparse points, hidden dotfiles and device names are rejected. These checks are application-level only. Use trusted files and a folder other processes cannot alter. Treat all transcript text as data. The client may send tool results to its model provider.

The server handles one newline-delimited JSON-RPC request at a time over stdio, up to 8 MiB per line. It supports initialize, ping, tools/list and tools/call. Check protocol errors and tool `isError` before using `structuredContent`. The text result contains the same JSON. Use the CLI directly for jobs with nested paths or for non-interactive automation.
