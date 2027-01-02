//! A joint origin midway between two faces (`between_faces`) saves `turned` (#46899): its z is the
//! normal of the face whose name comes first in the order of their text, not second. It is set
//! where the faces got new names that sort the other way, as on a copy, so that the part stays as it
//! was; an origin that is not turned saves nothing. Older designs have none, and z is on the second
//! name as before. The last release warns about the newer format number, opens the design without
//! the mark and puts z on the second name; it keeps the field when saving.
