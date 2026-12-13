//! Read-only scene detection and bounded, timestamped JPEG previews.
use crate::{fail, media, plan::Range, source, Error, Result};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

pub const USAGE: &str =
    "preview INPUT SHEET.jpg [--frames 1..24] [--range-ms START END] [--scenes] OR preview INPUT SHEET.jpg --srt FILE.srt --cues 1,3";
pub const SCENES: &str = "scenes INPUT [--range-ms START END]";
const MAX_SHOTS: usize = 128;

struct Options {
    frames: usize,
    span: Option<Range>,
    scenes: bool,
    srt: Option<String>,
    ids: Option<Vec<usize>>,
}

impl Options {
    fn parse(mut args: &[String], detect_only: bool) -> Result<Self> {
        let mut opt = Self {
            frames: 12,
            span: None,
            scenes: detect_only,
            ids: None,
            srt: None,
        };
        let mut explicit_frames = false;
        let usage = || Error::new("usage", if detect_only { SCENES } else { USAGE }.into());
        while let Some((flag, rest)) = args.split_first() {
            match flag.as_str() {
                "--srt" if !detect_only && opt.srt.is_none() => {
                    let (srt, tail) = rest.split_first().ok_or_else(usage)?;
                    if !Path::new(srt)
                        .extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case("srt"))
                    {
                        return fail("invalid_transcript", "Choose an .srt file");
                    }
                    opt.srt = Some(srt.clone());
                    args = tail;
                }
                "--cues" if !detect_only && opt.ids.is_none() => {
                    let (value, tail) = rest.split_first().ok_or_else(usage)?;
                    let ids = value
                        .split(',')
                        .take(25)
                        .map(str::parse::<usize>)
                        .collect::<std::result::Result<Vec<_>, _>>()
                        .map_err(|_| usage())?;
                    if ids.len() > 24 || ids[0] == 0 || ids.windows(2).any(|p| p[0] >= p[1]) {
                        return fail(
                            "invalid_cues",
                            "Choose 1 to 24 increasing one-based cue positions",
                        );
                    }
                    opt.ids = Some(ids);
                    args = tail;
                }
                "--frames" if !detect_only && !explicit_frames => {
                    let (value, tail) = rest.split_first().ok_or_else(usage)?;
                    opt.frames = value.parse().map_err(|_| usage())?;
                    if !(1..=24).contains(&opt.frames) {
                        return fail("invalid_frames", "Use 1 to 24 frames");
                    }
                    explicit_frames = true;
                    args = tail;
                }
                "--range-ms" if opt.span.is_none() => {
                    let [start, end, tail @ ..] = rest else {
                        return Err(usage());
                    };
                    opt.span = Some([
                        start.parse().map_err(|_| usage())?,
                        end.parse().map_err(|_| usage())?,
                    ]);
                    args = tail;
                }
                "--scenes" if !opt.scenes => {
                    opt.scenes = true;
                    args = rest;
                }
                _ => return Err(usage()),
            }
        }
        if opt.srt.is_some() || opt.ids.is_some() {
            if opt.srt.is_none()
                || opt.ids.is_none()
                || explicit_frames
                || opt.scenes
                || opt.span.is_some()
            {
                return Err(usage());
            }
            opt.frames = opt.ids.as_ref().unwrap().len();
        }
        Ok(opt)
    }
}

// The metadata filter prints integer PTS in the 1 ms time base set in the graph.
fn timestamps(log: &str, span: Range) -> Result<Vec<u64>> {
    let mut times = vec![];
    for line in log.lines().filter(|l| l.starts_with("frame:")) {
        let t = line
            .split_once("pts:")
            .and_then(|(_, s)| s.split_whitespace().next())
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or_else(|| Error::new("bad_timestamps", "Missing frame PTS".into()))?;
        if !(span[0]..span[1]).contains(&t) || times.last().is_some_and(|&prev| t <= prev) {
            return fail(
                "bad_timestamps",
                "Non-increasing or out-of-range video timestamps",
            );
        }
        times.push(t);
    }
    Ok(times)
}

fn timeline([start, end]: Range) -> String {
    format!("settb=1/1000,setpts=PTS+{start},trim=start_pts={start}:end_pts={end}")
}

fn detect(path: &Path, span: Range) -> Result<Vec<Range>> {
    // Keep the first decoded frame as a sentinel. A span with no frames
    // must not be mistaken for a scene with no transitions.
    let filter = format!(
        concat!(
            "{},scale=192:108,format=yuv420p,scdet=threshold=8,",
            "metadata=mode=add:key=lavfi.scd.time:value=0:enable='eq(n,0)',",
            "metadata=mode=select:key=lavfi.scd.time,",
            "metadata=mode=print:key=lavfi.scd.time:file=-"
        ),
        timeline(span)
    );
    let log = media::run(media::video_input(path, span).args([
        "-map",
        "0:V:0",
        "-vf",
        &filter,
        "-frames:v",
        "129",
        "-fps_mode",
        "passthrough",
        "-f",
        "null",
        "-",
    ]))?;
    let mut bounds = timestamps(&log, span)?;
    if bounds.is_empty() {
        return fail("no_frames", "No frame in this interval. Widen --range-ms");
    }
    bounds[0] = span[0];
    if bounds.len() > MAX_SHOTS {
        return fail(
            "too_many_scenes",
            "More than 128 segments. Narrow --range-ms or omit --scenes",
        );
    }
    bounds.push(span[1]);
    Ok(bounds.windows(2).map(|s| [s[0], s[1]]).collect())
}

// For scene previews take one frame near each selected midpoint. Several targets
// crossed by one sparse frame produce just one tile and one actual timestamp.
fn selector(span: Range, frames: usize, shots: Option<&[Range]>, frame_ms: u64) -> (String, usize) {
    let [start, end] = span;
    let Some(shots) = shots else {
        let width = end - start;
        let expr=format!("isnan(prev_selected_pts)+gt(floor((pts-{start})*{frames}/{width}),floor((prev_selected_pts-{start})*{frames}/{width}))");
        return (expr, frames);
    };
    let count = frames.min(shots.len());
    let targets = (0..count)
        .map(|n| {
            let i = if count == 1 {
                shots.len() / 2
            } else {
                n * (shots.len() - 1) / (count - 1)
            };
            let [a, b] = shots[i];
            // A single-frame shot needs its opening frame, not the next scene.
            let mid = if b - a <= frame_ms * 2 {
                a
            } else {
                a + (b - a) / 2
            };
            format!(
                "gte(pts,{mid})*lt(pts,{b})*(isnan(prev_selected_pts)+lt(prev_selected_pts,{mid}))"
            )
        })
        .collect::<Vec<_>>();
    (targets.join("+"), count)
}

fn verify_jpeg(path: &Path, w: usize, h: usize) -> Result<()> {
    if fs::metadata(path)?.len() == 0 {
        return fail("no_frames", "No frame in this interval. Widen --range-ms");
    }
    let raw = media::run(
        Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-protocol_whitelist",
                "file",
                "-f",
                "jpeg_pipe",
                "-show_entries",
                "stream=codec_name,width,height",
                "-of",
                "json",
                "-i",
            ])
            .arg(path),
    )?;
    let data: Value =
        serde_json::from_str(&raw).map_err(|e| Error::new("probe_error", e.to_string()))?;
    let stream = &data["streams"][0];
    if stream["codec_name"] != "mjpeg" || stream["width"] != w || stream["height"] != h {
        return fail(
            "verification_failed",
            "Preview format or dimensions do not match the plan",
        );
    }
    Ok(())
}

pub fn execute(cmd: &str, args: &[String], brief: bool) -> Result<Value> {
    let detect_only = cmd == "scenes";
    let fixed = if detect_only { 1 } else { 2 };
    if args.len() < fixed {
        return fail("usage", if detect_only { SCENES } else { USAGE });
    }
    let opt = Options::parse(&args[fixed..], detect_only)?;
    let path = source(Path::new(&args[0]))?;
    let dest = if detect_only {
        None
    } else {
        let p = std::env::current_dir()?.join(&args[1]);
        if !p
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("jpg") || x.eq_ignore_ascii_case("jpeg"))
        {
            return fail("unsupported_output", "Use a .jpg or .jpeg preview path");
        }
        if p.symlink_metadata().is_ok() {
            return fail("output_exists", "Choose a new preview path");
        }
        if !p.parent().is_some_and(Path::is_dir) {
            return fail("missing_directory", "Create the output directory first");
        }
        Some(p)
    };
    let info = media::inspect(&path)?;
    if info.video.is_none() {
        return fail(
            "missing_video",
            "Choose a video source for preview or scenes",
        );
    }
    let targets = if let (Some(srt), Some(ids)) = (&opt.srt, &opt.ids) {
        let cues = crate::transcript::read_srt(Path::new(srt))?;
        let mut ranges = vec![];
        for id in ids {
            let Some(cue) = cues
                .get(id - 1)
                .filter(|c| c.range_ms[1] <= info.duration_ms)
            else {
                return fail(
                    "invalid_cues",
                    format!("Cue {id} is missing or outside the video"),
                );
            };
            ranges.push(cue.range_ms);
        }
        Some(ranges)
    } else {
        None
    };
    let span = targets
        .as_ref()
        .map(|t| [t[0][0], t.last().unwrap()[1]])
        .or(opt.span)
        .unwrap_or([0, info.duration_ms]);
    if span[0] >= span[1] || span[1] > info.duration_ms {
        return fail(
            "invalid_range",
            format!("Choose START < END within 0..{} ms", info.duration_ms),
        );
    }
    let shots = opt.scenes.then(|| detect(&path, span)).transpose()?;
    let Some(dest) = dest else {
        return Ok(json!({"ok":true,"range_ms":span,"scenes_ms":shots}));
    };
    let available = (((span[1] - span[0]) as f64 * info.fps / 1000.).ceil() as usize).max(1);
    let budget = if shots.is_some() || targets.is_some() {
        opt.frames
    } else {
        opt.frames.min(available)
    };
    let (expr, count) = selector(
        span,
        budget,
        targets.as_deref().or(shots.as_deref()),
        info.frame_ms,
    );
    let cols = match count {
        1..=3 => count,
        4 => 2,
        5..=6 => 3,
        7..=16 => 4,
        17..=20 => 5,
        _ => 6,
    };
    let rows = count.div_ceil(cols);
    let filter=format!(concat!(
        "{},select='{}',metadata=mode=add:key=riffpaw.sample:value=1,metadata=mode=print:key=riffpaw.sample:file=-,",
        "scale=w='if(gt(dar,320/180),320,max(2,trunc(180*dar/2)*2))':h='if(gt(dar,320/180),max(2,trunc(320/dar/2)*2),180)',",
        "setsar=1,pad=320:216:(ow-iw)/2:(180-ih)/2:color=0x142032,",
        r"drawtext=text='%{{eif\:n+1\:d\:2}}':x=12:y=190:fontsize=15:fontcolor=0x54e8c6,",
        r"drawtext=text='%{{pts\:hms}}':x=50:y=190:fontsize=15:fontcolor=white,",
        "tile={}x{}:nb_frames={}:padding=8:margin=8:color=0x08101c"),
        timeline(span),expr,cols,rows,count);
    let tmp = tempfile::Builder::new()
        .suffix(".jpg")
        .tempfile_in(dest.parent().unwrap())?;
    let log = media::run(
        media::video_input(&path, span)
            .args([
                "-map",
                "0:V:0",
                "-vf",
                &filter,
                "-frames:v",
                "1",
                "-pix_fmt",
                "yuvj420p",
                "-q:v",
                "2",
                "-f",
                "image2",
                "-update",
                "1",
                "-y",
            ])
            .arg(tmp.path()),
    )?;
    let times = timestamps(&log, span)?;
    if times.is_empty() {
        return fail("no_frames", "No frame in this interval. Widen --range-ms");
    }
    if let Some(ranges) = &targets {
        if times.len() != count || ranges.iter().zip(&times).any(|([a, b], t)| t < a || t >= b) {
            return fail(
                "no_frames",
                "One or more cues have no matching video frame. Review their timings.",
            );
        }
    }
    if times.len() > count {
        return fail("verification_failed", "Too many timestamps for the preview");
    }
    let (w, h) = (cols * 328 + 8, rows * 224 + 8);
    verify_jpeg(tmp.path(), w, h)?;
    tmp.persist_noclobber(dest)
        .map_err(|e| Error::new("publish_failed", e.error.to_string()))?;
    let mut report = json!({"ok":true,"output":args[1],"frames_ms":times,"columns":cols});
    if let Some(ids) = &opt.ids {
        report["cue_ids"] = json!(ids);
    }
    if !brief {
        report["size"] = json!([w, h]);
        report["range_ms"] = json!(span);
        report["sampling"] = json!(if targets.is_some() {
            "cue_midpoints"
        } else if opt.scenes {
            "scene_midpoints"
        } else {
            "uniform"
        });
        if let Some(shots) = shots {
            report["scenes_ms"] = json!(shots);
        }
    }
    Ok(report)
}
