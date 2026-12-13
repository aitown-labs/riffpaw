# RiffPaw Preview 4 and direct FFmpeg in four agent sessions

**Both workflows passed all eight final file checks. Neither agent met the target of cutting both reported tokens and agent tool calls by 50% with RiffPaw.** Both RiffPaw sessions used more tokens and launched fewer top-level media commands. Each combination ran once. These numbers describe the sessions and cannot predict a typical improvement.

[Tasks in Chinese](task.txt) · [Workflow instructions](variants.json) · [Method and reproduction](METHOD.md) · [Quality checks](score.py) · [Machine-readable results](results.json)

## Session totals

Each session performed the same four tasks in order. Compare within each agent because token reporting, caching and tool events differ.

| Agent | Workflow | Final passes | Tokens | Agent calls | Media launches | Elapsed seconds |
|---|---|---:|---:|---:|---:|---:|
| Antigravity | Direct FFmpeg | 4/4 | 65,648 | 17 | 40 | 279.87 |
| Antigravity | RiffPaw CLI | 4/4 | 68,032 | 30 | 34 | 269.91 |
| Codex | Direct FFmpeg | 4/4 | 479,678 | 14 | 57 | 152.36 |
| Codex | RiffPaw CLI | 4/4 | 631,203 | 14 | 48 | 134.31 |

- Antigravity used 3.6% more reported tokens and 13 more agent calls with RiffPaw. Media launches fell 15.0%.
- Codex used 31.6% more reported tokens with the same number of agent calls. Media launches fell 15.8%. Subtracting the reported cached input gives 24,126 tokens for direct FFmpeg and 31,651 for RiffPaw. These are usage counters, not bills.
- RiffPaw sessions finished 10 and 18 seconds earlier respectively. All four sessions ran concurrently on one machine. Model delays, retries, wrapper overhead and shared resources affect elapsed time. The count of media launches excludes child processes inside RiffPaw. A single agent call can run many commands.
- The models were `gemini-4-hydrogen-medium` and `gpt-6.3-astra` (high effort for Codex). Agent calls include exploring documentation and verifying the results. Tool choice was visible to the agents. The scorer received numbered outputs.

## What changed in the files

| Agent and workflow | 60 Hz attenuation | Podcast LUFS | Peak dBTP | Loudness range LU |
|---|---:|---:|---:|---:|
| Antigravity / direct | 86.79 dB | −16.06 | −1.60 | 7.9 |
| Antigravity / RiffPaw | 17.98 dB | −16.04 | −1.61 | 6.5 |
| Codex / direct | 86.98 dB | −16.03 | −1.65 | 7.8 |
| Codex / RiffPaw | 17.96 dB | −16.04 | −1.61 | 6.5 |

**Hum removal.** All four met the 12 dB requirement and preserved the signal above 200 Hz within the stated limits. Both direct workflows used notch filtering and achieved greater attenuation of the injected 60 Hz tone. Both RiffPaw workflows chose a −18 dB EQ cut. This test does not measure general speech denoising.

**Interview and montage.** All four exports preserved eight exact subtitle cues in a 26.7-second interview. All four montages kept the three requested six-second intervals from a synthetic 20-minute video. Both RiffPaw agents built extra boundary cues in Python to retain the gaps between caption lines, then dropped those boundary cues in the job. A direct option to trim a continuous range and retime its SRT would remove that workaround.

**Peak conflict.** All agents performed the requested gain-only preflight. The two direct workflows adjusted their limiter settings after initial attempts fell below the loudness tolerance. Both RiffPaw sessions got a `peak_conflict` response with the same proposed −11.5 dBFS limiter after seven internal trials. They applied the field and produced byte-identical WAV files. The two nonzero media exits in those sessions were the expected preflight conflicts. Both workflows met the loudness and true-peak targets. The direct exports retained more of the original 9.1 LU range. A listening comparison is needed to evaluate preference.

## What to test next

Test a short agent guide and a single continuous-cut operation with caption retiming against this same task set. Repeat with more recordings and randomized execution order. Separate first-use documentation overhead from repeat usage. Keep failures and cache counters visible.

## 中文摘要

本次共四个独立会话，每个会话完成相同的四项任务，16 份成品都通过了文件验收。RiffPaw 组的媒体程序启动次数减少约 15%，两组的 Token 用量都上升，未达到 Token 和模型工具调用各减半的目标。两个使用 RiffPaw 的会话按峰值冲突提示修正后，生成的播客 WAV 逐字节一致。直接使用 FFmpeg 的两组保留了更大的响度范围，对固定嗡声的抑制也更强。每种组合只测一次，未做人工听感评分。
