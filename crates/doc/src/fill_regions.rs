//! The connected regions a Boundary Fill can fill (#45599).

use crate::Result;
use crate::lineage::{Lineage, Traced};
use cad_values::Vec3;
use solidcraft_kernel::{self as kernel, Body, BoolOp};

/// The separate regions inside each of `bodies` that `inside` marks and outside the others, each a
/// closed solid. A region with a cavity is one region. Empty when no body is marked or nothing is
/// left.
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
    Ok(cell.lumps()?)
}

/// The connected regions of a cell as it was built, each with its share of the cell's lineage. A
/// cell in one piece is itself.
pub(crate) fn regions_of(cell: Traced) -> Result<Vec<Traced>> {
    let lumps = cell.body.lumps()?;
    if lumps.len() < 2 {
        return Ok(vec![cell]);
    }
    let lineages = Lineage::lumps(&cell.body, cell.lineage.as_ref(), &lumps);
    Ok(lumps.into_iter().zip(lineages).map(|(body, lineage)| Traced { body, lineage, recipe: None }).collect())
}

/// The region of [`regions_of`] that holds `p`, a point inside the cell.
pub(crate) fn region_holding(regions: &[Traced], p: Vec3) -> Option<&Traced> {
    match regions {
        [only] => Some(only),
        _ => regions.iter().find(|r| matches!(r.body.classify_point(p), Ok(kernel::PointClass::Inside))),
    }
}
