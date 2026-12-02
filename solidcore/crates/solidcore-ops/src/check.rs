//! The kernel's validity check: `SmBrep::ValidatePointers`, then `AssertValid` over the whole
//! topology graph, reported a line per failed test.

use std::fmt::Write as _;

use std::collections::BTreeMap;

use solidcore::geom::assert_array::{obj_type_string, AssertArray, AssertReport, ObjectKey};
use solidcore::geom::tol::ANG_TOL_DEG;
use solidcore::topology::brep::validation::{
    check_brep_local, check_brep_scoped, BrepCheck, CheckLevel as KernelCheckLevel,
};

/// What a check holds the tolerance pass to: [`ValidityScope::Stitched`] for a body a stitch produced.
pub use solidcore::topology::brep::validation::ValidityScope;
use solidcore::topology::proto_topology::p1::CopyBrepMap;
use solidcore::topology::NamingScheme;
use solidcore::topology::{Brep, EdgeId, EdgeuseOwner, FaceId};
use solidcore::EntityRef;
use solidcore::SolidError;

use crate::body::Body;
use crate::order::Order;
use crate::session::{measure_body_mapped, read_body};
use crate::{Error, Result};

/// How many of solidcore's tests to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckLevel {
    /// The fewest: topology and pointers, no geometry.
    Basic = 0,
    /// Adds the geometry checks (gaps between vertices, edges and faces against tolerances).
    Geometry = 1,
    /// Every test, the slow ones too.
    All = 2,
}

/// What solidcore's check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckReport {
    /// Failed tests; 0 means solidcore finds the body valid.
    pub failures: usize,
    /// One line per failed test, such as
    /// `SmBrep::Test #82 Tolerance: Vertex tolerance relative to brep tolerance (offset=2, tolerance=0.01) [owner SmVertex]`.
    pub text: String,
}

impl CheckReport {
    /// Whether no test failed.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.failures == 0
    }

    /// The number of each failed test, line by line (`SmBrep::Test #82 …` is 82); a line without
    /// one is left out.
    #[must_use]
    pub fn failed_tests(&self) -> Vec<u32> {
        self.text
            .lines()
            .filter_map(|l| {
                let rest = l.split_once("Test #")?.1;
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                digits.parse().ok()
            })
            .collect()
    }
}

impl std::fmt::Display for CheckReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_valid() {
            f.write_str("valid")
        } else {
            write!(f, "{} failed tests:\n{}", self.failures, self.text)
        }
    }
}

/// Why [`Body::check`] could not run.
enum Refusal {
    /// A test the kernel has not ported (its [`SolidError::Unported`]).
    Unported(&'static str),
    /// A body whose geometry owners' identities the check cannot know.
    Naming,
    /// An entity with no copy in the body's copy: the copy broke its own contract.
    Exception,
}

impl Refusal {
    /// As the operation's error.
    fn error(&self) -> Error {
        match self {
            Refusal::Unported(upstream) => Error::Unported(upstream),
            Refusal::Naming => Error::Unsupported("the body names its geometry owners by its maker's keys, which the check cannot know"),
            Refusal::Exception => Error::Exception,
        }
    }
}

/// A check that could not run is a failed call: the failure callback gets it.
impl crate::session::Answer for std::result::Result<BrepCheck, Refusal> {
    fn refusal(&self) -> Option<Error> {
        self.as_ref().err().map(Refusal::error)
    }
}

impl Body {
    /// Runs the kernel's validity check at `level`, on a copy of the body (the check takes the
    /// kernel's `&mut Brep`; a panic in it leaves the body as it was). A body that fails it is
    /// still `Ok`, with the failures in the report; `Err` means the check could not run.
    ///
    /// # Errors
    /// [`Error::Unported`] while a test it reaches is unported, [`Error::Unsupported`] for a
    /// body named by its maker's keys (each handed to the failure callback);
    /// [`Error::Exception`] if the kernel skipped the topology test after a clean pointer check;
    /// those of the session's call.
    pub fn check(&self, level: CheckLevel) -> Result<CheckReport> {
        self.check_scoped(level, ValidityScope::Body)
    }

    /// [`Body::check`] with the tolerance pass held to `scope`: [`ValidityScope::Body`] is
    /// [`Body::check`]; [`ValidityScope::Stitched`] for a body a stitch produced, whose edges'
    /// tolerances the stitch set.
    ///
    /// # Errors
    /// Those of [`Body::check`].
    pub fn check_scoped(&self, level: CheckLevel, scope: ValidityScope) -> Result<CheckReport> {
        let lv = kernel_level(level);
        // the body's own naming scheme: the copy the check runs on is named afresh
        let guard = self.lock();
        let unknown = guard.naming() == NamingScheme::Unknown;
        let trusted_record = guard.trusted_record();
        let originals = Originals::of(&guard);
        drop(guard);
        let mut owners = Owners::default();
        let checked = measure_body_mapped("check", self, |k, b, map| {
            if trusted_record {
                b.set_validate_only(true);
            }
            let checked = answer(unknown, || check_brep_scoped(k, b, lv, scope))?;
            owners = Owners::of(b, map, originals.as_ref());
            Ok(checked)
        })?;
        report(checked, &owners)
    }

    /// The tests [`Body::check`] runs of some of the body's entities and of no other
    /// ([`check_brep_local`]): the faces record indices `faces` name through `order` (the
    /// [`Order`] of this body's record), with their loops, and the edges `edges` names, with the
    /// vertices at their ends and the tolerance pass on their uses (the gaps between each edge,
    /// its vertices and its faces); not the pointer check, the tolerance pass on other edges or
    /// the body's, regions' and shells' own tests. For an edit of a body that passed
    /// [`Body::check`], with `faces` the faces it changed (and those beside an edge it changed)
    /// and `edges` the edges it changed, it runs every test of the whole check on what the edit
    /// made but those body-wide ones, in the time those entities take rather than the body's; it
    /// proves nothing of the rest.
    ///
    /// # Errors
    /// [`Error::Argument`] for an index past the record's faces or edges, or naming one the body
    /// does not have; those of [`Body::check`].
    pub fn check_local(
        &self,
        order: &Order,
        faces: &[usize],
        edges: &[usize],
        level: CheckLevel,
    ) -> Result<CheckReport> {
        let lv = kernel_level(level);
        let (picked_faces, picked_edges) = {
            let b = self.lock();
            let mut fs: Vec<FaceId> = Vec::new();
            for &i in faces {
                let f = crate::order::face(order, i)?;
                if b.face(f).is_err() {
                    return Err(Error::Argument);
                }
                fs.push(f);
            }
            let mut es: Vec<EdgeId> = Vec::new();
            for &i in edges {
                let e = crate::order::edge(order, i)?;
                if b.edge(e).is_err() {
                    return Err(Error::Argument);
                }
                es.push(e);
            }
            (fs, es)
        };
        let unknown = self.lock().naming() == NamingScheme::Unknown;
        let originals = Originals::of(&self.lock());
        let mut owners = Owners::default();
        let checked = measure_body_mapped("check local", self, |k, b, map| {
            // the copy's ids are its own: the entities are mapped to their copies
            let faces = crate::split::copies_of(map, &picked_faces, EntityRef::Face, |e| match e {
                EntityRef::Face(f) => Some(f),
                _ => None,
            });
            let edges = crate::split::copies_of(map, &picked_edges, EntityRef::Edge, |e| match e {
                EntityRef::Edge(x) => Some(x),
                _ => None,
            });
            let (Some(faces), Some(edges)) = (faces, edges) else {
                return Ok(Err(Refusal::Exception));
            };
            let checked = answer(unknown, || check_brep_local(k, b, lv, &faces, &edges))?;
            owners = Owners::of(b, map, originals.as_ref());
            Ok(checked)
        })?;
        report(checked, &owners)
    }

    /// Those of the record faces `faces` (`order`, the [`Order`] of this body's record) with a
    /// loop that runs across itself, in the order given
    /// ([`solidcore::topology::face::assert_tests::loop_crosses_itself`]): a bow-tie loop, which
    /// [`Body::check`] lets pass, since its test of crossing loops (test 38) compares two loops.
    /// Runs on a copy; the body is only read.
    ///
    /// # Errors
    /// [`Error::Argument`] for an index past the record's faces, or naming one the body does not
    /// have; the kernel's error.
    pub fn faces_with_crossing_loop(&self, order: &Order, faces: &[usize]) -> Result<Vec<usize>> {
        let picked = {
            let b = self.lock();
            let mut fs: Vec<FaceId> = Vec::new();
            for &i in faces {
                let f = crate::order::face(order, i)?;
                if b.face(f).is_err() {
                    return Err(Error::Argument);
                }
                fs.push(f);
            }
            fs
        };
        let crossing = measure_body_mapped("faces with crossing loop", self, |k, b, map| {
            let Some(copies) =
                crate::split::copies_of(map, &picked, EntityRef::Face, |e| match e {
                    EntityRef::Face(f) => Some(f),
                    _ => None,
                })
            else {
                return Err(SolidError::InvalidInput {
                    operation: "faces_with_crossing_loop",
                    reason: "a face has no copy",
                });
            };
            let mut found = Vec::new();
            for (at, f) in copies.into_iter().enumerate() {
                if solidcore::topology::face::assert_tests::loop_crosses_itself(k, b, f)? {
                    found.push(at);
                }
            }
            Ok(found)
        })?;
        Ok(crossing
            .into_iter()
            .filter_map(|at| faces.get(at).copied())
            .collect())
    }

    /// The flat corners of record face `face`'s surface (`order`): the corners of its natural
    /// domain where its u and v derivatives are parallel, to the angle the surface's check holds
    /// them to ([`ANG_TOL_DEG`]; `Surface::flat_corners`, test #1 of a surface's check), as
    /// points; empty for a face without a surface or with none. A corner where a derivative
    /// vanishes (a side collapsed to a point) is no flat corner. The body is only read.
    ///
    /// # Errors
    /// [`Error::Argument`] for an index past the faces; the kernel's error.
    pub fn face_flat_corners(&self, order: &Order, face: usize) -> Result<Vec<[f64; 3]>> {
        let f = crate::order::face(order, face)?;
        read_body("face_flat_corners", self, |k, b| {
            let Some(surface) = b.face(f)?.surface.as_ref() else {
                return Ok(Vec::new());
            };
            let found = surface.flat_corners(k, ANG_TOL_DEG, true)?;
            let points = found.points.unwrap_or([solidcore::Vec3::UNDEF; 4]);
            Ok(FLAT_CORNER_BITS
                .iter()
                .zip(points)
                .filter(|(bit, p)| found.flags & **bit != 0 && !p.is_undef())
                .map(|(_, p)| [p.x, p.y, p.z])
                .collect())
        })
    }
}

/// [`FlatCorners::flags`](solidcore::surface::surface::p7::FlatCorners::flags)'s bit for each corner of
/// [`FlatCorners::points`](solidcore::surface::surface::p7::FlatCorners::points), in that order.
const FLAT_CORNER_BITS: [u32; 4] = [1, 2, 4, 8];

/// The kernel's level for `level`.
const fn kernel_level(level: CheckLevel) -> KernelCheckLevel {
    match level {
        CheckLevel::Basic => KernelCheckLevel::Level0,
        CheckLevel::Geometry => KernelCheckLevel::Level1,
        CheckLevel::All => KernelCheckLevel::Level2,
    }
}

/// The kernel's check `run`, or why it cannot run: a body whose naming is `unknown`, or a test
/// not ported.
fn answer(
    unknown: bool,
    run: impl FnOnce() -> solidcore::Result<BrepCheck>,
) -> solidcore::Result<std::result::Result<BrepCheck, Refusal>> {
    if unknown {
        return Ok(Err(Refusal::Naming));
    }
    match run() {
        Err(e @ SolidError::Unported { upstream, .. }) => {
            // the refusal keeps the kernel's code ([`crate::session::noted`])
            drop(crate::session::noted(
                &e,
                Refusal::Unported(upstream).error(),
            ));
            Ok(Err(Refusal::Unported(upstream)))
        }
        r => r.map(Ok),
    }
}

/// DIAGNOSTIC (diag/check-face-detail, never upstream): with `SOLIDCRAFT_CHECK_DETAIL` set to
/// anything but `0` or empty, each failed test's line ends with `[face F]`, `[edge E]` or
/// `[edge E face F]` for the entities it is about, F and E their indices in the body's face and
/// edge order ([`Body::own_order`]: SMLib's face and edge indices).
#[must_use]
pub fn detail_wanted() -> bool {
    std::env::var("SOLIDCRAFT_CHECK_DETAIL").is_ok_and(|v| !v.is_empty() && v != "0")
}

/// The body's own faces and edges, in its order, when the detail is wanted.
struct Originals {
    faces: Vec<FaceId>,
    edges: Vec<EdgeId>,
}

impl Originals {
    fn of(b: &Brep) -> Option<Self> {
        detail_wanted().then(|| Self {
            faces: b.face_list().to_vec(),
            edges: b.edge_list().to_vec(),
        })
    }
}

/// The face and edge (indices in the body's order) each object a report can name stands for.
#[derive(Default)]
struct Owners(BTreeMap<ObjectKey, (Option<usize>, Option<usize>)>);

const FACE: u64 = 16002;
const LOOP: u64 = 16003;
const LOOPUSE: u64 = 16004;
const EDGEUSE: u64 = 16005;
const EDGE: u64 = 16016;
const FACEUSE: u64 = 16022;
const CURVE: u64 = 20001;
const SURFACE: u64 = 20002;
const TRIM: u64 = 20003;
const CURVE_END: u64 = 20004;
const TRIM_END: u64 = 20005;

const fn key(space: u64, index: u32) -> ObjectKey {
    ObjectKey((space << 32) | index as u64)
}

impl Owners {
    /// The owners in `b`, the copy `map` made of the body whose entities are `originals`.
    fn of(b: &Brep, map: &CopyBrepMap<EntityRef>, originals: Option<&Originals>) -> Self {
        let Some(o) = originals else {
            return Self::default();
        };
        let mut face_at = BTreeMap::new();
        for (i, &f) in o.faces.iter().enumerate() {
            if let Ok(Some(EntityRef::Face(c))) = map.get_at(Some(EntityRef::Face(f))) {
                face_at.insert(c, i);
            }
        }
        let mut edge_at = BTreeMap::new();
        for (i, &e) in o.edges.iter().enumerate() {
            if let Ok(Some(EntityRef::Edge(c))) = map.get_at(Some(EntityRef::Edge(e))) {
                edge_at.insert(c, i);
            }
        }
        let mut m = BTreeMap::new();
        for (f, face) in b.faces().iter() {
            let at = (face_at.get(&f).copied(), None);
            m.insert(key(FACE, f.index()), at);
            m.insert(key(SURFACE, f.index()), at);
            if let Some(fu) = face.faceuse {
                m.insert(key(FACEUSE, fu.index()), at);
            }
        }
        for (l, lp) in b.loops().iter() {
            let at = (face_at.get(&lp.face).copied(), None);
            m.insert(key(LOOP, l.index()), at);
            if let Some(lu) = lp.loopuse {
                m.insert(key(LOOPUSE, lu.index()), at);
            }
        }
        for (e, _) in b.edges().iter() {
            let at = (None, edge_at.get(&e).copied());
            m.insert(key(EDGE, e.index()), at);
            m.insert(key(CURVE, e.index()), at);
            m.insert(key(CURVE_END, e.index()), at);
        }
        for (u, eu) in b.edgeuses().iter() {
            let edge = eu.edge.and_then(|e| edge_at.get(&e).copied());
            let face = match eu.owner {
                EdgeuseOwner::Loopuse(Some(lu)) => b
                    .loopuse(lu)
                    .ok()
                    .and_then(|x| x.loop_)
                    .and_then(|l| b.loop_(l).ok())
                    .and_then(|l| face_at.get(&l.face).copied()),
                _ => None,
            };
            for space in [EDGEUSE, TRIM, TRIM_END] {
                m.insert(key(space, u.index()), (face, edge));
            }
        }
        Self(m)
    }

    /// The tags of the entities `r` is about: its owner's, reporter's and other's, each once.
    fn tags(&self, r: &AssertReport) -> String {
        let mut out = String::new();
        let mut seen = Vec::new();
        for k in [r.owner, r.reporter, r.other].into_iter().flatten() {
            let Some(&(face, edge)) = self.0.get(&k) else {
                continue;
            };
            if seen.contains(&(face, edge)) {
                continue;
            }
            seen.push((face, edge));
            let _ = match (edge, face) {
                (Some(e), Some(f)) => write!(out, " [edge {e} face {f}]"),
                (Some(e), None) => write!(out, " [edge {e}]"),
                (None, Some(f)) => write!(out, " [face {f}]"),
                (None, None) => Ok(()),
            };
        }
        out
    }
}

/// The kernel's check `c` as the capi reports it.
fn report(c: std::result::Result<BrepCheck, Refusal>, owners: &Owners) -> Result<CheckReport> {
    let c = match c {
        Ok(c) => c,
        Err(r) => return Err(r.error()),
    };
    let mut text = String::new();
    let mut failures = 0usize;
    collect(&c.pointer_reports, owners, &mut text, &mut failures);
    if !c.pointers.is_passed() && failures == 0 {
        failures += 1;
        let _ = writeln!(text, "SmBrep::ValidatePointers failed without a report");
    }
    if failures > 0 {
        // The capi does not run AssertValid after a failed pointer check. check_brep runs it
        // when the pointer check failed without a report; that result is dropped here, as the
        // capi never computes it.
        text.push_str("AssertValid skipped: ValidatePointers failed\n");
    } else {
        let Some(ok) = c.assert_valid else {
            // the kernel's own contract broken: AssertValid runs after a clean pointer check
            return Err(Error::Exception);
        };
        collect(&c.reports, owners, &mut text, &mut failures);
        if !ok && failures == 0 {
            failures += 1;
            text.push_str("SmBrep::AssertValid failed without a report\n");
        }
    }
    Ok(CheckReport { failures, text })
}

/// The capi's `text()`: an empty string reads as `?`.
fn text(s: &str) -> &str {
    if s.is_empty() {
        "?"
    } else {
        s
    }
}

/// The capi's `line()`: `<reporting type>::Test #<n> <name>: <message> [owner <type>]`, the owner
/// tag only when the report names the owner's type.
fn report_line(r: &AssertReport, owners: &Owners) -> String {
    let msg = r.format_log_message();
    let mut s = format!(
        "{}::Test #{} {}: {}",
        text(obj_type_string(r.reporting_type)),
        r.test_index,
        text(r.name),
        text(&msg)
    );
    if let Some(owner) = r.owner_type_string.filter(|o| !o.is_empty()) {
        s.push_str(" [owner ");
        s.push_str(owner);
        s.push(']');
    }
    s.push_str(&owners.tags(r));
    s
}

/// The capi's `collect()`: appends the failed reports of `list`, one line each, and counts them;
/// SMLib's warnings ([`AssertReport::is_warning`]: `SmBrep` test 21, "Suspicious Shell Count", a
/// body of several faces with one shell each, is one) are neither.
fn collect(list: &AssertArray, owners: &Owners, out: &mut String, failures: &mut usize) {
    for r in list.reports().iter().filter(|r| !r.ok && !r.is_warning()) {
        *failures += 1;
        out.push_str(&report_line(r, owners));
        out.push('\n');
    }
}
