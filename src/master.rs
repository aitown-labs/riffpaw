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
    if master.tracks.len() > 8 {
        return fail("invalid_master", "Use at most eight additional tracks");
    }
    for track in &mut master.tracks {
        track.input = source(&base.join(&track.input))?;
    }
    Ok(())
}

pub fn plan(wav: &mut Wav, cuts: &[[u64; 2]], master: &Master, report: &mut Value) -> Result<f64> {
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
        if let Some(max_gain) = headroom {
            if desired > max_gain + 0.02 {
                let safe = ((lufs + max_gain) * 10.).floor() / 10.;
                return fail(
                    "peak_conflict",
                    format!("Reduce target_lufs to {safe:.1} or lower, or compress the mix first"),
                );
            }
        }
        desired.min(headroom.unwrap_or(desired))
    } else {
        headroom.unwrap_or_default().min(0.)
    };
    report["master"] = json!({"before_trim":before,"trim_db":(gain*100.).round()/100.,"target_lufs":master.target_lufs,"ceiling_dbtp":ceiling});
    Ok(gain)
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
