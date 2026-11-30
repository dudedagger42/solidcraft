//! A Rectangular Pattern direction can run from a start to an end: `distance1` / `distance2` is
//! `start_end`, and `start1` / `end1` (`start2` / `end2`) hold the references, found again on each
//! evaluation; the count is `count1` / `count2`, and `spacing1` / `spacing2` keep the spacing it
//! came to when the pattern was made. Older designs need no rewriting: they have no `start_end`
//! direction and no references. The last release warns about the newer format number and keeps
//! the pattern on the timeline as a feature it can't read, saved back as it came.
