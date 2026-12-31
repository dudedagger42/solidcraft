//! The docked panels of an add-in's workspace. Each is a ui-intent module whose tree the program
//! sends: SolidCraft checks it, keeps the last one and draws it with the kit's presenter; what the
//! user does in it goes back to the program, which answers with a new tree.
use std::sync::{Arc, Mutex};

use craft_addin_host::craft_channel::ui::{self as wire, ModuleDecl, Snapshot};
use craft_addin_host::{AddinProcess, trust};
use serde_json::Value;

use super::bridge::PanelState;
use super::{Running, State};
use crate::SolveApp;
use crate::ui_intent::{
    Act, Collection, Described, InstanceEpoch, Intent, Module, ModuleId, Node, NodeId, NodeKind, Outcome, Role, SelectMode, Text, TextRole, ValueData,
};

/// One module of a running add-in.
pub(super) struct Panel {
    pub decl: ModuleDecl,
    pub cache: Arc<Mutex<Cache>>,
}

/// The last tree the program sent for a module, and what waits to be sent to it.
pub(super) struct Cache {
    id: ModuleId,
    root: Option<Node>,
    seq: u64,
    /// The program's own count of the module's subjects, named back in every intent.
    instance: u64,
    /// This start of the add-in: input made for an earlier one is dropped.
    epoch: u64,
    pub queue: Vec<Intent>,
    problem: Option<String>,
    /// The tree as the presenter takes it, until it changes.
    placed: Option<Arc<Described>>,
    /// The actions of `root` that only the person at the computer may use.
    person_only: Arc<[NodeId]>,
}

/// Who made an input.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum By {
    Person,
    /// An agent, a device app or a script.
    Script,
}

impl Cache {
    pub fn new(id: ModuleId, epoch: u64) -> Self {
        Self { id, root: None, seq: 0, instance: 1, epoch, queue: Vec::new(), problem: None, placed: None, person_only: Arc::default() }
    }

    fn epoch(&self) -> InstanceEpoch {
        InstanceEpoch { module: self.id.to_string(), instance: self.epoch }
    }

    /// The tree to draw: the program's, else a line saying why there is none.
    pub fn placed(&mut self) -> Arc<Described> {
        if let Some(placed) = &self.placed {
            return placed.clone();
        }
        let root = self.root.clone().unwrap_or_else(|| {
            let text = self.problem.clone().unwrap_or_else(|| tr!("addins.loading").to_owned());
            message(&self.id, text)
        });
        let placed = Arc::new(Described { module: self.id.clone(), role: Role::ToolPanel, instance: self.epoch(), root });
        self.placed = Some(placed.clone());
        placed
    }

    /// Takes the program's tree, unless a newer one is here. One outside the wire profile, or that
    /// ui-intent refuses, is not drawn: the panel says why.
    pub fn accept(&mut self, mut snapshot: Snapshot) {
        if snapshot.seq < self.seq {
            return;
        }
        (self.seq, self.instance, self.placed) = (snapshot.seq, snapshot.instance, None);
        let checked = wire::check_tree(&snapshot.module, &snapshot.root);
        let person_only = wire::take_person_only(&mut snapshot.root);
        self.person_only = person_only.into_iter().filter_map(|id| NodeId::new(id).ok()).collect();
        let checked = checked.and_then(|()| serde_json::from_value::<Node>(snapshot.root).map_err(|e| e.to_string())).and_then(|node| {
            match crate::ui_intent::validate(&node) {
                Ok(()) => Ok(node),
                Err(errors) => Err(errors.first().map(ToString::to_string).unwrap_or_default()),
            }
        });
        (self.root, self.problem) = match checked {
            Ok(node) => (Some(node), None),
            Err(e) => (None, Some(tr!("addins.panel_unshowable", error = &e))),
        };
    }

    /// Keeps what the user did for the next [`super::tick`]. The program answers a frame or more
    /// later: until then the tree shows the value the user set or the row they picked, or the
    /// presenter would load its editor again from the stale one.
    ///
    /// `false`: refused, because only the person at the computer may do it, and nothing is sent.
    #[must_use]
    pub fn take(&mut self, intent: Intent, by: By) -> bool {
        if intent.instance.instance != self.epoch {
            log::warn!("add-in panel {}: input for an earlier start of the add-in is dropped", self.id);
            return true;
        }
        if by == By::Script && intent.act != Act::Focus && self.person_only.contains(&intent.node) {
            log::warn!("add-in panel {}: a script's press of {} is refused", self.id, intent.node);
            return false;
        }
        let changed = match (&intent.act, self.root.as_mut()) {
            (Act::Set(data), Some(root)) => set_value(root, &intent.node, data),
            (Act::Select { ids, mode }, Some(root)) => select(root, ids, *mode),
            _ => false,
        };
        if changed {
            self.placed = None;
        }
        self.queue.push(intent);
        true
    }

    pub fn person_only(&self) -> &Arc<[NodeId]> {
        &self.person_only
    }
}

fn message(id: &ModuleId, text: String) -> Node {
    Node { id: id.as_node_id().clone(), kind: NodeKind::Text { role: TextRole::Body, text: Text::User(text) }, hints: Default::default() }
}

/// A module of a running add-in in the window's module runtime, where agents and device apps read
/// and drive it as they do SolidCraft's own.
struct RemoteModule {
    id: ModuleId,
    cache: Arc<Mutex<Cache>>,
}

impl Module<SolveApp> for RemoteModule {
    fn id(&self) -> &ModuleId {
        &self.id
    }

    fn role(&self) -> Role {
        Role::ToolPanel
    }

    fn instance(&self) -> InstanceEpoch {
        InstanceEpoch { module: self.id.to_string(), instance: self.cache.lock().map(|c| c.epoch).unwrap_or(0) }
    }

    fn describe(&self, _cx: &SolveApp) -> Node {
        self.cache.lock().map_or_else(|_| message(&self.id, tr!("addins.loading").to_owned()), |mut c| c.placed().root.clone())
    }

    /// Not from the panel, which has its own queue ([`take_input`]): from an agent or a device app.
    fn handle(&mut self, cx: &mut SolveApp, intent: Intent) -> Outcome {
        if let Ok(mut cache) = self.cache.lock()
            && !cache.take(intent, By::Script)
        {
            cx.set_localized_status(tr!("addins.person_only").to_owned(), false);
        }
        Outcome::default()
    }
}

/// The node's children in the kinds an add-in may send.
fn children(node: &mut Node) -> &mut [Node] {
    match &mut node.kind {
        NodeKind::Group { children, .. } | NodeKind::ActionSet { children, .. } => children,
        _ => &mut [],
    }
}

/// Puts `data` in the value `id` of the tree; whether it is there.
pub(super) fn set_value(node: &mut Node, id: &NodeId, data: &ValueData) -> bool {
    if node.id == *id {
        let NodeKind::Value(value) = &mut node.kind else { return false };
        value.value = data.clone();
        return true;
    }
    children(node).iter_mut().any(|child| set_value(child, id, data))
}

/// Picks rows in the list that holds the first of `ids`; whether the tree changed. A range is the
/// add-in's to work out: only it knows the row picked before.
pub(super) fn select(node: &mut Node, ids: &[NodeId], mode: SelectMode) -> bool {
    if let NodeKind::Collection(Collection { window, .. }) = &mut node.kind {
        if mode == SelectMode::Range || !window.rows.iter().any(|row| ids.first() == Some(&row.id)) {
            return false;
        }
        for row in &mut window.rows {
            let named = ids.contains(&row.id);
            row.selected = if mode == SelectMode::Replace { named } else { row.selected != named };
        }
        return true;
    }
    children(node).iter_mut().any(|child| select(child, ids, mode))
}

/// The modules of an add-in that just started, each registered under its own id. A module whose id
/// is not under the add-in's, or is SolidCraft's, is left out, and its panel says so.
pub(super) fn adopt(app: &mut SolveApp, addin: &str, name: &str, modules: Vec<ModuleDecl>) -> Vec<Panel> {
    app.addins.starts += 1;
    let epoch = app.addins.starts;
    let mut panels = Vec::new();
    for decl in modules {
        let owned = decl.id.strip_prefix(addin).is_some_and(|rest| rest.starts_with('.'));
        let cache = ModuleId::new(decl.id.clone()).ok().filter(|_| owned).and_then(|id| {
            let cache = Arc::new(Mutex::new(Cache::new(id.clone(), epoch)));
            let replaced = app.ui_runtime.register(Box::new(RemoteModule { id, cache: cache.clone() }));
            if let Some(ours) = replaced
                && !app.addins.registered.contains(&decl.id)
            {
                app.ui_runtime.register(ours);
                return None;
            }
            Some(cache)
        });
        let Some(cache) = cache else {
            log::warn!("add-in {addin}: module {} is not one of its own (its id starts with `{addin}.`)", decl.id);
            continue;
        };
        app.addins.registered.insert(decl.id.clone());
        if let Ok(mut bridge) = app.addins.bridge.0.try_borrow_mut() {
            bridge.views.entry(decl.id.clone()).or_default().title = tr!("addins.panel_title", name = name, panel = &decl.title);
        }
        panels.push(Panel { decl, cache });
    }
    panels
}

/// Sends what the user did in the add-in's panels.
pub(super) fn send_input(panels: &[Panel], process: &AddinProcess, seq: &mut u64, answers: &mut Vec<super::Answer>) {
    for panel in panels {
        let Ok((queued, instance)) = panel.cache.lock().map(|mut c| (std::mem::take(&mut c.queue), c.instance)) else { continue };
        for intent in queued {
            *seq += 1;
            let sent = wire::Intent {
                module: panel.decl.id.clone(),
                instance,
                seq: *seq,
                node: intent.node.to_string(),
                act: serde_json::to_value(&intent.act).unwrap_or(Value::Null),
                phase: serde_json::to_value(intent.phase).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default(),
            };
            answers.push((super::Asked::Panel(panel.decl.id.clone()), process.request(wire::INTENT, &sent)));
        }
    }
}

/// Takes a tree the program sent, on its own or as an answer.
pub(super) fn accept(panels: &[Panel], snapshot: Snapshot) {
    if let Some(panel) = panels.iter().find(|p| p.decl.id == snapshot.module)
        && let Ok(mut cache) = panel.cache.lock()
    {
        cache.accept(snapshot);
    }
}

/// The tree in the answer to a `ui.describe` or `ui.intent` about `module`.
pub(super) fn answered(panels: &[Panel], module: &str, answer: Value) {
    let snapshot = match serde_json::from_value::<wire::Applied>(answer.clone()) {
        Ok(applied) => applied.snapshot,
        Err(_) => serde_json::from_value::<Snapshot>(answer).ok(),
    };
    if let Some(snapshot) = snapshot.filter(|s| s.module == module) {
        accept(panels, snapshot);
    }
}

/// Makes the open workspace's panels show what is known now; whether that changed.
pub(super) fn prepare(app: &SolveApp) -> bool {
    let Some(active) = app.addins.active.as_ref() else { return false };
    let state = state_of(&app.addins, &active.addin, &active.decl.name);
    let running = app.addins.running.get(&active.addin);
    let Ok(mut bridge) = app.addins.bridge.0.try_borrow_mut() else { return false };
    let mut changed = false;
    for docked in &active.decl.panels {
        let view = bridge.views.entry(docked.module.clone()).or_default();
        // The add-in's own title comes when it is ready.
        if view.title.is_empty() {
            view.title = active.decl.name.clone();
        }
        let mut now = state.clone();
        let mut described = view.described.clone();
        match running.map(|r| (r, r.panels.iter().find(|p| p.decl.id == docked.module))) {
            Some((_, Some(panel))) => {
                if let Ok(mut cache) = panel.cache.lock() {
                    described = Some(cache.placed());
                    view.person_only = cache.person_only().clone();
                }
            }
            Some((running, None)) if now == PanelState::default() => {
                now.note = Some(tr!("addins.no_such_panel", name = &running.name, panel = &docked.module));
                now.off = true;
            }
            _ => {}
        }
        changed |= now != view.state || described.as_ref().map(Arc::as_ptr) != view.described.as_ref().map(Arc::as_ptr);
        (view.state, view.described) = (now, described);
    }
    changed
}

/// What the panels of add-in `id` say above their trees; nothing while it runs and answers.
fn state_of(state: &State, id: &str, name: &str) -> PanelState {
    if state.starting.contains_key(id) {
        return PanelState { note: Some(tr!("addins.starting_tip", name = name)), off: true, ..Default::default() };
    }
    match (state.running.get(id), state.failed.get(id)) {
        (Some(Running { stopped: Some(why), .. }), _) => PanelState { note: Some(why.clone()), restart: true, off: true, ..Default::default() },
        (Some(Running { unresponsive: Some(why), .. }), _) => PanelState { note: Some(why.clone()), restart: true, ..Default::default() },
        (Some(_), _) => PanelState::default(),
        (None, Some(failed)) => PanelState {
            note: Some(failed.text.clone()),
            restart: failed.yes.is_none() && !failed.switch,
            settings: failed.switch,
            trust: failed.yes,
            off: true,
        },
        (None, None) => PanelState { note: Some(tr!("addins.not_running", name = name)), restart: true, off: true, ..Default::default() },
    }
}

/// Takes what the user did in the panels since the last frame.
pub(super) fn take_input(app: &mut SolveApp) {
    let by = if super::person::scripted(app) { By::Script } else { By::Person };
    let Some((input, restart, trust, open_settings)) = app.addins.bridge.0.try_borrow_mut().ok().map(|mut b| {
        if let Some(ctx) = &app.addins.ctx {
            b.watch(ctx, by == By::Script);
        }
        let input = b.input.drain();
        let mut early =
            |intent: &Intent| (intent.act != Act::Focus).then(|| b.views.values_mut().find_map(|view| view.early(&intent.node))).flatten();
        let input: Vec<_> = input.into_iter().map(|stamped| (early(&stamped.intent), stamped.intent)).collect();
        (input, std::mem::take(&mut b.restart), std::mem::take(&mut b.trust), std::mem::take(&mut b.settings))
    }) else {
        return;
    };
    if open_settings {
        crate::prefs::open_at(app, crate::prefs::PAGE_ADDINS);
    }
    let mut refused = false;
    for (early, intent) in input {
        if let Some(early) = early
            && by == By::Person
        {
            app.set_localized_status(early.label().to_owned(), false);
            if let Some(ctx) = &app.addins.ctx {
                ctx.request_repaint();
            }
            continue;
        }
        let module = &intent.instance.module;
        let panel = app.addins.running.values().flat_map(|r| &r.panels).find(|p| p.decl.id == *module);
        if let Some(mut cache) = panel.and_then(|p| p.cache.lock().ok()) {
            refused |= !cache.take(intent, by);
        }
    }
    // The script's request was refused before it became a click where that was foreseen
    // ([`super::person::refuse_script`]); this is what got past it, by a drag or a menu.
    if refused || (trust && by == By::Script) {
        app.set_localized_status(tr!("addins.person_only").to_owned(), false);
    }
    if let Some(addin) = app.addins.active.as_ref().map(|a| a.addin.clone()) {
        if trust && by == By::Person {
            trust_this_build(app, &addin);
        }
        if restart && by == By::Script && app.addins.question_about(&addin).is_some() {
            app.set_localized_status(tr!("addins.person_only").to_owned(), false);
        } else if restart {
            super::leaving::end(app, super::leaving::Then::Restart(addin));
        }
    }
}

/// "Allow this add-in" and "Trust this build": the user allows the developer add-in as it is now. Only on this click, and
/// only while Developer add-ins is on, which [`trust::trust_build`] checks too: an installed add-in
/// is never trusted again from here.
pub(super) fn trust_this_build(app: &mut SolveApp, id: &str) {
    if !app.addins.settings.developer_addins || app.addins.pins_unreadable.is_some() {
        return;
    }
    let Some((spec, exe)) = super::usable(&app.addins, id).and_then(|(_, spec)| Some((spec.trust.clone()?, spec.executable.clone()))) else { return };
    match trust::trust_build(&super::trust_of(&app.addins, Some(&spec.dir)), &spec, &exe) {
        Ok(_) => {
            super::save_pins(&app.addins);
            super::launch(app, id);
        }
        Err(f) => super::could_not_start(app, id, &spec.name, &f),
    }
}
