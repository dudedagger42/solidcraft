//! What the docked add-in panels draw, shared between [`super::panels`] (which fills it in each
//! frame) and the panel runtime's controllers (which only draw).
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use crate::ui_intent::{Described, HostInstance, IntentQueue};

#[derive(Default)]
pub(super) struct View {
    pub described: Option<Arc<Described>>,
    presentation: crate::ui_kit::PresentationState,
    pub title: String,
    pub state: PanelState,
}

/// What stands above the panel's tree: why it is not there or not answering.
#[derive(Clone, Default, PartialEq)]
pub(super) struct PanelState {
    pub note: Option<String>,
    /// The note offers to start the add-in again.
    pub restart: bool,
    /// The note offers "Trust this build" (a developer add-in changed since it was allowed).
    pub trust: bool,
    /// Nobody would answer what the user does in the tree.
    pub off: bool,
}

#[derive(Default)]
pub(super) struct Inner {
    pub views: BTreeMap<String, View>,
    /// What the user did in the panels since the last frame.
    pub input: IntentQueue,
    pub restart: bool,
    pub trust: bool,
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
        let (mut restart, mut trust) = (false, false);
        if let Some(note) = &view.state.note {
            ui.label(note);
            if view.state.restart {
                let button = crate::ui_kit::button(ui, tr!("addins.restart"), crate::ui_kit::Button::Normal);
                crate::scenario::publish_target(&format!("addin:restart:{module}"), button.rect);
                restart = button.clicked();
            }
            if view.state.trust {
                let button = crate::ui_kit::button(ui, tr!("addins.trust_build"), crate::ui_kit::Button::Normal);
                crate::scenario::publish_target(&format!("addin:trust:{module}"), button.rect);
                trust = button.clicked();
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
        inner.trust |= trust && live;
    }
}
