//! Shared preview and verified execution for the CLI and the local MCP server.
use super::{edit_job, fail, read_text, source, Analysis, Backend, Error, Job, Mode, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

pub struct Task {
    pub base: PathBuf,
    pub data: Value,
}

impl Task {
    pub fn load(arg: &str) -> Result<Self> {
        let (text, base) = if arg == "-" {
            (read_text(io::stdin().lock())?, env::current_dir()?)
        } else {
            let path = source(Path::new(arg))?;
            (
                read_text(File::open(&path)?)?,
                path.parent().unwrap().to_owned(),
            )
        };
        let data =
            serde_json::from_str(&text).map_err(|e| Error::new("invalid_json", e.to_string()))?;
        Ok(Self { base, data })
    }

    pub fn job(&self) -> Result<Job> {
        serde_json::from_value::<Job>(self.data.clone())
            .map_err(|e| Error::new("invalid_json", e.to_string()))?
            .expand()
    }

    // Hash the entire input set, including optional subtitles and mix tracks.
    // Keep memory bounded even for multi-gigabyte media.
    fn snapshot(&self, job: &Job) -> Result<Sha256> {
        let mut hash = Sha256::new();
        hash.update(b"riffpaw-plan-v1\0");
        hash.update(env!("CARGO_PKG_VERSION"));
        hash.update([0]);
        hash.update(self.base.as_os_str().as_encoded_bytes());
        hash.update([0]);
        hash.update(Sha256::digest(self.data.to_string()));
        let mut buf = vec![0; 128 * 1024];
        for input in inputs(job) {
            let mut file = File::open(source(&self.base.join(input))?)?;
            let mut digest = Sha256::new();
            loop {
                let n = file.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                digest.update(&buf[..n]);
            }
            hash.update(digest.finalize());
        }
        Ok(hash)
    }

    pub fn plan(&self) -> Result<Value> {
        self.plan_with(&mut Analysis::default())
    }

    fn plan_with(&self, analysis: &mut Analysis) -> Result<Value> {
        let job = self.job()?;
        let mut hash = self.snapshot(&job)?;
        let mut plan = edit_job(job, &self.base, Mode::Plan, Backend::Auto, analysis)?;
        hash.update(plan.to_string());
        plan["plan_id"] = json!(format!("{:x}", hash.finalize()));
        Ok(plan)
    }

    pub fn run(&self, id: &str) -> Result<Value> {
        self.execute(Some(id))
    }

    pub fn apply(&self) -> Result<Value> {
        self.execute(None)
    }

    fn execute(&self, expected: Option<&str>) -> Result<Value> {
        let mut analysis = Analysis::default();
        let plan = self.plan_with(&mut analysis)?;
        let id = plan["plan_id"].as_str().expect("plan_with sets plan_id");
        if expected.is_none() && plan["warnings"].as_array().is_some_and(|v| !v.is_empty()) {
            return Err(Error {
                code: "review_required",
                message:
                    "No export. Review warnings with harness plan before approving harness run."
                        .into(),
                details: Some(plan),
            });
        }
        if expected.is_some_and(|want| want != id) {
            return fail(
                "stale_plan",
                "Run plan again and review the changed job or sources",
            );
        }
        let rendered = edit_job(
            self.job()?,
            &self.base,
            Mode::Render,
            Backend::Auto,
            &mut analysis,
        )?;
        let mut verified = edit_job(
            self.job()?,
            &self.base,
            Mode::Verify,
            Backend::Auto,
            &mut analysis,
        )
        .map_err(|mut e| {
            e.message = format!(
                "Output written. Verification failed. Preserve it for review. {}",
                e.message
            );
            e
        })?;
        for field in [
            "keep_ms",
            "expected_ms",
            "transcript",
            "backend",
            "decision",
        ] {
            if rendered[field] != plan[field] || verified[field] != plan[field] {
                return fail(
                    "plan_changed",
                    "Outputs exist. Plan changed during execution. Inspect them before use",
                );
            }
        }
        verified["plan_id"] = json!(id);
        verified["steps"] = json!(["plan", "render", "verify"]);
        Ok(verified)
    }
}

pub fn inputs(job: &Job) -> impl Iterator<Item = &Path> {
    std::iter::once(Path::new(&job.input))
        .chain(
            job.transcript
                .iter()
                .filter_map(|t| t.srt.as_deref())
                .map(Path::new),
        )
        .chain(
            job.master
                .iter()
                .flat_map(|m| m.tracks.iter().map(|t| t.input.as_path())),
        )
}

pub fn demo() -> Result<Value> {
    let temp = tempfile::tempdir()?;
    let base = temp.path().to_owned();
    fs::write(
        base.join("riff.wav"),
        include_bytes!("../docs/assets/riff.wav"),
    )?;
    fs::write(
        base.join("riff.srt"),
        include_bytes!("../docs/assets/riff.srt"),
    )?;
    let task = Task {
        base,
        data: serde_json::from_str(include_str!("../docs/assets/edit.json"))
            .expect("bundled example"),
    };
    let plan = task.plan()?;
    let result = task.run(plan["plan_id"].as_str().unwrap())?;
    if result["actual"]["frames"] != 288000 || result["transcript"]["removed"] != json!([3]) {
        return fail("demo_failed", "Unexpected demo edit");
    }
    Ok(
        json!({"ok":true,"status":"verified","demo":true,"input_ms":8000,
        "output_ms":result["actual"]["duration_ms"],"removed":result["transcript"]["removed"],
        "frames":result["actual"]["frames"],"verified":result["verified"],"temporary":true}),
    )
}
