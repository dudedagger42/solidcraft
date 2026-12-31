//! What the user chose for the add-ins, kept in `addins.json` in the settings folder, and the
//! Preferences page that changes it.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use craft_addin_host::{Discovered, LaunchSpec, Manifest, Status};
use serde::{Deserialize, Serialize};

use super::leaving::{self, Then};
use crate::SolveApp;
use crate::ui_kit::{self, BackingTooltipExt as _};

/// When an add-in's program runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Policy {
    /// Started when its workspace opens, stopped a while after the user leaves it.
    #[default]
    WhenOpen,
    /// Started when its workspace first opens, then kept until SolidCraft closes.
    KeepRunning,
    /// Started with SolidCraft.
    AtStartup,
}

impl Policy {
    const ALL: [Self; 3] = [Self::WhenOpen, Self::KeepRunning, Self::AtStartup];

    fn label(self) -> &'static str {
        match self {
            Self::WhenOpen => tr!("addins.policy_when_open"),
            Self::KeepRunning => tr!("addins.policy_keep_running"),
            Self::AtStartup => tr!("addins.policy_at_startup"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PerAddin {
    pub enabled: bool,
    /// Listed in the workspace menu.
    pub in_dropdown: bool,
    pub policy: Policy,
}

impl Default for PerAddin {
    fn default() -> Self {
        Self { enabled: true, in_dropdown: true, policy: Policy::WhenOpen }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    /// How long an add-in stays running after the user leaves its workspace.
    pub idle_minutes: u32,
    /// The "Developer add-ins" switch: lets an add-in that was not installed through the installer
    /// run (unpinned, unsigned) once the user has allowed it. Off by default.
    pub developer_addins: bool,
    /// The workspace menu ends with "Add more...".
    pub show_add_more: bool,
    pub addins: BTreeMap<String, PerAddin>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { idle_minutes: 5, developer_addins: false, show_add_more: true, addins: BTreeMap::new() }
    }
}

impl Settings {
    pub(crate) fn of(&self, id: &str) -> PerAddin {
        self.addins.get(id).cloned().unwrap_or_default()
    }

    pub(crate) fn idle(&self) -> Duration {
        Duration::from_secs(u64::from(self.idle_minutes.min(240)) * 60)
    }
}

/// `addins.json` beside the other settings. Tests never read the settings of who runs them.
pub(crate) fn path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    solidcraft_engine::plugin::user_storage::settings_dir().map(|dir| dir.join("addins.json"))
}

/// The settings, or the defaults (Developer add-ins off) where the file is missing or unreadable.
pub(crate) fn load(path: Option<&Path>) -> Settings {
    let Some(path) = path else { return Settings::default() };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Settings::default(),
        Err(e) => {
            log::warn!("add-ins: {} was not read: {e}", path.display());
            return Settings::default();
        }
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|e| {
        log::warn!("add-ins: {} was not read: {e}", path.display());
        Settings::default()
    })
}

/// Writes the settings: beside the file first, so a write that stops half way leaves the old ones.
fn save(path: &Path, settings: &Settings) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = path.with_extension("json.part");
    std::fs::write(&part, serde_json::to_vec_pretty(settings)?)?;
    std::fs::rename(&part, path)
}

/// What the page itself remembers.
#[derive(Default)]
pub(super) struct Page {
    query: String,
    note: Option<String>,
    /// The add-in whose Remove was pressed once.
    removing: Option<String>,
}

enum Act {
    Rescan,
    Stop(String),
    Trust(String),
    Show(PathBuf),
    AskRemove(String),
    Remove(String, PathBuf),
}

/// The choices as Preferences found them, for its Cancel. `None` before the first scan read them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Chosen(Option<Settings>);

pub(crate) fn chosen(app: &SolveApp) -> Chosen {
    Chosen(app.addins.scanned.then(|| app.addins.settings.clone()))
}

/// Cancel: the choices are as they were. Programs that a choice ended meanwhile stay ended, and a
/// script's Cancel does not turn Developer add-ins on again.
pub(crate) fn choose_again(app: &mut SolveApp, Chosen(before): Chosen) {
    let Some(mut before) = before.filter(|before| *before != app.addins.settings) else { return };
    let developer = app.addins.settings.developer_addins;
    before.developer_addins &= developer || !super::person::scripted(app);
    app.addins.settings = before;
    leaving::forget_turned_off(app);
    changed_from(app, developer);
}

/// Whether the installer put it there or this build comes with it, so it runs without the Developer
/// add-ins switch.
fn is_installed(app: &SolveApp, id: &str, spec: &LaunchSpec) -> bool {
    let ships = |trust: &craft_addin_host::TrustSpec| super::trust_of(&app.addins, None).ships(trust);
    spec.trust.as_ref().is_some_and(ships) || app.addins.pins.lock().is_ok_and(|pins| pins.get(id).is_some_and(|pin| pin.publisher_key.is_some()))
}

/// Keeps what changed, and closes the add-ins that were turned off.
fn changed(app: &mut SolveApp) {
    let developer = app.addins.settings.developer_addins;
    changed_from(app, developer);
}

/// The same where Developer add-ins may have changed too: when it was on until now (`developer`),
/// the add-ins that need it are closed with it.
pub(super) fn changed_from(app: &mut SolveApp, developer: bool) {
    if let Some(path) = &app.addins.settings_path
        && let Err(e) = save(path, &app.addins.settings)
    {
        app.set_localized_status(tr!("addins.not_saved", error = &e.to_string()), true);
    }
    let developer_off = developer && !app.addins.settings.developer_addins;
    let running = app.addins.running.iter().map(|(id, r)| (id, &r.sup.spec));
    let started = running.chain(app.addins.starting.iter().map(|(id, s)| (id, &s.spec)));
    let is_off =
        |id: &str, spec: &LaunchSpec| !app.addins.settings.of(id).enabled || (developer_off && spec.trust.is_some() && !is_installed(app, id, spec));
    let off: Vec<String> = started.filter(|(id, spec)| is_off(id, spec)).map(|(id, _)| id.clone()).collect();
    if !off.is_empty() {
        leaving::end(app, Then::TurnOff(off));
    }
    if !developer && app.addins.settings.developer_addins {
        // Nothing keeps them from starting now but the person's yes: the open one asks for it.
        app.addins.failed.retain(|_, failed| !failed.switch);
        if let Some(open) = super::workspace::active_addin(app).filter(|id| !app.addins.failed.contains_key(*id)).map(str::to_owned) {
            super::launch(app, &open);
        }
    }
}

#[cfg(test)]
pub(super) fn turn_off(app: &mut SolveApp, id: &str) {
    app.addins.settings.addins.entry(id.to_owned()).or_default().enabled = false;
    changed(app);
}

/// The user keeps add-ins that were turned off while they had something to lose. One that only lost
/// the Developer add-ins switch goes on until it ends; the switch stays off.
pub(super) fn turn_on_again(app: &mut SolveApp, ids: &[String]) {
    for id in ids {
        app.addins.settings.addins.entry(id.clone()).or_default().enabled = true;
    }
    changed(app);
}

/// Leaves the add-in's workspace if it is open, and stops its program.
pub(super) fn close(app: &mut SolveApp, id: &str) {
    if super::workspace::active_addin(app) == Some(id) {
        super::leave(app);
    }
    super::stop(app, id);
}

/// The X on the workspace menu's "Add more...": gone until the page's switch brings it back.
pub(super) fn hide_add_more(app: &mut SolveApp) {
    app.addins.settings.show_add_more = false;
    changed(app);
    app.set_localized_status(tr!("addins.add_more_hidden").to_owned(), false);
}

/// Restore Defaults: Developer add-ins goes off, and every add-in runs while it is open. One the
/// user turned off stays off.
pub(crate) fn defaults(app: &mut SolveApp) {
    let mut settings = Settings::default();
    let off = app.addins.settings.addins.iter().filter(|(_, per)| !per.enabled);
    settings.addins = off.map(|(id, _)| (id.clone(), PerAddin { enabled: false, ..PerAddin::default() })).collect();
    let developer = std::mem::replace(&mut app.addins.settings, settings).developer_addins;
    changed_from(app, developer);
}

/// Preferences > Add-ins, laid out as the Plugins page is: a card per add-in with its own choices,
/// then the choices for all of them.
pub(crate) fn page(app: &mut SolveApp, ui: &mut egui::Ui) {
    super::ensure_scanned(app);
    let before = app.addins.settings.clone();
    let mut act = None;
    ui_kit::settings_page(ui, |ui| {
        let t = solidcraft_theme::Tokens::get();
        let searching = ui_kit::settings_search::querying(ui);
        ui_kit::settings_heading(ui, tr!("prefs.addins"), tr!("addins.page_intro"));
        if let Some(note) = &app.addins.page.note {
            ui_kit::text(ui, note, ui_kit::Text::Hint("addins_note"));
        }
        if let Some(error) = &app.addins.pins_unreadable {
            ui_kit::text(ui, &tr!("addins.pins_unreadable_all", error = error), ui_kit::Text::Hint("addins_pins"));
        }
        if !searching {
            ui_kit::search_field(ui, ui.scope_id().with("addins_search"), &mut app.addins.page.query, tr!("addins.search"));
        }
        let query = app.addins.page.query.trim().to_lowercase();
        let found: Vec<Discovered> = super::installed(&app.addins).into_iter().cloned().collect();
        let tools: Vec<_> = crate::built_in_tools::among_addins(app).collect();
        let hit = |ui: &egui::Ui, all: bool, texts: &[&str]| {
            if searching {
                all || ui_kit::settings_search::texts_hit(ui, texts)
            } else {
                query.is_empty() || texts.iter().any(|text| text.to_lowercase().contains(&query))
            }
        };
        ui_kit::settings_list_section(ui, "addins_installed", tr!("addins.installed"), Some(&(found.len() + tools.len()).to_string()), |ui| {
            ui.spacing_mut().item_spacing.y = t.space_8;
            let all = ui_kit::settings_search::shows_all(ui);
            if found.is_empty() && tools.is_empty() && (!searching || all) {
                ui_kit::text(ui, tr!("addins.none_installed"), ui_kit::Text::Hint("addins_empty"));
            }
            let mut shown = 0;
            for d in &found {
                let Some(m) = &d.manifest else {
                    if !searching && query.is_empty() {
                        shown += 1;
                        unreadable(ui, d);
                    }
                    continue;
                };
                let texts = [m.name.as_str(), m.id.as_str(), m.description.as_str(), m.version.as_str()];
                if !hit(ui, all, &texts) {
                    continue;
                }
                shown += 1;
                one_result(ui, searching, |ui| act = card(app, ui, d, m).or(act.take()));
            }
            for tool in &tools {
                let texts = [tool.name, tool.about].map(solidcraft_ui_text::tr_by_id);
                if hit(ui, all, &texts) {
                    shown += 1;
                    one_result(ui, searching, |ui| crate::built_in_tools::card(app, ui, tool));
                }
            }
            if !searching && !(found.is_empty() && tools.is_empty()) && shown == 0 {
                ui.label(tr!("addins.none_match"));
            }
        });
        if !searching {
            act = add_more(app, ui).or(act.take());
        }
        crate::built_in_tools::section(app, ui);
        for_all(app, ui);
    });
    if app.addins.settings != before {
        changed_from(app, before.developer_addins);
    }
    if let Some(act) = act {
        carry_out(app, act);
    }
}

/// A card is one search result: all of it shows.
fn one_result(ui: &mut egui::Ui, searching: bool, card: impl FnOnce(&mut egui::Ui)) {
    if searching {
        ui_kit::settings_search::reveal(ui);
        ui_kit::settings_search::push_force(ui);
    }
    card(ui);
    if searching {
        ui_kit::settings_search::pop_force(ui);
    }
}

/// Where more add-ins come from: a folder put beside the others.
fn add_more(app: &SolveApp, ui: &mut egui::Ui) -> Option<Act> {
    let mut act = None;
    ui_kit::settings_list_section(ui, "addins_add", tr!("addins.add_heading"), None, |ui| {
        ui_kit::text(ui, tr!("addins.add_how"), ui_kit::Text::Hint("addins_add_how"));
        ui.horizontal_wrapped(|ui| {
            if let Some(root) = app.addins.roots.first() {
                let list: Vec<String> = app.addins.roots.iter().map(|r| r.display().to_string()).collect();
                let folder = ui_kit::icon_label_button(ui, tr!("addins.show_folder"), "folder", true, false)
                    .backing_on_hover_text(tr!("addins.folders", list = &list.join("; ")));
                crate::scenario::publish_target("prefs:addins:folder", folder.rect);
                if folder.clicked() {
                    act = Some(Act::Show(root.join("addin.json")));
                }
            }
            let again = ui_kit::icon_label_button(ui, tr!("addins.look_again"), "reload", true, false);
            crate::scenario::publish_target("prefs:addins:look_again", again.rect);
            if again.clicked() {
                act = Some(Act::Rescan);
            }
        });
    });
    act
}

/// The choices for all add-ins.
fn for_all(app: &mut SolveApp, ui: &mut egui::Ui) {
    let t = solidcraft_theme::Tokens::get();
    ui_kit::settings_form(ui, t.form_label_width, |ui| {
        ui_kit::settings_row_help(ui, tr!("addins.idle"), tr!("addins.idle_help"), |ui| {
            let now = app.addins.settings.idle_minutes;
            let mut minutes = vec![1, 5, 15, 60];
            if !minutes.contains(&now) {
                minutes.push(now);
            }
            let labels: Vec<String> = minutes.iter().map(|m| tr!("addins.idle_minutes", count = &m.to_string())).collect();
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            let mut index = minutes.iter().position(|m| *m == now).unwrap_or_default();
            ui_kit::dropdown(ui, "addins.idle", &mut index, &labels);
            app.addins.settings.idle_minutes = minutes.get(index).copied().unwrap_or(now);
        });
    });
    let more = ui_kit::checkbox(ui, tr!("addins.show_add_more"), &mut app.addins.settings.show_add_more);
    crate::scenario::publish_target("prefs:addins:add_more", more.rect);
    let was = app.addins.settings.developer_addins;
    let mut on = was;
    let switch = ui_kit::checkbox(ui, tr!("addins.developer"), &mut on);
    crate::scenario::publish_target("prefs:addins:developer", switch.rect);
    if !was {
        app.addins.bridge.guard(ui.ctx(), switch.id);
    }
    ui_kit::text(ui, tr!("addins.developer_help"), ui_kit::Text::Hint("addins_developer_help"));
    // It lets programs run that nobody installed, so no script turns it on.
    if on && !was && super::person::scripted(app) {
        app.set_localized_status(tr!("addins.person_only").to_owned(), false);
    } else {
        app.addins.settings.developer_addins = on;
    }
}

/// A folder whose `addin.json` cannot be read: there is nothing to show of it but why.
fn unreadable(ui: &mut egui::Ui, d: &Discovered) {
    let Status::Blocked(why) = &d.status else { return };
    let t = solidcraft_theme::Tokens::get();
    ui.label(egui::RichText::new(format!("{}: {}", super::name_of(d), why.message())).size(t.font_small).color(t.text_dim));
}

/// What the add-in is doing, for its card's badge, and why it does not run where there is a reason.
fn state(app: &SolveApp, d: &Discovered, m: &Manifest) -> (&'static str, ui_kit::SettingsBadgeTone, Option<String>) {
    use ui_kit::SettingsBadgeTone as Tone;
    let failed = app.addins.failed.get(&m.id).map(|f| f.text.clone());
    match (&d.status, app.addins.running.get(&m.id)) {
        (Status::Blocked(why), _) => (tr!("addins.state_not_available"), Tone::Warning, Some(why.message().to_owned())),
        _ if app.addins.starting.contains_key(&m.id) => (tr!("addins.state_starting"), Tone::Accent, None),
        (_, Some(r)) if r.stopped.is_none() => {
            let unsaved = || r.unsaved.as_ref().map(|what| tr!("addins.not_saved_there", name = &r.name, what = what));
            (tr!("addins.state_running"), Tone::Success, r.unresponsive.clone().or_else(unsaved))
        }
        (_, Some(r)) => (tr!("addins.state_stopped"), Tone::Warning, r.stopped.clone()),
        (_, None) if failed.is_some() => (tr!("addins.state_not_started"), Tone::Warning, failed),
        (_, None) => {
            let none = m.workspaces.is_empty().then(|| tr!("addins.no_workspace", name = &m.name));
            (tr!("addins.state_not_running"), Tone::Neutral, none)
        }
    }
}

/// One add-in's card: the Plugins page's own, with the add-in's icon and its choices in it.
fn card(app: &mut SolveApp, ui: &mut egui::Ui, d: &Discovered, m: &Manifest) -> Option<Act> {
    let id = m.id.as_str();
    let (badge, tone, reason) = state(app, d, m);
    let running = app.addins.starting.contains_key(id) || app.addins.running.get(id).is_some_and(|r| r.stopped.is_none());
    let yes = app.addins.failed.get(id).and_then(|f| f.yes).filter(|_| app.addins.settings.developer_addins);
    let removing = app.addins.page.removing.as_deref() == Some(id);
    // One folder of a root: a root that is itself an add-in is the user's own to move.
    let removable = !is_removed(app, id) && d.dir.parent().is_some_and(|parent| app.addins.roots.iter().any(|root| root == parent));
    let mut per = app.addins.settings.of(id);
    let mut on = per.enabled;
    let labels =
        ui_kit::PluginCardLabels { show_in_folder: solidcraft_ui_text::tr_label("Show in folder"), enabled: tr!("addins.enabled"), update: None };
    let content = ui_kit::PluginCardContent {
        key: id,
        name: &m.name,
        version: &m.version,
        description: &m.description,
        icon: super::logos::logo(app, id).map(ui_kit::Icon::Texture),
    };
    let bridge = app.addins.bridge.clone();
    let mut act = None;
    let own_choices = |ui: &mut egui::Ui| {
        let t = solidcraft_theme::Tokens::get();
        ui.add_space(t.space_8);
        ui.horizontal_wrapped(|ui| {
            let badge = ui_kit::settings_state_badge(ui, badge, tone);
            crate::scenario::publish_rect(&format!("prefs:addin:{id}:state"), badge.rect);
        });
        // Its own line, as long as it is: what to do about it often comes last.
        if let Some(reason) = &reason {
            let text = egui::RichText::new(reason).size(t.font_small).color(t.text_dim);
            let label = ui.add(egui::Label::new(text).wrap());
            crate::scenario::publish_rect(&format!("prefs:addin:{id}:reason"), label.rect);
        }
        ui_kit::checkbox(ui, tr!("addins.in_menu"), &mut per.in_dropdown);
        ui_kit::settings_form(ui, t.form_label_width, |ui| {
            ui_kit::settings_row_help(ui, tr!("addins.runs"), tr!("addins.runs_help"), |ui| {
                let labels = Policy::ALL.map(Policy::label);
                let mut index = Policy::ALL.iter().position(|p| *p == per.policy).unwrap_or_default();
                ui_kit::dropdown(ui, &format!("addins.{id}.policy"), &mut index, &labels);
                per.policy = Policy::ALL.get(index).copied().unwrap_or(per.policy);
            });
        });
        ui.horizontal_wrapped(|ui| {
            let mut button = |ui: &mut egui::Ui, name: &str, label: &str, icon: &str, enabled: bool, danger: bool, then: Act| {
                let r = ui_kit::icon_label_button(ui, label, icon, enabled, danger);
                crate::scenario::publish_target(&format!("prefs:addin:{id}:{name}"), r.rect);
                if r.clicked() {
                    act = Some(then);
                }
                r.id
            };
            button(ui, "stop", tr!("addins.stop_now"), "stop", running, false, Act::Stop(id.to_owned()));
            if let Some(yes) = yes {
                let trust = button(ui, "trust", yes.label(), "shield", true, false, Act::Trust(id.to_owned()));
                bridge.guard(ui.ctx(), trust);
            }
            if removing {
                button(ui, "remove", tr!("addins.remove_now"), "delete", removable, true, Act::Remove(id.to_owned(), d.dir.clone()));
            } else {
                button(ui, "remove", tr!("addins.remove"), "delete", removable, false, Act::AskRemove(id.to_owned()));
            }
        });
    };
    let drawn = ui.push_id(("addin", id), |ui| ui_kit::settings_plugin_card_with_actions(ui, content, &mut on, &labels, own_choices)).inner;
    let ((folder, check, _), ()) = drawn.inner;
    crate::scenario::publish_rect(&format!("prefs:addin:{id}:card"), drawn.response.rect);
    crate::scenario::publish_target(&format!("prefs:addin:{id}"), check.rect);
    crate::scenario::publish_target(&format!("prefs:addin:{id}:folder"), folder.rect);
    if folder.clicked() {
        act = Some(Act::Show(d.dir.join("addin.json")));
    }
    per.enabled = on;
    if per != app.addins.settings.of(id) {
        app.addins.settings.addins.insert(id.to_owned(), per);
    }
    act
}

fn carry_out(app: &mut SolveApp, act: Act) {
    app.addins.page.note = None;
    if !matches!(act, Act::AskRemove(_)) {
        app.addins.page.removing = None;
    }
    match act {
        Act::Rescan => {
            super::rescan(&mut app.addins);
            let count = super::installed(&app.addins).len();
            app.addins.page.note = Some(tr!("addins.found", count = &count.to_string()));
        }
        Act::Stop(id) => leaving::end(app, Then::Close(id)),
        Act::Trust(id) => {
            if super::person::scripted(app) {
                app.set_localized_status(tr!("addins.person_only").to_owned(), false);
            } else {
                super::panels::trust_this_build(app, &id);
            }
        }
        // The service opens the folder of the file it is given.
        Act::Show(file) => {
            if let Some(show) = &app.services.show_in_folder {
                show(&file.display().to_string());
            }
        }
        Act::AskRemove(id) => app.addins.page.removing = Some(id),
        Act::Remove(id, dir) => leaving::end(app, Then::Remove(id, dir)),
    }
}

/// How long the folder of a program that has ended may still be held, by a virus scanner say,
/// before the user is told that it could not be moved.
const HELD_FOR: Duration = Duration::from_secs(3);

/// An add-in's folder that goes once its program has ended: Windows does not move the folder a
/// program runs from.
pub(super) struct Removal {
    pub id: String,
    dir: PathBuf,
    /// When it was first tried.
    since: Option<Instant>,
    /// Its choices, for when the folder cannot be moved.
    was: PerAddin,
}

/// Whether the add-in is on its way out.
pub(super) fn is_removed(app: &SolveApp, id: &str) -> bool {
    app.addins.removals.iter().any(|removal| removal.id == id)
}

/// Stops the add-in, then moves its folder away. It does not start again meanwhile, and is off from
/// here on: when SolidCraft closes before the folder is gone, it stays off.
pub(super) fn remove_now(app: &mut SolveApp, id: &str, dir: &Path) {
    if is_removed(app, id) {
        return;
    }
    close(app, id);
    app.addins.page.note = Some(tr!("addins.stopping_first").to_owned());
    let was = app.addins.settings.of(id);
    app.addins.settings.addins.insert(id.to_owned(), PerAddin { enabled: false, ..was.clone() });
    changed(app);
    app.addins.removals.push(Removal { id: id.to_owned(), dir: dir.to_owned(), since: None, was });
    move_away(app);
}

/// Goes on with the removals; the note on the page says how each ended.
pub(super) fn poll_removals(app: &mut SolveApp, ctx: &egui::Context) {
    move_away(app);
    if !app.addins.removals.is_empty() {
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

fn move_away(app: &mut SolveApp) {
    for mut removal in std::mem::take(&mut app.addins.removals) {
        if app.addins.is_ending(&removal.id) {
            app.addins.removals.push(removal);
            continue;
        }
        let note = match remove(&removal.dir) {
            Ok(to) => {
                // One that is installed again starts with the defaults.
                app.addins.settings.addins.remove(&removal.id);
                changed(app);
                tr!("addins.removed", path = &to.display().to_string())
            }
            Err(_) if removal.since.get_or_insert_with(Instant::now).elapsed() < HELD_FOR => {
                app.addins.removals.push(removal);
                continue;
            }
            Err(e) => {
                app.addins.settings.addins.insert(removal.id, removal.was);
                changed(app);
                tr!("addins.remove_failed", error = &e.to_string())
            }
        };
        app.addins.page.note = Some(note);
        super::rescan(&mut app.addins);
    }
}

/// Moves the add-in's folder into `.removed` beside it: nothing is deleted, and nothing in there is
/// found as an add-in. Its pin stays, so another program does not get in by its id.
fn remove(dir: &Path) -> std::io::Result<PathBuf> {
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name()) else {
        return Err(std::io::Error::other("the add-in's folder has no parent folder"));
    };
    let removed = parent.join(".removed");
    std::fs::create_dir_all(&removed)?;
    let mut to = removed.join(name);
    let mut n = 1;
    while to.exists() {
        n += 1;
        to = removed.join(format!("{}-{n}", name.to_string_lossy()));
    }
    std::fs::rename(dir, &to)?;
    Ok(to)
}
