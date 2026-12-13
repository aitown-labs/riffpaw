//! Edits refer to one-based positions in the original transcript, never to
//! renumbered output captions. Text is data, never a filter expression.
use crate::{fail, plan::Range, read_text, source, Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

#[derive(Deserialize, Serialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    pub range_ms: Range,
    pub text: String,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transcript {
    pub cues: Option<Vec<Cue>>,
    pub srt: Option<String>,
    pub window_ms: Option<Range>,
    #[serde(default)]
    pub drop: Option<Vec<usize>>,
    pub keep_only: Option<Vec<usize>>,
    #[serde(default)]
    pub protect: Vec<usize>,
    #[serde(default)]
    pub dedupe_adjacent: bool,
    #[serde(default)]
    pub allow_speech_edits: bool,
    pub subtitles: Option<String>,
    #[serde(skip)]
    pub dest: Option<PathBuf>,
}

pub struct Selection<'a> {
    pub base: Vec<Range>,
    pub kept: Vec<(usize, &'a Cue)>,
    removed: Vec<usize>,
}

fn invalid(msg: &str) -> Error {
    Error::new("invalid_transcript", msg.into())
}

fn timestamp(s: &str) -> Result<u64> {
    let bad = || invalid("Use HH:MM:SS,mmm in SRT timings");
    let fields: Vec<_> = s.split([':', ',']).collect();
    if fields.len() != 4
        || s.as_bytes().get(8) != Some(&b',')
        || s.as_bytes().get(2) != Some(&b':')
        || s.as_bytes().get(5) != Some(&b':')
        || s.len() != 12
    {
        return Err(bad());
    }
    let mut n = [0u64; 4];
    for (i, v) in fields.iter().enumerate() {
        if !v.bytes().all(|c| c.is_ascii_digit()) {
            return Err(bad());
        }
        n[i] = v.parse().map_err(|_| bad())?;
    }
    if n[1] > 59 || n[2] > 59 {
        return Err(bad());
    }
    Ok(((n[0] * 60 + n[1]) * 60 + n[2]) * 1000 + n[3])
}

fn stamp(t: u64) -> String {
    format!(
        "{:02}:{:02}:{:02},{:03}",
        t / 3600000,
        (t / 60000) % 60,
        (t / 1000) % 60,
        t % 1000
    )
}

fn validate(cues: &[Cue], duration: u64) -> Result<()> {
    if !(1..=20000).contains(&cues.len()) {
        return Err(invalid("Provide 1 to 20000 timed cues"));
    }
    let mut last = 0;
    for (i, c) in cues.iter().enumerate() {
        let [a, b] = c.range_ms;
        if a < last
            || a >= b
            || b > duration
            || b >= 360_000_000
            || c.text.len() > 4096
            || c.text.trim().is_empty()
            || c.text.contains("-->")
            || c.text.lines().any(|s| s.trim().is_empty())
            || c.text.ends_with('\n')
            || c.text
                .chars()
                .any(|v| v.is_control() && v != '\n' && v != '\t')
        {
            return Err(invalid(&format!("Cue {} requires ordered, non-overlapping times inside the source and nonempty text",i+1)));
        }
        last = b;
    }
    Ok(())
}

pub(crate) fn read_srt(path: &Path) -> Result<Vec<Cue>> {
    let raw = read_text(std::fs::File::open(source(path)?)?)?.replace("\r\n", "\n");
    let mut cues = Vec::new();
    for block in raw.trim_start_matches('\u{feff}').split("\n\n") {
        let block = block.trim_matches('\n');
        if block.trim().is_empty() {
            continue;
        }
        let mut lines = block.splitn(3, '\n');
        let number = lines.next().unwrap_or_default().trim();
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid("Expected a numbered SRT block"));
        }
        let (start, end) = lines
            .next()
            .and_then(|l| l.split_once("-->"))
            .ok_or_else(|| invalid("Expected an SRT timing line"))?;
        let text = lines.next().ok_or_else(|| invalid("Missing cue text"))?;
        if text.lines().any(|line| line.contains("-->")) {
            return Err(invalid("Separate SRT cues with a blank line"));
        }
        cues.push(Cue {
            range_ms: [timestamp(start.trim())?, timestamp(end.trim())?],
            text: text.to_owned(),
        });
        if cues.len() > 20000 {
            return Err(invalid("Too many cues"));
        }
    }
    validate(&cues, u64::MAX)?;
    Ok(cues)
}

pub fn inspect(path: &Path) -> Result<Value> {
    let cues = read_srt(path)?;
    Ok(json!({"ok":true,"count":cues.len(),"cues":cues}))
}

impl Transcript {
    pub fn load(&mut self, base: &Path, verify: bool) -> Result<()> {
        match (&self.srt, &self.cues) {
            (Some(file), None) => self.cues = Some(read_srt(&base.join(file))?),
            (None, Some(_)) => {}
            _ => return Err(invalid("Choose either cues or srt")),
        }
        if let Some(file) = &self.subtitles {
            let path = base.join(file);
            if path.extension().is_none_or(|s| s != "srt")
                || !path.parent().is_some_and(Path::is_dir)
            {
                return fail(
                    "invalid_subtitles",
                    "Choose an .srt output in an existing directory",
                );
            }
            if verify && (!path.is_file() || path.is_symlink()) {
                return fail(
                    "missing_subtitles",
                    "Verification requires a regular subtitle file",
                );
            }
            if verify {
                if let Some(input) = &self.srt {
                    if crate::same_file(&base.join(input), &path)? {
                        return fail(
                            "invalid_subtitles",
                            "Input and output subtitles must be distinct",
                        );
                    }
                }
            }
            if !verify && path.symlink_metadata().is_ok() {
                return fail("output_exists", "Choose a new subtitle path");
            }
            self.dest = Some(path);
        }
        Ok(())
    }

    /// Clip to a single explicit source window, retaining the original cue IDs
    /// and any gaps. This is the only edit that may shorten a retained cue.
    pub fn window(&self, range: Range, duration: u64) -> Result<Captions> {
        let [start, end] = range;
        if start >= end || end > duration {
            return Err(invalid(
                "window_ms must be a positive range within the source",
            ));
        }
        if self.drop.is_some()
            || self.keep_only.is_some()
            || self.dedupe_adjacent
            || self.allow_speech_edits
        {
            return fail(
                "conflicting_edits",
                "Use window_ms without transcript selection or deduplication",
            );
        }
        let mut selection = self.select(duration, false)?;
        let protected: BTreeSet<_> = self.protect.iter().copied().collect();
        let mut clipped = Vec::new();
        let mut adjusted = Vec::new();
        for (id, cue) in selection.kept {
            let [a, b] = cue.range_ms;
            if (a < start || b > end) && protected.contains(&id) {
                return fail(
                    "protected_cue",
                    "window_ms must fully contain each protected cue",
                );
            }
            if a >= end || b <= start {
                selection.removed.push(id);
                continue;
            }
            let range_ms = [a.max(start), b.min(end)];
            if range_ms != cue.range_ms {
                clipped.push(id);
            }
            adjusted.push((
                id,
                Cue {
                    range_ms,
                    text: cue.text.clone(),
                },
            ));
        }
        if adjusted.is_empty() {
            return fail("empty_edit", "No caption overlaps window_ms");
        }
        let windowed = Selection {
            base: vec![range],
            kept: adjusted.iter().map(|(i, c)| (*i, c)).collect(),
            removed: selection.removed,
        };
        let mut result = windowed.captions(&[range], &self.subtitles)?;
        result.summary["clipped"] = json!(clipped);
        Ok(result)
    }

    pub fn select(&self, duration: u64, dedupe: bool) -> Result<Selection<'_>> {
        let cues = self
            .cues
            .as_deref()
            .ok_or_else(|| invalid("Missing transcript"))?;
        validate(cues, duration)?;
        let ids = |items: &[usize]| -> Result<BTreeSet<usize>> {
            let set: BTreeSet<_> = items.iter().copied().collect();
            if set.len() != items.len()
                || set.contains(&0)
                || set.last().is_some_and(|&i| i > cues.len())
            {
                return Err(invalid("Use unique, one-based cue positions in range"));
            }
            Ok(set)
        };
        let mut removed = ids(self.drop.as_deref().unwrap_or_default())?;
        let protected = ids(&self.protect)?;
        if let Some(only) = &self.keep_only {
            if self.drop.is_some() {
                return fail("conflicting_edits", "Choose keep_only or drop");
            }
            let chosen = ids(only)?;
            removed.extend((1..=cues.len()).filter(|n| !chosen.contains(n)));
        }
        if !protected.is_disjoint(&removed) {
            return fail("protected_cue", "A required cue was selected for removal");
        }
        if dedupe && self.dedupe_adjacent {
            let mut previous = None;
            for (index, cue) in cues.iter().enumerate() {
                let id = index + 1;
                if removed.contains(&id) {
                    previous = None;
                    continue;
                }
                if previous == Some(cue.text.trim()) && !protected.contains(&id) {
                    removed.insert(id);
                }
                previous = Some(cue.text.trim());
            }
        }
        let mut kept = Vec::new();
        let mut base = Vec::new();
        let mut cursor = 0;
        for (i, cue) in cues.iter().enumerate() {
            let [a, b] = cue.range_ms;
            if removed.contains(&(i + 1)) {
                if self.keep_only.is_none() && a > cursor {
                    base.push([cursor, a]);
                }
                cursor = b;
            } else {
                kept.push((i + 1, cue));
                if self.keep_only.is_some() {
                    if let Some(last) = base.last_mut().filter(|r| r[1] == a) {
                        last[1] = b;
                    } else {
                        base.push([a, b]);
                    }
                }
            }
        }
        if kept.is_empty() {
            return fail("empty_edit", "Keep at least one cue");
        }
        if self.keep_only.is_none() && cursor < duration {
            base.push([cursor, duration]);
        }
        if base.len() > 128 {
            return fail("clip_count", "Use at most 128 retained clips");
        }
        Ok(Selection {
            base,
            kept,
            removed: removed.into_iter().collect(),
        })
    }
}

// Intersect two ordered timelines, translating between the source clock
// and the continuous clock after explicit deletions. Never bridge a deletion.
pub fn translate(base: &[Range], ranges: &[Range], to_source: bool) -> Vec<Range> {
    let (mut elapsed, mut i) = (0, 0);
    let mut out = Vec::new();
    for &[a, b] in base {
        let (from, to) = if to_source {
            (elapsed, a)
        } else {
            (a, elapsed)
        };
        let limit = from + (b - a);
        while i < ranges.len() && ranges[i][0] < limit {
            let [x, y] = ranges[i];
            let l = x.max(from);
            let r = y.min(limit);
            if l < r {
                out.push([to + (l - from), to + (r - from)]);
            }
            if y > limit {
                break;
            }
            i += 1;
        }
        elapsed += b - a;
    }
    out
}

pub struct Captions {
    pub summary: Value,
    pub body: String,
}

impl Selection<'_> {
    pub fn captions(&self, cuts: &[Range], output: &Option<String>) -> Result<Captions> {
        let (mut pos, mut offset) = (0, 0);
        let mut mapped = vec![];
        let mut body = String::new();
        for &(id, cue) in &self.kept {
            let [a, b] = cue.range_ms;
            while pos < cuts.len() && cuts[pos][1] <= a {
                offset += cuts[pos][1] - cuts[pos][0];
                pos += 1;
            }
            if pos == cuts.len() || a < cuts[pos][0] || b > cuts[pos][1] {
                return fail("caption_cut", format!("Cue {id} would be truncated"));
            }
            let start = offset + (a - cuts[pos][0]);
            let end = start + (b - a);
            mapped.push(json!({"source_index":id,"range_ms":[start,end],"text":cue.text}));
            body.push_str(&format!(
                "{}\n{} --> {}\n{}\n\n",
                mapped.len(),
                stamp(start),
                stamp(end),
                cue.text
            ));
        }
        Ok(Captions {
            summary: json!({"count":mapped.len(),"removed":self.removed,"cues":mapped,"subtitles":output}),
            body,
        })
    }
}
