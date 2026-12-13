//! Streaming voice detection. Resampling is confined to the analysis path.
use crate::{Interval, Result, Wav};
use earshot::{Detector, FRAME_SIZE};
use std::io::Read;

const FRAME_MS: u64 = 16;
const RATE: u32 = 16_000;
const MAX_SPANS: usize = 8192;

struct Channel {
    model: Detector,
    frame: [f32; FRAME_SIZE],
    sum: f64,
}

struct Scan {
    channels: Vec<Channel>,
    rate: u32,
    remaining: u32,
    index: usize,
    time: u64,
    previous: bool,
    spans: Vec<Interval>,
}

impl Scan {
    fn new(rate: u32, channels: u16) -> Self {
        Self {
            channels: (0..channels)
                .map(|_| Channel {
                    model: Detector::default(),
                    frame: [0.; FRAME_SIZE],
                    sum: 0.,
                })
                .collect(),
            rate,
            remaining: rate,
            index: 0,
            time: 0,
            previous: false,
            spans: vec![],
        }
    }

    // Integrate fractional overlaps on an integer clock. No drifting 44.1 kHz
    // frame boundary and no cancellation of speech in opposite stereo phases.
    fn push(&mut self, samples: &[f64]) -> Result<()> {
        let mut ticks = RATE;
        while ticks > 0 {
            let part = ticks.min(self.remaining);
            for (ch, &sample) in self.channels.iter_mut().zip(samples) {
                ch.sum += sample * f64::from(part);
            }
            ticks -= part;
            self.remaining -= part;
            if self.remaining == 0 {
                self.complete_sample()?;
            }
        }
        Ok(())
    }

    fn complete_sample(&mut self) -> Result<()> {
        for ch in &mut self.channels {
            ch.frame[self.index] = (ch.sum / f64::from(self.rate)) as f32;
            ch.sum = 0.;
        }
        self.remaining = self.rate;
        self.index += 1;
        if self.index == FRAME_SIZE {
            self.classify()?;
        }
        Ok(())
    }

    fn classify(&mut self) -> Result<()> {
        let mut voice = false;
        for ch in &mut self.channels {
            // Always advance both recurrent models, even if the first fired.
            // Lift quiet speech on the detection branch only. Limit gain to
            // 24 dB and never amplify a peak above half scale.
            let peak = ch.frame.iter().fold(0.0_f32, |p, v| p.max(v.abs()));
            let gain = (0.5 / peak).clamp(1., 16.);
            voice |= ch.model.predict(ch.frame.map(|v| v * gain)).as_f32() >= 0.4;
        }
        self.time += FRAME_MS;
        self.index = 0;
        if voice && self.previous {
            // Require two frames, protect an extra 64 ms at onset and 32 ms
            // at release, and combine overlapping windows.
            let start = self.time.saturating_sub(2 * FRAME_MS + 64);
            let end = self.time + 32;
            if let Some(last) = self.spans.last_mut().filter(|last| last[1] >= start) {
                last[1] = end;
            } else if self.spans.len() == MAX_SPANS {
                return Err(hound::Error::FormatError(
                    "too many speech spans; split the recording",
                ));
            } else {
                self.spans.push([start, end]);
            }
        }
        self.previous = voice;
        Ok(())
    }

    fn finish(mut self, duration_ms: u64) -> Result<Vec<Interval>> {
        if self.remaining != self.rate {
            self.complete_sample()?;
        }
        if self.index > 0 {
            for ch in &mut self.channels {
                ch.frame[self.index..].fill(0.);
            }
            self.classify()?;
        }
        self.spans.retain_mut(|[start, end]| {
            *end = (*end).min(duration_ms);
            *start < *end
        });
        Ok(self.spans)
    }
}

impl Wav {
    pub fn speech(&mut self) -> Result<Vec<Interval>> {
        self.reader.seek(0)?;
        let mut scan = Scan::new(self.info.sample_rate, self.info.channels);
        let mut frame = [0.; 2];
        let channels = usize::from(self.info.channels);
        let (frames, duration) = (self.info.frames, self.info.duration_ms);
        let mut samples = self.samples();
        for _ in 0..frames {
            for value in &mut frame[..channels] {
                *value = samples
                    .next()
                    .ok_or(hound::Error::FormatError("short read"))??;
            }
            scan.push(&frame[..channels])?;
        }
        scan.finish(duration)
    }
}

/// Decode a pipe of interleaved stereo 16 kHz signed little-endian PCM.
pub fn speech_from_pcm(reader: impl Read, duration_ms: u64) -> Result<Vec<Interval>> {
    let mut reader = std::io::BufReader::new(reader);
    let mut scan = Scan::new(RATE, 2);
    let mut frame = [0; 4];
    let mut decoded = false;
    while reader.read(&mut frame[..1])? != 0 {
        reader.read_exact(&mut frame[1..])?;
        let left = i16::from_le_bytes([frame[0], frame[1]]);
        let right = i16::from_le_bytes([frame[2], frame[3]]);
        scan.push(&[f64::from(left) / 32768., f64::from(right) / 32768.])?;
        decoded = true;
    }
    if !decoded {
        return Err(hound::Error::FormatError("no decoded audio"));
    }
    scan.finish(duration_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_clock_has_no_drift() {
        for rate in [8000, 16000, 44100, 48000, 96000] {
            let mut scan = Scan::new(rate, 1);
            for _ in 0..rate {
                scan.push(&[0.]).unwrap();
            }
            assert_eq!((scan.time, scan.index, scan.remaining), (992, 128, rate));
            assert!(scan.finish(1000).unwrap().is_empty());
        }
    }

    #[test]
    fn rejects_partial_and_empty_audio() {
        assert!(speech_from_pcm(&[][..], 1000).is_err());
        assert!(speech_from_pcm(&[0; 7][..], 1000).is_err());
        assert!(speech_from_pcm(&[0; 1028][..], 17).unwrap().is_empty());
    }
}
