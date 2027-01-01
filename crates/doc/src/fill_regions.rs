//! The connected regions a Boundary Fill can fill (#45599).

use crate::Result;
use crate::lineage::{Lineage, Traced};
use cad_values::Vec3;
use solidcraft_geom::Aabb3;
use solidcraft_geom::prelude::*;
use solidcraft_kernel::{self as kernel, Body, BoolOp, PointClass};

/// The separate regions inside each of `bodies` that `inside` marks and outside the others, each a
/// closed solid, in the order of their places (the lowest corner of each one's box, x first), which
/// a small change of a body keeps. A region with a cavity is one region. Empty when no body is
/// marked or nothing is left.
///
/// # Errors
/// A boolean the kernel refuses.
pub fn fill_regions(bodies: &[&Body], inside: &[bool]) -> Result<Vec<Body>> {
    let marked = |wanted: bool| bodies.iter().zip(inside).filter(move |(_, held)| **held == wanted).map(|(b, _)| *b);
    let mut cell: Option<Body> = None;
    for body in marked(true) {
        cell = match cell {
            None => Some(body.clone()),
            Some(c) => match kernel::boolean(&c, body, BoolOp::Intersect)? {
                Some(c) => Some(c),
                None => return Ok(Vec::new()),
            },
        };
    }
    let Some(mut cell) = cell else { return Ok(Vec::new()) };
    for body in marked(false) {
        match kernel::boolean(&cell, body, BoolOp::Cut)? {
            Some(c) => cell = c,
            None => return Ok(Vec::new()),
        }
    }
    let mut regions = Vec::new();
    for lump in cell.lumps()? {
        // Steps of 0.1 µm, so that two boxes that start at one height compare as that.
        let step = |v: f64| (v * 1e4).round() + 0.0;
        let low = lump.exact_bounds()?.min;
        regions.push(([step(low.x), step(low.y), step(low.z)], lump));
    }
    regions.sort_by(|(a, _), (b, _)| a.iter().zip(b).map(|(a, b)| a.total_cmp(b)).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal));
    Ok(regions.into_iter().map(|(_, lump)| lump).collect())
}

/// Whether `p` is inside `region`, by its exact surfaces.
pub fn region_holds(region: &Body, p: Vec3) -> bool {
    matches!(region.classify_point(p), Ok(PointClass::Inside))
}

/// The region a cell point `p` picks: the one it is in, else the one whose surface is nearest, where a
/// tool has grown over the point since. With whether the point is in it.
///
/// # Errors
/// A distance the kernel can't tell.
pub fn region_at<'a>(regions: impl Iterator<Item = &'a Body> + Clone, p: Vec3) -> Result<Option<(usize, bool)>> {
    if let Some(i) = regions.clone().position(|r| region_holds(r, p)) {
        return Ok(Some((i, true)));
    }
    let mut nearest: Option<(usize, f64)> = None;
    for (i, region) in regions.enumerate() {
        let faces: Vec<usize> = (0..region.face_count()).collect();
        let off = kernel::point_closest(p, region, kernel::Members::Faces(&faces))?.map_or(f64::INFINITY, |c| c.distance);
        if nearest.is_none_or(|(_, least)| off < least) {
            nearest = Some((i, off));
        }
    }
    Ok(nearest.map(|(i, _)| (i, false)))
}

/// The points of a grid of `n` × `n` × `n` steps over `bounds`, each in the middle of its step.
pub fn grid_points(bounds: Aabb3, n: usize) -> impl Iterator<Item = Vec3> {
    let at = move |i: usize, lo: f64, hi: f64| lo + (hi - lo) * (i as f64 + 0.5) / n as f64;
    let (lo, hi) = (bounds.min, bounds.max);
    (0..n * n * n).map(move |c| Vec3::new(at(c / (n * n), lo.x, hi.x), at(c / n % n, lo.y, hi.y), at(c % n, lo.z, hi.z)))
}

/// The point of `pts` nearest their middle (which may itself be outside a curved region) that is
/// inside the exact `region`. A mesh is not enough to say so: beside a round hole the nearest point
/// can be inside the mesh and in the wall of the hole.
pub fn middle_point(region: &Body, mut pts: Vec<Vec3>) -> Option<Vec3> {
    const TRIED: usize = 500;
    let middle = pts.iter().fold(Vec3::ZERO, |a, p| a + *p) * (1.0 / pts.len().max(1) as f64);
    pts.sort_by(|a, b| a.dist(middle).total_cmp(&b.dist(middle)));
    pts.into_iter().take(TRIED).find(|p| region_holds(region, *p))
}

/// A point inside `region`, decided on its exact surfaces: of a grid over it the one nearest the
/// middle of its box that is inside, else, for a region too thin for the grid, one under a face of
/// it. The grid is asked a few points at a time from the middle out, and no further than the first
/// inside: a point can take milliseconds on a body with many faces.
pub fn point_in_region(region: &Body) -> Option<Vec3> {
    const STEPS: usize = 10;
    const AT_ONCE: usize = 32;
    const FACES: usize = 40;
    let bounds = region.exact_bounds().ok()?;
    let middle = (bounds.min + bounds.max) * 0.5;
    let mut points: Vec<Vec3> = grid_points(bounds, STEPS).collect();
    points.sort_by(|a, b| a.dist(middle).total_cmp(&b.dist(middle)));
    let on_grid = points.chunks(AT_ONCE).find_map(|some| {
        let classes = region.classify_points(some).ok()?;
        some.iter().zip(classes).find(|(_, c)| matches!(c, PointClass::Inside)).map(|(p, _)| *p)
    });
    on_grid.or_else(|| region.material_points(FACES).ok()?.into_iter().find(|p| region_holds(region, *p)))
}

/// The connected regions of a cell as it was built, each with its share of the cell's lineage. A
/// cell in one piece is itself. Each is named by itself, so the bodies keep the order of the
/// points that picked them.
pub(crate) fn regions_of(cell: Traced) -> Result<Vec<Traced>> {
    let lumps = cell.body.lumps()?;
    if lumps.len() < 2 {
        return Ok(vec![cell]);
    }
    let lineages = Lineage::pieces(&cell.body, cell.lineage.as_ref(), &lumps);
    Ok(lumps.into_iter().zip(lineages).map(|(body, lineage)| Traced { body, lineage, recipe: None }).collect())
}

/// The region of [`regions_of`] that the cell point `p` picks. Where the cell was `kept` with the fill
/// the point may have left it since: then it is the nearest region, and true.
pub(crate) fn picked_region(regions: &[Traced], p: Vec3, kept: bool) -> Result<Option<(&Traced, bool)>> {
    if let [only] = regions {
        return Ok(Some((only, false)));
    }
    let at = region_at(regions.iter().map(|r| &r.body), p)?;
    Ok(at.filter(|(_, holds)| *holds || kept).and_then(|(i, holds)| Some((regions.get(i)?, !holds))))
}
