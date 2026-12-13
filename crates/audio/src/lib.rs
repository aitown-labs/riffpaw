//! Bounded-memory PCM WAV editing. A frame contains one sample per channel.
mod hum;
mod master;
pub use master::{Compressor, EqBand, Master, Track};
mod meter;
mod speech;
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
pub use meter::{Loudness, Spectrum};
use serde::Serialize;
pub use speech::speech_from_pcm;
use std::{
    fs::File,
    io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
};

pub type Interval = [u64; 2];
type Result<T> = std::result::Result<T, hound::Error>;

#[derive(Debug, Serialize)]
pub struct Info {
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: u32,
    pub duration_ms: u64,
    pub audio: &'static str,
}

#[derive(Debug, Serialize)]
pub struct Analysis {
    pub peak_dbfs: Option<f64>,
    pub rms_dbfs: Option<f64>,
    pub threshold_db: i32,
    pub min_ms: u64,
    pub pause_count: usize,
    pub pause_ms: u64,
    #[serde(skip)]
    pub pauses: Vec<Interval>,
}

#[derive(Debug, Serialize)]
pub struct RenderStats {
    pub frames: u32,
    pub clipped_samples: u64,
    pub peak_dbfs: Option<f64>,
}

pub struct Wav {
    reader: WavReader<BufReader<File>>,
    info: Info,
}

fn dbfs(amplitude: f64) -> Option<f64> {
    (amplitude > 0.0).then(|| (amplitude.log10() * 2000.0).round() / 100.0)
}
fn millis(frame: u64, rate: u32) -> u64 {
    (frame * 1000 + u64::from(rate) / 2) / u64::from(rate)
}

impl Wav {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        let mut buf = BufReader::new(file);
        let header = WavReader::new(&mut buf)?;
        let spec = header.spec();
        let frames = header.duration();
        let values = header.len();
        let audio = match (spec.sample_format, spec.bits_per_sample) {
            (SampleFormat::Int, 16) => "pcm_s16le",
            (SampleFormat::Int, 24) => "pcm_s24le",
            (SampleFormat::Int, 32) => "pcm_s32le",
            (SampleFormat::Float, 32) => "pcm_f32le",
            _ => return Err(hound::Error::Unsupported),
        };
        if !(1..=2).contains(&spec.channels)
            || !(1000..=768000).contains(&spec.sample_rate)
            || frames == 0
        {
            return Err(hound::Error::Unsupported);
        }
        // Hound seeks by valid bits. A 24-bit sample stored in 32 bits needs a different stride.
        let data_start = buf.stream_position()?;
        buf.seek(SeekFrom::Current(-4))?;
        let mut bytes = [0; 4];
        buf.read_exact(&mut bytes)?;
        let length = u64::from(u32::from_le_bytes(bytes));
        if length != u64::from(values) * u64::from(spec.bits_per_sample / 8) {
            return Err(hound::Error::Unsupported);
        }
        if data_start + length > size {
            return Err(hound::Error::FormatError("truncated WAV data"));
        }
        buf.rewind()?;
        Ok(Self {
            reader: WavReader::new(buf)?,
            info: Info {
                sample_rate: spec.sample_rate,
                channels: spec.channels,
                frames,
                duration_ms: millis(frames.into(), spec.sample_rate).max(1),
                audio,
            },
        })
    }

    pub fn info(&self) -> &Info {
        &self.info
    }

    // Resolve both boundaries from the same time origin. Preserve any partial final ms.
    fn boundary(&self, ms: u64) -> u32 {
        if ms == self.info.duration_ms {
            self.info.frames
        } else {
            ((ms * u64::from(self.info.sample_rate) + 500) / 1000) as u32
        }
    }

    fn samples(&mut self) -> Box<dyn Iterator<Item = Result<f64>> + '_> {
        let spec = self.reader.spec();
        let scale = 2f64.powi(i32::from(spec.bits_per_sample) - 1);
        let floating = spec.sample_format == SampleFormat::Float;
        // Integer and IEEE float WAVs require different hound sample types.
        if !floating {
            let values = self.reader.samples::<i32>();
            return Box::new(values.map(move |s| s.map(|v| f64::from(v) / scale)));
        }
        Box::new(self.reader.samples::<f32>().map(|s| {
            let v = s?;
            if !v.is_finite() {
                return Err(hound::Error::FormatError("non-finite sample"));
            }
            Ok(f64::from(v))
        }))
    }

    /// Confirm digital silence across all channels of a short boundary interval.
    pub fn silent_edge(&mut self, [a, b]: Interval) -> Result<bool> {
        if a >= b || b > self.info.duration_ms || b - a > 128 {
            return Ok(false);
        }
        let from = self.boundary(a);
        let n = (self.boundary(b) - from) as usize * usize::from(self.info.channels);
        self.reader.seek(from)?;
        let mut samples = self.samples();
        for _ in 0..n {
            if samples.next().transpose()? != Some(0.) {
                return Ok(false);
            }
        }
        Ok(n > 0)
    }

    /// Count a frame as quiet only if every channel is below the threshold.
    pub fn analyze(&mut self, threshold_db: i32, min_ms: u64) -> Result<Analysis> {
        if !(-100..=-5).contains(&threshold_db) || !(100..=3_600_000).contains(&min_ms) {
            return Err(hound::Error::FormatError("invalid silence parameters"));
        }
        self.reader.seek(0)?;
        let rate = self.info.sample_rate;
        let channels = self.info.channels;
        let frames = u64::from(self.info.frames);
        let min_frames = (min_ms * u64::from(rate)).div_ceil(1000);
        let threshold = 10f64.powf(f64::from(threshold_db) / 20.);
        let (mut peak, mut squares, mut quiet) = (0.0f64, 0.0, 0u64);
        let mut out = Analysis {
            peak_dbfs: None,
            rms_dbfs: None,
            threshold_db,
            min_ms,
            pause_count: 0,
            pause_ms: 0,
            pauses: vec![],
        };
        let mut samples = self.samples();
        for frame in 0..=frames {
            let mut loud = false;
            if frame < frames {
                for _ in 0..channels {
                    let v = samples
                        .next()
                        .ok_or(hound::Error::FormatError("short read"))??;
                    peak = peak.max(v.abs());
                    squares += v * v;
                    loud |= v.abs() >= threshold;
                }
            }
            if !loud && frame < frames {
                quiet += 1;
                continue;
            }
            if quiet >= min_frames {
                let interval = [millis(frame - quiet, rate), millis(frame, rate)];
                out.pause_count += 1;
                out.pause_ms += interval[1] - interval[0];
                // The CLI accepts at most 128 clips. Keep counts accurate on long files.
                if out.pauses.len() < 130 {
                    out.pauses.push(interval);
                }
            }
            quiet = 0;
        }
        out.peak_dbfs = dbfs(peak);
        out.rms_dbfs = dbfs((squares / (frames as f64 * f64::from(channels))).sqrt());
        Ok(out)
    }

    pub fn output_frames(&self, cuts: &[Interval]) -> Result<u32> {
        if !(1..=128).contains(&cuts.len()) {
            return Err(hound::Error::FormatError("invalid clip count"));
        }
        let mut total = 0u64;
        for &[a, b] in cuts {
            if a >= b || b > self.info.duration_ms {
                return Err(hound::Error::FormatError("invalid time range"));
            }
            total += u64::from(self.boundary(b) - self.boundary(a));
        }
        if total * u64::from(self.info.channels) * 2 > u64::from(u32::MAX) - 128 {
            return Err(hound::Error::FormatError("output exceeds RIFF size limit"));
        }
        Ok(total as u32)
    }

    /// Write a new signed 16-bit PCM WAV to an empty, seekable stream.
    pub fn render<W: Write + Seek>(
        &mut self,
        output: W,
        cuts: &[Interval],
        gain_db: f64,
    ) -> Result<RenderStats> {
        let frames = self.output_frames(cuts)?;
        if !(-60.0..=12.0).contains(&gain_db) {
            return Err(hound::Error::FormatError("invalid gain"));
        }
        let channels = self.info.channels;
        let gain = 32768.0 * 10f64.powf(gain_db / 20.0);
        let spec = WavSpec {
            channels,
            sample_rate: self.info.sample_rate,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let mut writer = WavWriter::new(BufWriter::new(output), spec)?;
        let mut peak = 0u16;
        let mut clipped_samples = 0u64;
        for &[a, b] in cuts {
            let start = self.boundary(a);
            let count = (self.boundary(b) - start) as usize * usize::from(channels);
            self.reader.seek(start)?;
            let mut samples = self.samples();
            for _ in 0..count {
                let value = (samples
                    .next()
                    .ok_or(hound::Error::IoError(io::ErrorKind::UnexpectedEof.into()))??
                    * gain)
                    .round();
                let sample = value as i16;
                if f64::from(sample) != value {
                    clipped_samples += 1;
                }
                peak = peak.max(sample.unsigned_abs());
                writer.write_sample(sample)?;
            }
        }
        writer.finalize()?;
        Ok(RenderStats {
            frames,
            clipped_samples,
            peak_dbfs: dbfs(f64::from(peak) / 32768.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dbfs_reference_and_digital_silence() {
        assert_eq!(dbfs(1.0), Some(0.0));
        assert_eq!(dbfs(0.5), Some(-6.02));
        assert_eq!(dbfs(0.0), None);
    }

    #[test]
    fn fractional_millisecond_rounding() {
        assert_eq!(millis(44117, 44100), 1000);
        assert_eq!(millis(44123, 44100), 1001);
    }
}
