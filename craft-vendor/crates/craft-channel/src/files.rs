//! `files@0` (draft): what an add-in with files of its own asks of the host.
//!
//! | method | kind | direction |
//! |---|---|---|
//! | `files.open` | request | add-in -> host: the user picks a file to open ([`Open`] -> [`Picked`]) |
//! | `files.save` | request | add-in -> host: the user picks where to save ([`Save`] -> [`Picked`]) |
//! | `files.insert` | request | add-in -> host: put a STEP file into the open design ([`Insert`] -> `{}`) |
//! | `files.unsaved` | notify | add-in -> host: whether it holds work that is not saved ([`Unsaved`]) |
//!
//! The dialogs are the host's own, over its window. The add-in reads and writes the file itself.
//! A host answers the requests only while a workspace of the add-in is open, and says no with a
//! `files.*` refusal ([`NOT_SHOWN`], [`BUSY`], [`NOT_INSERTED`]).
//!
//! The host does not stop a program that has unsaved work because it is not used, and asks the
//! user before it closes over it. That is no substitute for a recovery copy: a program can still
//! end without warning, with the computer for one.

use serde::{Deserialize, Serialize};

pub const NAME: &str = "files";
pub const MAJOR: u32 = 0;
pub const MINOR: u32 = 0;

pub const OPEN: &str = "files.open";
pub const SAVE: &str = "files.save";
pub const INSERT: &str = "files.insert";
pub const UNSAVED: &str = "files.unsaved";

/// The requests a host that offers `files@0` serves.
pub const REQUESTS: [&str; 3] = [OPEN, SAVE, INSERT];

/// Refusal codes: no workspace of the add-in is open; the host is in the middle of a file
/// operation or another question; the file was not put into the design.
pub const NOT_SHOWN: &str = "files.not_shown";
pub const BUSY: &str = "files.busy";
pub const NOT_INSERTED: &str = "files.not_inserted";

pub const MAX_EXTENSIONS: usize = 32;
/// The longest label, file name or extension, in characters.
pub const MAX_NAME: usize = 255;
pub const MAX_EXTENSION: usize = 32;
/// The longest path, in characters.
pub const MAX_PATH: usize = 32_767;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Open {
    /// What the files are, for the dialog's list of types.
    pub label: String,
    /// Their extensions, without the dot.
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Save {
    /// The file name offered, with its extension.
    pub name: String,
    /// The extensions it can be saved with, without the dot; the first is the usual one.
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Picked {
    /// The whole path; absent when the user closed the dialog without picking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Insert {
    /// The whole path of a STEP file. The host has read it when it answers.
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Unsaved {
    /// What is not saved, as the user knows it (a file's name); absent when everything is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub what: Option<String>,
}

fn text(what: &str, s: &str, most: usize) -> Result<(), String> {
    match s.chars().count() {
        0 => Err(format!("{what} is empty")),
        n if n > most => Err(format!("{what} has {n} characters (at most {most})")),
        _ if s.chars().any(char::is_control) => Err(format!("{what} has a control character")),
        _ => Ok(()),
    }
}

fn extensions(list: &[String]) -> Result<(), String> {
    if list.is_empty() || list.len() > MAX_EXTENSIONS {
        return Err(format!("{} extensions (1 to {MAX_EXTENSIONS})", list.len()));
    }
    for e in list {
        text("an extension", e, MAX_EXTENSION)?;
        // A dot inside is fine (`step.gz`); a separator or a pattern would leave the dialog's hands.
        if e.starts_with('.') || !e.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-')) {
            return Err(format!("`{e}` is not an extension without its dot"));
        }
    }
    Ok(())
}

impl Open {
    pub fn check(&self) -> Result<(), String> {
        text("the label", &self.label, MAX_NAME)?;
        extensions(&self.extensions)
    }
}

impl Save {
    pub fn check(&self) -> Result<(), String> {
        text("the name", &self.name, MAX_NAME)?;
        // A folder in it would put the dialog somewhere the user did not choose.
        if self.name.contains(['/', '\\']) {
            return Err("the name has a folder in it".into());
        }
        extensions(&self.extensions)
    }
}

impl Insert {
    pub fn check(&self) -> Result<(), String> {
        text("the path", &self.path, MAX_PATH)
    }
}

impl Unsaved {
    /// `what` as the wire takes it: a long name is cut, and one that is empty is still something.
    pub fn of(what: Option<&str>) -> Self {
        let named = |what: &str| {
            let what: String = what.trim().chars().map(|c| if c.is_control() { ' ' } else { c }).take(MAX_NAME).collect();
            if what.is_empty() { "unsaved work".to_owned() } else { what }
        };
        Self { what: what.map(named) }
    }

    pub fn check(&self) -> Result<(), String> {
        self.what.as_ref().map_or(Ok(()), |w| text("what is not saved", w, MAX_NAME))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_dialog_is_given_is_checked() {
        let open = |label: &str, ext: &[&str]| Open { label: label.into(), extensions: ext.iter().map(|e| (*e).to_owned()).collect() }.check();
        assert_eq!(open("Drawings", &["dxf", "step.gz"]), Ok(()));
        for (label, ext, says) in [
            ("", &["dxf"][..], "label is empty"),
            ("D", &[], "0 extensions"),
            ("D", &[".dxf"], "without its dot"),
            ("D", &["*"], "without its dot"),
            ("D", &["a/b"], "without its dot"),
        ] {
            let e = open(label, ext).unwrap_err();
            assert!(e.contains(says), "{e} should say {says}");
        }
        let save = |name: &str| Save { name: name.into(), extensions: vec!["dxf".into()] }.check();
        assert_eq!(save("Étagère 2.dxf"), Ok(()));
        assert!(save("../plan.dxf").unwrap_err().contains("folder"));
        assert!(save("a\\plan.dxf").unwrap_err().contains("folder"));
        assert!(save("plan\n.dxf").unwrap_err().contains("control"));
        assert!(save(&"x".repeat(MAX_NAME + 1)).unwrap_err().contains("at most"));
    }

    #[test]
    fn nothing_picked_and_nothing_unsaved_are_empty_objects() {
        assert_eq!(serde_json::to_string(&Picked::default()).unwrap(), "{}");
        assert_eq!(serde_json::to_string(&Unsaved::default()).unwrap(), "{}");
        assert!(Unsaved { what: Some(String::new()) }.check().is_err());
        assert_eq!(Unsaved::of(None).what, None);
        for what in ["", "  ", "a\nb.nc", "Part.nc", "x".repeat(MAX_NAME + 9).as_str()] {
            let unsaved = Unsaved::of(Some(what));
            assert!(unsaved.what.is_some() && unsaved.check().is_ok(), "{unsaved:?}");
        }
    }
}
