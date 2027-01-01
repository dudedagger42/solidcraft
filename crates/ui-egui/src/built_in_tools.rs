//! Tools that ship in SolidCraft but can be turned off: a workspace of their own in the workspace
//! menu, and a switch in Preferences: on the Add-ins page, or on Plugins in a build without add-ins.
//! On the Add-ins page a tool can stand among the add-ins ([`Place::AddIn`]), with a card like theirs.
//!
//! A tool is one entry in [`TOOLS`]. [`Prefs::built_in_tools`] keeps what the user chose; code of a
//! tool that shows anything outside its workspace asks [`is_on`] first. The section and the menu rows
//! are not there while the list is empty.
mod calls;
pub(crate) mod window;

use std::collections::BTreeMap;

use serde_json::json;

use crate::SolveApp;
use crate::prefs::Prefs;
use crate::ui_kit::{self, BackingTooltipExt as _};
#[allow(unused_imports, reason = "for the tools, which a build may have none of")]
pub(crate) use calls::{Answer, Work};
pub(crate) use calls::{ToolCommand, intercept, listed as listed_commands, poll};

/// Where Preferences > Add-ins lists a tool. It makes no other difference.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code, reason = "a build has one, the other or none of them"))]
pub(crate) enum Place {
    /// Under Built-in tools, a line with a switch.
    BuiltIn,
    /// Among the installed add-ins, a card with what it is for: an app of its own that is compiled in.
    AddIn,
}

/// One tool. `name`, `about`, `tabs` and `when_off` are ids of catalog sentences.
#[cfg_attr(not(any(feature = "fieldcraft", feature = "pcbcraft")), allow(dead_code, reason = "nothing makes one while the list is empty"))]
pub(crate) struct Tool {
    /// `builtin:<name>`: the workspace as [`crate::workspace::enter`] takes it, and the key of its
    /// saved switch.
    pub id: &'static str,
    pub name: &'static str,
    /// The two lines of its row in the workspace menu: what it is for, and its ribbon tabs.
    pub about: &'static str,
    pub tabs: &'static str,
    /// The kit's name of its picture, drawn where it has no logo.
    pub icon: &'static str,
    /// Its own logo, a square PNG of 32 to 2048 px (`include_bytes!`), shown in its own colours in place
    /// of `icon`.
    pub logo: Option<&'static [u8]>,
    pub place: Place,
    /// The first part of its commands' ids (`gear` of `gear.create`), for `workspace.list`.
    pub families: &'static [&'static str],
    /// What an agent can do with it, as an add-in's commands ([`calls`]).
    pub commands: &'static [ToolCommand],
    pub on_by_default: bool,
    /// What turning it off leaves behind, shown while it is off: what a design holds of it stays.
    pub when_off: &'static str,
    /// Its own ribbon and panel; `None`: the workspace is Design's with something added.
    pub window: Option<&'static window::Window>,
    /// Shows its workspace. The one that was open has been left already. The ribbon goes back to
    /// Design's first tab from a tab SolidCraft does not have.
    pub enter: fn(&mut SolveApp) -> Result<(), String>,
    /// Puts back what `enter` changed; also called when it is turned off while it is open.
    pub leave: fn(&mut SolveApp),
}

const TOOLS: &[Tool] = &[
    #[cfg(all(feature = "fieldcraft", not(target_arch = "wasm32")))]
    crate::fieldcraft::TOOL,
    #[cfg(all(feature = "pcbcraft", not(target_arch = "wasm32")))]
    crate::pcbcraft::TOOL,
];

/// The list, and the tool whose workspace the window shows.
pub(crate) struct State {
    pub tools: &'static [Tool],
    open: Option<&'static Tool>,
    shown: window::Shown,
    /// The logos on the graphics card, by tool; `None` where the picture is not usable.
    logos: BTreeMap<&'static str, Option<egui::TextureHandle>>,
    /// Commands that work on their answer.
    working: Vec<calls::Working>,
}

impl Default for State {
    fn default() -> Self {
        Self { tools: TOOLS, open: None, shown: window::Shown::default(), logos: BTreeMap::new(), working: Vec::new() }
    }
}

/// Whether commands of this family are a tool's, also of one that is off.
#[cfg_attr(not(feature = "addins"), allow(dead_code, reason = "add-ins ask it"))]
pub(crate) fn has_family(app: &SolveApp, family: &str) -> bool {
    let of = |tool: &Tool| {
        let own = tool.commands.iter().filter_map(|command| command.id.split('.').next());
        tool.families.iter().copied().chain(own).any(|own| own.eq_ignore_ascii_case(family))
    };
    app.built_in_tools.tools.iter().any(of)
}

/// Whether a command works on its answer.
pub(crate) fn working(app: &SolveApp) -> bool {
    !app.built_in_tools.working.is_empty()
}

/// Whether the user has the tool on.
pub(crate) fn is_on(prefs: &Prefs, tool: &Tool) -> bool {
    prefs.built_in_tools.get(tool.id).copied().unwrap_or(tool.on_by_default)
}

/// The tool whose workspace is open.
pub(crate) fn open(app: &SolveApp) -> Option<&'static Tool> {
    app.built_in_tools.open
}

pub(crate) fn enter(app: &mut SolveApp, id: &str) -> Result<(), String> {
    if open(app).is_some_and(|tool| tool.id == id) {
        return Ok(());
    }
    if !crate::plugin_workspaces::switchable(app) {
        return Err(tr!(app, "ui.plugin_workspace.unavailable").to_owned());
    }
    let tool = app.built_in_tools.tools.iter().find(|tool| tool.id == id).ok_or_else(|| tr!("addins.unknown_workspace", id = id))?;
    if !is_on(&app.preferences, tool) {
        return Err(tr!("addins.built_in_is_off", name = solidcraft_ui_text::tr_by_id(tool.name)));
    }
    show(app, tool)
}

/// Shows a tool that has to ask something before it or the window closes: also over an open dialog, which is
/// there again afterwards, and when it was just turned off.
#[cfg_attr(not(feature = "pcbcraft"), allow(dead_code, reason = "for a tool with documents of its own"))]
pub(crate) fn show_to_ask(app: &mut SolveApp, tool: &'static Tool) -> Result<(), String> {
    if open(app).is_some_and(|open| open.id == tool.id) { Ok(()) } else { show(app, tool) }
}

fn show(app: &mut SolveApp, tool: &'static Tool) -> Result<(), String> {
    if let Some(reason) = crate::plugin_workspaces::leave_best_effort(app) {
        app.messages.push(&reason, true, crate::now_ms());
    }
    leave(app);
    crate::addins::leave(app);
    (tool.enter)(app)?;
    app.built_in_tools.open = Some(tool);
    window::show_tab(app, 0);
    Ok(())
}

pub(crate) fn leave(app: &mut SolveApp) {
    if let Some(tool) = app.built_in_tools.open.take() {
        (tool.leave)(app);
    }
}

/// Its name and the kit's name of its picture, for the workspace switcher.
pub(crate) fn active_label(app: &SolveApp) -> Option<(String, String)> {
    open(app).map(|tool| (solidcraft_ui_text::tr_by_id(tool.name).to_owned(), tool.icon.to_owned()))
}

/// Puts the logos on the graphics card, once.
pub(crate) fn upload_logos(app: &mut SolveApp, ctx: &egui::Context) {
    let State { tools, logos, .. } = &mut app.built_in_tools;
    for tool in *tools {
        let Some(png) = tool.logo.filter(|_| !logos.contains_key(tool.id)) else { continue };
        let logo = crate::app_logo::decode(png).map_err(|e| log::warn!("{}: its logo: {e}", tool.id)).ok();
        logos.insert(tool.id, logo.map(|image| crate::app_logo::upload(ctx, format!("tool-logo-{}", tool.id), image)));
    }
}

/// For a test that draws on in another context: the logos are uploaded there too.
#[cfg(all(test, feature = "fieldcraft"))]
pub(crate) fn forget_logos(app: &mut SolveApp) {
    app.built_in_tools.logos.clear();
}

fn logo(app: &SolveApp, tool: &Tool) -> Option<egui::TextureId> {
    app.built_in_tools.logos.get(tool.id)?.as_ref().map(egui::TextureHandle::id)
}

/// The logo of the tool `id`, wherever it is shown.
#[allow(dead_code, reason = "for the tools, which a build may have none of")]
pub(crate) fn tool_logo(app: &SolveApp, id: &str) -> Option<egui::TextureId> {
    logo(app, app.built_in_tools.tools.iter().find(|tool| tool.id == id)?)
}

/// The logo of the tool whose workspace is open, for the workspace switcher.
pub(crate) fn active_logo(app: &SolveApp) -> Option<egui::TextureId> {
    logo(app, open(app)?)
}

/// Leaves a tool that was turned off while its workspace is open.
pub(crate) fn leave_if_off(app: &mut SolveApp) {
    if open(app).is_some_and(|tool| !is_on(&app.preferences, tool)) && !crate::pcbcraft::asking(app) {
        leave(app);
    }
}

/// The rows of the tools that are on, as large as Design's.
pub(crate) fn menu_items(app: &SolveApp) -> Vec<ui_kit::Item> {
    let enabled = crate::plugin_workspaces::switchable(app);
    let on = app.built_in_tools.tools.iter().filter(|tool| is_on(&app.preferences, tool));
    on.map(|tool| {
        let current = open(app).is_some_and(|open| open.id == tool.id);
        let mut item = crate::context_menu::act(&format!("ui.workspace.{}", tool.id), solidcraft_ui_text::tr_by_id(tool.name), tool.icon)
            .with(json!({ "workspace": tool.id }))
            .key(if current { "current" } else { "" })
            .on(enabled);
        if let Some(logo) = logo(app, tool) {
            item.icon = ui_kit::ItemIcon::texture(logo);
        }
        if !enabled {
            item.tip = Some(tr!(app, "ui.plugin_workspace.unavailable").to_owned());
        }
        item.aliases.push(format!("workspace:menu:{}", tool.id));
        item.detail(ui_kit::ItemDetail {
            lines: vec![solidcraft_ui_text::tr_by_id(tool.about).to_owned(), solidcraft_ui_text::tr_by_id(tool.tabs).to_owned()],
            badge: current.then(|| tr!("ui.workspace_current").to_string()),
            ramp: None,
        })
    })
    .collect()
}

/// The tools that are on, for `workspace.list`.
pub(crate) fn listed(app: &SolveApp) -> Vec<solidcraft_engine::addins::Workspace> {
    let on = app.built_in_tools.tools.iter().filter(|tool| is_on(&app.preferences, tool));
    on.map(|tool| solidcraft_engine::addins::Workspace {
        id: tool.id.to_owned(),
        name: solidcraft_ui_text::tr_by_id(tool.name).to_owned(),
        about: solidcraft_ui_text::tr_by_id(tool.about).to_owned(),
        families: tool.families.iter().map(|family| (*family).to_owned()).collect(),
    })
    .collect()
}

/// The tools the Add-ins page lists among the add-ins.
#[cfg(all(feature = "addins", not(target_arch = "wasm32")))]
pub(crate) fn among_addins(app: &SolveApp) -> impl Iterator<Item = &'static Tool> + use<> {
    app.built_in_tools.tools.iter().filter(|tool| tool.place == Place::AddIn)
}

/// Its card there: an add-in's, without a folder to show or a program to start and stop.
#[cfg(all(feature = "addins", not(target_arch = "wasm32")))]
pub(crate) fn card(app: &mut SolveApp, ui: &mut egui::Ui, tool: &Tool) {
    let mut on = is_on(&app.preferences, tool);
    let content = ui_kit::PluginCardContent {
        key: tool.id,
        name: solidcraft_ui_text::tr_by_id(tool.name),
        version: "",
        description: solidcraft_ui_text::tr_by_id(tool.about),
        icon: Some(logo(app, tool).map_or(ui_kit::Icon::Kit(tool.icon), ui_kit::Icon::Texture)),
    };
    let labels = ui_kit::PluginCardLabels { show_in_folder: "", enabled: tr!("addins.enabled"), update: None };
    let was = on;
    let note = |ui: &mut egui::Ui| {
        let t = solidcraft_theme::Tokens::get();
        ui.add_space(t.space_8);
        ui_kit::settings_state_badge(ui, tr!("addins.compiled_in"), ui_kit::SettingsBadgeTone::Neutral);
        if !was {
            ui_kit::text(ui, solidcraft_ui_text::tr_by_id(tool.when_off), ui_kit::Text::Hint(tool.id));
        }
    };
    let drawn = ui.push_id(("built_in", tool.id), |ui| ui_kit::settings_plugin_card_with_actions(ui, content, &mut on, &labels, note)).inner;
    let ((_, switch, _), ()) = drawn.inner;
    crate::scenario::publish_rect(&format!("prefs:built_in:{}:card", tool.id), drawn.response.rect);
    crate::scenario::publish_target(&format!("prefs:built_in:{}", tool.id), switch.rect);
    if on != was {
        app.preferences.built_in_tools.insert(tool.id.to_owned(), on);
    }
}

/// A switch for each tool, with its picture and name, but for those the page already lists as add-ins.
pub(crate) fn section(app: &mut SolveApp, ui: &mut egui::Ui) {
    let on_addins_page = crate::prefs::PAGE_BUILT_IN != crate::prefs::PAGE_PLUGINS;
    let tools: Vec<&'static Tool> = app.built_in_tools.tools.iter().filter(|tool| !(on_addins_page && tool.place == Place::AddIn)).collect();
    if tools.is_empty() {
        return;
    }
    let logos: Vec<_> = tools.iter().map(|tool| logo(app, tool)).collect();
    let prefs = &mut app.preferences;
    ui_kit::settings_list_section(ui, "addins_built_in", tr!("addins.built_in"), None, |ui| {
        for (tool, logo) in tools.iter().zip(&logos) {
            let mut on = is_on(prefs, tool);
            let icon = logo.map_or(ui_kit::Icon::Kit(tool.icon), ui_kit::Icon::Texture);
            let switch = ui_kit::checkbox_icon(ui, solidcraft_ui_text::tr_by_id(tool.name), icon, &mut on);
            crate::scenario::publish_target(&format!("prefs:built_in:{}", tool.id), switch.rect);
            if switch.backing_on_hover_text(solidcraft_ui_text::tr_by_id(tool.about)).changed() {
                prefs.built_in_tools.insert(tool.id.to_owned(), on);
            }
            if !on {
                ui_kit::text(ui, solidcraft_ui_text::tr_by_id(tool.when_off), ui_kit::Text::Hint(tool.id));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::{Harness, rect_of};

    fn listed(h: &Harness) -> Vec<String> {
        crate::context_menu::items(&h.app, &crate::context_menu::Target::Workspace).into_iter().map(|i| i.id).collect()
    }

    /// A built-in tool has a row in the workspace menu and a switch in Preferences; turned off it is
    /// left, its row goes, and the choice is one of the preferences.
    #[test]
    fn a_built_in_tool_is_a_workspace_that_can_be_turned_off() {
        const ID: &str = "builtin:sums";
        static SUMS: &[Tool] = &[Tool {
            id: ID,
            name: "addins.built_in",
            about: "addins.page_intro",
            tabs: "addins.runs",
            icon: "compute",
            logo: None,
            place: Place::BuiltIn,
            families: &["gear"],
            commands: &[],
            on_by_default: true,
            when_off: "addins.none_match",
            window: None,
            enter: |app| {
                app.ui.tab = "SURFACE".to_owned();
                Ok(())
            },
            leave: |app| app.ui.tab = "MODEL".to_owned(),
        }];
        crate::i18n::install();
        let mut h = Harness::new();
        h.app.home.open = false;
        h.call("ui.resize", json!({"width": 1600, "height": 1400}));
        crate::prefs::open_at(&mut h.app, crate::prefs::PAGE_BUILT_IN);
        h.frames(3);
        let row = format!("ui.workspace.{ID}");
        assert!(!listed(&h).contains(&row) && rect_of("prefs:built_in:builtin:sums").is_none());
        h.app.built_in_tools.tools = SUMS;
        h.frames(2);
        assert!(listed(&h).contains(&row));
        crate::workspace::enter(&mut h.app, ID).unwrap();
        assert_eq!((crate::workspace::current_workspace(&h.app), h.app.ui.tab.as_str()), (ID, "SURFACE"));
        crate::prefs::reveal_preference(&mut h, "prefs:built_in:builtin:sums");
        h.step(&json!({"click": {"handle": "prefs:built_in:builtin:sums"}})).unwrap();
        h.frames(1);
        assert_eq!((crate::workspace::current_workspace(&h.app), h.app.ui.tab.as_str()), ("design", "MODEL"));
        assert!(!listed(&h).contains(&row));
        assert_eq!(h.app.preferences.built_in_tools.get(ID), Some(&false));
        assert!(crate::workspace::enter(&mut h.app, ID).unwrap_err().ends_with("is turned off. Its switch is in Preferences."));
    }

    /// Every tool this build has and every add-in made here comes with a logo of its own: a picture
    /// the window can use, and not an empty one.
    #[test]
    fn every_tool_and_addin_has_a_logo_that_can_be_shown() {
        let usable = |name: &str, png: &[u8]| {
            let logo = crate::app_logo::decode(png).unwrap_or_else(|e| panic!("{name}: its logo: {e}"));
            let drawn = logo.pixels().iter().filter(|p| p.a() > 200).count();
            let colours: std::collections::BTreeSet<[u8; 4]> = logo.pixels().iter().filter(|p| p.a() > 200).map(|p| p.to_array()).collect();
            assert!(drawn * 5 > logo.pixels().len() && colours.len() > 1, "{name}: its logo is as good as empty");
        };
        for tool in TOOLS {
            usable(tool.id, tool.logo.unwrap_or_else(|| panic!("{} has no logo", tool.id)));
        }
        let addins = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../addins");
        for addin in std::fs::read_dir(addins).unwrap() {
            let folder = addin.unwrap().path();
            let Ok(manifest) = std::fs::read(folder.join("addin.json")) else { continue };
            let manifest: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
            let name = manifest["id"].as_str().unwrap();
            let icon = manifest["icon"].as_str().filter(|icon| icon.ends_with(".png")).unwrap_or_else(|| panic!("{name} names no icon"));
            usable(name, &std::fs::read(folder.join(icon)).unwrap());
        }
    }

    /// Each tool of this build shows its logo in all places alike: the workspace menu, and Preferences,
    /// where it has a card as the add-ins do. The workspace button takes the same one.
    #[cfg(feature = "addins")]
    #[test]
    fn every_tool_shows_its_logo_wherever_the_others_do() {
        crate::i18n::install();
        let mut h = Harness::new();
        h.app.home.open = false;
        h.call("ui.resize", json!({"width": 1600, "height": 1400}));
        h.frames(3);
        let rows = menu_items(&h.app);
        assert_eq!(rows.len(), TOOLS.len());
        for (tool, row) in TOOLS.iter().zip(&rows) {
            assert!(tool_logo(&h.app, tool.id).is_some() && row.icon.is_empty(), "{}: the kit's picture stands in the menu", tool.id);
        }
        crate::prefs::open_at(&mut h.app, crate::prefs::PAGE_BUILT_IN);
        h.frames(3);
        for tool in TOOLS {
            assert!(rect_of(&format!("prefs:built_in:{}:card", tool.id)).is_some(), "{} has no card", tool.id);
        }
    }

    /// A tool with a logo of its own shows it in the menu and on the workspace button. One that is
    /// listed among the add-ins has a card there and no line under Built-in tools.
    #[test]
    fn a_tool_shows_its_own_logo_and_can_stand_among_the_addins() {
        const ID: &str = "builtin:board";
        crate::i18n::install();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(64, 64, image::Rgba([40, 120, 220, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let tool = |id, logo, place| Tool {
            id,
            name: "addins.built_in",
            about: "addins.page_intro",
            tabs: "addins.runs",
            icon: "compute",
            logo,
            place,
            families: &[],
            commands: &[],
            on_by_default: true,
            when_off: "addins.none_match",
            window: None,
            enter: |_| Ok(()),
            leave: |_| {},
        };
        let tools: &'static [Tool] = Vec::leak(vec![
            tool(ID, Some(&*Vec::leak(png.into_inner())), Place::AddIn),
            tool("builtin:plain", Some(b"not a picture".as_slice()), Place::BuiltIn),
        ]);
        let mut h = Harness::new();
        h.app.home.open = false;
        h.call("ui.resize", json!({"width": 1600, "height": 1400}));
        h.app.built_in_tools.tools = tools;
        h.frames(3);
        let icons: Vec<String> = menu_items(&h.app).iter().map(|item| item.icon.to_string()).collect();
        assert_eq!(icons, ["", "compute"], "its own logo, and the kit's picture where the logo is no picture");
        assert!(active_logo(&h.app).is_none());
        crate::workspace::enter(&mut h.app, ID).unwrap();
        assert!(active_logo(&h.app).is_some());

        crate::prefs::open_at(&mut h.app, crate::prefs::PAGE_BUILT_IN);
        h.frames(3);
        let among = crate::prefs::PAGE_BUILT_IN != crate::prefs::PAGE_PLUGINS;
        assert_eq!(rect_of("prefs:built_in:builtin:board:card").is_some(), among);
        assert!(rect_of("prefs:built_in:builtin:plain:card").is_none());
        for id in ["builtin:plain", ID] {
            crate::prefs::reveal_preference(&mut h, &format!("prefs:built_in:{id}"));
        }
        h.step(&json!({"click": {"handle": format!("prefs:built_in:{ID}")}})).unwrap();
        h.frames(2);
        assert_eq!(h.app.preferences.built_in_tools.get(ID), Some(&false));
        assert_eq!(crate::workspace::current_workspace(&h.app), "design");
    }
}
