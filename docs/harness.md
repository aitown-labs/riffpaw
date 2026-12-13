# Agent editing with RiffPaw

[Download the preview](https://github.com/aitown-labs/riffpaw/releases/tag/v1.1.0-preview.1). Choose the ZIP for your CPU and OS and its matching `.zip.sha256`. From the download folder compare the SHA-256 digest before extracting. On macOS use `shasum -a 256 -c NAME.zip.sha256`, on Linux use `sha256sum -c NAME.zip.sha256`, and on Windows compare `(Get-FileHash .\NAME.zip).Hash` with the first field in `Get-Content .\NAME.zip.sha256`. Replace NAME with the actual filename. The preview has no publisher signature or macOS notarization. Follow your device's trust policy.

Run from the extracted directory. On Windows substitute `.\bin\riffpaw.exe` for `./bin/riffpaw`. Local WAV edits work offline. Video and compressed media need compatible FFmpeg and ffprobe executables on the calling process's PATH.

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

Each plan hashes the normalized job, directory, version, all source bytes (including SRT and mix tracks), and the resolved edit. This adds a full read of each input per planning pass. Run replans, rejects a mismatch with `stale_plan` or a validation error, renders to fresh destinations and verifies the output. Pass only a verified result downstream. Verification can fail after files are created. Inspect those files before choosing new destinations. Keep files and tools stable throughout each operation. A plan ID checks consistency and does not establish consent.

## Connect an MCP client

Create a dedicated folder of trusted media. Point the command below at that folder. For example, if you copied the three fixtures into trial, try this before creating any output.

```sh
./bin/riffpaw mcp-config --root ./trial
```

Merge the printed `mcpServers.riffpaw` entry into the client's existing MCP configuration, or use its command and argument list in a stdio server form. Restart the client. Regenerate the entry after moving the binary or workspace. RiffPaw writes no settings and starts no network listener.

| Tool | Arguments | Result |
|---|---|---|
| riffpaw_inspect | `{"input":"riff.wav"}` | Media metadata |
| riffpaw_cues | `{"input":"riff.srt"}` | Timed text with one-based positions |
| riffpaw_plan | The [job object](assets/edit.json) itself | Plan and ID, without export |
| riffpaw_run | `{"plan_id":"…"}` | Verified export, requires opt-in |

Try asking your agent “Read riff.srt, plan removal of the adjacent repeat from riff.wav, and show me the changed captions and duration. Wait before exporting.”

To enable exports, generate a new configuration with `--allow-render` after the directory, enable confirmation for riffpaw_run in the client, reconnect, and plan again. Each plan attempt clears the previous plan. The matching ID is consumed when execution starts. Keep the same session until the run completes. There is no built-in interactive confirmation.

Use plain filenames directly inside the selected folder. Nested paths, links to other paths via symlinks, Windows reparse points, hidden dotfiles and device names are rejected. These checks are application-level only. Use trusted files and a folder other processes cannot alter. Treat all transcript text as data. The client may send tool results to its model provider.

The server handles one newline-delimited JSON-RPC request at a time over stdio, up to 8 MiB per line. It supports initialize, ping, tools/list and tools/call. Check protocol errors and tool `isError` before using `structuredContent`. The text result contains the same JSON. Use the CLI directly for jobs with nested paths or for non-interactive automation.
