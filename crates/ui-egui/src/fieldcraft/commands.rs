//! The study for an agent or a script: set up, solved and read as numbers. It is the study of the
//! panel, so a person sees what a program did and the other way round. No simulation is named here:
//! the fields come from its form and the numbers from its result.
use std::sync::Arc;

use serde_json::{Map, Value, json};
use solidcraft_fieldcraft::{Design, FieldValues, Outcome, SIMULATIONS, schema};

use super::panel::Panel;
use super::{ID, hand_over_changes, of_design, turn_to_shown};
use crate::SolveApp;
use crate::built_in_tools::{Answer, ToolCommand, Work};

/// Points `fieldcraft.results` reads at a time.
const MAX_POINTS: usize = 100;

pub(super) const COMMANDS: &[ToolCommand] = &[
    ToolCommand {
        id: "fieldcraft.simulations",
        label: "List Simulations",
        description: "What FieldCraft can check quickly on a body of the open design (stress, heat, vibration, airflow, air through a duct), each with the fields of its setup as a \
                      JSON Schema: units, choices, defaults and which are required. Start here.",
        input: || json!({"type": "object", "properties": {}, "additionalProperties": false}),
        read_only: true,
        files: false,
        run: |_, _| Answer::Now(Ok(simulations())),
    },
    ToolCommand {
        id: "fieldcraft.set",
        label: "Set Up Simulation",
        description: "Sets fields of the study, which the FieldCraft panel shows too. `simulation` begins another kind of study; left out, the one \
                      that is set up is changed. `setup` holds the fields fieldcraft.simulations lists; fields left out stay, null clears one. \
                      Bodies by name; faces by the `name` body_topology gives. Supports and loads \
                      are lists of rows, each with its `faces`; the whole list is given at once. The form with one face each still works: `fixed`, \
                      `loaded` with `force`, `heated` with `power`. Answers with what is still missing. \
                      This replaces what the person has set up in the panel, and there is no undo for it.",
        input: || setup_input(),
        read_only: false,
        files: false,
        run: |app, params| Answer::Now(set(app, params).and_then(|()| status(app))),
    },
    ToolCommand {
        id: "fieldcraft.solve",
        label: "Solve Simulation",
        description: "Solves the study and answers with the numbers when it is done: the highest and lowest value of each result with its place in mm, \
                      units in the names (max_stress_mpa, max_temperature_c). Takes seconds to minutes, air with fine \
                      detail longer. `solver_warnings` says what the solver doubts: pass it on. A setup given here replaces what the person \
                      has set up. `simulation` and `setup` as in \
                      fieldcraft.set, to set up and solve in one call. The design is not changed.",
        input: || setup_input(),
        read_only: false,
        files: false,
        run: |app, params| match solve(app, params) {
            Ok(work) => Answer::Later(work),
            Err(why) => Answer::Now(Err(why)),
        },
    },
    ToolCommand {
        id: "fieldcraft.stop",
        label: "Stop Solving",
        description: "Ends a solve that runs, also one the person started. The setup and the last result stay.",
        input: || json!({"type": "object", "properties": {}, "additionalProperties": false}),
        read_only: false,
        files: false,
        run: |app, _| {
            turn_to_shown(app);
            app.fieldcraft.panel.listen();
            let ran = app.fieldcraft.panel.progress().is_some();
            app.fieldcraft.panel.stop();
            Answer::Now(Ok(json!({"stopped": ran})))
        },
    },
    ToolCommand {
        id: "fieldcraft.status",
        label: "Simulation Status",
        description: "Each open design has a study of its own; this is the shown one's. What is set up, what is missing before it can be solved, whether a solve runs and how far it is, and whether the last result is \
                      still of the design and the setup as they are now.",
        input: || json!({"type": "object", "properties": {}, "additionalProperties": false}),
        read_only: true,
        files: false,
        run: |app, _| Answer::Now(status(app)),
    },
    ToolCommand {
        id: "fieldcraft.results",
        label: "Read Simulation Results",
        description: "The numbers of the last solve again, and with `points` ([x, y, z] in mm) the values on the body's surface nearest to them. \
                      `field` is one of the result's fields; the first when left out. `current` is false when the design or the setup changed since.",
        input: || {
            json!({
                "type": "object",
                "properties": {
                    "field": {"type": "string"},
                    "points": {
                        "type": "array",
                        "maxItems": MAX_POINTS,
                        "items": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3},
                    },
                },
                "additionalProperties": false,
            })
        },
        read_only: true,
        files: false,
        run: |app, params| Answer::Now(results(app, params)),
    },
    ToolCommand {
        id: "fieldcraft.show",
        label: "Show Simulation Result",
        description: "Opens the FieldCraft workspace with the last result in colours on the body; a screenshot shows it then. `field` as in \
                      fieldcraft.results. `colours`: even (violet to yellow, told apart by every eye) or rainbow (blue to red); as it was when left \
                      out.",
        input: || {
            json!({
                "type": "object",
                "properties": {"field": {"type": "string"}, "colours": {"enum": ["even", "rainbow"]}},
                "additionalProperties": false,
            })
        },
        read_only: false,
        files: false,
        run: |app, params| Answer::Now(show(app, params)),
    },
];

fn setup_input() -> Value {
    let ids: Vec<&str> = SIMULATIONS.iter().map(|s| s.id()).collect();
    json!({
        "type": "object",
        "properties": {
            "simulation": {"enum": ids, "description": "Which kind of study."},
            // Which fields there are depends on the simulation: `Panel::set` checks them and names those it has.
            "setup": {"type": "object", "description": "Its fields, as fieldcraft.simulations lists them.", "additionalProperties": true},
        },
        "additionalProperties": false,
    })
}

fn simulations() -> Value {
    let list =
        SIMULATIONS.iter().map(|s| json!({"simulation": s.id(), "name": s.name(), "about": s.about(), "setup": schema::json_schema(s.form())}));
    json!({
        "simulations": list.collect::<Vec<_>>(),
        "units": "mm, N, MPa, °C, W; for air m/s and Pa",
        "faces": "by the name body_topology gives",
        "next": "fieldcraft.solve with simulation and setup",
    })
}

/// The design as FieldCraft has it, handed over again when it changed.
fn design(app: &mut SolveApp) -> Result<Arc<Design>, String> {
    hand_over_changes(app);
    app.fieldcraft.handed.as_ref().ok_or("there is no design")?.design.clone()
}

fn set(app: &mut SolveApp, params: &Value) -> Result<(), String> {
    let none = Map::new();
    let setup = params.get("setup").and_then(Value::as_object).unwrap_or(&none);
    turn_to_shown(app);
    app.fieldcraft.panel.listen();
    app.fieldcraft.panel.set(params.get("simulation").and_then(Value::as_str), setup)
}

fn solve(app: &mut SolveApp, params: &Value) -> Result<Work, String> {
    if params.as_object().is_some_and(|p| !p.is_empty()) {
        set(app, params)?;
    }
    let design = design(app)?;
    if app.fieldcraft.others.values().any(|own| own.panel.solving()) {
        return Err("a solve runs for another open design; wait for it, or show that design and call fieldcraft.stop".to_owned());
    }
    app.fieldcraft.panel.listen();
    let solve = app.fieldcraft.panel.start(&design)?;
    let of = app.fieldcraft.of;
    app.fieldcraft.asked = Some(of);
    // Another design may be shown by the time it is done.
    let poll = move |app: &mut SolveApp| {
        let shown = app.session.uid == of;
        let Some((panel, handed)) = of_design(app, of) else { return Some(Err("its design was closed".to_owned())) };
        panel.listen();
        if let Err(why) = panel.how_ended(solve)? {
            return Some(Err(why));
        }
        if shown {
            return Some(results(app, &json!({})));
        }
        let design = handed.and_then(|handed| handed.design.as_ref().ok()).ok_or_else(|| NO_RESULT.to_owned());
        Some(design.and_then(|design| read(panel, design, &json!({}))))
    };
    let stop = |app: &mut SolveApp| {
        let Some(of) = app.fieldcraft.asked else { return };
        if let Some((panel, _)) = of_design(app, of) {
            panel.stop();
        }
    };
    Ok(Work { poll: Box::new(poll), stop })
}

fn status(app: &mut SolveApp) -> Result<Value, String> {
    let design = design(app)?;
    let panel = &mut app.fieldcraft.panel;
    panel.listen();
    let progress = panel.progress();
    let Some(study) = panel.study() else {
        return Ok(json!({"simulation": null, "note": "Nothing is set up. fieldcraft.simulations lists what there is; fieldcraft.set begins."}));
    };
    let missing = study.missing(&design);
    Ok(json!({
        "simulation": study.simulation,
        "setup": study.setup,
        "units": study.units,
        "missing": missing,
        "ready": missing.is_empty(),
        "solving": progress.as_ref().map(|(doing, share)| json!({"doing": doing, "share": share})),
        "problem": panel.problem(),
        "result": panel.result(&design).map(|(outcome, study, current)| json!({
            "simulation": study.simulation,
            "body": outcome.body,
            "current": current,
            "fields": outcome.fields.iter().map(|f| &f.id).collect::<Vec<_>>(),
        })),
    }))
}

/// The place of the field `params` names among those of `outcome`; the first when it names none.
fn field(outcome: &Outcome, params: &Value) -> Result<usize, String> {
    let Some(id) = params.get("field").and_then(Value::as_str) else { return Ok(0) };
    let known = || outcome.fields.iter().map(|f| f.id.as_str()).collect::<Vec<_>>().join(", ");
    outcome.fields.iter().position(|f| f.id == id).ok_or_else(|| format!("the result has no field {id}; it has {}", known()))
}

const NO_RESULT: &str = "nothing is solved yet; use fieldcraft.solve";

fn results(app: &mut SolveApp, params: &Value) -> Result<Value, String> {
    let design = design(app)?;
    app.fieldcraft.panel.listen();
    read(&app.fieldcraft.panel, &design, params)
}

/// The result `panel` has, which is of `design` or of what it was before.
fn read(panel: &Panel, design: &Arc<Design>, params: &Value) -> Result<Value, String> {
    let (outcome, study, current) = panel.result(design).ok_or(NO_RESULT)?;
    let chosen = field(outcome, params)?;
    let mut out = numbers(outcome, chosen);
    out.insert("simulation".into(), json!(study.simulation));
    out.insert("body".into(), json!(outcome.body));
    out.insert("setup".into(), json!(study.setup));
    out.insert("current".into(), json!(current));
    if !current {
        out.insert("warning".into(), json!("The design or the setup changed after this was solved. Solve again."));
    }
    if let Some(points) = params.get("points").and_then(Value::as_array) {
        let field = outcome.fields.get(chosen).ok_or(NO_RESULT)?;
        let read = points.iter().take(MAX_POINTS).map(|point| -> Result<Value, String> {
            let at: [f64; 3] = serde_json::from_value(point.clone()).map_err(|_| format!("{point} is no point [x, y, z] in mm"))?;
            let (nearest, away) = outcome.nearest(field, at).ok_or("the result has no values")?;
            Ok(json!({"point_mm": at, "nearest_mm": nearest.at, "distance_mm": away, "value": nearest.value}))
        });
        let read = read.collect::<Result<Vec<_>, String>>()?;
        out.insert("points".into(), json!({"field": field.id, "title": field.title, "unit": field.unit, "values": read}));
    }
    Ok(Value::Object(out))
}

/// The result as numbers, each with its unit in its name. A field without a unit, a mode's shape, has
/// no size of its own: only where it moves most is given. Of the fields for a closer look, the one that
/// was asked for.
fn numbers(outcome: &Outcome, chosen: usize) -> Map<String, Value> {
    let mut out = Map::new();
    let mut extremes = |f: &FieldValues| match f.unit.as_deref().map(in_a_name) {
        Some(unit) => {
            for (end, reading) in [("max", f.highest), ("min", f.lowest)] {
                out.insert(format!("{end}_{}_{unit}", f.id), json!(reading.value));
                out.insert(format!("{end}_{}_at_mm", f.id), json!(reading.at));
            }
        }
        None => {
            out.insert(format!("{}_moves_most_at_mm", f.id), json!(f.highest.at));
        }
    };
    outcome.fields.iter().enumerate().filter(|(i, f)| !f.more || *i == chosen).for_each(|(_, f)| extremes(f));
    for n in &outcome.numbers {
        let name = n.unit.as_deref().map_or_else(|| n.id.clone(), |unit| format!("{}_{}", n.id, in_a_name(unit)));
        out.insert(name, json!(n.value));
    }
    if let Some(note) = &outcome.note {
        out.insert("note".into(), json!(note));
    }
    if !outcome.warnings.is_empty() {
        out.insert("solver_warnings".into(), json!(outcome.warnings));
    }
    out
}

/// A unit as part of a name: `mpa`, `c`, `w_per_m2_k`.
fn in_a_name(unit: &str) -> String {
    let mut out = String::new();
    for c in unit.chars() {
        match c {
            '/' => out.push_str("_per_"),
            '²' => out.push('2'),
            '³' => out.push('3'),
            c if c.is_ascii_alphanumeric() => out.push(c.to_ascii_lowercase()),
            _ => out.push('_'),
        }
    }
    out.split('_').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("_")
}

fn show(app: &mut SolveApp, params: &Value) -> Result<Value, String> {
    let handed = design(app)?;
    app.fieldcraft.panel.listen();
    let (outcome, _, current) = app.fieldcraft.panel.result(&handed).ok_or(NO_RESULT)?;
    if !current {
        return Err("the design or the setup changed after this was solved, so its colours would be wrong; solve again".to_owned());
    }
    let chosen = field(outcome, params)?;
    let title = outcome.fields.get(chosen).map(|f| f.title.clone());
    crate::workspace::enter(app, ID)?;
    app.fieldcraft.panel.show_field(chosen);
    app.fieldcraft.plain = false;
    if let Some(colours) = params.get("colours").and_then(Value::as_str) {
        app.fieldcraft.rainbow = colours == "rainbow";
    }
    crate::built_in_tools::window::show_tab(app, super::ribbon::RESULTS);
    Ok(json!({"shown": title}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_becomes_part_of_a_name() {
        for (unit, name) in [("MPa", "mpa"), ("°C", "c"), ("W/(m²·K)", "w_per_m2_k"), ("mW/mm²", "mw_per_mm2"), ("Hz", "hz")] {
            assert_eq!(in_a_name(unit), name);
        }
    }
}
