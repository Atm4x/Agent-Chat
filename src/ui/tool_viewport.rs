//! Read-only viewport tracking for tool clocks. A tick touches only Rune's
//! retained LiveText bindings, never the history store or the application view.
use super::State;
use crate::tool_timeline::{self, ToolEntry};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

const TICK: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct Surface {
    pub group: i64,
    pub message: i64,
    pub headline: bool,
}
impl Surface {
    pub(super) fn new(group: i64, message: i64, headline: bool) -> Self {
        Self {
            group,
            message,
            headline,
        }
    }
}

struct Clock {
    started: Instant,
    text: rune::LiveText,
}

#[derive(Default)]
pub(super) struct ToolViewport {
    visible: BTreeSet<Surface>,
    clocks: RefCell<BTreeMap<i64, Clock>>,
    last_tick: Option<Instant>,
}

impl ToolViewport {
    pub(super) fn clock(&self, entry: &ToolEntry, store: &crate::store::Store) -> rune::LiveText {
        self.clocks
            .borrow_mut()
            .entry(entry.id)
            .or_insert_with(|| {
                let now = Instant::now();
                let start = entry
                    .call
                    .as_ref()
                    .and_then(|call| store.running_tool_started(entry.id, &call.operation))
                    // A just-reserved row may be read before the worker registers its runtime.
                    .or_else(|| {
                        entry
                            .call
                            .as_ref()
                            .and_then(|call| call.elapsed_ms)
                            .and_then(|ms| now.checked_sub(Duration::from_millis(ms)))
                    })
                    .unwrap_or(now);
                Clock {
                    started: start,
                    text: rune::LiveText::new(format_elapsed(now.saturating_duration_since(start))),
                }
            })
            .text
            .clone()
    }

    pub(super) fn observe(&mut self, surface: Surface, on: bool) {
        if on {
            self.visible.insert(surface);
        } else {
            self.visible.remove(&surface);
        }
    }

    pub(super) fn retain(&mut self, keep: impl FnMut(&Surface) -> bool) {
        self.visible.retain(keep);
    }

    pub(super) fn prune_clocks(&mut self, keep: impl Fn(i64) -> bool) {
        self.clocks.get_mut().retain(|mid, _| keep(*mid));
    }

    pub(super) fn live_details(&self) -> Vec<i64> {
        self.visible
            .iter()
            .map(|view| view.message)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .rev()
            .take(crate::store::MAX_LIVE_TOOL_DETAILS)
            .collect()
    }

    /// Returns only the next paint-only deadline. No view commit is requested.
    pub(super) fn tick(&mut self, now: Instant, visible: bool) -> Option<Duration> {
        if !visible || self.visible.is_empty() {
            self.last_tick = None;
            return None;
        }
        if let Some(last) = self.last_tick {
            let left = TICK.saturating_sub(now.saturating_duration_since(last));
            if !left.is_zero() {
                return Some(left);
            }
        }
        self.last_tick = Some(now);
        let clocks = self.clocks.get_mut();
        for surface in &self.visible {
            if let Some(clock) = clocks.get(&surface.message) {
                clock
                    .text
                    .set_instant(format_elapsed(now.saturating_duration_since(clock.started)));
            }
        }
        Some(TICK)
    }
}

pub(super) fn surface_is_running(s: &State, surface: &Surface) -> bool {
    let Some(group) = tool_timeline::find_group(&s.tool_timeline, &s.history.rows, surface.group)
    else {
        return false;
    };
    if surface.headline {
        return group.headline().id == surface.message && group.headline().running();
    }
    s.expanded_tool_groups.contains(&surface.group)
        && group
            .calls
            .binary_search_by_key(&surface.message, |entry| entry.id)
            .is_ok_and(|idx| group.calls[idx].running())
}

pub(super) fn format_elapsed(d: Duration) -> String {
    let secs = d.as_secs();
    let tenth = d.subsec_millis() / 100;
    if secs < 60 {
        format!("{secs}.{tenth} s")
    } else if secs < 3600 {
        format!("{}:{:02}.{tenth}", secs / 60, secs % 60)
    } else {
        format!("{}:{:02}:{:02}", secs / 3600, (secs / 60) % 60, secs % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monotonic_visible_ticks_and_two_latest_details() {
        let start = Instant::now();
        let mut viewport = ToolViewport::default();
        for mid in 1..=4 {
            viewport.clocks.get_mut().insert(
                mid,
                Clock {
                    started: start,
                    text: rune::LiveText::new("0.0 s"),
                },
            );
            viewport.observe(Surface::new(1, mid, false), true);
        }
        viewport.observe(Surface::new(1, 4, true), true);
        assert_eq!(viewport.live_details(), vec![4, 3]);
        assert_eq!(viewport.tick(start, true), Some(TICK));
        assert_eq!(
            viewport.tick(start + Duration::from_millis(85), true),
            Some(Duration::from_millis(15))
        );
        assert_eq!(viewport.clocks.get_mut()[&1].text.get().as_ref(), "0.0 s");
        assert_eq!(
            viewport.tick(start + Duration::from_millis(100), true),
            Some(TICK)
        );
        assert_eq!(viewport.clocks.get_mut()[&1].text.get().as_ref(), "0.1 s");
        viewport.retain(|view| view.message != 4);
        assert_eq!(viewport.live_details(), vec![3, 2]);
        assert_eq!(
            viewport.tick(start + Duration::from_millis(200), false),
            None
        );
        assert_eq!(viewport.clocks.get_mut()[&4].text.get().as_ref(), "0.1 s");
        assert_eq!(
            viewport.tick(start + Duration::from_millis(4200), true),
            Some(TICK)
        );
        assert_eq!(viewport.clocks.get_mut()[&3].text.get().as_ref(), "4.2 s");
        assert_eq!(viewport.clocks.get_mut()[&4].text.get().as_ref(), "0.1 s");
    }
}
