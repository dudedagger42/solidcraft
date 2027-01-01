//! What a report on a build's own issues page ([`super::OWN_ISSUES`]) is about: such a build comes with
//! tools that SolidCraft does not have, and all their reports arrive on one page. The report asks for it
//! ("Where"), its title starts with it, and its details list the tools. Only product names, switches
//! and version numbers: nothing of the design.

use crate::{SolveApp, addins, built_in_tools, ui_kit};

/// The add-in such a build comes with, by its id and name. Other add-ins are someone else's.
const ADDIN: (&str, &str) = ("camcraft", "CamCraft");

/// One tool of this build.
struct Tool {
    id: String,
    name: String,
    /// An add-in's own version; a built-in tool has the program's.
    version: Option<String>,
    on: bool,
}

fn tools(app: &SolveApp) -> Vec<Tool> {
    let english = solidcraft_ui_text::Locale::for_language("en");
    let built_in = app.built_in_tools.tools.iter().map(|tool| Tool {
        id: tool.id.to_owned(),
        name: english.text(tool.name).to_owned(),
        version: None,
        on: built_in_tools::is_on(&app.preferences, tool),
    });
    let addin = addins::version_and_switch(app, ADDIN.0).map(|(version, on)| Tool {
        id: ADDIN.0.to_owned(),
        name: ADDIN.1.to_owned(),
        version: Some(super::limited_chars(&version, 40)),
        on,
    });
    built_in.chain(addin).collect()
}

/// The id of the tool whose workspace is in front.
fn in_front(app: &SolveApp) -> Option<&str> {
    if app.home.open {
        return None;
    }
    built_in_tools::open(app).map(|tool| tool.id).or_else(|| addins::active_addin(app))
}

/// The choice "Where" of one report.
pub(super) struct Place {
    /// SolidCraft, then the build's tools: id and name.
    places: Vec<(String, String)>,
    at: usize,
    /// The person chose it: a new screenshot of another workspace leaves it.
    pub chosen: bool,
}

impl Place {
    /// The tool in front, or SolidCraft. `None` in a build without tools: there is nothing to choose.
    pub fn of(app: &SolveApp) -> Option<Self> {
        let mut places = vec![("solidcraft".to_owned(), "SolidCraft".to_owned())];
        places.extend(tools(app).into_iter().map(|tool| (tool.id, tool.name)));
        let at = in_front(app).and_then(|front| places.iter().position(|(id, _)| id == front)).unwrap_or(0);
        (places.len() > 1).then_some(Self { places, at, chosen: false })
    }

    pub fn name(&self) -> &str {
        self.places.get(self.at).map_or("SolidCraft", |(_, name)| name)
    }

    /// Returns whether it was changed.
    pub fn ask(&mut self, ui: &mut egui::Ui) -> bool {
        ui_kit::text(ui, tr!("report.own.where"), ui_kit::Text::Heading("where"));
        let names: Vec<&str> = self.places.iter().map(|(_, name)| name.as_str()).collect();
        let targets: Vec<String> = self.places.iter().map(|(id, _)| format!("report:where:{id}")).collect();
        let targets: Vec<&str> = targets.iter().map(String::as_str).collect();
        let changed = ui_kit::segmented(ui, &mut self.at, &names, ui_kit::Segments { targets: &targets, ..Default::default() });
        self.chosen |= changed;
        changed
    }
}

/// The details' section about the tools: what is in the build, what of it is on, and which release it is.
pub(super) fn details(app: &SolveApp) -> String {
    let listed: Vec<String> = tools(app)
        .into_iter()
        .map(|tool| {
            let version = tool.version.map(|version| format!(" {version}")).unwrap_or_default();
            format!("{}{version} ({})", tool.name, if tool.on { "on" } else { "off" })
        })
        .collect();
    let release = app.updater.series.map(|series| format!("Release: {}\n", series.tag())).unwrap_or_default();
    format!("## Tools\n{release}In this build: {}\n", if listed.is_empty() { "none".to_owned() } else { listed.join(", ") })
}

/// What the entries that open a report say on a build with its own issues page.
pub(super) fn tip(own: bool) -> Option<&'static str> {
    own.then(|| tr!("report.own.tip"))
}
