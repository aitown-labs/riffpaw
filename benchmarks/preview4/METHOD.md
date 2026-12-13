# Four editing jobs on RiffPaw 1.1 Preview 4

This is a single-machine pilot of two CLI workflows. The question is whether a fresh agent can use at least 50% fewer reported tokens **and** agent tool calls than it uses with direct FFmpeg while retaining the same objective pass count. Compare each model only with itself. A single run per cell cannot establish a typical speedup.

## Setup

- Apple Silicon macOS, FFmpeg and ffprobe 7.1.1, Python 3 and NumPy 2.2.6 for scoring. [RiffPaw v1.1.0-preview.4](https://github.com/aitown-labs/riffpaw/releases/tag/v1.1.0-preview.4) at `1625d5c51119e9d91cbf190f988725350bd53a97`. RiffPaw uses FFmpeg for video. Both arms have the same access to FFmpeg for measurement.
- Four fresh restricted sessions under Cospan. Two per agent, one per workflow, launched concurrently in separate directories. Same fixtures, independent copies, shared CPU and disk. Workers were instructed to edit offline. Workers knew their assigned tool. They did not receive other results, the target savings or the scoring script. The coordinator knew the assignments. A local script randomly reassigned filenames to numbered folders and ran the same automatic checks before joining scores to tool names. No independent listening panel.
- This test starts with programs installed. The RiffPaw arm has the installed guides and examples. Agents may use shell and Python standard library for orchestration, measurement and captions. RiffPaw must produce its own captions and all final media in that arm. The direct arm uses FFmpeg plus a script for SRT. The same four jobs run in order in one conversation per condition, with a 12-minute limit and 7-minute suggested budget. Within-session learning and agent familiarity with a CLI can affect results.
- Prompts are the selected string from [variants.json](variants.json), a newline, then [task.txt](task.txt) in Chinese. Cospan supplies its usual session instructions. [Rules](rules.txt) were recorded locally before dispatch. The scorer was implemented during the sessions and checked against positive and negative controls before scoring worker output.

## Recreate the inputs

Bring your own local copies of the media. Source material and processed media are excluded from this directory. Check [inputs.sha256](inputs.sha256) to identify the original trial files. Different encoders, fonts, builds and source revisions may produce different hashes.

1. Use the first 118.85 seconds of the [Space Food podcast](https://www.nasa.gov/podcasts/houston-we-have-a-podcast/space-food/) decoded to 48 kHz mono PCM16 as `podcast.wav` (5,704,800 samples).
2. Use the first 54 seconds of the front-facing Eric Smith interview from [NASA SVS 12548](https://svs.gsfc.nasa.gov/12548/) as `interview.mp4`. The source WebM was transcoded with `-t 54 -c:v libx264 -preset veryfast -crf 18 -pix_fmt yuv420p -r 30 -c:a aac -b:a 192k`. Use the first 13 original English cues, LF endings, UTF-8 without BOM, as `interview.srt`.
3. From that folder run `python3 /path/to/fixtures.py`. The two generated files are a 45-second excerpt with added 60 Hz interference and a 20-minute synthetic video with burned-in timestamps and changing audio. The noise test covers one narrow frequency. The long-video test covers seeking and assembly at given times, without semantic highlight selection.

## Repeat on macOS

In this directory, use a clean folder per arm. The following example prepares two. Prepare another pair for the second agent. Use independent copies in separate restricted workspaces.

```sh
python3 stage.py direct /path/to/fixtures
python3 stage.py guided /path/to/fixtures --release /path/to/installed-preview
```

Launch one new session per folder. Keep executable search paths independent of the local bin directory. Wrappers invoked as `./bin/ffmpeg`, `./bin/ffprobe` and `./bin/riffpaw` count top-level media program launches. They add Python startup overhead. They do not count nested FFmpeg processes launched by RiffPaw, shell utilities, or individual statements in Python. A nonzero exit may be a useful diagnostic, such as a predicted peak conflict.

After all jobs stop, verify input hashes. Randomly copy only expected deliverables from each out folder to separate numbered folders. For each run:

```sh
python3 score.py /path/to/fixtures /path/to/numbered-folder
python3 usage.py /path/to/status.json /path/to/events.jsonl /path/to/calls.ndjson
```

Keep raw job records private. Use Cospan status JSON with execution start and finish times, the matching event stream and the wrapper log. Map the scores back to sessions after scoring. Inspect the gain-only preflight separately. The file scorer checks final artifacts. It cannot determine the process used to produce them.

## Interpretation

- Tokens are session totals. Use the provider total where present or input plus output otherwise. Retain provider cache and reasoning counters separately. Codex input includes cached input. Cache accounting can differ by provider. Token counts include context, instructions and responses. They do not translate directly to cost.
- Agent calls are distinct tool step indices for Antigravity and distinct tool item IDs for Codex. A single call can execute an entire script. Report media launches separately. Timing includes reasoning, tool execution and waiting. Shared hardware and service latency prevent an isolated speed comparison. Both Antigravity streams included an error event before successful completion. Its cause and timing effect were not isolated. Local control checks also used this machine during the sessions.
- [score.py](score.py) checks decoded stream properties, sampled frame error, audio alignment, timed text, noise reduction and loudness. It compares 8 interview frames and 5 frames per montage segment at 160 × 90 in grayscale. Audio is compared in mono at 12 kHz allowing one frame of lag for video. Narrow-band attenuation uses a projection at 60 Hz. Dynamics are descriptive. Measured compliance does not guarantee listening quality, intelligibility or perceptual equivalence.
