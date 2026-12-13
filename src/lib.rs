mod advice;
mod delivery;
mod goal;
mod harness;
mod intent;
mod master;
mod mcp;
mod mcp_tools;
mod media;
mod plan;
mod preview;
mod transcript;
#[cfg(windows)]
mod windows;

use delivery::{Delivery, Mode};
use plan::{Job, Range, Resolved};
use riffpaw_audio::Wav;
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Backend {
    Auto,
    Native,
    Ffmpeg,
}

fn wav_error(error: impl std::fmt::Display) -> Error {
    Error::new("wav_error", error.to_string())
}

fn open_wav(path: &Path, backend: Backend) -> Result<Option<Wav>> {
    if backend == Backend::Ffmpeg
        || (backend == Backend::Auto
            && !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("wav")))
    {
        return Ok(None);
    }
    match Wav::open(path) {
        Ok(wav) => Ok(Some(wav)),
        Err(_) if backend == Backend::Auto => Ok(None),
        Err(e) => fail(
            "unsupported_wav",
            format!("Use a valid mono or stereo PCM WAV, or try riffpaw with FFmpeg. {e}"),
        ),
    }
}

fn wav_info(wav: &Wav) -> Value {
    let mut info = json!(wav.info());
    info["audio_ms"] = info["duration_ms"].clone();
    info["video"] = Value::Null;
    info
}

fn speech_summary(spans: &[Range]) -> Value {
    let protected: u64 = spans.iter().map(|[a, b]| b - a).sum();
    json!({"detector":"earshot","span_count":spans.len(),"protected_ms":protected})
}

fn speech(path: &Path, backend: Backend, brief: bool) -> Result<Value> {
    let (spans, duration, engine) = if let Some(mut wav) = open_wav(path, backend)? {
        (
            wav.speech().map_err(wav_error)?,
            wav.info().duration_ms,
            "rust",
        )
    } else {
        let info = media::inspect(path)?;
        if info.audio.is_none() {
            return fail("missing_audio", "Speech detection requires audio");
        }
        let duration = info.audio_ms.unwrap_or(info.duration_ms);
        (media::speech(path, duration)?, duration, "ffmpeg")
    };
    let mut report =
        json!({"ok":true,"backend":engine,"duration_ms":duration,"speech":speech_summary(&spans)});
    if !brief {
        report["speech_ms"] = json!(spans);
    }
    Ok(report)
}

fn analyze(path: &Path) -> Result<Value> {
    let mut wav = Wav::open(path).map_err(|e| {
        Error::new(
            "unsupported_wav",
            format!("analyze requires a supported PCM WAV. Extract audio with render first. {e}"),
        )
    })?;
    let stats = wav.analyze(-40, 800).map_err(wav_error)?;
    Ok(
        json!({"ok":true,"backend":"rust","media":wav_info(&wav),"analysis":stats,
        "pauses_ms":&stats.pauses[..stats.pauses.len().min(8)],"truncated":stats.pause_count>8}),
    )
}

#[derive(Debug, serde::Serialize)]
struct Error {
    code: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<Value>,
}
impl Error {
    fn new(code: &'static str, message: String) -> Self {
        Self {
            code,
            message,
            details: None,
        }
    }
}
type Result<T> = std::result::Result<T, Error>;
fn fail<T>(code: &'static str, msg: impl Into<String>) -> Result<T> {
    Err(Error::new(code, msg.into()))
}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::new("io_error", e.to_string())
    }
}

fn source(path: &Path) -> Result<PathBuf> {
    if !path.is_file() {
        return fail("missing_input", "Provide a local media file");
    }
    Ok(path.canonicalize()?)
}

fn same_file(a: &Path, b: &Path) -> Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (a, b) = (a.metadata()?, b.metadata()?);
        Ok(a.dev() == b.dev() && a.ino() == b.ino())
    }
    #[cfg(windows)]
    {
        Ok(windows::same_file(
            &fs::File::open(a)?,
            &fs::File::open(b)?,
        )?)
    }
    #[cfg(not(any(unix, windows)))]
    Ok(a.canonicalize()? == b.canonicalize()?)
}

fn read_text(input: impl Read) -> Result<String> {
    const MAX: u64 = 8 * 1024 * 1024;
    let mut bytes = Vec::new();
    input.take(MAX + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX {
        return fail("input_too_large", "Use at most 8 MiB per JSON or SRT input");
    }
    String::from_utf8(bytes).map_err(|_| Error::new("invalid_text", "Expected UTF-8".into()))
}

fn edit(arg: &str, mode: Mode, backend: Backend) -> Result<Value> {
    let (raw, base) = if arg == "-" {
        (read_text(io::stdin().lock())?, env::current_dir()?)
    } else {
        let path = source(Path::new(arg))?;
        (
            read_text(fs::File::open(&path)?)?,
            path.parent().unwrap_or(Path::new(".")).to_owned(),
        )
    };
    let job: Job =
        serde_json::from_str(&raw).map_err(|e| Error::new("invalid_json", e.to_string()))?;
    edit_job(
        job.expand()?,
        &base,
        mode,
        backend,
        &mut Analysis::default(),
    )
}

// Scoped to a single job invocation. No files or prior sessions are cached.
#[derive(Default)]
struct Analysis {
    review: Option<advice::Review>,
    pauses: Option<Vec<Range>>,
}

impl Analysis {
    fn needs_review(&self, job: &Job, mode: Mode) -> bool {
        self.review.is_none()
            && job.keep_ms.is_none()
            && (job.speech_guard
                || (mode == Mode::Plan
                    && (job.goal.is_some() || job.trim_edges || job.shorten_pauses.is_some())))
    }
}

fn detect_once(
    slot: &mut Option<Vec<Range>>,
    detect: impl FnOnce() -> Result<Vec<Range>>,
) -> Result<Vec<Range>> {
    if let Some(ranges) = slot {
        return Ok(ranges.clone());
    }
    let ranges = detect()?;
    *slot = Some(ranges.clone());
    Ok(ranges)
}

fn edit_job(
    mut job: Job,
    base: &Path,
    mode: Mode,
    backend: Backend,
    analysis: &mut Analysis,
) -> Result<Value> {
    if job.schema_version != 1 {
        return fail("unsupported_schema", "Use schema_version 1");
    }
    if let Some(t) = &mut job.transcript {
        t.load(base, mode == Mode::Verify)?;
    }
    if job.speech_guard
        && (job.keep_ms.is_some()
            || (!job.trim_edges && job.goal.is_none() && job.shorten_pauses.is_none()))
    {
        return fail(
            "conflicting_edits",
            "speech_guard requires goal, trim_edges or shorten_pauses and cannot modify explicit keep_ms",
        );
    }
    let path = source(&base.join(&job.input))?;
    let dest = base.join(&job.output);
    if mode == Mode::Verify {
        if !dest.is_file() || dest.is_symlink() || same_file(&dest, &path)? {
            return fail(
                "missing_output",
                "Verification requires an existing, distinct regular output file",
            );
        }
    } else if dest.symlink_metadata().is_ok() {
        return fail("output_exists", "Choose a new output path");
    }
    let dir = dest.parent().filter(|d| d.is_dir()).ok_or_else(|| {
        Error::new(
            "missing_directory",
            "Create the output directory first".into(),
        )
    })?;
    let delivery = Delivery {
        dest: &dest,
        dir,
        mode,
        subtitles: job.transcript.as_ref().and_then(|t| t.dest.as_deref()),
    };
    let suffix = dest.extension().and_then(|x| x.to_str()).unwrap_or("");
    let video = match suffix {
        "mp4" => true,
        "wav" => false,
        _ => return fail("unsupported_output", "Use .mp4 for video or .wav for audio"),
    };
    if !(-60.0..=12.0).contains(&job.gain_db) {
        return fail("invalid_gain", "Use gain_db between -60 and 12");
    }
    if let Some(master) = &mut job.master {
        if video || backend == Backend::Ffmpeg {
            return fail(
                "unsupported_master",
                "Use native WAV input and output for master",
            );
        }
        if job.gain_db != 0. {
            return fail("conflicting_gain", "Omit gain_db when using master");
        }
        master::resolve_paths(master, base)?;
    }
    if let Some(wav) = open_wav(&path, backend)? {
        if video {
            return fail("missing_video", "Choose a .wav output for audio input");
        }
        return edit_wav(wav, &job, &delivery, analysis);
    }
    if job.master.is_some() {
        return fail(
            "unsupported_master",
            "Extract to a supported WAV file before mastering",
        );
    }
    edit_media(&path, &job, &delivery, video, suffix, analysis)
}

fn edit_wav(
    mut wav: Wav,
    job: &Job,
    delivery: &Delivery,
    analysis: &mut Analysis,
) -> Result<Value> {
    let duration = wav.info().duration_ms;
    if analysis.needs_review(job, delivery.mode) {
        analysis.review = Some(advice::Review::new(
            job,
            duration,
            wav.speech().map_err(wav_error),
            |range| wav.silent_edge(range).unwrap_or(false),
        )?);
    }
    let review = analysis.review.clone().unwrap_or_default();
    let Resolved {
        cuts,
        fit,
        mut captions,
        protected,
    } = job.resolve(duration, &review.guarded, |p| {
        detect_once(&mut analysis.pauses, || {
            let analysis = wav.analyze(p.threshold_db, p.min_ms).map_err(wav_error)?;
            if analysis.pause_count > 129 {
                return fail(
                    "clip_count",
                    "Too many pauses. Raise min_ms or lower threshold_db",
                );
            }
            Ok(analysis.pauses)
        })
    })?;
    plan::validate_ranges(&cuts, duration, 1)?;
    let frames = wav.output_frames(&cuts).map_err(wav_error)?;
    let rate = u64::from(wav.info().sample_rate);
    let expected = ((u64::from(frames) * 1000 + rate / 2) / rate).max(1);
    let mut report = json!({"ok":true,"backend":"rust","status":"planned","keep_ms":cuts,
             "output":job.output,"gain_db":job.gain_db,"expected_ms":expected,"expected_frames":frames,"tolerance_ms":1});
    if job.speech_guard {
        report["speech_guard"] = speech_summary(&protected);
    }
    review.report(job, &cuts, analysis.pauses.as_deref(), &mut report);
    if let Some(fit) = fit {
        if expected.abs_diff(fit.duration_ms) > 1 {
            return fail(
                "duration_rounding",
                "Sample rounding exceeded 1 ms. Use fewer cuts or resample the source",
            );
        }
        report["fit"] = json!(fit);
    }
    let mut mix = job.master.clone();
    if let (Some(intent::Intent::Dehum { hum_hz: None, .. }), Some(master)) =
        (&job.intent, &mut mix)
    {
        master.hum_hz=Some(wav.detect_hum(cuts[0]).map_err(wav_error)?
            .ok_or_else(||Error::new("ambiguous_hum","No clear stable mains tone. Check the source and specify intent.hum_hz as 50 or 60 if known.".into()))?);
    }
    job.decision(&mut report, mix.as_ref());
    let trim = if let Some(master) = &mut mix {
        master::plan(
            &mut wav,
            &cuts,
            master,
            &mut report,
            delivery.mode == Mode::Plan,
        )?
    } else {
        0.
    };
    if let Some(c) = &mut captions {
        report["transcript"] = c.summary.take();
    }
    if delivery.mode == Mode::Plan {
        return Ok(report);
    }
    let mut tmp = None;
    let mut clipped = 0;
    if delivery.mode == Mode::Render {
        let file = tempfile::Builder::new()
            .suffix(".wav")
            .tempfile_in(delivery.dir)?;
        let stats = if let Some(master) = &mix {
            wav.write_master(file.as_file(), &cuts, master, trim)
        } else {
            wav.render(file.as_file(), &cuts, job.gain_db)
        }
        .map_err(wav_error)?;
        clipped = stats.clipped_samples;
        report["signal"] = json!(stats);
        tmp = Some(file);
    }
    let mut actual =
        Wav::open(tmp.as_ref().map_or(delivery.dest, |t| t.path())).map_err(wav_error)?;
    if actual.info().frames != frames
        || actual.info().channels != wav.info().channels
        || actual.info().sample_rate != wav.info().sample_rate
        || actual.info().audio != "pcm_s16le"
    {
        return fail(
            "verification_failed",
            "WAV frame count or format differs from plan",
        );
    }
    report["actual"] = wav_info(&actual);
    if let Some(master) = &mix {
        report["master"]["after"] = json!(master::verify(&mut actual, master, clipped)?);
    }
    if delivery.mode == Mode::Verify {
        let default = riffpaw_audio::Master::default();
        if !wav
            .compare_pcm(
                &mut actual,
                &cuts,
                mix.as_ref().unwrap_or(&default),
                if mix.is_some() { trim } else { job.gain_db },
            )
            .map_err(wav_error)?
        {
            return fail(
                "sample_mismatch",
                "WAV samples differ from the planned edit",
            );
        }
    }
    drop(actual);
    report["verified"] = json!([
        "stream_types",
        "duration",
        "frames",
        "sample_rate",
        "channels"
    ]);
    if let Some(master) = &mix {
        let checks = report["verified"].as_array_mut().unwrap();
        checks.push(json!("true_peak"));
        if delivery.mode == Mode::Render {
            checks.push(json!("no_clipping"));
        }
        if master.target_lufs.is_some() {
            checks.push(json!("integrated_lufs"));
        }
    }
    if delivery.mode == Mode::Verify {
        report["verified"]
            .as_array_mut()
            .unwrap()
            .push(json!("pcm_samples"));
    }
    delivery.finish(tmp, captions.as_ref().map(|c| c.body.as_str()), &mut report)?;
    Ok(report)
}

fn edit_media(
    path: &Path,
    job: &Job,
    delivery: &Delivery,
    video: bool,
    suffix: &str,
    analysis: &mut Analysis,
) -> Result<Value> {
    let info = media::inspect(path)?;
    let audio = info.audio.is_some();
    if video && info.video.is_none() {
        return fail("missing_video", "Choose a .wav output for audio input");
    }
    if !audio
        && (!video
            || job.trim_edges
            || job.goal.is_some()
            || job.shorten_pauses.is_some()
            || job.gain_db != 0.0)
    {
        return fail("missing_audio", "This operation requires audio");
    }
    if video && audio && info.offset_ms.unsigned_abs() > info.frame_ms {
        return fail("stream_offset", "Re-align audio and video before editing");
    }
    let duration = if video {
        info.duration_ms
    } else {
        info.audio_ms.unwrap_or(info.duration_ms)
    };
    if analysis.needs_review(job, delivery.mode) {
        analysis.review = Some(advice::Review::new(
            job,
            duration,
            media::speech(path, duration),
            |range| media::quiet_edge(path, range, &info),
        )?);
    }
    let review = analysis.review.clone().unwrap_or_default();
    let Resolved {
        cuts,
        fit,
        mut captions,
        protected,
    } = job.resolve(duration, &review.guarded, |p| {
        detect_once(&mut analysis.pauses, || media::detect(path, p, duration))
    })?;
    let expected = plan::validate_ranges(&cuts, duration, if video { info.frame_ms } else { 1 })?;
    let tolerance = if video
        && (job.trim_edges || job.goal.is_some() || job.transcript.is_some() || job.speech_guard)
    {
        info.frame_ms
    } else if video {
        (info.frame_ms * 2).max(50)
    } else {
        1
    };
    let mut result = json!({"ok":true,"backend":"ffmpeg","keep_ms":cuts,"expected_ms":expected,"output":job.output,"gain_db":job.gain_db,"tolerance_ms":tolerance});
    if job.speech_guard {
        result["speech_guard"] = speech_summary(&protected);
    }
    job.decision(&mut result, None);
    review.report(job, &cuts, analysis.pauses.as_deref(), &mut result);
    if let Some(fit) = fit {
        result["fit"] = json!(fit);
    }
    if let Some(c) = &mut captions {
        result["transcript"] = c.summary.take();
    }
    if delivery.mode == Mode::Plan {
        result["status"] = json!("planned");
        return Ok(result);
    }
    let mut tmp = None;
    if delivery.mode == Mode::Render {
        let file = tempfile::Builder::new()
            .suffix(&format!(".{suffix}"))
            .tempfile_in(delivery.dir)?;
        media::render(path, file.path(), &cuts, video, audio, job, info.fps)?;
        tmp = Some(file);
    }
    let output = tmp.as_ref().map_or(delivery.dest, |t| t.path());
    let actual = media::inspect(output)?;
    media::verify(&actual, expected, video, audio, tolerance)?;
    if (video
        && (actual.video.as_deref() != Some("h264")
            || actual.size.is_none()
            || actual.size != info.size && actual.size != info.size.map(|[w, h]| [h, w])))
        || (audio && actual.audio.as_deref() != Some(if video { "aac" } else { "pcm_s16le" }))
    {
        return fail(
            "verification_failed",
            "Output dimensions or codec differ from the plan",
        );
    }
    result["verified"] = json!(["stream_types", "duration", "codecs"]);
    if video {
        result["verified"]
            .as_array_mut()
            .unwrap()
            .push(json!("dimensions"));
    }
    if delivery.mode == Mode::Verify {
        media::decode_check(output)?;
        result["verified"]
            .as_array_mut()
            .unwrap()
            .push(json!("decode"));
    }
    result["actual"] = json!(actual);
    delivery.finish(tmp, captions.as_ref().map(|c| c.body.as_str()), &mut result)?;
    Ok(result)
}

fn inspect(file: &Path, backend: Backend) -> Result<Value> {
    let path = source(file)?;
    if let Some(wav) = open_wav(&path, backend)? {
        return Ok(json!({"ok":true,"backend":"rust","media":wav_info(&wav)}));
    }
    Ok(json!({"ok":true,"backend":"ffmpeg","media":media::inspect(&path)?}))
}

fn execute(mut backend: Backend) -> Result<Value> {
    let args: Vec<_> = env::args_os()
        .skip(1)
        .map(|s| {
            s.into_string()
                .map_err(|_| Error::new("invalid_text", "Use UTF-8 paths and arguments".into()))
        })
        .collect::<Result<_>>()?;
    let mut args = args.as_slice();
    let brief = args.first().is_some_and(|a| a == "--brief");
    if brief {
        args = &args[1..];
    }
    if backend == Backend::Auto && args.first().is_some_and(|s| s == "--ffmpeg") {
        backend = Backend::Ffmpeg;
        args = &args[1..];
    }
    let value = match args {
        [cmd, rest @ ..]
            if matches!(cmd.as_str(), "preview" | "scenes") && backend != Backend::Native =>
        {
            preview::execute(cmd, rest, brief)
        }
        [cmd, file] if cmd == "speech" => speech(&source(Path::new(file))?, backend, brief),
        [cmd, file] if cmd == "meter" && backend != Backend::Ffmpeg => {
            master::meter(&source(Path::new(file))?, brief)
        }
        [cmd, file] if cmd == "analyze" && backend != Backend::Ffmpeg => {
            analyze(&source(Path::new(file))?)
        }
        [cmd, file] if cmd == "inspect" => inspect(Path::new(file), backend),
        [cmd] if cmd == "demo" && backend == Backend::Auto => harness::demo(),
        [cmd, action, file]
            if cmd == "harness" && action == "apply" && backend == Backend::Auto =>
        {
            harness::Task::load(file)?.apply()
        }
        [cmd, action, file] if cmd == "harness" && action == "plan" && backend == Backend::Auto => {
            harness::Task::load(file)?.plan()
        }
        [cmd, action, file, id]
            if cmd == "harness" && action == "run" && backend == Backend::Auto =>
        {
            harness::Task::load(file)?.run(id)
        }
        [cmd, rest @ ..] if cmd == "mcp-config" && backend == Backend::Auto && !brief => {
            mcp::config(rest)
        }
        [cmd, file] if cmd == "plan" => edit(file, Mode::Plan, backend),
        [cmd, file] if cmd == "render" => edit(file, Mode::Render, backend),
        [cmd, file] if cmd == "verify" => edit(file, Mode::Verify, backend),
        [cmd, file] if cmd == "cues" => transcript::inspect(Path::new(file)),
        [cmd] if cmd == "--version" || cmd == "-V" => Ok(
            json!({"ok":true,"name":if backend==Backend::Native{"riffpaw-audio"}else{"riffpaw"},"version":env!("CARGO_PKG_VERSION"),"schema_version":1}),
        ),
        [cmd] if cmd == "guide" && backend == Backend::Auto => Ok(json!({
            "ok":true,"schema_version":1,
            "cli":"Authorized: riffpaw --brief harness apply JOB.json (plan/render/verify). Paths beside job or cwd for stdin (-). New outputs only.",
            "approval":"harness plan JOB.json then harness run JOB.json PLAN_ID",
            "units":"[start,end) source ms. Use one intent OR jobs below.",
            "example":{"input":"in.wav","output":"show.wav","intent":{"kind":"podcast"}},
            "intents":[{"kind":"dehum","range_ms":[0,3000],"hum_hz":60},{"kind":"excerpt","range_ms":[500,8000],"srt":"in.srt","subtitles":"out.srt"},{"kind":"montage","ranges_ms":[[0,3000],[5000,8000]]},{"kind":"podcast","target_lufs":-16,"ceiling_dbtp":-1.5},{"kind":"shorten","duration_ms":5000}],
            "jobs":{
              "cut":{"input":"in.mp4","output":"out.mp4","keep_ms":[[0,3000],[5000,8000]]},
              "cut_with_srt":{"input":"in.mp4","output":"out.mp4","transcript":{"srt":"in.srt","window_ms":[500,8000],"subtitles":"out.srt"}},
              "hum":{"input":"in.wav","output":"out.wav","keep_ms":[[0,3000]],"master":{"hum_hz":50}},
              "loudness":{"input":"in.wav","output":"out.wav","master":{"target_lufs":-18,"ceiling_dbtp":-2,"auto_limit":true}}
            },
            "notes":"Excerpt clips and rebases SRT. WAV dehum detects 50/60 if omitted. Podcast defaults shown, reports decision.gain_only preflight and limits only on conflict. Shorten guards speech."
        })),
        [cmd] if cmd == "schema" => Ok(
            json!({"ok":true,"schema":serde_json::from_str::<Value>(include_str!("../docs/job.schema.json")).expect("checked job schema")}),
        ),
        [cmd] if cmd == "--help" || cmd == "-h" => {
            let mut commands = vec![
                "inspect FILE",
                "speech FILE",
                "plan JOB.json|-",
                "render JOB.json|-",
                "verify JOB.json|-",
                "cues FILE.srt",
                "schema",
                "--version",
            ];
            if backend != Backend::Ffmpeg {
                commands.extend(["analyze FILE.wav", "meter FILE.wav"]);
            }
            if backend != Backend::Native {
                commands.extend([preview::USAGE, preview::SCENES]);
            }
            if backend == Backend::Auto {
                commands.extend([
                    "guide",
                    "demo",
                    "harness apply JOB.json|-",
                    "harness plan JOB.json|-",
                    "harness run JOB.json|- PLAN_ID",
                    "mcp --root DIR [--allow-render]",
                    "mcp-config --root DIR [--allow-render]",
                ]);
            }
            let flags = if backend == Backend::Auto {
                vec!["--brief", "--ffmpeg"]
            } else {
                vec!["--brief"]
            };
            let mut help = json!({"ok":true,"name":"RiffPaw","version":env!("CARGO_PKG_VERSION"),"schema_version":1,"commands":commands,"flags":flags,
               "example":{"input":"in.wav","output":"out.wav","goal":{"duration_ms":15000,"lock_prefix_ms":0}}});
            if backend == Backend::Auto {
                help["start_here"] = json!("Run riffpaw guide. For authorized edits use riffpaw --brief harness apply JOB.json to plan, render and verify in one call.");
            }
            Ok(help)
        }
        _ => fail("usage", "Run --help for supported commands and arguments"),
    }?;
    Ok(if brief { compact(value) } else { value })
}

fn compact(mut value: Value) -> Value {
    if let Some(map) = value.as_object_mut() {
        if map.get("status").and_then(Value::as_str) == Some("planned") {
            if map.get("gain_db").and_then(Value::as_f64) == Some(0.) {
                map.remove("gain_db");
            }
            if let Some(auto) = map
                .get_mut("master")
                .and_then(|m| m.get_mut("auto_limit"))
                .and_then(Value::as_object_mut)
            {
                if let Some(original) = auto.remove("original") {
                    auto.insert("original_range_lu".into(), original["range_lu"].clone());
                }
            }
            if let Some(t) = map.get_mut("transcript").and_then(Value::as_object_mut) {
                t.remove("cues");
            }
        }
        if map.contains_key("analysis") {
            map.remove("pauses_ms");
            map.remove("media");
            map.remove("truncated");
        }
        if matches!(
            map.get("status").and_then(Value::as_str),
            Some("rendered" | "verified")
        ) {
            if let Some(t) = map.get_mut("transcript").and_then(Value::as_object_mut) {
                t.remove("cues");
            }
            let duration = map["actual"]["duration_ms"].clone();
            map.insert("duration_ms".into(), duration);
            if let Some(m) = map.remove("master") {
                if let Some(limit) = m["auto_limit"].get("limiter_dbfs") {
                    map.insert("auto_limiter_dbfs".into(), limit.clone());
                }
                map.insert("loudness".into(), m["after"].clone());
            }
            if let Some(stats) = map.remove("signal") {
                map.insert("clipped_samples".into(), stats["clipped_samples"].clone());
            }
            map.retain(|k, _| {
                matches!(
                    k.as_str(),
                    "ok" | "backend"
                        | "status"
                        | "output"
                        | "duration_ms"
                        | "loudness"
                        | "auto_limiter_dbfs"
                        | "speech_guard"
                        | "warnings"
                        | "transcript"
                        | "fit"
                        | "clipped_samples"
                        | "plan_id"
                        | "decision"
                        | "steps"
                        | "verified"
                )
            });
        }
    }
    value
}
pub fn run(backend: Backend) -> ExitCode {
    if backend == Backend::Auto
        && env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("mcp"))
    {
        return mcp::serve();
    }
    match execute(backend) {
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("{}", json!({"ok":false,"error":error}));
            ExitCode::FAILURE
        }
    }
}
