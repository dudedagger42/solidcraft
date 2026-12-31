//! An extrude that ends To Object or starts From Object may save a `path` with an entry of its
//! `picked_placements`: the occurrence path of the placement that was picked, when it is not the
//! component's first one (#45683). Older designs have none and need no transformation: every entry
//! stands for the first placement, as it did. The last release warns about the newer format, opens
//! what it can read, measures against the saved placement as this one does, and pins the first
//! placement again when the part is moved.
