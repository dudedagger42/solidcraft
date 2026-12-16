//! A Circular Pattern of features about a typed axis (an origin and a direction, no picked edge,
//! face or construction axis) saves `frames`: where the frame each source feature is kept in
//! stood, in the pattern's frame, when the pattern was made. The axis was typed there, so it goes
//! with a source whose component is moved or turned afterwards, and the copies stay with it.
//!
//! Older designs have no `frames` and keep the axis where it was typed in the pattern's frame, as
//! before. A pattern whose sources are all kept in its own frame saves none. The last release
//! opens a design that has them with a newer-format warning and keeps the pattern about the axis
//! as typed, and keeps unknown data when saving.
