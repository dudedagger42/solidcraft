//! The workspace's ribbon. It is made from the list of simulations, the form of the one that is set
//! up and the fields of the result: a new simulation needs nothing here.
use solidcraft_fieldcraft::schema::Field;
use solidcraft_fieldcraft::{SIMULATIONS, SUPPORTS, find};

use crate::SolveApp;
use crate::built_in_tools::window::{Button, Group, Tab, Window, show_tab};

pub(super) const WINDOW: Window = Window { tabs, press, panel: super::panel_contents };

pub(super) const STUDY: usize = 0;
pub(super) const RESULTS: usize = 1;

const CHECK: &str = "fieldcraft:check:";
const FACE: &str = "fieldcraft:face:";
const FIELD: &str = "fieldcraft:field:";
const SOLVE: &str = "fieldcraft:ribbon:solve";
const STOP: &str = "fieldcraft:ribbon:stop";
const HIGHEST: &str = "fieldcraft:highest";
const COLOURS: &str = "fieldcraft:colours";
const RAINBOW: &str = "fieldcraft:rainbow";
const SETUP: &str = "fieldcraft:setup";

/// The kit's picture for a simulation; one without its own has the workspace's.
fn picture(simulation: &str) -> &'static str {
    match simulation {
        "static_stress" => "press_in_hardware",
        "heat" => "render_sun",
        "vibration" => "spline",
        "airflow" => "airfoil",
        "duct" => "sweep",
        _ => "compute",
    }
}

/// Whether a simulation is not to be relied on yet, as its button and the panel say.
pub(super) fn experimental(simulation: &str) -> bool {
    simulation == "duct"
}

fn button(id: String, label: &str, icon: &'static str, tip: &str) -> Button {
    Button { id, label: label.to_owned(), icon, tip: tip.to_owned(), pressed: false, off: None }
}

/// The fields of the form that take faces.
fn faces(form: &'static [Field]) -> impl Iterator<Item = &'static Field> {
    form.iter().filter(|field| super::faces::takes(field).is_some())
}

fn tabs(app: &SolveApp) -> Vec<Tab> {
    let state = &app.fieldcraft;
    let panel = &state.panel;
    let running = panel.solving();
    let wait = || running.then(|| tr!("fieldcraft.wait").to_owned());
    let chosen = panel.study().and_then(|study| find(&study.simulation));

    let check = SIMULATIONS
        .iter()
        .map(|s| {
            let trial = experimental(s.id());
            let label = if trial { tr!("fieldcraft.experimental", simulation = s.name()) } else { s.name().to_owned() };
            let note = if trial { tr!("fieldcraft.duct_note") } else { tr!("fieldcraft.quick_note") };
            Button {
                pressed: chosen.is_some_and(|chosen| chosen.id() == s.id()),
                off: wait(),
                ..button(format!("{CHECK}{}", s.id()), &label, picture(s.id()), &format!("{}. {note}", s.about()))
            }
        })
        .collect();
    let picked = !super::picks(app).is_empty();
    let held = chosen.map(|s| faces(s.form())).into_iter().flatten().map(|field| Button {
        off: wait().or_else(|| (!picked).then(|| tr!("fieldcraft.pick_first").to_owned())),
        ..button(
            format!("{FACE}{}", field.key),
            field.label,
            if field.key == SUPPORTS { "status_pin" } else { "presspull" },
            &tr!("fieldcraft.use_face", field = field.label),
        )
    });
    let solve = || Group {
        name: tr!("fieldcraft.solve").to_owned(),
        buttons: vec![
            Button { off: wait(), ..button(SOLVE.to_owned(), tr!("fieldcraft.solve"), "timeline_play", tr!("fieldcraft.solve_tip")) },
            Button {
                off: (!running).then(|| tr!("fieldcraft.nothing_runs").to_owned()),
                ..button(STOP.to_owned(), tr!("fieldcraft.stop"), "timeline_stop", tr!("fieldcraft.stop_tip"))
            },
        ],
    };
    let study = Tab {
        name: tr!("fieldcraft.tab_study").to_owned(),
        groups: vec![
            Group { name: tr!("fieldcraft.group_check").to_owned(), buttons: check },
            Group { name: tr!("fieldcraft.group_faces").to_owned(), buttons: held.collect() },
            solve(),
        ]
        .into_iter()
        // Air around a part has no faces to choose.
        .filter(|group| !group.buttons.is_empty())
        .collect(),
    };

    let shown = state.handed.as_ref().and_then(|h| panel.shown(h.design.as_ref().ok()?));
    let none = || shown.is_none().then(|| tr!("fieldcraft.no_result").to_owned());
    let fields = shown.map(|(outcome, field)| {
        let one = |(index, f): (usize, &solidcraft_fieldcraft::FieldValues)| Button {
            pressed: index == field && !state.plain,
            ..button(format!("{FIELD}{}", f.id), short(&f.title), "iso_analysis", &f.title)
        };
        // The panel's list has the others.
        outcome.fields.iter().enumerate().filter(|(_, f)| !f.more).map(one).collect()
    });
    let mut groups = Vec::new();
    if let Some(buttons) = fields {
        groups.push(Group { name: tr!("fieldcraft.group_show").to_owned(), buttons });
    }
    groups.push(Group {
        name: tr!("fieldcraft.group_picture").to_owned(),
        buttons: vec![
            Button {
                pressed: state.mark && shown.is_some(),
                off: none(),
                ..button(HIGHEST.to_owned(), tr!("fieldcraft.mark_highest"), "measure", tr!("fieldcraft.mark_highest_tip"))
            },
            Button {
                pressed: !state.plain && shown.is_some(),
                off: none(),
                ..button(COLOURS.to_owned(), tr!("fieldcraft.colours"), "colored_components", tr!("fieldcraft.colours_tip"))
            },
            Button {
                pressed: state.rainbow && shown.is_some(),
                off: none(),
                ..button(RAINBOW.to_owned(), tr!("fieldcraft.rainbow"), "curvature_map", tr!("fieldcraft.rainbow_tip"))
            },
        ],
    });
    groups.push(Group {
        name: tr!("fieldcraft.tab_study").to_owned(),
        buttons: vec![button(SETUP.to_owned(), tr!("fieldcraft.setup"), "list", tr!("fieldcraft.setup_tip"))],
    });
    groups.push(solve());
    vec![study, Tab { name: tr!("fieldcraft.tab_results").to_owned(), groups }]
}

/// A field's title without its unit or remark: "Mode 2: 835.6 Hz".
fn short(title: &str) -> &str {
    let title = title.split(" [").next().unwrap_or_default();
    title.split(" (").next().unwrap_or_default()
}

fn press(app: &mut SolveApp, id: &str, ctx: &egui::Context) {
    super::turn_to_shown(app);
    if let Some(simulation) = id.strip_prefix(CHECK).and_then(find) {
        app.fieldcraft.panel.pick(simulation);
    } else if let Some(key) = id.strip_prefix(FACE) {
        let picks = super::picks(app);
        let Some(Ok(design)) = app.fieldcraft.handed.as_ref().map(|h| h.design.clone()) else { return };
        if let Some(faces) = app.fieldcraft.panel.add_faces(&design, key, &picks) {
            super::faces::select(app, ctx, &faces);
        }
    } else if let Some(field) = id.strip_prefix(FIELD) {
        app.fieldcraft.plain = false;
        app.fieldcraft.panel.show_field_called(field);
    } else {
        match id {
            SOLVE => {
                if let Some(Ok(design)) = app.fieldcraft.handed.as_ref().map(|h| h.design.clone()) {
                    app.fieldcraft.panel.ask_to_solve(&design, ctx);
                }
            }
            STOP => app.fieldcraft.panel.stop(),
            HIGHEST => app.fieldcraft.mark = !app.fieldcraft.mark,
            COLOURS => app.fieldcraft.plain = !app.fieldcraft.plain,
            RAINBOW => (app.fieldcraft.rainbow, app.fieldcraft.plain) = (!app.fieldcraft.rainbow, false),
            SETUP => show_tab(app, STUDY),
            _ => {}
        }
    }
}
