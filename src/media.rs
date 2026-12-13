use crate::plan::{Job, Pauses, Range};
use crate::{fail, Error, Result};
use serde::Serialize;
use serde_json::Value;
use std::{
    path::Path,
    process::{Command, Stdio},
};

#[derive(Serialize, Debug)]
pub struct Media {
    pub duration_ms: u64,
    pub audio: Option<String>,
    pub video: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<[u64; 2]>,
    #[serde(skip)]
    pub frame_ms: u64,
    #[serde(skip)]
    pub fps: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_ms: Option<u64>,
    #[serde(skip)]
    pub offset_ms: i64,
    #[serde(skip)]
    pcm: Option<(u64, u64)>,
}

pub(crate) fn run(cmd: &mut Command) -> Result<String> {
    let tool = cmd.get_program().to_string_lossy().into_owned();
    let out = cmd
        .output()
        .map_err(|e| Error::new("tool_unavailable", format!("{tool}: {e}")))?;
    if !out.status.success() {
        let reason: String = String::from_utf8_lossy(&out.stderr)
            .chars()
            .take(360)
            .collect();
        return fail("media_error", format!("{tool}: {reason}"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn input(tool: &str, path: &Path) -> Command {
    build_input(tool, path, None)
}

pub(crate) fn video_input(path: &Path, span: Range) -> Command {
    build_input("ffmpeg", path, Some(span))
}

fn build_input(tool: &str, path: &Path, span: Option<Range>) -> Command {
    let mut cmd = Command::new(tool);
    cmd.args([
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        "mov,matroska,webm,wav,mp3,flac,ogg,aiff,aac",
    ]);
    if tool == "ffmpeg" {
        cmd.args(["-nostdin", "-xerror"]);
    }
    if let Some([start, end]) = span {
        cmd.args([
            "-ss",
            &format!("{start}ms"),
            "-t",
            &format!("{}ms", end - start),
        ]);
    }
    cmd.arg("-i").arg(path);
    cmd
}

fn ms(value: &Value) -> Option<i64> {
    let t = value.as_str()?.parse::<f64>().ok()?;
    t.is_finite().then(|| (t * 1000.0).round() as i64)
}

pub fn inspect(path: &Path) -> Result<Media> {
    let fields = concat!(
        "format=duration:stream=codec_type,codec_name,sample_rate,channels,width,height,",
        "avg_frame_rate,duration,start_time:stream_disposition=attached_pic"
    );
    let raw = run(input("ffprobe", path).args(["-show_entries", fields, "-of", "json"]))?;
    let data: Value =
        serde_json::from_str(&raw).map_err(|e| Error::new("probe_error", e.to_string()))?;
    let streams = data["streams"]
        .as_array()
        .ok_or_else(|| Error::new("probe_error", "No streams".into()))?;
    let audio = streams.iter().find(|s| s["codec_type"] == "audio");
    let video = streams
        .iter()
        .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1);
    if audio.is_none() && video.is_none() {
        return fail("no_media", "No audio or video stream");
    }
    let codec = |s: &Value| s["codec_name"].as_str().unwrap_or("unknown").to_owned();
    let duration = |s: &Value| {
        ms(&s["duration"])
            .or_else(|| ms(&data["format"]["duration"]))
            .filter(|t| *t > 0)
            .map(|x| x as u64)
    };
    let audio_ms = audio.and_then(duration);
    let video_ms = video.and_then(duration);
    let duration_ms = video_ms
        .or(audio_ms)
        .ok_or_else(|| Error::new("unknown_duration", "Use a finite media file".into()))?;
    let fps = video
        .and_then(|s| s["avg_frame_rate"].as_str()?.split_once('/'))
        .and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?))
        .filter(|x| (1.0..=240.0).contains(x))
        .unwrap_or(25.0);
    let start = |s: &Value| ms(&s["start_time"]);
    let offset_ms = match (audio.and_then(start), video.and_then(start)) {
        (Some(a), Some(v)) => a.saturating_sub(v),
        _ => 0,
    };
    Ok(Media {
        duration_ms,
        audio: audio.map(codec),
        pcm: audio.and_then(|s| {
            Some((
                s["sample_rate"].as_str()?.parse().ok()?,
                s["channels"].as_u64()?,
            ))
        }),
        video: video.map(codec),
        size: video.map(|s| {
            [
                s["width"].as_u64().unwrap_or(0),
                s["height"].as_u64().unwrap_or(0),
            ]
        }),
        fps,
        frame_ms: (1000.0 / fps).ceil() as u64,
        audio_ms,
        video_ms,
        offset_ms,
    })
}

// atrim rounds timestamps independently. At 44.1 kHz truncating the
// duration instead can incorrectly reject a complete interval.
fn edge_frames([a, b]: Range, rate: u64) -> u64 {
    let frame = |ms: u64| (u128::from(ms) * u128::from(rate) + 500) / 1000;
    (frame(b) - frame(a)) as u64
}

// Check the original channels without mixing or seeking across codec priming.
// Fail closed on unsupported layouts, missing frames or decode errors.
pub fn quiet_edge(path: &Path, [a, b]: Range, info: &Media) -> bool {
    let Some((rate, channels)) = info.pcm else {
        return false;
    };
    if !(8000..=192000).contains(&rate) || !(1..=2).contains(&channels) || a >= b || b - a > 128 {
        return false;
    }
    let filter = format!("asetpts=PTS-STARTPTS,atrim=start={a}ms:end={b}ms");
    let Ok(out) = input("ffmpeg", path)
        .args(["-map", "0:a:0", "-af", &filter, "-f", "f32le", "pipe:1"])
        .stderr(Stdio::null())
        .output()
    else {
        return false;
    };
    let n = edge_frames([a, b], rate);
    if !out.status.success() || out.stdout.len() as u64 != n * channels * 4 {
        return false;
    }
    let mut power = [0.; 2];
    for (i, chunk) in out.stdout.as_chunks::<4>().0.iter().enumerate() {
        let s = f64::from(f32::from_le_bytes(*chunk));
        if !s.is_finite() || s.abs() > 0.0013 {
            return false;
        }
        power[i % channels as usize] += s * s;
    }
    power.iter().all(|p| *p <= 1e-8 * n as f64)
}

pub fn speech(path: &Path, duration: u64) -> Result<Vec<Range>> {
    let mut decoder = input("ffmpeg", path)
        .args([
            "-map", "0:a:0", "-ar", "16000", "-ac", "2", "-f", "s16le", "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| Error::new("tool_unavailable", format!("ffmpeg: {e}")))?;
    let pipe = decoder.stdout.take().expect("stdout was piped");
    let spans = riffpaw_audio::speech_from_pcm(pipe, duration);
    if spans.is_err() {
        let _ = decoder.kill();
    }
    let status = decoder.wait()?;
    let spans = spans.map_err(|e| Error::new("speech_error", e.to_string()))?;
    if !status.success() {
        return fail(
            "media_error",
            "FFmpeg could not decode audio for speech detection",
        );
    }
    Ok(spans)
}

pub fn detect(path: &Path, p: &Pauses, duration: u64) -> Result<Vec<Range>> {
    let filter = format!(
        "asetpts=PTS-STARTPTS,silencedetect=n={}dB:d={}ms,ametadata=mode=print:file=-",
        p.threshold_db, p.min_ms
    );
    let log =
        run(input("ffmpeg", path).args(["-map", "0:a:0", "-af", &filter, "-f", "null", "-"]))?;
    p.parse_pauses(&log, duration)
}

// A joint concat pads shorter audio to the next video frame at each join.
// Goal and guarded cuts follow source order. Select frames on the original clock
// and subtract only removed time, keeping frame rounding local to each join.
fn timed_video(cuts: &[Range], fps: f64) -> String {
    let mut keep = Vec::new();
    let mut skip = Vec::new();
    let mut previous = 0;
    for &[a, b] in cuts {
        // AVTB uses microseconds. Use integral bounds for half-open intervals.
        keep.push(format!("gte(pts,{a}000)*lt(pts,{b}000)"));
        if a > previous {
            skip.push(format!("gte(PTS,{a}000)*{}000", a - previous));
        }
        previous = b;
    }
    let shift = if skip.is_empty() {
        String::new()
    } else {
        format!(",setpts='PTS-({})'", skip.join("+"))
    };
    // Quantize the complete plan once. CFR output can otherwise append an
    // extra frame after multiple joins that fall between source frames.
    let ms: u64 = cuts.iter().map(|[a, b]| b - a).sum();
    let frames = (ms as f64 * fps / 1000.).round().max(1.) as u64;
    format!(
        "[0:V:0]settb=AVTB,setpts=PTS-STARTPTS,select='{}'{shift},fps={fps}:start_time=0,trim=end_frame={frames}[v];",
        keep.join("+")
    )
}

pub fn render(
    path: &Path,
    output: &Path,
    cuts: &[Range],
    video: bool,
    audio: bool,
    job: &Job,
    fps: f64,
) -> Result<()> {
    let gain = job.gain_db;
    let timed = video
        && (job.trim_edges || job.goal.is_some() || job.speech_guard || job.transcript.is_some());
    let mut graph = if timed {
        timed_video(cuts, fps)
    } else {
        String::new()
    };
    let mut labels = String::new();
    for (i, [a, b]) in cuts.iter().enumerate() {
        if video && !timed {
            graph.push_str(&format!(
                "[0:V:0]setpts=PTS-STARTPTS,trim=start={a}ms:end={b}ms,setpts=PTS-STARTPTS[v{i}];"
            ));
            labels.push_str(&format!("[v{i}]"));
        }
        if audio {
            graph.push_str(&format!("[0:a:0]asetpts=PTS-STARTPTS,atrim=start={a}ms:end={b}ms,asetpts=PTS-STARTPTS[a{i}];"));
            labels.push_str(&format!("[a{i}]"));
        }
    }
    graph.push_str(&format!(
        "{labels}concat=n={}:v={}:a={}",
        cuts.len(),
        (video && !timed) as u8,
        audio as u8
    ));
    let mut cmd = input("ffmpeg", path);
    if video && !timed {
        graph.push_str("[v]");
    }
    if audio {
        graph.push_str(&format!("[mix];[mix]volume={gain}dB[a]"));
    }
    cmd.args([
        "-filter_complex",
        &graph,
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
    ]);
    if video {
        cmd.args([
            "-map",
            "[v]",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-crf",
            "18",
            "-movflags",
            "+faststart",
            "-fps_mode",
            "cfr",
            "-r",
            &fps.to_string(),
        ]);
    }
    if audio {
        cmd.args(["-map", "[a]", "-c:a"]);
        if video {
            cmd.args(["aac", "-b:a", "192k"]);
        } else {
            cmd.arg("pcm_s16le");
        }
    }
    run(cmd.arg("-y").arg(output))?;
    Ok(())
}

pub fn verify(out: &Media, expected: u64, video: bool, audio: bool, tolerance: u64) -> Result<()> {
    if out.video.is_some() != video || out.audio.is_some() != audio {
        return fail(
            "verification_failed",
            "Output stream types differ from plan",
        );
    }
    for (kind, required, length) in [
        ("video", video, out.video_ms),
        ("audio", audio, out.audio_ms),
    ] {
        if required && !length.is_some_and(|ms| ms.abs_diff(expected) <= tolerance) {
            return fail(
                "verification_failed",
                format!("{kind} duration {length:?} ms outside {expected} ± {tolerance} ms"),
            );
        }
    }
    Ok(())
}

pub fn decode_check(path: &Path) -> Result<()> {
    run(input("ffmpeg", path).args(["-map", "0:V:0?", "-map", "0:a:0?", "-f", "null", "-"]))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edge_length_follows_atrim_at_fractional_sample_times() {
        assert_eq!(edge_frames([1001, 1088], 44100), 3837);
        assert_eq!(edge_frames([1006, 1088], 44100), 3616);
        assert_eq!(edge_frames([1004, 1088], 44100), 3705);
    }

    #[test]
    fn checks_each_stream_even_if_the_container_duration_matches() {
        let mut out = Media {
            pcm: None,
            duration_ms: 2000,
            video_ms: Some(2000),
            audio_ms: Some(1600),
            audio: Some("aac".into()),
            video: Some("h264".into()),
            size: None,
            frame_ms: 40,
            fps: 25.0,
            offset_ms: 0,
        };
        assert_eq!(
            verify(&out, 2000, true, true, 80).unwrap_err().code,
            "verification_failed"
        );
        out.audio_ms = Some(2000);
        assert!(verify(&out, 2000, true, true, 80).is_ok());
        out.audio = None;
        assert!(verify(&out, 2000, true, true, 80).is_err());
    }
}
