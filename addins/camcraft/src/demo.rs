//! Demo: the panels filled with made-up data, to look at them without CamCraft.
//!
//! The numbers and messages are the ones of the tests' stand-in for CamCraft. While it is on, every
//! button and command only goes to the state that would follow: CamCraft is not started, no file is
//! read or written, and the panels say so.

use std::path::PathBuf;

use craft_addin::craft_channel::design::{Body, Face, FacePick, MeshArrays, Selection};
use craft_addin::json;

use crate::cl_text::{Kind, Path, Run};
use crate::job::{Checks, Design, Finding, Part, Pocket, Steps};
use crate::post::{Confirm, Plan};
use crate::trouble::Trouble;

pub const NOTICE: &str = "Demo: made-up data. CamCraft is not started, and no file is read or written.";

const BODY: &str = "Bracket";
const TOOL: &str = "EM-0600-4FL";
const POST: &str = "Fanuc (built-in)";
const FILE: &str = "bracket.nc";

/// What the panels show, in the order of a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Empty,
    Part,
    Setup,
    Pocket,
    Path,
    Checked,
    Confirm,
    Posted,
    /// The design was changed after the job was checked.
    Changed,
    /// CamCraft refused to post.
    Refused,
}

/// Id and label of each, for the choice in the panel.
pub const STAGES: &[(Stage, &str, &str)] = &[
    (Stage::Empty, "empty", "Empty job"),
    (Stage::Part, "part", "Part imported"),
    (Stage::Setup, "setup", "Setup done"),
    (Stage::Pocket, "pocket", "Pocket added"),
    (Stage::Path, "path", "Toolpath generated"),
    (Stage::Checked, "checked", "Checked"),
    (Stage::Confirm, "confirm", "Post asks first"),
    (Stage::Posted, "posted", "Posted"),
    (Stage::Changed, "changed", "Design changed"),
    (Stage::Refused, "refused", "Post refused"),
];

impl Stage {
    pub fn named(id: &str) -> Option<Self> {
        STAGES.iter().find(|(_, i, _)| *i == id).map(|(s, _, _)| *s)
    }

    pub fn id(self) -> &'static str {
        STAGES.iter().find(|(s, _, _)| *s == self).map_or("empty", |(_, i, _)| i)
    }

    pub fn steps(self) -> Steps {
        let mut s = Steps::default();
        if self >= Self::Part {
            s.part = Some(Part { body: BODY.into(), revision: 1, notes: vec![] });
        }
        if self >= Self::Setup {
            s.machine = Some("VMC 3-AXIS".into());
            s.stock = true;
            s.offset = Some("G54".into());
            s.tool = Some(TOOL.into());
        }
        if self >= Self::Pocket {
            let status = if self == Self::Pocket { "never" } else { "ok" };
            let values =
                [("feed", 800.0), ("plunge_feed", 250.0), ("stepdown", 2.0), ("floor_stock", 0.0), ("stepover", 2.4), ("stock_to_leave", 0.2)];
            s.pocket = Some(Pocket {
                status: status.into(),
                values: values.into_iter().map(|(n, v)| (n.to_owned(), v)).collect(),
                floor_is_current: true,
                notes: vec![],
            });
        }
        if self >= Self::Checked {
            s.checks = Some(Checks {
                ok: Some(true),
                findings: vec![Finding { text: "SolidCraft pocket: move 3 cuts air".into(), holds_post: false }],
                not_checked: vec!["no fixture is modelled".into()],
            });
        }
        if self == Self::Posted {
            s.posted = vec![FILE.into()];
        }
        s
    }

    pub fn confirm(self) -> Option<Confirm> {
        (self == Self::Confirm).then(|| {
            Confirm::Post(Plan {
                machine: "VMC 3-AXIS".into(),
                post: POST.into(),
                offset: "G54".into(),
                file: PathBuf::from(FILE),
                replaces: false,
                chosen: None,
            })
        })
    }

    pub fn trouble(self) -> Option<Trouble> {
        (self == Self::Refused).then(|| Trouble::CamCraft {
            text: "post: 'SolidCraft pocket' holds the program - 1 rapid through stock (nothing was written to bracket.nc)".into(),
            findings: vec![json!({"op": "SolidCraft pocket", "message": "rapid move 7 travels through stock", "blocks_post": true})],
        })
    }

    /// The design the demo's job is made for: one plate with its top face picked.
    pub fn design(self) -> Design {
        let mesh = MeshArrays {
            positions: vec![[0.0, 0.0, 5.0], [20.0, 0.0, 5.0], [20.0, 10.0, 5.0], [0.0, 10.0, 5.0]],
            normals: vec![],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            tri_face: vec![0, 0],
        };
        let revision = if self == Self::Changed { 2 } else { 1 };
        let body = Body::from_mesh(BODY.into(), revision, mesh, vec![Face { name: "floor".into(), plane_normal: None }]);
        let faces = if self == Self::Empty { vec![] } else { vec![FacePick { body: BODY.into(), face: 0 }] };
        Design { bodies: vec![body], selection: Selection { faces, points: vec![] } }
    }

    /// The toolpath is in the view. A changed design takes it out.
    pub fn draws(self) -> bool {
        self >= Self::Path && self != Self::Changed
    }
}

/// A made-up pocket over the top of a body of the real design: rings from the middle outwards.
pub fn path_over(body: &Body) -> Option<Path> {
    let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
    for p in body.positions.as_chunks::<3>().0 {
        for ((l, h), c) in low.iter_mut().zip(&mut high).zip(p) {
            *l = l.min(*c);
            *h = h.max(*c);
        }
    }
    let ([x0, y0, _], [x1, y1, top]) = (low, high);
    let (half_x, half_y) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
    let narrow = half_x.min(half_y);
    if !narrow.is_finite() || narrow <= 0.0 {
        return None;
    }
    let (cx, cy, up) = (x0 + half_x, y0 + half_y, top + narrow);
    let ring = |share: f64| {
        let (dx, dy) = (half_x * share, half_y * share);
        [[cx - dx, cy - dy, top], [cx + dx, cy - dy, top], [cx + dx, cy + dy, top], [cx - dx, cy + dy, top], [cx - dx, cy - dy, top]]
    };
    let cut: Vec<[f64; 3]> = [0.2, 0.4, 0.6, 0.8].into_iter().flat_map(ring).collect();
    let (&[sx, sy, _], &[ex, ey, _]) = (cut.first()?, cut.last()?);
    let moves = cut.len() + 2;
    let runs = vec![
        Run { kind: Kind::Rapid, points: vec![[x0, y0, up], [sx, sy, up]] },
        Run { kind: Kind::Plunge, points: vec![[sx, sy, up], [sx, sy, top]] },
        Run { kind: Kind::Cut, points: cut },
        Run { kind: Kind::Rapid, points: vec![[ex, ey, top], [ex, ey, up]] },
    ];
    Some(Path { runs, moves })
}
