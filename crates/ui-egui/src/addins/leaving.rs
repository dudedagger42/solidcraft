//! The question before SolidCraft ends an add-in that still works or has work that is not saved
//! (`files.unsaved`). [`super::stop_idle`] never ends one; every other way asks here first.
use std::path::PathBuf;

use super::State;
use crate::SolveApp;
use crate::ui_kit;

/// What is done once nothing would be lost, or the user agreed to lose it.
pub(super) enum Then {
    /// Leave its workspace and stop it.
    Close(String),
    /// The same for the add-ins that were just turned off; they are on again when the user keeps them.
    TurnOff(Vec<String>),
    Restart(String),
    Remove(String, PathBuf),
    /// Close SolidCraft: every add-in ends.
    Quit,
}

/// The question that is open.
pub(super) struct Question {
    then: Then,
    /// What would be lost, a line per add-in.
    lines: Vec<String>,
}

/// What would be lost if these add-ins ended now.
fn lost<'a>(state: &mut State, ids: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    let mut lines = Vec::new();
    for id in ids {
        let Some(running) = state.running.get_mut(id).filter(|r| r.stopped.is_none()) else { continue };
        if let Some(what) = &running.unsaved {
            lines.push(tr!("addins.not_saved_there", name = &running.name, what = what));
        } else if running.works() {
            lines.push(tr!("addins.still_works", name = &running.name));
        }
    }
    lines
}

fn lost_by_all(state: &mut State) -> Vec<String> {
    let ids: Vec<String> = state.running.keys().cloned().collect();
    lost(state, &ids)
}

/// Does `then`, after the user agreed where that loses something.
pub(super) fn end(app: &mut SolveApp, then: Then) {
    let state = &mut app.addins;
    let lines = match &then {
        Then::Close(id) | Then::Restart(id) | Then::Remove(id, _) => lost(state, [id]),
        Then::TurnOff(ids) => lost(state, ids),
        Then::Quit => lost_by_all(state),
    };
    if lines.is_empty() {
        return carry_out(app, then);
    }
    // One question at a time: an older one is answered with "keep".
    if let Some(older) = app.addins.question.take() {
        keep(app, older.then);
    }
    app.addins.question = Some(Question { then, lines });
}

fn carry_out(app: &mut SolveApp, then: Then) {
    match then {
        Then::Close(id) => super::settings::close(app, &id),
        Then::TurnOff(ids) => ids.iter().for_each(|id| super::settings::close(app, id)),
        Then::Restart(id) => {
            super::stop(app, &id);
            super::launch(app, &id);
        }
        Then::Remove(id, dir) => super::settings::remove_now(app, &id, &dir),
        // A quit that ended meanwhile leaves no yes behind for the next one.
        Then::Quit => app.addins.quit_agreed = app.docs.quitting.is_some(),
    }
}

/// The user keeps the add-ins running.
fn keep(app: &mut SolveApp, then: Then) {
    match then {
        Then::TurnOff(ids) => super::settings::turn_on_again(app, &ids),
        Then::Quit => crate::documents::quit_cancelled(app),
        Then::Close(_) | Then::Restart(_) | Then::Remove(..) => {}
    }
}

/// The add-ins that were turned off are on again: there is nothing to ask about them any more.
pub(super) fn forget_turned_off(app: &mut SolveApp) {
    app.addins.question.take_if(|question| matches!(question.then, Then::TurnOff(_)));
}

/// Whether SolidCraft may close as far as the add-ins go. Asks when it may not; the answer comes in
/// a later frame.
pub(crate) fn may_quit(app: &mut SolveApp) -> bool {
    if std::mem::take(&mut app.addins.quit_agreed) {
        return true;
    }
    if app.addins.question.is_none() {
        end(app, Then::Quit);
    }
    std::mem::take(&mut app.addins.quit_agreed)
}

/// A quit starts or was called off: neither a question nor a yes of an earlier one counts.
pub(crate) fn forget_quit(app: &mut SolveApp) {
    app.addins.quit_agreed = false;
    app.addins.question.take_if(|question| matches!(question.then, Then::Quit));
}

/// What the add-ins would lose, for a quit that may not ask.
pub(crate) fn unsaved(app: &mut SolveApp) -> Vec<String> {
    lost_by_all(&mut app.addins)
}

pub(super) fn show(app: &mut SolveApp, ctx: &egui::Context) {
    let Some(question) = &app.addins.question else { return };
    let ok = match question.then {
        Then::Quit => tr!("addins.quit_anyway"),
        _ => tr!("addins.stop_anyway"),
    };
    let (closed, action) = ui_kit::Confirm::new(egui::Id::unique("sc_addin_loss"), "status_warning", tr!("addins.lose_title"))
        .tone(ui_kit::Tone::Warning)
        .actions(ok, tr!("addins.keep_running"), None)
        .selected(ui_kit::Action::Cancel)
        .show(ctx, true, |ui| {
            for (index, line) in question.lines.iter().enumerate() {
                ui.push_id(index, |ui| ui_kit::text(ui, line, ui_kit::Text::Report("addin_loss", false)));
            }
            ui_kit::text(ui, tr!("addins.lose_detail"), ui_kit::Text::Report("addin_loss_detail", false));
        });
    let escaped = ctx.input(|x| x.key_pressed(egui::Key::Escape));
    if escaped {
        app.esc_handled = true;
    }
    let kept = closed || escaped || action == ui_kit::Action::Cancel;
    if !kept && action != ui_kit::Action::Ok {
        return;
    }
    // To keep everything is anyone's to say, to lose it only the person's.
    if !kept && super::person::scripted(app) {
        app.set_localized_status(tr!("addins.person_only").to_owned(), false);
        return ctx.request_repaint();
    }
    if let Some(Question { then, .. }) = app.addins.question.take() {
        if kept { keep(app, then) } else { carry_out(app, then) }
    }
    ctx.request_repaint();
}
