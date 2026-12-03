//! Which requests were already answered: a relay that reconnects sends its
//! events again, and a request answered twice issues a second invoice.

use std::collections::{HashSet, VecDeque};

use nostr_sdk::prelude::EventId;

/// The most recent event ids seen, at most `capacity` of them.
#[derive(Debug)]
pub struct Seen {
    capacity: usize,
    order: VecDeque<EventId>,
    ids: HashSet<EventId>,
}

impl Seen {
    /// Remembers up to `capacity` ids, forgetting the oldest first.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            order: VecDeque::new(),
            ids: HashSet::new(),
        }
    }

    /// True the first time `id` is offered.
    pub fn first_time(&mut self, id: EventId) -> bool {
        if !self.ids.insert(id) {
            return false;
        }
        self.order.push_back(id);
        if self.order.len() > self.capacity
            && let Some(oldest) = self.order.pop_front()
        {
            self.ids.remove(&oldest);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(byte: u8) -> EventId {
        EventId::from_byte_array([byte; 32])
    }

    #[test]
    fn an_event_is_new_once_and_the_oldest_is_forgotten_past_capacity() {
        let mut seen = Seen::new(2);

        assert!(seen.first_time(id(1)));
        assert!(!seen.first_time(id(1)));
        assert!(seen.first_time(id(2)));
        assert!(seen.first_time(id(3)));
        // `1` fell out of the window; `2` and `3` are still remembered.
        assert!(seen.first_time(id(1)));
        assert!(!seen.first_time(id(3)));
    }
}
