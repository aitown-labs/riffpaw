//! Exercise the standalone binary with no external programs on PATH.
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn audio(base: &Path, action: &str, arg: &str, success: bool) -> Value {
    let proc = Command::new(env!("CARGO_BIN_EXE_riffpaw-audio"))
        .current_dir(base)
        .env("PATH", base.join("no-ffmpeg"))
        .args([action, arg])
        .output()
        .unwrap();
    let result: Value = serde_json::from_slice(&proc.stdout).unwrap();
    assert_eq!(proc.status.success(), success, "{result}");
    assert_eq!(result["ok"], success);
    if success {
        assert_eq!(result["backend"], "rust");
    }
    result
}
fn job(base: &Path, fields: Value) {
    let mut spec = json!({"input":"in.wav","output":"out.wav"});
    for (k, v) in fields.as_object().unwrap() {
        spec[k] = v.clone();
    }
    fs::write(base.join("job.json"), spec.to_string()).unwrap();
}
fn write_wave(
    base: &Path,
    rate: u32,
    channels: u16,
    bits: u16,
    samples: impl IntoIterator<Item = i32>,
) {
    let mut out = hound::WavWriter::create(
        base.join("in.wav"),
        hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: bits,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for v in samples {
        out.write_sample(v).unwrap();
    }
    out.finalize().unwrap();
}
fn read_samples(base: &Path) -> Vec<i16> {
    hound::WavReader::open(base.join("out.wav"))
        .unwrap()
        .into_samples::<i16>()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn stereo_analysis_and_cuts_without_external_tools() {
    let dir = tempdir().unwrap();
    let d = dir.path();
    write_wave(
        d,
        8000,
        2,
        16,
        (0..32000).flat_map(|i| {
            if i < 8000 {
                [0, 16384]
            } else if i < 24000 {
                [0, 0]
            } else {
                [-16384, 0]
            }
        }),
    );
    let report = audio(d, "analyze", "in.wav", true);
    assert_eq!(report["analysis"]["peak_dbfs"], -6.02);
    assert_eq!(report["analysis"]["rms_dbfs"], -12.04);
    assert_eq!(report["pauses_ms"], json!([[1000, 3000]]));
    job(
        d,
        json!({"shorten_pauses":{"min_ms":800,"pad_ms":120,"threshold_db":-40}}),
    );
    let plan = audio(d, "plan", "job.json", true);
    assert_eq!(plan["keep_ms"], json!([[0, 1120], [2880, 4000]]));
    assert!(!d.join("out.wav").exists());
    let result = audio(d, "render", "job.json", true);
    assert_eq!(result["actual"]["frames"], 17920);
    let values = read_samples(d);
    assert_eq!(&values[..2], &[0, 16384]);
    assert_eq!(&values[values.len() - 2..], &[-16384, 0]);
    assert_eq!(
        audio(d, "render", "job.json", false)["error"]["code"],
        "output_exists"
    );
}

#[test]
fn silent_and_truncated_input_do_not_publish() {
    let dir = tempdir().unwrap();
    let d = dir.path();
    write_wave(d, 8000, 1, 16, vec![0; 8000]);
    let info = audio(d, "analyze", "in.wav", true);
    assert!(info["analysis"]["peak_dbfs"].is_null());
    assert_eq!(info["analysis"]["pause_ms"], 1000);
    job(
        d,
        json!({"shorten_pauses":{"min_ms":800,"pad_ms":120,"threshold_db":-40}}),
    );
    assert_eq!(
        audio(d, "render", "job.json", false)["error"]["code"],
        "all_silent"
    );
    fs::OpenOptions::new()
        .write(true)
        .open(d.join("in.wav"))
        .unwrap()
        .set_len(200)
        .unwrap();
    assert_eq!(
        audio(d, "render", "job.json", false)["error"]["code"],
        "unsupported_wav"
    );
    assert!(!d.join("out.wav").exists());
}

#[test]
fn seek_reorder_and_preserve_partial_ms_at_eof() {
    for bits in [16, 24, 32] {
        let dir = tempdir().unwrap();
        let d = dir.path();
        write_wave(
            d,
            44100,
            1,
            bits,
            (0..44117).map(|i| {
                if i < 22050 {
                    1234 << (bits - 16)
                } else {
                    -4321 << (bits - 16)
                }
            }),
        );
        job(d, json!({"keep_ms":[[500,1000],[0,500]]}));
        let result = audio(d, "render", "job.json", true);
        assert_eq!(result["expected_frames"], 44117);
        let values = read_samples(d);
        assert_eq!(values.len(), 44117);
        assert!(values[..22067].iter().all(|&v| v == -4321));
        assert!(values[22067..].iter().all(|&v| v == 1234));
    }
}

#[test]
fn floating_point_and_clipping() {
    for sample in [0.75f32, f32::NAN] {
        let dir = tempdir().unwrap();
        let d = dir.path();
        let mut file = hound::WavWriter::create(
            d.join("in.wav"),
            hound::WavSpec {
                channels: 1,
                sample_rate: 8000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for _ in 0..800 {
            file.write_sample(sample).unwrap();
        }
        file.finalize().unwrap();
        job(d, json!({"gain_db":6}));
        let result = audio(d, "render", "job.json", sample.is_finite());
        if sample.is_finite() {
            assert_eq!(result["signal"]["clipped_samples"], 800);
            assert_eq!(read_samples(d), vec![i16::MAX; 800]);
        } else {
            assert_eq!(result["error"]["code"], "wav_error");
            assert!(!d.join("out.wav").exists());
        }
    }
}

#[test]
fn pause_list_is_capped_but_count_is_complete() {
    let dir = tempdir().unwrap();
    let d = dir.path();
    write_wave(
        d,
        8000,
        1,
        16,
        (0..80000).map(|n| if n % 8000 < 7200 { 0 } else { 10000 }),
    );
    let report = audio(d, "analyze", "in.wav", true);
    assert_eq!(report["analysis"]["pause_count"], 10);
    assert_eq!(report["pauses_ms"].as_array().unwrap().len(), 8);
    assert_eq!(report["truncated"], true);
}

fn tone(n: i32) -> i32 {
    (8192.0 * (f64::from(n) * std::f64::consts::TAU / 48.0).sin()).round() as i32
}

#[test]
fn meter_detects_polarity_inverted_stereo_without_cancellation() {
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    write_wave(
        d,
        48000,
        2,
        16,
        (0..192000).flat_map(|i| [tone(i), -tone(i)]),
    );
    let data = audio(d, "meter", "in.wav", true);
    let l = &data["loudness"];
    assert!((l["true_peak_dbtp"].as_f64().unwrap() + 12.04).abs() < 0.1);
    assert!((l["integrated_lufs"].as_f64().unwrap() + 12.04).abs() < 0.2);
    assert!(l["range_lu"].as_f64().unwrap() < 0.2);
    assert!((data["spectrum"]["dominant_hz"].as_f64().unwrap() - 1000.).abs() < 12.);
    assert_eq!(data["spectrum"]["quiet_p10_dbfs"], -15);
}

#[test]
fn normalization_measures_the_edited_program_and_checks_the_actual_file() {
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    write_wave(
        d,
        48000,
        1,
        16,
        (0..144000).map(|i| if i < 48000 { tone(i) } else { tone(i) / 4 }),
    );
    job(
        d,
        json!({"keep_ms":[[1000,3000]],"master":{"target_lufs":-16,"ceiling_dbtp":-2,"fade_in_ms":50,"fade_out_ms":100}}),
    );
    let plan = audio(d, "plan", "job.json", true);
    assert!(plan["master"]["trim_db"].as_f64().unwrap() > 10.);
    assert!(!d.join("out.wav").exists());
    let result = audio(d, "render", "job.json", true);
    let check = audio(d, "meter", "out.wav", true);
    assert_eq!(check["loudness"], result["master"]["after"]);
    assert!((check["loudness"]["integrated_lufs"].as_f64().unwrap() + 16.).abs() <= 0.3);
    assert_eq!(result["signal"]["clipped_samples"], 0);
    let pcm = read_samples(d);
    assert_eq!(pcm.len(), 96000);
    assert_eq!(pcm[0], 0);
    assert_eq!(pcm[95999], 0);
}

#[test]
fn silent_short_impossible_and_invalid_jobs_do_not_publish() {
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    write_wave(d, 48000, 1, 16, vec![0; 48000]);
    let data = audio(d, "meter", "in.wav", true);
    assert!(data["loudness"]["integrated_lufs"].is_null());
    assert!(data["loudness"]["true_peak_dbtp"].is_null());
    assert!(data["spectrum"]["dominant_hz"].is_null());
    job(d, json!({"master":{"target_lufs":-16}}));
    assert_eq!(
        audio(d, "render", "job.json", false)["error"]["code"],
        "unmeasurable_loudness"
    );
    write_wave(d, 48000, 1, 16, (0..48000).map(tone));
    for (spec, code) in [
        (
            json!({"keep_ms":[[0,150]],"master":{"target_lufs":-16}}),
            "unmeasurable_loudness",
        ),
        (
            json!({"master":{"target_lufs":-5,"ceiling_dbtp":-10}}),
            "peak_conflict",
        ),
        (
            json!({"master":{"fade_in_ms":900,"fade_out_ms":400}}),
            "invalid_master",
        ),
        (
            json!({"master":{"eq":{"hz":24000,"q":1,"gain_db":1}}}),
            "invalid_master",
        ),
        (
            json!({"gain_db":-6,"master":{"target_lufs":-18}}),
            "conflicting_gain",
        ),
        (json!({"master":{"target_lufs":-100}}), "invalid_master"),
    ] {
        job(d, spec);
        assert_eq!(audio(d, "render", "job.json", false)["error"]["code"], code);
        assert!(!d.join("out.wav").exists());
    }
}

#[test]
fn layers_start_on_the_output_timeline_and_stop_at_eof() {
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    write_wave(d, 48000, 1, 16, vec![1000; 4800]);
    fs::rename(d.join("in.wav"), d.join("bed.wav")).unwrap();
    let spec = json!({"master":{"tracks":[{"input":"bed.wav","gain_db":0,"start_ms":250}]}});
    job(d, spec);
    write_wave(d, 44100, 1, 16, vec![0; 44100]);
    assert_eq!(
        audio(d, "render", "job.json", false)["error"]["code"],
        "invalid_master"
    );
    write_wave(d, 48000, 1, 16, vec![0; 48000]);
    audio(d, "render", "job.json", true);
    let data = read_samples(d);
    assert!(data[..12000].iter().all(|&v| v == 0));
    assert!(data[12000..16800].iter().all(|&v| v == 1000));
    assert!(data[16800..].iter().all(|&v| v == 0));
}

#[test]
fn eq_compressor_and_limiter_change_actual_sample_levels() {
    for (effect, low, high) in [
        (json!({"eq":{"hz":1000,"gain_db":6,"q":1}}), 16200, 16400),
        (
            json!({"compressor":{"threshold_db":-24,"ratio":4}}),
            2800,
            3100,
        ),
        (json!({"limiter_dbfs":-18}), 4100, 4140),
        (json!({"ceiling_dbtp":-12}), 8100, 8192),
    ] {
        let tmp = tempdir().unwrap();
        let d = tmp.path();
        write_wave(d, 48000, 1, 16, (0..48000).map(tone));
        job(d, json!({"master":effect}));
        audio(d, "render", "job.json", true);
        let pcm = read_samples(d);
        let peak = pcm[24000..].iter().map(|s| s.unsigned_abs()).max().unwrap();
        assert!((low..=high).contains(&peak), "{effect} => {peak}");
    }
}

#[test]
fn duration_goal_retries_without_overwriting_or_cutting_the_prefix() {
    let dir = tempdir().unwrap();
    let d = dir.path();
    write_wave(
        d,
        8000,
        1,
        16,
        (0..40000).map(|i| match i / 8000 {
            1 | 3 => 0,
            n => 2000 + n,
        }),
    );
    let mut fields = json!({"goal":{"duration_ms":3500,"lock_prefix_ms":2500}});
    job(d, fields.clone());
    for action in ["plan", "render"] {
        let err = audio(d, action, "job.json", false);
        assert_eq!(err["error"]["code"], "infeasible_duration");
        let fit = &err["error"]["details"];
        assert_eq!(fit["minimum_ms"], 4240);
        assert_eq!(fit["maximum_ms"], 5000);
        assert_eq!(fit["difference_ms"], 740);
        fields["goal"]["duration_ms"] = fit["nearest_ms"].clone();
        assert!(!d.join("out.wav").exists());
    }
    job(d, fields);
    let plan = audio(d, "plan", "job.json", true);
    assert_eq!(plan["keep_ms"], json!([[0, 3120], [3880, 5000]]));
    assert!(!d.join("out.wav").exists());
    let result = audio(d, "render", "job.json", true);
    assert_eq!(result["keep_ms"], plan["keep_ms"]);
    assert_eq!(result["actual"]["audio_ms"], 4240);
    let samples = read_samples(d);
    assert_eq!(samples.len(), 4240 * 8);
    assert!(samples[8000..16000].iter().all(|&s| s == 0));
    assert!(samples[16000..24000].iter().all(|&s| s == 2002));
}

#[test]
fn duration_goal_validates_conflicts_and_continuous_audio() {
    let dir = tempdir().unwrap();
    let d = dir.path();
    write_wave(d, 44100, 1, 16, vec![3000; 44100]);
    for (fields, code) in [
        (json!({"goal":{"duration_ms":0}}), "invalid_goal"),
        (
            json!({"goal":{"duration_ms":900,"lock_prefix_ms":1001}}),
            "invalid_goal",
        ),
        (
            json!({"goal":{"duration_ms":900,"max_speed":1.1}}),
            "invalid_json",
        ),
        (
            json!({"goal":{"duration_ms":900},"keep_ms":[[0,900]]}),
            "conflicting_edits",
        ),
        (
            json!({"goal":{"duration_ms":900},"shorten_pauses":{"min_ms":100,"pad_ms":55,"threshold_db":-40}}),
            "invalid_pauses",
        ),
        (json!({"goal":{"duration_ms":999}}), "infeasible_duration"),
        (json!({"goal":{"duration_ms":1001}}), "infeasible_duration"),
    ] {
        job(d, fields);
        assert_eq!(audio(d, "render", "job.json", false)["error"]["code"], code);
        assert!(!d.join("out.wav").exists());
    }
    job(
        d,
        json!({"goal":{"duration_ms":1000,"lock_prefix_ms":1000}}),
    );
    assert_eq!(
        audio(d, "render", "job.json", true)["actual"]["frames"],
        44100
    );
}

#[test]
fn protects_subthreshold_speech_in_opposite_phase_stereo() {
    let dir = tempdir().unwrap();
    let d = dir.path();
    // A quiet harmonic burst with a varying pitch. Its peak stays below
    // -40 dBFS and the two channels would cancel in a simple downmix.
    let signal: Vec<i32> = (0..48000)
        .flat_map(|i| {
            let s = if (16000..32000).contains(&i) {
                let f = std::f64::consts::TAU * f64::from(i - 16000) / 16000.;
                let phase = f * 132. + 0.6 * (f * 4.).sin() + 0.2 * (f * 3.).sin();
                let amp = 0.5 * (1. + (4. * f).cos());
                let v: f64 = (1..14)
                    .map(|n| {
                        let n = f64::from(n);
                        (n * phase).sin() * (-0.5 * ((n - 5.) / 1.6).powi(2)).exp()
                    })
                    .sum();
                (58. * v * amp).round() as i32
            } else {
                0
            };
            [s, -s]
        })
        .collect();
    write_wave(d, 16000, 2, 16, signal.iter().copied());
    let mut task = json!({"shorten_pauses":{"min_ms":500,"pad_ms":120,"threshold_db":-40}});
    job(d, task.clone());
    assert_eq!(
        audio(d, "plan", "job.json", false)["error"]["code"],
        "all_silent"
    );
    let detected = audio(d, "speech", "in.wav", true);
    assert!(detected["speech"]["protected_ms"].as_u64().unwrap() > 500);
    task["speech_guard"] = json!(true);
    task["goal"] = json!({"duration_ms":400});
    job(d, task.clone());
    let err = audio(d, "render", "job.json", false);
    assert_eq!(err["error"]["code"], "infeasible_duration");
    assert!(!d.join("out.wav").exists());
    task["goal"]["duration_ms"] = err["error"]["details"]["nearest_ms"].clone();
    job(d, task);
    let plan = audio(d, "plan", "job.json", true);
    let result = audio(d, "render", "job.json", true);
    assert_eq!(plan["keep_ms"], result["keep_ms"]);
    assert_eq!(result["speech_guard"], detected["speech"]);
    let mut expected = Vec::new();
    for range in plan["keep_ms"].as_array().unwrap() {
        let index = |n: usize| range[n].as_u64().unwrap() as usize * 32;
        expected.extend(signal[index(0)..index(1)].iter().map(|&s| s as i16));
    }
    assert!(expected.len() < signal.len());
    assert_eq!(read_samples(d), expected);
}

#[test]
fn speech_guard_is_opt_in_and_rejects_ambiguous_edits() {
    let dir = tempdir().unwrap();
    let d = dir.path();
    write_wave(d, 44100, 1, 16, vec![0; 44100]);
    let silent = audio(d, "speech", "in.wav", true);
    assert_eq!(silent["speech_ms"], json!([]));
    for fields in [
        json!({"speech_guard":true}),
        json!({"speech_guard":true,"keep_ms":[[0,300]]}),
    ] {
        job(d, fields);
        assert_eq!(
            audio(d, "render", "job.json", false)["error"]["code"],
            "conflicting_edits"
        );
    }
    job(d, json!({"speech_guard":true,"goal":{"duration_ms":500}}));
    assert_eq!(
        audio(d, "render", "job.json", false)["error"]["code"],
        "all_silent"
    );
    assert!(!d.join("out.wav").exists());
}

#[test]
fn peak_conflict_offers_only_a_replayable_measured_limiter() {
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    write_wave(
        d,
        48000,
        2,
        16,
        (0..96000).flat_map(|i| {
            let sample = if i == 24000 {
                32000
            } else {
                (1500. * (i as f64 * 0.1).sin()) as i32
            };
            [sample, sample / 2]
        }),
    );
    let mut spec = json!({"keep_ms":[[100,1900]],"master":{"fade_in_ms":100,"limiter_dbfs":-1,"target_lufs":-16,"ceiling_dbtp":-1.5}});
    job(d, spec.clone());
    let failure = audio(d, "plan", "job.json", false);
    assert_eq!(failure["error"]["code"], "peak_conflict");
    let details = &failure["error"]["details"];
    assert_eq!(details["search_status"], "verified_pcm16");
    assert!((1..=10).contains(&details["trials"].as_u64().unwrap()));
    assert!(!d.join("out.wav").exists());
    let patch = &details["suggested_patch"]["master"];
    assert_eq!(patch.as_object().unwrap().len(), 1);
    spec["master"]["limiter_dbfs"] = patch["limiter_dbfs"].clone();
    job(d, spec);
    audio(d, "plan", "job.json", true);
    let result = audio(d, "render", "job.json", true);
    assert_eq!(result["master"]["after"], details["predicted"]);
    audio(d, "verify", "job.json", true);
    fs::rename(d.join("out.wav"), d.join("checked.wav")).unwrap();
    job(d, json!({"master":{"target_lufs":-5,"ceiling_dbtp":-10}}));
    let rejected = audio(d, "plan", "job.json", false);
    let details = &rejected["error"]["details"];
    assert_eq!(details["search_status"], "no_verified_candidate");
    assert!(details.get("suggested_patch").is_none());
}

#[test]
fn automatic_limiting_is_explicit_and_reproducible() {
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    write_wave(
        d,
        48000,
        1,
        16,
        (0..48000).map(|i| {
            if i == 24000 {
                32000
            } else {
                (1200. * (i as f64 * 0.1).sin()) as i32
            }
        }),
    );
    for fields in [
        json!({"auto_limit":true}),
        json!({"auto_limit":true,"target_lufs":-16,"limiter_dbfs":-2}),
        json!({"hum_hz":51}),
    ] {
        job(d, json!({"master":fields}));
        assert_eq!(
            audio(d, "render", "job.json", false)["error"]["code"],
            "invalid_master"
        );
        assert!(!d.join("out.wav").exists());
    }
    job(
        d,
        json!({"master":{"auto_limit":true,"target_lufs":-5,"ceiling_dbtp":-12}}),
    );
    assert_eq!(
        audio(d, "render", "job.json", false)["error"]["code"],
        "peak_conflict"
    );
    assert!(!d.join("out.wav").exists());
    job(
        d,
        json!({"master":{"auto_limit":true,"target_lufs":-16,"ceiling_dbtp":-1.5}}),
    );
    let plan = audio(d, "plan", "job.json", true);
    let choice = &plan["master"]["auto_limit"];
    assert!(choice["limiter_dbfs"].as_f64().unwrap() < 0.);
    let r = audio(d, "render", "job.json", true);
    assert_eq!(r["master"]["after"], choice["predicted"]);
    let v = audio(d, "verify", "job.json", true);
    assert_eq!(v["master"]["auto_limit"], *choice);
}

#[test]
fn notch_rejects_mains_on_both_channels_and_preserves_the_other_tone() {
    for hz in [50., 60.] {
        let tmp = tempdir().unwrap();
        let d = tmp.path();
        let sine = |i: usize, f: f64| (std::f64::consts::TAU * f * i as f64 / 48000.).sin();
        write_wave(
            d,
            48000,
            2,
            16,
            (0..48000).flat_map(|i| {
                let x = (4000. * sine(i, hz) + 3000. * sine(i, 500.)) as i32;
                [x, -x]
            }),
        );
        job(
            d,
            json!({"master":{"hum_hz":hz as u16,"auto_limit":true,"target_lufs":-20}}),
        );
        let p = audio(d, "plan", "job.json", true);
        assert!(p["master"].get("auto_limit").is_none());
        audio(d, "render", "job.json", true);
        audio(d, "verify", "job.json", true);
        let samples = read_samples(d);
        for ch in [0, 1] {
            let projection = |f| {
                (24000..48000)
                    .map(|i| f64::from(samples[i * 2 + ch]) * sine(i, f))
                    .sum::<f64>()
                    .abs()
                    / 12000.
            };
            assert!(projection(500.) > 1500.);
            assert!(projection(hz) < 0.01 * projection(500.));
        }
    }
}

#[test]
fn hum_detection_uses_selected_range_and_preserves_opposite_channels() {
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    let tone =
        |i: i32, hz: f64| (4000. * (i as f64 * std::f64::consts::TAU * hz / 48000.).sin()) as i32;
    write_wave(
        d,
        48000,
        2,
        16,
        (0..192000).flat_map(|i| {
            let x = tone(i, if i < 96000 { 50. } else { 60. });
            [x, -x]
        }),
    );
    for (range, hz) in [([0, 2000], 50), ([2000, 4000], 60)] {
        job(d, json!({"intent":{"kind":"dehum","range_ms":range}}));
        let p = audio(d, "plan", "job.json", true);
        assert_eq!(p["decision"]["hum_hz"], hz);
        assert_eq!(p["decision"]["detected"], true);
    }
    job(d, json!({"intent":{"kind":"dehum"}}));
    for mode in 0..3 {
        if mode > 0 {
            write_wave(
                d,
                48000,
                1,
                16,
                (0..96000).map(|i| {
                    if mode == 1 {
                        0
                    } else {
                        tone(i, 50.) + tone(i, 60.)
                    }
                }),
            );
        }
        assert_eq!(
            audio(d, "render", "job.json", false)["error"]["code"],
            "ambiguous_hum"
        );
        assert!(!d.join("out.wav").exists());
    }
    job(d, json!({"intent":{"kind":"dehum","range_ms":[0,800]}}));
    assert_eq!(
        audio(d, "plan", "job.json", false)["error"]["code"],
        "ambiguous_hum"
    );
    job(
        d,
        json!({"intent":{"kind":"dehum","range_ms":[0,800],"hum_hz":60}}),
    );
    let r = audio(d, "render", "job.json", true);
    assert_eq!(r["decision"]["detected"], false);
    assert_eq!(
        r["decision"],
        audio(d, "verify", "job.json", true)["decision"]
    );
}

#[test]
fn podcast_preflight_keeps_original_peak_and_limits_only_when_needed() {
    for spike in [false, true] {
        let tmp = tempdir().unwrap();
        let d = tmp.path();
        write_wave(
            d,
            48000,
            1,
            16,
            (0..48000).map(|i| {
                if spike && i == 24000 {
                    32000
                } else {
                    (1200. * (i as f64 * 0.1).sin()) as i32
                }
            }),
        );
        job(d, json!({"intent":{"kind":"podcast"}}));
        let p = audio(d, "plan", "job.json", true);
        let decision = &p["decision"];
        assert_eq!(decision["target_lufs"], -16.);
        assert_eq!(decision["ceiling_dbtp"], -1.5);
        assert_eq!(decision["gain_only"]["peak_conflict"], spike);
        assert_eq!(
            decision["gain_only"]["predicted_dbtp"].as_f64().unwrap() > -1.5,
            spike
        );
        assert_eq!(decision["limiter_dbfs"].is_number(), spike);
        let r = audio(d, "render", "job.json", true);
        assert_eq!(r["decision"], *decision);
        assert_eq!(audio(d, "verify", "job.json", true)["decision"], *decision);
        assert!(r["master"]["after"]["true_peak_dbtp"].as_f64().unwrap() <= -1.5);
    }
}
