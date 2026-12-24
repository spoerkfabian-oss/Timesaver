//! Finds all zones whose name contains a text.

use std::collections::HashMap;

use trace_format::{StringId, Timestamp, ZoneId};

use crate::timeline::Lanes;
use crate::{Trace, Zone};

/// A place in the order of the hits: by start, then by thread, then parents before children.
type Place = (Timestamp, u32, u32);

/// All zones whose name contains a text. Upper and lower case do not matter.
#[derive(Clone, Debug)]
pub struct Hits {
    query: String,
    /// For each name whether it contains the text.
    names: HashMap<StringId, bool>,
    /// Whether the text that stands for a missing name contains it.
    unknown: bool,
    /// In the order of [`Place`].
    zones: Vec<ZoneId>,
    lanes: Vec<Lanes>,
}

impl Hits {
    /// Searches the whole trace, so do it once and not for every picture.
    pub fn new(trace: &Trace, query: &str) -> Self {
        let wanted = query.to_lowercase();
        let contains = |text: &str| text.to_lowercase().contains(&wanted);
        let names = trace.names().map(|(id, name)| (id, contains(&name.text)));
        let mut hits = Self {
            query: query.to_owned(),
            names: names.collect(),
            unknown: contains(&trace.unknown_name().text),
            zones: Vec::new(),
            lanes: Vec::new(),
        };
        let mut found: Vec<Place> = Vec::new();
        for (position, thread) in trace.threads.iter().enumerate() {
            let wanted = |zone: &Zone| hits.matches(zone.name);
            let zones = thread.zones.iter().enumerate();
            found.extend(zones.filter(|(_, zone)| wanted(zone)).map(|(index, zone)| {
                // The ids of threads and zones are 32 bits wide too.
                (zone.start, position as u32, index as u32)
            }));
            let lanes = Lanes::filtered(thread, wanted);
            hits.lanes.push(lanes);
        }
        found.sort_unstable();
        let id = |(_, position, index): Place| ZoneId {
            thread: trace.threads[position as usize].id,
            index,
        };
        hits.zones = found.into_iter().map(id).collect();
        hits
    }

    /// The text that was searched.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// How many zones were found.
    pub fn count(&self) -> usize {
        self.zones.len()
    }

    /// Whether zones with this name are hits.
    pub fn matches(&self, name: StringId) -> bool {
        self.names.get(&name).copied().unwrap_or(self.unknown)
    }

    /// The hits of the thread at this position, for drawing. `None` if the thread is newer than
    /// the search.
    pub fn lanes(&self, thread: usize) -> Option<&Lanes> {
        self.lanes.get(thread)
    }

    /// The position of a zone among the hits. `trace` is the one that was searched, or a longer
    /// version of it.
    pub fn position(&self, trace: &Trace, zone: ZoneId) -> Option<usize> {
        let place = place(trace, zone)?;
        let position = self.before(trace, place);
        (self.zones.get(position) == Some(&zone)).then_some(position)
    }

    /// The first hit after `zone`. After the last one it begins again.
    pub fn after(&self, trace: &Trace, zone: ZoneId) -> Option<ZoneId> {
        let mut position = self.before(trace, place(trace, zone)?);
        if self.zones.get(position) == Some(&zone) {
            position += 1;
        }
        self.zones.get(position).or(self.zones.first()).copied()
    }

    /// The first hit that begins at `time` or later. After the last one it begins again.
    pub fn from(&self, trace: &Trace, time: Timestamp) -> Option<ZoneId> {
        let position = self.before(trace, (time, 0, 0));
        self.zones.get(position).or(self.zones.first()).copied()
    }

    /// The last hit before `zone`. Before the first one it continues at the end.
    pub fn before_zone(&self, trace: &Trace, zone: ZoneId) -> Option<ZoneId> {
        self.last_of(self.before(trace, place(trace, zone)?))
    }

    /// The last hit that begins before `time`. Before the first one it continues at the end.
    pub fn before_time(&self, trace: &Trace, time: Timestamp) -> Option<ZoneId> {
        self.last_of(self.before(trace, (time, 0, 0)))
    }

    /// How many hits come before a place.
    fn before(&self, trace: &Trace, limit: Place) -> usize {
        self.zones
            .partition_point(|&zone| place(trace, zone).is_some_and(|place| place < limit))
    }

    fn last_of(&self, count: usize) -> Option<ZoneId> {
        let before = count.checked_sub(1).and_then(|last| self.zones.get(last));
        before.or(self.zones.last()).copied()
    }
}

fn place(trace: &Trace, zone: ZoneId) -> Option<Place> {
    let position = trace.thread_position(zone.thread)?;
    Some((trace.zone(zone)?.start, position as u32, zone.index))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::{DemoConfig, write_demo};
    use crate::{TimeRange, load};

    fn demo() -> Trace {
        load(&write_demo(Vec::new(), DemoConfig::default()).unwrap()[..]).unwrap()
    }

    /// All hits, found the slow way.
    fn expected(trace: &Trace, part: &str) -> Vec<Place> {
        let mut all = Vec::new();
        for (position, thread) in trace.threads.iter().enumerate() {
            for (index, zone) in thread.zones.iter().enumerate() {
                if trace.name(zone.name).text.contains(part) {
                    all.push((zone.start, position as u32, index as u32));
                }
            }
        }
        all.sort();
        all
    }

    #[test]
    fn all_threads_are_searched_without_regard_to_case() {
        let trace = demo();
        // "Physics Step" and "Post Effects" are on different threads.
        let hits = Hits::new(&trace, "S");
        let mut both = expected(&trace, "s");
        both.extend(expected(&trace, "S"));
        both.sort();
        both.dedup();
        let found = hits.zones.iter().map(|&zone| place(&trace, zone).unwrap());
        assert_eq!(found.collect::<Vec<_>>(), both);
        assert_eq!(hits.count(), both.len());
        assert_eq!(Hits::new(&trace, "no such name").count(), 0);
    }

    #[test]
    fn stepping_visits_every_hit_once_and_begins_again() {
        let trace = demo();
        let hits = Hits::new(&trace, "render");
        let first = hits.from(&trace, Timestamp(0)).unwrap();
        let mut zone = first;
        for position in 0..hits.count() {
            assert_eq!(hits.position(&trace, zone), Some(position));
            let next = hits.after(&trace, zone).unwrap();
            assert_eq!(hits.before_zone(&trace, next), Some(zone));
            zone = next;
        }
        assert_eq!(zone, first);
    }

    #[test]
    fn stepping_starts_at_any_zone_or_time() {
        let trace = demo();
        let hits = Hits::new(&trace, "Shadows");
        // The first zone is "Render Frame", which is around the first "Shadows".
        let outside = ZoneId {
            thread: trace.threads[0].id,
            index: 0,
        };
        assert_eq!(hits.position(&trace, outside), None);
        assert_eq!(hits.after(&trace, outside), Some(hits.zones[0]));
        assert_eq!(
            hits.before_zone(&trace, outside),
            hits.zones.last().copied()
        );

        let start = trace.zone(hits.zones[5]).unwrap().start;
        assert_eq!(hits.from(&trace, start), Some(hits.zones[5]));
        assert_eq!(hits.before_time(&trace, start), Some(hits.zones[4]));
        assert_eq!(hits.from(&trace, trace.end), Some(hits.zones[0]));
        assert_eq!(Hits::new(&trace, "nothing").from(&trace, start), None);
    }

    #[test]
    fn the_lanes_have_only_the_hits() {
        let trace = demo();
        let hits = Hits::new(&trace, "Shadows");
        let all = TimeRange {
            start: Timestamp(0),
            end: trace.end,
        };
        let thread = &trace.threads[0];
        let lanes = hits.lanes(0).unwrap();
        let bars = (0..lanes.depths()).flat_map(|depth| lanes.bars(thread, depth, all, 1));
        let zones: Vec<_> = bars.map(|bar| bar.zone).collect();
        assert_eq!(zones, hits.zones);
        assert_eq!(hits.lanes(1).unwrap().depths(), 0);
        assert!(hits.lanes(3).is_none());
    }
}
