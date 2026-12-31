//! The cell grid feature (#14044): solidcore plans the cells over the sketch's profiles, each cell
//! becomes a prism along the sketch normal, and the prisms, apart from each other by the web,
//! are one tool: the targets are cut once, not once per cell. Raised cells are one tool for each
//! set of target bodies they meet, so a cell joins only the bodies it touches.

use super::*;
use solidcraft_feature_cell_grid::data::CellGridSpec;

/// The most cells one grid cuts. The cut still takes time that grows faster than the cell count
/// (release, i7-8809G, square cells through a 3 mm plate: 256 cells 6 s, 506 cells 22 s, 992 cells
/// 83 s), so a large grid is slow but finishes. The tool holds one shell per cell and the kernel's
/// record used to take at most 1024 shells, so a bigger grid failed whatever the time: 1482 cells
/// ended in "shell count" (#20398). That cap now covers only records that come from outside the
/// kernel (#23997), so the time is the reason here; the cap stays under the old limit, so the
/// refusal still names the count and the cap.
pub const MAX_CUT_CELLS: usize = 1000;
const _: () = assert!(MAX_CUT_CELLS < solidcraft_kernel::api::record::brep::MAX_SHELLS, "one shell per cell, and under the count the refusal names");

/// Past this many cells the cut takes noticeable time, and the command that makes or edits the
/// grid says so ([`FeatureResult::slow_cut_note`]).
pub const SLOW_CUT_CELLS: usize = 100;

/// The kernel's refusal of a cell grid, in its own words (as the kernel's error carried them
/// before the router).
fn refused(e: solidcraft_kernel::KernelError) -> DocError {
    match e {
        solidcraft_kernel::KernelError::Invalid(why) => DocError::Invalid(why),
        e => DocError::Invalid(e.to_string()),
    }
}

/// The tool of a cell grid feature: every cell's prism, as one body (raised: one per set of bodies met).
pub(crate) fn tools(
    doc: &Document,
    vals: &BTreeMap<String, Value>,
    f: &Feature,
    st: &ModelState,
    warning: &mut Option<String>,
    cells: &mut usize,
) -> Result<Vec<Traced>> {
    let FeatureKind::CellGrid { targets, .. } = &f.kind else {
        return Err(DocError::Invalid("not a cell grid".into()));
    };
    refuse_sheet_metal(st, f, &boolean_scope(st, f, &crate::plain(targets)).1)?;
    let Planned { tools, shown, scope } = prisms(doc, vals, f, st, warning, cells)?;
    // Raised cells join each body they meet, as a join extrude's regions do: packed into one tool
    // they would fuse every target any cell touches. So they are packed per set of bodies met.
    if is_raised(f) { packed(group_by_targets(tools, &shown, &scope)?) } else { packed(vec![tools]) }
}

/// Every cell of the grid as one tool, whichever bodies the cells meet: what a Pattern or Mirror
/// copies. The copies of raised cells are made from [`cells`] instead ([`packed_copies`]).
pub(crate) fn whole(
    doc: &Document,
    vals: &BTreeMap<String, Value>,
    f: &Feature,
    st: &ModelState,
    warning: &mut Option<String>,
) -> Result<Vec<Traced>> {
    packed(vec![prisms(doc, vals, f, st, warning, &mut 0)?.tools])
}

/// The grid's cells, one tool each.
pub(crate) fn cells(doc: &Document, vals: &BTreeMap<String, Value>, f: &Feature, st: &ModelState) -> Result<Vec<Traced>> {
    Ok(prisms(doc, vals, f, st, &mut None, &mut 0)?.tools)
}

/// Whether `f` is a grid of raised cells.
pub(crate) fn is_raised(f: &Feature) -> bool {
    matches!(f.kind, FeatureKind::CellGrid { mode: crate::CellGridMode::Raised, .. })
}

/// Refuses grid `f` where one of the bodies `scope` is sheet metal. A cut of a sheet metal body is
/// read back onto the sheet's panels, which a grid of cells is not yet. Only the bodies the grid,
/// or its copies, can reach count: the targets, else the participants, else the component.
pub(crate) fn refuse_sheet_metal(st: &ModelState, f: &Feature, scope: &[String]) -> Result<()> {
    if !st.surface_sheets.iter().any(|sheet| scope.contains(&sheet.body)) {
        return Ok(());
    }
    Err(DocError::Invalid(if is_raised(f) {
        "not supported yet: a cell grid cannot add cells to sheet metal".into()
    } else {
        "not supported yet: a cell grid cannot cut sheet metal; use sheet.perforate".into()
    }))
}

/// The raised cells of each copy of a grid (`copies`, the cells of one copy apart from each other),
/// packed for the bodies `scope` of `shown` they join. Cells of one copy share a tool only where
/// that fuses nothing the cells themselves do not: a cell can reach a body through other copies'
/// cells (copies stacked on each other), so what counts is every body its chain of touching cells
/// meets, whichever copy they belong to.
pub(crate) fn packed_copies(copies: Vec<Vec<Traced>>, shown: &ModelState, scope: &[String]) -> Result<Vec<Vec<Traced>>> {
    let targets = solid_targets(shown, scope);
    if targets.len() < 2 {
        return copies.into_iter().map(|cells| packed(vec![cells])).collect();
    }
    let copy_of: Vec<usize> = copies.iter().enumerate().flat_map(|(i, cells)| std::iter::repeat_n(i, cells.len())).collect();
    let cells: Vec<Traced> = copies.iter().flatten().cloned().collect();
    // Each cell's chain, by one cell of it. Only proved contact makes a chain: an undecided one
    // leaves the cells in tools of their own, and the join decides.
    let mut chain: Vec<usize> = (0..cells.len()).collect();
    // The boxes are grown as the join grows them ([`tool_meets_pending`]), half on each cell.
    let size = targets.iter().map(|t| t.body.size()).chain(cells.iter().map(|t| t.body.size())).fold(0.0, f64::max);
    let near = (size * 1e-3).max(1e-4) / 2.0;
    let boxes: Vec<Option<solidcraft_geom::Aabb3>> =
        cells.iter().map(|t| join_tool_bounds(&t.body).map(|b| b.inflated(near + 2.0 * t.body.tolerance()))).collect();
    let from = |i: usize| boxes[i].map_or(f64::NEG_INFINITY, |b| b.min.x);
    let mut order: Vec<usize> = (0..cells.len()).collect();
    order.sort_by(|&a, &b| from(a).total_cmp(&from(b)));
    for (k, &a) in order.iter().enumerate() {
        for &b in &order[k + 1..] {
            if boxes[a].is_some_and(|x| from(b) > x.max.x) {
                break;
            }
            if copy_of[a] == copy_of[b] || matches!((&boxes[a], &boxes[b]), (Some(x), Some(y)) if !x.meets(y)) {
                continue;
            }
            let (ra, rb) = (chain_root(&mut chain, a), chain_root(&mut chain, b));
            if ra != rb && super::meets_for_join(&cells[a].body, &cells[b].body)? == Some(true) {
                chain[ra] = rb;
            }
        }
    }
    let mut reached: Vec<std::collections::BTreeSet<usize>> = vec![Default::default(); cells.len()];
    for (i, met) in bodies_met(&cells, &targets)?.into_iter().enumerate() {
        reached[chain_root(&mut chain, i)].extend(met);
    }
    let mut groups: Vec<BTreeMap<_, Vec<Traced>>> = vec![BTreeMap::new(); copies.len()];
    for (i, cell) in cells.into_iter().enumerate() {
        let met = reached[chain_root(&mut chain, i)].clone();
        groups[copy_of[i]].entry(met).or_default().push(cell);
    }
    groups.into_iter().map(|of_copy| packed(of_copy.into_values().collect())).collect()
}

/// The cell that stands for the chain of cell `i`.
fn chain_root(chain: &mut [usize], mut i: usize) -> usize {
    while chain[i] != i {
        chain[i] = chain[chain[i]];
        i = chain[i];
    }
    i
}

/// Each group of cells as one tool. The cells lie apart by the web, so the kernel's own check of
/// their boxes (which a staggered grid's neighbours fail) is not asked.
fn packed(groups: Vec<Vec<Traced>>) -> Result<Vec<Traced>> {
    let mut packed: Vec<Traced> = Vec::new();
    for group in groups {
        if group.len() > 1 {
            let bodies: Vec<Body> = group.iter().map(|t| t.body.clone()).collect();
            if let Some(one) = kernel::join_apart(&bodies)? {
                packed.push(Traced::step(one, &group.iter().collect::<Vec<_>>()));
                continue;
            }
        }
        packed.extend(group);
    }
    Ok(packed)
}

/// The cells of a grid, one tool each, with the model where they meet it and the bodies they change.
struct Planned<'a> {
    tools: Vec<Traced>,
    shown: std::borrow::Cow<'a, ModelState>,
    scope: Vec<String>,
}

fn prisms<'a>(
    doc: &Document,
    vals: &BTreeMap<String, Value>,
    f: &Feature,
    st: &'a ModelState,
    warning: &mut Option<String>,
    cells: &mut usize,
) -> Result<Planned<'a>> {
    let FeatureKind::CellGrid {
        sketch,
        profiles,
        shape,
        sides,
        dot_grid,
        size,
        cell_sketch,
        pitch_x,
        pitch_y,
        stagger,
        cell_angle,
        flip,
        cell_origin_x,
        cell_origin_y,
        web,
        angle,
        anchor,
        clip,
        keepout_clip,
        snap_inset,
        seed,
        irregularity,
        corner_radius,
        margin,
        depth,
        through_all,
        direction,
        targets,
        mode,
        ..
    } = &f.kind
    else {
        return Err(DocError::Invalid("not a cell grid".into()));
    };
    let (_, scope) = boolean_scope(st, f, &crate::plain(targets));
    // Raised cells stand `depth` from the plane: "through all" has no far side to reach.
    if *mode == crate::CellGridMode::Raised && *through_all {
        return Err(DocError::Invalid("a raised cell grid stands `depth` high: give `depth`, not `through_all`".into()));
    }
    let ss = constructor_profile_in_frame(doc, crate::eval::require_sketch(doc, st, sketch.0, "sketch")?, f)?;
    let regions = solidcraft_sketch::merge_regions(&select_profiles(&ss, profiles)?);
    let defaults = solidcraft_feature_cell_grid::route::default_cell_grid();
    let sides = match sides {
        Some(e) => {
            let n = val(vals, e, Kind::Unitless)?;
            if !(n.is_finite() && n.fract() == 0.0 && (3.0..=f64::from(crate::CELL_GRID_MAX_SIDES)).contains(&n)) {
                return Err(DocError::Invalid(format!("the sides of a cell are a whole number from 3 to {}, not {n}", crate::CELL_GRID_MAX_SIDES)));
            }
            n as u32
        }
        None => defaults.sides,
    };
    // The anchor is a point of the component's space: its place in the sketch's plane.
    let anchor = match anchor {
        Some(p) => ss.plane.to_local(point(vals, p)?),
        None => Vec2::new(0.0, 0.0),
    };
    let spec = CellGridSpec {
        shape: *shape,
        sides,
        dot_grid: *dot_grid,
        size: match (size, cell_sketch) {
            (Some(e), _) => val(vals, e, Kind::Length)?,
            // A sketched cell has its outline and its pitch, not a size.
            (None, Some(_)) => defaults.size,
            (None, None) => return Err(DocError::Invalid("a cell grid needs a cell `size` (or a `cell_sketch`)".into())),
        },
        web: val(vals, web, Kind::Length)?,
        angle: match angle {
            Some(e) => val(vals, e, Kind::Angle)?,
            None => 0.0,
        },
        anchor,
        clip: *clip,
        keepout_clip: *keepout_clip,
        snap_inset: match snap_inset {
            Some(e) => {
                let n = val(vals, e, Kind::Unitless)?;
                if !(n.is_finite() && n.fract() == 0.0 && (0.0..=f64::from(crate::CELL_GRID_MAX_SNAP_INSET)).contains(&n)) {
                    return Err(DocError::Invalid(format!(
                        "the snap inset is a whole number of lattice lines from 0 to {}, not {n}",
                        crate::CELL_GRID_MAX_SNAP_INSET
                    )));
                }
                n as u32
            }
            None => 0,
        },
        seed: match seed {
            Some(e) => {
                let n = val(vals, e, Kind::Unitless)?;
                if !(n.is_finite() && n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&n)) {
                    return Err(DocError::Invalid(format!("the seed is a whole number from 0 to {}, not {n}", u32::MAX)));
                }
                n as u32
            }
            None => defaults.seed,
        },
        irregularity: match irregularity {
            Some(e) => val(vals, e, Kind::Unitless)?,
            None => defaults.irregularity,
        },
        corner_radius: match corner_radius {
            Some(e) => val(vals, e, Kind::Length)?,
            None => defaults.corner_radius,
        },
        margin: match margin {
            Some(e) => val(vals, e, Kind::Length)?,
            None => 0.0,
        },
    };
    let loops: Vec<cad_values::Loop2> = regions.iter().flat_map(|r| r.loops().cloned()).collect();
    let plan = match cell_sketch {
        None => solidcraft_feature_cell_grid::route::plan_cell_grid(&loops, &spec),
        Some(id) => {
            let origin = match (cell_origin_x, cell_origin_y) {
                (Some(x), Some(y)) => Some(Vec2::new(val(vals, x, Kind::Length)?, val(vals, y, Kind::Length)?)),
                (None, None) => None,
                _ => return Err(DocError::Invalid("a cell origin needs both its x and its y".into())),
            };
            let need = |e: &Option<crate::Expr>, what: &str| match e {
                Some(e) => val(vals, e, Kind::Length),
                None => Err(DocError::Invalid(format!("a sketched cell needs `{what}`"))),
            };
            let cell = solidcraft_feature_cell_grid::data::SketchCell {
                profile: cell_profile(crate::eval::require_sketch(doc, st, id.0, "cell sketch")?)?,
                origin,
                pitch_x: need(pitch_x, "pitch_x")?,
                pitch_y: need(pitch_y, "pitch_y")?,
                stagger: match stagger {
                    Some(e) => val(vals, e, Kind::Unitless)?,
                    None => 0.0,
                },
                cell_angle: match cell_angle {
                    Some(e) => val(vals, e, Kind::Angle)?,
                    None => 0.0,
                },
                flip: *flip,
            };
            solidcraft_feature_cell_grid::route::plan_sketch_cell_grid(&loops, &cell, &spec)
        }
    }
    .map_err(refused)?;
    if plan.cells.is_empty() {
        return Err(DocError::Invalid("no cell fits inside the profiles: use smaller cells, a thinner web or `clip: free`".into()));
    }
    if plan.cells.len() > MAX_CUT_CELLS {
        return Err(DocError::Invalid(format!(
            "the grid has {} cells, more than the {MAX_CUT_CELLS} a cell grid cuts: use larger cells or a smaller field",
            plan.cells.len()
        )));
    }
    *cells = plan.cells.len();
    for note in &plan.warnings {
        append_warning(warning, note.clone());
    }
    // How far the cells go, measured where the targets are shown.
    let shown = targets_as_shown(st, f, &crate::plain(targets))?;
    let reach = if *through_all {
        exact_reach(&shown, &ss.plane, &scope)?
    } else {
        let e = depth.as_ref().ok_or_else(|| DocError::Invalid("a cell grid needs a `depth` or `through_all`".into()))?;
        val(vals, e, Kind::Length)?
    };
    if !(reach.is_finite() && reach > 0.0) {
        return Err(DocError::Invalid(format!("the depth of a cell grid must be more than 0, not {reach}")));
    }
    // A through-all reach is the distance to cover on each side of the plane, so a symmetric cut
    // takes all of it each way; an entered depth is the total, shared by the two sides.
    let (lo, hi) = match direction {
        crate::Direction::Positive => (0.0, reach),
        crate::Direction::Negative => (-reach, 0.0),
        crate::Direction::Symmetric if *through_all => (-reach, reach),
        crate::Direction::Symmetric => (-reach / 2.0, reach / 2.0),
    };
    extrude_within_reach([lo, hi])?;
    let mut tools: Vec<Traced> = Vec::new();
    for cell in &plan.cells {
        let pieces = solidcraft_feature_cell_grid::route::cell_regions(cell).map_err(refused)?;
        for region in &pieces {
            tools.extend(centered_extrude(&ss.plane, region, lo, hi, None, None, CapRoles::ByHeight, None)?);
        }
    }
    Ok(Planned { tools, shown, scope })
}

/// The cell tools in groups that meet the same target bodies (each group in the order of the
/// cells). With fewer than two target bodies there is nothing to tell apart: one group.
fn group_by_targets(tools: Vec<Traced>, shown: &ModelState, scope: &[String]) -> Result<Vec<Vec<Traced>>> {
    let targets = solid_targets(shown, scope);
    if targets.len() < 2 || tools.len() < 2 {
        return Ok(vec![tools]);
    }
    let met = bodies_met(&tools, &targets)?;
    let mut groups: BTreeMap<Vec<usize>, Vec<Traced>> = BTreeMap::new();
    for (tool, m) in tools.into_iter().zip(met) {
        groups.entry(m).or_default().push(tool);
    }
    Ok(groups.into_values().collect())
}

/// The bodies of `shown` named in `scope` a cell can be tested against: no meshes.
fn solid_targets<'a>(shown: &'a ModelState, scope: &[String]) -> Vec<&'a ModelBody> {
    shown.bodies.iter().filter(|b| scope.contains(&b.name) && !b.body.is_mesh()).collect()
}

/// Which of `targets` each tool meets, by index. Exact contact, as the join itself decides which
/// bodies a tool joins.
fn bodies_met(tools: &[Traced], targets: &[&ModelBody]) -> Result<Vec<Vec<usize>>> {
    let mut met: Vec<Vec<usize>> = vec![Vec::new(); tools.len()];
    for (ti, target) in targets.iter().enumerate() {
        for (tool, hits) in tools.iter().zip(&mut met) {
            if super::meets_for_modelling(&target.body, &tool.body)? {
                hits.push(ti);
            }
        }
    }
    Ok(met)
}

/// How far from the sketch plane the bodies named in `scope` reach, with a margin: the distance a
/// through-all cell must go on either side to leave nothing. From each body's exact bounds, not
/// from its display mesh.
pub(crate) fn exact_reach(st: &ModelState, plane: &Plane, scope: &[String]) -> Result<f64> {
    let mut far: f64 = 0.0;
    let mut any = false;
    for b in st.bodies.iter().filter(|b| scope.contains(&b.name)) {
        let bb = b.body.exact_bounds()?;
        any = true;
        for i in 0..8 {
            let p = Vec3::new(
                if i & 1 == 0 { bb.min.x } else { bb.max.x },
                if i & 2 == 0 { bb.min.y } else { bb.max.y },
                if i & 4 == 0 { bb.min.z } else { bb.max.z },
            );
            far = far.max(plane.height(p).abs());
        }
    }
    if !any {
        return Err(DocError::Invalid("through all needs a body to cut".into()));
    }
    Ok(far * 1.02 + 1.0)
}

/// The cell of a sketched grid: the one closed profile of the sketch, as a loop in the sketch's own
/// coordinates. A sketch with no closed profile, several, or one with a hole is refused, naming
/// the sketch. So is one bounded by an ellipse, a spline or a conic: the sketch draws those as
/// polylines, and a cell is exact.
pub fn cell_profile(ss: &SolvedSketch) -> Result<cad_values::Loop2> {
    let chosen = select_profiles(ss, &ProfileSel::All)
        .map_err(|e| DocError::Invalid(format!("the cell sketch `{}` holds no closed profile: {e}", ss.name)))?;
    refuse_free_form_cell(ss)?;
    let regions = solidcraft_sketch::merge_regions(&chosen);
    match regions.as_slice() {
        [one] if one.holes.is_empty() => Ok(one.outer.clone()),
        [one] => Err(DocError::Invalid(format!(
            "the cell sketch `{}` holds a profile with {} holes: a cell is one closed profile without holes",
            ss.name,
            one.holes.len()
        ))),
        many => Err(DocError::Invalid(format!(
            "the cell sketch `{}` holds {} closed profiles: a cell is exactly one closed profile",
            ss.name,
            many.len()
        ))),
    }
}

/// Refuses a cell sketch whose drawn profiles are bounded by a free-form curve. The curve kinds
/// decide, not the polyline the sketch turns them into. The profiles are the ones "all" selects,
/// so reference and construction curves, which bound none of them, do not count.
fn refuse_free_form_cell(ss: &SolvedSketch) -> Result<()> {
    let drawn = solidcraft_sketch::find_drawn_profiles(&ss.sketch);
    let chosen = if drawn.is_empty() { ss.profiles.clone() } else { drawn };
    let chosen = solidcraft_sketch::without_text_counters(&ss.sketch, chosen);
    let bounding = chosen.iter().flat_map(|p| p.outer_curves.iter().chain(p.hole_curves.iter().flatten()));
    for id in bounding {
        let Some(curve) = ss.sketch.curves.iter().find(|c| &c.id == id) else { continue };
        let kind = match curve.kind {
            solidcraft_sketch::CurveKind::Ellipse { .. } => "an ellipse",
            solidcraft_sketch::CurveKind::Spline { .. } => "a spline",
            solidcraft_sketch::CurveKind::Conic { .. } => "a conic",
            _ => continue,
        };
        return Err(DocError::Invalid(format!(
            "the cell sketch `{}` is bounded by {kind} (`{id}`): a cell is made of lines and arcs, not free-form curves",
            ss.name
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raised_cells_group_by_each_contained_target_region() {
        let cube = |origin: Vec3, span: f64| kernel::box_solid(origin, origin + Vec3::new(span, span, span)).unwrap();
        let mut shown = ModelState::default();
        let mut tools = Vec::new();
        for (name, x) in [("A", 0.0), ("B", 40.0)] {
            let remote = cube(Vec3::new(x, 20.0, 0.0), 5.0);
            let inner = cube(Vec3::new(x + 2.0, 2.0, 2.0), 6.0);
            let target = kernel::join_apart(&[remote, inner]).unwrap().unwrap();
            assert_eq!(target.material_region_count(), 2);
            shown.bodies.push(ModelBody::new(name.into(), target, 1));
            tools.push(Traced::unnamed(cube(Vec3::new(x, 0.0, 0.0), 10.0)));
        }

        // Each cell encloses one region of a different target, without boundary contact.
        // Packing them into one tool would join both targets to that tool.
        let groups = group_by_targets(tools, &shown, &["A".into(), "B".into()]).unwrap();
        assert_eq!(groups.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1]);
    }
}
