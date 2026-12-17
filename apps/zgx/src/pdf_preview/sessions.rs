//! A script's callbacks can disappear while a host action keeps running. The
//! host therefore owns each view's pending request and completed PDF session.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

#[derive(Default)]
struct State {
    generation: u64,
    next: u64,
    views: HashMap<String, Slot>,
}
struct Slot {
    ticket: u64,
    document: Option<String>,
}
pub(crate) struct Owner {
    state: Mutex<State>,
    close: Box<dyn Fn(Vec<String>) + Send + Sync>,
}
impl Owner {
    pub fn new(close: impl Fn(Vec<String>) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::default()),
            close: Box::new(close),
        })
    }

    /// Called synchronously by each new script, before it starts any opens.
    pub fn reset(&self) -> u64 {
        let (generation, ids) = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.generation += 1;
            let ids = state
                .views
                .drain()
                .filter_map(|(_, slot)| slot.document)
                .collect();
            (state.generation, ids)
        };
        (self.close)(ids);
        generation
    }

    pub fn begin(self: &Arc<Self>, generation: u64, view: String) -> Result<Guard, String> {
        let (ticket, old) = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if generation != state.generation || view.is_empty() {
                return Err("The PDF is no longer open. Open it again.".into());
            }
            state.next += 1;
            let ticket = state.next;
            let old = state.views.insert(
                view.clone(),
                Slot {
                    ticket,
                    document: None,
                },
            );
            (ticket, old.and_then(|slot| slot.document))
        };
        (self.close)(old.into_iter().collect());
        Ok(Guard {
            token: Token {
                owner: self.clone(),
                generation,
                view,
                ticket,
            },
            committed: false,
        })
    }

    pub fn release(&self, generation: u64, view: &str) {
        let old = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if generation != state.generation {
                return;
            }
            state.views.remove(view).and_then(|slot| slot.document)
        };
        (self.close)(old.into_iter().collect());
    }

    pub fn close_id(&self, id: &str) {
        let removed = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let view = state
                .views
                .iter()
                .find(|(_, slot)| slot.document.as_deref() == Some(id))
                .map(|(view, _)| view.clone());
            view.and_then(|view| state.views.remove(&view))
                .and_then(|slot| slot.document)
        };
        (self.close)(removed.into_iter().collect());
    }
}

pub(crate) struct Guard {
    token: Token,
    committed: bool,
}
impl Guard {
    pub fn token(&self) -> Token {
        self.token.clone()
    }
    pub fn commit(mut self) {
        self.committed = true;
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        if !self.committed {
            self.token.cancel();
        }
    }
}

#[derive(Clone)]
pub(crate) struct Token {
    owner: Arc<Owner>,
    generation: u64,
    view: String,
    ticket: u64,
}
impl Token {
    pub fn active(&self) -> bool {
        let state = self.owner.state.lock().unwrap_or_else(|e| e.into_inner());
        state.generation == self.generation
            && state
                .views
                .get(&self.view)
                .is_some_and(|slot| slot.ticket == self.ticket)
    }

    /// Reject and close a renderer that finished after a reload, close or a
    /// newer open. This runs even if no script is left to receive its answer.
    pub fn adopt(&self, id: String) -> bool {
        let accepted = {
            let mut state = self.owner.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.generation != self.generation {
                false
            } else if let Some(slot) = state
                .views
                .get_mut(&self.view)
                .filter(|slot| slot.ticket == self.ticket && slot.document.is_none())
            {
                slot.document = Some(id.clone());
                true
            } else {
                false
            }
        };
        if !accepted {
            (self.owner.close)(vec![id]);
        }
        accepted
    }

    fn cancel(&self) {
        let old = {
            let mut state = self.owner.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.generation != self.generation
                || !state
                    .views
                    .get(&self.view)
                    .is_some_and(|slot| slot.ticket == self.ticket)
            {
                return;
            }
            state
                .views
                .remove(&self.view)
                .and_then(|slot| slot.document)
        };
        (self.owner.close)(old.into_iter().collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner() -> (Arc<Owner>, Arc<Mutex<Vec<String>>>) {
        let closed = Arc::new(Mutex::new(Vec::new()));
        let record = closed.clone();
        (
            Owner::new(move |ids| record.lock().unwrap().extend(ids)),
            closed,
        )
    }

    #[test]
    fn releasing_a_view_rejects_and_closes_a_late_renderer() {
        let (owner, closed) = owner();
        let generation = owner.reset();
        let pending = owner.begin(generation, "view".into()).unwrap();
        let token = pending.token();
        owner.release(generation, "view");
        assert!(!token.active());
        assert!(!token.adopt("late".into()));
        drop(pending);
        assert_eq!(*closed.lock().unwrap(), ["late"]);
        assert!(owner.state.lock().unwrap().views.is_empty());
    }

    #[test]
    fn dropping_a_request_releases_an_adopted_but_undelivered_session() {
        let (owner, closed) = owner();
        let pending = owner.begin(owner.reset(), "view".into()).unwrap();
        assert!(pending.token().adopt("undelivered".into()));
        drop(pending);
        assert_eq!(*closed.lock().unwrap(), ["undelivered"]);
        assert!(owner.state.lock().unwrap().views.is_empty());
    }

    #[test]
    fn superseded_requests_and_old_generations_cannot_release_the_new_view() {
        let (owner, closed) = owner();
        let first_generation = owner.reset();
        let old = owner.begin(first_generation, "view".into()).unwrap();
        let current = owner.begin(first_generation, "view".into()).unwrap();
        let current_token = current.token();
        assert!(!old.token().adopt("old".into()));
        drop(old);
        assert!(current_token.active());
        assert!(current_token.adopt("current".into()));
        current.commit();
        let next_generation = owner.reset();
        assert_eq!(*closed.lock().unwrap(), ["old", "current"]);
        let next = owner.begin(next_generation, "view".into()).unwrap();
        owner.release(first_generation, "view");
        assert!(next.token().active());
        assert!(owner.begin(first_generation, "other".into()).is_err());
    }
}
