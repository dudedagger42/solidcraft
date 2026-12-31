//! What the docked add-in panels draw, shared between [`super::panels`] (which fills it in each
//! frame) and the panel runtime's controllers (which only draw).
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use crate::ui_intent::{Described, HostInstance, IntentQueue, NodeId};

#[derive(Default)]
pub(super) struct View {
    pub described: Option<Arc<Described>>,
    /// The buttons of `described` that only the person at the computer may press.
    pub person_only: Arc<[NodeId]>,
    presentation: crate::ui_kit::PresentationState,
    pub title: String,
    pub state: PanelState,
}

#[cfg(test)]
impl View {
    /// The egui id of a node's control.
    pub(super) fn control(&self, node: &NodeId) -> Option<egui::Id> {
        self.presentation.control(&self.described.as_ref()?.module, node)
    }
}

/// What stands above the panel's tree: why it is not there or not answering.
#[derive(Clone, Default, PartialEq)]
pub(super) struct PanelState {
    pub note: Option<String>,
    /// The note offers to start the add-in again.
    pub restart: bool,
    /// The note offers the page with the Developer add-ins switch, which is what keeps the add-in from starting.
    pub settings: bool,
    /// The note offers to allow a developer add-in that is new or changed.
    pub trust: Option<super::Yes>,
    /// Nobody would answer what the user does in the tree.
    pub off: bool,
}

#[derive(Default)]
pub(super) struct Inner {
    pub views: BTreeMap<String, View>,
    /// What the user did in the panels since the last frame.
    pub input: IntentQueue,
    pub restart: bool,
    pub settings: bool,
    pub trust: bool,
    /// SolidCraft's own buttons that a script may not press ("Allow this add-in").
    /// Each with the frame it was drawn in: an id is another button's once this one is gone.
    own: HashMap<egui::Id, u64>,
}

#[derive(Clone, Default)]
pub(crate) struct Bridge(pub(super) Rc<RefCell<Inner>>);

/// The longest title a panel's header takes, in bytes.
const MAX_TITLE: usize = 256;

impl Bridge {
    /// The panel's title: a panel needs one to be shown at all.
    pub(crate) fn title(&self, module: &str) -> String {
        let title = self.0.try_borrow().ok().and_then(|b| b.views.get(module).map(|v| v.title.trim().to_owned()));
        let title = title.filter(|t| !t.is_empty()).unwrap_or_else(|| module.to_owned());
        title.get(..title.floor_char_boundary(MAX_TITLE)).unwrap_or_default().to_owned()
    }

    /// Draws the panel; what the user does in it is kept only when it is `live`, not a preview of
    /// where it would be docked.
    pub(crate) fn draw(&self, ui: &mut egui::Ui, module: &str, live: bool) {
        let Ok(mut inner) = self.0.try_borrow_mut() else { return };
        let sink = if live { inner.input.sink(HostInstance::default()) } else { IntentQueue::new().sink(HostInstance::default()) };
        let view = inner.views.entry(module.to_owned()).or_default();
        let (mut restart, mut settings, mut trust, mut trust_button) = (false, false, false, None);
        if let Some(note) = &view.state.note {
            ui.label(note);
            if view.state.restart {
                let button = crate::ui_kit::button(ui, tr!("addins.restart"), crate::ui_kit::Button::Normal);
                crate::scenario::publish_target(&format!("addin:restart:{module}"), button.rect);
                restart = button.clicked();
            }
            if view.state.settings {
                let button = crate::ui_kit::button(ui, tr!("addins.open_settings"), crate::ui_kit::Button::Normal);
                crate::scenario::publish_target(&format!("addin:settings:{module}"), button.rect);
                settings = button.clicked();
            }
            if let Some(yes) = view.state.trust {
                let button = crate::ui_kit::button(ui, yes.label(), crate::ui_kit::Button::Normal);
                crate::scenario::publish_target(&format!("addin:trust:{module}"), button.rect);
                trust = button.clicked();
                trust_button = Some(button.id);
            }
        }
        if let Some(described) = view.described.clone() {
            ui.scope(|ui| {
                if view.state.off {
                    ui.disable();
                }
                crate::ui_kit::present(ui, &described, &mut view.presentation, &sink);
            });
        }
        inner.restart |= restart && live;
        inner.settings |= settings && live;
        inner.trust |= trust && live;
        drop(inner);
        if let Some(button) = trust_button {
            self.guard(ui.ctx(), button);
        }
    }

    /// Keeps one of SolidCraft's own buttons, just drawn, to the person at the computer.
    pub(super) fn guard(&self, ctx: &egui::Context, button: egui::Id) {
        if let Ok(mut inner) = self.0.try_borrow_mut() {
            let now = ctx.cumulative_frame_nr();
            inner.own.retain(|_, drawn| now.saturating_sub(*drawn) <= 1);
            inner.own.insert(button, now);
        }
    }

    /// Whether a press at `at`, or of a key without it, would land on a button only the person at
    /// the computer may press. One that is covered, scrolled away or was not drawn is not hit.
    pub(super) fn guards(&self, ctx: &egui::Context, at: Option<egui::Pos2>) -> bool {
        let Ok(inner) = self.0.try_borrow() else { return false };
        let hit = |id: egui::Id| match at {
            None => ctx.memory(|m| m.focused()) == Some(id),
            Some(at) => {
                let on_top = ctx.layer_id_at(at);
                ctx.read_response(id).is_some_and(|r| r.interact_rect.contains(at) && on_top.is_none_or(|top| top == r.layer_id))
            }
        };
        inner.views.values().any(|view| {
            let module = view.described.as_ref().map(|d| &d.module);
            view.person_only.iter().filter_map(|node| view.presentation.control(module?, node)).any(&hit)
        }) || inner.own.iter().filter(|(_, drawn)| ctx.cumulative_frame_nr().saturating_sub(**drawn) <= 1).map(|(id, _)| *id).any(&hit)
    }
}
