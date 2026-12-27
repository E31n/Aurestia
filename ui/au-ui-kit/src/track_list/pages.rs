//! Paged rows shared by the track list and the cover grid.
//!
//! At most five pages are kept. Those in view and the next one in the direction of scrolling are asked for, once the
//! view has rested for a moment. A page that is no longer needed has its task dropped, which cancels its query.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::time::Duration;

use gpui_kit::Task;

use crate::pagination::Pagination;

pub(crate) const PAGE_SIZE: u32 = 200;
pub(crate) const MAX_PAGES: usize = 5;
pub(crate) const SETTLE: Duration = Duration::from_millis(60);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Direction {
    #[default]
    Down,
    Up,
}

struct Page<T> {
    items: Vec<T>,
    revision: u64,
}

struct InFlight {
    generation: u64,
    revision: u64,
}

pub(crate) struct Plan {
    pub pages: Vec<u32>,
    pub wait: bool,
}

pub(crate) struct Pager<T> {
    total: Option<u32>,
    index: usize,
    pages: BTreeMap<u32, Page<T>>,
    in_flight: HashMap<u32, InFlight>,
    tasks: HashMap<u32, Task<()>>,
    visible: Range<usize>,
    direction: Direction,
    revision: u64,
    generation: u64,
    started: bool,
}

impl<T> Pager<T> {
    pub fn new(revision: u64) -> Self {
        Self {
            total: None,
            index: 0,
            pages: BTreeMap::new(),
            in_flight: HashMap::new(),
            tasks: HashMap::new(),
            visible: 0..0,
            direction: Direction::Down,
            revision,
            generation: 0,
            started: false,
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn total(&self) -> Option<u32> {
        self.total
    }

    pub fn pagination(&self) -> Pagination {
        Pagination::new(self.index, self.total.unwrap_or(0) as usize)
    }

    pub fn needs_clamp(&self) -> bool {
        self.index != self.pagination().index()
    }

    pub fn rows_count(&self) -> usize {
        self.pagination().range().len()
    }

    pub fn absolute(&self, row: usize) -> usize {
        self.pagination().range().start + row
    }

    pub fn item(&self, row: usize) -> Option<&T> {
        self.current_item(self.absolute(row))
    }

    /// Position-based actions must not target a stale page during a refresh.
    pub fn current_item(&self, row: usize) -> Option<&T> {
        let number = (row / PAGE_SIZE as usize) as u32;
        let page = self.pages.get(&number).filter(|page| page.revision == self.revision)?;
        page.items.get(row % PAGE_SIZE as usize)
    }

    /// Every loaded row in list order.
    pub fn loaded_rows(&self) -> Vec<(usize, &T)> {
        let max = self.total.map(|total| total as usize);
        let mut rows = Vec::new();
        for (page, entry) in &self.pages {
            if entry.revision != self.revision {
                continue;
            }
            let start = *page as usize * PAGE_SIZE as usize;
            for (offset, item) in entry.items.iter().enumerate() {
                let row = start + offset;
                if max.is_some_and(|max| row >= max) {
                    break;
                }
                rows.push((row, item));
            }
        }
        rows
    }

    /// The first page the list asks for before any row has been laid out.
    pub fn begin(&mut self) -> Vec<u32> {
        self.started = true;
        if self.total.is_none() && self.pages.is_empty() && self.in_flight.is_empty() {
            vec![0]
        } else {
            Vec::new()
        }
    }

    /// New pages and sorts start at the top, even when the table sees no
    /// change to its local visible range and sends no new scroll event.
    pub fn restart(&mut self, index: usize) -> u32 {
        self.index = Pagination::new(index, self.total.unwrap_or(0) as usize).index();
        self.pages.clear();
        self.in_flight.clear();
        self.tasks.clear();
        self.started = true;
        self.direction = Direction::Down;
        let range = self.pagination().range();
        self.visible = range.start..range.start + self.visible.len().max(1).min(range.len());
        (range.start / PAGE_SIZE as usize) as u32
    }

    pub fn visible_changed(&mut self, range: Range<usize>) -> Plan {
        if range == self.visible {
            return Plan {
                pages: Vec::new(),
                wait: false,
            };
        }
        if range.start > self.visible.start {
            self.direction = Direction::Down;
        } else if range.start < self.visible.start {
            self.direction = Direction::Up;
        }
        self.visible = range;
        let needed = self.needed_pages();
        self.cancel_unneeded(&needed);
        let missing = self.missing_pages(&needed);
        if missing.is_empty() {
            return Plan {
                pages: Vec::new(),
                wait: false,
            };
        }
        if !self.started {
            self.started = true;
            Plan {
                pages: missing,
                wait: false,
            }
        } else {
            Plan {
                pages: missing,
                wait: true,
            }
        }
    }

    /// A newer revision of the library. Returns the pages in view to read again.
    pub fn set_revision(&mut self, revision: u64) -> Option<Plan> {
        if revision <= self.revision {
            return None;
        }
        self.revision = revision;
        let stale: Vec<u32> = self
            .in_flight
            .iter()
            .filter(|(_, flight)| flight.revision != revision)
            .map(|(page, _)| *page)
            .collect();
        for page in stale {
            self.cancel_page(page);
        }
        let needed = self.visible_pages();
        let mut missing = self.missing_pages(&needed);
        if needed.is_empty() {
            missing.push((self.pagination().range().start / PAGE_SIZE as usize) as u32);
        }
        Some(Plan {
            pages: missing,
            wait: false,
        })
    }

    /// The pages to ask for after the view rested.
    pub fn plan_rest(&mut self) -> Vec<u32> {
        let needed = self.needed_pages();
        self.cancel_unneeded(&needed);
        self.missing_pages(&needed)
    }

    /// Reserves the next generation for a request of `page`.
    pub fn next_generation(&mut self, page: u32, revision: u64) -> u64 {
        self.generation += 1;
        let generation = self.generation;
        self.in_flight.insert(page, InFlight { generation, revision });
        self.tasks.remove(&page);
        generation
    }

    pub fn attach_task(&mut self, page: u32, task: Task<()>) {
        self.tasks.insert(page, task);
        self.trim(page);
    }

    /// A failed query may be retried when the page comes back into view.
    pub fn failed(&mut self, page: u32, generation: u64) {
        if self
            .in_flight
            .get(&page)
            .is_some_and(|flight| flight.generation == generation)
        {
            self.cancel_page(page);
        }
    }

    /// Takes an answer if it still belongs to the current request of `page`.
    pub fn on_page_answer(&mut self, page: u32, generation: u64, revision: u64, items: Vec<T>, total: u32) -> bool {
        let Some(flight) = self.in_flight.get(&page) else {
            return false;
        };
        if flight.generation != generation || flight.revision != revision {
            return false;
        }
        self.in_flight.remove(&page);
        self.tasks.remove(&page);
        if revision != self.revision {
            return false;
        }
        self.pages.insert(page, Page { items, revision });
        self.total = Some(total);
        let page_count = total.div_ceil(PAGE_SIZE);
        let obsolete: Vec<u32> = self.pages.keys().copied().filter(|old| *old >= page_count).collect();
        for old in obsolete {
            self.pages.remove(&old);
            if old != page {
                self.in_flight.remove(&old);
                self.tasks.remove(&old);
            }
        }
        true
    }

    fn visible_pages(&self) -> Vec<u32> {
        if self.visible.is_empty() {
            return Vec::new();
        }
        let start = (self.visible.start / PAGE_SIZE as usize) as u32;
        let last_row = self.visible.end.saturating_sub(1);
        let end = (last_row / PAGE_SIZE as usize) as u32;
        (start..=end).collect()
    }

    fn needed_pages(&self) -> Vec<u32> {
        let mut pages = self.visible_pages();
        if pages.is_empty() {
            return pages;
        }
        let inside = |page: u32| {
            self.total.is_none()
                || self
                    .pagination()
                    .range()
                    .contains(&(page as usize * PAGE_SIZE as usize))
        };
        let extra = match self.direction {
            Direction::Down => pages.last().copied().and_then(|last| last.checked_add(1)),
            Direction::Up => pages.first().copied().and_then(|first| first.checked_sub(1)),
        };
        if let Some(extra) = extra
            && inside(extra)
            && !pages.contains(&extra)
        {
            pages.push(extra);
        }
        pages.truncate(MAX_PAGES);
        pages
    }

    fn missing_pages(&self, needed: &[u32]) -> Vec<u32> {
        needed
            .iter()
            .copied()
            .filter(|page| {
                let loaded = self
                    .pages
                    .get(page)
                    .is_some_and(|entry| entry.revision == self.revision);
                let loading = self
                    .in_flight
                    .get(page)
                    .is_some_and(|flight| flight.revision == self.revision);
                !loaded && !loading
            })
            .collect()
    }

    fn cancel_unneeded(&mut self, needed: &[u32]) {
        let stale: Vec<u32> = self
            .in_flight
            .iter()
            .filter(|(page, flight)| flight.revision != self.revision || !needed.contains(page))
            .map(|(page, _)| *page)
            .collect();
        for page in stale {
            self.cancel_page(page);
        }
    }

    fn cancel_page(&mut self, page: u32) {
        self.in_flight.remove(&page);
        self.tasks.remove(&page);
    }

    fn trim(&mut self, keep: u32) {
        loop {
            let unique: BTreeSet<u32> = self.pages.keys().chain(self.in_flight.keys()).copied().collect();
            if unique.len() <= MAX_PAGES {
                break;
            }
            let mut victim: Option<(usize, u32)> = None;
            for page in unique {
                if page == keep {
                    continue;
                }
                let distance = self.distance(page);
                if victim.is_none_or(|(best, _)| distance > best) {
                    victim = Some((distance, page));
                }
            }
            let Some((_, page)) = victim else {
                break;
            };
            self.pages.remove(&page);
            self.in_flight.remove(&page);
            self.tasks.remove(&page);
        }
    }

    fn distance(&self, page: u32) -> usize {
        let start = page as usize * PAGE_SIZE as usize;
        let end = start.saturating_add(PAGE_SIZE as usize);
        if self.visible.is_empty() {
            return start;
        }
        if end <= self.visible.start {
            self.visible.start.saturating_sub(end).saturating_add(1)
        } else if start >= self.visible.end {
            start.saturating_sub(self.visible.end).saturating_add(1)
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jumping_and_resorting_cancel_outstanding_chunks_and_bound_prefetch() {
        let mut pager = Pager::<u32>::new(1);
        let first = pager.next_generation(0, 1);
        assert!(pager.on_page_answer(0, first, 1, vec![1], 2_001));
        pager.visible_changed(990..1000);
        assert_eq!(pager.plan_rest(), [4]);
        let late = pager.next_generation(4, 1);
        assert_eq!(pager.restart(1), 5);
        assert!(!pager.on_page_answer(4, late, 1, vec![999], 2_001));
        let next = pager.next_generation(5, 1);
        assert!(pager.on_page_answer(5, next, 1, vec![1001], 2_001));
        assert_eq!(pager.item(0), Some(&1001));
        assert_eq!(pager.restart(0), 0);
        assert_eq!(pager.item(0), None);
    }

    #[test]
    fn the_first_import_refreshes_an_empty_list() {
        let mut pager = Pager::<u32>::new(1);
        let generation = pager.next_generation(0, 1);
        assert!(pager.on_page_answer(0, generation, 1, vec![], 0));
        assert_eq!(pager.set_revision(2).expect("new library").pages, [0]);
    }

    #[test]
    fn a_failed_request_can_be_retried_without_cancelling_its_replacement() {
        let mut pager = Pager::<u32>::new(1);
        let first = pager.next_generation(0, 1);
        pager.failed(0, first);
        assert_eq!(pager.begin(), [0]);
        let next = pager.next_generation(0, 1);
        pager.failed(0, first);
        assert!(pager.on_page_answer(0, next, 1, vec![42], 1));
        assert_eq!(pager.item(0), Some(&42));
    }
}
