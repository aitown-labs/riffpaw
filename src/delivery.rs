//! Publish only after verifying media. Stage both files next to their
//! destinations. No existing file is replaced, including on a late race.
use crate::{fail, read_text, source, Error, Result};
use serde_json::{json, Value};
#[cfg(any(unix, test))]
use std::fs;
use std::{fs::File, io::Write, path::Path};
use tempfile::NamedTempFile;

#[derive(PartialEq, Clone, Copy)]
pub enum Mode {
    Plan,
    Render,
    Verify,
}

pub struct Delivery<'a> {
    pub dest: &'a Path,
    pub dir: &'a Path,
    pub mode: Mode,
    pub subtitles: Option<&'a Path>,
}

impl Delivery<'_> {
    pub fn finish(
        &self,
        media: Option<NamedTempFile>,
        body: Option<&str>,
        report: &mut Value,
    ) -> Result<()> {
        let publish =
            |err: tempfile::PersistError| Error::new("publish_failed", err.error.to_string());
        let mut staged = None;
        if let Some(path) = self.subtitles {
            let text =
                body.ok_or_else(|| Error::new("invalid_subtitles", "No timed text".into()))?;
            if media.is_some() {
                let mut file = NamedTempFile::new_in(path.parent().unwrap())?;
                file.write_all(text.as_bytes())?;
                file.flush()?;
                staged = Some((file, path));
            } else if read_text(File::open(source(path)?)?)? != text {
                return fail("subtitle_mismatch", "Subtitles differ from the planned SRT");
            }
            report["verified"]
                .as_array_mut()
                .unwrap()
                .push(json!("subtitles"));
        }
        if let Some(file) = media {
            if let Some((sidecar, path)) = staged {
                let owned = sidecar.persist_noclobber(path).map_err(publish)?;
                if let Err(err) = file.persist_noclobber(self.dest) {
                    rollback(&owned, path)?;
                    return Err(publish(err));
                }
            } else {
                file.persist_noclobber(self.dest).map_err(publish)?;
            }
            report["status"] = json!("rendered");
        } else {
            report["status"] = json!("verified");
        }
        Ok(())
    }
}

fn rollback(owned: &File, path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let same_file = matches!(
            (owned.metadata(), fs::symlink_metadata(path)),
            (Ok(before), Ok(now)) if before.dev() == now.dev() && before.ino() == now.ino()
        );
        if same_file && fs::remove_file(path).is_ok() {
            return Ok(());
        }
    }
    #[cfg(windows)]
    if crate::windows::remove_owned(owned, path).unwrap_or(false) {
        return Ok(());
    }
    #[cfg(not(any(unix, windows)))]
    let _ = (owned, path);
    fail(
        "partial_publish",
        "Media publication failed. Check both media and subtitle paths before retrying",
    )
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;

    #[test]
    fn rollback_reports_missing_or_replaced_sidecar() {
        let tmp = tempfile::tempdir().unwrap();
        let sub = tmp.path().join("out.srt");
        let owned = File::create_new(&sub).unwrap();
        fs::rename(&sub, tmp.path().join("moved.srt")).unwrap();
        assert_eq!(rollback(&owned, &sub).unwrap_err().code, "partial_publish");
        fs::write(&sub, b"new owner").unwrap();
        assert_eq!(rollback(&owned, &sub).unwrap_err().code, "partial_publish");
        assert_eq!(fs::read(&sub).unwrap(), b"new owner");
    }

    #[cfg(windows)]
    #[test]
    fn rollback_preserves_captions_when_delete_access_is_denied() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
        let tmp = tempfile::tempdir().unwrap();
        let sub = tmp.path().join("busy.srt");
        let owned = File::create_new(&sub).unwrap();
        // This independent reader permits reads and writes but prevents deletion.
        let reader = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&sub)
            .unwrap();
        assert_eq!(rollback(&owned, &sub).unwrap_err().code, "partial_publish");
        assert!(sub.is_file());
        drop(reader);
        rollback(&owned, &sub).unwrap();
        drop(owned);
        assert!(!sub.exists());
    }

    #[test]
    fn late_media_collision_rolls_back_only_new_captions() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("out.wav");
        let sub = tmp.path().join("out.srt");
        let delivery = Delivery {
            dest: &dest,
            dir: tmp.path(),
            mode: Mode::Render,
            subtitles: Some(&sub),
        };
        fs::write(&dest, b"someone else's file").unwrap();
        let file = NamedTempFile::new_in(tmp.path()).unwrap();
        let mut report = json!({"verified":[]});
        let err = delivery
            .finish(Some(file), Some("captions"), &mut report)
            .unwrap_err();
        assert_eq!(err.code, "publish_failed");
        assert!(!sub.exists());
        assert_eq!(fs::read(&dest).unwrap(), b"someone else's file");
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    }
}
