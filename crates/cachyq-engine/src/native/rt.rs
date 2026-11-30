//! What the real-time threads share with everyone else (chapter 70 §2.1):
//! bounded single-producer single-consumer rings, a consistent pair of
//! numbers one thread publishes for another, cells only the audio thread
//! may touch, and the mark that says "this thread is a real-time one".
//!
//! Nothing here blocks, allocates after construction, or calls the system.
//! The ring carries the change messages to the audio thread, the retired
//! objects and meter records back, and the frames between a device I/O
//! thread and the audio thread.

use std::cell::{Cell, UnsafeCell};
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// The ring
// ---------------------------------------------------------------------------

/// Keeps the two indexes on different cache lines, so the producer's writes
/// do not slow the consumer's reads down.
#[repr(align(64))]
struct Padded<T>(T);

struct Shared<T> {
    slots: Box<[UnsafeCell<MaybeUninit<T>>]>,
    /// Slot index mask; the slot count is a power of two.
    mask: usize,
    /// How many items the ring may hold (at most the slot count).
    capacity: usize,
    /// Items taken out so far, wrapping.
    head: Padded<AtomicUsize>,
    /// Items put in so far, wrapping.
    tail: Padded<AtomicUsize>,
}

// SAFETY: one thread writes a slot before publishing it through `tail`, the
// other reads it only after seeing that, and takes it before moving `head`.
unsafe impl<T: Send> Send for Shared<T> {}
unsafe impl<T: Send> Sync for Shared<T> {}

impl<T> Drop for Shared<T> {
    fn drop(&mut self) {
        let (mut at, end) = (*self.head.0.get_mut(), *self.tail.0.get_mut());
        while at != end {
            // SAFETY: every slot in head..tail holds an item nobody took.
            unsafe { self.slots[at & self.mask].get_mut().assume_init_drop() };
            at = at.wrapping_add(1);
        }
    }
}

/// The writing end.
pub struct Producer<T> {
    ring: Arc<Shared<T>>,
}

/// The reading end.
pub struct Consumer<T> {
    ring: Arc<Shared<T>>,
}

/// A ring that holds up to `capacity` items.
pub fn ring<T>(capacity: usize) -> (Producer<T>, Consumer<T>) {
    let capacity = capacity.max(1);
    let slots = capacity.next_power_of_two();
    let mut cells: Box<[UnsafeCell<MaybeUninit<T>>]> = (0..slots).map(|_| UnsafeCell::new(MaybeUninit::uninit())).collect();
    // A real-time thread may be the first to write a slot (retired objects
    // and meter records are put in by the audio thread).
    prefault(&mut cells);
    let ring = Arc::new(Shared {
        slots: cells,
        mask: slots - 1,
        capacity,
        head: Padded(AtomicUsize::new(0)),
        tail: Padded(AtomicUsize::new(0)),
    });
    (Producer { ring: ring.clone() }, Consumer { ring })
}

impl<T> Producer<T> {
    /// How many items are in the ring, as the producer sees it (the
    /// consumer may have taken some since).
    pub fn len(&self) -> usize {
        let r = &*self.ring;
        r.tail.0.load(Ordering::Relaxed).wrapping_sub(r.head.0.load(Ordering::Acquire))
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Room for this many more items, at least.
    pub fn free(&self) -> usize {
        self.ring.capacity - self.len().min(self.ring.capacity)
    }

    pub fn capacity(&self) -> usize {
        self.ring.capacity
    }

    /// Puts one item in, or hands it back when the ring is full.
    pub fn push(&mut self, item: T) -> Result<(), T> {
        if self.free() == 0 {
            return Err(item);
        }
        let r = &*self.ring;
        let tail = r.tail.0.load(Ordering::Relaxed);
        // SAFETY: the slot is outside head..tail, so the consumer does not
        // look at it, and this is the only producer.
        unsafe { (*r.slots[tail & r.mask].get()).write(item) };
        r.tail.0.store(tail.wrapping_add(1), Ordering::Release);
        Ok(())
    }
}

impl<T: Copy> Producer<T> {
    /// Puts in as many of `items` as fit, from the front; answers how many.
    pub fn push_slice(&mut self, items: &[T]) -> usize {
        let n = items.len().min(self.free());
        let r = &*self.ring;
        let tail = r.tail.0.load(Ordering::Relaxed);
        for (i, item) in items[..n].iter().enumerate() {
            // SAFETY: as in `push`; the `n` slots after `tail` are free.
            unsafe { (*r.slots[tail.wrapping_add(i) & r.mask].get()).write(*item) };
        }
        r.tail.0.store(tail.wrapping_add(n), Ordering::Release);
        n
    }

    /// Puts in up to `count` copies of `item`; answers how many.
    pub fn push_repeat(&mut self, item: T, count: usize) -> usize {
        let n = count.min(self.free());
        let r = &*self.ring;
        let tail = r.tail.0.load(Ordering::Relaxed);
        for i in 0..n {
            // SAFETY: as in `push_slice`.
            unsafe { (*r.slots[tail.wrapping_add(i) & r.mask].get()).write(item) };
        }
        r.tail.0.store(tail.wrapping_add(n), Ordering::Release);
        n
    }
}

impl<T> Consumer<T> {
    /// How many items wait, as the consumer sees it (the producer may have
    /// added some since).
    pub fn len(&self) -> usize {
        let r = &*self.ring;
        r.tail.0.load(Ordering::Acquire).wrapping_sub(r.head.0.load(Ordering::Relaxed))
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn capacity(&self) -> usize {
        self.ring.capacity
    }

    /// Takes the oldest item.
    pub fn pop(&mut self) -> Option<T> {
        if self.is_empty() {
            return None;
        }
        let r = &*self.ring;
        let head = r.head.0.load(Ordering::Relaxed);
        // SAFETY: the slot is inside head..tail, so it holds an item, and
        // this is the only consumer.
        let item = unsafe { (*r.slots[head & r.mask].get()).assume_init_read() };
        r.head.0.store(head.wrapping_add(1), Ordering::Release);
        Some(item)
    }
}

impl<T: Copy> Consumer<T> {
    /// Takes up to `out.len()` items, oldest first; answers how many.
    pub fn pop_slice(&mut self, out: &mut [T]) -> usize {
        let n = out.len().min(self.len());
        let r = &*self.ring;
        let head = r.head.0.load(Ordering::Relaxed);
        for (i, slot) in out[..n].iter_mut().enumerate() {
            // SAFETY: as in `pop`; `n` items wait from `head` on.
            *slot = unsafe { (*r.slots[head.wrapping_add(i) & r.mask].get()).assume_init_read() };
        }
        r.head.0.store(head.wrapping_add(n), Ordering::Release);
        n
    }

    /// Throws away up to `count` of the oldest items; answers how many.
    pub fn skip(&mut self, count: usize) -> usize {
        let n = count.min(self.len());
        let r = &*self.ring;
        let head = r.head.0.load(Ordering::Relaxed);
        r.head.0.store(head.wrapping_add(n), Ordering::Release);
        n
    }
}

// ---------------------------------------------------------------------------
// A consistent pair, published by one thread
// ---------------------------------------------------------------------------

/// A frame count and the counter value it was true at. One thread writes
/// it, any thread reads it; a reader never sees the count of one write with
/// the time of another.
#[derive(Debug, Default)]
pub struct Stamp {
    /// Odd while a write is under way.
    version: AtomicU32,
    frames: AtomicU64,
    qpc: AtomicI64,
}

impl Stamp {
    pub fn publish(&self, frames: u64, qpc: i64) {
        self.version.fetch_add(1, Ordering::AcqRel);
        self.frames.store(frames, Ordering::Release);
        self.qpc.store(qpc, Ordering::Release);
        self.version.fetch_add(1, Ordering::AcqRel);
    }

    /// The last published pair, or `None` when a write kept getting in the
    /// way (the caller then goes on with what it read last time). Bounded:
    /// it never waits for the writer.
    pub fn read(&self) -> Option<(u64, i64)> {
        for _ in 0..4 {
            let before = self.version.load(Ordering::Acquire);
            if before & 1 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let pair = (self.frames.load(Ordering::Acquire), self.qpc.load(Ordering::Acquire));
            if self.version.load(Ordering::Acquire) == before {
                return Some(pair);
            }
        }
        None
    }
}

// ---------------------------------------------------------------------------
// State only the audio thread touches
// ---------------------------------------------------------------------------

/// A value shared by reference count between the control thread, which
/// creates it and frees it, and the audio thread, which is the only one to
/// look inside while it is in use.
pub struct RtCell<T>(UnsafeCell<T>);

// SAFETY: see `get`: one thread at a time by the rule below.
unsafe impl<T: Send> Send for RtCell<T> {}
unsafe impl<T: Send> Sync for RtCell<T> {}

impl<T> RtCell<T> {
    pub fn new(value: T) -> Self {
        RtCell(UnsafeCell::new(value))
    }

    /// The value, for the audio thread.
    ///
    /// # Safety
    /// Only the thread that runs the blocks may call this, and it must not
    /// hold two references to the same cell at once.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn get(&self) -> &mut T {
        &mut *self.0.get()
    }
}

// ---------------------------------------------------------------------------
// Memory a real-time thread is the first to use
// ---------------------------------------------------------------------------

/// The page size reckoned with; a smaller step than the real one only
/// touches a page more than once.
const PAGE: usize = 4096;

/// Touches every page of `memory`, so that the system gives the process
/// the pages now. Memory that was allocated but never written (and zeroed
/// memory may be exactly that) costs a page fault at its first use, which
/// a real-time thread must not be the one to pay. Whatever the memory
/// holds is left as it is.
pub fn prefault<T>(memory: &mut [T]) {
    let bytes = std::mem::size_of_val(memory);
    let base = memory.as_mut_ptr().cast::<MaybeUninit<u8>>();
    let touch = |at: usize| {
        // SAFETY: `at` is inside `memory`, which this function holds alone;
        // a byte read as possibly uninitialised and written back unchanged
        // is valid for any `T`. Volatile, so the compiler keeps both.
        unsafe {
            let p = base.add(at);
            p.write_volatile(p.read_volatile());
        }
    };
    (0..bytes).step_by(PAGE).for_each(touch);
    if bytes > 0 {
        touch(bytes - 1);
    }
}

/// A block of silence whose memory is in the process already.
pub fn silence(frames: usize) -> Vec<f32> {
    let mut block = vec![0.0; frames];
    prefault(&mut block);
    block
}

// ---------------------------------------------------------------------------
// The real-time mark
// ---------------------------------------------------------------------------

thread_local! {
    static REALTIME: Cell<bool> = const { Cell::new(false) };
}

/// Marks the calling thread as real-time (or not). The audio thread sets it
/// while it runs blocks; a test's counting allocator reads it.
pub fn mark_realtime(on: bool) {
    REALTIME.with(|r| r.set(on));
}

/// Whether the calling thread is marked real-time. Safe to call from an
/// allocator: it touches nothing but a thread-local flag.
pub fn on_realtime_thread() -> bool {
    REALTIME.try_with(|r| r.get()).unwrap_or(false)
}

/// Turns on flush-to-zero and denormals-are-zero for the calling thread, so
/// a decaying tail does not cost processor time at silence.
pub fn flush_denormals() {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SSE is part of x86-64; this changes only this thread's
    // floating-point control word.
    #[allow(deprecated)]
    unsafe {
        use std::arch::x86_64::{_mm_getcsr, _mm_setcsr};
        _mm_setcsr(_mm_getcsr() | 0x8040);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_hands_items_over_in_order_and_refuses_when_full() {
        let (mut tx, mut rx) = ring::<u32>(3);
        assert_eq!(tx.capacity(), 3);
        assert_eq!(rx.pop(), None);
        for i in 0..3 {
            assert_eq!(tx.push(i), Ok(()));
        }
        assert_eq!(tx.push(9), Err(9));
        assert_eq!((tx.free(), rx.len()), (0, 3));
        assert_eq!(rx.pop(), Some(0));
        assert_eq!(tx.push(3), Ok(()));
        assert_eq!([rx.pop(), rx.pop(), rx.pop(), rx.pop()], [Some(1), Some(2), Some(3), None]);
    }

    #[test]
    fn slices_wrap_around_the_end() {
        let (mut tx, mut rx) = ring::<f32>(8);
        let mut out = [0f32; 8];
        for round in 0..10 {
            let data: Vec<f32> = (0..5).map(|i| (round * 5 + i) as f32).collect();
            assert_eq!(tx.push_slice(&data), 5);
            assert_eq!(rx.pop_slice(&mut out[..5]), 5);
            assert_eq!(&out[..5], &data[..]);
        }
        assert_eq!(tx.push_slice(&[1.0; 12]), 8);
        assert_eq!(rx.skip(3), 3);
        assert_eq!(tx.push_repeat(0.0, 9), 3);
        assert_eq!(rx.pop_slice(&mut out), 8);
        assert_eq!(out, [1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn items_left_in_a_ring_are_dropped_with_it() {
        let item = Arc::new(());
        let (mut tx, mut rx) = ring::<Arc<()>>(4);
        for _ in 0..4 {
            tx.push(item.clone()).unwrap();
        }
        drop(rx.pop());
        assert_eq!(Arc::strong_count(&item), 4);
        drop((tx, rx));
        assert_eq!(Arc::strong_count(&item), 1);
    }

    #[test]
    fn two_threads_lose_and_repeat_nothing() {
        const N: u64 = 200_000;
        let (mut tx, mut rx) = ring::<u64>(64);
        let writer = std::thread::spawn(move || {
            let mut next = 0;
            while next < N {
                if tx.push(next).is_ok() {
                    next += 1;
                } else {
                    std::thread::yield_now();
                }
            }
        });
        let mut expect = 0;
        while expect < N {
            match rx.pop() {
                Some(v) => {
                    assert_eq!(v, expect);
                    expect += 1;
                }
                None => std::thread::yield_now(),
            }
        }
        writer.join().unwrap();
        assert_eq!(rx.pop(), None);
    }

    #[test]
    fn a_stamp_is_read_whole() {
        let stamp = Arc::new(Stamp::default());
        assert_eq!(stamp.read(), Some((0, 0)));
        let s = stamp.clone();
        let writer = std::thread::spawn(move || {
            for i in 1..=100_000u64 {
                s.publish(i, i as i64 * 3);
            }
        });
        let mut last = 0;
        while last < 100_000 {
            if let Some((frames, qpc)) = stamp.read() {
                assert_eq!(qpc, frames as i64 * 3);
                assert!(frames >= last);
                last = frames;
            }
        }
        writer.join().unwrap();
    }

    #[test]
    fn prefaulting_leaves_memory_as_it_was() {
        let mut data: Vec<u32> = (0..10_000).collect();
        prefault(&mut data);
        assert!(data.iter().enumerate().all(|(i, v)| *v == i as u32));
        prefault::<u64>(&mut []);
        let mut one = [7u8];
        prefault(&mut one);
        assert_eq!(one, [7]);
        assert_eq!(silence(480), vec![0.0; 480]);
    }

    #[test]
    fn the_realtime_mark_is_per_thread() {
        assert!(!on_realtime_thread());
        mark_realtime(true);
        assert!(on_realtime_thread());
        assert!(!std::thread::spawn(on_realtime_thread).join().unwrap());
        mark_realtime(false);
    }
}
