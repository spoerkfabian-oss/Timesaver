//! The flame graph: zones with the same path of names, added up.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::ops::Range;

use trace_format::StringId;

use crate::stats::duration_within;
use crate::{Thread, TimeRange, Trace};

/// A flame graph as a flat list of bars.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flame {
    /// All bars. A bar comes directly before the bars inside it (depth-first order). Bars next to
    /// each other are sorted by time, longest first.
    pub bars: Vec<FlameBar>,
    /// Time of all outermost bars together.
    pub total: u64,
    /// How many bars lie on top of each other at most.
    pub depths: u32,
}

/// Zones with the same name inside zones with the same names, over all threads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlameBar {
    /// The name, as a [`group`](crate::Name::group).
    pub name: StringId,
    /// How many bars are around it.
    pub depth: u32,
    /// Where it begins, in nanoseconds from the left edge.
    pub start: u64,
    /// Time in these zones, including the zones inside them.
    pub total: u64,
    /// Time in these zones without the zones inside them.
    pub self_time: u64,
    /// How many zones there were.
    pub count: u64,
    /// The position of the bar around it.
    pub parent: Option<usize>,
    /// The position after the last bar inside it. The bars inside are those from the next
    /// position up to here.
    pub end: usize,
    /// How many bars lie on top of each other at most, from the outermost one down to the
    /// deepest one inside this bar.
    pub depths: u32,
}

impl Flame {
    /// Adds up the zones within `range`. Zones that stick out count only with their part inside.
    pub fn new(trace: &Trace, range: TimeRange) -> Self {
        let mut tree = Tree::default();
        for thread in &trace.threads {
            tree.add(trace, thread, range);
        }
        tree.into_flame(trace)
    }
}

/// Zones with the same path of names.
struct Node {
    name: StringId,
    parent: Option<usize>,
    total: u64,
    count: u64,
    /// Where the nodes inside it are in the sorted list.
    inner: Range<usize>,
}

#[derive(Default)]
struct Tree {
    nodes: Vec<Node>,
    /// The node for each name inside each node.
    positions: HashMap<(Option<usize>, StringId), usize>,
}

impl Tree {
    fn add(&mut self, trace: &Trace, thread: &Thread, range: TimeRange) {
        // The zones around the current one: their depth and node.
        let mut outer: Vec<(u32, usize)> = Vec::new();
        let begun = thread.zones.partition_point(|zone| zone.start < range.end);
        for zone in thread.zones.iter().take(begun) {
            let Some(duration) = duration_within(zone, range) else {
                continue;
            };
            while outer.pop_if(|(depth, _)| *depth >= zone.depth).is_some() {}
            let parent = outer.last().map(|&(_, node)| node);
            let name = trace.name(zone.name).group;
            let nodes = &mut self.nodes;
            let position = *self.positions.entry((parent, name)).or_insert_with(|| {
                nodes.push(Node {
                    name,
                    parent,
                    total: 0,
                    count: 0,
                    inner: 0..0,
                });
                nodes.len() - 1
            });
            let node = &mut nodes[position];
            node.total = node.total.saturating_add(duration);
            node.count += 1;
            outer.push((zone.depth, position));
        }
    }

    fn into_flame(self, trace: &Trace) -> Flame {
        let mut nodes = self.nodes;
        // Nodes with the same parent are next to each other, the longest first.
        let mut order: Vec<usize> = (0..nodes.len()).collect();
        order.sort_unstable_by(|&a, &b| {
            let (a, b) = (&nodes[a], &nodes[b]);
            let by_time = (a.parent, Reverse(a.total)).cmp(&(b.parent, Reverse(b.total)));
            by_time
                .then_with(|| trace.name(a.name).text.cmp(&trace.name(b.name).text))
                .then_with(|| a.name.cmp(&b.name))
        });
        let mut outermost = 0;
        for (position, &node) in order.iter().enumerate() {
            match nodes[node].parent {
                None => outermost = position + 1,
                Some(parent) => {
                    let inner = &mut nodes[parent].inner;
                    if inner.end == 0 {
                        inner.start = position;
                    }
                    inner.end = position + 1;
                }
            }
        }

        let mut flame = Flame {
            bars: Vec::with_capacity(nodes.len()),
            ..Flame::default()
        };
        // Nodes to place and the bars around them, the next one last. Not a recursive function,
        // because the nesting can be deeper than the stack.
        let mut waiting: Vec<(usize, Option<usize>)> = Vec::new();
        waiting.extend(order[..outermost].iter().rev().map(|&node| (node, None)));
        while let Some((node, parent)) = waiting.pop() {
            let position = flame.bars.len();
            let node = &nodes[node];
            waiting.extend(
                order[node.inner.clone()]
                    .iter()
                    .rev()
                    .map(|&inner| (inner, Some(position))),
            );
            let bar = flame.place(node, parent);
            flame.bars.push(bar);
        }
        flame.measure();
        flame
    }
}

impl Flame {
    /// Makes a bar to the right of those already inside `parent`.
    fn place(&mut self, node: &Node, parent: Option<usize>) -> FlameBar {
        // Sums that were too large for a number could stick out; `min` keeps them inside.
        let (depth, start, total) = match parent {
            Some(parent) => {
                let parent = &mut self.bars[parent];
                let start = parent.start + (parent.total - parent.self_time);
                let total = node.total.min(parent.self_time);
                parent.self_time -= total;
                (parent.depth + 1, start, total)
            }
            None => {
                let start = self.total;
                let total = node.total.min(u64::MAX - start);
                self.total += total;
                (0, start, total)
            }
        };
        FlameBar {
            name: node.name,
            depth,
            start,
            total,
            self_time: total,
            count: node.count,
            parent,
            end: self.bars.len() + 1,
            depths: depth + 1,
        }
    }

    /// Finds out how far the contents of each bar reach.
    fn measure(&mut self) {
        // Backwards, so that everything inside a bar is done before the bar.
        for position in (0..self.bars.len()).rev() {
            let FlameBar {
                parent,
                end,
                depths,
                ..
            } = self.bars[position];
            self.depths = self.depths.max(depths);
            if let Some(parent) = parent {
                let parent = &mut self.bars[parent];
                parent.end = parent.end.max(end);
                parent.depths = parent.depths.max(depths);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TraceBuilder;
    use crate::demo::{DemoConfig, write_demo};
    use crate::stats::top_consumers;
    use trace_format::{
        Chunk, Ending, Event, EventBlock, EventKind, StringDef, ThreadId, Timestamp,
    };

    /// Builds one thread from (time, zone begin or end). Letters are names.
    fn trace(threads: &[&[(u64, Option<char>)]]) -> Trace {
        let mut builder = TraceBuilder::default();
        let strings = ('A'..='E').map(|letter| StringDef {
            id: id(letter),
            text: letter.to_string(),
            color: None,
        });
        builder.add(Chunk::Strings(strings.collect())).unwrap();
        for (thread, events) in threads.iter().enumerate() {
            let events = events.iter().map(|&(time, begin)| Event {
                time: Timestamp(time),
                kind: begin.map_or(EventKind::ZoneEnd, |name| EventKind::ZoneBegin {
                    name: id(name),
                }),
            });
            let block = EventBlock {
                thread: ThreadId(thread as u32),
                dropped: 0,
                events: events.collect(),
            };
            builder.add(Chunk::Events(block)).unwrap();
        }
        builder.finish(Ending::Clean)
    }

    /// Ids run against the alphabet, so that sorting by id and by text differ.
    fn id(letter: char) -> StringId {
        StringId(100 - letter as u32)
    }

    fn whole(trace: &Trace) -> Flame {
        checked(Flame::new(trace, trace.range()))
    }

    /// Checks what is true for every flame graph.
    fn checked(flame: Flame) -> Flame {
        let mut self_time = 0;
        for (position, bar) in flame.bars.iter().enumerate() {
            self_time += bar.self_time;
            assert!(bar.end > position && bar.end <= flame.bars.len());
            assert!(bar.depths > bar.depth && bar.depths <= flame.depths);
            let Some(parent) = bar.parent else {
                assert_eq!(bar.depth, 0);
                continue;
            };
            let outer = &flame.bars[parent];
            assert!(parent < position && bar.end <= outer.end);
            assert_eq!(bar.depth, outer.depth + 1);
            assert!(bar.start >= outer.start);
            assert!(bar.start - outer.start + bar.total <= outer.total);
        }
        assert_eq!(self_time, flame.total);
        flame
    }

    /// Each bar as (path of names, start, total, self time, count).
    fn rows(trace: &Trace, flame: &Flame) -> Vec<(String, u64, u64, u64, u64)> {
        let mut paths: Vec<String> = Vec::new();
        for bar in &flame.bars {
            let outer = bar.parent.map_or("", |parent| &paths[parent]);
            paths.push(format!("{outer}{}", trace.name(bar.name).text));
        }
        let bars = flame.bars.iter().zip(paths);
        bars.map(|(bar, path)| (path, bar.start, bar.total, bar.self_time, bar.count))
            .collect()
    }

    fn row(
        path: &str,
        start: u64,
        total: u64,
        own: u64,
        count: u64,
    ) -> (String, u64, u64, u64, u64) {
        (path.to_owned(), start, total, own, count)
    }

    #[test]
    fn equal_paths_are_merged_over_frames_and_threads() {
        let trace = trace(&[
            &[
                (0, Some('A')),
                (10, Some('B')),
                (30, None),
                (30, Some('C')),
                (80, None),
                (100, None),
                (100, Some('A')),
                (110, Some('B')),
                (115, None),
                (150, None),
            ],
            &[
                (0, Some('A')),
                (7, None),
                (10, Some('B')),
                (400, Some('C')),
                (401, None),
                (410, None),
            ],
        ]);
        let flame = whole(&trace);
        assert_eq!(
            rows(&trace, &flame),
            [
                row("B", 0, 400, 399, 1),
                row("BC", 0, 1, 1, 1),
                row("A", 400, 157, 82, 3),
                row("AC", 400, 50, 50, 1),
                row("AB", 450, 25, 25, 2),
            ]
        );
        assert_eq!((flame.total, flame.depths), (557, 2));
        let ends: Vec<_> = flame.bars.iter().map(|bar| bar.end).collect();
        assert_eq!(ends, [2, 2, 5, 4, 5]);
    }

    #[test]
    fn recursion_gives_bars_inside_each_other() {
        let trace = trace(&[&[
            (0, Some('A')),
            (10, Some('A')),
            (40, None),
            (50, Some('A')),
            (60, None),
            (100, None),
        ]]);
        assert_eq!(
            rows(&trace, &whole(&trace)),
            [row("A", 0, 100, 60, 1), row("AA", 0, 40, 40, 2)]
        );
    }

    #[test]
    fn only_the_part_inside_the_range_counts() {
        // A ends where the range starts; E starts where it ends.
        let trace = trace(&[&[
            (0, Some('A')),
            (20, None),
            (20, Some('B')),
            (25, Some('C')),
            (35, None),
            (50, Some('D')),
            (90, None),
            (90, None),
            (90, Some('E')),
            (95, None),
        ]]);
        let range = |start, end| TimeRange {
            start: Timestamp(start),
            end: Timestamp(end),
        };
        let flame = checked(Flame::new(&trace, range(30, 60)));
        assert_eq!(
            rows(&trace, &flame),
            [
                row("B", 0, 30, 15, 1),
                row("BD", 0, 10, 10, 1),
                row("BC", 10, 5, 5, 1)
            ]
        );
        let flame = checked(Flame::new(&trace, range(20, 90)));
        assert_eq!(flame.total, 70);
        assert_eq!(Flame::new(&trace, range(95, 95)), Flame::default());
    }

    #[test]
    fn equal_times_are_sorted_by_name() {
        let trace = trace(&[&[
            (0, Some('C')),
            (5, None),
            (5, Some('A')),
            (10, None),
            (10, Some('D')),
            (16, None),
            (16, Some('B')),
            (21, None),
        ]]);
        let paths: Vec<_> = rows(&trace, &whole(&trace))
            .into_iter()
            .map(|row| row.0)
            .collect();
        assert_eq!(paths, ["D", "A", "B", "C"]);
    }

    #[test]
    fn very_deep_nesting_works() {
        const DEPTH: u64 = 200_000;
        let begins = (0..DEPTH).map(|time| (time, Some('A')));
        let ends = (DEPTH..2 * DEPTH).map(|time| (time, None));
        let trace = trace(&[&begins.chain(ends).collect::<Vec<_>>()]);
        let flame = whole(&trace);
        assert_eq!(flame.bars.len() as u64, DEPTH);
        assert_eq!(u64::from(flame.depths), DEPTH);
        assert_eq!(flame.bars[0].end as u64, DEPTH);
        assert_eq!(flame.bars[0].total, 2 * DEPTH - 1);
    }

    #[test]
    fn absurd_times_stay_inside_their_parent() {
        let zones: &[_] = &[
            (0, Some('A')),
            (0, Some('B')),
            (u64::MAX / 2, None),
            (u64::MAX / 2, Some('C')),
            (u64::MAX, None),
            (u64::MAX, None),
        ];
        let flame = whole(&trace(&[zones, zones, &[(0, Some('D')), (9, None)]]));
        assert_eq!(flame.total, u64::MAX);
        assert_eq!(flame.bars.len(), 4);
    }

    #[test]
    fn self_times_agree_with_the_top_consumers() {
        let config = DemoConfig {
            seed: 1,
            frames: 50,
        };
        let trace = crate::load(&write_demo(Vec::new(), config).unwrap()[..]).unwrap();
        let frame = trace.frame_series[0].frames().nth(7).unwrap().range;
        for range in [trace.range(), frame] {
            let flame = checked(Flame::new(&trace, range));
            let mut names: HashMap<StringId, (u64, u64)> = HashMap::new();
            for bar in &flame.bars {
                let name = names.entry(bar.name).or_default();
                name.0 += bar.self_time;
                name.1 += bar.count;
            }
            let expected = top_consumers(&trace, range, None);
            assert!(!expected.is_empty());
            let expected: HashMap<_, _> = expected
                .iter()
                .map(|consumer| (consumer.name, (consumer.self_time, consumer.count)))
                .collect();
            assert_eq!(names, expected);
        }
    }

    /// Run with `cargo test --release -p trace-core flame -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn speed_with_two_million_zones() {
        const ZONES: u64 = 2_000_000;
        let measure = |what: &str, events: Vec<(u64, Option<char>)>| {
            let trace = trace(&[&events]);
            let begin = std::time::Instant::now();
            let flame = Flame::new(&trace, trace.range());
            println!("{what}: {} bars, {:?}", flame.bars.len(), begin.elapsed());
        };
        let names = ['A', 'B', 'C', 'D', 'E'];
        let repeated = (0..ZONES / 5).flat_map(|round| {
            let begins = names.into_iter().map(Some);
            let events = begins.chain([None; 5]).enumerate();
            events.map(move |(step, event)| (round * 10 + step as u64, event))
        });
        measure("Repeated", repeated.collect());
        let begins = (0..ZONES).map(|time| (time, Some(names[time as usize % 5])));
        let ends = (ZONES..2 * ZONES).map(|time| (time, None));
        measure("Nested", begins.chain(ends).collect());
    }
}
