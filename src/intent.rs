//! Lower structured requests before path validation, without opening any files.
use crate::{fail, goal::Goal, transcript::Transcript, Job, Range, Result};
use riffpaw_audio::Master;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Intent {
    Podcast {
        #[serde(default = "target")]
        target_lufs: f64,
        #[serde(default = "ceiling")]
        ceiling_dbtp: f64,
    },
    Dehum {
        range_ms: Option<Range>,
        hum_hz: Option<u16>,
    },
    Excerpt {
        range_ms: Range,
        srt: Option<String>,
        subtitles: Option<String>,
    },
    Montage {
        ranges_ms: Vec<Range>,
    },
    Shorten {
        duration_ms: u64,
    },
}

fn target() -> f64 {
    -16.
}
fn ceiling() -> f64 {
    -1.5
}

impl Job {
    pub fn expand(mut self) -> Result<Self> {
        let Some(intent) = &self.intent else {
            return Ok(self);
        };
        if self.gain_db != 0.
            || self.keep_ms.is_some()
            || self.master.is_some()
            || self.transcript.is_some()
            || self.goal.is_some()
            || self.shorten_pauses.is_some()
            || self.speech_guard
            || self.trim_edges
        {
            return fail(
                "conflicting_edits",
                "Use intent with input and output only. Remove other edit fields.",
            );
        }
        match intent {
            Intent::Podcast {
                target_lufs,
                ceiling_dbtp,
            } => {
                self.master = Some(Master {
                    target_lufs: Some(*target_lufs),
                    ceiling_dbtp: Some(*ceiling_dbtp),
                    auto_limit: true,
                    ..Default::default()
                });
            }
            Intent::Dehum { range_ms, hum_hz } => {
                self.keep_ms = range_ms.map(|range| vec![range]);
                self.master = Some(Master {
                    hum_hz: *hum_hz,
                    ..Default::default()
                });
            }
            Intent::Excerpt {
                range_ms,
                srt,
                subtitles,
            } => match (srt, subtitles) {
                (None, None) => self.keep_ms = Some(vec![*range_ms]),
                (Some(_), Some(_)) => {
                    self.transcript = Some(Transcript {
                        window_ms: Some(*range_ms),
                        srt: srt.clone(),
                        subtitles: subtitles.clone(),
                        ..Default::default()
                    })
                }
                _ => {
                    return fail(
                        "invalid_intent",
                        "Supply both srt and subtitles or omit both",
                    )
                }
            },
            Intent::Montage { ranges_ms } => self.keep_ms = Some(ranges_ms.clone()),
            Intent::Shorten { duration_ms } => {
                self.goal = Some(Goal {
                    duration_ms: *duration_ms,
                    lock_prefix_ms: 0,
                });
                self.speech_guard = true;
            }
        }
        Ok(self)
    }

    pub fn decision(&self, report: &mut Value, mix: Option<&Master>) {
        let Some(intent) = &self.intent else { return };
        let mut decision = json!(intent);
        match intent {
            Intent::Dehum { hum_hz, .. } => {
                decision["detected"] = json!(hum_hz.is_none());
                decision["hum_hz"] = json!(mix.and_then(|m| m.hum_hz));
            }
            Intent::Podcast { .. } => decision["limiter_dbfs"] = Value::Null,
            Intent::Shorten { .. } => decision["speech_guard"] = json!(true),
            _ => {}
        }
        report["decision"] = decision;
    }
}
