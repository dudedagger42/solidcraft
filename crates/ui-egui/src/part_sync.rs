//! DM-4.4 prototype (build 8): a part copied from another design follows its source file.
//!
//! Source to assembly is automatic: the source files are watched (their times looked at once a
//! second, and again when the window comes back to the front or the design is shown), and a part
//! not edited here takes its source's new history in place (`component.source_update`), with a
//! notice that can undo it. Assembly to source is the user's choice: a part edited here says so in
//! the Browser and its History row, and Push to Source (after a confirm naming the file) saves it
//! into its source, or Keep Local stops it following. When both sides changed, nothing is
//! overwritten: a dialog lists what changed on each side and offers Use Source, Use Assembly or
//! Keep Both. Every outcome can be undone.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant, SystemTime};

use serde_json::json;

use crate::SolveApp;
use crate::browser_links::LinkState;

/// What Undo on a notice takes back.
#[derive(Clone, Debug)]
enum Undo {
    /// The last step of the design.
    Step,
    /// A push: the source file as it was, and the design's step.
    Push { file: String, bytes: Vec<u8> },
}

struct Notice {
    text: String,
    undo: Option<Undo>,
    until: Instant,
    /// The design it is about (`session.uid`), and the design as the step left it: Undo takes
    /// back only that design's step, and only while nothing has been done since.
    doc: u64,
    after: std::sync::Weak<solidcraft_engine::doc::Document>,
    /// The undo steps then, and the last one's design: a step that leaves the design as it was
    /// (a visibility or section change) still counts as something done since.
    steps: usize,
    last: std::sync::Weak<solidcraft_engine::doc::Document>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dialog {
    /// Push to Source's confirm.
    Push(u64),
    /// Both sides changed.
    Conflict(u64),
}

#[derive(Default)]
struct Sync {
    /// Each source file's modified time as last seen, by design.
    seen: BTreeMap<(u64, String), Option<SystemTime>>,
    next_look: Option<Instant>,
    /// The design as last seen, and when it was last asked about.
    doc: usize,
    asked_at: Option<Instant>,
    doc_changed: bool,
    /// Parts (by design and part) already updated or asked about since their file last changed:
    /// an update undone stays undone until the file changes again.
    handled: HashSet<(u64, u64)>,
    notice: Option<Notice>,
    /// The dialog open, and the design it is about.
    dialog: Option<(u64, Dialog)>,
}

thread_local! {
    static SYNC: RefCell<Sync> = RefCell::new(Sync::default());
}

/// A source path as the engine reads it: beside the design when it is relative.
fn resolved(app: &SolveApp, file: &str) -> std::path::PathBuf {
    let path = std::path::PathBuf::from(file);
    match app.session.path.as_deref().and_then(|f| std::path::Path::new(f).parent()) {
        Some(here) if path.is_relative() => here.join(path),
        _ => path,
    }
}

fn file_name(file: &str) -> String {
    std::path::Path::new(file).file_name().map_or_else(|| file.to_string(), |n| n.to_string_lossy().into_owned())
}

fn part_name(app: &SolveApp, part: u64) -> String {
    app.session.doc.components.iter().find(|c| c.id == part).map_or_else(|| "The part".to_string(), |c| c.name.clone())
}

fn source_file(app: &SolveApp, part: u64) -> Option<String> {
    app.session.doc.sources.get(&part).map(|s| resolved(app, &s.path).to_string_lossy().into_owned())
}

/// What the Browser and the History say after a copied part's name: "Edited here" while it has
/// changes its source has not, "Kept local" once it no longer follows its source.
pub(crate) fn status(app: &SolveApp, part: u64) -> Option<&'static str> {
    let sync = app.tree.links.get(part)?.sync.as_ref()?;
    if sync.keep_local {
        Some("Kept local")
    } else if sync.edited {
        Some("Edited here")
    } else {
        None
    }
}

fn notify(app: &SolveApp, text: String, undo: Option<Undo>) {
    let (doc, after) = (app.session.uid, std::sync::Arc::downgrade(&app.session.doc));
    let steps = app.session.undo.len();
    let last = app.session.undo.last().map_or_else(std::sync::Weak::new, |step| std::sync::Arc::downgrade(&step.doc));
    SYNC.with(|s| s.borrow_mut().notice = Some(Notice { text, undo, until: Instant::now() + Duration::from_secs(10), doc, after, steps, last }));
}

/// Takes the source's new history into `part` (in place); `why` says what the notice adds.
pub(crate) fn update(app: &mut SolveApp, part: u64, why: &str) {
    let name = part_name(app, part);
    let file = source_file(app, part).unwrap_or_default();
    match app.run("component.source_update", json!({ "component": part })) {
        Ok(_) => notify(app, format!("{name} updated from {}{why}", file_name(&file)), Some(Undo::Step)),
        Err(e) => app.set_status(format!("Update from Source: {e}"), true),
    }
}

/// Saves `part` into its source file, keeping the file as it was for Undo.
pub(crate) fn push(app: &mut SolveApp, part: u64) {
    let name = part_name(app, part);
    let Some(file) = source_file(app, part) else { return };
    let bytes = std::fs::read(&file).ok();
    match app.run("component.source_push", json!({ "component": part })) {
        Ok(_) => notify(app, format!("{name} pushed to {}", file_name(&file)), bytes.map(|bytes| Undo::Push { file, bytes })),
        Err(e) => app.set_status(format!("Push to Source: {e}"), true),
    }
}

/// Keep Local (`keep`) or follow the source again.
pub(crate) fn keep_local(app: &mut SolveApp, part: u64, keep: bool) {
    let name = part_name(app, part);
    let file = source_file(app, part).map(|f| file_name(&f)).unwrap_or_default();
    match app.run("component.source_keep_local", json!({ "component": part, "keep": keep })) {
        Ok(_) => {
            let text = if keep { format!("{name} kept local: it no longer follows {file}") } else { format!("{name} follows {file} again") };
            notify(app, text, Some(Undo::Step));
            let key = (app.session.uid, part);
            SYNC.with(|s| s.borrow_mut().handled.remove(&key));
            app.tree.links.recheck();
        }
        Err(e) => app.set_status(format!("Keep Local: {e}"), true),
    }
}

/// Opens Push to Source's confirm for `part`.
pub(crate) fn ask_push(app: &SolveApp, part: u64) {
    let doc = app.session.uid;
    SYNC.with(|s| s.borrow_mut().dialog = Some((doc, Dialog::Push(part))));
}

/// Once a frame, after the link badges: watch the source files, and act on what the badges say.
pub(crate) fn tick(app: &mut SolveApp, ctx: &egui::Context) {
    // A dialog about another design (another tab, or one closed or reopened since) goes; a
    // conflict it asked about is asked again when that design is shown, and a push it confirmed
    // is the user's to start again. A notice stays, hidden, with its Undo (a push's Undo is the
    // only way to put the file back) until its design is shown again.
    let uid = app.session.uid;
    SYNC.with(|s| {
        let mut s = s.borrow_mut();
        if let Some((doc, dialog)) = s.dialog.filter(|(doc, _)| *doc != uid) {
            s.dialog = None;
            if let Dialog::Conflict(part) = dialog {
                s.handled.remove(&(doc, part));
            }
        }
    });
    if app.session.doc.sources.is_empty() {
        return;
    }
    let now = Instant::now();
    let files: Vec<(u64, String)> =
        app.session.doc.sources.iter().map(|(part, s)| (*part, resolved(app, &s.path).to_string_lossy().into_owned())).collect();
    let doc = std::sync::Arc::as_ptr(&app.session.doc) as usize;
    let uid = app.session.uid;
    let recheck = SYNC.with(|s| {
        let mut s = s.borrow_mut();
        let mut recheck = false;
        // The source files, once a second. Every part of a file that changed is looked at again.
        if s.next_look.is_none_or(|t| now >= t) {
            s.next_look = Some(now + Duration::from_secs(1));
            let mut changed = HashSet::new();
            for (_, file) in &files {
                if changed.contains(file) {
                    continue;
                }
                let time = std::fs::metadata(file).and_then(|m| m.modified()).ok();
                // A file not seen before (a part relinked to it) is looked at afresh too.
                if s.seen.insert((uid, file.clone()), time).is_none_or(|was| was != time) {
                    changed.insert(file.clone());
                }
            }
            for (part, file) in &files {
                if changed.contains(file) {
                    recheck = true;
                    s.handled.remove(&(uid, *part));
                }
            }
        }
        // The design changed (an edit may make a part "Edited here"): asked about at most twice a
        // second.
        if s.doc != doc {
            s.doc = doc;
            s.doc_changed = true;
        }
        if s.doc_changed && s.asked_at.is_none_or(|t| now.duration_since(t) > Duration::from_millis(500)) {
            s.doc_changed = false;
            s.asked_at = Some(now);
            recheck = true;
        }
        recheck
    });
    if recheck {
        app.tree.links.recheck();
    }
    ctx.request_repaint_after(Duration::from_millis(500));
    // Nothing changes under an open sketch or feature dialog: it waits until they close.
    if app.dialog.is_some() || app.session.active_sketch.is_some() {
        return;
    }
    // What the badges say: a changed source updates a part not edited here, or asks (one dialog
    // at a time; the next asks once it closes).
    let mut updates = Vec::new();
    SYNC.with(|s| {
        let mut s = s.borrow_mut();
        let mut parts: Vec<(&u64, &crate::browser_links::LinkBadge)> = app.tree.links.all().collect();
        parts.sort_by_key(|(part, _)| **part);
        for (part, badge) in parts {
            let Some(sync) = &badge.sync else { continue };
            if !app.session.doc.sources.contains_key(part) || badge.state != LinkState::Changed || sync.keep_local {
                continue;
            }
            if s.handled.contains(&(uid, *part)) {
                continue;
            }
            if !sync.edited {
                s.handled.insert((uid, *part));
                updates.push(*part);
            } else if s.dialog.is_none() {
                s.handled.insert((uid, *part));
                s.dialog = Some((uid, Dialog::Conflict(*part)));
            }
        }
    });
    for part in updates {
        update(app, part, "");
    }
}

/// Draws the notice and the dialogs.
pub(crate) fn show(app: &mut SolveApp, ctx: &egui::Context) {
    show_notice(app, ctx);
    // (A dialog about another design was dropped by `tick`.)
    let Some(dialog) = SYNC.with(|s| s.borrow().dialog.filter(|(doc, _)| *doc == app.session.uid).map(|(_, d)| d)) else { return };
    let part = match dialog {
        Dialog::Push(part) | Dialog::Conflict(part) => part,
    };
    if !app.session.doc.sources.contains_key(&part) {
        SYNC.with(|s| s.borrow_mut().dialog = None);
        return;
    }
    let name = part_name(app, part);
    let file = source_file(app, part).unwrap_or_default();
    let mut open = true;
    let mut chosen: Option<&'static str> = None;
    let title = match dialog {
        Dialog::Push(_) => "Push to Source".to_string(),
        Dialog::Conflict(_) => format!("{name} changed in both places"),
    };
    let response = egui::Window::new(title)
        .id(egui::Id::unique("dm44_sync_dialog"))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .open(&mut open)
        .show(ctx, |ui| {
            ui.set_max_width(420.0);
            match dialog {
                Dialog::Push(_) => {
                    ui.label(format!("Save {name}'s history into its source file?"));
                    ui.label(egui::RichText::new(&file).monospace());
                    ui.label("This replaces what is in that file. Undo on the notice puts the file back.");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let push = crate::ui_kit::button(ui, format!("Push to {}", file_name(&file)), crate::ui_kit::Button::Primary);
                        crate::scenario::publish_handle("dm44_sync:push", push.rect.center());
                        if push.clicked() {
                            chosen = Some("push");
                        }
                        if crate::ui_kit::button(ui, "Cancel", crate::ui_kit::Button::Normal).clicked() {
                            chosen = Some("cancel");
                        }
                    });
                }
                Dialog::Conflict(_) => {
                    let sync = app.tree.links.get(part).and_then(|b| b.sync.clone()).unwrap_or_default();
                    ui.label(format!("{name} was changed here, and its source file was saved with changes too. Nothing has been overwritten."));
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(format!("In {}:", file_name(&file))).strong());
                    for change in &sync.there {
                        ui.label(format!("  {change}"));
                    }
                    ui.label(egui::RichText::new("Here:").strong());
                    for change in &sync.here {
                        ui.label(format!("  {change}"));
                    }
                    ui.add_space(6.0);
                    ui.label(format!("Use Assembly saves this part into {file}."));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        for (id, text, kind) in [
                            ("source", "Use Source", crate::ui_kit::Button::Normal),
                            ("assembly", "Use Assembly", crate::ui_kit::Button::Normal),
                            ("both", "Keep Both", crate::ui_kit::Button::Primary),
                        ] {
                            let b = crate::ui_kit::button(ui, text, kind);
                            crate::scenario::publish_handle(&format!("dm44_sync:{id}"), b.rect.center());
                            if b.clicked() {
                                chosen = Some(id);
                            }
                        }
                    });
                }
            }
        });
    if let Some(r) = &response {
        crate::scenario::publish_rect("dm44_sync_dialog", r.response.rect);
    }
    if !open {
        chosen = chosen.or(Some("cancel"));
    }
    let Some(chosen) = chosen else { return };
    SYNC.with(|s| s.borrow_mut().dialog = None);
    match chosen {
        "push" | "assembly" => push(app, part),
        "source" => update(app, part, " (the edits here were replaced)"),
        "both" => keep_local(app, part, true),
        _ => {}
    }
}

fn show_notice(app: &mut SolveApp, ctx: &egui::Context) {
    let uid = app.session.uid;

    let Some((text, undo)) = SYNC.with(|s| {
        let mut s = s.borrow_mut();
        // A notice hidden behind another design does not run out meanwhile.
        if let Some(n) = s.notice.as_mut().filter(|n| n.doc != uid) {
            n.until = n.until.max(Instant::now() + Duration::from_secs(10));
        }
        if s.notice.as_ref().is_some_and(|n| Instant::now() >= n.until) {
            s.notice = None;
        }
        // Shown only over its own design; Undo only while its step is still the last one.
        let unchanged = |n: &Notice| {
            n.after.upgrade().is_some_and(|d| std::sync::Arc::ptr_eq(&d, &app.session.doc))
                && app.session.undo.len() == n.steps
                && app.session.undo.last().is_some_and(|step| n.last.upgrade().is_some_and(|d| std::sync::Arc::ptr_eq(&d, &step.doc)))
        };
        s.notice.as_ref().filter(|n| n.doc == uid).map(|n| (n.text.clone(), n.undo.clone().filter(|_| unchanged(n))))
    }) else {
        return;
    };
    let mut undone = false;
    let mut closed = false;
    egui::Area::new(egui::Id::unique("dm44_sync_notice"))
        .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -150.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(&text);
                    if undo.is_some() {
                        let b = crate::ui_kit::button(ui, "Undo", crate::ui_kit::Button::Normal);
                        crate::scenario::publish_handle("dm44_sync_undo", b.rect.center());
                        undone = b.clicked();
                    }
                    closed = crate::ui_kit::button(ui, "OK", crate::ui_kit::Button::Normal).clicked();
                });
            });
            crate::scenario::publish_rect("dm44_sync_notice", ui.min_rect());
        });
    ctx.request_repaint_after(Duration::from_millis(250));
    if undone {
        match undo {
            Some(Undo::Push { file, bytes }) => {
                if let Err(e) = std::fs::write(&file, bytes) {
                    app.set_status(format!("Undo push: {file}: {e}"), true);
                }
                let _ = app.run("edit.undo", json!({}));
            }
            Some(Undo::Step) => {
                let _ = app.run("edit.undo", json!({}));
            }
            None => {}
        }
        app.tree.links.recheck();
    }
    if undone || closed {
        SYNC.with(|s| s.borrow_mut().notice = None);
    }
}

/// What a test or the control port reads: the notice's text and the dialog open.
pub(crate) fn state() -> serde_json::Value {
    SYNC.with(|s| {
        let s = s.borrow();
        json!({
            "notice": s.notice.as_ref().map(|n| n.text.clone()),
            "dialog": s.dialog.map(|(_, d)| match d {
                Dialog::Push(p) => json!({ "push": p }),
                Dialog::Conflict(p) => json!({ "conflict": p }),
            }),
        })
    })
}
