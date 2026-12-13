//! Fit a fixed time slot by removing only eligible portions of pauses.
use crate::{fail, plan::Range, Error, Result};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Goal {
    pub duration_ms: u64,
    #[serde(default)]
    pub lock_prefix_ms: u64,
}

#[derive(Debug, Serialize)]
pub struct Fit {
    pub duration_ms: u64,
    lock_prefix_ms: u64,
    minimum_ms: u64,
    maximum_ms: u64,
    nearest_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    suggested_patch: Option<serde_json::Value>,
    difference_ms: u64,
}

impl Goal {
    pub fn validate(&self, duration: u64) -> Result<()> {
        if self.duration_ms == 0 || self.lock_prefix_ms > duration {
            return fail(
                "invalid_goal",
                "Use a positive duration_ms and lock_prefix_ms within the source",
            );
        }
        Ok(())
    }

    /// The detector's shortest edit already includes the required padding.
    /// Its complement is the only material we are allowed to remove.
    pub fn fit(&self, shortest: &[Range], duration: u64) -> Result<(Vec<Range>, Fit)> {
        let mut gaps = Vec::new();
        let mut cursor = self.lock_prefix_ms;
        for &[start, end] in shortest {
            if start > cursor {
                gaps.push([cursor, start]);
            }
            cursor = cursor.max(end);
        }
        if cursor < duration {
            gaps.push([cursor, duration]);
        }
        let capacity: u64 = gaps.iter().map(|[a, b]| b - a).sum();
        let minimum_ms = duration - capacity;
        let nearest_ms = self.duration_ms.clamp(minimum_ms, duration);
        let fit = Fit {
            duration_ms: self.duration_ms,
            lock_prefix_ms: self.lock_prefix_ms,
            minimum_ms,
            maximum_ms: duration,
            nearest_ms,
            suggested_patch: (self.duration_ms != nearest_ms && nearest_ms > 0)
                .then(|| serde_json::json!({"goal":{"duration_ms":nearest_ms}})),
            difference_ms: self.duration_ms.abs_diff(nearest_ms),
        };
        if self.duration_ms != nearest_ms {
            return Err(Error {
                code: "infeasible_duration",
                message:
                    "Set goal.duration_ms to details.nearest_ms or revise the pause constraints"
                        .into(),
                details: Some(serde_json::json!(fit)),
            });
        }
        let needed = duration - self.duration_ms;
        if needed == 0 {
            return Ok((vec![[0, duration]], fit));
        }

        // Round cumulative shares so fractional milliseconds never accumulate.
        let mut cuts = Vec::new();
        let (mut kept_from, mut seen, mut removed) = (0, 0u64, 0);
        for [a, b] in gaps {
            seen += b - a;
            let total = ((u128::from(needed) * u128::from(seen) + u128::from(capacity / 2))
                / u128::from(capacity)) as u64;
            let take = total - removed;
            if take == 0 {
                continue;
            }
            let start = if a == 0 {
                0
            } else if b == duration {
                b - take
            } else {
                a + (b - a - take) / 2
            };
            if kept_from < start {
                cuts.push([kept_from, start]);
            }
            kept_from = start + take;
            removed = total;
        }
        if kept_from < duration {
            cuts.push([kept_from, duration]);
        }
        Ok((cuts, fit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::validate_ranges;

    #[test]
    fn fits_every_integer_budget_without_cutting_required_material() {
        // Leading, internal and trailing silence, including a lock inside a gap.
        let required = [[4, 7], [12, 16], [21, 24]];
        for lock in 0..=29 {
            let protected = |t: u64| t < lock || required.iter().any(|&[a, b]| a <= t && t < b);
            let minimum = (0..29).filter(|&t| protected(t)).count() as u64;
            for target in 1..=30 {
                let goal = Goal {
                    duration_ms: target,
                    lock_prefix_ms: lock,
                };
                let result = goal.fit(&required, 29);
                if !(minimum..=29).contains(&target) {
                    let err = result.unwrap_err();
                    assert_eq!(err.code, "infeasible_duration");
                    assert_eq!(
                        err.details.unwrap()["nearest_ms"],
                        target.clamp(minimum, 29)
                    );
                    continue;
                }
                let (cuts, fit) = result.unwrap();
                assert_eq!(fit.minimum_ms, minimum);
                assert_eq!(validate_ranges(&cuts, 29, 1).unwrap(), target);
                assert!(cuts.windows(2).all(|w| w[0][1] < w[1][0]));
                for t in (0..29).filter(|&t| protected(t)) {
                    assert!(cuts.iter().any(|&[a, b]| a <= t && t < b));
                }
            }
        }
    }

    #[test]
    fn locked_prefix_excludes_the_first_pause() {
        let goal = Goal {
            duration_ms: 15000,
            lock_prefix_ms: 8000,
        };
        let err = goal
            .fit(&[[0, 4012], [5207, 10399], [11473, 16666]], 16666)
            .unwrap_err();
        let fit = err.details.unwrap();
        assert_eq!(fit["minimum_ms"], 15592);
        assert_eq!(fit["difference_ms"], 592);
    }
}
