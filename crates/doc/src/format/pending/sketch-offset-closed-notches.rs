//! A sketch offset can save the lines of the notches it closed over in `left_out`, beside the arcs
//! its distance used up, so that it can place the copies beside a notch and tell when the notch has
//! room for a copy again. Older designs have none and need no step: such an offset was refused. The
//! last release warns about the newer format and keeps the field, but can't place copies that go on
//! in one line across a notch, and says that the offset curves no longer meet.
