//! A sketch Rectangular Pattern direction can run from a start to an end point: the pattern's
//! `start` / `end` (`start2` / `end2`) hold the point ids, and each copy's `pattern_point`
//! relation lists `spans`, its share of the live distance between them, so the copies follow
//! both points. The relation's `offset` still holds the whole displacement as last solved (each
//! span's `at` is the share it includes), and `spacing` / `spacing2` keep the spacing it came to.
//! Older designs need no rewriting: they have neither. The last release warns about the newer
//! format number, reads the offsets and shows the copies where they were saved, as a Quantity and
//! Spacing pattern that no longer follows the points, and drops the start, end and spans when it
//! saves.
