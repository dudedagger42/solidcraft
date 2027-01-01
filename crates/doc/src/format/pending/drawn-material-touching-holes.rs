//! A solid feature made or picked now saves its default profiles as
//! `{"type": "drawn_material_touching"}`, in which a loop that only touches the outline around it
//! from inside is a hole, as one that stays clear of it is (#45770). A design that holds
//! `{"type": "drawn_material_filled"}`, `{"type": "drawn_material"}` or every profile keeps such a
//! hole filled, as it was built. The last release warns about the newer format number, opens the
//! design and keeps a feature with such a pick as a feature it can't read.
