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
    assert_eq!(tools.len(), 3);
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
