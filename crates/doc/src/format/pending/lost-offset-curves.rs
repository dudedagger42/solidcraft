//! A sketch saves `lost_offset_curves` once a chain offset has lost curves at a distance with no room
//! for them, such as a slot that closes (#41904): for each such offset one of the curves it has now
//! (`offset`), and for each curve it lost its id, its form (`line`, `arc` or `spline`) and where the
//! stretch of the outline it came from starts and ends (`from` and `to`: which source of the offset,
//! which piece of that source and how far along the piece, 0 to 1), and its `line_type`
//! (`construction`, `centerline`, `infinite`; none of them for a normal line) where the rest of the
//! offset had another. A curve that returns on that stretch gets the id and such a line type back, so
//! features on it find it again, and its entry goes. Where a distance splits one curve in two, the
//! entry of the second part stays while the curve is whole.
//!
//! An older design has none and opens, rebuilds and saves as before; curves lost before it was saved
//! come back under new ids, as they did. The last release (0.74.0) warns about the newer format
//! number, opens the design with all its geometry and keeps the field through a save; it refuses a
//! distance at which the offset has other curves, as it did without the field. An id it has given to
//! another curve is not taken back from that one.
