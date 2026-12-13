use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use tempfile::{tempdir, TempDir};

fn ffmpeg(dir: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("ffmpeg")
        .current_dir(dir)
        .args(["-nostdin", "-v", "error"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn invoke(dir: &Path, args: &[&str], body: Value, success: bool) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_riffpaw"))
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    if !body.is_null() {
        write!(child.stdin.take().unwrap(), "{body}").unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.success(), success, "{value}");
    assert_eq!(value["ok"], success);
    value
}

fn fixture() -> TempDir {
    let dir = tempdir().unwrap();
    ffmpeg(
        dir.path(),
        &[
            "-f",
            "lavfi",
            "-i",
            r"aevalsrc=if(between(t\,1\,3)\,0\,0.25*sin(880*PI*t)):d=4:s=48000",
            "tone file.wav",
        ],
    );
    dir
}

fn pauses() -> Value {
    json!({"min_ms":800,"pad_ms":120,"threshold_db":-40})
}

#[test]
fn sync_and_no_clobber() {
    let dir = fixture();
    let d = dir.path();
    ffmpeg(
        d,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=25:duration=4",
            "-i",
            "tone file.wav",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
            "demo.mp4",
        ],
    );
    let job = json!({"input":"demo.mp4","output":"out.mp4","shorten_pauses":pauses()});
    let plan = invoke(d, &["plan", "-"], job.clone(), true);
    assert_eq!(plan["keep_ms"], json!([[0, 1120], [2880, 4000]]));
    assert!(!d.join("out.mp4").exists());
    let result = invoke(d, &["render", "-"], job.clone(), true);
    assert_eq!(result["actual"]["video_ms"], 2240);
    assert_eq!(result["actual"]["audio_ms"], 2240);
    let before = fs::read(d.join("out.mp4")).unwrap();
    assert_eq!(
        invoke(d, &["render", "-"], job, false)["error"]["code"],
        "output_exists"
    );
    assert_eq!(before, fs::read(d.join("out.mp4")).unwrap());
    let wav = invoke(
        d,
        &["render", "-"],
        json!({"input":"demo.mp4","output":"extracted.wav","keep_ms":[[250,750]]}),
        true,
    );
    assert_eq!(wav["actual"]["audio_ms"], 500);
    assert!(wav["actual"]["video"].is_null());
}

#[test]
fn wav_order_gain_and_relative_paths() {
    let tmp = fixture();
    let d = tmp.path();
    let job = json!({"input":"tone file.wav","output":"clip.wav","keep_ms":[[1200,1700],[0,500]],"gain_db":-6});
    fs::write(d.join("job.json"), job.to_string()).unwrap();
    let result = invoke(
        d.parent().unwrap(),
        &["render", d.join("job.json").to_str().unwrap()],
        Value::Null,
        true,
    );
    assert_eq!(result["actual"]["audio_ms"], 1000);
    let pcm = ffmpeg(d, &["-i", "clip.wav", "-f", "s16le", "-"]);
    let peak = |buf: &[u8]| {
        buf.as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b).unsigned_abs())
            .max()
            .unwrap()
    };
    assert_eq!(pcm.len(), 96000);
    assert_eq!(peak(&pcm[..48000]), 0);
    assert!((4090..=4120).contains(&peak(&pcm[48000..])));
    let result = invoke(
        d,
        &["render", "-"],
        json!({"input":"tone file.wav","output":"cut.wav","shorten_pauses":pauses()}),
        true,
    );
    assert_eq!(result["actual"]["audio_ms"], 2240);
}

#[test]
fn malformed_edits_never_write() {
    let tmp = fixture();
    let d = tmp.path();
    for (field, value, code) in [
        ("keep_ms", json!([[0, 4001]]), "invalid_range"),
        ("gain_db", json!(100), "invalid_gain"),
        ("typo", json!(1), "invalid_json"),
        (
            "shorten_pauses",
            json!({"min_ms":100,"pad_ms":50,"threshold_db":-40}),
            "invalid_pauses",
        ),
        ("output", json!("tone file.wav"), "output_exists"),
    ] {
        let mut job = json!({"input":"tone file.wav","output":"clip.wav"});
        job[field] = value;
        assert_eq!(
            invoke(d, &["render", "-"], job, false)["error"]["code"],
            code
        );
        assert!(!d.join("clip.wav").exists());
    }
}

#[test]
fn video_without_audio() {
    let dir = tempdir().unwrap();
    let d = dir.path();
    ffmpeg(
        d,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=red:s=160x120:r=30:d=2",
            "-c:v",
            "libx264",
            "silent.mp4",
        ],
    );
    let info = invoke(d, &["inspect", "silent.mp4"], Value::Null, true);
    assert!(info["media"]["audio"].is_null());
    let goal = json!({"input":"silent.mp4","output":"slot.mp4","goal":{"duration_ms":1000}});
    assert_eq!(
        invoke(d, &["render", "-"], goal, false)["error"]["code"],
        "missing_audio"
    );
    assert!(!d.join("slot.mp4").exists());
    let result = invoke(
        d,
        &["render", "-"],
        json!({"input":"silent.mp4","output":"short.mp4","keep_ms":[[500,1500]]}),
        true,
    );
    assert_eq!(result["actual"]["video_ms"], 1000);
    let job = json!({"input":"silent.mp4","output":"out.mp4","shorten_pauses":pauses()});
    assert_eq!(
        invoke(d, &["render", "-"], job, false)["error"]["code"],
        "missing_audio"
    );
}

#[test]
fn compressed_audio_falls_back_to_ffmpeg() {
    let dir = fixture();
    let d = dir.path();
    ffmpeg(d, &["-i", "tone file.wav", "-c:a", "flac", "tone.flac"]);
    let info = invoke(d, &["inspect", "tone.flac"], Value::Null, true);
    assert_eq!(info["backend"], "ffmpeg");
    let result = invoke(
        d,
        &["render", "-"],
        json!({"input":"tone.flac","output":"cut.wav","shorten_pauses":pauses()}),
        true,
    );
    assert_eq!(result["backend"], "ffmpeg");
    assert_eq!(result["actual"]["audio_ms"], 2240);
    let check = invoke(d, &["inspect", "cut.wav"], Value::Null, true);
    assert_eq!(check["backend"], "rust");
    assert_eq!(check["media"]["frames"], 107520);
}

#[test]
fn mastered_wave_meets_target_in_ffmpeg_too() {
    let tmp = fixture();
    let d = tmp.path();
    let job = json!({
        "input":"tone file.wav","output":"master.wav",
        "master":{"target_lufs":-16,"ceiling_dbtp":-1.5,"fade_in_ms":50,"fade_out_ms":120}
    });
    let rejected = invoke(d, &["--ffmpeg", "render", "-"], job.clone(), false);
    assert_eq!(rejected["error"]["code"], "unsupported_master");
    assert!(!d.join("master.wav").exists());
    let result = invoke(d, &["--brief", "render", "-"], job, true);
    assert_eq!(result["clipped_samples"], 0);
    assert!(result.get("keep_ms").is_none());
    let meter = Command::new("ffmpeg")
        .current_dir(d)
        .args([
            "-nostdin",
            "-hide_banner",
            "-nostats",
            "-i",
            "master.wav",
            "-af",
            "ebur128=peak=true",
            "-f",
            "null",
            "-",
        ])
        .output()
        .unwrap();
    assert!(meter.status.success());
    let report = String::from_utf8(meter.stderr).unwrap();
    let summary = report.rsplit_once("Summary:").unwrap().1;
    let read = |key: &str| {
        summary
            .lines()
            .find_map(|s| s.trim().strip_prefix(key))
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse::<f64>()
            .unwrap()
    };
    assert!((read("I:") + 16.).abs() <= 0.3);
    assert!(read("Peak:") <= -1.5);
    assert!((result["loudness"]["true_peak_dbtp"].as_f64().unwrap() - read("Peak:")).abs() < 0.2);
}

fn shots() -> TempDir {
    let tmp = tempdir().unwrap();
    ffmpeg(
        tmp.path(),
        &[
            "-f",
            "lavfi",
            "-i",
            concat!(
                "color=c=red:s=320x180:r=25:d=1[r];",
                "color=c=blue:s=320x180:r=25:d=1[b];",
                "color=c=yellow:s=320x180:r=25:d=1[y];",
                "[r][b][y]concat=n=3:v=1:a=0"
            ),
            "-c:v",
            "libx264",
            "-r",
            "25",
            "three shots.mp4",
        ],
    );
    tmp
}

#[test]
fn detected_shots_are_reusable_edits_and_match_sheet_pixels() {
    let tmp = shots();
    let d = tmp.path();
    let info = invoke(d, &["scenes", "three shots.mp4"], Value::Null, true);
    assert_eq!(
        info["scenes_ms"],
        json!([[0, 1000], [1000, 2000], [2000, 3000]])
    );
    let sheet = invoke(
        d,
        &[
            "preview",
            "three shots.mp4",
            "contact sheet.jpg",
            "--scenes",
        ],
        Value::Null,
        true,
    );
    assert_eq!(sheet["scenes_ms"], info["scenes_ms"]);
    assert_eq!(sheet["size"], json!([992, 232]));
    assert_eq!(sheet["frames_ms"], json!([520, 1520, 2520]));
    let pixels = ffmpeg(
        d,
        &[
            "-i",
            "contact sheet.jpg",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ],
    );
    let rgb = |x: usize| {
        let at = (992 * 90 + x) * 3;
        &pixels[at..at + 3]
    };
    assert!(rgb(168)[0] > 230 && rgb(168)[2] < 16);
    assert!(rgb(496)[2] > 230 && rgb(496)[0] < 16);
    assert!(rgb(824)[0] > 230 && rgb(824)[1] > 230);
    let job =
        json!({"input":"three shots.mp4","output":"blue.mp4","keep_ms":[info["scenes_ms"][1]]});
    assert_eq!(
        invoke(d, &["render", "-"], job, true)["actual"]["video_ms"],
        1000
    );
}

#[test]
fn bounded_previews_use_source_time_and_never_overwrite() {
    let tmp = shots();
    let d = tmp.path();
    let report = invoke(
        d,
        &[
            "--brief",
            "preview",
            "three shots.mp4",
            "part.jpg",
            "--frames",
            "4",
            "--range-ms",
            "515",
            "2315",
        ],
        Value::Null,
        true,
    );
    assert_eq!(report["frames_ms"], json!([520, 1000, 1440, 1880]));
    assert!(report.get("size").is_none());
    let before = fs::read(d.join("part.jpg")).unwrap();
    let err = invoke(
        d,
        &["preview", "three shots.mp4", "part.jpg"],
        Value::Null,
        false,
    );
    assert_eq!(err["error"]["code"], "output_exists");
    assert_eq!(fs::read(d.join("part.jpg")).unwrap(), before);
    let first_last = invoke(
        d,
        &[
            "preview",
            "three shots.mp4",
            "sparse.jpeg",
            "--scenes",
            "--frames",
            "2",
        ],
        Value::Null,
        true,
    );
    assert_eq!(first_last["frames_ms"], json!([520, 2520]));
}

#[test]
fn invalid_previews_leave_no_artifacts() {
    let tmp = fixture();
    let d = tmp.path();
    for (suffix, code) in [
        (vec!["--frames", "25"], "invalid_frames"),
        (vec!["--frames", "0"], "invalid_frames"),
        (vec!["--range-ms", "1"], "usage"),
        (vec!["--frames", "4", "--frames", "8"], "usage"),
        (vec![], "missing_video"),
    ] {
        let mut args = vec!["preview", "tone file.wav", "absent.jpg"];
        args.extend(suffix);
        assert_eq!(invoke(d, &args, Value::Null, false)["error"]["code"], code);
    }
    assert_eq!(fs::read_dir(d).unwrap().count(), 1);
}

#[test]
fn low_rate_portrait_distinguishes_empty_and_single_frame_ranges() {
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    ffmpeg(
        d,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=180x320:r=1:d=3",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "vertical.mp4",
        ],
    );
    let sheet = invoke(
        d,
        &[
            "preview",
            "vertical.mp4",
            "one.jpg",
            "--scenes",
            "--range-ms",
            "0",
            "490",
        ],
        Value::Null,
        true,
    );
    assert_eq!(sheet["frames_ms"], json!([0]));
    for (start, end, code) in [
        ("100", "600", "no_frames"),
        ("100", "100", "invalid_range"),
        ("0", "3100", "invalid_range"),
    ] {
        for mut args in [
            vec!["scenes", "vertical.mp4"],
            vec!["preview", "vertical.mp4", "empty.jpg"],
        ] {
            args.extend(["--range-ms", start, end]);
            assert_eq!(invoke(d, &args, Value::Null, false)["error"]["code"], code);
        }
    }
    assert!(!d.join("empty.jpg").exists());
    let sparse = invoke(
        d,
        &["preview", "vertical.mp4", "all.jpg", "--frames", "8"],
        Value::Null,
        true,
    );
    assert_eq!(sparse["frames_ms"], json!([0, 1000, 2000]));
}

#[test]
fn duration_goal_fits_both_streams_and_rejects_a_locked_pause() {
    let dir = fixture();
    let d = dir.path();
    ffmpeg(
        d,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x90:rate=25:duration=4",
            "-i",
            "tone file.wav",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
            "talk.mp4",
        ],
    );
    let mut job = json!({"input":"talk.mp4","output":"slot.mp4","goal":{"duration_ms":3000,"lock_prefix_ms":2500},"shorten_pauses":pauses()});
    let err = invoke(d, &["--brief", "render", "-"], job.clone(), false);
    assert_eq!(err["error"]["code"], "infeasible_duration");
    assert_eq!(err["error"]["details"]["nearest_ms"], 3620);
    assert!(!d.join("slot.mp4").exists());
    job["goal"]["lock_prefix_ms"] = json!(800);
    let plan = invoke(d, &["plan", "-"], job.clone(), true);
    assert_eq!(plan["expected_ms"], 3000);
    assert_eq!(plan["keep_ms"], json!([[0, 1500], [2500, 4000]]));
    let result = invoke(d, &["render", "-"], job, true);
    assert_eq!(result["fit"], plan["fit"]);
    assert_eq!(result["actual"]["video_ms"], 3000);
    assert_eq!(result["actual"]["audio_ms"], 3000);
}

#[test]
fn speech_detection_streams_from_video_and_honors_brief() {
    let dir = fixture();
    let d = dir.path();
    ffmpeg(
        d,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x90:rate=25:duration=4",
            "-i",
            "tone file.wav",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
            "talk.mp4",
        ],
    );
    let full = invoke(d, &["speech", "talk.mp4"], Value::Null, true);
    let brief = invoke(d, &["--brief", "speech", "talk.mp4"], Value::Null, true);
    assert_eq!(full["speech"], brief["speech"]);
    assert!(brief.get("speech_ms").is_none());
    let job = json!({"input":"talk.mp4","output":"fit.mp4","speech_guard":true,"goal":{"duration_ms":3500}});
    let plan = invoke(d, &["plan", "-"], job.clone(), true);
    let render = invoke(d, &["--brief", "render", "-"], job, true);
    assert_eq!(plan["speech_guard"], full["speech"]);
    assert_eq!(render["speech_guard"], full["speech"]);
    assert!(render["duration_ms"].as_u64().unwrap().abs_diff(3500) <= 40);
}

#[test]
fn off_frame_joins_obey_the_total_video_budget() {
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    ffmpeg(
        d,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=blue:s=96x64:r=25:d=16.68",
            "-f",
            "lavfi",
            "-i",
            r"aevalsrc=if(between(t\,4.037\,5.130)+between(t\,10.426\,11.413)\,0\,0.1):d=16.68:s=48000",
            "-c:v",
            "libx264",
            "-c:a",
            "pcm_s16le",
            "joins.mov",
        ],
    );
    let job = json!({"input":"joins.mov","output":"joined.mp4","goal":{"duration_ms":15000},
        "shorten_pauses":{"threshold_db":-40,"min_ms":800,"pad_ms":100}});
    let result = invoke(d, &["render", "-"], job, true);
    assert_eq!(
        result["keep_ms"],
        json!([[0, 4137], [5030, 10526], [11313, 16680]])
    );
    assert_eq!(result["actual"]["audio_ms"], 15000);
    assert_eq!(result["actual"]["video_ms"], 15000);
}

#[test]
fn transcript_mp4_retimes_sidecar_and_verifies_audio_and_video() {
    let tmp = fixture();
    let d = tmp.path();
    ffmpeg(
        d,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x90:rate=25:duration=4",
            "-i",
            "tone file.wav",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
            "talk.mp4",
        ],
    );
    let job = json!({"input":"talk.mp4","output":"out.mp4","transcript":{
        "cues":[{"range_ms":[0,1000],"text":"first"},{"range_ms":[1000,3000],"text":"gap"},{"range_ms":[3000,4000],"text":"last"}],
        "drop":[2],"subtitles":"out.srt"}});
    let r = invoke(d, &["render", "-"], job.clone(), true);
    assert_eq!(r["actual"]["video_ms"], 2000);
    assert_eq!(r["actual"]["audio_ms"], 2000);
    assert_eq!(r["transcript"]["cues"][1]["range_ms"], json!([1000, 2000]));
    let checks = r["verified"].as_array().unwrap();
    assert!(checks.contains(&json!("dimensions")));
    assert!(!checks.contains(&json!("decode")));
    let sub = d.join("out.srt");
    let original = fs::read(&sub).unwrap();
    fs::write(&sub, "modified").unwrap();
    let mismatch = invoke(d, &["verify", "-"], job.clone(), false);
    assert_eq!(mismatch["error"]["code"], "subtitle_mismatch");
    fs::write(sub, original).unwrap();
    let check = invoke(d, &["verify", "-"], job.clone(), true);
    assert_eq!(check["status"], "verified");
    assert!(check["verified"]
        .as_array()
        .unwrap()
        .contains(&json!("decode")));
    let mut second = job.clone();
    second["output"] = json!("planned.mp4");
    second["transcript"]["subtitles"] = json!("planned.srt");
    let plan = invoke(d, &["harness", "plan", "-"], second.clone(), true);
    let run = invoke(
        d,
        &["harness", "run", "-", plan["plan_id"].as_str().unwrap()],
        second,
        true,
    );
    assert_eq!(run["status"], "verified");
    assert_eq!(run["actual"]["video_ms"], 2000);
    assert_eq!(run["actual"]["audio_ms"], 2000);
    assert_eq!(
        fs::read(d.join("planned.srt")).unwrap(),
        fs::read(d.join("out.srt")).unwrap()
    );
    fs::copy(d.join("talk.mp4"), d.join("out.mp4")).unwrap();
    let mismatch = invoke(d, &["verify", "-"], job, false);
    assert_eq!(mismatch["error"]["code"], "verification_failed");
}

#[test]
fn rejects_bad_stdin_with_structured_errors() {
    let d = tempdir().unwrap();
    for (bytes, code) in [
        (vec![0xff], "invalid_text"),
        (vec![b' '; 8 * 1024 * 1024 + 1], "input_too_large"),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_riffpaw"))
            .current_dir(d.path())
            .args(["plan", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&bytes).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(!out.status.success());
        let value: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(value["error"]["code"], code);
    }
}

#[test]
fn cue_previews_use_source_positions_and_reject_ambiguous_requests() {
    let tmp = shots();
    let d = tmp.path();
    fs::write(d.join("dialogue.srt"),"10\n00:00:00,000 --> 00:00:00,400\nOne\n\n20\n00:00:00,700 --> 00:00:01,000\nTwo\n\n30\n00:00:01,300 --> 00:00:01,800\nThree\n").unwrap();
    let sheet = invoke(
        d,
        &[
            "--brief",
            "preview",
            "three shots.mp4",
            "x.jpg",
            "--srt",
            "dialogue.srt",
            "--cues",
            "1,3",
        ],
        Value::Null,
        true,
    );
    assert_eq!(sheet["cue_ids"], json!([1, 3]));
    assert_eq!(sheet["frames_ms"], json!([200, 1560]));
    for flags in [
        vec!["--cues", "1,1"],
        vec!["--cues", "0"],
        vec!["--cues", "4"],
        vec!["--cues", "3,1"],
        vec!["--cues", "1", "--frames", "1"],
        vec!["--cues", "2", "--scenes"],
        vec![],
    ] {
        let mut args = vec![
            "preview",
            "three shots.mp4",
            "bad.jpg",
            "--srt",
            "dialogue.srt",
        ];
        args.extend(flags);
        invoke(d, &args, Value::Null, false);
        assert!(!d.join("bad.jpg").exists());
    }
}

#[test]
fn mcp_readonly_preview_returns_one_image_and_no_output_files() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let dir = tempdir().unwrap();
    let d = dir.path();
    ffmpeg(
        d,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=25:duration=2",
            "-c:v",
            "libx264",
            "take.mp4",
        ],
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_riffpaw"))
        .args(["mcp", "--root"])
        .arg(d)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    fs::write(d.join("dialogs.srt"),"10\n00:00:00,000 --> 00:00:00,400\nOne\n\n20\n00:00:00,700 --> 00:00:01,000\nTwo\n\n30\n00:00:01,300 --> 00:00:01,800\nThree\n").unwrap();
    let mut input = child.stdin.take().unwrap();
    for req in [
        json!({"id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}),
        json!({"id":2,"method":"tools/call","params":{"name":"riffpaw_preview","arguments":{"input":"take.mp4","frames":3,"range_ms":[200,1800]}}}),
        json!({"id":3,"method":"tools/call","params":{"name":"riffpaw_scenes","arguments":{"input":"take.mp4"}}}),
        json!({"id":4,"method":"tools/call","params":{"name":"riffpaw_preview","arguments":{"input":"take.mp4","srt":"dialogs.srt","cue_ids":[1,3]}}}),
        json!({"id":5,"method":"tools/call","params":{"name":"riffpaw_preview","arguments":{"input":"take.mp4","srt":"../dialogs.srt","cue_ids":[1]}}}),
        json!({"id":6,"method":"tools/call","params":{"name":"riffpaw_preview","arguments":{"input":"take.mp4","srt":"dialogs.srt","cue_ids":[1,2,3,4,5,6,7,8,9]}}}),
    ] {
        let mut req = req;
        req["jsonrpc"] = json!("2.0");
        writeln!(input, "{req}").unwrap();
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let responses: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    let r = &responses[1]["result"];
    assert_eq!(r["isError"], false, "{}", r["structuredContent"]["error"]);
    let meta = &r["structuredContent"];
    assert!(meta.get("output").is_none() && meta.get("jpeg").is_none());
    assert_eq!(meta["frames_ms"].as_array().unwrap().len(), 3);
    assert_eq!(r["content"][1]["mimeType"], "image/jpeg");
    let image = STANDARD
        .decode(r["content"][1]["data"].as_str().unwrap())
        .unwrap();
    assert!(image.starts_with(&[255, 216]) && image.ends_with(&[255, 217]));
    assert!(responses[2]["result"]["structuredContent"]["scenes_ms"].is_array());
    assert_eq!(
        responses[3]["result"]["structuredContent"]["cue_ids"],
        json!([1, 3])
    );
    assert_eq!(responses[4]["result"]["isError"], true);
    assert_eq!(responses[5]["result"]["isError"], true);
    assert_eq!(fs::read_dir(d).unwrap().count(), 2);
}
