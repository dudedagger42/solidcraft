//! Parts that read a joint's value following a joint drag live.
//!
//! While a part or a joint handle is dragged in frames that are only shown, the bodies whose
//! features read a named joint value (a spring whose height is `free_len - shock_stroke`) are
//! rebuilt off the window thread and drawn in the drag's GPU frame where the bodies they replace
//! stand (`viewport_joint_motions.rs`). Every other body keeps its GPU motion. Drags whose frames
//! run on the design hold the readers until the release and never come here.
//!
//! Each job runs, on [`solidcraft_engine::Session::ahead`], exactly the command the release would
//! send now. The release primes the session with the latest finished job, so what it built for the
//! same inputs is not built again, and a job's refusal (a joint value that never settles) is told
//! before the release.
//!
//! Each window has its own [`Follow`] in its `ViewportState`, swapped with the drag it follows: a
//! job that finishes while another window is painting waits in its channel for its own window.
//!
//! One job is in flight and one request waits, which each new frame overwrites. A job slower than
//! [`FOLLOW_BUDGET_MS`] puts the drag over budget: from then on a job starts only once the values
//! have rested for [`FOLLOW_REST_MS`]. A job is never stopped; a stale one runs to its end and
//! is not read.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use serde_json::Value;
use solidcraft_engine::doc::{Document, KeptResults, Mat, ModelState};
use solidcraft_engine::{Ahead, Evaluated};

use crate::{SolveApp, control_job, now_ms};

/// A finished job slower than this puts the drag over budget (ms).
pub(crate) const FOLLOW_BUDGET_MS: u64 = 400;
/// Over budget, a job starts only after no new request for this long (ms).
pub(crate) const FOLLOW_REST_MS: u64 = 150;
/// The longest a release waits for the job running its own command (ms).
pub(crate) const RELEASE_WAIT_MS: u64 = 500;

/// A command and its parameters.
pub(crate) type Command = (String, Value);

/// Each named joint value, by joint and value index.
type Values = Vec<((u64, usize), f64)>;

/// What a shown drag began on.
pub(crate) struct Start<'a> {
    pub design: &'a Arc<Document>,
    pub document_id: &'a str,
    pub world: &'a Arc<ModelState>,
    pub pending: &'a BTreeMap<u64, Mat>,
}

/// The request waiting for the job in flight.
pub(crate) struct Request {
    generation: u64,
    design: Arc<Document>,
    document_id: String,
    world: Arc<ModelState>,
    pending: BTreeMap<u64, Mat>,
    command: Command,
}

/// The job in flight.
pub(crate) struct Job {
    command: Command,
    rx: Receiver<Done>,
}

/// What a job built.
struct Built {
    evaluated: Evaluated,
    kept: Arc<KeptResults>,
    /// The drag-start world with the rebuilt bodies in it, when they can be shown.
    world: Option<Arc<ModelState>>,
}

/// A finished job.
pub(crate) struct Done {
    generation: u64,
    design: Arc<Document>,
    document_id: String,
    start: Arc<ModelState>,
    result: Result<Built, String>,
    ms: u64,
}

/// The follow state of the drag under way in one window.
#[derive(Default)]
pub(crate) struct Follow {
    /// Requests made so far. It survives [`clear`].
    generation: u64,
    /// Results up to this request are not shown: the drag came back to where it began since.
    floor: u64,
    pub(crate) job: Option<Job>,
    pub(crate) pending: Option<Request>,
    /// The named values last asked about; `None` while they are the drag-start ones.
    asked: Option<Values>,
    /// The command of the newest request.
    asked_command: Option<Command>,
    pub(crate) last_ms: u64,
    pub(crate) over_budget: bool,
    /// When the newest request came ([`now_ms`]).
    last_request_at: f64,
    /// The latest finished job, which the release primes the session with.
    latest: Option<(Evaluated, Arc<KeptResults>)>,
    /// The world shown in place of a drag-start world: (drag-start, shown).
    shown: Option<(Arc<ModelState>, Arc<ModelState>)>,
    /// The hint this put on the status line.
    hint: Option<String>,
    /// Holds jobs back, for tests to pick which request starts.
    #[cfg(test)]
    pub(crate) paused: bool,
    /// Jobs started, for tests.
    #[cfg(test)]
    pub(crate) started: usize,
    /// Added to how long each job took, for tests (ms).
    #[cfg(test)]
    pub(crate) slow_by: u64,
}

impl Follow {
    /// The world to show in place of the drag-start world `start`.
    pub(crate) fn world_over(&self, start: &Arc<ModelState>) -> Option<&Arc<ModelState>> {
        self.shown.as_ref().filter(|(s, _)| Arc::ptr_eq(s, start)).map(|(_, shown)| shown)
    }

    /// Whether anything of a drag is still here.
    fn holds(&self) -> bool {
        self.job.is_some()
            || self.pending.is_some()
            || self.asked.is_some()
            || self.latest.is_some()
            || self.shown.is_some()
            || self.hint.is_some()
            || self.over_budget
    }
}

fn named_values(doc: &Document) -> Values {
    doc.joint_value_params().into_iter().map(|p| ((p.joint, p.index), p.value.v)).collect()
}

fn values_differ(a: &Values, b: &Values) -> bool {
    a.len() != b.len() || a.iter().zip(b).any(|((ka, va), (kb, vb))| ka != kb || (va - vb).abs() > 1e-9 * va.abs().max(vb.abs()).max(1.0))
}

/// Whether two sets of command parameters differ only by the float noise [`values_differ`] takes
/// for no change.
fn same_params(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => match (a.as_f64(), b.as_f64()) {
            (Some(va), Some(vb)) => (va - vb).abs() <= 1e-9 * va.abs().max(vb.abs()).max(1.0),
            _ => a == b,
        },
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_params(a, b)),
        (Value::Object(a), Value::Object(b)) => a.len() == b.len() && a.iter().all(|(k, a)| b.get(k).is_some_and(|b| same_params(a, b))),
        _ => a == b,
    }
}

fn over_budget_hint(over: bool) -> Option<String> {
    over.then(|| tr!("joint.follow.over_budget").to_string())
}

/// Say `hint` on the status line, or take back what this said there.
fn set_hint(app: &mut SolveApp, hint: Option<String>) {
    if app.viewport.joint_follow.hint == hint {
        return;
    }
    let old = std::mem::replace(&mut app.viewport.joint_follow.hint, hint.clone());
    match hint {
        Some(text) => app.set_localized_status(text, false),
        None => {
            if app.status.as_ref().map(|(text, _, _)| text) == old.as_ref() {
                app.status = None;
            }
        }
    }
}

/// A frame of a shown drag left the drag's copy of the design at `pose`: have what reads the
/// named joint values follow it. `command` gives the command a release would run now.
pub(crate) fn frame(app: &mut SolveApp, start: Start<'_>, pose: &Document, command: impl FnOnce() -> Option<Command>) {
    if !start.design.has_joint_value_params() {
        return;
    }
    let values = named_values(pose);
    let asked = app.viewport.joint_follow.asked.clone().unwrap_or_else(|| named_values(start.design));
    if !values_differ(&asked, &values) {
        return;
    }
    app.viewport.joint_follow.asked = Some(values);
    let command = if pose.moved_joint_values_with_readers(start.design) { command() } else { None };
    let Some(command) = command else {
        // What reads the values is as the drag-start world has it again, or a release would run
        // nothing: no result stands for that.
        let follow = &mut app.viewport.joint_follow;
        follow.pending = None;
        follow.shown = None;
        follow.floor = follow.generation;
        let hint = over_budget_hint(follow.over_budget);
        set_hint(app, hint);
        return;
    };
    let follow = &mut app.viewport.joint_follow;
    follow.generation += 1;
    follow.last_request_at = now_ms();
    follow.asked_command = Some(command.clone());
    follow.pending = Some(Request {
        generation: follow.generation,
        design: start.design.clone(),
        document_id: start.document_id.to_string(),
        world: start.world.clone(),
        pending: start.pending.clone(),
        command,
    });
    kick(app);
}

/// Start the waiting request when no job is in flight and the budget allows it.
fn kick(app: &mut SolveApp) {
    let follow = &mut app.viewport.joint_follow;
    #[cfg(test)]
    if follow.paused {
        return;
    }
    if follow.job.is_some() || (follow.over_budget && now_ms() - follow.last_request_at < FOLLOW_REST_MS as f64) {
        return;
    }
    let Some(request) = follow.pending.take() else { return };
    if !Arc::ptr_eq(&request.design, &app.session.doc) {
        return;
    }
    #[cfg(test)]
    {
        follow.started += 1;
    }
    let ahead: Ahead = app.session.ahead();
    let kept = ahead.kept();
    let Request { generation, design, document_id, world: start, pending, command } = request;
    let run = command.clone();
    let work = move || {
        let began = now_ms();
        let result = ahead
            .evaluate(std::slice::from_ref(&run))
            .map(|evaluated| {
                let world = evaluated.rebuilt_world(&design, &pending, &start);
                Built { evaluated, kept, world }
            })
            .map_err(|e| e.to_string());
        Done { generation, design, document_id, start, result, ms: (now_ms() - began).max(0.0) as u64 }
    };
    if app.apply_off_thread.is_none() || cfg!(target_arch = "wasm32") {
        let done = work();
        accept(app, done);
        return;
    }
    // Tests hold the result until let go, as they do a command's (`apply_gate`).
    #[cfg(test)]
    let work = {
        let gate = app.apply_gate.clone();
        move || {
            let done = work();
            if let Some(gate) = gate
                && let Ok(gate) = gate.lock()
            {
                let _ = gate.recv();
            }
            done
        }
    };
    // A progress of its own: the job reports nowhere and nothing stops it.
    if let Some(rx) = control_job::spawn(None, Default::default(), work) {
        app.viewport.joint_follow.job = Some(Job { command, rx });
    }
}

/// Take a finished job: nothing of it when the design or the document changed meanwhile.
fn accept(app: &mut SolveApp, done: Done) {
    if !Arc::ptr_eq(&done.design, &app.session.doc) || done.document_id != app.session.document_id {
        return;
    }
    let follow = &mut app.viewport.joint_follow;
    let ms = done.ms;
    #[cfg(test)]
    let ms = ms + follow.slow_by;
    follow.last_ms = ms;
    follow.over_budget = ms > FOLLOW_BUDGET_MS;
    let current = done.generation > follow.floor;
    let hint = match done.result {
        Ok(built) => {
            follow.latest = Some((built.evaluated, built.kept));
            if !current {
                return;
            }
            follow.shown = built.world.map(|world| (done.start, world));
            over_budget_hint(follow.over_budget)
        }
        Err(why) => {
            if !current {
                return;
            }
            follow.shown = None;
            Some(tr!("joint.follow.refused", why = &crate::i18n::tr_diagnostic(&why)))
        }
    };
    set_hint(app, hint);
}

/// Once per frame, after the drags' frames: take a finished job and start the waiting one, or
/// forget all of a drag that went without ending (its handles dropped with what the window kept
/// of a design). True when the world to show changed.
pub(crate) fn poll(app: &mut SolveApp, ctx: &egui::Context) -> bool {
    if !app.viewport.joint_follow.holds() {
        return false;
    }
    if crate::joint_drag::began_on(app).is_none() && crate::joint_handles::began_on(app).is_none() {
        let was_shown = app.viewport.joint_follow.shown.is_some();
        clear(app);
        return was_shown;
    }
    let shown = |app: &SolveApp| app.viewport.joint_follow.shown.as_ref().map(|(_, world)| Arc::as_ptr(world));
    let before = shown(app);
    if let Some(job) = &app.viewport.joint_follow.job {
        match job.rx.try_recv() {
            Ok(done) => {
                app.viewport.joint_follow.job = None;
                accept(app, done);
                ctx.request_repaint();
            }
            Err(TryRecvError::Disconnected) => app.viewport.joint_follow.job = None,
            Err(TryRecvError::Empty) => {}
        }
    }
    kick(app);
    if app.viewport.joint_follow.job.is_some() {
        ctx.request_repaint_after(Duration::from_millis(16));
    } else if app.viewport.joint_follow.pending.is_some() {
        // A resting pointer sends nothing: wake up to start the request.
        ctx.request_repaint_after(Duration::from_millis(FOLLOW_REST_MS));
    }
    before != shown(app)
}

/// The drag is over or gone: forget its jobs, results and hint.
pub(crate) fn clear(app: &mut SolveApp) {
    set_hint(app, None);
    let follow = &mut app.viewport.joint_follow;
    *follow = Follow {
        generation: follow.generation,
        #[cfg(test)]
        paused: follow.paused,
        #[cfg(test)]
        started: follow.started,
        #[cfg(test)]
        slow_by: follow.slow_by,
        ..Default::default()
    };
}

/// Run a drag's release command `id`, taking what the latest job built for the same inputs. A job
/// running this very command is waited for, no longer than the last one took. A release that
/// differs from the newest request only by float noise ([`same_params`]) runs that request's
/// command, so that what was built for it serves: a pointer at rest asks for no new job, and what
/// reads a value is built anew for any change of its bits.
pub(crate) fn release(app: &mut SolveApp, id: &str, params: Value) -> Result<Value, String> {
    let follow = &mut app.viewport.joint_follow;
    let command = match follow.asked_command.take() {
        Some(asked) if asked.0 == id && same_params(&asked.1, &params) => asked,
        _ => (id.to_string(), params),
    };
    if let Some(job) = follow.job.take() {
        let done = match job.rx.try_recv() {
            Ok(done) => Some(done),
            Err(TryRecvError::Empty) if job.command == command => {
                job.rx.recv_timeout(Duration::from_millis(follow.last_ms.min(RELEASE_WAIT_MS))).ok()
            }
            Err(_) => None,
        };
        if let Some(Ok(built)) = done.map(|done| done.result) {
            follow.latest = Some((built.evaluated, built.kept));
        }
    }
    let latest = follow.latest.take();
    clear(app);
    let kept = latest.as_ref().map(|(_, kept)| kept.clone());
    if let Some((evaluated, _)) = &latest {
        app.session.prime(evaluated);
    }
    let (id, params) = command;
    let result = app.run_with_kept(kept, |app| app.run(&id, params));
    app.session.unprime();
    result
}

#[cfg(test)]
mod tests {
    use cad_values::Vec3;
    use serde_json::{Value, json};
    use solidcraft_engine::doc::joints;
    use solidcraft_engine::geom::Vec3Geom as _;

    use crate::scenario::Harness;

    fn run(h: &mut Harness, id: &str, p: Value) -> Value {
        h.app.run(id, p.clone()).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
    }

    /// A crank-rocker four-bar about +Z (ground pivots (0, 0) and (45, 0), crank 20, coupler 50,
    /// rocker 40) whose rocker's pivot sits on the top of a pier in the ground part. The pier's
    /// length reads the rocker's value once that passes 5°, which moves the pivot and so the
    /// value: a loop the drag reaches only by turning far enough.
    fn pier_on_a_four_bar() -> (Harness, u64) {
        let mut h = Harness::new();
        h.app.home.open = false;
        let (o2, o4, p0) = (Vec3::ZERO, Vec3::new(45.0, 0.0, 0.0), Vec3::new(0.0, 20.0, 0.0));
        let d = o4 - p0;
        let along = (50.0 * 50.0 - 40.0 * 40.0 + d.len() * d.len()) / (2.0 * d.len());
        let across = (50.0_f64 * 50.0 - along * along).sqrt() / d.len();
        let q0 = p0 + d * (along / d.len()) + Vec3::new(-d.y, d.x, 0.0) * across;
        for (name, c) in [("Ground", o2), ("Crank", p0), ("Coupler", (p0 + q0) * 0.5), ("Rocker", q0)] {
            run(&mut h, "component.activate", json!({"component": "root"}));
            run(&mut h, "component.create", json!({"name": name, "grounded": false}));
            run(&mut h, "solid.box", json!({"length": 2, "width": 2, "height": 2, "corner": [c.x, c.y, -5.0]}));
        }
        run(&mut h, "component.activate", json!({"component": "root"}));
        run(&mut h, "occurrence.ground", json!({"occurrence": "Ground:1", "grounded": true}));
        for (name, a, b, p) in [
            ("Crank", "Ground", "Crank", o2),
            ("Crank pin", "Crank", "Coupler", p0),
            ("Rocker pin", "Coupler", "Rocker", q0),
            ("Rocker", "Ground", "Rocker", o4),
        ] {
            let at = |o: &str| json!({"occurrence": format!("{o}:1"), "point": [p.x, p.y, p.z], "z": [0, 0, 1]});
            run(&mut h, "joint.create", json!({"type": "revolute", "a": at(a), "b": at(b), "flip": true, "name": name}));
        }
        run(&mut h, "parameters.name_joint_value", json!({"joint": "Rocker", "name": "rk"}));
        run(&mut h, "component.activate", json!({"component": "Ground"}));
        let length = "20 mm + max(0 mm, abs(rk) / 1 deg * 1 mm - 5 mm)";
        run(&mut h, "solid.box", json!({"length": length, "width": 10, "height": 5, "corner": [35, -5, -5], "body_name": "Pier"}));
        run(&mut h, "component.activate", json!({"component": "root"}));
        run(&mut h, "joint.edit", json!({"joint": "Rocker", "a": {"occurrence": "Ground:1", "face": [40, 0, 0]}}));
        let crank = h.app.session.doc.assembly.joints.iter().find(|j| j.name == "Crank").map(|j| j.id).expect("the crank's joint");
        (h, crank)
    }

    /// A frame of a drag of the crank to `degrees`, and the command its release would run.
    fn crank_frame(h: &mut Harness, crank: u64, degrees: f64) -> super::Command {
        let design = h.app.session.doc.clone();
        let mut pose = (*design).clone();
        solidcraft_engine::cmd::drive_preview(&mut pose, &h.app.session.model.state(), crank, 0, degrees.to_radians());
        let command: super::Command =
            ("joint.drive".to_string(), json!({"joint": crank, "index": 0, "value": degrees, "quiet": true, "continuous": true}));
        let world = crate::open_meshing::session_world(&h.app.session);
        let (document_id, pending) = (h.app.session.document_id.clone(), h.app.session.pending_moves.clone());
        let start = super::Start { design: &design, document_id: &document_id, world: &world, pending: &pending };
        super::frame(&mut h.app, start, &pose, || Some(command.clone()));
        command
    }

    /// A release whose value differs from the newest job's by float noise, as a solve of a
    /// resting drag may give it, takes that job's build.
    #[test]
    fn a_release_off_by_float_noise_takes_the_newest_build() {
        let mut h = Harness::new();
        h.app.home.open = false;
        for name in ["Base", "Arm"] {
            run(&mut h, "component.activate", json!({"component": "root"}));
            run(&mut h, "component.create", json!({"name": name, "grounded": false}));
            run(&mut h, "solid.box", json!({"length": 10, "width": 4, "height": 2}));
        }
        run(&mut h, "component.activate", json!({"component": "root"}));
        run(&mut h, "occurrence.ground", json!({"occurrence": "Base:1", "grounded": true}));
        let at = |o: &str| json!({"occurrence": o, "point": [0, 0, 0], "z": [0, 0, 1]});
        run(&mut h, "joint.create", json!({"type": "revolute", "a": at("Base:1"), "b": at("Arm:1"), "flip": true, "name": "Hinge"}));
        run(&mut h, "parameters.name_joint_value", json!({"joint": "Hinge", "name": "turn"}));
        run(&mut h, "component.create", json!({"name": "Reader"}));
        run(&mut h, "solid.box", json!({"length": 4, "width": 4, "height": "1 mm + abs(turn) / 1 deg * 0.1 mm", "corner": [40, 0, 0]}));
        run(&mut h, "component.activate", json!({"component": "root"}));
        let hinge = h.app.session.doc.assembly.joints[0].id;
        crank_frame(&mut h, hinge, 30.0);
        assert!(h.app.viewport.joint_follow.latest.is_some(), "{:?}", h.app.status);
        h.app.session.model.cache = Default::default();
        let built = h.app.session.model.recomputed;
        let params = json!({"joint": hinge, "index": 0, "value": 30.0 + 1e-11, "quiet": true, "continuous": true});
        super::release(&mut h.app, "joint.drive", params).expect("the release");
        assert_eq!(h.app.session.model.recomputed, built, "nothing built again");
    }

    #[test]
    fn a_follow_job_that_finds_a_cycle_shows_the_refusal_and_its_refused_release_leaves_nothing_primed() {
        let (mut h, crank) = pier_on_a_four_bar();
        let (doc, undo) = (h.app.session.doc.clone(), h.app.session.undo.len());
        let joints_before = joints::joint_values(&doc.assembly);
        // A small turn builds, so there is a finished job to prime the release with.
        crank_frame(&mut h, crank, 3.0);
        assert!(h.app.viewport.joint_follow.latest.is_some(), "{:?}", h.app.status);
        let (id, params) = crank_frame(&mut h, crank, 90.0);
        let hint = h.app.status.as_ref().map(|s| s.0.clone()).unwrap_or_default();
        assert!(hint.contains("circular") && hint.contains("the release will be refused"), "{hint}");
        let refused = super::release(&mut h.app, &id, params);
        assert!(refused.as_ref().is_err_and(|e| e.contains("circular")), "{refused:?}");
        assert_eq!(h.app.session.model.primed_count(), 0, "nothing stays offered to later evaluations");
        assert_eq!(h.app.session.undo.len(), undo);
        assert_eq!(joints::joint_values(&h.app.session.doc.assembly), joints_before);
    }
}
