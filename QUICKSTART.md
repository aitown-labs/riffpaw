# RiffPaw 1.1 预览版快速上手

[下载对应平台的 ZIP 和校验文件](https://github.com/aitown-labs/riffpaw/releases/tag/v1.1.0-preview.2)，按[说明](docs/harness.md)核对 SHA-256 后解压。预览版未做发行者签名或 macOS 公证。

先在解压目录运行 `./bin/riffpaw demo`，Windows PowerShell 用 `.\bin\riffpaw.exe demo`。看到 `verified` 和 `output_ms` 为 6000 就说明试剪通过。示例用完会清理临时文件。

要接入 AI，在解压目录新建 trial 文件夹，把 docs/assets 中的 riff.wav、riff.srt 和 edit.json 复制进去。运行 `./bin/riffpaw mcp-config --root ./trial`，Windows 用 `.\bin\riffpaw.exe mcp-config --root .\trial`。把输出中的 riffpaw 条目合并到客户端的 mcpServers，保留原有配置，重启客户端。

试着对 AI 说「读取 riff.srt，预演删除 riff.wav 里相邻的重复句，告诉我会删哪句、字幕怎么变，等我确认再导出。」默认只读。若要导出，在生成配置的命令末尾加 `--allow-render`，更新配置并重连，重新预演。请在客户端开启导出确认。只使用可信的独立素材目录，处理期间不要修改素材。

## 让 AI 先看素材

可以直接说「列出这个目录里的素材，给视频取四帧预览，检查有没有长停顿，先告诉我剪辑方案。」预览图只返回给客户端，不在素材目录落盘。请只连接可信目录，并留意客户端可能把画面和字幕发送给模型服务商。

在任务顶层加 `"trim_edges":true` 可裁掉删句后露出的首尾静音。想删指定口误又保住其余轻声，可用 `"speech_guard":true`，在 `transcript` 内同时写 `"drop":[1]` 和 `"allow_speech_edits":true`，并启用首尾裁剪、停顿压缩或时长目标。自动去重仍受语音保护。长字幕任务可让 AI 使用 `brief: true`，需要逐句检查时请查看完整计划。

## 查看接口

解压后在包目录运行。命令不会安装系统服务。原生 WAV 编辑使用内置的 Rust 引擎。处理 MP4 前请让当前终端能找到 FFmpeg 和 ffprobe。

```sh
./bin/riffpaw --version
./bin/riffpaw --help
./bin/riffpaw schema
```

## Windows 试剪音频

如果拿到的是带 `.exe` 的 Windows 测试包，请解压到本地可写目录，用 PowerShell 7 在包目录执行下列命令。源码版请先按 [README](README.md#windows-quickstart-powershell-7) 编译。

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
