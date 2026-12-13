use super::{dbfs, Result, Wav};
use ebur128::{EbuR128, Mode};
use rustfft::{num_complex::Complex, FftPlanner};
use serde::Serialize;

const WINDOW: usize = 2048;

#[derive(Debug, Serialize)]
pub struct Loudness {
    pub integrated_lufs: Option<f64>,
    pub range_lu: Option<f64>,
    pub true_peak_dbtp: Option<f64>,
}

#[derive(Serialize)]
pub struct Spectrum {
    pub dominant_hz: Option<f64>,
    pub quiet_p10_dbfs: Option<i32>,
}

pub(crate) struct Meter {
    ebu: EbuR128,
    channels: usize,
    rate: u32,
    frames: u64,
    buffer: Vec<f64>,
}

fn meter_error(_: ebur128::Error) -> hound::Error {
    hound::Error::FormatError("loudness meter failed")
}

impl Meter {
    pub fn new(rate: u32, channels: u16) -> Result<Self> {
        if !(8000..=192000).contains(&rate) {
            return Err(hound::Error::FormatError("meter requires 8 to 192 kHz"));
        }
        let mode = Mode::I | Mode::LRA | Mode::TRUE_PEAK | Mode::HISTOGRAM;
        Ok(Self {
            ebu: EbuR128::new(channels.into(), rate, mode).map_err(meter_error)?,
            channels: channels.into(),
            rate,
            frames: 0,
            buffer: Vec::with_capacity(WINDOW * usize::from(channels)),
        })
    }

    pub fn push(&mut self, frame: &[f64]) -> Result<()> {
        self.buffer.extend_from_slice(frame);
        self.frames += 1;
        if self.buffer.len() >= WINDOW * self.channels {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        if !self.buffer.is_empty() {
            self.ebu.add_frames_f64(&self.buffer).map_err(meter_error)?;
            self.buffer.clear();
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<Loudness> {
        self.flush()?;
        let lufs = self.ebu.loudness_global().map_err(meter_error)?;
        let range = if self.frames >= 3 * u64::from(self.rate) && lufs.is_finite() {
            Some(self.ebu.loudness_range().map_err(meter_error)?)
        } else {
            None
        };
        // Flush the interpolator tail only after reading the programme loudness.
        self.ebu
            .add_frames_f64(&vec![0.; 64 * self.channels])
            .map_err(meter_error)?;
        let mut peak = 0f64;
        for c in 0..self.channels {
            peak = peak.max(self.ebu.true_peak(c as u32).map_err(meter_error)?);
        }
        Ok(Loudness {
            integrated_lufs: lufs.is_finite().then(|| (lufs * 100.).round() / 100.),
            range_lu: range.map(|l| (l * 100.).round() / 100.),
            true_peak_dbtp: dbfs(peak),
        })
    }
}

impl Wav {
    pub fn loudness(&mut self) -> Result<Loudness> {
        self.reader.seek(0)?;
        let mut meter = Meter::new(self.info.sample_rate, self.info.channels)?;
        let channels = usize::from(self.info.channels);
        let mut frame = [0.0; 2];
        for (i, s) in self.samples().enumerate() {
            frame[i % channels] = s?;
            if i % channels == channels - 1 {
                meter.push(&frame[..channels])?;
            }
        }
        meter.finish()
    }

    /// Accumulate per-channel power so opposite-polarity stereo tones do not cancel.
    pub fn spectrum(&mut self) -> Result<Spectrum> {
        self.reader.seek(0)?;
        let rate = f64::from(self.info.sample_rate);
        let channels = usize::from(self.info.channels);
        let fft = FftPlanner::<f64>::new().plan_fft_forward(WINDOW);
        let mut scratch = vec![Complex::default(); fft.get_inplace_scratch_len()];
        let mut buf = vec![Complex::default(); WINDOW];
        let mut power = vec![0.; WINDOW / 2 + 1];
        let mut histogram = [0u64; 162];
        let mut input = self.samples();
        let window: Vec<_> = (0..WINDOW)
            .map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / WINDOW as f64).cos())
            .collect();
        let mut chunk = Vec::with_capacity(WINDOW * channels);
        loop {
            chunk.clear();
            for s in input.by_ref().take(WINDOW * channels) {
                chunk.push(s?);
            }
            if chunk.is_empty() {
                break;
            }
            let energy = chunk.iter().map(|s| s * s).sum::<f64>() / chunk.len() as f64;
            let bin = if energy == 0. {
                0
            } else {
                (10. * energy.log10()).round().clamp(-160., 0.) as i32 + 161
            };
            histogram[bin as usize] += 1;
            for channel in 0..channels {
                buf.fill(Complex::default());
                for (i, s) in chunk.iter().skip(channel).step_by(channels).enumerate() {
                    buf[i].re = s * window[i];
                }
                fft.process_with_scratch(&mut buf, &mut scratch);
                for (p, c) in power.iter_mut().zip(&buf) {
                    *p += c.norm_sqr();
                }
            }
        }
        let peak = power
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, p)| **p > 0.)
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| (i as f64 * rate / WINDOW as f64 * 10.).round() / 10.);
        let rank = histogram.iter().sum::<u64>().div_ceil(10);
        let mut n = 0;
        let quiet = histogram
            .iter()
            .position(|x| {
                n += x;
                n >= rank
            })
            .filter(|&i| i != 0)
            .map(|i| i as i32 - 161);
        Ok(Spectrum {
            dominant_hz: peak,
            quiet_p10_dbfs: quiet,
        })
    }
}
