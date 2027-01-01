//! The finished board in the 3D model: one component of the design that follows its board.
//!
//! PCBCraft makes a STEP file of the board beside the window; the engine reads it into a copy of the design,
//! which is taken up as one undo step ([`own_data::put_part`]). It happens when the board is left or saved
//! with changes, once for each state of it, and when somebody asks.
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};

use pcbcraft_app::host::{agent, kept};
use pcbcraft_app::step_export::Options;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use solidcraft_engine::Session;
use solidcraft_engine::doc::{DesignLink, Document};
use solidcraft_engine::plugin::own_data::{self, KeptPart};

use super::board::{Board, OWNER, owner};
use super::{Wanted, on_design};
use crate::SolveApp;

/// How often a part is read again because the design changed meanwhile.
const TRIES: u32 = 8;

/// What the design keeps about the part of a board, beside the board. Undo takes it back with the part.
#[derive(Clone, Serialize, Deserialize)]
struct Record {
    part: Option<KeptPart>,
    /// The board's bytes it was made from.
    board: String,
    step: String,
    components: bool,
    copper: bool,
}

fn record_file(slot: u32) -> String {
    format!("blobs/board-{slot}.part.json")
}

/// What waits for the part.
pub(super) enum Then {
    Save,
    SaveAs,
    Reply(Sender<Result<Value, String>>),
}

#[derive(Default)]
pub(super) struct Part {
    /// It is to be made, when the window has a hand free.
    wanted: bool,
    /// Somebody asked: what stands in the way is said, and a deleted one comes back.
    asked: bool,
    /// With the parts, with the copper; `None`: as the last time.
    options: Option<(bool, bool)>,
    then: Vec<Then>,
    stage: Option<Stage>,
    /// The state it was last made of, or could not be made of.
    tried: Option<Arc<kept::Project>>,
}

enum Stage {
    Making {
        running: agent::Running<Result<agent::BoardStep, String>>,
        project: Arc<kept::Project>,
        record: Record,
        slot: u32,
    },
    /// Waits for the design.
    Made {
        made: Arc<agent::BoardStep>,
        record: Record,
        slot: u32,
        name: String,
    },
    Reading(Reading),
}

struct Reading {
    made: Arc<agent::BoardStep>,
    record: Record,
    slot: u32,
    name: String,
    base: Arc<Document>,
    first: bool,
    tries: u32,
    done: Receiver<Result<(Box<Session>, KeptPart), String>>,
}

impl Part {
    pub fn busy(&self) -> bool {
        self.wanted || self.stage.is_some()
    }
}

fn record(session: &Session, slot: u32) -> Option<Record> {
    serde_json::from_slice(&own_data::file(session, OWNER, &record_file(slot))?).ok()
}

/// Whether the part is not the board as it is now, and was not tried for this state.
fn behind(board: &Board, session: &Session) -> bool {
    let Some(now) = board.hosted.kept_now() else { return false };
    if board.part.tried.as_ref().is_some_and(|tried| Arc::ptr_eq(tried, &now.project)) {
        return false;
    }
    // One nobody drew in is not in the design at all.
    let Some((slot, bytes)) = board.slot().zip(board.bytes()) else { return false };
    match record(session, slot) {
        Some(record) => record.part.as_ref().is_some_and(|part| own_data::has_part(session, part)) && record.board != DesignLink::file_digest(bytes),
        None => true,
    }
}

/// The board of the shown design was left, or is to be saved: its part follows it. False when there is nothing
/// to do. The board must have been written into the design.
pub(super) fn follow(app: &mut SolveApp, then: Option<Then>) -> bool {
    let Some(board) = app.pcbcraft.boards.get(&app.session.uid) else { return false };
    let busy = board.part.busy();
    if !busy {
        if !behind(board, &app.session) {
            return false;
        }
        take_thickness(app);
    }
    let Some(board) = app.pcbcraft.boards.get_mut(&app.session.uid) else { return false };
    if !busy {
        if let Err(lacks) = board.hosted.board_body() {
            board.part.tried = board.hosted.kept_now().map(|now| now.project);
            // A person who saves knows. One who goes to look at the model does not find it there.
            if then.is_none()
                && let Some(why) = lacking(lacks)
            {
                app.set_status(why, false);
            }
            return false;
        }
        board.part.wanted = true;
    }
    board.part.then.extend(then);
    true
}

/// Somebody asks for the part, also for one that was deleted.
pub(super) fn ask(app: &mut SolveApp, options: Option<(bool, bool)>, reply: Option<Sender<Result<Value, String>>>) {
    take_thickness(app);
    let Some(board) = app.pcbcraft.boards.get_mut(&app.session.uid) else { return };
    board.part.wanted = true;
    board.part.asked = true;
    board.part.options = options.or(board.part.options);
    board.part.then.extend(reply.map(Then::Reply));
}

/// A board whose layers say how thick it is, but that states no finished thickness, gets that one, and the message
/// says so. It is an edit of the board: its Undo takes it back.
fn take_thickness(app: &mut SolveApp) {
    let Some(board) = app.pcbcraft.boards.get_mut(&app.session.uid) else { return };
    match board.hosted.take_laminate_thickness() {
        Ok(Some(nm)) => {
            let text = tr!("pcbcraft.thickness_taken", thickness = &format!("{:.2} mm", nm as f64 / 1e6));
            app.messages.push(&text, false, crate::now_ms());
            app.set_status(text, false);
        }
        Ok(None) => {}
        Err(why) => log::warn!("the board's thickness was not taken from its layers: {why}"),
    }
}

/// What a board lacks for a part, for the person. `None`: it is no board at all.
fn lacking(lacks: kept::BoardLacks) -> Option<&'static str> {
    match lacks {
        kept::BoardLacks::Board => None,
        kept::BoardLacks::Outline => Some(tr!("pcbcraft.needs_outline")),
        kept::BoardLacks::Thickness => Some(tr!("pcbcraft.needs_thickness")),
    }
}

/// Whether something else has the design in its hands.
pub(super) fn design_busy(app: &SolveApp) -> bool {
    app.deferred.is_some() || !app.deferred_queue.is_empty() || app.applying.is_some() || app.file_load_holds()
}

/// Once a frame, for the shown design. True while there is work.
pub(super) fn tick(app: &mut SolveApp) -> bool {
    let uid = app.session.uid;
    let free = !design_busy(app) && crate::plugin_workspaces::switchable(app) && !app.docs.save_prompt_busy() && app.saving.is_none();
    let Some(board) = app.pcbcraft.boards.get_mut(&uid) else { return false };
    if !board.part.busy() {
        return false;
    }
    let ended = match board.part.stage.take() {
        None if !free => None,
        None => {
            board.part.wanted = false;
            begin(board, &mut app.session).err().map(Err)
        }
        Some(Stage::Making { running, project, record, slot }) => match running.poll() {
            None => {
                board.part.stage = Some(Stage::Making { running, project, record, slot });
                None
            }
            Some(Ok(Ok(made))) => {
                board.part.stage = Some(Stage::Made { made: Arc::new(made), record, slot, name: project.name.clone() });
                None
            }
            Some(Ok(Err(why)) | Err(why)) => Some(Err(why)),
        },
        Some(stage) if !free => {
            board.part.stage = Some(stage);
            None
        }
        Some(Stage::Made { made, record, slot, name }) => read(board, &mut app.session, made, record, slot, name, 1).transpose(),
        Some(Stage::Reading(reading)) => match reading.done.try_recv() {
            Err(TryRecvError::Empty) => {
                board.part.stage = Some(Stage::Reading(reading));
                None
            }
            Err(TryRecvError::Disconnected) => Some(Err("the work ended without an answer".to_owned())),
            Ok(Err(why)) => Some(Err(why)),
            // The design changed meanwhile: what it is now gets the part.
            Ok(Ok(_)) if !Arc::ptr_eq(&reading.base, &app.session.doc) => {
                let Reading { made, record, slot, name, tries, .. } = reading;
                if tries < TRIES {
                    read(board, &mut app.session, made, record, slot, name, tries + 1).transpose()
                } else {
                    Some(Err("the design changes all the time".to_owned()))
                }
            }
            Ok(Ok((computed, part))) => {
                let fit = reading.first && app.session.model.state().bodies.is_empty();
                let taken = take_up(&mut app.session, *computed);
                if fit && taken.is_ok() {
                    app.fit_view();
                }
                Some(taken.map(|()| report(&reading.made, &part)))
            }
        },
    };
    if let Some(ended) = ended {
        end(app, uid, ended);
    }
    app.pcbcraft.boards.get(&uid).is_some_and(|board| board.part.busy())
}

fn report(made: &agent::BoardStep, part: &KeptPart) -> Value {
    json!({"component": part.component, "board": made.summary, "missing": made.omissions})
}

/// Starts PCBCraft's export of the board as it is now.
fn begin(board: &mut Board, session: &mut Session) -> Result<(), String> {
    board.flush(session)?;
    let project = board.hosted.kept_now().ok_or("no board is open")?.project;
    board.part.tried = Some(project.clone());
    if let Err(lacks) = board.hosted.board_body() {
        return Err(lacking(lacks).unwrap_or("the project has no board").to_owned());
    }
    let (slot, bytes) = board.slot().zip(board.bytes()).ok_or("the design does not keep the board")?;
    let last = record(session, slot);
    let (components, copper) = board.part.options.or(last.as_ref().map(|last| (last.components, last.copper))).unwrap_or((true, false));
    let digest = DesignLink::file_digest(bytes);
    let record = Record { part: None, board: digest, step: String::new(), components, copper };
    let running = board.hosted.board_step(Options { include_components: components, include_copper: copper, ..Options::default() })?;
    board.part.stage = Some(Stage::Making { running, project, record, slot });
    Ok(())
}

/// Reads the STEP file into a copy of the design, beside the window. `Some`: it was there already.
fn read(
    board: &mut Board,
    session: &mut Session,
    made: Arc<agent::BoardStep>,
    mut record: Record,
    slot: u32,
    name: String,
    tries: u32,
) -> Result<Option<Value>, String> {
    let digest = DesignLink::file_digest(&made.step);
    let last = self::record(session, slot);
    let same = last.as_ref().is_some_and(|last| last.step == digest);
    record.part = last.and_then(|last| last.part).filter(|part| own_data::has_part(session, part));
    record.step = digest;
    if let Some(part) = record.part.as_ref().filter(|_| same) {
        // Only the schematic changed: the same solids need no undo step.
        keep_record(session, slot, &record)?;
        return Ok(Some(report(&made, part)));
    }
    let base = session.doc.clone();
    let mut copy = session.scratch();
    let (to, done) = std::sync::mpsc::channel();
    let (file, component, mut next) = (made.clone(), name.clone(), record.clone());
    let run = move || {
        let made = Temporary::with(&file.step).and_then(|temporary| {
            let part = own_data::put_part(&mut copy, next.part.as_ref(), &component, &temporary.path.to_string_lossy())
                .map_err(|error| error.to_string())?;
            next.part = Some(part.clone());
            keep_record(&mut copy, slot, &next)?;
            Ok((Box::new(copy), part))
        });
        let _ = to.send(made);
    };
    std::thread::Builder::new().name("board-part".to_owned()).spawn(run).map_err(|error| error.to_string())?;
    let first = record.part.is_none();
    board.part.stage = Some(Stage::Reading(Reading { made, record, slot, name, base, first, tries, done }));
    Ok(None)
}

fn keep_record(session: &mut Session, slot: u32, record: &Record) -> Result<(), String> {
    let bytes = serde_json::to_vec(record).map_err(|error| error.to_string())?;
    own_data::keep_files(session, &owner(), &[(record_file(slot), Some(bytes.into()))]).map_err(|error| error.to_string())
}

/// The copy becomes the design. What changed meanwhile without changing the document stays.
fn take_up(session: &mut Session, mut computed: Session) -> Result<(), String> {
    computed.selection.clone_from(&session.selection);
    computed.active_sketch = session.active_sketch;
    computed.active_component = session.active_component;
    computed.active_occurrence_path.clone_from(&session.active_occurrence_path);
    let occurrences = &computed.doc.occurrences;
    computed.pending_moves =
        session.pending_moves.iter().filter(|(id, _)| occurrences.iter().any(|o| o.id == **id)).map(|(id, m)| (*id, *m)).collect();
    session.accept_computed(computed).map(|_| ()).map_err(|error| error.to_string())
}

/// Says what came of it, and goes on with what waited.
fn end(app: &mut SolveApp, uid: u64, ended: Result<Value, String>) {
    let Some(board) = app.pcbcraft.boards.get_mut(&uid) else { return };
    let asked = std::mem::take(&mut board.part.asked);
    board.part.options = None;
    let mut waited = Vec::new();
    for then in std::mem::take(&mut board.part.then) {
        match then {
            Then::Reply(reply) => {
                let _ = reply.send(ended.clone());
            }
            save => waited.push(save),
        }
    }
    match &ended {
        Err(why) => app.set_status(tr!("pcbcraft.model_failed", error = why), true),
        Ok(_) if asked => app.set_status(tr!("pcbcraft.in_model"), false),
        Ok(_) => {}
    }
    // The save goes on without the part: the board itself is in the design.
    let save_as = match waited.pop() {
        Some(Then::Save) => false,
        Some(Then::SaveAs) => true,
        Some(Then::Reply(_)) | None => return,
    };
    // A project file's tab may have come to the front meanwhile. A save without a question leaves it there; one
    // that asks where to shows the design it asks about.
    let asks = save_as || app.session.path.is_none() || app.session.read_only;
    if asks && super::in_front(app) && app.pcbcraft.alone {
        super::step_back(app);
    }
    app.pcbcraft.resuming = true;
    if save_as {
        crate::toolbar::save_as(app);
    } else {
        crate::toolbar::save(app);
    }
    app.pcbcraft.resuming = false;
}

/// Whether a save of the shown design waits for the part of its board. The person's own saves only: a question
/// about closing saves the design as it is.
pub(super) fn save_waits(app: &mut SolveApp, wanted: Wanted) -> bool {
    let then = match wanted {
        Wanted::Save => Then::Save,
        Wanted::SaveAs => Then::SaveAs,
        Wanted::Close | Wanted::Design => return false,
    };
    let waiting = app.pcbcraft.boards.get(&app.session.uid).is_some_and(|board| board.part.busy());
    if app.docs.save_prompt_busy() || !(waiting || on_design(app)) || design_busy(app) || !crate::plugin_workspaces::switchable(app) {
        return false;
    }
    if !super::flush_shown(app) {
        return true;
    }
    let waits = follow(app, Some(then));
    if waits {
        app.set_status(tr!("pcbcraft.updating_model"), false);
    }
    waits
}

/// The STEP file for the engine, gone again afterwards.
struct Temporary {
    folder: PathBuf,
    path: PathBuf,
}

impl Temporary {
    fn with(step: &[u8]) -> Result<Self, String> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("solidcraft-board-{}-{number}-{}", std::process::id(), crate::now_ms() as u64));
        let path = folder.join("board.step");
        let made = Self { folder, path };
        std::fs::create_dir_all(&made.folder)
            .and_then(|()| std::fs::write(&made.path, step))
            .map_err(|error| format!("the board's file could not be written: {error}"))?;
        Ok(made)
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}
