use crate::goal::{Fit, Goal};
use crate::{
    fail,
    transcript::{translate, Captions, Transcript},
    Error, Result,
};
use serde::Deserialize;

pub type Range = [u64; 2];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    #[serde(default = "v1")]
    pub schema_version: u32,
    pub transcript: Option<Transcript>,
    pub input: String,
    pub output: String,
    pub goal: Option<Goal>,
    #[serde(default)]
    pub speech_guard: bool,
    pub keep_ms: Option<Vec<Range>>,
    pub shorten_pauses: Option<Pauses>,
    #[serde(default)]
    pub gain_db: f64,
    pub master: Option<riffpaw_audio::Master>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pauses {
    pub min_ms: u64,
    pub pad_ms: u64,
    pub threshold_db: i32,
}

fn v1() -> u32 {
    1
}

pub struct Resolved {
    pub cuts: Vec<Range>,
    pub fit: Option<Fit>,
    pub captions: Option<Captions>,
}

impl Job {
    pub fn resolve(
        &self,
        duration: u64,
        speech: &[Range],
        detect: impl FnOnce(&Pauses) -> Result<Vec<Range>>,
    ) -> Result<Resolved> {
        if let Some(cuts) = &self.keep_ms {
            if self.shorten_pauses.is_some() || self.goal.is_some() || self.transcript.is_some() {
                return fail(
                    "conflicting_edits",
                    "Use keep_ms alone for explicit time ranges",
                );
            }
            return Ok(Resolved {
                cuts: cuts.clone(),
                fit: None,
                captions: None,
            });
        }
        let selection = self
            .transcript
            .as_ref()
            .map(|t| t.select(duration))
            .transpose()?;
        let original = [[0, duration]];
        let base = selection
            .as_ref()
            .map_or(original.as_slice(), |s| s.base.as_slice());
        let packed: u64 = base.iter().map(|[a, b]| b - a).sum();
        if let Some(goal) = &self.goal {
            goal.validate(duration)?;
            if goal.lock_prefix_ms > 0 && (base[0][0] != 0 || base[0][1] < goal.lock_prefix_ms) {
                return fail(
                    "locked_prefix",
                    "Transcript edit would change the locked prefix",
                );
            }
        }
        let (cuts, fit) = if self.goal.is_some() || self.shorten_pauses.is_some() {
            let defaults = Pauses {
                min_ms: 800,
                pad_ms: 120,
                threshold_db: -40,
            };
            let pauses = self.shorten_pauses.as_ref().unwrap_or(&defaults);
            pauses.validate()?;
            let mut guards = speech.to_vec();
            if let Some(sel) = &selection {
                guards.extend(sel.kept.iter().map(|(_, c)| c.range_ms));
                guards.sort_unstable();
            }
            let shortest = pauses.guarded(&detect(pauses)?, &guards, duration)?;
            if let Some(goal) = &self.goal {
                let minimum = translate(base, &shortest, false);
                let (ranges, fit) = goal.fit(&minimum, packed)?;
                (translate(base, &ranges, true), Some(fit))
            } else {
                let ranges = translate(base, &shortest, false);
                (translate(base, &ranges, true), None)
            }
        } else {
            (base.to_vec(), None)
        };
        if self.speech_guard {
            check_speech(&cuts, speech)?;
        }
        let captions = match (&selection, &self.transcript) {
            (Some(s), Some(t)) => Some(s.captions(&cuts, &t.subtitles)?),
            _ => None,
        };
        Ok(Resolved {
            cuts,
            fit,
            captions,
        })
    }
}

impl Pauses {
    pub fn validate(&self) -> Result<()> {
        if !(100..=3_600_000).contains(&self.min_ms)
            || self.pad_ms > (self.min_ms - 1) / 2
            || !(-100..=-5).contains(&self.threshold_db)
        {
            return fail(
                "invalid_pauses",
                "Use min_ms 100..3600000, pad_ms below half min_ms and threshold_db -100..-5",
            );
        }
        Ok(())
    }

    // silencedetect can leave a silence open at EOF. Treat that as trailing silence.
    pub fn parse_pauses(&self, log: &str, duration: u64) -> Result<Vec<Range>> {
        let mut start = None;
        let mut pauses = Vec::new();
        let bad = || Error::new("bad_analysis", "Unexpected silence metadata".into());
        for line in log.lines().chain(std::iter::once("EOF")) {
            let time = |s: &str| -> Result<u64> {
                let seconds = s.parse::<f64>().map_err(|_| bad())?;
                if !seconds.is_finite() || seconds < 0.0 {
                    return Err(bad());
                }
                Ok(((seconds * 1000.0).round() as u64).min(duration))
            };
            if let Some(value) = line.strip_prefix("lavfi.silence_start=") {
                if start.is_some() {
                    return Err(bad());
                }
                start = Some(time(value)?);
                continue;
            }
            let end = if let Some(value) = line.strip_prefix("lavfi.silence_end=") {
                time(value)?
            } else if line == "EOF" && start.is_some() {
                duration
            } else {
                continue;
            };
            let from = start.take().ok_or_else(bad)?;
            pauses.push([from, end]);
        }
        Ok(pauses)
    }

    // Subtract speech before applying minimum silence length and margins.
    // Both inputs are sorted, non-overlapping and on the source timeline.
    fn guarded(&self, pauses: &[Range], speech: &[Range], duration: u64) -> Result<Vec<Range>> {
        if speech.is_empty() {
            return self.keep_around(pauses, duration);
        }
        let mut safe = Vec::new();
        let mut i = 0;
        let mut previous = 0;
        for &[start, end] in pauses {
            if start < previous || start > end || end > duration {
                return fail("bad_analysis", "Unexpected silence interval");
            }
            previous = end;
            let mut cursor = start;
            while i < speech.len() && speech[i][0] < end {
                let [a, b] = speech[i];
                if a.saturating_sub(cursor) >= self.min_ms {
                    safe.push([cursor, a]);
                }
                cursor = cursor.max(b);
                if b > end {
                    break;
                }
                i += 1;
            }
            if end.saturating_sub(cursor) >= self.min_ms {
                safe.push([cursor, end]);
            }
        }
        self.keep_around(&safe, duration)
    }

    fn keep_around(&self, pauses: &[Range], duration: u64) -> Result<Vec<Range>> {
        let mut cuts = Vec::new();
        let mut cursor = 0;
        for &[from, end] in pauses {
            if from < cursor || end < from || end > duration {
                return fail("bad_analysis", "Unexpected silence interval");
            }
            if from > 0 {
                cuts.push([cursor, (from + self.pad_ms).min(end)]);
            }
            cursor = if end == duration {
                end
            } else {
                end.saturating_sub(self.pad_ms)
            };
        }
        if cursor < duration {
            cuts.push([cursor, duration]);
        }
        if cuts.is_empty() {
            return fail(
                "all_silent",
                "No audio above threshold. Lower threshold_db or use keep_ms",
            );
        }
        Ok(cuts)
    }
}

// Check the final source intervals, including changes made by the goal solver.
// This validates timing coverage, not the intelligibility of the recording.
pub fn check_speech(cuts: &[Range], spans: &[Range]) -> Result<()> {
    let mut i = 0;
    for &[start, end] in spans {
        while i < cuts.len() && cuts[i][1] <= start {
            i += 1;
        }
        if i == cuts.len() || cuts[i][0] > start || cuts[i][1] < end {
            return fail(
                "speech_cut",
                format!("A cut crosses protected speech at {start}..{end} ms"),
            );
        }
    }
    Ok(())
}

pub fn validate_ranges(cuts: &[Range], duration: u64, min_clip: u64) -> Result<u64> {
    if !(1..=128).contains(&cuts.len()) {
        return fail("clip_count", "Provide 1 to 128 clips");
    }
    let mut total = 0u64;
    for (i, &[a, b]) in cuts.iter().enumerate() {
        if b > duration || b.saturating_sub(a) < min_clip {
            return fail(
                "invalid_range",
                format!(
                    "keep_ms[{i}] must be within 0..{duration} and at least {min_clip} ms long"
                ),
            );
        }
        total = total
            .checked_add(b - a)
            .ok_or_else(|| Error::new("duration_overflow", "Reduce total length".into()))?;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    const P: Pauses = Pauses {
        min_ms: 800,
        pad_ms: 100,
        threshold_db: -40,
    };
    fn cuts(log: &str, duration: u64) -> Result<Vec<Range>> {
        P.guarded(&P.parse_pauses(log, duration)?, &[], duration)
    }
    #[test]
    fn margins_and_eof() {
        let log = "lavfi.silence_start=0\nlavfi.silence_end=1\nlavfi.silence_start=2\nlavfi.silence_end=4\nlavfi.silence_start=5";
        assert_eq!(cuts(log, 6000).unwrap(), [[900, 2100], [3900, 5100]]);
    }
    #[test]
    fn preserves_continuous_audio() {
        assert_eq!(cuts("", 1200).unwrap(), [[0, 1200]]);
    }
    #[test]
    fn rejects_silent_source() {
        assert_eq!(
            cuts("lavfi.silence_start=0", 1000).unwrap_err().code,
            "all_silent"
        );
    }
    #[test]
    fn clips_follow_request_order() {
        assert_eq!(
            validate_ranges(&[[750, 900], [0, 400], [0, 400]], 1000, 1).unwrap(),
            950
        );
        for bad in [[20, 10], [10, 10], [10, 1001]] {
            assert!(validate_ranges(&[bad], 1000, 1).is_err());
        }
    }

    #[test]
    fn protected_words_split_silence_before_margin_and_minimum_checks() {
        let cuts = P
            .guarded(&[[500, 5500]], &[[1300, 2300], [2600, 3700]], 6000)
            .unwrap();
        assert_eq!(cuts, [[0, 600], [1200, 3800], [5400, 6000]]);
        let across = P
            .guarded(&[[0, 1000], [1500, 3100]], &[[400, 1900]], 3500)
            .unwrap();
        assert_eq!(across, [[0, 2000], [3000, 3500]]);
    }
    #[test]
    fn catches_missing_intervals_and_split_words() {
        let cuts = [[100, 800], [1200, 1900]];
        assert!(check_speech(&cuts, &[[100, 800], [1200, 1900]]).is_ok());
        for span in [
            [99, 101],
            [799, 1201],
            [900, 1100],
            [1850, 2000],
            [2000, 2010],
        ] {
            assert_eq!(check_speech(&cuts, &[span]).unwrap_err().code, "speech_cut");
        }
    }
}
