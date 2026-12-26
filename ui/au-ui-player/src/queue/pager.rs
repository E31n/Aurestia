//! Pages of one queue. At most five are kept; a page that is no longer in view is dropped.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::Arc;

use au_contracts::engine::{QueueItem, QueuePage};
use gpui_kit::Task;

pub(super) const PAGE_SIZE: u32 = 200;
const MAX_PAGES: usize = 5;

struct Page {
    items: Vec<Arc<QueueItem>>,
}

#[derive(Clone, Copy)]
struct Flight {
    generation: u64,
}

pub(super) struct QueuePager {
    /// The revision of the queue whose pages these are. `None` until the first answer names it.
    revision: Option<u64>,
    /// A queue that is not the active one carries its revision in its pages, not in a slice.
    adopt_revision: bool,
    total: Option<u32>,
    pages: BTreeMap<u32, Page>,
    flights: HashMap<u32, Flight>,
    tasks: HashMap<u32, Task<()>>,
    visible: Range<u32>,
    generation: u64,
}

impl QueuePager {
    pub(super) fn new() -> Self {
        Self {
            revision: None,
            adopt_revision: false,
            total: None,
            pages: BTreeMap::new(),
            flights: HashMap::new(),
            tasks: HashMap::new(),
            visible: 0..0,
            generation: 0,
        }
    }

    /// Starts again for another queue, or another revision of the same one.
    pub(super) fn reset(&mut self, revision: Option<u64>, adopt_revision: bool) {
        self.revision = revision;
        self.adopt_revision = adopt_revision;
        self.total = None;
        self.pages.clear();
        self.flights.clear();
        self.tasks.clear();
        self.visible = 0..0;
    }

    /// A revision as a slice knows it. Only what is visible is read again; hidden pages are stale.
    pub(super) fn set_revision(&mut self, revision: Option<u64>, total: Option<u32>) {
        if self.revision == revision {
            self.total = total;
            return;
        }
        self.revision = revision;
        self.adopt_revision = false;
        self.total = total;
        self.pages.clear();
        self.flights.clear();
        self.tasks.clear();
    }

    pub(super) fn total(&self) -> Option<u32> {
        self.total
    }

    pub(super) fn cached_page(&self, offset: u32) -> Option<QueuePage> {
        if !offset.is_multiple_of(PAGE_SIZE) {
            return None;
        }
        let page = self.pages.get(&(offset / PAGE_SIZE))?;
        Some(QueuePage {
            revision: self.revision?,
            total: self.total?,
            offset,
            items: page.items.iter().map(|item| item.as_ref().clone()).collect(),
        })
    }

    pub(super) fn item(&self, index: u32) -> Option<Arc<QueueItem>> {
        let page = index / PAGE_SIZE;
        let offset = (index % PAGE_SIZE) as usize;
        self.pages.get(&page).and_then(|page| page.items.get(offset)).cloned()
    }

    /// Tells which part of the queue is on screen and returns the pages it needs.
    pub(super) fn visible_changed(&mut self, range: Range<u32>) -> Vec<u32> {
        if self.visible == range {
            return Vec::new();
        }
        self.visible = range;
        let needed = self.visible_pages();
        self.cancel_unneeded(&needed);
        self.evict();
        self.missing(&needed)
    }

    /// The visible pages that are neither loaded nor being loaded.
    pub(super) fn missing_visible(&self) -> Vec<u32> {
        let needed = self.visible_pages();
        self.missing(&needed)
    }

    pub(super) fn next_generation(&mut self, page: u32) -> u64 {
        self.generation += 1;
        let generation = self.generation;
        self.flights.insert(page, Flight { generation });
        self.tasks.remove(&page);
        generation
    }

    pub(super) fn attach_task(&mut self, page: u32, task: Task<()>) {
        self.tasks.insert(page, task);
        self.evict();
    }

    pub(super) fn on_answer(
        &mut self,
        page: u32,
        generation: u64,
        items: Vec<QueueItem>,
        total: u32,
        page_revision: u64,
    ) -> bool {
        let Some(flight) = self.flights.get(&page).copied() else {
            return false;
        };
        if flight.generation != generation {
            return false;
        }
        match self.revision {
            None => self.revision = Some(page_revision),
            Some(revision) if revision == page_revision => {}
            Some(revision) if self.adopt_revision && page_revision > revision => {
                self.revision = Some(page_revision);
                self.pages.clear();
                self.flights.retain(|other, _| *other == page);
                self.tasks.retain(|other, _| *other == page);
            }
            Some(_) => {
                self.flights.remove(&page);
                return false;
            }
        }
        self.flights.remove(&page);
        self.total = Some(total);
        self.pages.insert(
            page,
            Page {
                items: items.into_iter().map(Arc::new).collect(),
            },
        );
        self.evict();
        true
    }

    fn visible_pages(&self) -> Vec<u32> {
        if self.visible.is_empty() {
            return Vec::new();
        }
        let start = self.visible.start / PAGE_SIZE;
        let mut end = (self.visible.end.saturating_sub(1)) / PAGE_SIZE;
        if let Some(total) = self.total {
            if total == 0 {
                return Vec::new();
            }
            let last = (total - 1) / PAGE_SIZE;
            if start > last {
                return Vec::new();
            }
            end = end.min(last);
        }
        if start > end {
            return Vec::new();
        }
        (start..=end).collect()
    }

    fn missing(&self, needed: &[u32]) -> Vec<u32> {
        needed
            .iter()
            .copied()
            .filter(|page| !self.pages.contains_key(page) && !self.flights.contains_key(page))
            .collect()
    }

    fn cancel_unneeded(&mut self, needed: &[u32]) {
        let stale: Vec<u32> = self
            .flights
            .keys()
            .copied()
            .filter(|page| !needed.contains(page))
            .collect();
        for page in stale {
            self.flights.remove(&page);
            self.tasks.remove(&page);
        }
    }

    fn evict(&mut self) {
        while self.pages.len() > MAX_PAGES {
            let Some(victim) = self.pages.keys().copied().max_by_key(|page| self.distance(*page)) else {
                break;
            };
            self.pages.remove(&victim);
            self.flights.remove(&victim);
            self.tasks.remove(&victim);
        }
    }

    fn distance(&self, page: u32) -> u32 {
        let start = page.saturating_mul(PAGE_SIZE);
        let end = start.saturating_add(PAGE_SIZE);
        if self.visible.is_empty() {
            return start;
        }
        if end <= self.visible.start {
            self.visible.start - end + 1
        } else if start >= self.visible.end {
            start - self.visible.end + 1
        } else {
            0
        }
    }
}
