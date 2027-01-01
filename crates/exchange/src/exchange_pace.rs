use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use huxflux_kernel::ArtifactId;

/// How many changes a page can make at once.
const AT_ONCE: u32 = 200;
/// After this long, it can make one more.
const EACH: Duration = Duration::from_millis(200);

/// Keeps a page from filling the disk or another server once the user lets it save something.
#[derive(Clone, Default)]
pub(crate) struct Pace(Arc<Mutex<HashMap<ArtifactId, Instant>>>);

impl Pace {
    /// Counts this one, if it is allowed.
    pub(crate) fn allows(&self, artifact: ArtifactId, now: Instant) -> bool {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // When each has used up nothing anymore.
        all.retain(|_, free| *free > now);
        let free = all.get(&artifact).copied().unwrap_or(now) + EACH;
        if free > now + EACH * AT_ONCE {
            return false;
        }
        all.insert(artifact, free);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_floods_is_stopped_and_others_are_not() {
        let (pace, one, other) = (Pace::default(), ArtifactId::generate(), ArtifactId::generate());
        let start = Instant::now();
        assert_eq!((0..1000).filter(|_| pace.allows(one, start)).count(), 200);
        assert!(pace.allows(other, start));
        let later = start + EACH;
        assert!(pace.allows(one, later) && !pace.allows(one, later));
        assert!(pace.allows(one, later + EACH * AT_ONCE));
        assert_eq!(pace.0.lock().unwrap().len(), 1, "nothing is kept for good");
    }
}
