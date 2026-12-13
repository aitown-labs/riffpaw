use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdout, Command, Stdio},
};
use tempfile::{tempdir, TempDir};

const BIN: &str = env!("CARGO_BIN_EXE_riffpaw");
fn fixture() -> (TempDir, Value) {
    let dir = tempdir().unwrap();
    for file in ["riff.wav", "riff.srt", "edit.json"] {
        fs::copy(Path::new("docs/assets").join(file), dir.path().join(file)).unwrap();
    }
    (
        dir,
        serde_json::from_str(include_str!("../docs/assets/edit.json")).unwrap(),
    )
}
fn cli(d: &Path, args: &[&str], ok: bool) -> Value {
    let o = Command::new(BIN)
        .current_dir(d)
        .env("PATH", d.join("no-tools"))
        .args(args)
        .output()
        .unwrap();
    let result: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(o.status.success(), ok, "{result}");
    result
}
struct Client {
    child: Child,
    out: BufReader<ChildStdout>,
}
impl Client {
    fn connect(d: &Path, allow: bool) -> Self {
        let mut args = vec!["mcp-config", "--root", "."];
        if allow {
            args.push("--allow-render");
        }
        let cfg = cli(d, &args, true);
        let spec = &cfg["mcpServers"]["riffpaw"];
        let mut child = Command::new(spec["command"].as_str().unwrap())
            .args(
                spec["args"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|s| s.as_str().unwrap()),
            )
            .env("PATH", d.join("no-tools"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let mut c = Self { child, out };
        assert_eq!(c.request("tools/list", json!({}))["error"]["code"], -32002);
        let init=c.request("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}));
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        writeln!(
            c.child.stdin.as_mut().unwrap(),
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )
        .unwrap();
        c
    }
    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    fn request(&mut self, method: &str, params: Value) -> Value {
        writeln!(
            self.child.stdin.as_mut().unwrap(),
            "{}",
            json!({"jsonrpc":"2.0","id":"a","method":method,"params":params})
        )
        .unwrap();
        let value = self.receive();
        assert_eq!(value["id"], "a");
        value
    }
    fn call(&mut self, tool: &str, args: Value) -> Value {
        let v = self.request("tools/call", json!({"name":tool,"arguments":args}));
        let result = &v["result"];
        let data = &result["structuredContent"];
        assert_eq!(result["isError"], data["ok"] != true, "{v}");
        assert_eq!(
            serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap(),
            *data
        );
        data.clone()
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}

#[test]
fn demo_and_cli_plan_detect_changed_media_job_and_subtitles() {
    let (temp, mut job) = fixture();
    let d = temp.path();
    assert_eq!(cli(d, &["demo"], true)["frames"], 288000);
    let p = cli(d, &["harness", "plan", "edit.json"], true);
    let run = [
        "harness",
        "run",
        "edit.json",
        p["plan_id"].as_str().unwrap(),
    ];
    for name in ["riff.wav", "riff.srt"] {
        let file = d.join(name);
        let original = fs::read(&file).unwrap();
        let mut changed = original.clone();
        if name == "riff.wav" {
            changed[500] ^= 1;
        } else {
            *changed.last_mut().unwrap() = b' ';
        }
        fs::write(&file, changed).unwrap();
        assert_eq!(cli(d, &run, false)["error"]["code"], "stale_plan");
        fs::write(&file, original).unwrap();
    }
    job["output"] = json!("other.wav");
    fs::write(d.join("edit.json"), job.to_string()).unwrap();
    assert_eq!(cli(d, &run, false)["error"]["code"], "stale_plan");
    assert!(
        !d.join("cut.wav").exists() && !d.join("other.wav").exists() && !d.join("cut.srt").exists()
    );
}
#[test]
fn read_only_session_never_advertises_or_accepts_render() {
    let (temp, job) = fixture();
    let mut c = Client::connect(temp.path(), false);
    let list = c.request("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 10);
    assert!(tools.iter().all(|t| t["name"] != "riffpaw_run"));
    assert!(tools
        .iter()
        .all(|t| t["annotations"]["readOnlyHint"] == true));
    assert_eq!(
        c.call("riffpaw_inspect", json!({"input":"riff.wav"}))["media"]["duration_ms"],
        8000
    );
    assert_eq!(
        c.call("riffpaw_cues", json!({"input":"riff.srt"}))["count"],
        4
    );
    let p = c.call("riffpaw_plan", job);
    assert_eq!(p["render_enabled"], false);
    let bad = c.request(
        "tools/call",
        json!({"name":"riffpaw_run","arguments":{"plan_id":p["plan_id"]}}),
    );
    assert_eq!(bad["error"]["code"], -32602);
    assert!(!temp.path().join("cut.wav").exists());
}
#[test]
fn one_time_plan_produces_verified_audio_and_retimed_subtitles() {
    let (temp, job) = fixture();
    let d = temp.path();
    let mut c = Client::connect(d, true);
    let p = c.call("riffpaw_plan", job.clone());
    assert_eq!(p["expected_ms"], 6000);
    assert_eq!(p["transcript"]["removed"], json!([3]));
    assert_eq!(
        p["plan_id"],
        cli(d, &["harness", "plan", "edit.json"], true)["plan_id"]
    );
    assert_eq!(
        c.call("riffpaw_run", json!({"plan_id":"wrong"}))["error"]["code"],
        "stale_plan"
    );
    let run = json!({"plan_id":p["plan_id"]});
    let result = c.call("riffpaw_run", run.clone());
    assert_eq!(result["status"], "verified");
    assert_eq!(
        result["transcript"]["cues"][2]["range_ms"],
        json!([4000, 6000])
    );
    assert_eq!(
        fs::read(d.join("cut.wav")).unwrap(),
        include_bytes!("../docs/assets/after.wav").as_slice()
    );
    assert_eq!(c.call("riffpaw_run", run)["error"]["code"], "no_plan");
    assert_eq!(
        c.call("riffpaw_plan", job)["error"]["code"],
        "output_exists"
    );
}
#[test]
fn rejects_escapes_for_every_job_path_and_recovers_from_bad_protocol_lines() {
    let (temp, job) = fixture();
    let mut c = Client::connect(temp.path(), true);
    for name in [
        "../x.wav",
        "/etc/x.wav",
        r"C:\x.wav",
        r"..\x.wav",
        "NUL.wav",
        "COM1.wav",
        "lpt².srt",
        "riff.wav:stream",
        ".hidden",
    ] {
        assert_eq!(
            c.call("riffpaw_inspect", json!({"input":name}))["error"]["code"],
            "outside_workspace"
        );
    }
    for (path, value) in [
        ("/input", "../x.wav"),
        ("/output", "../x.wav"),
        ("/transcript/srt", "../x.srt"),
        ("/transcript/subtitles", "../x.srt"),
    ] {
        let mut bad = job.clone();
        *bad.pointer_mut(path).unwrap() = json!(value);
        assert_eq!(
            c.call("riffpaw_plan", bad)["error"]["code"],
            "outside_workspace"
        );
    }
    let mut mix = job;
    mix["master"] = json!({"tracks":[{"input":"../track.wav","gain_db":-3}]});
    assert_eq!(
        c.call("riffpaw_plan", mix)["error"]["code"],
        "outside_workspace"
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("riff.wav", temp.path().join("link.wav")).unwrap();
        assert_eq!(
            c.call("riffpaw_inspect", json!({"input":"link.wav"}))["error"]["code"],
            "outside_workspace"
        );
    }
    writeln!(c.child.stdin.as_mut().unwrap(), "bad json").unwrap();
    assert_eq!(c.receive()["error"]["code"], -32700);
    let stdin = c.child.stdin.as_mut().unwrap();
    stdin.write_all(&vec![b'x'; 8 * 1024 * 1024 + 2]).unwrap();
    writeln!(stdin).unwrap();
    assert_eq!(c.receive()["error"]["code"], -32600);
    assert_eq!(c.request("ping", json!({}))["result"], json!({}));
}

#[test]
fn lists_only_visible_supported_files_and_paginates_without_duplicates() {
    let (tmp, _) = fixture();
    let d = tmp.path();
    for name in [".private.mp4", "notes.txt", "测试.MOV"] {
        fs::write(d.join(name), []).unwrap();
    }
    fs::create_dir(d.join("folder.wav")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("riff.wav", d.join("alias.wav")).unwrap();
    let mut c = Client::connect(d, false);
    let first = c.call("riffpaw_list", json!({"limit":2}));
    assert_eq!(first["files"], json!(["riff.srt", "riff.wav"]));
    assert_eq!(first["next_after"], "riff.wav");
    let last = c.call("riffpaw_list", json!({"after":first["next_after"]}));
    assert_eq!(last["files"], json!(["测试.MOV"]));
    assert!(last["next_after"].is_null());
    for args in [
        json!({"limit":0}),
        json!({"limit":101}),
        json!({"dir":".."}),
    ] {
        assert_eq!(
            c.call("riffpaw_list", args)["error"]["code"],
            "invalid_arguments"
        );
    }
    for name in ["riffpaw_meter", "riffpaw_analyze", "riffpaw_speech"] {
        assert_eq!(c.call(name, json!({"input":"riff.wav"}))["ok"], true);
    }
    for name in [
        "riffpaw_meter",
        "riffpaw_analyze",
        "riffpaw_speech",
        "riffpaw_scenes",
        "riffpaw_preview",
    ] {
        assert_eq!(
            c.call(name, json!({"input":"../bad.wav"}))["error"]["code"],
            "outside_workspace"
        );
    }
    assert_eq!(
        c.call("riffpaw_preview", json!({"input":"riff.wav","frames":9}))["error"]["code"],
        "invalid_frames"
    );
}

#[test]
fn portable_tool_schema_is_simple_but_server_rejects_conflicting_jobs() {
    let (tmp, mut job) = fixture();
    let mut c = Client::connect(tmp.path(), true);
    let list = c.request("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 11);
    let all = tools
        .iter()
        .map(|v| v["inputSchema"].to_string())
        .collect::<String>();
    for key in [
        "$defs",
        "$ref",
        "allOf",
        "anyOf",
        "oneOf",
        "const",
        "not",
        "if",
        "then",
        "uniqueItems",
    ] {
        assert!(!all.contains(&format!("\"{key}\":")));
    }
    assert!(!all.contains("18446744073709551615"));
    let plan = tools.iter().find(|v| v["name"] == "riffpaw_plan").unwrap();
    assert_eq!(
        plan["inputSchema"]["properties"]["transcript"]["properties"]["drop"]["items"]["type"],
        "integer"
    );
    job["keep_ms"] = json!([[0, 500]]);
    assert_eq!(
        c.call("riffpaw_plan", job)["error"]["code"],
        "conflicting_edits"
    );
    assert_eq!(
        c.call("riffpaw_run", json!({"plan_id":"x"}))["error"]["code"],
        "no_plan"
    );
}

#[test]
fn brief_preserves_approved_id_and_verification_in_cli_and_mcp() {
    let (tmp, mut job) = fixture();
    let d = tmp.path();
    let mut client = Client::connect(d, true);
    let full = cli(d, &["harness", "plan", "edit.json"], true);
    let brief = cli(d, &["--brief", "harness", "plan", "edit.json"], true);
    assert_eq!(full["plan_id"], brief["plan_id"]);
    assert!(brief["transcript"].get("cues").is_none());
    assert_eq!(brief["transcript"]["removed"], json!([3]));
    job["brief"] = json!(true);
    let p = client.call("riffpaw_plan", job.clone());
    assert_eq!(p["plan_id"], full["plan_id"]);
    assert_eq!(p["keep_ms"], full["keep_ms"]);
    assert!(p["transcript"].get("cues").is_none());
    let result = client.call("riffpaw_run", json!({"plan_id":p["plan_id"],"brief":true}));
    assert_eq!(result["status"], "verified");
    assert_eq!(result["duration_ms"], 6000);
    assert_eq!(result["plan_id"], p["plan_id"]);
    assert!(result["verified"]
        .as_array()
        .unwrap()
        .contains(&json!("pcm_samples")));
    let mut reader = Client::connect(d, false);
    assert_eq!(
        reader.call("riffpaw_verify", job.clone())["status"],
        "verified"
    );
    fs::write(d.join("cut.srt"), "tampered").unwrap();
    assert_eq!(
        reader.call("riffpaw_verify", job.clone())["error"]["code"],
        "subtitle_mismatch"
    );
    job["output"] = json!("../oops.wav");
    assert_eq!(
        reader.call("riffpaw_verify", job)["error"]["code"],
        "outside_workspace"
    );
    let (other, _) = fixture();
    let p = cli(other.path(), &["harness", "plan", "edit.json"], true);
    let r = cli(
        other.path(),
        &[
            "--brief",
            "harness",
            "run",
            "edit.json",
            p["plan_id"].as_str().unwrap(),
        ],
        true,
    );
    assert_eq!(r["plan_id"], p["plan_id"]);
    assert_eq!(r["duration_ms"], 6000);
    assert!(r["transcript"].get("cues").is_none());
}

#[test]
fn compact_guide_and_srt_window_match_mcp_and_cli() {
    let (tmp, _) = fixture();
    let d = tmp.path();
    let guide = cli(d, &["guide"], true);
    assert!(guide.to_string().len() < 1400);
    assert_eq!(
        guide["jobs"]["cut_with_srt"]["transcript"]["window_ms"],
        json!([500, 8000])
    );
    let job = json!({"input":"riff.wav","output":"part.wav",
        "transcript":{"srt":"riff.srt","window_ms":[2500,6500],"subtitles":"part.srt"}});
    fs::write(d.join("job.json"), job.to_string()).unwrap();
    let p = cli(d, &["--brief", "harness", "plan", "job.json"], true);
    assert_eq!(p["transcript"]["clipped"], json!([2, 4]));
    let mut c = Client::connect(d, true);
    let plan = c.call("riffpaw_plan", job);
    assert_eq!(plan["plan_id"], p["plan_id"]);
    let r = c.call("riffpaw_run", json!({"brief":true,"plan_id":p["plan_id"]}));
    assert_eq!(r["duration_ms"], 4000);
    assert_eq!(r["transcript"]["count"], 3);
    assert_eq!(r["transcript"]["clipped"], json!([2, 4]));
    assert!(r["transcript"].get("cues").is_none());
    assert!(fs::read_to_string(d.join("part.srt"))
        .unwrap()
        .contains("00:00:03,500 --> 00:00:04,000"));
}

#[test]
fn authorized_apply_verifies_without_overwriting_or_mixing_edits() {
    let (tmp, _) = fixture();
    let d = tmp.path();
    let mut spec = json!({"input":"riff.wav","output":"part.wav","intent":{"kind":"montage","ranges_ms":[[0,1000],[3000,5000]]}});
    let save = |s: &Value| fs::write(d.join("job.json"), s.to_string()).unwrap();
    let args = ["--brief", "harness", "apply", "job.json"];
    for bad in [
        json!({"gain_db":1}),
        json!({"goal":{"duration_ms":1000}}),
        json!({"master":{}}),
        json!({"intent":{"kind":"excerpt","srt":"riff.srt","range_ms":[0,4000]}}),
        json!({"intent":{"kind":"podcast","hum_hz":50}}),
        json!({"intent":{"kind":"unknown"}}),
    ] {
        let mut invalid = spec.clone();
        invalid
            .as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        save(&invalid);
        cli(d, &args, false);
        assert!(!d.join("part.wav").exists());
    }
    save(&spec);
    let p = cli(d, &["harness", "plan", "job.json"], true);
    assert!(!d.join("part.wav").exists());
    let r = cli(d, &args, true);
    assert_eq!(r["steps"], json!(["plan", "render", "verify"]));
    assert_eq!(r["status"], "verified");
    assert_eq!(r["duration_ms"], 3000);
    assert_eq!(r["decision"], spec["intent"]);
    assert_eq!(p["plan_id"], r["plan_id"]);
    let original = fs::read(d.join("part.wav")).unwrap();
    assert_eq!(cli(d, &args, false)["error"]["code"], "output_exists");
    assert_eq!(original, fs::read(d.join("part.wav")).unwrap());
    spec["output"] = json!("other.wav");
    spec["intent"] = json!({"kind":"shorten","duration_ms":8000});
    save(&spec);
    let p = cli(d, &["harness", "plan", "job.json"], true);
    assert_eq!(p["decision"]["speech_guard"], true);
    assert!(p["speech_guard"]["protected_ms"].is_number());
}

#[test]
fn intent_captions_are_scoped_and_bound_to_the_mcp_plan() {
    let (tmp, _) = fixture();
    let d = tmp.path();
    let mut c = Client::connect(d, true);
    let spec = json!({"input":"riff.wav","output":"out.wav","intent":{"kind":"excerpt","srt":"riff.srt","subtitles":"out.srt","range_ms":[2500,6500]}});
    for field in ["srt", "subtitles"] {
        let mut bad = spec.clone();
        bad["intent"][field] = json!("../outside.srt");
        for tool in ["riffpaw_plan", "riffpaw_verify"] {
            assert_eq!(
                c.call(tool, bad.clone())["error"]["code"],
                "outside_workspace"
            );
        }
    }
    let p = c.call("riffpaw_plan", spec.clone());
    assert_eq!(p["transcript"]["clipped"], json!([2, 4]));
    assert!(!d.join("out.wav").exists());
    let path = d.join("riff.srt");
    fs::write(&path, format!("{}\n", fs::read_to_string(&path).unwrap())).unwrap();
    assert_eq!(
        c.call("riffpaw_run", json!({"plan_id":p["plan_id"]}))["error"]["code"],
        "stale_plan"
    );
    assert!(!d.join("out.srt").exists());
    let p = c.call("riffpaw_plan", spec);
    let r = c.call("riffpaw_run", json!({"brief":true,"plan_id":p["plan_id"]}));
    assert_eq!(r["duration_ms"], 4000);
    assert_eq!(r["decision"], p["decision"]);
}

#[test]
fn apply_stops_on_pause_warning_and_allows_explicit_review() {
    let (tmp, _) = fixture();
    let d = tmp.path();
    let mut wav = hound::WavWriter::create(
        d.join("pause.wav"),
        hound::WavSpec {
            channels: 1,
            sample_rate: 48000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for i in 0..144000 {
        wav.write_sample(if i < 72000 {
            0i16
        } else {
            ((i as f64 * 0.1).sin() * 4000.) as i16
        })
        .unwrap();
    }
    wav.finalize().unwrap();
    fs::write(d.join("job.json"),json!({"input":"pause.wav","output":"out.wav","intent":{"kind":"shorten","duration_ms":2900}}).to_string()).unwrap();
    let e = cli(d, &["harness", "apply", "job.json"], false);
    assert_eq!(e["error"]["code"], "review_required");
    assert!(!d.join("out.wav").exists());
    let p = cli(d, &["harness", "plan", "job.json"], true);
    assert_eq!(p["warnings"][0]["code"], "leading_pause");
    let r = cli(
        d,
        &["harness", "run", "job.json", p["plan_id"].as_str().unwrap()],
        true,
    );
    assert_eq!(r["status"], "verified");
}
