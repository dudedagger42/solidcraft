//! A feature's count, angle or other input that puts a bare number beside a length, an area or a
//! volume (`if(gt(w, 2), 6, 3)`) has one value: the one its feature is built with, in the default
//! units (mm, mm², mm³; a length input's own lengths stay in the design's unit). What refers to it
//! by name (`d4 * 1 in`) read those numbers in the design's units, and could get another value
//! (#39395). Nothing new is saved, and no design is rewritten: a design in millimetres reads as
//! before, and so does the feature with the input. In an older design in other units, what refers
//! to such an input takes the new value: its saved model shows first, the open says which bodies
//! came out differently, and Undo shows the rebuilt ones. One saved without its model shows the
//! rebuilt ones at once. The last release warns about the newer format number and reads the
//! reference as it did.
