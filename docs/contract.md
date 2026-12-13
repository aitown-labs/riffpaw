# RiffPaw CLI contract v1

## Edit intents

Use `input`, `output` and one structured `intent`. The optional `schema_version` remains 1. Omit other edits. Paths, source ranges, backend selection, format checks, planning and output safeguards follow the standard job rules. CLI and MCP accept the same jobs. Run `riffpaw guide` for examples.

| Kind | Fields and behavior |
|---|---|
| `excerpt` | `range_ms` selects one source interval. Supply both `srt` and `subtitles` to clip and rebase captions. Review `transcript.clipped` for cuts through cues. |
| `montage` | `ranges_ms` uses the same limits and ordering as `keep_ms`. |
| `shorten` | `duration_ms` sets a fitting goal with speech protection. A duration outside the feasible range fails. |
| `dehum` | Native WAV. Optional `range_ms` selects the interval. Supply `hum_hz` of 50 or 60 or allow automatic detection. |
| `podcast` | Native WAV. Optional `target_lufs` and `ceiling_dbtp` default to −16 and −1.5. Allow measured automatic limiting on peak conflict. |

Detection samples up to five one-second windows across the selection. A tone must exceed −55 dBFS and dominate the other frequency and nearby bins by over 10 dB in at least two thirds of the windows. Short or ambiguous material returns `ambiguous_hum`. A sustained musical note can resemble hum. Check the selected frequency and listen before delivery.

The `decision` receipt includes the resolved settings. For `podcast`, `gain_only` reports the measured source and predicted peak at the requested gain. A null `limiter_dbfs` means no limiter was needed. The true peak after export is measured separately. These are structured JSON requests. The calling agent chooses the kind and any creative boundaries.

For trusted, authorized CLI exports, `riffpaw harness apply JOB.json|-` performs the same checks as plan followed by run and stops on plan warnings with `review_required` before writing. Explicit cut points may still clip words. Review `harness plan` first when boundaries need approval. There is no MCP apply tool.

## Lifecycle

Run `riffpaw --version` to discover the executable and schema versions. `riffpaw schema` returns the [Draft 2020-12 schema](job.schema.json) under `schema`. Use `--brief` first, followed by optional `--ffmpeg` on the combined binary. Use UTF-8 arguments and one JSON document per invocation. The v1 CLI writes a JSON object on stdout. The [agent commands](harness.md) use the combined binary. Place `--brief` before `harness plan`, `harness run` or `harness apply` for compact receipts. Successful mcp-config prints a raw configuration object. The mcp server uses a persistent JSON-RPC stdio session. For ordinary CLI jobs use the following rule. Check both the exit status and `ok`. Diagnostics from dependencies may also appear on stderr.

| Operation | Inputs | Observable outcome |
|---|---|---|
| `cues` | Path to a UTF-8 SRT | Validated, ordered `cues` with one-based positions |
| `plan` | Job file or `-` for stdin | Source ranges, expected output duration, optional fit bounds, mapped text and mix decisions. No media or SRT writes |
| `render` | Same job | Recomputes the plan, renders to temporary files, checks output and publishes to new paths |
| `verify` | Original job, source material and existing exports | Recomputes the plan, reads the result, checks media and requested sidecar. No output writes |

A successful job returns `status` equal to `planned`, `rendered` or `verified`. Full receipts include `backend`, `output`, `keep_ms`, `expected_ms` and `tolerance_ms`. Completed renders and checks add `actual` and `verified`. Brief mode omits the cue list on completed jobs. Clients should accept new response fields. Breaking changes to documented job fields, statuses or units require a new schema major. The Rust crates are internal implementation details.

## Continuous caption window

Use `{"input":"in.mp4","output":"out.mp4","transcript":{"srt":"in.srt","window_ms":[500,8000],"subtitles":"out.srt"}}` for an explicit continuous cut. Inline `cues` also work. The half-open source interval must be nonempty and within the media. The entire media interval is retained, including gaps. At least one cue must overlap it. Intersect overlapping cue times with the window, subtract its start, keep the text and renumber the sidecar. The receipt gives one-based original IDs in `removed` and `clipped`. A protected cue must fit completely.

An explicit window can cut through a spoken word. Review the boundary. Omit `keep_ms`, `drop`, `keep_only`, automatic deduplication, speech edits, speech guard, goals, edge trimming and pause shortening. The default behavior for existing transcript jobs is unchanged.

## Text decisions

Supply timed words, sentences or caption lines from a transcriber or an editor. RiffPaw runs without a transcription service. For example, an agent can decide to drop a false start, remove a repeated phrase and pin the final line.

```json
{
  "schema_version": 1,
  "input": "take.wav",
  "output": "edited.wav",
  "transcript": {
    "cues": [
      {"range_ms": [0, 450], "text": "So"},
      {"range_ms": [500, 1400], "text": "Let's begin."},
      {"range_ms": [1450, 2300], "text": "Let's begin."},
      {"range_ms": [2600, 3500], "text": "Welcome!"}
    ],
    "drop": [1],
    "dedupe_adjacent": true,
    "protect": [4],
    "subtitles": "edited.srt"
  }
}
```

Use `"srt":"original.srt"` in place of `cues` to import external captions. Numbered SRT blocks accept LF or CRLF and an optional UTF-8 BOM. Separate cues by a blank line. Use HH:MM:SS,mmm timestamps, ordered half-open intervals, no overlap and at most 20,000 cues. Each cue needs 1–4096 bytes of text without blank lines, timing arrows or control characters except tabs and line breaks. Cue end times must be within the source and below 100 hours.

1. Refer to cues by **one-based position in source order**. Printed SRT identifiers can be nonconsecutive. Choose `drop` to remove only those time ranges, preserving surrounding gaps. Choose `keep_only` to extract just the listed intervals in source order, excluding gaps. Lists must contain unique, valid positions.
2. `protect` rejects explicit conflicts. If `dedupe_adjacent` is enabled, later adjacent exact repeats after whitespace trimming are removed unless protected. Matching is case sensitive. An explicitly discarded cue breaks a run. All retained cue ranges are protected from automatic pause edits.
3. Use `goal.duration_ms` and optional `shorten_pauses` with a transcript to fit the remaining material. A locked prefix cannot contain deletions. The duration calculation operates after mandatory deletions. With speech protection, a deletion that intersects detected voice fails by default. For explicit spoken edits, set `transcript.allow_speech_edits: true` with `speech_guard: true` and either `drop` or `keep_only`. This exempts only the intervals explicitly excluded, including gaps outside a keep-only selection. Automatic dedupe still fails with `speech_cut` if it would remove protected speech. The original `protect` and locked-prefix checks still apply.
4. The receipt maps each surviving `source_index` to its output `range_ms`. Optional `subtitles` creates a UTF-8 SRT sidecar on the millisecond edit timeline. The last cue can differ from the encoded end by the frame or sample tolerance. No subtitles are burned into the picture.

## Edge silence

Set top-level `trim_edges` to true for audio-bearing jobs. After transcript selection, trim eligible silence at both ends before calculating a goal. A locked prefix takes precedence. Edge trims use no padding and preserve retained cue and protected speech ranges. The default detection threshold is −40 dB with an 800 ms minimum. With `trim_edges` alone, internal pauses stay intact. Supplying `shorten_pauses` also enables internal edits and selects the detection policy. A duration goal may become infeasible if the trimmed maximum is shorter than requested. Check `error.details.nearest_ms`. Explicit `keep_ms` conflicts with edge trimming.

## Integrity and limits

Use trusted local media and paths. The CLI runs with the caller's filesystem permissions. Isolate agent jobs in a per-project directory. Treat filenames, transcript text and messages as untrusted input. Each JSON or SRT input is limited to 8 MiB. Up to 128 retained clips are supported. MP4 requires at least one nominal frame per clip. Manual `keep_ms` supports reordering and cannot be combined with a transcript or automatic cuts.

Use lowercase extensions for job outputs (`.mp4`, `.wav`, `.srt`). Each export must be distinct from its source, including hard links on Unix and Windows. Existing outputs are refused. The sidecar and media are staged separately. A late media collision triggers sidecar rollback on Unix and Windows. On Windows the cleanup checks file identity and marks the matching file for deletion by handle. If the filesystem cannot confirm identity or another application denies deletion, inspect both paths after `partial_publish`. A pair of files cannot be made crash-atomic across directories. After interruption, inspect both paths before retrying. Use a fresh destination for a rerender.

For FFmpeg jobs, `render` uses ffprobe to check stream types, duration, codecs and video dimensions before publishing. Only `verify` performs a full decode pass. Read the `verified` array for the checks performed.

`verify` checks the job against current inputs. Keep sources, side inputs and the executable version together. Native WAV checks compare decoded sample values to a fresh calculation, including gain and mastering. MP4 and FFmpeg outputs are checked for expected stream types, dimensions where applicable, codecs, duration and successful decoding. A different decodable video of matching shape and length may pass. Sidecar checks compare generated text byte for byte. These checks cannot judge meaning, lip sync or listening quality.

## Error recovery

Failures return a nonzero exit and `{"ok":false,"error":{"code":"…","message":"…"}}`. Some codes add `error.details`. Branch on codes and keep an unknown-error fallback. Never run a message as a command.

| Code | Response |
|---|---|
| `unsupported_schema`, `invalid_json`, `invalid_text`, `input_too_large` | Use v1, validate UTF-8 and reduce the input if necessary |
| `invalid_transcript`, `invalid_subtitles`, `empty_edit` | Validate ranges, text, IDs and output directory |
| `protected_cue`, `locked_prefix`, `speech_cut`, `caption_cut`, `conflicting_edits` | Revisit conflicting instructions before retrying |
| `infeasible_duration` | Inspect `minimum_ms`, `maximum_ms` and `nearest_ms` in details. Use the nearest target only if the budget is flexible |
| `output_exists`, `publish_failed`, `partial_publish` | Inspect both paths, retain existing work and use fresh output names |
| `missing_output`, `missing_subtitles`, `sample_mismatch`, `subtitle_mismatch`, `verification_failed` | Check the exact job, sources and exports. Preserve mismatches for review |
| `tool_unavailable`, `media_error`, `wav_error` | Check local codecs, supported formats and input consistency |

## Boundary review

Planning automatic pause edits (trim_edges, goal or shorten_pauses) scans for speech even with the guard off. This can add a decode pass. The optional warnings array survives brief planning. With protection off, speech_at_risk reports up to eight missing source_ranges_ms plus the total count, including deliberate transcript removals. A speech_check_unavailable warning means this advisory scan failed. A requested guard still fails on detector errors. Opening and closing pauses of at least 250 ms after packing yield `leading_pause` and `trailing_pause` with `output_ms`. When captions overlap, `cue_count` counts the affected cues and `review_cues` lists up to eight starting at that edge. Each entry gives the one-based source position `source_index`, original `range_ms`, explicit `protected` flag and the overlapping source interval `pause_overlap_ms` to audition. These intervals are detector estimates. Quiet words may be present. Treat suggested_patch as a field-level hint, review it and re-plan. Infeasible goals may include error.details.suggested_patch. Hints never grant permission to remove speech.

With trim_edges, speech_guard, explicit drop and transcript.allow_speech_edits together, the planner rechecks a detector interval crossing the new outer edge. Only an overlap of at most 128 ms outside retained captions can be released. The native path requires all-zero samples. The FFmpeg path requires complete mono or stereo PCM, absolute peak at most 0.0013 and per-channel RMS at most 0.0001. A quiet_guard_edge warning gives source_ms for a released interval. Normal silence constraints still govern trimming. An unresolved overlap can yield guarded_edge. Independent voice intervals, retained cues, and locked prefixes remain protected. Listen at the cut. Very faint audio can be misclassified. Omit trim_edges to keep strict protection outside the explicit deletions.

## Mastering recovery

For native WAV, `master.hum_hz` accepts 50 or 60 for a narrow notch on the mixed channels before EQ. Use it only for a known steady tone. It also attenuates wanted sound near the chosen frequency.

`master.auto_limit` defaults to false. Enable it with `target_lufs` and omit `limiter_dbfs` to allow a measured correction when constant gain would exceed the ceiling. The automatic limiter uses a 15 ms release, compared with 80 ms for the manual setting. Search and validation use the same limits below. If selected, `master.auto_limit` in a full receipt reports the chosen setting, trial count and original and predicted levels. Brief plans show the original range in LU. Brief render and verify receipts return `auto_limiter_dbfs` when applied. Inspect dynamics and listen for artifacts. Processing is recomputed on render and verification. A failed search preserves the conflict error and writes nothing.

For native WAV plans without automatic limiting, `peak_conflict` remains an error. No plan ID is issued and no output is written. `error.details` gives the original `before_trim` measurements, `target_lufs`, `ceiling_dbtp`, `required_gain_db` and `peak_excess_db`. `safe_target_lufs` estimates a lower target from peak headroom alone and is null outside the supported range. Always re-plan.

Planning tries up to ten progressively stronger limiter settings on the edited mix, with a budget of 120 million additional input samples counting channels and layers. `trials` counts candidate settings. Only `search_status: "verified_pcm16"` includes `predicted` and `suggested_patch`. RiffPaw measures the final rounded PCM in memory, requiring zero clipped samples, loudness within 0.3 LU of target and at least 0.20 dB peak headroom below the ceiling on the built-in meter. Other meters can differ. Listen for lost dynamics. Merge only `master.limiter_dbfs` into the job, retaining all other fields, and obtain a fresh plan before exporting.

`no_verified_candidate` means the sampled settings did not yield a verified proposal. `budget_exhausted` means too little work remained for another trial and its verification. `measurement_failed` reports a failed optional pass. Without automatic limiting, direct render and verify skip the search (`plan_required`). None establishes that the target is impossible.
