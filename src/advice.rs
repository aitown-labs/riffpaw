//! Keep review hints separate from the requested edits.
use crate::{
    plan::{Job, Range},
    transcript::translate,
    Result,
};
use serde_json::{json, Value};

#[derive(Default, Clone)]
pub struct Review {
    pub guarded: Vec<Range>,
    advisory: Vec<Range>,
    notices: Vec<Value>,
}

impl Review {
    pub fn new(
        job: &Job,
        duration: u64,
        spans: Result<Vec<Range>>,
        mut quiet: impl FnMut(Range) -> bool,
    ) -> Result<Self> {
        let mut review = Self::default();
        if !job.speech_guard {
            match spans {
                Ok(ranges)=>review.advisory=ranges,
                Err(_)=>review.notices.push(json!({"code":"speech_check_unavailable","suggestion":"Review audio manually before running."}))
            }
            return Ok(review);
        }
        review.guarded = spans?;
        // Only explicit outer deletions can leave a detector tail at the new edge.
        // Never infer permission from dedupe or weaken a retained caption.
        let Some(t) = job
            .transcript
            .as_ref()
            .filter(|t| job.trim_edges && t.allow_speech_edits && t.drop.is_some())
        else {
            return Ok(review);
        };
        let selection = t.select(duration, false)?;
        let start = selection.base[0][0];
        let end = selection.base.last().unwrap()[1];
        for span in &mut review.guarded {
            let [a, b] = *span;
            let edge = if a < start && start < b && b <= end {
                [start, b]
            } else if start <= a && a < end && end < b {
                [a, end]
            } else {
                continue;
            };
            if selection
                .kept
                .iter()
                .any(|(_, c)| c.range_ms[0] < edge[1] && edge[0] < c.range_ms[1])
            {
                continue;
            }
            if edge[1] - edge[0] <= 128 && quiet(edge) {
                if a < start {
                    span[1] = start;
                } else {
                    span[0] = end;
                }
                review.notices.push(json!({"code":"quiet_guard_edge","source_ms":edge,"suggestion":"Review the near-silent boundary released for trimming."}));
            } else {
                review.notices.push(json!({"code":"guarded_edge","source_ms":edge,"suggestion":"Check timing and listen before revising the dropped cue."}));
            }
        }
        Ok(review)
    }

    pub fn report(
        mut self,
        job: &Job,
        cuts: &[Range],
        pauses: Option<&[Range]>,
        report: &mut Value,
    ) {
        // Compare on the source clock, including explicit deletions.
        if !self.advisory.is_empty() {
            let kept = translate(cuts, &translate(cuts, &self.advisory, false), true);
            let mut missing = Vec::new();
            let mut i = 0;
            for [mut a, b] in self.advisory {
                while i < kept.len() && kept[i][0] < b {
                    if a < kept[i][0] {
                        missing.push([a, kept[i][0]]);
                    }
                    a = kept[i][1];
                    i += 1;
                }
                if a < b {
                    missing.push([a, b]);
                }
            }
            if !missing.is_empty() {
                let count = missing.len();
                missing.truncate(8);
                self.notices.push(json!({"code":"speech_at_risk","source_ranges_ms":missing,"count":count,
                "suggested_patch":{"speech_guard":true},"suggestion":"Listen and re-plan with speech_guard. Review any explicit cue deletions separately."}));
            }
        }
        if let Some(pauses) = pauses {
            let packed = translate(cuts, pauses, false);
            let mut leading = 0;
            for [a, b] in packed {
                if a != leading {
                    break;
                }
                leading = b;
            }
            if leading >= 250 {
                let mut warning = json!({"code":"leading_pause","output_ms":leading,"suggestion":"Review the opening pause, protected speech, captions and prefix lock."});
                if !job.trim_edges && job.goal.as_ref().is_none_or(|g| g.lock_prefix_ms == 0) {
                    warning["suggested_patch"] = json!({"trim_edges":true});
                }
                self.notices.push(warning);
            }
        }
        if !self.notices.is_empty() {
            report["warnings"] = json!(self.notices);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge_job() -> Job {
        serde_json::from_value(json!({"input":"in.wav","output":"out.wav","speech_guard":true,"trim_edges":true,
            "transcript":{"cues":[{"range_ms":[0,1000],"text":"drop"},{"range_ms":[3000,4000],"text":"keep"},{"range_ms":[6000,7000],"text":"drop"}],
            "drop":[1,3],"protect":[2],"allow_speech_edits":true}})).unwrap()
    }

    #[test]
    fn only_quiet_edges_crossing_explicit_deletions_can_be_released() {
        let job = edge_job();
        let spans = vec![[0, 1080], [2968, 4100], [5920, 7000]];
        let r = Review::new(&job, 7000, Ok(spans.clone()), |_| true).unwrap();
        let plan = job
            .resolve(7000, &r.guarded, |_| Ok(vec![[1000, 3000], [4000, 6000]]))
            .unwrap();
        assert_eq!(plan.cuts, [[2968, 4100]]);
        assert_eq!(plan.protected, [[2968, 4100]]);
        assert_eq!(r.notices.len(), 2);
        let r = Review::new(&job, 7000, Ok(spans.clone()), |_| false).unwrap();
        assert_eq!(r.guarded, spans);
        assert_eq!(r.notices[0]["code"], "guarded_edge");
    }

    #[test]
    fn independent_long_and_retained_speech_stays_protected() {
        let mut job = edge_job();
        for span in [[1000, 1050], [500, 1129], [1200, 3000], [5900, 6000]] {
            let r = Review::new(&job, 7000, Ok(vec![span]), |_| panic!("not eligible")).unwrap();
            assert_eq!(r.guarded, [span]);
        }
        job.transcript.as_mut().unwrap().cues.as_mut().unwrap()[1].range_ms = [1010, 4000];
        let r = Review::new(&job, 7000, Ok(vec![[0, 1080]]), |_| panic!("retained")).unwrap();
        assert_eq!(r.guarded, [[0, 1080]]);
        job.transcript.as_mut().unwrap().allow_speech_edits = false;
        assert!(job.resolve(7000, &r.guarded, |_| Ok(vec![])).is_err());
    }

    #[test]
    fn risks_reference_source_time_and_do_not_change_the_plan() {
        let job: Job = serde_json::from_value(
            json!({"input":"in.wav","output":"out.wav","goal":{"duration_ms":2000}}),
        )
        .unwrap();
        let r = Review::new(
            &job,
            5000,
            Ok(vec![[50, 1200], [1500, 1700], [1800, 2500]]),
            |_| false,
        )
        .unwrap();
        assert!(r.guarded.is_empty());
        let mut result = json!({});
        r.report(
            &job,
            &[[0, 1000], [2000, 3000]],
            Some(&[[0, 800]]),
            &mut result,
        );
        assert_eq!(
            result["warnings"][0]["source_ranges_ms"],
            json!([[1000, 1200], [1500, 1700], [1800, 2000]])
        );
        assert_eq!(result["warnings"][1]["output_ms"], 800);
        assert_eq!(result["warnings"][1]["suggested_patch"]["trim_edges"], true);
    }
}
