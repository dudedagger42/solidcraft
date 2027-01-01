//! What a program built into SolidCraft keeps in the open design, such as the boards of PCBCraft:
//! files in the plugin data area ([`super::storage`]), and a part of the model made from a STEP file
//! it writes each time.
//!
//! Its files are not the design's history: the program has its own Undo, and its latest state must
//! not go when the design's Undo brings back an older design. The part is: a person can undo it,
//! move it, join to it and delete it as any other component.
use serde::{Deserialize, Serialize};
use serde_json::json;
use solidcraft_doc::DesignLink;
use solidcraft_doc::blob::Blob;
use solidcraft_doc::plugin_data;

use super::storage::{self, StorageCaller};
use crate::{EngineError, Result, Session};

/// The part of the model made from the program's STEP file. The program stores it with its data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeptPart {
    pub component: u64,
    /// How the STEP file was read last. Its path is empty: the file was a temporary one. It is not a
    /// link of the design, so nothing looks for that file.
    link: DesignLink,
}

/// A file as the design holds it: another handle of the same bytes.
pub fn file(session: &Session, owner: &str, path: &str) -> Option<Blob> {
    session.doc.plugin_data.get(&format!("{owner}/{path}")).cloned()
}

/// Writes `files` (`None`: delete it) of the program `owner`, all or none. It is no undo step, and
/// what can be redone stays. The design has unsaved changes afterwards, as after a command.
pub fn keep_files(session: &mut Session, owner: &StorageCaller, files: &[(String, Option<Blob>)]) -> Result<()> {
    let saved = plugin_data::meta(&session.doc.plugin_data, &owner.id).format;
    if saved > owner.data_format {
        return Err(EngineError::Other(format!(
            "{} data in this design was saved by a newer version (data format {saved}; this one writes {})",
            owner.name, owner.data_format
        )));
    }
    let before = session.before_change();
    for (path, bytes) in files {
        if let Err(error) = storage::put(session, owner, path, bytes.as_ref().map(Blob::as_bytes)) {
            session.put_back(before);
            return Err(error);
        }
    }
    session.revision += 1;
    session.commit_design_token();
    Ok(())
}

/// Puts the STEP file at `path` into the model as one undo step: the first time as a new component of
/// the design itself, named `name`, with each solid a body of it; then, with `kept`, into that same
/// component, which keeps its place and what is joined to it. Nothing changes when it fails.
///
/// # Errors
///
/// When the file cannot be read, or the component is not there any more.
pub fn put_part(session: &mut Session, kept: Option<&KeptPart>, name: &str, path: &str) -> Result<KeptPart> {
    let before = session.before_change();
    let steps = session.undo.len();
    let doc = session.doc.clone();
    let (active, placement) = (session.active_component, session.active_occurrence_path.take());
    match put(session, kept, name, path) {
        Ok(part) => {
            // Undo must not bring back the design with the link of the temporary file in it.
            if session.undo.len() > steps
                && let Some(step) = session.undo.last_mut()
            {
                step.doc = doc;
            }
            (session.active_component, session.active_occurrence_path) = (active, placement);
            session.revision += 1;
            session.commit_design_token();
            Ok(part)
        }
        Err(error) => {
            session.undo.truncate(steps);
            session.put_back(before);
            (session.active_component, session.active_occurrence_path) = (active, placement);
            Err(error)
        }
    }
}

fn put(session: &mut Session, kept: Option<&KeptPart>, name: &str, path: &str) -> Result<KeptPart> {
    let component = match kept {
        Some(kept) => {
            if !has_part(session, kept) {
                return Err(EngineError::Other("its component was deleted from the design".to_owned()));
            }
            let link = DesignLink { path: path.to_owned(), ..kept.link.clone() };
            session.doc_mut().links.insert(kept.component, link);
            session.execute("component.update_links", &json!({"component": kept.component}))?;
            kept.component
        }
        None => {
            // 0 is the design itself.
            session.active_component = 0;
            let made = session.execute("file.insert_step", &json!({"path": path, "name": name, "flatten": true, "link": true}))?;
            made["component"].as_u64().ok_or_else(|| EngineError::Other("the STEP file made no component".to_owned()))?
        }
    };
    let link = session.doc_mut().links.remove(&component);
    session.refresh();
    let link = link.ok_or_else(|| EngineError::Other("the STEP file was read without a record of it".to_owned()))?;
    Ok(KeptPart { component, link: DesignLink { path: String::new(), ..link } })
}

/// Whether the part is still in the design, where a person can delete it.
pub fn has_part(session: &Session, part: &KeptPart) -> bool {
    session.doc.components.iter().any(|component| component.id == part.component)
        && session.doc.feature(part.link.feature).is_some_and(|feature| feature.component == part.component)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(data_format: u32) -> StorageCaller {
        StorageCaller { id: "boards".into(), name: "Boards".into(), version: "1".into(), data_format }
    }

    fn with(text: &str) -> Option<Blob> {
        Some(text.as_bytes().into())
    }

    #[test]
    fn kept_files_are_saved_but_are_no_undo_step() {
        let mut s = Session::default();
        s.execute("solid.box", &json!({"length": 10, "width": 10, "height": 10})).unwrap();
        s.execute("solid.box", &json!({"length": 5, "width": 5, "height": 5})).unwrap();
        s.execute("edit.undo", &json!({})).unwrap();
        s.discard_unsaved();
        assert!(!s.is_dirty());
        let (undo, redo, token) = (s.undo.len(), s.redo.len(), s.design_revision.clone());
        keep_files(&mut s, &owner(1), &[("blobs/a".into(), with("one")), ("data.json".into(), with("{}"))]).unwrap();
        assert_eq!((s.undo.len(), s.redo.len()), (undo, redo));
        assert!(s.is_dirty() && s.design_revision != token);
        assert_eq!(file(&s, "boards", "blobs/a").as_deref(), Some(b"one".as_slice()));

        // The file holds them.
        let dir = std::env::temp_dir().join(format!("own-data-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("design.sc");
        s.execute("file.save_as", &json!({"path": path})).unwrap();
        let mut opened = Session::default();
        opened.execute("doc.open", &json!({"path": path})).unwrap();
        assert_eq!(file(&opened, "boards", "blobs/a").as_deref(), Some(b"one".as_slice()));
        std::fs::remove_dir_all(dir).unwrap();

        // All or none, and never over the data of a newer version.
        let refused = keep_files(&mut s, &owner(1), &[("blobs/a".into(), with("two")), ("../b".into(), with("x"))]);
        assert!(refused.is_err());
        assert_eq!(file(&s, "boards", "blobs/a").as_deref(), Some(b"one".as_slice()));
        keep_files(&mut s, &owner(2), &[("blobs/a".into(), with("newer"))]).unwrap();
        assert!(keep_files(&mut s, &owner(1), &[("blobs/a".into(), with("older"))]).is_err());
        assert_eq!(file(&s, "boards", "blobs/a").as_deref(), Some(b"newer".as_slice()));
    }

    /// A plate of `length` x 20 x 2 mm as a STEP file.
    fn plate(path: &std::path::Path, length: f64) {
        let mut s = Session::default();
        s.execute("solid.box", &json!({"length": length, "width": 20, "height": 2, "body_name": "Plate"})).unwrap();
        let _ = std::fs::remove_file(path);
        s.execute("file.export_step", &json!({"path": path})).unwrap();
    }

    #[test]
    fn a_kept_part_follows_its_file_in_one_component() {
        let dir = std::env::temp_dir().join(format!("own-part-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("board.step");
        let at = path.to_string_lossy().into_owned();
        let volume = |s: &Session| s.model.state().bodies.iter().filter_map(|body| body.volume()).sum::<f64>();
        let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
        let mut s = Session::default();
        plate(&path, 30.0);
        let part = put_part(&mut s, None, "Board", &at).unwrap();
        assert_eq!(s.undo.len(), 1);
        assert!(s.doc.links.is_empty() && has_part(&s, &part) && near(volume(&s), 1200.0), "{}", volume(&s));
        let occurrence = s.doc.occurrences.iter().find(|o| o.component == part.component).unwrap().id;
        s.execute("occurrence.move", &json!({"occurrence": occurrence, "translate": [5, 6, 7]})).unwrap();
        let placed = s.doc.occurrences.iter().find(|o| o.id == occurrence).unwrap().transform;
        let steps = s.undo.len();

        // The next state of the file goes into the same component, where the person put it.
        plate(&path, 50.0);
        let next = put_part(&mut s, Some(&part), "Board", &at).unwrap();
        assert_eq!((next.component, s.undo.len()), (part.component, steps + 1));
        assert!(s.doc.links.is_empty() && near(volume(&s), 2000.0), "{}", volume(&s));
        assert_eq!(s.doc.occurrences.iter().find(|o| o.id == occurrence).unwrap().transform, placed);
        assert_eq!(s.doc.components.iter().filter(|c| c.name == "Board").count(), 1);

        // Undo brings back the earlier body, without a link to a file that is gone.
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(s.doc.links.is_empty() && near(volume(&s), 1200.0), "{}", volume(&s));
        s.execute("edit.redo", &json!({})).unwrap();
        assert!(s.doc.links.is_empty() && near(volume(&s), 2000.0), "{}", volume(&s));

        // It is stored as data and works on after that.
        let stored: KeptPart = serde_json::from_slice(&serde_json::to_vec(&next).unwrap()).unwrap();
        assert_eq!(stored, next);
        plate(&path, 40.0);
        put_part(&mut s, Some(&stored), "Board", &at).unwrap();
        assert!(near(volume(&s), 1600.0), "{}", volume(&s));

        // A file that cannot be read, or a deleted component, changes nothing.
        let (doc, steps) = (s.doc.clone(), s.undo.len());
        std::fs::write(&path, "no STEP file").unwrap();
        assert!(put_part(&mut s, Some(&stored), "Board", &at).is_err());
        assert!(std::sync::Arc::ptr_eq(&doc, &s.doc) && s.undo.len() == steps);
        let gone = KeptPart { component: 999_999, ..stored };
        assert!(put_part(&mut s, Some(&gone), "Board", &at).unwrap_err().to_string().contains("deleted"));
        assert!(std::sync::Arc::ptr_eq(&doc, &s.doc));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// As the window does it: on a copy, off its thread, then taken up as one undo step.
    #[test]
    fn a_part_made_on_a_copy_is_taken_up_with_its_record() {
        let dir = std::env::temp_dir().join(format!("own-copy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("board.step");
        plate(&path, 30.0);
        let mut s = Session::default();
        s.execute("solid.box", &json!({"length": 10, "width": 10, "height": 10})).unwrap();
        let steps = s.undo.len();
        let mut copy = s.scratch();
        let part = put_part(&mut copy, None, "Board", &path.to_string_lossy()).unwrap();
        let record = serde_json::to_vec(&part).unwrap();
        keep_files(&mut copy, &owner(1), &[("blobs/a.body.json".into(), Some(record.into()))]).unwrap();
        s.accept_computed(copy).unwrap();
        assert_eq!(s.undo.len(), steps + 1);
        assert!(has_part(&s, &part) && file(&s, "boards", "blobs/a.body.json").is_some());
        // The record goes with the part.
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(!has_part(&s, &part) && file(&s, "boards", "blobs/a.body.json").is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
