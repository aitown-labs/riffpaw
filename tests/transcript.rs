use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};
use tempfile::{tempdir, TempDir};

fn run(d: &Path, args: &[&str], ok: bool) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_riffpaw-audio"))
        .current_dir(d)
        .env("PATH", d.join("no-tools"))
        .args(args)
        .output()
        .unwrap();
    let r: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(ok, out.status.success(), "{r}");
    assert_eq!(r["ok"], ok, "{r}");
    r
}
fn input() -> TempDir {
    let d = tempdir().unwrap();
    let mut out = hound::WavWriter::create(
        d.path().join("in.wav"),
        hound::WavSpec {
            sample_rate: 8000,
            channels: 1,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for n in [1000_i16, 2000, 0, 3000] {
        for _ in 0..8000 {
            out.write_sample(n).unwrap();
        }
    }
    out.finalize().unwrap();
    d
}
fn cues() -> Value {
    json!([{"range_ms":[0,1000],"text":"你好"},{"range_ms":[1000,2000],"text":"你好"},{"range_ms":[3000,4000],"text":"再见"}])
}
fn job(d: &Path, spec: Value) {
    let mut task = json!({"input":"in.wav","output":"out.wav","schema_version":1});
    for (k, v) in spec.as_object().unwrap() {
        task[k] = v.clone();
    }
    fs::write(d.join("edit.json"), task.to_string()).unwrap();
}
fn err(d: &Path, code: &str) {
    assert_eq!(
        run(d, &["render", "edit.json"], false)["error"]["code"],
        code
    );
    assert!(!d.join("out.wav").exists());
}

#[test]
fn dedupe_and_fit_keep_source_indices_and_retime_captions() {
    let tmp = input();
    let d = tmp.path();
    job(
        d,
        json!({"goal":{"duration_ms":2500},"transcript":{"cues":cues(),"dedupe_adjacent":true,"protect":[3],"subtitles":"out.srt"}}),
    );
    let p = run(d, &["plan", "edit.json"], true);
    assert!(!d.join("out.srt").exists() && !d.join("out.wav").exists());
    assert_eq!(p["fit"]["minimum_ms"], 2240);
    assert_eq!(p["fit"]["maximum_ms"], 3000);
    assert_eq!(p["transcript"]["removed"], json!([2]));
    assert_eq!(
        p["transcript"]["cues"][1],
        json!({"source_index":3,"range_ms":[1500,2500],"text":"再见"})
    );
    let r = run(d, &["render", "edit.json"], true);
    assert_eq!(r["transcript"], p["transcript"]);
    assert_eq!(r["actual"]["frames"], 20000);
    let wav: Vec<_> = hound::WavReader::open(d.join("out.wav"))
        .unwrap()
        .into_samples::<i16>()
        .map(Result::unwrap)
        .collect();
    assert_eq!(&wav[..8000], vec![1000; 8000]);
    assert_eq!(&wav[8000..12000], vec![0; 4000]);
    assert_eq!(&wav[12000..], vec![3000; 8000]);
    let v = run(d, &["verify", "edit.json"], true);
    assert_eq!(v["status"], "verified");
    let side = fs::read_to_string(d.join("out.srt")).unwrap();
    assert_eq!(
        side,
        "1\n00:00:00,000 --> 00:00:01,000\n你好\n\n2\n00:00:01,500 --> 00:00:02,500\n再见\n\n"
    );
    fs::write(d.join("out.srt"), "modified").unwrap();
    assert_eq!(
        run(d, &["verify", "edit.json"], false)["error"]["code"],
        "subtitle_mismatch"
    );
    assert_eq!(fs::read_to_string(d.join("out.srt")).unwrap(), "modified");
}

#[test]
fn separate_caption_directory_and_aliased_inputs() {
    let tmp = input();
    let d = tmp.path();
    fs::create_dir(d.join("subs")).unwrap();
    fs::write(
        d.join("in.srt"),
        "1\n00:00:00,000 --> 00:00:01,000\nHello\n\n",
    )
    .unwrap();
    let spec = |sub: &str| json!({"transcript":{"srt":"in.srt","subtitles":sub}});
    job(d, spec("subs/out.srt"));
    run(d, &["render", "edit.json"], true);
    assert!(d.join("subs/out.srt").is_file());
    run(d, &["verify", "edit.json"], true);
    job(d, spec("./in.srt"));
    assert_eq!(
        run(d, &["verify", "edit.json"], false)["error"]["code"],
        "invalid_subtitles"
    );
    #[cfg(any(unix, windows))]
    {
        fs::hard_link(d.join("in.srt"), d.join("alias.srt")).unwrap();
        job(d, spec("alias.srt"));
        assert_eq!(
            run(d, &["verify", "edit.json"], false)["error"]["code"],
            "invalid_subtitles"
        );
        fs::hard_link(d.join("in.wav"), d.join("alias.wav")).unwrap();
        job(d, json!({"output":"alias.wav"}));
        assert_eq!(
            run(d, &["verify", "edit.json"], false)["error"]["code"],
            "missing_output"
        );
    }
}

#[test]
fn imports_bom_crlf_multiline_srt_and_respects_protection() {
    let tmp = input();
    let d = tmp.path();
    fs::write(d.join("中.srt"),"\u{feff}8\r\n00:00:00,100 --> 00:00:00,600\r\nHello\r\n你好\r\n\r\n9\r\n00:00:00,600 --> 00:00:01,000\r\nHello\r\n你好\r\n").unwrap();
    let c = run(d, &["cues", "中.srt"], true);
    assert_eq!(c["count"], 2);
    assert_eq!(c["cues"][0]["text"], "Hello\n你好");
    job(
        d,
        json!({"transcript":{"srt":"中.srt","keep_only":[2,1],"dedupe_adjacent":true,"protect":[2],"subtitles":"out.srt"}}),
    );
    let r = run(d, &["--brief", "render", "edit.json"], true);
    assert_eq!(r["duration_ms"], 900);
    assert_eq!(r["transcript"]["count"], 2);
    assert!(r["transcript"].get("cues").is_none());
    let result = run(d, &["cues", "out.srt"], true);
    assert_eq!(result["cues"][1]["range_ms"], json!([500, 900]));
}

#[test]
fn conflicting_and_malformed_requests_leave_no_output() {
    let tmp = input();
    let d = tmp.path();
    for (spec, code) in [
        (json!({"schema_version":2}), "unsupported_schema"),
        (
            json!({"transcript":{"cues":cues(),"drop":[1],"protect":[1]}}),
            "protected_cue",
        ),
        (
            json!({"transcript":{"cues":cues(),"keep_only":[2],"protect":[3]}}),
            "protected_cue",
        ),
        (
            json!({"transcript":{"cues":cues(),"drop":[0]}}),
            "invalid_transcript",
        ),
        (
            json!({"transcript":{"cues":cues(),"drop":[2,2]}}),
            "invalid_transcript",
        ),
        (
            json!({"transcript":{"cues":cues(),"drop":[1,2,3]}}),
            "empty_edit",
        ),
        (
            json!({"transcript":{"cues":cues(),"keep_only":[2]},"goal":{"duration_ms":1000,"lock_prefix_ms":1}}),
            "locked_prefix",
        ),
        (
            json!({"transcript":{"cues":cues(),"keep_only":[3],"drop":[2]}}),
            "conflicting_edits",
        ),
        (
            json!({"transcript":{"cues":cues()},"keep_ms":[[0,1000]]}),
            "conflicting_edits",
        ),
        (
            json!({"transcript":{"cues":[{"range_ms":[5,4001],"text":"late"}]}}),
            "invalid_transcript",
        ),
        (
            json!({"transcript":{"cues":[{"range_ms":[0,10],"text":"a"},{"range_ms":[9,15],"text":"b"}]}}),
            "invalid_transcript",
        ),
        (
            json!({"transcript":{"cues":[{"range_ms":[0,20],"text":"bad\n\ncue"}]}}),
            "invalid_transcript",
        ),
        (
            json!({"transcript":{"cues":cues(),"subtitles":"in.wav"}}),
            "invalid_subtitles",
        ),
    ] {
        job(d, spec);
        err(d, code);
    }
}

#[test]
fn rejects_bad_timestamps_and_preserves_existing_sidecar() {
    let tmp = input();
    let d = tmp.path();
    for time in ["00:01:60,000", "00:00:00.100", "01:02:03,0", "💬:00:00,000"] {
        fs::write(
            d.join("bad.srt"),
            format!("1\n{time} --> 00:10:00,000\ntext\n"),
        )
        .unwrap();
        assert_eq!(
            run(d, &["cues", "bad.srt"], false)["error"]["code"],
            "invalid_transcript"
        );
    }
    fs::write(d.join("out.srt"), "original").unwrap();
    job(
        d,
        json!({"transcript":{"cues":cues(),"subtitles":"out.srt"}}),
    );
    err(d, "output_exists");
    assert_eq!(fs::read_to_string(d.join("out.srt")).unwrap(), "original");
}

#[test]
fn detects_one_changed_sample_with_the_same_header_and_length() {
    let tmp = input();
    let d = tmp.path();
    job(
        d,
        json!({"gain_db":-3.0,"transcript":{"cues":cues(),"keep_only":[3,1]}}),
    );
    let p = run(d, &["render", "edit.json"], true);
    assert_eq!(p["keep_ms"], json!([[0, 1000], [3000, 4000]]));
    let v = run(d, &["verify", "edit.json"], true);
    assert!(v["verified"]
        .as_array()
        .unwrap()
        .contains(&json!("pcm_samples")));
    let mut damaged = fs::read(d.join("out.wav")).unwrap();
    *damaged.last_mut().unwrap() ^= 1;
    fs::write(d.join("out.wav"), &damaged).unwrap();
    assert_eq!(
        run(d, &["verify", "edit.json"], false)["error"]["code"],
        "sample_mismatch"
    );
    assert_eq!(fs::read(d.join("out.wav")).unwrap(), damaged);
}

#[test]
fn exposes_the_v1_contract() {
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    assert_eq!(
        run(d, &["--version"], true)["version"],
        env!("CARGO_PKG_VERSION")
    );
    let s = run(d, &["schema"], true);
    assert_eq!(s["schema"]["properties"]["schema_version"]["const"], 1);
    assert_eq!(s["schema"]["additionalProperties"], false);
}

#[test]
fn master_reverification_uses_processed_samples() {
    let tmp = input();
    let d = tmp.path();
    job(
        d,
        json!({"master":{"fade_in_ms":80,"fade_out_ms":40,"compressor":{"threshold_db":-27,"ratio":2}},"transcript":{"cues":cues(),"drop":[2]}}),
    );
    run(d, &["render", "edit.json"], true);
    let v = run(d, &["verify", "edit.json"], true);
    assert!(v["verified"]
        .as_array()
        .unwrap()
        .contains(&json!("pcm_samples")));
}

#[test]
fn timing_goal_cannot_remove_a_quiet_caption() {
    let tmp = input();
    let d = tmp.path();
    job(
        d,
        json!({"transcript":{"cues":[{"range_ms":[2000,3000],"text":"whisper"}]},"goal":{"duration_ms":3500}}),
    );
    let r = run(d, &["render", "edit.json"], false);
    assert_eq!(r["error"]["code"], "infeasible_duration");
    assert_eq!(r["error"]["details"]["nearest_ms"], 4000);
    assert!(!d.join("out.wav").exists());
}

#[test]
fn window_keeps_gaps_and_clips_only_overlapping_cues() {
    let tmp = input();
    let d = tmp.path();
    job(
        d,
        json!({"transcript":{"cues":cues(),"window_ms":[1200,3600],"subtitles":"part.srt"}}),
    );
    let p = run(d, &["plan", "edit.json"], true);
    assert_eq!(p["keep_ms"], json!([[1200, 3600]]));
    assert_eq!(p["transcript"]["clipped"], json!([2, 3]));
    assert_eq!(p["transcript"]["removed"], json!([1]));
    assert_eq!(p["transcript"]["cues"][1]["range_ms"], json!([1800, 2400]));
    assert!(!d.join("part.srt").exists());
    run(d, &["render", "edit.json"], true);
    assert_eq!(
        fs::read_to_string(d.join("part.srt")).unwrap(),
        "1\n00:00:00,000 --> 00:00:00,800\n你好\n\n2\n00:00:01,800 --> 00:00:02,400\n再见\n\n"
    );
    run(d, &["verify", "edit.json"], true);
    fs::write(d.join("part.srt"), "tampered").unwrap();
    run(d, &["verify", "edit.json"], false);
}

#[test]
fn window_respects_protection_boundaries_and_edit_exclusivity() {
    let tmp = input();
    let d = tmp.path();
    for (fields, code) in [
        (
            json!({"window_ms":[1000,3000],"protect":[1]}),
            "protected_cue",
        ),
        (
            json!({"window_ms":[500,2000],"protect":[1]}),
            "protected_cue",
        ),
        (json!({"window_ms":[2000,3000]}), "empty_edit"),
        (json!({"window_ms":[1000,1000]}), "invalid_transcript"),
        (json!({"window_ms":[0,4001]}), "invalid_transcript"),
        (
            json!({"window_ms":[0,2000],"drop":[1]}),
            "conflicting_edits",
        ),
        (
            json!({"window_ms":[0,2000],"dedupe_adjacent":true}),
            "conflicting_edits",
        ),
    ] {
        let mut spec = fields;
        spec["cues"] = cues();
        job(d, json!({"transcript":spec}));
        err(d, code);
    }
    let mut spec = json!({"transcript":{"window_ms":[1000,3000],"protect":[2],"cues":cues()}});
    job(d, spec.clone());
    let p = run(d, &["plan", "edit.json"], true);
    assert_eq!(p["transcript"]["removed"], json!([1, 3]));
    assert_eq!(p["transcript"]["clipped"], json!([]));
    spec["trim_edges"] = json!(true);
    job(d, spec);
    err(d, "conflicting_edits");
}
