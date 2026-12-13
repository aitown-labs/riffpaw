# RiffPaw 1.1.0 快速上手

## 给 AI 的最短路径

安装后执行 `./bin/riffpaw guide` 查看任务模板，Windows 使用 `.\bin\riffpaw.exe guide`。已获导出授权时，把下面的内容保存成 `job.json`，执行 `./bin/riffpaw --brief harness apply job.json`。一次调用完成试算、导出和复核。路径相对任务文件，也可用 `-` 从标准输入读取，此时路径相对当前目录。输出必须使用新文件名。

```json
{"input":"voice.wav","output":"show.wav","intent":{"kind":"podcast"}}
```

这条任务会先测量原声，试算仅加增益的结果并保存在 `decision.gain_only`。默认目标为 −16 LUFS、真峰上限 −1.5 dBTP。超峰时才尝试限幅，找不到合适参数就报错。导出后仍建议试听。把 `intent` 换成下面的内容可处理其他任务，记得同步修改输入输出文件名。

| 任务 | intent |
|---|---|
| 原生 WAV 去稳定工频嗡声 | `{"kind":"dehum","range_ms":[5000,35000]}` |
| 连续剪辑并重排字幕 | `{"kind":"excerpt","range_ms":[1500,9500],"srt":"take.srt","subtitles":"clip.srt"}` |
| 按时间顺序拼接 | `{"kind":"montage","ranges_ms":[[0,3000],[5000,8000]]}` |
| 保留检测到的人声，尝试缩短至指定时长 | `{"kind":"shorten","duration_ms":30000}` |

时间单位为毫秒，含起点、不含终点。已知工频时可填 `hum_hz` 为 50 或 60。自动检测需要至少 1 秒，无法判断时停止。连续剪辑会裁短边界字幕并保留间隔，可能切到人声。需先确认时用 `harness plan job.json` 查看剪点、`clipped` 和警告，再用 `harness run job.json PLAN_ID` 执行。`apply` 遇到计划警告会在写入前停止。MCP 仍需单独批准导出。每份任务使用一个结构化意图或原有编辑字段。

## 从旧版本升级

请安装到新目录，保留原有媒体工作区。使用 MCP 时，把客户端里的可执行文件路径改到新版本，确认媒体目录正确并重启连接。升级后需要重新预演，旧版计划 ID 无法复用。已有 v1 任务可继续使用原来的编辑字段。

## 快速安装

有 Python 3.9 或更新版本时，可以[下载 install.py](https://github.com/aitown-labs/riffpaw/releases/download/v1.1.0/install.py)，核对来源并查看脚本。在下载目录运行 `python3 -I install.py`，Windows 用 `py -3 -I install.py`。脚本自动选择平台，核对 ZIP 的 SHA-256，试剪并生成只读 MCP 配置。安装包未做发行者签名或 macOS 公证。请遵守设备的信任策略。

打开新建的 RiffPaw-1.1.0 文件夹。把 mcp-config.json 里的 riffpaw 条目合并到客户端的 mcpServers，保留原有设置并重新连接。安装目录的 `docs` 里有完整指南，`examples` 里有示例任务。media 里已有试剪素材，可以直接试「读取 riff.srt，预演删除相邻重复句」。脚本不会修改客户端或系统设置。换位置后需要重新生成配置。

## 手动解压

[下载对应平台的 ZIP 和校验文件](https://github.com/aitown-labs/riffpaw/releases/tag/v1.1.0)，按[说明](docs/harness.md)核对 SHA-256 后解压。安装包未做发行者签名或 macOS 公证。

先在解压目录运行 `./bin/riffpaw demo`，Windows PowerShell 用 `.\bin\riffpaw.exe demo`。看到 `verified` 和 `output_ms` 为 6000 就说明试剪通过。示例用完会清理临时文件。

要接入 AI，在解压目录新建 trial 文件夹，把 docs/assets 中的 riff.wav、riff.srt 和 edit.json 复制进去。运行 `./bin/riffpaw mcp-config --root ./trial`，Windows 用 `.\bin\riffpaw.exe mcp-config --root .\trial`。把输出中的 riffpaw 条目合并到客户端的 mcpServers，保留原有配置，重启客户端。

试着对 AI 说「读取 riff.srt，预演删除 riff.wav 里相邻的重复句，告诉我会删哪句、字幕怎么变，等我确认再导出。」默认只读。若要导出，在生成配置的命令末尾加 `--allow-render`，更新配置并重连，重新预演。请在客户端开启导出确认。只使用可信的独立素材目录，处理期间不要修改素材。

## 让 AI 先看素材

可以直接说「列出这个目录里的素材，给视频取四帧预览，检查有没有长停顿，先告诉我剪辑方案。」预览图只返回给客户端，不在素材目录落盘。请只连接可信目录，并留意客户端可能把画面和字幕发送给模型服务商。

要检查指定台词，可以让 AI 用 riffpaw_preview，传入 `{"input":"talk.mp4","srt":"talk.srt","cue_ids":[2,3,4,5]}`。CLI 等效命令为 `./bin/riffpaw preview talk.mp4 picks.jpg --srt talk.srt --cues 2,3,4,5`。序号从原始字幕第一条开始计数。按顺序检查 cue_ids 和 frames_ms，每张图代表一句话里的一个时刻。

导出前检查计划里的 warnings。speech_at_risk 表示检测到的语音可能被剪掉，先试听列出的原始时间段，再按 suggested_patch 调整并重新预演。quiet_guard_edge 表示删句后短暂的近静音边界可以参与裁剪，guarded_edge 表示仍受保护。leading_pause 给出成片开头的停顿毫秒数。检测可能误判，重要片段请试听。

在任务顶层加 `"trim_edges":true` 可裁掉删句后露出的首尾静音。想删指定口误又保住其余轻声，可用 `"speech_guard":true`，在 `transcript` 内同时写 `"drop":[1]` 和 `"allow_speech_edits":true`，并启用首尾裁剪、停顿压缩或时长目标。自动去重仍受语音保护。长字幕任务可让 AI 使用 `brief: true`，需要逐句检查时请查看完整计划。

## 查看接口

解压后在包目录运行。命令不会安装系统服务。原生 WAV 编辑使用内置的 Rust 引擎。处理 MP4 前请让当前终端能找到 FFmpeg 和 ffprobe。

```sh
./bin/riffpaw --version
./bin/riffpaw --help
./bin/riffpaw schema
```

## Windows 试剪音频

如果拿到的是带 `.exe` 的 Windows 安装包（实验性支持），请解压到本地可写目录，用 PowerShell 7 在包目录执行下列命令。源码版请先按 [README](README.md#windows-quickstart-powershell-7) 编译。

```powershell
$ErrorActionPreference = 'Stop'
$demo = New-Item -Type Directory -Path "output/riff-$(New-Guid)" -Force
Copy-Item docs/assets/riff.wav,docs/assets/riff.srt,docs/assets/edit.json $demo.FullName
$job = Join-Path $demo.FullName 'edit.json'
foreach ($action in 'plan','render','verify') {
    & .\bin\riffpaw-audio.exe $action $job
    if ($LASTEXITCODE) { throw "$action 失败" }
}
$demo.FullName
```

最后一行显示输出目录。打开其中的 `cut.wav` 和 `cut.srt`，原来的 8 秒音乐应缩短为 6 秒，最后一句字幕从第 4 秒开始。下文的 Shell 脚本需要 Bash 或兼容环境。

## 试剪一段视频

下面的演示用 FFmpeg 在当前目录的 output 下生成测试素材。它会删掉相邻重复的第三条字幕及其对应的一秒音画，再把最后一条字幕的起点从第 3 秒移到第 2 秒。第二次运行请换用新的输出路径，或只运行 verify。

```sh
sh examples/demo.sh
./bin/riffpaw cues examples/dialogue.srt
./bin/riffpaw plan examples/dialogue.json
./bin/riffpaw render examples/dialogue.json
./bin/riffpaw verify examples/dialogue.json
```

用播放器打开 `output/dialogue.mp4`，加载同目录的 `dialogue.srt`。示例使用测试音与色彩图案，字幕用于标记声音区间。

## 剪自己的录音

在当前目录放一份单声道或立体声 PCM WAV，命名为 `voice.wav`。先预览计划，确认保留区间后再输出。这个例子不需要 FFmpeg。

```sh
job='{"schema_version":1,"input":"voice.wav","output":"edit.wav","speech_guard":true,"shorten_pauses":{"min_ms":800,"pad_ms":120,"threshold_db":-40}}'
printf '%s' "$job" | ./bin/riffpaw-audio plan -
printf '%s' "$job" | ./bin/riffpaw-audio render -
printf '%s' "$job" | ./bin/riffpaw-audio verify -
```

语音保护可能误判轻声或音乐。按文本剪辑时需提供带时间戳的逐词或逐句稿。请参阅 [接口说明](docs/contract.md)。源码构建时，将上述命令里的 `./bin/` 换成 `./target/release/`。

## 让 AI 处理响度冲突

预演 WAV 母带任务时，如果返回 `peak_conflict`，先看 `error.details`。当 `search_status` 为 `verified_pcm16` 时，RiffPaw 已按导出精度试算并复测。比较 `before_trim` 和 `predicted` 的响度范围 `range_lu`，判断能否接受动态变化。可选择在原任务的 `master` 中启用 `auto_limit` 重新试算，或保留手动模式，只把 `suggested_patch.master.limiter_dbfs` 写入原任务的 `master`，重新预演，确认后再用新的计划 ID 导出。没有建议时可以调整目标或混音，试算有次数和计算量上限。

遇到 `leading_pause` 或 `trailing_pause` 时，按 `review_cues` 中的原字幕序号 `source_index` 和源时间段 `pause_overlap_ms` 试听。安静处可能有人声，确认后再调整字幕边界。
