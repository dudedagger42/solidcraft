//! The confirm steps. CamCraft has no window here to ask in, so the add-in asks: a machine change,
//! every post, another program and the end of an unsaved job need their own click, with what will
//! happen written out. Commands only open a confirm; nothing but the button in the panel carries it out, and SolidCraft keeps that button to the
//! person at the computer (`person_only`, `ui@0.3`). One that cannot do that gets neither.

use std::path::PathBuf;

use craft_addin::Value;

use crate::mcp_client::find::Allowed;
use crate::trouble::Trouble;

/// The one machine offered, by CamCraft's name for it.
pub const MACHINE: &str = "VMC 3-axis";

/// Why what needs a person's click is off in a SolidCraft that passes a script's press on.
pub const NO_PERSON: &str = "This SolidCraft cannot tell your click from a script's, so the machine change, another program, Post and what ends an unsaved job stay off. They need a newer SolidCraft.";

/// What a post will use, read from CamCraft when the confirm opens and again when it is carried out.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub machine: String,
    pub post: String,
    pub offset: String,
    pub file: PathBuf,
    /// A file was there already, so the post replaces it. Part of what is confirmed.
    pub replaces: bool,
    /// The post named to CamCraft; `None` leaves its own choice.
    pub chosen: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Confirm {
    Machine,
    Post(Plan),
    /// The program to start as CamCraft from now on; `None` looks for the installed one.
    Program(Option<Allowed>),
    NewJob,
    Restart,
}

impl Confirm {
    /// What it is about, for the answer to a caller. Never the button's id: that is the person's.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Machine => "machine",
            Self::Post(_) => "post",
            Self::Program(_) => "program",
            Self::NewJob => "new-job",
            Self::Restart => "restart",
        }
    }
}

fn text_of(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(str::to_owned)
}

/// The machine a `get_job` answer names.
pub fn machine_of(job: &Value) -> Option<String> {
    let m = job.get("machine")?;
    // CamCraft's machine definition calls its name `model`.
    text_of(m.get("definition").and_then(|d| d.get("model"))).or_else(|| text_of(m.get("path")))
}

/// The setup in use: the active one, or the only one of a document without named setups.
fn active_setup(job: &Value) -> Option<&Value> {
    let setups = job.get("setups")?.as_array()?;
    let active = job.get("active_setup").and_then(Value::as_str);
    setups.iter().find(|s| s.get("name").and_then(Value::as_str) == active).or(match setups.as_slice() {
        [only] => Some(only),
        _ => None,
    })
}

impl Plan {
    /// Fills the plan from a `get_job` answer. What CamCraft does not state is a refusal: a confirm
    /// with a blank in it would not be one.
    pub fn read(job: &Value, chosen: Option<&str>, file: PathBuf) -> Result<Self, Trouble> {
        let unknown = |what: &str| {
            Trouble::ours(format!("CamCraft did not say which {what} the job uses, so there is nothing to confirm and nothing was posted."))
        };
        let setup = active_setup(job).ok_or_else(|| unknown("setup"))?;
        let wcs = setup.get("wcs");
        Ok(Self {
            machine: machine_of(job).ok_or_else(|| unknown("machine"))?,
            post: chosen.map(str::to_owned).or_else(|| text_of(setup.get("posts_with"))).ok_or_else(|| unknown("post"))?,
            // The name is what the program will say (G54); the label is CamCraft's display text.
            offset: text_of(wcs.and_then(|w| w.get("name")))
                .or_else(|| text_of(wcs.and_then(|w| w.get("label"))))
                .ok_or_else(|| unknown("work offset"))?,
            replaces: file.exists(),
            file,
            chosen: chosen.map(str::to_owned),
        })
    }
}

/// The names of CamCraft's own posts in a `list_posts` answer. A user's post is named by its path,
/// which this slice does not offer.
pub fn names(list: &Value) -> Vec<String> {
    let rows = list.get("builtin").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    rows.iter().filter_map(|r| text_of(r.get("name"))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_addin::json;

    #[test]
    fn a_plan_names_all_four_or_is_refused() {
        let job = json!({
            "active_setup": null,
            "machine": {"path": "vmc.mch", "definition": {"model": "VMC 3-AXIS", "vendor": "Camcraft"}},
            "setups": [{"name": null, "posts_with": "Fanuc (built-in)", "wcs": {"label": "WCS (G54)", "name": "G54"}}],
        });
        let p = Plan::read(&job, None, "out.nc".into()).unwrap();
        assert_eq!((p.machine.as_str(), p.post.as_str(), p.offset.as_str()), ("VMC 3-AXIS", "Fanuc (built-in)", "G54"));
        assert_eq!(Plan::read(&job, Some("Other"), "out.nc".into()).unwrap().post, "Other");
        let mut no_machine = job.clone();
        no_machine["machine"] = json!({"path": null, "definition": null});
        assert!(Plan::read(&no_machine, None, "out.nc".into()).unwrap_err().text().contains("machine"));
        let mut two = job;
        two["setups"] = json!([{"name": "A"}, {"name": "B"}]);
        assert!(Plan::read(&two, None, "out.nc".into()).is_err());
    }

    #[test]
    fn only_camcrafts_own_posts_are_offered() {
        assert_eq!(names(&json!({"builtin": [{"name": "A"}, {"problem": "x"}], "user": [{"name": "mine.cps"}]})), ["A"]);
    }
}
