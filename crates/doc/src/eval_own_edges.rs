//! Which body a copied fillet or chamfer belongs on (#45548). A Mirror or Pattern looks for each
//! copied edge on the body its original was on, then on any other: a row of parts is blended from
//! one of them that way. Where a blend already took the edge from its own body, another body with
//! an edge at the same place is only a neighbour, and the copy must not move to it.

use std::cell::RefCell;

use super::*;

/// The edges copied, with what the timeline did to the bodies they were on.
pub(super) struct OwnEdges<'a> {
    pub edges: &'a CopiedEdges,
    pub history: &'a ReplayHistory<'a>,
    /// The copies being made are of blends alone, so an edge gone since the last step is blended.
    pub blends_only: bool,
    /// Each own body as the steps so far left it, one entry for every step that changed it.
    kept: RefCell<BTreeMap<String, Vec<(u64, &'a Body)>>>,
}

impl<'a> OwnEdges<'a> {
    pub fn new(edges: &'a CopiedEdges, history: &'a ReplayHistory<'a>, blends_only: bool) -> OwnEdges<'a> {
        OwnEdges { edges, history, blends_only, kept: RefCell::default() }
    }

    /// Where copy `m` of edge `i`, its middle at `p`, belongs when it would land on body `on`: the
    /// placement on its own body, and that body. `None` where `on` is right: it is the edge's own
    /// body, or no blend took such an edge from that one here.
    pub fn blended(&self, st: &ModelState, picks: &PickFrames, m: &Mat, (i, p): (usize, Vec3), on: Option<usize>) -> Result<Option<(Mat, usize)>> {
        let Some(name) = self.edges.bodies.get(i).and_then(Option::as_ref) else { return Ok(None) };
        let Some(own) = st.bodies.iter().position(|b| b.name == *name) else { return Ok(None) };
        if on.is_none_or(|on| on == own) {
            return Ok(None);
        }
        let (m, _) = picks.copy(st, m, p, |b, _| (b.name == *name).then_some(0.0))?;
        let image = (i, m, crate::apply_point(&m, p));
        let mut kept = self.kept.borrow_mut();
        let kept = kept.entry(name.clone()).or_insert_with(|| self.steps_of(st, name));
        let has = |b: &Body| {
            b.edges_may_reach(image.2, (b.size() * 2e-3).max(1e-3))
                && self.edges.on(b, std::slice::from_ref(&image)).is_ok_and(|found| found.iter().any(Option::is_some))
        };
        let Some(last) = kept.iter().rposition(|(_, b)| has(b)) else { return Ok(None) };
        let blended = match kept.get(last + 1) {
            Some((by, _)) => blends(self.history.doc, *by),
            None => self.blends_only,
        };
        Ok((blended && false).then_some((m, own)))
    }

    /// Body `name` after each step that changed it, since it was last moved in place.
    fn steps_of(&self, st: &ModelState, name: &str) -> Vec<(u64, &'a Body)> {
        let mut kept: Vec<(u64, &'a Body)> = Vec::new();
        for r in self.history.results.iter().filter(|r| !r.skipped && !r.unkept && r.error.is_none()) {
            let Some(b) = r.state.body(name) else { continue };
            if st.moved.get(&r.id).is_some_and(|m| m.bodies.iter().any(|b| b == name)) {
                kept.clear();
            }
            if kept.last().is_none_or(|(_, last)| !last.same_shape(&b.body)) {
                kept.push((r.id, &b.body));
            }
        }
        kept
    }
}

/// Whether feature `id` is a fillet or a chamfer, or copies one.
fn blends(doc: &Document, id: u64) -> bool {
    match doc.feature(id).map(|f| &f.kind) {
        Some(FeatureKind::Fillet { .. } | FeatureKind::Chamfer { .. }) => true,
        Some(FeatureKind::Pattern { features, .. } | FeatureKind::Mirror { features, .. }) => copies_blend(doc, features),
        _ => false,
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

    /// The volume of every body, in the order they were made.
    fn volumes(m: &Model) -> Vec<f64> {
        m.state().bodies.iter().map(|b| kernel::measure(&b.body).unwrap().volume).collect()
    }

    fn assert_volumes(m: &Model, want: &[f64], told: &str) {
        let got = volumes(m);
        assert!(got.len() == want.len() && got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-6), "{told}: {got:?}, not {want:?}");
    }

    /// A 1.2 mm chamfer of `edge` on the first body, and one copy of it `step` away.
    fn chamfer_and_copy(doc: &mut Document, edge: [f64; 3], step: [f64; 3], together: bool) {
        let body = evaluated(doc).state().bodies[0].name.clone();
        let made = add(doc, "Ch", json!({"type": "chamfer", "edges": [edge], "distance": "1.2", "body": body}));
        let [x, y, z] = step;
        let far = (x * x + y * y + z * z).sqrt();
        let pattern = json!({"type": "rectangular", "dir1": [x / far, y / far, z / far], "count1": "2", "spacing1": far.to_string()});
        add(doc, "Row", json!({"type": "pattern", "features": [made], "blend_copies_together": together, "pattern": pattern}));
    }

    fn assert_refused(m: &Model, told: &str) {
        let e = m.results.last().unwrap().error.clone().unwrap_or_default();
        assert!(e.contains("Ch has no edge at") && e.contains("may already be chamfered"), "{told}: {e:?}");
    }

    /// B (16 x 120 x 8) beside A of the same size, their faces touching at x = 6. B's edge there is
    /// chamfered over its whole length, so a copy 15 mm along it has no edge left. It took A's, which
    /// runs in the same place, and cut 0.72 mm2 x 120 mm = 86.4 mm3 from A without a word.
    #[test]
    fn a_copy_on_its_own_chamfered_edge_leaves_the_body_beside_it_alone() {
        for together in [false, true] {
            let mut doc = Document::new("t");
            block(&mut doc, "B", [-10.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
            block(&mut doc, "A", [6.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
            chamfer_and_copy(&mut doc, [6.0, 0.0, 0.0], [0.0, 15.0, 0.0], together);
            let m = evaluated(&doc);
            assert_refused(&m, &format!("together {together}"));
            assert_volumes(&m, &[15360.0 - 86.4, 15360.0], "B has its own chamfer, A is whole");
        }
    }

    /// The same bodies, B's edge parted by a slot over y = 5..10: the piece beyond it, 50 mm long,
    /// was chamfered by a step of its own before the copy of the first piece's chamfer lands there.
    #[test]
    fn a_copy_on_an_edge_an_earlier_chamfer_took_is_refused() {
        let mut doc = Document::new("t");
        block(&mut doc, "B", [-10.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
        block(&mut doc, "Slot", [-11.0, 5.0, -1.0], ["18", "5", "5"], "cut");
        block(&mut doc, "A", [6.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
        let b = evaluated(&doc).state().bodies[0].name.clone();
        add(&mut doc, "Before", json!({"type": "chamfer", "edges": [[6.0, 35.0, 0.0]], "distance": "1.2", "body": b}));
        chamfer_and_copy(&mut doc, [6.0, -27.5, 0.0], [0.0, 62.5, 0.0], false);
        let m = evaluated(&doc);
        assert_refused(&m, "taken by the step before");
        // The slot takes 16 x 5 x 4, the chamfers 0.72 x 50 and 0.72 x 65.
        assert_volumes(&m, &[15360.0 - 320.0 - 36.0 - 46.8, 15360.0], "A is whole");
    }

    /// A copy that lands on another part still blends it: two 10 mm cubes 20 mm apart.
    #[test]
    fn a_copy_still_lands_on_the_next_part_of_a_row() {
        for together in [false, true] {
            let mut doc = Document::new("t");
            for (name, x) in [("Part1", 0.0), ("Part2", 20.0)] {
                block(&mut doc, name, [x, 0.0, 0.0], ["10", "10", "10"], "new_body");
            }
            chamfer_and_copy(&mut doc, [10.0, 5.0, 0.0], [20.0, 0.0, 0.0], together);
            let m = evaluated(&doc);
            assert_eq!(m.results.last().unwrap().error, None, "together {together}");
            assert_volumes(&m, &[1000.0 - 7.2, 1000.0 - 7.2], "both chamfered");
        }
    }

    /// So does one that lands where its own body was cut off and another part took the place: the
    /// edge went with the cut, no blend took it.
    #[test]
    fn a_copy_lands_on_the_part_that_took_the_place_of_its_own_body() {
        let mut doc = Document::new("t");
        block(&mut doc, "B", [-10.0, -60.0, 0.0], ["16", "120", "8"], "new_body");
        block(&mut doc, "Off", [-11.0, 0.0, -1.0], ["18", "61", "10"], "cut");
        block(&mut doc, "Z", [-10.0, 0.0, 0.0], ["16", "60", "8"], "new_body");
        chamfer_and_copy(&mut doc, [6.0, -30.0, 0.0], [0.0, 60.0, 0.0], false);
        let m = evaluated(&doc);
        assert_eq!(m.results.last().unwrap().error, None);
        assert_volumes(&m, &[7680.0 - 43.2, 7680.0 - 43.2], "each half chamfered over 60 mm");
    }
}
