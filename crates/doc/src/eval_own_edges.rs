//! Which body a copied fillet or chamfer belongs on (#45548). A Mirror or Pattern looks for each
//! copied edge on the body its original was on, then on any other: a row of parts is blended from
//! one of them that way. Where a blend already took the edge from its own body, another body with
//! an edge at the same place is only a neighbour, and the copy must not move to it.

use std::cell::RefCell;

use super::*;

/// How far an edge may be from a copy's place, in mm, to be the edge there and not one near it.
const AT_THE_PLACE: f64 = 1e-4;

/// The least cosine between the normals of two faces that are the same side of an edge: 10 degrees.
const SAME_SIDE: f64 = 0.984_807_753_012_208;

/// A body as one step of the timeline left it.
struct Step<'a> {
    /// The feature that made it so.
    by: u64,
    body: &'a ModelBody,
    /// What takes a place on the body as it is now to where it was then: Moves undone.
    back: Mat,
}

/// Where a copied edge belongs that would land on another body.
pub(super) enum Own {
    /// On its own body, this one, with the copy placed so: the edge was there until this feature.
    Here(Mat, usize),
    /// Nowhere: an earlier blend took the edge from its own body, at this point.
    Taken(Vec3),
}

/// The edges copied, with what the timeline did to the bodies they were on.
pub(super) struct OwnEdges<'a> {
    edges: &'a CopiedEdges,
    history: &'a ReplayHistory<'a>,
    /// The copies being made are of blends alone, so an edge gone since the last step is blended.
    blends_only: bool,
    /// Each own body as the steps so far left it, the last first, one entry for every change.
    steps: RefCell<BTreeMap<String, Vec<Step<'a>>>>,
}

impl<'a> OwnEdges<'a> {
    pub fn new(edges: &'a CopiedEdges, history: &'a ReplayHistory<'a>, blends_only: bool) -> OwnEdges<'a> {
        OwnEdges { edges, history, blends_only, steps: RefCell::default() }
    }

    /// Where copy `m` of edge `i`, its middle at `p`, belongs when it would land on body `on`.
    /// `None` where `on` is right: it is the edge's own body, or no blend took that edge from its
    /// own body here.
    pub fn belongs(&self, st: &ModelState, picks: &PickFrames, m: &Mat, (i, p): (usize, Vec3), on: Option<usize>) -> Result<Option<Own>> {
        let Some(name) = self.edges.bodies.get(i).and_then(Option::as_ref) else { return Ok(None) };
        let Some((own, now)) = st.bodies.iter().enumerate().find(|(_, b)| b.name == *name) else { return Ok(None) };
        if on.is_none_or(|on| on == own) || !name.is_empty() {
            return Ok(None);
        }
        let (m, _) = picks.copy(st, m, p, |b, _| (b.name == *name).then_some(0.0))?;
        let mut steps = self.steps.borrow_mut();
        let steps = steps.entry(name.clone()).or_insert_with(|| self.steps_of(st, name));
        let Some(had) = steps.iter().position(|step| self.had(i, step.body, &crate::mat_mul(&step.back, &m), p)) else { return Ok(None) };
        let Some(taker) = had.checked_sub(1).and_then(|next| steps.get(next)) else {
            return Ok(self.blends_only.then_some(Own::Here(m, own)));
        };
        // A blend leaves edges of its own beside the place. Where they are gone too, the body was
        // cut off there since, and what stands there now is another part.
        let nearest = |b: &ModelBody, at: Vec3| Some(b.body.nearest_edge(at, (b.body.size() * 1e-3).max(1e-3)).ok()??.1);
        let at = crate::apply_point(&m, p);
        let still_there = nearest(taker.body, crate::apply_point(&taker.back, at))
            .zip(nearest(now, at))
            .is_some_and(|(then, now)| now <= 2.0 * then + AT_THE_PLACE);
        Ok((still_there && only_blends(self.history.doc, taker.by)).then_some(Own::Taken(at)))
    }

    /// Whether `b` has the copy `m` of edge `i`: an edge right at the image of `p`, between faces
    /// that look the same ways. The edge of a part beside it lies there too, but looks the other way.
    fn had(&self, i: usize, b: &ModelBody, m: &Mat, p: Vec3) -> bool {
        let Some(sides) = self.edges.along.get(i).copied().flatten().and_then(|a| a.normals) else { return false };
        let at = crate::apply_point(m, p);
        if edge_through(b, at).is_none() {
            return false;
        }
        let edge = kernel::blend_edges(&b.body, &[at]).ok().and_then(|edges| edges.first().copied());
        let Some(edge) = edge.and_then(|edge| kernel::edge_beside(&b.body, edge, at).ok().flatten()) else { return false };
        let Some([one, two]) = edge.normals else { return false };
        let [first, second] = sides.map(|n| crate::apply_vector(m, n));
        let same = |a: Vec3, b: Vec3| kernel::directions_aligned(a.into(), b.into(), SAME_SIDE, false);
        edge.across <= AT_THE_PLACE
            && edge.past <= AT_THE_PLACE
            && ((same(one, first) && same(two, second)) || (same(one, second) && same(two, first)))
    }

    /// Body `name` after each step that changed it, the last first, back to where it was made.
    fn steps_of(&self, st: &ModelState, name: &str) -> Vec<Step<'a>> {
        let mut steps: Vec<Step<'a>> = Vec::new();
        let mut back = crate::IDENTITY;
        for r in self.history.results.iter().rev().filter(|r| !r.skipped && !r.unkept && r.error.is_none()) {
            let Some(body) = r.state.body(name) else { break };
            match steps.last_mut() {
                Some(last) if last.body.body.same_shape(&body.body) => last.by = r.id,
                _ => steps.push(Step { by: r.id, body, back }),
            }
            if let Some(moved) = st.moved.get(&r.id) {
                let Some(undone) = crate::mat_inverse(&moved.motion) else { break };
                // A Move that lists a body twice moves it twice.
                for _ in moved.bodies.iter().filter(|b| *b == name) {
                    back = crate::mat_mul(&undone, &back);
                }
            }
        }
        steps
    }
}

/// Whether feature `id` is a fillet or a chamfer, or copies nothing else.
fn only_blends(doc: &Document, id: u64) -> bool {
    let blend = |kind: &FeatureKind| matches!(kind, FeatureKind::Fillet { .. } | FeatureKind::Chamfer { .. });
    match doc.feature(id).map(|f| &f.kind) {
        Some(FeatureKind::Pattern { features, .. } | FeatureKind::Mirror { features, .. }) => {
            let other = |kind: &FeatureKind| !blend(kind) && !matches!(kind, FeatureKind::Pattern { .. } | FeatureKind::Mirror { .. });
            copies_blend(doc, features) && !copies_kind(doc, features, other)
        }
        Some(kind) => blend(kind),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn add(doc: &mut Document, name: &str, kind: Value) -> u64 {
        doc.add_feature(serde_json::from_value(kind).unwrap(), Some(name)).unwrap()
    }

    fn block(doc: &mut Document, name: &str, corner: [f64; 3], size: [&str; 3], operation: &str) {
        let [length, width, height] = size;
        add(doc, name, json!({"type": "box", "corner": corner, "length": length, "width": width, "height": height, "operation": operation}));
    }

    fn evaluated(doc: &Document) -> Model {
        let mut m = Model::new();
        m.evaluate(doc);
        m
    }

    fn last_body(doc: &Document) -> String {
        evaluated(doc).state().bodies.last().unwrap().name.clone()
    }

    fn assert_volumes(m: &Model, want: &[f64], told: &str) {
        let got: Vec<f64> = m.state().bodies.iter().map(|b| kernel::measure(&b.body).unwrap().volume).collect();
        assert!(got.len() == want.len() && got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-6), "{told}: {got:?}, not {want:?}");
    }

    fn chamfer(doc: &mut Document, name: &str, body: &str, edges: &[[f64; 3]], distance: &str) -> u64 {
        add(doc, name, json!({"type": "chamfer", "edges": edges, "distance": distance, "body": body}))
    }

    /// `count` chamfers in all, `spacing` apart.
    fn row(doc: &mut Document, made: u64, dir: [f64; 3], spacing: &str, count: &str) {
        let pattern = json!({"type": "rectangular", "dir1": dir, "count1": count, "spacing1": spacing});
        add(doc, "Row", json!({"type": "pattern", "features": [made], "pattern": pattern}));
    }

    fn assert_refused(m: &Model, told: &str) {
        let e = m.results.last().unwrap().error.clone().unwrap_or_default();
        assert!(e.contains("Ch has no edge at") && e.contains("may already be chamfered"), "{told}: {e:?}");
    }

    fn assert_built(m: &Model) {
        assert!(m.results.iter().all(|r| r.error.is_none()), "{:?}", m.results.iter().map(|r| &r.error).collect::<Vec<_>>());
    }

    /// B (16 x 120 x 8) and A of the same size, their faces touching at x = 6; the name of B's body.
    fn two_blocks(doc: &mut Document) -> String {
        block(doc, "B", [-10.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
        let b = last_body(doc);
        block(doc, "A", [6.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
        b
    }

    /// B's edge at the contact is chamfered over its whole length, so a copy 15 mm along it has no
    /// edge left. It took A's, and cut 0.72 mm2 x 120 mm = 86.4 mm3 from A without a word.
    #[test]
    fn a_copy_on_its_own_chamfered_edge_leaves_the_body_beside_it_alone() {
        let mut doc = Document::new("t");
        let b = two_blocks(&mut doc);
        let ch = chamfer(&mut doc, "Ch", &b, &[[6.0, 0.0, 0.0]], "1.2");
        row(&mut doc, ch, [0.0, 1.0, 0.0], "15", "2");
        let m = evaluated(&doc);
        assert_refused(&m, "one copy");
        assert_volumes(&m, &[15360.0 - 86.4, 15360.0], "B has its own chamfer, A is whole");
    }

    /// Three copies, enough to be blended together, each at a piece of its own of A's edge.
    #[test]
    fn copies_blended_together_leave_the_body_beside_theirs_alone() {
        let mut doc = Document::new("t");
        block(&mut doc, "A", [6.0, -60.0, 0.0], ["16", "140", "8"], "new_body");
        for (name, y) in [("Slot1", 18.0), ("Slot2", 38.0), ("Slot3", 58.0)] {
            block(&mut doc, name, [5.0, y, -1.0], ["18", "4", "5"], "cut");
        }
        block(&mut doc, "B", [-10.0, -60.0, 0.0], ["16", "140", "8"], "new_body");
        let b = last_body(&doc);
        let ch = chamfer(&mut doc, "Ch", &b, &[[6.0, 10.0, 0.0]], "1.2");
        let pattern = json!({"type": "rectangular", "dir1": [0.0, 1.0, 0.0], "count1": "4", "spacing1": "20"});
        add(&mut doc, "Row", json!({"type": "pattern", "features": [ch], "blend_copies_together": true, "pattern": pattern}));
        let m = evaluated(&doc);
        assert_refused(&m, "three copies");
        // Each slot takes 16 x 4 x 4, the chamfer 0.72 x 140.
        assert_volumes(&m, &[17920.0 - 768.0, 17920.0 - 100.8], "A is whole");
    }

    /// B's edge parted by a slot over y = 5..10: the piece beyond it, 50 mm long, was chamfered by a
    /// step of its own before the copy of the first piece's chamfer lands there.
    #[test]
    fn a_copy_on_an_edge_an_earlier_chamfer_took_is_refused() {
        let mut doc = Document::new("t");
        block(&mut doc, "B", [-10.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
        block(&mut doc, "Slot", [-11.0, 5.0, -1.0], ["18", "5", "5"], "cut");
        let b = last_body(&doc);
        block(&mut doc, "A", [6.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
        chamfer(&mut doc, "Before", &b, &[[6.0, 35.0, 0.0]], "1.2");
        let ch = chamfer(&mut doc, "Ch", &b, &[[6.0, -27.5, 0.0]], "1.2");
        row(&mut doc, ch, [0.0, 1.0, 0.0], "62.5", "2");
        let m = evaluated(&doc);
        assert_refused(&m, "taken by the step before");
        // The slot takes 16 x 5 x 4, the chamfers 0.72 x 50 and 0.72 x 65.
        assert_volumes(&m, &[15360.0 - 320.0 - 36.0 - 46.8, 15360.0], "A is whole");
    }

    /// B is chamfered 10 mm away from A and then moved against it, its copies with it.
    #[test]
    fn a_copy_on_a_body_moved_since_leaves_the_body_beside_it_alone() {
        let mut doc = Document::new("t");
        block(&mut doc, "B", [-20.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
        let b = last_body(&doc);
        block(&mut doc, "A", [6.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
        let ch = chamfer(&mut doc, "Ch", &b, &[[-4.0, 0.0, 0.0]], "1.2");
        add(&mut doc, "Against", json!({"type": "move", "bodies": [b], "translate": ["10", "0", "0"]}));
        row(&mut doc, ch, [0.0, 1.0, 0.0], "15", "2");
        let m = evaluated(&doc);
        assert_refused(&m, "moved");
        assert_volumes(&m, &[15360.0 - 86.4, 15360.0], "A is whole");
    }

    /// Two edges can lie at one place: which body a chamfer that names none was on is told by what
    /// it changed, not by which body comes first.
    #[test]
    fn the_own_body_is_the_one_the_blend_changed() {
        let mut doc = Document::new("t");
        block(&mut doc, "A", [6.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
        block(&mut doc, "B", [-10.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
        let b = last_body(&doc);
        chamfer(&mut doc, "Ch", &b, &[[6.0, 0.0, 0.0]], "1.2");
        let m = evaluated(&doc);
        assert_built(&m);
        let [_, before, after] = m.results.as_slice() else { panic!("three steps") };
        let edges = CopiedEdges::new(Some(&*before.state), Some(&*after.state), None, &[Vec3::new(6.0, 0.0, 0.0)]);
        assert_eq!(edges.bodies, [Some(b)]);
    }

    /// Boards side by side, both lower edges of the first chamfered: the copy of its left edge lands
    /// where its right one was, and is the left edge of the next board.
    #[test]
    fn a_row_of_touching_boards_is_chamfered_on_both_sides() {
        let mut doc = Document::new("t");
        block(&mut doc, "Board1", [0.0, 0.0, 0.0], ["10", "30", "8"], "new_body");
        let first = last_body(&doc);
        block(&mut doc, "Board2", [10.0, 0.0, 0.0], ["10", "30", "8"], "new_body");
        let ch = chamfer(&mut doc, "Ch", &first, &[[0.0, 15.0, 0.0], [10.0, 15.0, 0.0]], "1.2");
        row(&mut doc, ch, [1.0, 0.0, 0.0], "10", "2");
        let m = evaluated(&doc);
        assert_built(&m);
        assert_volumes(&m, &[2400.0 - 43.2, 2400.0 - 43.2], "two chamfers each");
    }

    /// A chamfer mirrored in the plane two bodies touch at makes a V-groove of the two.
    #[test]
    fn a_chamfer_mirrored_in_the_contact_plane_lands_on_the_other_body() {
        let mut doc = Document::new("t");
        block(&mut doc, "B", [-16.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
        let b = last_body(&doc);
        block(&mut doc, "A", [0.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
        let ch = chamfer(&mut doc, "Ch", &b, &[[0.0, 0.0, 0.0]], "1.2");
        add(&mut doc, "Other", json!({"type": "mirror", "features": [ch], "plane": {"type": "origin", "name": "YZ"}}));
        let m = evaluated(&doc);
        assert_built(&m);
        assert_volumes(&m, &[15360.0 - 86.4, 15360.0 - 86.4], "one side each");
    }

    /// A tray with a 5 mm wall and an insert 1 mm inside it: the copy of the tray's outer chamfer
    /// lands on the insert's edge, and the tray's inner rim, 1 mm off, is not that edge.
    #[test]
    fn an_edge_of_its_own_body_near_the_copy_does_not_take_it() {
        let mut doc = Document::new("t");
        block(&mut doc, "Tray", [0.0, 0.0, 0.0], ["100", "100", "20"], "new_body");
        block(&mut doc, "Pocket", [5.0, 5.0, 10.0], ["90", "90", "11"], "cut");
        let tray = last_body(&doc);
        block(&mut doc, "Insert", [6.0, 6.0, 10.0], ["88", "88", "10"], "new_body");
        let ch = chamfer(&mut doc, "Ch", &tray, &[[0.0, 50.0, 20.0]], "0.5");
        row(&mut doc, ch, [1.0, 0.0, 0.0], "6", "2");
        let m = evaluated(&doc);
        assert_built(&m);
        assert_volumes(&m, &[119_000.0 - 12.5, 77440.0 - 11.0], "0.125 x 100 off the tray, 0.125 x 88 off the insert");
    }

    /// A copy that lands on another part still blends it: two 10 mm cubes 20 mm apart.
    #[test]
    fn a_copy_still_lands_on_the_next_part_of_a_row() {
        let mut doc = Document::new("t");
        block(&mut doc, "Part1", [0.0, 0.0, 0.0], ["10", "10", "10"], "new_body");
        let first = last_body(&doc);
        block(&mut doc, "Part2", [20.0, 0.0, 0.0], ["10", "10", "10"], "new_body");
        let ch = chamfer(&mut doc, "Ch", &first, &[[10.0, 5.0, 0.0]], "1.2");
        row(&mut doc, ch, [1.0, 0.0, 0.0], "20", "2");
        let m = evaluated(&doc);
        assert_built(&m);
        assert_volumes(&m, &[1000.0 - 7.2, 1000.0 - 7.2], "both chamfered");
    }

    /// So does one that lands where its own body was cut off, before the chamfer or after it, and
    /// another part took the place.
    #[test]
    fn a_copy_lands_on_the_part_that_took_the_place_of_its_own_body() {
        for cut_first in [true, false] {
            let mut doc = Document::new("t");
            block(&mut doc, "B", [-10.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
            let b = last_body(&doc);
            // The middle of the edge chamfered, and from there to the middle of Z's.
            let (middle, step) = if cut_first { (-30.0, "60") } else { (0.0, "30") };
            let mut ch = 0;
            for cut in [cut_first, !cut_first] {
                if cut {
                    block(&mut doc, "Off", [-11.0, 0.0, -1.0], ["18", "61", "10"], "cut");
                } else {
                    ch = chamfer(&mut doc, "Ch", &b, &[[6.0, middle, 0.0]], "1.2");
                }
            }
            block(&mut doc, "Z", [-10.0, 0.0, 0.0], ["16", "60", "8"], "new_body");
            row(&mut doc, ch, [0.0, 1.0, 0.0], step, "2");
            let m = evaluated(&doc);
            assert_built(&m);
            assert_volumes(&m, &[7680.0 - 43.2, 7680.0 - 43.2], "each half chamfered over 60 mm");
        }
    }
}
