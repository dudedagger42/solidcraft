//! The triangles of a body's reference mesh in a tree, for a body that many points are looked up on
//! (#39557: a converted design can have thousands of face appearances stored by point).

use std::sync::{Arc, Mutex};

use solidcraft_geom::Mesh;
use solidcraft_geom::compare::TriangleTree;

/// How many lookups scan the mesh before the tree is made: a few picks don't pay for it.
const SCANNED: u32 = 8;

/// The tree of one mesh, made once enough points were looked up on it.
#[derive(Debug, Default)]
pub(crate) struct NearTriangles(Mutex<Option<Kept>>);

struct Kept {
    /// The mesh the lookups were on: a body given another mesh starts anew.
    mesh: Arc<Mesh>,
    asked: u32,
    tree: Option<Arc<TriangleTree>>,
}

impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kept").field("asked", &self.asked).field("tree", &self.tree.is_some()).finish_non_exhaustive()
    }
}

impl NearTriangles {
    /// The tree of `mesh` for one more lookup on it; `None` while a scan is as good.
    pub(crate) fn tree(&self, mesh: &Arc<Mesh>) -> Option<Arc<TriangleTree>> {
        let mut kept = self.0.lock().ok()?;
        let kept = match &mut *kept {
            Some(kept) if Arc::ptr_eq(&kept.mesh, mesh) => kept,
            other => other.insert(Kept { mesh: mesh.clone(), asked: 0, tree: None }),
        };
        kept.asked = kept.asked.saturating_add(1);
        if kept.asked <= SCANNED {
            return None;
        }
        Some(kept.tree.get_or_insert_with(|| Arc::new(TriangleTree::new(mesh))).clone())
    }

    /// The bytes the tree holds, for the evaluation cache's budget (the mesh is counted by itself).
    pub(crate) fn heap_bytes(&self) -> usize {
        self.0.lock().ok().and_then(|kept| kept.as_ref()?.tree.as_ref().map(|tree| tree.heap_bytes())).unwrap_or(0)
    }
}
