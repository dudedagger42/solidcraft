//! The cells of a network of curves: which closed loops it has, read from how its curves are joined
//! and not from where they lie.

use std::collections::{BTreeMap, HashSet, VecDeque};

/// A set of links, one bit each.
type Links = Vec<u64>;

/// One root's shortest ways: each node's distance, and the links that reach it by a shortest way.
struct Ways {
    distance: Vec<usize>,
    last: Vec<Vec<usize>>,
}

/// The cells of a network whose curves are `links`, each between two nodes: every closed loop that
/// passes no node twice and is not put together from shorter ones, where a loop is as long as it
/// has links. Two cells that share a side are both there, and the loop round the two is not; nor is
/// a loop that a link divides into two shorter ones. All faces of a box are there. Nothing depends
/// on lengths in space, so the cells stay the same while the nodes move.
///
/// Each loop is given by its links in the order it runs through them, from its lowest link along
/// the way that link runs; the loops are in the order of these lists. A link from a node to itself
/// is a loop, and so are two links between the same nodes; a side that several links can take is
/// taken by each in turn. Where parts of a long loop can be swapped for others of the same number
/// of links that run over other nodes, not each such swap is listed. `None` for more than
/// `most_links` links or `most_loops` loops.
#[must_use]
pub fn loop_cells(
    links: &[(usize, usize)],
    most_links: usize,
    most_loops: usize,
) -> Option<Vec<Vec<usize>>> {
    if links.len() > most_links {
        return None;
    }
    let mut loops: Vec<Vec<usize>> = Vec::new();
    // The links between each two nodes: the network is read with one of them.
    let mut sides: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (i, &(a, b)) in links.iter().enumerate() {
        if a == b {
            loops.push(vec![i]);
        } else {
            sides.entry((a.min(b), a.max(b))).or_default().push(i);
        }
    }
    if loops.len() > most_loops {
        return None;
    }
    for side in sides.values() {
        for (k, &i) in side.iter().enumerate() {
            loops.extend(side.iter().skip(k + 1).map(|&j| vec![i, j]));
        }
        if loops.len() > most_loops {
            return None;
        }
    }
    let ends: Vec<(usize, usize)> = sides.keys().copied().collect();
    let takes: Vec<&Vec<usize>> = sides.values().collect();
    for cell in cells_of_single_links(&ends, most_loops)? {
        let mut choices: Vec<Vec<usize>> = vec![Vec::new()];
        for i in members(&cell, ends.len()) {
            let side = takes.get(i)?;
            if loops.len() + choices.len() * side.len() > most_loops {
                return None;
            }
            choices = choices
                .iter()
                .flat_map(|chosen| {
                    side.iter().map(move |&link| {
                        let mut more = chosen.clone();
                        more.push(link);
                        more
                    })
                })
                .collect();
        }
        for chosen in choices {
            loops.push(in_order(chosen, links)?);
        }
    }
    loops.sort_unstable();
    Some(loops)
}

/// The cells of a network of the links `ends`, no two of them between the same nodes and none from
/// a node to itself, at most `most_loops`.
fn cells_of_single_links(ends: &[(usize, usize)], most_loops: usize) -> Option<Vec<Links>> {
    // The nodes under numbers of their own, so that a few high ones cost nothing.
    let mut nodes: Vec<usize> = ends.iter().flat_map(|&(a, b)| [a, b]).collect();
    nodes.sort_unstable();
    nodes.dedup();
    let place = |n: usize| nodes.binary_search(&n).unwrap_or(0);
    let ends: Vec<(usize, usize)> = ends.iter().map(|&(a, b)| (place(a), place(b))).collect();
    let count = nodes.len();
    let mut at: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (i, &(a, b)) in ends.iter().enumerate() {
        for n in [a, b] {
            if let Some(list) = at.get_mut(n) {
                list.push(i);
            }
        }
    }
    let ways: Vec<Ways> = (0..count).map(|root| ways_from(root, &ends, &at)).collect();
    // A cell meets itself across from each of its nodes, in a link or in a node: so each is two
    // shortest ways from a root and one link more, or two that reach the same node.
    let mut meetings: Vec<(usize, usize, usize, Option<usize>)> = Vec::new();
    for (root, way) in ways.iter().enumerate() {
        let far = |n: usize| way.distance.get(n).copied().filter(|&d| d < usize::MAX);
        for (i, &(a, b)) in ends.iter().enumerate() {
            if let (Some(d), Some(e)) = (far(a), far(b))
                && d == e
            {
                meetings.push((2 * d + 1, root, i, None));
            }
        }
        for (n, last) in way.last.iter().enumerate() {
            let Some(d) = far(n) else { continue };
            for (k, &i) in last.iter().enumerate() {
                meetings.extend(last.iter().skip(k + 1).map(|&j| (2 * d, root, i, Some(j))));
            }
        }
    }
    meetings.sort_unstable();
    // The pieces of the network that hang together: each has one loop fewer than links to spare.
    let own = |(root, way): &(usize, &Ways)| {
        way.distance.iter().position(|&d| d < usize::MAX) == Some(*root)
    };
    let pieces = ways.iter().enumerate().filter(own).count();
    let independent = (ends.len() + pieces).saturating_sub(count);
    let words = ends.len().div_ceil(64);
    // By its lowest link, each loop kept so far that is no sum of others.
    let mut kept: Vec<Option<Links>> = vec![None; ends.len()];
    let mut rank = 0;
    let mut cells: Vec<Links> = Vec::new();
    let mut seen: HashSet<Links> = HashSet::new();
    for same_length in meetings.chunk_by(|x, y| x.0 == y.0) {
        if rank >= independent {
            break;
        }
        let mut found: Vec<Links> = Vec::new();
        for &(_, root, i, j) in same_length {
            let Some(way) = ways.get(root) else { continue };
            let Some(set) = met(way, &ends, root, i, j, words) else {
                continue;
            };
            // Only against the shorter loops: those of the same length are cells side by side.
            if seen.insert(set.clone()) && left_over(&kept, set.clone()).is_some() {
                cells.push(set.clone());
                found.push(set);
            }
            if cells.len() > most_loops {
                return None;
            }
        }
        for set in found {
            if let Some(rest) = left_over(&kept, set)
                && let Some(slot) = lowest(&rest).and_then(|low| kept.get_mut(low))
            {
                *slot = Some(rest);
                rank += 1;
            }
        }
    }
    Some(cells)
}

/// The shortest ways from `root` over the links `ends`, those at each node in `at`.
fn ways_from(root: usize, ends: &[(usize, usize)], at: &[Vec<usize>]) -> Ways {
    let mut distance = vec![usize::MAX; at.len()];
    let mut last: Vec<Vec<usize>> = vec![Vec::new(); at.len()];
    if let Some(d) = distance.get_mut(root) {
        *d = 0;
    }
    let mut next = VecDeque::from([root]);
    while let Some(n) = next.pop_front() {
        let Some(&here) = distance.get(n) else {
            continue;
        };
        for &i in at.get(n).into_iter().flatten() {
            let Some(m) = across(ends, i, n) else {
                continue;
            };
            let Some(there) = distance.get_mut(m) else {
                continue;
            };
            if *there == usize::MAX {
                *there = here + 1;
                next.push_back(m);
            }
            if *there == here + 1
                && let Some(list) = last.get_mut(m)
            {
                list.push(i);
            }
        }
    }
    Ways { distance, last }
}

/// The node at the other end of link `i` from `n`.
fn across(ends: &[(usize, usize)], i: usize, n: usize) -> Option<usize> {
    let &(a, b) = ends.get(i)?;
    Some(if a == n { b } else { a })
}

/// The links of the loop from `root` whose two sides meet in link `i`, or, with `j`, in the node
/// that `i` and `j` both reach. `None` when the sides share more than the root.
fn met(
    way: &Ways,
    ends: &[(usize, usize)],
    root: usize,
    i: usize,
    j: Option<usize>,
    words: usize,
) -> Option<Links> {
    let &(a, b) = ends.get(i)?;
    let mut set = vec![0u64; words];
    let mut passed = HashSet::new();
    let sides = match j {
        None => [a, b],
        Some(j) => {
            // The node both reach is the end of `i` that lies farther out.
            let far = |n: usize| way.distance.get(n).copied();
            let top = if far(a)? > far(b)? { a } else { b };
            passed.insert(top);
            put(&mut set, j);
            [across(ends, i, top)?, across(ends, j, top)?]
        }
    };
    put(&mut set, i);
    for mut n in sides {
        while n != root {
            if !passed.insert(n) {
                return None;
            }
            let &by = way.last.get(n)?.first()?;
            put(&mut set, by);
            n = across(ends, by, n)?;
        }
    }
    Some(set)
}

/// Puts link `i` into `set`.
fn put(set: &mut [u64], i: usize) {
    if let Some(word) = set.get_mut(i / 64) {
        *word |= 1 << (i % 64);
    }
}

/// The lowest link in `set`.
fn lowest(set: &[u64]) -> Option<usize> {
    let k = set.iter().position(|&word| word != 0)?;
    let bit = set.get(k)?.trailing_zeros();
    Some(k * 64 + usize::try_from(bit).ok()?)
}

/// What is left of `set` once the loops in `kept` are taken out of it, each link that two loops
/// share cancelling. `None` when it is a sum of them.
fn left_over(kept: &[Option<Links>], mut set: Links) -> Option<Links> {
    loop {
        let low = lowest(&set)?;
        let Some(Some(other)) = kept.get(low) else {
            return Some(set);
        };
        for (word, by) in set.iter_mut().zip(other) {
            *word ^= by;
        }
    }
}

/// The links in `set`, of `count`, from the lowest.
fn members(set: &[u64], count: usize) -> Vec<usize> {
    let has = |i: &usize| {
        set.get(i / 64)
            .is_some_and(|word| word & (1 << (i % 64)) != 0)
    };
    (0..count).filter(has).collect()
}

/// The links `left` of one loop in the order it runs through them, from the lowest along its way.
fn in_order(mut left: Vec<usize>, links: &[(usize, usize)]) -> Option<Vec<usize>> {
    left.sort_unstable();
    let first = left.first().copied()?;
    left.remove(0);
    let &(start, mut here) = links.get(first)?;
    let mut order = vec![first];
    while here != start {
        let joins = |&i: &usize| links.get(i).is_some_and(|&(a, b)| a == here || b == here);
        let next = left.remove(left.iter().position(joins)?);
        here = across(links, next, here)?;
        order.push(next);
    }
    left.is_empty().then_some(order)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(links: &[(usize, usize)]) -> Vec<Vec<usize>> {
        loop_cells(links, 400, 1000).expect("within the limits")
    }

    #[test]
    fn two_cells_that_share_a_side_are_both_there_and_the_loop_round_them_is_not() {
        // Nodes 0 1 2 over 3 4 5; the side 1-4 is shared.
        let links = [(0, 1), (1, 4), (4, 3), (3, 0), (1, 2), (2, 5), (5, 4)];
        assert_eq!(cells(&links), vec![vec![0, 1, 2, 3], vec![1, 6, 5, 4]]);
        // Drawn the other way, the shared side turns the second loop round.
        let links = [(0, 1), (4, 1), (4, 3), (3, 0), (1, 2), (2, 5), (5, 4)];
        assert_eq!(cells(&links), vec![vec![0, 1, 2, 3], vec![1, 4, 5, 6]]);
    }

    #[test]
    fn a_link_across_a_loop_leaves_only_the_two_parts() {
        let links = [(0, 1), (1, 2), (2, 3), (3, 0), (0, 2)];
        assert_eq!(cells(&links), vec![vec![0, 1, 4], vec![2, 3, 4]]);
        // A triangle on one side of a quad leaves the quad.
        let links = [(0, 1), (1, 2), (2, 3), (3, 0), (0, 4), (4, 1)];
        assert_eq!(cells(&links), vec![vec![0, 1, 2, 3], vec![0, 5, 4]]);
    }

    #[test]
    fn a_box_has_all_six_faces() {
        let mut links: Vec<(usize, usize)> = Vec::new();
        for n in 0..8 {
            links.extend(
                [1, 2, 4]
                    .iter()
                    .filter(|&bit| n & bit == 0)
                    .map(|bit| (n, n | bit)),
            );
        }
        let faces = cells(&links);
        assert_eq!((links.len(), faces.len()), (12, 6));
        assert!(faces.iter().all(|face| face.len() == 4));
    }

    #[test]
    fn every_cell_of_a_grid_and_the_rims_of_a_tube() {
        // 9 by 7 cells, node numbers far apart.
        let node = |x: usize, y: usize| 1000 * x + y;
        let mut links = Vec::new();
        for x in 0..=9 {
            for y in 0..=7 {
                links.extend((x < 9).then(|| (node(x, y), node(x + 1, y))));
                links.extend((y < 7).then(|| (node(x, y), node(x, y + 1))));
            }
        }
        let grid = cells(&links);
        assert_eq!(grid.len(), 63);
        assert!(grid.iter().all(|cell| cell.len() == 4));
        // Six round, three high: 18 cells, and the open ends as well as each ring between them.
        let mut links = Vec::new();
        for x in 0..6 {
            for y in 0..=3 {
                links.push((node(x, y), node((x + 1) % 6, y)));
                links.extend((y < 3).then(|| (node(x, y), node(x, y + 1))));
            }
        }
        let tube = cells(&links);
        assert_eq!(tube.iter().filter(|cell| cell.len() == 4).count(), 18);
        for y in 0..=3 {
            let ring = |cell: &&Vec<usize>| {
                cell.len() == 6
                    && cell
                        .iter()
                        .all(|&i| links[i].0 % 1000 == y && links[i].1 % 1000 == y)
            };
            assert_eq!(tube.iter().filter(ring).count(), 1, "ring {y}");
        }
    }

    #[test]
    fn links_between_the_same_nodes_and_to_the_same_node() {
        // Three ways between two nodes: each two of them close a loop.
        assert_eq!(
            cells(&[(0, 1), (0, 1), (1, 0)]),
            vec![vec![0, 1], vec![0, 2], vec![1, 2]]
        );
        let two_each = [(0, 1), (1, 9), (0, 2), (2, 9), (0, 3), (3, 9)];
        assert_eq!(cells(&two_each).len(), 3);
        assert_eq!(cells(&[(4, 4), (4, 5), (5, 6)]), vec![vec![0]]);
        // Two loops that meet in one node, and two apart.
        let eight = [(0, 1), (1, 2), (2, 0), (2, 3), (3, 4), (4, 2)];
        assert_eq!(cells(&eight), vec![vec![0, 1, 2], vec![3, 4, 5]]);
        let apart = [(0, 1), (1, 2), (2, 0), (7, 8), (8, 9), (9, 7)];
        assert_eq!(cells(&apart), vec![vec![0, 1, 2], vec![3, 4, 5]]);
        assert!(cells(&[]).is_empty() && cells(&[(0, 1), (1, 2)]).is_empty());
    }

    #[test]
    fn a_side_of_two_links_is_taken_by_each() {
        // A vault: a chord and an arch at each end, and the two lines between them. Its floor, its
        // roof and the two loops of a chord and the other end's arch, whatever was drawn first.
        let (chord, arch, rail) = ([(0, 1), (2, 3)], [(1, 0), (3, 2)], [(0, 2), (1, 3)]);
        for (k, parts) in [
            [chord, arch, rail],
            [arch, chord, rail],
            [rail, chord, arch],
        ]
        .iter()
        .enumerate()
        {
            let found = cells(&parts.concat());
            let four = found.iter().filter(|cell| cell.len() == 4).count();
            assert_eq!((found.len(), four), (6, 4), "order {k}");
            for (one, other) in [(chord, arch), (arch, chord)] {
                let whole = |cell: &&Vec<usize>| {
                    let ends: Vec<_> = cell.iter().map(|&i| parts.concat()[i]).collect();
                    one.iter().all(|e| ends.contains(e)) && !other.iter().any(|e| ends.contains(e))
                };
                assert_eq!(found.iter().filter(whole).count(), 1, "order {k}");
            }
        }
        // Every choice counts against the limit.
        assert_eq!(loop_cells(&[chord, arch, rail].concat(), 6, 5), None);
        assert!(loop_cells(&[chord, arch, rail].concat(), 6, 6).is_some());
    }

    #[test]
    fn past_the_limits_there_is_no_answer() {
        let links = [(0, 1), (1, 2), (2, 0)];
        assert_eq!(loop_cells(&links, 2, 10), None);
        assert_eq!(loop_cells(&links, 3, 0), None);
        assert_eq!(loop_cells(&[(0, 0), (1, 1)], 2, 1), None);
        assert_eq!(loop_cells(&links, 3, 1), Some(vec![vec![0, 1, 2]]));
    }
}
