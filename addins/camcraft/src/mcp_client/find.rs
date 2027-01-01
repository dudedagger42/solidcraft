//! Where the user's CamCraft is: the program the person agreed to, as it was then, or the one where
//! CamCraft's installer puts it. A wrong path is said, not skipped. PATH is not searched: any program can
//! put its folder there, and nobody would have agreed to what is found in it.

use std::fs::File;
use std::path::{Path, PathBuf};

use craft_addin::craft_channel::auth::to_hex;
use sha2::{Digest, Sha256};

use crate::trouble::Trouble;

/// The parts of this PC that decide the search, so a test can give its own.
#[derive(Debug, Clone, Default)]
pub struct Places {
    pub os: String,
    pub local_app_data: Option<PathBuf>,
    pub program_files: Option<PathBuf>,
    pub home: Option<PathBuf>,
}

impl Places {
    pub fn here() -> Self {
        let var = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty());
        Self {
            os: std::env::consts::OS.to_owned(),
            local_app_data: var("LOCALAPPDATA").map(PathBuf::from),
            program_files: var("ProgramFiles").map(PathBuf::from),
            home: var("HOME").map(PathBuf::from),
        }
    }

    fn file_name(&self) -> &'static str {
        if self.os == "windows" { "camcraft-cli.exe" } else { "camcraft-cli" }
    }

    /// Every place looked at, in order.
    pub fn candidates(&self) -> Vec<PathBuf> {
        let name = self.file_name();
        let mut out = Vec::new();
        match self.os.as_str() {
            "windows" => {
                out.extend(self.local_app_data.iter().map(|d| d.join("Programs").join("camcraft").join(name)));
                out.extend(self.program_files.iter().map(|d| d.join("camcraft").join(name)));
            }
            "macos" => {
                let inside = |apps: PathBuf| apps.join("CamCraft.app").join("Contents").join("MacOS").join(name);
                out.push(inside(PathBuf::from("/Applications")));
                out.extend(self.home.iter().map(|h| inside(h.join("Applications"))));
            }
            _ => out.push(PathBuf::from("/usr/lib/camcraft").join(name)),
        }
        out
    }
}

/// The program the person agreed to: where it is, and what it was then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowed {
    pub path: PathBuf,
    /// The file's SHA-256 in hex.
    pub sha256: String,
}

impl Allowed {
    /// The program at `path` as it is now. While the file that comes back is open, Windows lets nobody
    /// write to it or take its place.
    pub fn now(path: &Path, places: &Places) -> Result<(Self, File), Trouble> {
        let path = check(path, places)?;
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 1); // FILE_SHARE_READ
        let mut hash = Sha256::new();
        let file = options.open(&path).and_then(|mut file| std::io::copy(&mut file, &mut hash).map(|_| file));
        let file = file.map_err(|e| Trouble::ours(format!("The CamCraft program cannot be read: {} ({e})", path.display())))?;
        Ok((Self { path, sha256: to_hex(&hash.finalize()) }, file))
    }
}

/// The program to start.
pub fn find(setting: Option<&Path>, places: &Places) -> Result<PathBuf, Trouble> {
    if let Some(p) = setting {
        return check(p, places);
    }
    places.candidates().into_iter().find(|p| p.is_file()).ok_or_else(|| {
        Trouble::ours(
            "CamCraft 0.34 or newer isn't installed on this PC. Without it only the demo works: Demo on the Actions tab shows a job with made-up data. Get CamCraft from its own releases page. If it is somewhere else, type the path of its camcraft-cli program in the CamCraft job panel.",
        )
    })
}

/// Whether the user's own path can be CamCraft's command-line program: by its name, as nothing can be
/// asked of it before it runs ([`super::Client::start`] then checks what it answers).
pub fn check(p: &Path, places: &Places) -> Result<PathBuf, Trouble> {
    let shown = p.display();
    if !p.is_absolute() {
        return Err(Trouble::ours(format!("The CamCraft path in the settings is not a full path: {shown}")));
    }
    if !p.is_file() {
        return Err(Trouble::ours(format!("There is no program at the CamCraft path in the settings: {shown}")));
    }
    let name = places.file_name();
    let named = p.file_name().and_then(|n| n.to_str()).is_some_and(|n| if places.os == "windows" { n.eq_ignore_ascii_case(name) } else { n == name });
    if !named {
        return Err(Trouble::ours(format!("The CamCraft path must name {name}: {shown}")));
    }
    Ok(p.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_looks_where_camcraft_is_installed_and_nowhere_else() {
        let p = Places { os: "windows".into(), local_app_data: Some("L".into()), program_files: Some("P".into()), home: None };
        let all = p.candidates();
        assert_eq!(all.first(), Some(&PathBuf::from("L").join("Programs").join("camcraft").join("camcraft-cli.exe")));
        assert_eq!(all.get(1), Some(&PathBuf::from("P").join("camcraft").join("camcraft-cli.exe")));
        assert_eq!(all.len(), 2, "a camcraft-cli that only PATH leads to is not started unasked");
    }

    #[test]
    fn a_wrong_setting_is_said_and_not_skipped() {
        let missing = std::env::temp_dir().join("no-camcraft-here").join("camcraft-cli.exe");
        let e = find(Some(&missing), &Places::here()).unwrap_err();
        assert!(e.text().contains("There is no program"), "{e}");
        let e = find(Some(Path::new("camcraft-cli.exe")), &Places::here()).unwrap_err();
        assert!(e.text().contains("not a full path"), "{e}");
    }

    #[test]
    fn only_camcrafts_own_program_name_is_taken() {
        let dir = std::env::temp_dir().join(format!("camcraft-addin-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let windows = Places { os: "windows".into(), ..Places::default() };
        for name in ["CamCraft-CLI.exe", "other.exe", "camcraft-cli.bat", "camcraft-cli"] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        assert!(check(&dir.join("CamCraft-CLI.exe"), &windows).is_ok());
        for name in ["other.exe", "camcraft-cli.bat", "camcraft-cli"] {
            assert!(check(&dir.join(name), &windows).unwrap_err().text().contains("must name camcraft-cli.exe"), "{name}");
        }
        assert!(check(&dir.join("camcraft-cli"), &Places { os: "linux".into(), ..Places::default() }).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn nothing_found_says_what_to_install() {
        let e = find(None, &Places { os: "windows".into(), ..Places::default() }).unwrap_err();
        assert!(e.text().contains("0.34"), "{e}");
    }
}
