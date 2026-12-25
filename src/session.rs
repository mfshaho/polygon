use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(1);

/// One active and one coalesced prepared edit. Only the owner applies
/// edits, between reports. Copy-only payloads have no destructor on swap.
pub struct Session<T: Copy> {
    generation: u64,
    stop: Arc<AtomicBool>,
    revision: u64,
    current: T,
    pending: Option<(u64, T)>,
}
impl<T: Copy> Session<T> {
    pub fn new(current: T) -> Self {
        Self {
            generation: NEXT.fetch_add(1, Ordering::Relaxed),
            stop: Arc::default(),
            revision: 0,
            current,
            pending: None,
        }
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn cancellation(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }
    pub fn edit(&mut self, generation: u64, revision: u64, value: T) -> bool {
        if generation != self.generation
            || self.stop.load(Ordering::Acquire)
            || revision <= self.pending.as_ref().map_or(self.revision, |p| p.0)
        {
            return false;
        }
        self.pending = Some((revision, value));
        true
    }
    pub fn boundary(&mut self, generation: u64) -> Option<(u64, &T)> {
        if generation != self.generation || self.stop.load(Ordering::Acquire) {
            return None;
        }
        if let Some((v, t)) = self.pending.take() {
            self.current = t;
            self.revision = v
        }
        Some((self.revision, &self.current))
    }
}
#[test]
fn generation_and_revision() {
    let mut a = Session::new(1);
    let g = a.generation();
    assert!(a.edit(g, 1, 4));
    assert!(a.edit(g, 3, 7));
    assert!(!a.edit(g, 2, 8));
    assert_eq!(a.boundary(g), Some((3, &7)));
    a.cancellation().store(true, Ordering::Release);
    assert!(a.boundary(g).is_none());
    assert!(!a.edit(g, 4, 4));
    let mut b = Session::new(9);
    assert!(b.boundary(g).is_none());
    assert!(!b.edit(g, 5, 3));
}
