//! Streaming master bus. Both the measurement and write passes use the same processor.
use super::{
    meter::Meter, Interval, Loudness, RenderStats, Result, SampleFormat, Wav, WavSpec, WavWriter,
};
use serde::Deserialize;
use std::{
    io::{BufWriter, Seek, Write},
    path::PathBuf,
};

#[derive(Clone, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Master {
    pub target_lufs: Option<f64>,
    pub ceiling_dbtp: Option<f64>,
    #[serde(default)]
    pub fade_in_ms: u32,
    #[serde(default)]
    pub fade_out_ms: u32,
    pub eq: Option<EqBand>,
    pub compressor: Option<Compressor>,
    pub limiter_dbfs: Option<f64>,
    #[serde(default)]
    pub auto_limit: bool,
    pub hum_hz: Option<u16>,
    #[serde(default)]
    pub tracks: Vec<Track>,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub input: PathBuf,
    pub gain_db: f64,
    #[serde(default)]
    pub start_ms: u32,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EqBand {
    pub hz: f64,
    pub gain_db: f64,
    pub q: f64,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compressor {
    pub threshold_db: f64,
    pub ratio: f64,
}

fn quantize(value: f64, scale: f64, clipped: &mut u64) -> i16 {
    let scaled = (value * scale).round();
    let sample = scaled as i16;
    if f64::from(sample) != scaled {
        *clipped += 1;
    }
    sample
}

fn linear(db: f64) -> f64 {
    10f64.powf(db / 20.)
}
fn invalid(msg: &'static str) -> hound::Error {
    hound::Error::FormatError(msg)
}
fn frames(ms: u32, rate: u32) -> u64 {
    (u64::from(ms) * u64::from(rate) + 500) / 1000
}

struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    delay: [[f64; 2]; 2],
}
impl Biquad {
    fn new(eq: &EqBand, rate: u32) -> Self {
        let w = std::f64::consts::TAU * eq.hz / f64::from(rate);
        let alpha = w.sin() / (2. * eq.q);
        let gain = linear(eq.gain_db * 0.5);
        let a0 = 1. + alpha / gain;
        let b1 = -2. * w.cos() / a0;
        Self {
            b: [(1. + alpha * gain) / a0, b1, (1. - alpha * gain) / a0],
            a: [b1, (1. - alpha / gain) / a0],
            delay: [[0.; 2]; 2],
        }
    }
    // Narrow, unity-gain notch with a 4 Hz nominal bandwidth.
    fn notch(hz: u16, rate: u32) -> Self {
        let w = std::f64::consts::TAU * f64::from(hz) / f64::from(rate);
        let alpha = w.sin() * 2. / f64::from(hz);
        let b0 = 1. / (1. + alpha);
        let b1 = -2. * w.cos() * b0;
        Self {
            b: [b0, b1, b0],
            a: [b1, (1. - alpha) * b0],
            delay: [[0.; 2]; 2],
        }
    }

    fn apply(&mut self, c: usize, x: f64) -> f64 {
        let d = &mut self.delay[c];
        let y = self.b[0] * x + d[0];
        d[0] = self.b[1] * x - self.a[0] * y + d[1];
        d[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

impl Master {
    fn validate(&self, rate: u32, len: u32) -> Result<()> {
        if !matches!(self.hum_hz, None | Some(50 | 60)) {
            return Err(invalid("hum_hz must be 50 or 60"));
        }
        if self
            .target_lufs
            .is_some_and(|v| !(-40.0..=-5.0).contains(&v))
            || self
                .ceiling_dbtp
                .is_some_and(|v| !(-12.0..=0.0).contains(&v))
            || self
                .limiter_dbfs
                .is_some_and(|v| !(-36.0..=0.0).contains(&v))
        {
            return Err(invalid(
                "target_lufs -40..-5, ceiling_dbtp -12..0, limiter_dbfs -36..0",
            ));
        }
        if self.tracks.len() > 8 {
            return Err(invalid("at most eight additional tracks"));
        }
        if frames(self.fade_in_ms, rate) + frames(self.fade_out_ms, rate) > u64::from(len) {
            return Err(invalid("combined fade length exceeds edited duration"));
        }
        if let Some(eq) = &self.eq {
            if !(20.0..f64::from(rate) * 0.5).contains(&eq.hz)
                || !(-18.0..=18.0).contains(&eq.gain_db)
                || !(0.1..=10.).contains(&eq.q)
            {
                return Err(invalid(
                    "EQ requires 20 Hz to below Nyquist, gain -18..18 and Q 0.1..10",
                ));
            }
        }
        if let Some(c) = &self.compressor {
            if !(-60.0..=0.).contains(&c.threshold_db) || !(1.0..=20.).contains(&c.ratio) {
                return Err(invalid(
                    "compressor requires threshold_db -60..0 and ratio 1..20",
                ));
            }
        }
        Ok(())
    }
}

impl Wav {
    fn process(
        &mut self,
        cuts: &[Interval],
        master: &Master,
        mut sink: impl FnMut(&[f64]) -> Result<()>,
    ) -> Result<()> {
        let len = self.output_frames(cuts)?;
        let rate = self.info.sample_rate;
        let channels = usize::from(self.info.channels);
        master.validate(rate, len)?;
        let mut tracks = Vec::new();
        for track in &master.tracks {
            if !(-90.0..=12.).contains(&track.gain_db)
                || frames(track.start_ms, rate) >= u64::from(len)
            {
                return Err(invalid(
                    "track gain must be -90..12 dB and start inside the edited timeline",
                ));
            }
            let wav = Wav::open(&track.input)?;
            if wav.info.sample_rate != rate || wav.info.channels != self.info.channels {
                return Err(invalid(
                    "all tracks must match the main sample rate and channel count",
                ));
            }
            tracks.push(wav);
        }
        let mut layers: Vec<_> = tracks
            .iter_mut()
            .zip(&master.tracks)
            .map(|(wav, t)| (wav.samples(), frames(t.start_ms, rate), linear(t.gain_db)))
            .collect();
        let mut notch = master.hum_hz.map(|hz| Biquad::notch(hz, rate));
        let mut eq = master.eq.as_ref().map(|e| Biquad::new(e, rate));
        let mut comp_gain = 1f64;
        let mut held_peak = 0f64;
        let mut hold = 0u32;
        let mut limit_gain = 1f64;
        let attack = (-1. / (0.005 * f64::from(rate))).exp();
        let release = (-1. / (0.080 * f64::from(rate))).exp();
        let limit_release = if master.auto_limit {
            (-1. / (0.015 * f64::from(rate))).exp()
        } else {
            release
        };
        let limit = master.limiter_dbfs.map(linear);
        let fade_in = frames(master.fade_in_ms, rate);
        let fade_out = frames(master.fade_out_ms, rate);
        let mut pos = 0u64;
        for &[a, b] in cuts {
            let start = self.boundary(a);
            let count = self.boundary(b) - start;
            self.reader.seek(start)?;
            let mut samples = self.samples();
            for _ in 0..count {
                let mut values = [0.; 2];
                let frame = &mut values[..channels];
                let mut peak = 0f64;
                for (ch, v) in frame.iter_mut().enumerate() {
                    *v = samples.next().ok_or(invalid("short input"))??;
                    for (layer, offset, gain) in &mut layers {
                        if pos >= *offset {
                            if let Some(value) = layer.next() {
                                *v += value? * *gain;
                            }
                        }
                    }
                    if let Some(filter) = &mut notch {
                        *v = filter.apply(ch, *v);
                    }
                    if let Some(filter) = &mut eq {
                        *v = filter.apply(ch, *v);
                    }
                    peak = peak.max(v.abs());
                }
                if let Some(c) = &master.compressor {
                    // Hold recent channel peaks so a waveform crossing zero does not
                    // begin releasing the compressor in the middle of every cycle.
                    if peak >= held_peak || hold == 0 {
                        held_peak = peak;
                        hold = rate / 200;
                    } else {
                        hold -= 1;
                    }
                    let over = (20. * held_peak.log10() - c.threshold_db).max(0.);
                    let desired = linear(-over * (1. - 1. / c.ratio));
                    let coeff = if desired < comp_gain { attack } else { release };
                    comp_gain = desired + coeff * (comp_gain - desired);
                }
                let mut gain = comp_gain;
                if pos < fade_in {
                    gain *= pos as f64 / fade_in.saturating_sub(1).max(1) as f64;
                }
                let left = u64::from(len) - 1 - pos;
                if left < fade_out {
                    gain *= left as f64 / fade_out.saturating_sub(1).max(1) as f64;
                }
                if let Some(ceiling) = limit {
                    let desired = (ceiling / (peak * gain)).min(1.);
                    limit_gain = desired.min(1. + limit_release * (limit_gain - 1.));
                    gain *= limit_gain;
                }
                for v in frame.iter_mut() {
                    *v *= gain;
                }
                sink(frame)?;
                pos += 1;
            }
        }
        Ok(())
    }

    /// Re-evaluate the mix and compare samples without creating a second file.
    pub fn compare_pcm(
        &mut self,
        output: &mut Wav,
        cuts: &[Interval],
        master: &Master,
        gain_db: f64,
    ) -> Result<bool> {
        output.reader.seek(0)?;
        let mut samples = output.reader.samples::<i16>();
        let scale = 32768. * linear(gain_db);
        let mut matches = true;
        self.process(cuts, master, |frame| {
            for value in frame {
                let actual = samples.next().ok_or(invalid("short output"))??;
                matches &= actual == (value * scale).round() as i16;
            }
            Ok(())
        })?;
        Ok(matches && samples.next().is_none())
    }

    pub fn measure_edit(&mut self, cuts: &[Interval], master: &Master) -> Result<Loudness> {
        let mut meter = Meter::new(self.info.sample_rate, self.info.channels)?;
        self.process(cuts, master, |frame| meter.push(frame))?;
        meter.finish()
    }

    /// Measure the same 16-bit samples as write_master without creating a file.
    pub fn measure_master_output(
        &mut self,
        cuts: &[Interval],
        master: &Master,
        trim_db: f64,
    ) -> Result<(Loudness, u64)> {
        if !trim_db.is_finite() {
            return Err(invalid("invalid final gain"));
        }
        let mut meter = Meter::new(self.info.sample_rate, self.info.channels)?;
        let scale = linear(trim_db) * 32768.;
        let mut clipped = 0;
        self.process(cuts, master, |frame| {
            let mut pcm = [0.; 2];
            for (i, v) in frame.iter().enumerate() {
                pcm[i] = f64::from(quantize(*v, scale, &mut clipped)) / 32768.;
            }
            meter.push(&pcm[..frame.len()])
        })?;
        Ok((meter.finish()?, clipped))
    }

    pub fn write_master<W: Write + Seek>(
        &mut self,
        output: W,
        cuts: &[Interval],
        master: &Master,
        trim_db: f64,
    ) -> Result<RenderStats> {
        if !trim_db.is_finite() {
            return Err(invalid("invalid final gain"));
        }
        let frames = self.output_frames(cuts)?;
        let spec = WavSpec {
            channels: self.info.channels,
            sample_rate: self.info.sample_rate,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let mut writer = WavWriter::new(BufWriter::new(output), spec)?;
        let mut peak = 0u16;
        let mut clipped_samples = 0;
        let trim = linear(trim_db) * 32768.;
        self.process(cuts, master, |frame| {
            for v in frame {
                let sample = quantize(*v, trim, &mut clipped_samples);
                peak = peak.max(sample.unsigned_abs());
                writer.write_sample(sample)?;
            }
            Ok(())
        })?;
        writer.finalize()?;
        Ok(RenderStats {
            frames,
            peak_dbfs: super::dbfs(peak as f64 / 32768.),
            clipped_samples,
        })
    }
}
