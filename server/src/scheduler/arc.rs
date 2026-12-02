// modules {{{
use uuid::Uuid;

use crate::{
    planner::items::{dependency::PlanNode, task::Worker},
    scheduler::{
        day::Day,
        network::VertexId,
        table::{MaskId, RowId},
    },
};
// }}}

/// Something that takes days between two vertices: a task, a delay, a buffer or an empty group
#[derive(Clone, Debug, PartialEq)]
pub struct Arc {
    pub node: PlanNode,
    /// Index into `Network::plans`
    pub plan: u32,
    pub start: VertexId,
    pub end: VertexId,
    pub kind: ArcKind,
}

// Arc supporting types {{{
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ArcId(pub u32);

#[derive(Clone, Debug, PartialEq)]
pub enum ArcKind {
    Work(Work),
    Buffer(Buffer),
}

/// `days` days that every slot has its hours on and the mask allows, in one unbroken run.
/// A delay is work with no slots.
#[derive(Clone, Debug, PartialEq)]
pub struct Work {
    pub days: u32,
    pub slots: Vec<Slot>,
    pub mask: Option<MaskId>,
    /// Whose working days count when no slot asks for hours
    pub calendar: RowId,
    pub progress: Progress,
    pub floor_start: Option<Day>,
    pub floor_end: Option<Day>,
    /// Hard dates, set only where they can still be missed: both on open work, the end on work
    /// in progress
    pub latest_start: Option<Day>,
    pub latest_end: Option<Day>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Open,
    /// Works its hours through today, then what is left of its days
    Active {
        begun: Day,
    },
    /// Completed or on hold, fixed to its actual days
    Done {
        begun: Day,
        ended: Day,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    /// The task's allocation it is for
    pub id: Uuid,
    pub worker: Worker,
    pub hours: u8,
    /// In row order, a single row for a named or recorded person
    pub candidates: Vec<RowId>,
}

/// Ends at `until`, but never before it starts and no later than `shrink_to`, the hard dates of
/// what depends on it directly
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Buffer {
    pub until: Until,
    pub calendar: RowId,
    /// The days it counts, of those its calendar has
    pub mask: Option<MaskId>,
    pub shrink_to: Option<Day>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Until {
    /// Working days of its calendar after it starts, an unset buffer
    Days(u32),
    /// A set buffer, whose start floats
    Day(Day),
}
// }}}

// impl Arc {{{
impl Arc {
    pub fn work(&self) -> Option<&Work> {
        match &self.kind {
            ArcKind::Work(work) => Some(work),
            ArcKind::Buffer(_) => None,
        }
    }
}
// }}}

// impl Work {{{
impl Work {
    pub fn wait(days: u32, calendar: RowId) -> Self {
        Self {
            days,
            slots: Vec::new(),
            mask: None,
            calendar,
            progress: Progress::Open,
            floor_start: None,
            floor_end: None,
            latest_start: None,
            latest_end: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.progress == Progress::Open
    }
}
// }}}

// impl Buffer {{{
impl Buffer {
    /// `after_days` gives the day its calendar puts the end of an unset buffer
    pub fn end(&self, start: Day, after_days: impl Fn(u32) -> Option<Day>) -> Option<Day> {
        let nominal = match self.until {
            Until::Days(days) => after_days(days)?,
            Until::Day(day) => day,
        };
        Some(nominal.min(self.shrink_to.unwrap_or(nominal)).max(start))
    }
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(until: Until, shrink_to: Option<u32>) -> Buffer {
        Buffer {
            until,
            calendar: RowId(0),
            mask: None,
            shrink_to: shrink_to.map(Day),
        }
    }

    #[test]
    fn buffers_end_where_asked_but_shrink_and_never_go_backwards() {
        let after = |days| Some(Day(10 + days));
        assert_eq!(
            buffer(Until::Days(5), None).end(Day(10), after),
            Some(Day(15))
        );
        assert_eq!(
            buffer(Until::Days(5), Some(12)).end(Day(10), after),
            Some(Day(12))
        );
        assert_eq!(
            buffer(Until::Days(5), Some(8)).end(Day(10), after),
            Some(Day(10))
        );
        // a set buffer keeps its end while its start floats, until the start passes it
        assert_eq!(
            buffer(Until::Day(Day(20)), None).end(Day(10), after),
            Some(Day(20))
        );
        assert_eq!(
            buffer(Until::Day(Day(20)), None).end(Day(25), after),
            Some(Day(25))
        );
    }
}
// }}}
