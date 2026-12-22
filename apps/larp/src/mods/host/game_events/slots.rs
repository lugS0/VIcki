//! Only a verified title source may supply this reader. There is deliberately
//! no production constructor until a build can identify both edges of a load.
use super::{Arc, ArcSwap, GameEventV1};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Identity {
    scope: u64,
    name: [u8; 8],
}

struct Snapshot {
    generation: u64,
    active: Option<Identity>,
}

pub(super) struct Reader(Arc<ArcSwap<Snapshot>>);

impl Reader {
    pub(super) fn fill(&self, event: &mut GameEventV1) {
        let current = self.0.load();
        event.generation = current.generation;
        event.scope = current.active.map_or(0, |id| id.scope);
        event.slot_state = u32::from(current.active.is_some());
        event.slot = current.active.map_or([0; 8], |id| id.name);
    }
}

// Exercise the producer contract with explicit title signals in tests only.
// A future adapter must serialize those signals at the source, carry the
// original attempt through completion and handle loss of scope explicitly.
#[cfg(test)]
pub(super) mod source {
    use super::*;

    impl Identity {
        fn parse(scope: u64, name: &[u8]) -> Option<Self> {
            let name: [u8; 8] = name.try_into().ok()?;
            (scope != 0 && name.starts_with(b"SARC") && name[4..].iter().all(u8::is_ascii_digit))
                .then_some(Self { scope, name })
        }
    }

    // A distinct handle even when reloading the same slot. Retaining the handle
    // in a delayed callback prevents the allocator reusing its identity.
    #[derive(Clone)]
    pub(crate) struct Attempt(Arc<Identity>);

    pub(crate) struct Source {
        snapshot: Arc<ArcSwap<Snapshot>>,
        pending: Option<Attempt>,
    }

    impl Source {
        pub(in super::super) fn new() -> (Self, Reader) {
            let snapshot = Arc::new(ArcSwap::from_pointee(Snapshot {
                generation: 1,
                active: None,
            }));
            let reader = Reader(snapshot.clone());
            (
                Self {
                    snapshot,
                    pending: None,
                },
                reader,
            )
        }

        fn publish(&self, active: Option<Identity>) {
            let generation = self.snapshot.load().generation.checked_add(1).unwrap();
            self.snapshot
                .store(Arc::new(Snapshot { generation, active }));
        }

        pub(crate) fn invalidate(&mut self) {
            self.pending = None;
            self.publish(None);
        }

        pub(crate) fn begin(&mut self, scope: u64, name: &[u8]) -> Option<Attempt> {
            self.invalidate();
            let attempt = Attempt(Arc::new(Identity::parse(scope, name)?));
            self.pending = Some(attempt.clone());
            Some(attempt)
        }

        // A failed or cancelled load consumes its attempt and leaves the
        // already published unknown generation in place.
        pub(crate) fn finish(&mut self, attempt: &Attempt, accepted: Option<(u64, &[u8])>) {
            if !self
                .pending
                .as_ref()
                .is_some_and(|p| Arc::ptr_eq(&p.0, &attempt.0))
            {
                return;
            }
            self.pending = None;
            if let Some((scope, name)) = accepted
                && Identity::parse(scope, name).as_ref() == Some(attempt.0.as_ref())
            {
                self.publish(Some(*attempt.0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::source::Source;

    #[test]
    fn only_an_exact_scoped_completion_can_confirm_a_slot() {
        let (mut source, reader) = Source::new();
        let active = || reader.0.load().active;
        for name in [
            b"SARC000".as_slice(),
            b"SARC00000",
            b"sarc0001",
            b"SARC0001~abc",
            b"SARC000\0",
            b"SARC000\xff",
            b"../SARC1",
        ] {
            assert!(source.begin(1, name).is_none());
        }
        assert!(source.begin(0, b"SARC0000").is_none());
        let first = source.begin(1, b"SARC0000").unwrap();
        let second = source.begin(2, b"SARC0000").unwrap();
        source.finish(&first, Some((1, b"SARC0000")));
        assert_eq!(active(), None);
        source.finish(&second, Some((2, b"SARC0000")));
        assert_eq!(active().unwrap().scope, 2);
        let generation = reader.0.load().generation;
        source.finish(&second, Some((2, b"SARC0000")));
        source.finish(&first, None);
        assert_eq!(reader.0.load().generation, generation);
        for rejected in [
            None,
            Some((1, b"SARC0000".as_slice())),
            Some((2, b"SARC0001")),
        ] {
            let pending = source.begin(2, b"SARC0000").unwrap();
            assert_eq!(active(), None);
            source.finish(&pending, rejected);
            source.finish(&pending, Some((2, b"SARC0000")));
            assert_eq!(active(), None);
        }
        let pending = source.begin(2, b"SARC0000").unwrap();
        source.invalidate();
        source.finish(&pending, Some((2, b"SARC0000")));
        assert_eq!(active(), None);
    }
}
