//! The design as the open add-in sees it (`design@0`): the closed bodies' display meshes and the
//! faces picked, each sent when it changed.
//!
//! A mesh keeps its revision number for as long as anything knows it: undoing a change gives a
//! body its earlier number back, so what an add-in computed for it counts again.
use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

use craft_addin_host::AddinProcess;
use craft_addin_host::craft_channel::design::{self as wire, MeshArrays};
use solidcraft_engine::doc::{ModelBody, ModelState};
use solidcraft_engine::geom::Mesh;
use solidcraft_engine::{Sel, Session};

use super::State;
use crate::SolveApp;

/// The most bodies an add-in is sent, in the design's order.
const MAX_BODIES: usize = 16;

/// A mesh an add-in was sent, by the name and number it knows it under.
#[derive(Clone)]
pub(super) struct SentBody {
    pub name: String,
    pub revision: u64,
    pub mesh: Arc<Mesh>,
}

impl SentBody {
    fn is(&self, name: &str, mesh: &Arc<Mesh>) -> bool {
        self.name == name && (Arc::ptr_eq(&self.mesh, mesh) || same_mesh(&self.mesh, mesh))
    }
}

/// Whether two meshes are one body meshed twice.
fn same_mesh(a: &Mesh, b: &Mesh) -> bool {
    a.triangle_count() == b.triangle_count() && a.positions == b.positions && a.tri_face == b.tri_face
}

pub(super) type Picked = (String, u32, [f64; 3]);

/// What a running add-in was told of the design.
#[derive(Default)]
pub(super) struct Sent {
    /// The design the bodies are of ([`Session::document_id`]).
    pub document: String,
    pub bodies: Vec<SentBody>,
    path: Option<String>,
    /// The model they were read from: nothing is compared while it is the same one.
    world: Weak<ModelState>,
    last_revision: u64,
    /// The design each revision was first sent for.
    documents: BTreeMap<u64, String>,
    picked: Option<Vec<Picked>>,
    /// The exact point and normal of each pick already looked up, for the bodies as they are.
    points: Vec<(Picked, Option<wire::PointPick>)>,
    /// Meshes the bodies that have none yet, beside the window.
    meshing: Option<std::thread::JoinHandle<()>>,
    /// The model that was done for.
    meshed: Weak<ModelState>,
}

impl Sent {
    pub fn body(&self, name: &str, revision: u64) -> Option<&SentBody> {
        self.bodies.iter().find(|b| b.name == name && b.revision == revision)
    }

    /// The design a body's revision belongs to; `None` for a number that was never given.
    pub fn document_of(&self, revision: u64) -> Option<&str> {
        self.documents.get(&revision).map(String::as_str)
    }
}

/// Tells the add-in whose workspace is open what changed in the design. The others hear of it when
/// their workspace opens again.
pub(super) fn sync(app: &mut SolveApp) {
    let Some(id) = app.addins.active.as_ref().map(|a| a.addin.clone()) else { return };
    let State { running, overlays, ctx, .. } = &mut app.addins;
    let Some(r) = running.get_mut(&id).filter(|r| r.stopped.is_none()) else { return };
    let Some(process) = r.sup.current() else { return };
    if process.negotiated.minor(wire::DESIGN, wire::MAJOR).is_none() {
        return;
    }
    if !send_bodies(&app.session, process, &mut r.sent, |name, mesh| overlays.known(&id, name, |sent| sent.is(name, mesh)), ctx.as_ref()) {
        return;
    }
    for told in overlays.refresh(&id, &r.sent) {
        super::overlay::tell(process, &told);
    }
    send_selection(&app.session, process, &mut r.sent);
}

/// Sends the bodies if they changed; whether the add-in has them all now. `known` finds a mesh
/// that is not sent any more but that something the add-in shows was computed for.
fn send_bodies(
    session: &Session,
    process: &AddinProcess,
    sent: &mut Sent,
    known: impl Fn(&str, &Arc<Mesh>) -> Option<u64>,
    wake: Option<&egui::Context>,
) -> bool {
    // A model that cannot be placed says nothing about its bodies.
    let Ok(world) = session.world_state() else { return false };
    let same_design = sent.document == session.document_id && sent.path == session.path;
    if same_design && std::ptr::eq(sent.world.as_ptr(), Arc::as_ptr(&world)) {
        return true;
    }
    if sent.meshing.as_ref().is_some_and(|job| !job.is_finished()) {
        return false;
    }
    sent.meshing = None;
    let closed = || world.bodies.iter().filter(|b| b.is_closed());
    // Once per model: a body that cannot be meshed never has one.
    if !std::ptr::eq(sent.meshed.as_ptr(), Arc::as_ptr(&world)) && closed().take(MAX_BODIES).any(|b| !b.mesh_in_place_made()) {
        sent.meshed = Arc::downgrade(&world);
        sent.meshing = mesh_beside(&world, wake.cloned());
        if sent.meshing.is_some() {
            return false;
        }
    }
    let left_out = closed().count().saturating_sub(MAX_BODIES);
    if left_out > 0 {
        log::warn!("add-in {}: {left_out} bodies of the design are not sent (at most {MAX_BODIES})", process.hello.addin.id);
    }
    let shown: Vec<(&ModelBody, Arc<Mesh>)> = closed().take(MAX_BODIES).map(|b| (b, b.mesh())).collect();
    let unchanged = same_design && shown.len() == sent.bodies.len() && shown.iter().zip(&sent.bodies).all(|((b, mesh), old)| old.is(&b.name, mesh));
    sent.world = Arc::downgrade(&world);
    if unchanged && !sent.documents.is_empty() {
        return true;
    }
    let mut now = Vec::new();
    let mut bodies = Vec::new();
    for (b, mesh) in shown {
        let kept = sent.bodies.iter().find(|old| old.is(&b.name, &mesh)).map(|old| old.revision).or_else(|| known(&b.name, &mesh));
        let revision = kept.unwrap_or(sent.last_revision + 1);
        match wire_body(b, &mesh, revision) {
            Ok(body) => bodies.push(body),
            Err(e) => {
                log::warn!("add-in {}: not sent: {e}", process.hello.addin.id);
                continue;
            }
        }
        sent.last_revision = sent.last_revision.max(revision);
        sent.documents.entry(revision).or_insert_with(|| session.document_id.clone());
        now.push(SentBody { name: b.name.clone(), revision, mesh });
    }
    (sent.bodies, sent.document, sent.path) = (now, session.document_id.clone(), session.path.clone());
    sent.picked = None;
    sent.points.clear();
    if let Err(e) = process.conn.notify(wire::BODIES, &wire::Bodies { path: session.path.clone(), bodies }) {
        log::warn!("add-in {}: the bodies were not sent: {}", process.hello.addin.id, e.message());
    }
    true
}

/// Meshes the first bodies off the window's thread, then wakes it. `None` when no thread started:
/// they are meshed here then.
fn mesh_beside(world: &Arc<ModelState>, wake: Option<egui::Context>) -> Option<std::thread::JoinHandle<()>> {
    let world = world.clone();
    let job = std::thread::Builder::new().name("addin-meshes".into()).spawn(move || {
        for body in world.bodies.iter().filter(|b| b.is_closed()).take(MAX_BODIES) {
            let _ = body.mesh();
        }
        if let Some(ctx) = wake {
            ctx.request_repaint();
        }
    });
    job.ok()
}

fn wire_body(b: &ModelBody, mesh: &Mesh, revision: u64) -> Result<wire::Body, String> {
    if mesh.triangle_count() > wire::MAX_TRIANGLES {
        return Err(format!("body `{}`: {} triangles (at most {})", b.name, mesh.triangle_count(), wire::MAX_TRIANGLES));
    }
    let names = solidcraft_engine::doc::naming::face_names(b);
    let count = mesh.tri_face.iter().max().map_or(0, |last| *last as usize + 1).max(names.len());
    let faces = (0..count).map(|i| wire::Face { name: names.get(i).cloned().unwrap_or_else(|| format!("face{i}")), plane_normal: None }).collect();
    let arrays = MeshArrays {
        positions: mesh.positions.iter().map(|p| [p.x, p.y, p.z]).collect(),
        normals: mesh.normals.iter().map(|n| [n.x, n.y, n.z]).collect(),
        triangles: mesh.triangles.clone(),
        tri_face: mesh.tri_face.clone(),
    };
    let body = wire::Body::from_mesh(b.name.clone(), revision, arrays, faces);
    body.check().map(|()| body)
}

/// Sends the picked faces, each with the exact point and normal there, if the picks changed.
fn send_selection(session: &Session, process: &AddinProcess, sent: &mut Sent) {
    let picked: Vec<Picked> = session
        .selection
        .iter()
        .filter_map(|sel| {
            let Sel::Face { body, index, point } = sel else { return None };
            Some((body.clone(), u32::try_from(*index).ok()?, [point.x, point.y, point.z]))
        })
        .collect();
    if sent.picked.as_ref() == Some(&picked) {
        return;
    }
    let world = crate::open_meshing::session_world(session);
    let looked_up: Vec<_> = picked
        .iter()
        .take(wire::MAX_POINTS)
        .map(|pick| {
            let known = sent.points.iter().find(|(key, _)| key == pick).map(|(_, point)| point.clone());
            (pick.clone(), known.unwrap_or_else(|| point_on_face(&world, pick)))
        })
        .collect();
    let selection = wire::Selection {
        faces: picked.iter().map(|(body, face, _)| wire::FacePick { body: body.clone(), face: *face }).collect(),
        points: looked_up.iter().filter_map(|(_, point)| point.clone()).collect(),
    };
    (sent.points, sent.picked) = (looked_up, Some(picked));
    if let Err(e) = process.conn.notify(wire::SELECTION, &selection) {
        log::warn!("add-in {}: the selection was not sent: {}", process.hello.addin.id, e.message());
    }
}

/// The point of the picked face nearest the pick and the face's outward normal there, both exact.
/// None on a mesh body, which has no exact faces.
pub(super) fn point_on_face(world: &ModelState, (name, face, at): &Picked) -> Option<wire::PointPick> {
    let body = &world.bodies.iter().find(|b| b.name == *name)?.body;
    let index = *face as usize;
    let near = cad_values::Vec3::new(at[0], at[1], at[2]);
    let on = solidcraft_kernel::point_closest(near, body, solidcraft_kernel::Members::Faces(&[index])).ok().flatten()?.to;
    let normal = body.face_normal_at(index, on).ok().flatten()?;
    let point = wire::PointPick { body: name.clone(), face: Some(*face), position: [on.x, on.y, on.z], normal: [normal.x, normal.y, normal.z] };
    point.check().ok().map(|()| point)
}
