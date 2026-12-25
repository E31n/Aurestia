//! The queues in switcher order. Each keeps its own state, even when it is out of sight.

use au_contracts::engine::QueueSummary;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::QueueId;

/// Switching only changes the selected id. The caller decides what to keep for each queue.
pub struct Contexts<T> {
    active: QueueId,
    queues: Vec<(QueueSummary, T)>,
}

impl<T> Contexts<T> {
    pub fn new(first: QueueSummary, state: T) -> Self {
        Self {
            active: first.id,
            queues: vec![(first, state)],
        }
    }

    pub fn active(&self) -> QueueId {
        self.active
    }

    pub fn list(&self) -> impl ExactSizeIterator<Item = &QueueSummary> {
        self.queues.iter().map(|(summary, _)| summary)
    }

    pub fn get(&self, id: QueueId) -> Result<&T, CoreError> {
        Ok(&self.queues[self.index(id)?].1)
    }

    pub fn get_mut(&mut self, id: QueueId) -> Result<(&mut QueueSummary, &mut T), CoreError> {
        let index = self.index(id)?;
        let (summary, state) = &mut self.queues[index];
        Ok((summary, state))
    }

    pub fn switch(&mut self, id: QueueId) -> Result<(), CoreError> {
        self.index(id)?;
        self.active = id;
        Ok(())
    }

    /// A freshly created queue is the one that the next play will fill.
    pub fn create(&mut self, summary: QueueSummary, state: T) -> Result<(), CoreError> {
        if self.list().any(|queue| queue.id == summary.id) {
            return Err(CoreError::new(ErrorCode::Conflict, "queue already exists"));
        }
        self.active = summary.id;
        self.queues.push((summary, state));
        Ok(())
    }

    pub fn rename(&mut self, id: QueueId, name: String) -> Result<(), CoreError> {
        self.get_mut(id)?.0.name = name;
        Ok(())
    }

    /// The player can switch before the deletion. As in the store, the newest remaining queue takes over.
    pub fn replacement(&self, id: QueueId) -> Result<QueueId, CoreError> {
        self.index(id)?;
        if self.active != id {
            return Ok(self.active);
        }
        self.list()
            .map(|queue| queue.id)
            .filter(|other| *other != id)
            .max()
            .ok_or_else(|| CoreError::new(ErrorCode::Conflict, "the last queue cannot be deleted"))
    }

    pub fn delete(&mut self, id: QueueId) -> Result<(), CoreError> {
        self.active = self.replacement(id)?;
        self.queues.remove(self.index(id)?);
        Ok(())
    }

    fn index(&self, id: QueueId) -> Result<usize, CoreError> {
        self.queues
            .iter()
            .position(|(queue, _)| queue.id == id)
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "no such queue"))
    }
}
