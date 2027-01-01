//! A Boundary Fill saves that each of its points fills one connected region (`one_region`, #45599):
//! two regions inside the same tools that do not touch are two cells, and a point fills the one it
//! is in. Older designs have no such field: there a point still fills every region inside the same
//! tools as one body, as when they were saved, until Edit Feature or `timeline.redefine` makes the fill
//! again; `timeline.edit` leaves it. The dialog then ticks every region it filled, each a body of its
//! own from then on, so a later feature that names the old body acts on the first of them. A fill with
//! planes always went by the region, with the field or without it. The last release warns about the
//! newer format number, opens the design and leaves the field out of account, so a point fills every
//! such region.
