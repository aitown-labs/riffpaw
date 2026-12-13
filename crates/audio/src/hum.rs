//! Bounded Goertzel scan of one-second windows at the two mains frequencies.
use super::{Interval, Result, Wav};

impl Wav {
    /// Return a frequency only when one stable tone dominates the other and
    /// its adjacent bins. Measure channel powers separately to avoid cancellation.
    pub fn detect_hum(&mut self, [a, b]: Interval) -> Result<Option<u16>> {
        if a >= b || b > self.info.duration_ms {
            return Ok(None);
        }
        let start = self.boundary(a);
        let len = self.boundary(b) - start;
        let rate = self.info.sample_rate;
        let windows = (len / rate).min(5);
        if windows == 0 {
            return Ok(None);
        }
        let channels = self.info.channels as usize;
        let coeff = [46., 50., 54., 56., 60., 64.]
            .map(|hz| 2. * (std::f64::consts::TAU * hz / f64::from(rate)).cos());
        let mut votes = [0u32; 2];
        for i in 0..windows {
            let offset = u64::from(len - rate) * u64::from(i) / u64::from((windows - 1).max(1));
            self.reader.seek(start + offset as u32)?;
            let mut bins = [[[0.; 2]; 6]; 2];
            let mut samples = self.samples();
            for _ in 0..rate {
                for channel in &mut bins[..channels] {
                    let x = samples
                        .next()
                        .ok_or(hound::Error::FormatError("short WAV data"))??;
                    for (pair, c) in channel.iter_mut().zip(coeff) {
                        let [prev, older] = *pair;
                        *pair = [x + c * prev - older, prev];
                    }
                }
            }
            let mut power = [0.; 6];
            for channel in &bins[..channels] {
                for ((p, [x, y]), c) in power.iter_mut().zip(channel).zip(coeff) {
                    *p += x * x + y * y - c * x * y;
                }
            }
            // A sinusoid with peak amplitude A produces N² A² / 4 per channel.
            let floor = f64::from(rate).powi(2) * channels as f64 * 10f64.powf(-5.5) / 4.;
            for (vote, idx) in votes.iter_mut().zip([1, 4]) {
                let competing = power[idx - 1].max(power[idx + 1]).max(power[5 - idx]);
                if power[idx] > floor && power[idx] > 10. * competing {
                    *vote += 1
                }
            }
        }
        Ok(votes
            .iter()
            .position(|n| 3 * n >= 2 * windows)
            .map(|i| [50, 60][i]))
    }
}
