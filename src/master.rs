use crate::{fail, source, wav_error, Error, Result};
use riffpaw_audio::{Loudness, Master, Wav};
use serde_json::{json, Value};
use std::path::Path;

pub fn meter(path: &Path, brief: bool) -> Result<Value> {
    let mut wav = Wav::open(path).map_err(wav_error)?;
    let loudness = wav.loudness().map_err(wav_error)?;
    let mut result = json!({"ok":true,"backend":"rust","loudness":loudness});
    if !brief {
        result["spectrum"] = json!(wav.spectrum().map_err(wav_error)?);
        result["media"] = super::wav_info(&wav);
    }
    Ok(result)
}

pub fn resolve_paths(master: &mut Master, base: &Path) -> Result<()> {
    if master.auto_limit && (master.target_lufs.is_none() || master.limiter_dbfs.is_some()) {
        return fail(
            "invalid_master",
            "auto_limit needs target_lufs and cannot override limiter_dbfs",
        );
    }
    if master.tracks.len() > 8 {
        return fail("invalid_master", "Use at most eight additional tracks");
    }
    for track in &mut master.tracks {
        track.input = source(&base.join(&track.input))?;
    }
    Ok(())
}

pub fn plan(
    wav: &mut Wav,
    cuts: &[[u64; 2]],
    master: &mut Master,
    report: &mut Value,
    suggest: bool,
) -> Result<f64> {
    let before = wav
        .measure_edit(cuts, master)
        .map_err(|e| Error::new("invalid_master", e.to_string()))?;
    let ceiling = master.ceiling_dbtp.unwrap_or(-1.);
    let headroom = before.true_peak_dbtp.map(|p| ceiling - p - 0.02);
    let gain = if let Some(target) = master.target_lufs {
        let Some(lufs) = before.integrated_lufs else {
            return fail(
                "unmeasurable_loudness",
                "Use longer audible material or omit target_lufs",
            );
        };
        let desired = target - lufs;
        if let Some(decision) = report.get_mut("decision") {
            decision["gain_only"] = json!({"input_lufs":lufs,"input_dbtp":before.true_peak_dbtp,
                "gain_db":(desired*100.).round()/100.,"predicted_dbtp":before.true_peak_dbtp.map(|p|((p+desired)*100.).round()/100.),
                "peak_conflict":headroom.is_some_and(|max|desired>max+0.02)});
        }
        if let Some(max_gain) = headroom {
            if desired > max_gain + 0.02 {
                let safe = ((lufs + max_gain) * 10.).floor() / 10.;
                let fallback = (-40.0..=-5.).contains(&safe).then_some(safe);
                let mut details = json!({"before_trim":before, "target_lufs":target,
                    "ceiling_dbtp":ceiling, "required_gain_db":(desired*100.).round()/100.,
                    "peak_excess_db":((desired-max_gain-0.02)*100.).round()/100., "safe_target_lufs":fallback,
                    "trials":0, "search_status":"plan_required"});
                if suggest || master.auto_limit {
                    match search_limiter(wav, cuts, master, desired, &mut details) {
                        Ok(choice) if master.auto_limit => {
                            master.limiter_dbfs = Some(choice.limit);
                            if let Some(decision) = report.get_mut("decision") {
                                decision["limiter_dbfs"] = json!(choice.limit);
                            }
                            report["master"] = json!({"before_trim":choice.mix,"trim_db":(choice.gain*100.).round()/100.,
                                "target_lufs":target,"ceiling_dbtp":ceiling,
                                "auto_limit":{"limiter_dbfs":choice.limit,"trials":details["trials"],
                                "predicted":choice.pcm,"original":before}});
                            return Ok(choice.gain);
                        }
                        Ok(choice) => {
                            details["search_status"] = json!("verified_pcm16");
                            details["predicted"] = json!(choice.pcm);
                            details["suggested_patch"] =
                                json!({"master":{"limiter_dbfs":choice.limit}});
                        }
                        Err(status) => details["search_status"] = json!(status),
                    }
                }
                let message = if details.get("suggested_patch").is_some() {
                    "Review the limiter and predicted dynamics. Merge the suggested field into master and re-plan before rendering.".into()
                } else if let Some(value) = fallback {
                    format!("Reduce target_lufs to {value:.1} or lower within range, or compress the mix first")
                } else {
                    "Compress the mix and re-plan".into()
                };
                return Err(Error {
                    code: "peak_conflict",
                    message,
                    details: Some(details),
                });
            }
        }
        desired.min(headroom.unwrap_or(desired))
    } else {
        headroom.unwrap_or_default().min(0.)
    };
    report["master"] = json!({"before_trim":before,"trim_db":(gain*100.).round()/100.,"target_lufs":master.target_lufs,"ceiling_dbtp":ceiling});
    Ok(gain)
}

struct Choice {
    limit: f64,
    mix: Loudness,
    gain: f64,
    pcm: Loudness,
}

// True peak can change non-monotonically after limiting. Try lighter settings
// first and reserve one pass for checking the final quantized samples.
fn search_limiter(
    wav: &mut Wav,
    cuts: &[[u64; 2]],
    master: &Master,
    desired: f64,
    details: &mut Value,
) -> std::result::Result<Choice, &'static str> {
    const MARGIN: f64 = 0.20;
    let Some(target) = master.target_lufs else {
        return Err("unmeasurable");
    };
    let ceiling = master.ceiling_dbtp.unwrap_or(-1.);
    let Ok(frames) = wav.output_frames(cuts) else {
        return Err("measurement_failed");
    };
    let work =
        u64::from(frames) * u64::from(wav.info().channels) * (1 + master.tracks.len() as u64);
    let mut passes = 120_000_000 / work.max(1);
    let mut trial = master.clone();
    let start = ((ceiling - desired - MARGIN) * 2.).floor() / 2.;
    let start = start.min(master.limiter_dbfs.unwrap_or(0.) - 0.5).max(-36.);
    for (i, offset) in [0., 0.5, 1., 1.5, 2., 3., 4.5, 6., 9., 12.]
        .into_iter()
        .enumerate()
    {
        let limit = (start - offset).max(-36.);
        if master.limiter_dbfs == Some(limit) {
            break;
        }
        if passes < 2 {
            return Err("budget_exhausted");
        }
        trial.limiter_dbfs = Some(limit);
        details["trials"] = json!(i + 1);
        passes -= 1;
        let Ok(mix) = wav.measure_edit(cuts, &trial) else {
            return Err("measurement_failed");
        };
        if let (Some(lufs), Some(peak)) = (mix.integrated_lufs, mix.true_peak_dbtp) {
            let gain = target - lufs;
            if peak + gain <= ceiling - MARGIN {
                passes -= 1;
                let Ok((pcm, clipped)) = wav.measure_master_output(cuts, &trial, gain) else {
                    return Err("measurement_failed");
                };
                if clipped == 0
                    && pcm
                        .integrated_lufs
                        .is_some_and(|l| (l - target).abs() <= 0.3)
                    && pcm.true_peak_dbtp.is_some_and(|p| p <= ceiling - MARGIN)
                {
                    return Ok(Choice {
                        limit,
                        mix,
                        gain,
                        pcm,
                    });
                }
            }
        }
        if limit == -36. {
            break;
        }
    }
    Err("no_verified_candidate")
}

pub fn verify(output: &mut Wav, master: &Master, clipped: u64) -> Result<Loudness> {
    let measurement = output.loudness().map_err(wav_error)?;
    if clipped > 0
        || measurement
            .true_peak_dbtp
            .is_some_and(|p| p > master.ceiling_dbtp.unwrap_or(-1.))
    {
        return fail(
            "peak_exceeded",
            "Measured output exceeds the peak ceiling. Reduce target_lufs or compress the mix",
        );
    }
    if let Some(target) = master.target_lufs {
        if !measurement
            .integrated_lufs
            .is_some_and(|l| (l - target).abs() <= 0.3)
        {
            return fail(
                "loudness_mismatch",
                format!(
                    "Measured {:?} LUFS, expected {target} ± 0.3 LU",
                    measurement.integrated_lufs
                ),
            );
        }
    }
    Ok(measurement)
}
