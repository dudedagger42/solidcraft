//! What the add-in needs from SolidCraft that the host cannot do yet.
//!
//! Today an add-in can only answer the host and send it notifications; it cannot ask for anything.
//! Two requests are missing: a STEP file of the design as it is now, and a save dialog. [`HostFiles`]
//! is the seam: [`TypedPaths`] stands in by taking the paths the user types, until they exist.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::trouble::Trouble;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Save {
    /// The CamCraft job, a `.cc` file.
    Job,
    /// The G-code file CamCraft writes.
    Gcode,
}

/// The two requests, as the add-in would use them.
pub trait HostFiles: Send {
    /// `design.export`: the body as it is at `revision`, unsaved edits included, as a STEP file.
    fn export_step(&mut self, body: &str, revision: u64) -> Result<PathBuf, Trouble>;

    /// `files.choose_save`: where the user wants the file. The add-in passes the path on to
    /// CamCraft and never writes there itself.
    fn choose_save(&mut self, what: Save) -> Result<PathBuf, Trouble>;

    /// Whether the user has to type the paths because the host cannot ask for them.
    fn typed(&mut self) -> Option<&mut TypedPaths> {
        None
    }

    fn typed_now(&self) -> Option<&TypedPaths> {
        None
    }
}

/// STUB. Paths typed in the job panel or given as command parameters.
///
/// It cannot know that the STEP file is the current design. It refuses the one case it can see: the
/// design changed and the file did not.
#[derive(Debug, Default)]
pub struct TypedPaths {
    pub step: String,
    pub job: String,
    pub gcode: String,
    /// Path, time and size of the last file used, and the revision it was used for.
    used: Option<(PathBuf, Option<SystemTime>, u64, u64)>,
}

/// A typed path; Windows' "Copy as path" puts quotes around it.
fn full_path(text: &str, what: &str) -> Result<PathBuf, Trouble> {
    let text = text.trim().trim_matches('"');
    if text.is_empty() {
        return Err(Trouble::ours(format!("Type the path of {what} in the CamCraft job panel first. SolidCraft cannot give it to the add-in yet.")));
    }
    let p = PathBuf::from(text);
    if p.is_absolute() { Ok(p) } else { Err(Trouble::ours(format!("The path of {what} is not a full path: {text}"))) }
}

/// The endings CamCraft's posts write, and the usual ones of other controls. No design, part or job
/// has one of them; other files may (`.h`, `.iso`), so the confirm says when a file goes that was not written here.
const GCODE_ENDINGS: &[&str] = &["nc", "ngc", "cnc", "tap", "gcode", "mpf", "iso", "eia", "min", "h", "mmg", "agie"];

fn has_ending(p: &Path, endings: &[&str]) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| endings.iter().any(|w| e.eq_ignore_ascii_case(w)))
}

impl HostFiles for TypedPaths {
    fn export_step(&mut self, _body: &str, revision: u64) -> Result<PathBuf, Trouble> {
        let p = full_path(&self.step, "the part's STEP file")?;
        if !has_ending(&p, &["step", "stp"]) {
            return Err(Trouble::ours(format!("The part must be a STEP file (.step or .stp): {}", p.display())));
        }
        let meta = std::fs::metadata(&p).map_err(|e| Trouble::ours(format!("The part's STEP file cannot be read: {} ({e})", p.display())))?;
        let (time, size) = (meta.modified().ok(), meta.len());
        if let Some((path, t, s, r)) = &self.used
            && (path, t, *s) == (&p, &time, size)
            && *r != revision
        {
            return Err(Trouble::ours(
                "The design changed, but the STEP file is still the one imported before. Export the body as STEP again first.",
            ));
        }
        self.used = Some((p.clone(), time, size, revision));
        Ok(p)
    }

    fn choose_save(&mut self, what: Save) -> Result<PathBuf, Trouble> {
        match what {
            Save::Job => {
                let p = full_path(&self.job, "the CamCraft job file")?;
                if has_ending(&p, &["cc"]) { Ok(p) } else { Err(Trouble::ours(format!("The CamCraft job file must end in .cc: {}", p.display()))) }
            }
            Save::Gcode => {
                let p = full_path(&self.gcode, "the G-code file")?;
                // A post replaces the file, so a path typed into the wrong field must not cost a design, the part or the job.
                if has_ending(&p, GCODE_ENDINGS) {
                    return Ok(p);
                }
                let list = GCODE_ENDINGS.join(", .");
                Err(Trouble::ours(format!("The G-code file must have one of these endings: .{list}. This one has not: {}", p.display())))
            }
        }
    }

    fn typed(&mut self) -> Option<&mut TypedPaths> {
        Some(self)
    }

    fn typed_now(&self) -> Option<&TypedPaths> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_paths_are_checked_and_an_old_step_file_is_not_taken_for_a_new_design() {
        let dir = std::env::temp_dir().join(format!("camcraft-addin-typed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let step = dir.join("part.step");
        std::fs::write(&step, "one").unwrap();
        let mut t = TypedPaths::default();
        assert!(t.export_step("Part", 1).unwrap_err().text().contains("Type the path"));
        t.step = "part.step".into();
        assert!(t.export_step("Part", 1).unwrap_err().text().contains("not a full path"));
        t.step = format!("\"{}\"", step.display());
        assert_eq!(t.export_step("Part", 1).unwrap(), step);
        assert_eq!(t.export_step("Part", 1).unwrap(), step, "the same revision may be imported again");
        assert!(t.export_step("Part", 2).unwrap_err().text().contains("Export the body"));
        std::fs::write(&step, "another").unwrap();
        assert!(t.export_step("Part", 2).is_ok());
        t.job = dir.join("job.nc").display().to_string();
        assert!(t.choose_save(Save::Job).unwrap_err().text().contains(".cc"));
        for (file, ok) in
            [("out.nc", true), ("OUT.TAP", true), ("part.step", false), ("part.sc", false), ("job.cc", false), ("notes.txt", false), ("out", false)]
        {
            t.gcode = dir.join(file).display().to_string();
            let answer = t.choose_save(Save::Gcode);
            assert_eq!(answer.is_ok(), ok, "{file}: {answer:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
