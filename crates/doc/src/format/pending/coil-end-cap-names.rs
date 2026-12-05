//! A coil's flat ends save as `F<feature>:start` and `F<feature>:end`, also where a cut or a
//! join leaves them in another body. A design saved before this named them by number
//! (`F<feature>:face:<k>`), as the coil's swept faces still are. A coil that is a body of its
//! own still answers to those numbers. The `F<feature>:coil` synonym identifies a coil's end in
//! a cached model. The new role stays out of neighbouring faces' piece names. Patterned and
//! mirrored copies of a coil cut are not recovered by their old numbers.
//! For an end a cut or a join left in another body, an older design's saved point identifies
//! the face, edge, or vertex it picked.
//! The last release warns about the newer format and preserves names it cannot resolve.
