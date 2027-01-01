//! The board of a design: PCBCraft's interface on a project the design keeps, in the design's plugin
//! data area (`plugins/pcbcraft/`), which every SolidCraft saves back as it is.
//!
//! The latest state of each board is the editor's. It is written into the design shortly after a change,
//! and at once before anything saves, copies or leaves the design ([`super::flush`]); until then the
//! design counts as changed. The design's own Undo goes back in the model, never in a board: a board it
//! would take back is written again.
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use pcbcraft_app::host::{Hosted, kept};
use serde::{Deserialize, Serialize};
use solidcraft_engine::Session;
use solidcraft_engine::doc::{blob::Blob, plugin_data};
use solidcraft_engine::plugin::{own_data, storage::StorageCaller};
use web_time::{Duration, Instant};

use super::Settings;
use super::part::Part;

/// The plugin id its data is kept under.
pub(super) const OWNER: &str = "pcbcraft";
const DATA_FORMAT: u32 = 1;
const INDEX: &str = "data.json";
/// How long a board rests before its state is written into the design.
const REST: Duration = Duration::from_millis(400);

pub(super) fn owner() -> StorageCaller {
    StorageCaller { id: OWNER.to_owned(), name: "PCBCraft".to_owned(), version: env!("CARGO_PKG_VERSION").to_owned(), data_format: DATA_FORMAT }
}

/// The boards of a design, and the one shown last.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Index {
    active: u32,
    boards: Vec<Entry>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Entry {
    pub slot: u32,
    pub name: String,
}

fn file_of(slot: u32) -> String {
    format!("blobs/board-{slot}.pc")
}

type Encoded = Vec<(kept::KeptProject, Result<Vec<u8>, String>)>;

pub(super) struct Board {
    pub hosted: Box<Hosted>,
    /// What its interface started with: only what it changes of them is written.
    settings: Settings,
    index: Index,
    /// Where each project of the editor is kept. An empty new one has no place until it changes.
    slots: BTreeMap<u64, u32>,
    /// Each project's state in `files`.
    stored: BTreeMap<u64, Arc<kept::Project>>,
    /// What the design has to hold.
    files: BTreeMap<String, Blob>,
    writing: Option<Receiver<Encoded>>,
    changed: Option<Instant>,
    /// A state that could not be written, and was told.
    refused: Option<Arc<kept::Project>>,
    pub part: Part,
    /// It can ask this window for a frame.
    pub woken: bool,
    /// What went wrong, as it was said last.
    pub told: Option<String>,
}

impl Board {
    /// The editor on the board `session` keeps, or on an empty one. Fails, and changes nothing, when what is kept
    /// cannot be read: it must not be written over.
    pub fn open(session: &Session, settings: &Settings) -> Result<Self, String> {
        let data = &session.doc.plugin_data;
        if plugin_data::meta(data, OWNER).format > DATA_FORMAT {
            return Err(tr!("pcbcraft.newer").to_owned());
        }
        let unread = |why: &str| tr!("pcbcraft.unread", error = why);
        if let Some((_, why)) = data.omitted().find(|(key, _)| key.starts_with("pcbcraft/")) {
            return Err(unread(why));
        }
        let index: Index = match own_data::file(session, OWNER, INDEX) {
            Some(bytes) => serde_json::from_slice(&bytes).map_err(|error| unread(&error.to_string()))?,
            None if data.keys().any(|key| key.starts_with("pcbcraft/blobs/")) => return Err(unread(INDEX)),
            None => Index::default(),
        };
        let mut files = BTreeMap::new();
        for path in index.boards.iter().map(|entry| file_of(entry.slot)) {
            let bytes = own_data::file(session, OWNER, &path).ok_or_else(|| unread(&path))?;
            files.insert(path, bytes);
        }
        if let Some(bytes) = own_data::file(session, OWNER, INDEX) {
            files.insert(INDEX.to_owned(), bytes);
        }
        let mut board = Self {
            hosted: Box::new(Hosted::keeping(Some(settings), None)),
            settings: settings.clone(),
            index,
            slots: BTreeMap::new(),
            stored: BTreeMap::new(),
            files,
            writing: None,
            changed: None,
            refused: None,
            part: Part::default(),
            woken: false,
            told: None,
        };
        match board.index.boards.iter().find(|entry| entry.slot == board.index.active).or_else(|| board.index.boards.first()) {
            Some(entry) => {
                let slot = entry.slot;
                board.show(slot).map_err(|why| unread(&why))?;
            }
            None => board.start(&session.doc.name)?,
        }
        Ok(board)
    }

    fn start(&mut self, name: &str) -> Result<(), String> {
        self.hosted.start_kept(name)?;
        // Nobody drew anything in it: the design does not keep it yet.
        if let Some(now) = self.hosted.kept_now() {
            self.stored.insert(now.key, now.project);
        }
        Ok(())
    }

    /// Opens the board kept at `slot`. What was being edited has to be in `files` by now.
    fn show(&mut self, slot: u32) -> Result<(), String> {
        let bytes = self.files.get(&file_of(slot)).ok_or_else(|| file_of(slot))?.clone();
        self.hosted.open_kept(&bytes)?;
        if let Some(now) = self.hosted.kept_now() {
            self.slots.insert(now.key, slot);
            self.stored.insert(now.key, now.project);
        }
        Ok(())
    }

    /// The boards the design keeps.
    pub fn entries(&self) -> &[Entry] {
        &self.index.boards
    }

    /// The place of the board being edited; `None` while the design does not keep it.
    pub fn slot(&self) -> Option<u32> {
        self.slots.get(&self.hosted.kept_now()?.key).copied()
    }

    /// The bytes the design keeps of the board being edited.
    pub fn bytes(&self) -> Option<&Blob> {
        self.files.get(&file_of(self.slot()?))
    }

    /// Shows another board of the design, after writing this one into it.
    pub fn switch(&mut self, session: &mut Session, slot: u32) -> Result<(), String> {
        self.flush(session)?;
        if self.slot() != Some(slot) {
            self.show(slot)?;
        }
        self.flush(session)
    }

    /// An editor without a project would show a start page, whose files are not the design's: it shows the
    /// board again.
    fn stay_on_a_board(&mut self, name: &str) -> Result<(), String> {
        if self.hosted.kept_now().is_some() || self.hosted.busy() {
            return Ok(());
        }
        match self.index.boards.iter().find(|entry| entry.slot == self.index.active).map(|entry| entry.slot) {
            Some(slot) => self.show(slot),
            None => self.start(name),
        }
    }

    fn changes(&self) -> Vec<kept::KeptProject> {
        let mut all = self.hosted.kept();
        all.retain(|kept| !self.stored.get(&kept.key).is_some_and(|stored| Arc::ptr_eq(stored, &kept.project)));
        all
    }

    /// Takes encoded states into `files`.
    fn take(&mut self, encoded: Encoded) -> Result<(), String> {
        let mut failed = Ok(());
        for (kept, bytes) in encoded {
            let bytes = match bytes {
                Ok(bytes) => bytes,
                Err(why) => {
                    self.refused = Some(kept.project);
                    failed = Err(why);
                    continue;
                }
            };
            let next = self.index.boards.iter().map(|entry| entry.slot + 1).max().unwrap_or(1);
            let slot = *self.slots.entry(kept.key).or_insert(next);
            self.files.insert(file_of(slot), bytes.into());
            match self.index.boards.iter_mut().find(|entry| entry.slot == slot) {
                Some(entry) => entry.name.clone_from(&kept.project.name),
                None => self.index.boards.push(Entry { slot, name: kept.project.name.clone() }),
            }
            self.stored.insert(kept.key, kept.project);
        }
        let stored = &self.stored;
        self.hosted.let_go(|kept| stored.get(&kept.key).is_some_and(|stored| Arc::ptr_eq(stored, &kept.project)));
        failed
    }

    /// Writes what the design does not hold as it should, also what its Undo took back.
    fn write(&mut self, session: &mut Session) -> Result<(), String> {
        if let Some(slot) = self.slot() {
            self.index.active = slot;
        }
        if !self.index.boards.is_empty() {
            let index = serde_json::to_vec(&self.index).map_err(|error| error.to_string())?;
            if self.files.get(INDEX).is_none_or(|kept| kept.as_bytes() != index) {
                self.files.insert(INDEX.to_owned(), index.into());
            }
        }
        let held = |path: &str| own_data::file(session, OWNER, path);
        let missing: Vec<_> = self
            .files
            .iter()
            .filter(|(path, bytes)| held(path).as_ref() != Some(*bytes))
            .map(|(path, bytes)| (path.clone(), Some(bytes.clone())))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        own_data::keep_files(session, &owner(), &missing).map_err(|error| error.to_string())?;
        // The design's own handles, so that the next look compares no bytes.
        for (path, _) in missing {
            if let Some(bytes) = own_data::file(session, OWNER, &path) {
                self.files.insert(path, bytes);
            }
        }
        Ok(())
    }

    /// Writes the latest state of every board into the design, now.
    pub fn flush(&mut self, session: &mut Session) -> Result<(), String> {
        // One on its way would be older.
        self.writing = None;
        self.changed = None;
        let encoded: Encoded = self
            .changes()
            .into_iter()
            .map(|kept| {
                let bytes = kept::encode(kept.project.clone());
                (kept, bytes)
            })
            .collect();
        let taken = self.take(encoded);
        self.write(session)?;
        taken
    }

    /// Once a frame. `holds`: something else works on the design, so nothing is written into it now. Gives
    /// back how soon it wants the next frame.
    pub fn tick(&mut self, session: &mut Session, holds: bool) -> Result<Option<Duration>, String> {
        self.stay_on_a_board(&session.doc.name)?;
        let mut told = Ok(());
        match self.writing.as_ref().map(Receiver::try_recv) {
            Some(Ok(encoded)) => {
                self.writing = None;
                told = self.take(encoded);
            }
            Some(Err(TryRecvError::Disconnected)) => self.writing = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        let mut changes = self.changes();
        changes.retain(|kept| !self.refused.as_ref().is_some_and(|refused| Arc::ptr_eq(refused, &kept.project)));
        let mut next = self.writing.is_some().then_some(Duration::from_millis(50));
        if changes.is_empty() {
            self.changed = None;
        } else {
            // Before its bytes are there: nothing may take the design for one without changes.
            if !session.is_dirty() {
                session.mark_unsaved();
            }
            let rested = self.changed.get_or_insert_with(Instant::now).elapsed();
            if rested < REST {
                next = Some(REST - rested);
            } else if self.writing.is_none() {
                self.changed = None;
                self.writing = Some(encode(changes)?);
                next = Some(Duration::from_millis(50));
            }
        }
        if !holds {
            self.write(session)?;
        }
        told.map(|()| next)
    }

    /// Whether PCBCraft itself still has something to save or to finish: a library item, or a file it writes.
    pub fn has_work(&self) -> bool {
        self.hosted.has_work()
    }

    /// Writes the preferences changed in this interface into `settings`.
    pub fn save_settings(&mut self, settings: &mut Settings) {
        let mut now = self.settings.clone();
        self.hosted.save(&mut now);
        for (key, value) in &now.0 {
            if self.settings.0.get(key) != Some(value) {
                settings.0.insert(key.clone(), value.clone());
            }
        }
        for key in self.settings.0.keys().filter(|key| !now.0.contains_key(*key)) {
            settings.0.remove(key);
        }
        self.settings = now;
    }
}

/// Encodes beside the window: a large board takes a while.
fn encode(changes: Vec<kept::KeptProject>) -> Result<Receiver<Encoded>, String> {
    let (to, from) = std::sync::mpsc::channel();
    let run = move || {
        let encoded = changes
            .into_iter()
            .map(|kept| {
                let bytes = kept::encode(kept.project.clone());
                (kept, bytes)
            })
            .collect();
        let _ = to.send(encoded);
    };
    std::thread::Builder::new().name("board-encode".to_owned()).spawn(run).map_err(|error| error.to_string())?;
    Ok(from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn open(session: &Session) -> Board {
        pcbcraft_app::host::keep_files_in(std::env::temp_dir().join(format!("board-tests-{}", std::process::id())));
        Board::open(session, &Settings::default()).unwrap()
    }

    fn apply(board: &mut Board, command: &str, params: Value) {
        board.hosted.apply(command, &params).unwrap();
    }

    fn name(board: &Board) -> String {
        board.hosted.kept_now().unwrap().project.name.clone()
    }

    fn rest(board: &mut Board, session: &mut Session) {
        for _ in 0..400 {
            board.tick(session, false).unwrap();
            if board.changes().is_empty() && board.writing.is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the board was not written");
    }

    fn design() -> Session {
        let mut session = Session::default();
        session.execute("solid.box", &json!({"length": 10, "width": 10, "height": 10})).unwrap();
        session.discard_unsaved();
        session
    }

    #[test]
    fn a_board_is_kept_in_its_design_and_there_again_after_opening() {
        let mut session = design();
        let mut board = open(&session);
        // Looking changes nothing.
        rest(&mut board, &mut session);
        assert!(!session.is_dirty() && session.doc.plugin_data.is_empty() && board.slot().is_none());

        apply(&mut board, "project.rename", json!({"name": "Sensor"}));
        board.tick(&mut session, true).unwrap();
        assert!(session.is_dirty() && session.doc.plugin_data.is_empty(), "changed, though nothing is written yet");
        rest(&mut board, &mut session);
        let undo = session.undo.len();
        assert_eq!((board.entries(), undo), ([Entry { slot: 1, name: "Sensor".into() }].as_slice(), 1));

        // The last change, straight before a save.
        apply(&mut board, "project.rename", json!({"name": "Sensor 2"}));
        board.flush(&mut session).unwrap();
        let folder = std::env::temp_dir().join(format!("board-in-design-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("design.sc");
        session.execute("file.save_as", &json!({"path": path})).unwrap();
        let mut again = Session::default();
        again.execute("doc.open", &json!({"path": path})).unwrap();
        assert_eq!(name(&open(&again)), "Sensor 2");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_designs_undo_never_takes_a_board_back() {
        let mut session = design();
        let mut board = open(&session);
        session.execute("solid.box", &json!({"length": 5, "width": 5, "height": 5})).unwrap();
        apply(&mut board, "project.rename", json!({"name": "Kept"}));
        board.flush(&mut session).unwrap();
        session.execute("edit.undo", &json!({})).unwrap();
        assert!(own_data::file(&session, OWNER, &file_of(1)).is_none());
        board.tick(&mut session, false).unwrap();
        assert!(own_data::file(&session, OWNER, &file_of(1)).is_some() && !session.redo.is_empty());
        assert_eq!(name(&open(&session)), "Kept");
    }

    #[test]
    fn a_second_board_does_not_replace_the_first() {
        let mut session = design();
        let mut board = open(&session);
        apply(&mut board, "project.rename", json!({"name": "First"}));
        // Not written yet when the next one takes its place.
        apply(&mut board, "project.new", json!({"name": "Second", "create_board": true}));
        rest(&mut board, &mut session);
        let names = |board: &Board| board.entries().iter().map(|entry| entry.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&board), ["First", "Second"]);
        let (first, second) = (board.entries()[0].slot, board.entries()[1].slot);
        assert_eq!(board.slot(), Some(second));
        board.switch(&mut session, first).unwrap();
        apply(&mut board, "project.rename", json!({"name": "First again"}));
        board.flush(&mut session).unwrap();
        assert_eq!((names(&board), board.slot()), (vec!["First again".to_owned(), "Second".to_owned()], Some(first)));
        // It is the one shown when the design opens.
        let mut again = open(&session);
        assert_eq!(name(&again), "First again");
        again.switch(&mut session, second).unwrap();
        assert_eq!(name(&again), "Second");
    }

    #[test]
    fn what_cannot_be_read_is_left_alone() {
        let keep = |session: &mut Session, format: u32, path: &str, bytes: &[u8]| {
            own_data::keep_files(session, &StorageCaller { data_format: format, ..owner() }, &[(path.to_owned(), Some(bytes.into()))]).unwrap();
        };
        for (format, path, bytes) in [
            (DATA_FORMAT + 1, INDEX, b"{}".as_slice()),
            (1, INDEX, b"no index"),
            (1, INDEX, br#"{"active":1,"boards":[{"slot":1,"name":"Gone"}]}"#),
            (1, "blobs/board-1.pc", b"without an index"),
        ] {
            let mut session = design();
            keep(&mut session, format, path, bytes);
            let before = session.doc.clone();
            assert!(Board::open(&session, &Settings::default()).is_err(), "{path}");
            assert!(Arc::ptr_eq(&before, &session.doc));
        }
    }
}
