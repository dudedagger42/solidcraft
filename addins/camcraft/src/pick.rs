//! Which of CamCraft's faces is the face the user picked in SolidCraft.
//!
//! The two programs name faces differently, so a flat face is matched by its outward normal, its
//! area and its bounds. Exactly one match is a pick; anything else is refused. The host sends no
//! plane, so the face is measured from its triangles.

use craft_addin::Value;
use craft_addin::craft_channel::design::Body;

/// Vertices of a flat face lie this close to its plane, in mm.
const FLAT: f64 = 1e-3;
/// Cosine of the largest angle between two normals that count as the same (about 0.1 degree).
pub const SAME_WAY: f64 = 0.999_998;
/// Bounds may differ this much, in mm: both programs put a curved edge into short lines.
const BOUNDS: f64 = 0.05;
/// Areas may differ by this part, for the same reason, and by this much, in mm2.
const AREA_PART: f64 = 0.01;
const AREA: f64 = 0.01;

#[derive(Debug, Clone, PartialEq)]
pub struct FlatFace {
    pub normal: [f64; 3],
    pub area: f64,
    pub min: [f64; 3],
    pub max: [f64; 3],
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    let ([ax, ay, az], [bx, by, bz]) = (a, b);
    [ax - bx, ay - by, az - bz]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    let ([ax, ay, az], [bx, by, bz]) = (a, b);
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn vertex(body: &Body, index: u32) -> Option<[f64; 3]> {
    let at = usize::try_from(index).ok()?.checked_mul(3)?;
    body.positions.get(at..at.checked_add(3)?)?.try_into().ok()
}

/// Measures one face of a body, or says why it cannot be a pocket floor.
pub fn measure(body: &Body, face: u32) -> Result<FlatFace, String> {
    let mut corners: Vec<[f64; 3]> = Vec::new();
    // The sum of the triangles' cross products points outwards and is twice the area long.
    let mut sum = [0.0; 3];
    let mut twice_area = 0.0;
    for (&[a, b, c], _) in body.triangles.as_chunks::<3>().0.iter().zip(&body.tri_face).filter(|(_, f)| **f == face) {
        let (Some(a), Some(b), Some(c)) = (vertex(body, a), vertex(body, b), vertex(body, c)) else {
            return Err("The picked face's triangles are broken.".into());
        };
        let n = cross(sub(b, a), sub(c, a));
        for (s, x) in sum.iter_mut().zip(n) {
            *s += x;
        }
        twice_area += dot(n, n).sqrt();
        corners.extend([a, b, c]);
    }
    let Some(&first) = corners.first() else {
        return Err("The picked face is not part of the design any more. Pick it again.".into());
    };
    let length = dot(sum, sum).sqrt();
    if length.is_nan() || length < 1e-9 {
        return Err("The picked face has no area. Pick a flat face.".into());
    }
    let normal = sum.map(|x| x / length);
    let flat = corners.iter().all(|p| dot(sub(*p, first), normal).abs() <= FLAT) && twice_area <= length * (1.0 + 1e-6);
    if !flat {
        return Err("The picked face is not flat. Pick the flat floor of a pocket.".into());
    }
    let (mut min, mut max) = (first, first);
    for p in &corners {
        for ((lo, hi), x) in min.iter_mut().zip(max.iter_mut()).zip(p) {
            *lo = lo.min(*x);
            *hi = hi.max(*x);
        }
    }
    Ok(FlatFace { normal, area: length / 2.0, min, max })
}

fn triple(v: Option<&Value>) -> Option<[f64; 3]> {
    let a = v?.as_array()?;
    let numbers: Vec<f64> = a.iter().filter_map(Value::as_f64).collect();
    if a.len() == 3 { numbers.try_into().ok() } else { None }
}

fn same(face: &FlatFace, row: &Value) -> bool {
    let bounds = row.get("bounds");
    let (Some(normal), Some(area), Some(min), Some(max)) = (
        // Null where CamCraft cannot tell the outside: such a face never matches.
        triple(row.get("normal")),
        row.get("area").and_then(Value::as_f64),
        triple(bounds.and_then(|b| b.get("min"))),
        triple(bounds.and_then(|b| b.get("max"))),
    ) else {
        return false;
    };
    let close = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() <= BOUNDS);
    dot(normal, face.normal) >= SAME_WAY && (area - face.area).abs() <= AREA + AREA_PART * face.area && close(min, face.min) && close(max, face.max)
}

/// The id of the one face of a `list_features` answer that is `face`.
pub fn find(face: &FlatFace, features: &Value) -> Result<String, String> {
    let Some(rows) = features.get("faces").and_then(Value::as_array) else {
        return Err("CamCraft listed no faces for the part.".into());
    };
    // A shortened list could hide a second match.
    let total = features.get("faces_total").and_then(Value::as_u64);
    if features.get("truncated").and_then(Value::as_bool) == Some(true) || total.is_some_and(|t| t > rows.len() as u64) {
        return Err("The part has more flat faces than CamCraft lists at once, so the picked face cannot be matched for certain.".into());
    }
    let mut found = rows.iter().filter(|r| same(face, r)).filter_map(|r| r.get("id").and_then(Value::as_str));
    match (found.next(), found.next()) {
        (Some(id), None) => Ok(id.to_owned()),
        (None, _) => Err(
            "No face of the part in CamCraft matches the picked face. Import the part again if the design changed, then pick the pocket floor again."
                .into(),
        ),
        (Some(_), Some(_)) => {
            Err("More than one face of the part in CamCraft matches the picked face, so the add-in will not choose. Pick a different face.".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_addin::craft_channel::design::Face;
    use craft_addin::json;

    /// A 20 x 10 floor at z = 5 as face 0, and a bent face 1.
    fn body() -> Body {
        let positions = vec![0., 0., 5., 20., 0., 5., 20., 10., 5., 0., 10., 5., 0., 20., 9.];
        Body {
            name: "Part".into(),
            revision: 1,
            normals: vec![0.0; positions.len()],
            positions,
            triangles: vec![0, 1, 2, 0, 2, 3, 0, 1, 2, 3, 2, 4],
            tri_face: vec![0, 0, 1, 1],
            faces: vec![Face { name: "floor".into(), plane_normal: None }, Face { name: "bent".into(), plane_normal: None }],
        }
    }

    fn row(id: &str, z: f64, normal: Value) -> Value {
        json!({"id": id, "normal": normal, "area": 200.0, "bounds": {"min": [0.0, 0.0, z], "max": [20.0, 10.0, z]}})
    }

    #[test]
    fn a_flat_face_is_measured_from_its_triangles() {
        let f = measure(&body(), 0).unwrap();
        assert_eq!(f, FlatFace { normal: [0.0, 0.0, 1.0], area: 200.0, min: [0.0, 0.0, 5.0], max: [20.0, 10.0, 5.0] });
        assert!(measure(&body(), 1).unwrap_err().contains("not flat"));
        assert!(measure(&body(), 7).unwrap_err().contains("Pick it again"));
    }

    #[test]
    fn exactly_one_match_or_a_refusal() {
        let f = measure(&body(), 0).unwrap();
        let (up, down) = (json!([0.0, 0.0, 1.0]), json!([0.0, 0.0, -1.0]));
        let others = [row("face:0x1", 5.0, down), row("face:0x2", 4.0, up.clone()), row("face:0x3", 5.0, Value::Null)];
        let mut faces = others.to_vec();
        assert!(find(&f, &json!({ "faces": faces })).unwrap_err().contains("No face"));
        faces.push(row("face:0x4", 5.01, up.clone()));
        assert_eq!(find(&f, &json!({ "faces": faces, "faces_total": 4 })).unwrap(), "face:0x4");
        assert!(find(&f, &json!({ "faces": faces, "faces_total": 9 })).unwrap_err().contains("for certain"));
        assert!(find(&f, &json!({ "faces": faces, "truncated": true })).unwrap_err().contains("for certain"));
        faces.push(row("face:0x5", 5.0, up));
        assert!(find(&f, &json!({ "faces": faces })).unwrap_err().contains("More than one"));
    }
}
