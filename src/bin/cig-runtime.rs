// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! The runtime: `cig`, exactly as `src/main.rs` in CigScript starts it.
//! A program is this binary with its script appended; with none appended,
//! this is `cig` of the version cigcompile pins.
//!
//! Built with `--features alloc-count` (a bench-only build, #30), it counts
//! every allocation, the bytes asked for, and the most of them that were in
//! use at one time, and writes the three numbers to the file named by
//! `CIG_ALLOC_FILE` as it exits; `cigcompile bench --alloc` reads them. A
//! release build has none of this.
//!
//! Built with `--features count-values`, for the suite, it says what the
//! script left behind, and what it frees is spoiled ([`spoiled`]). With
//! `--features fence-heap` nobody can touch that any more ([`fenced`]).

#[cfg(feature = "alloc-count")]
mod counting {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    static ALLOCS: AtomicU64 = AtomicU64::new(0);
    static BYTES: AtomicU64 = AtomicU64::new(0);
    /// The bytes in use now, and the most there have been.
    static LIVE: AtomicU64 = AtomicU64::new(0);
    static MOST: AtomicU64 = AtomicU64::new(0);

    fn made(bytes: usize) {
        ALLOCS.fetch_add(1, Relaxed);
        BYTES.fetch_add(bytes as u64, Relaxed);
        MOST.fetch_max(
            LIVE.fetch_add(bytes as u64, Relaxed) + bytes as u64,
            Relaxed,
        );
    }

    fn gone(bytes: usize) {
        LIVE.fetch_sub(bytes as u64, Relaxed);
    }

    /// The system allocator, counting. A `realloc` counts as one allocation
    /// of its new size, so growing a vector shows as the allocations it costs.
    /// Of the bytes in use the new size stands in place of the old one: whether
    /// both are there for a moment is the allocator's choice.
    pub struct Counting;

    // SAFETY: every method forwards to `System` with the arguments it was
    // given and returns what it returns; the counters are atomics.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            made(layout.size());
            System.alloc(layout)
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            made(layout.size());
            System.alloc_zeroed(layout)
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            gone(layout.size());
            System.dealloc(ptr, layout)
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            gone(layout.size());
            made(new_size);
            System.realloc(ptr, layout, new_size)
        }
    }

    /// Write the counts to `CIG_ALLOC_FILE`, read before the write so the
    /// report does not count itself.
    pub fn report() {
        let (n, b, most) = (
            ALLOCS.load(Relaxed),
            BYTES.load(Relaxed),
            MOST.load(Relaxed),
        );
        if let Some(path) = std::env::var_os("CIG_ALLOC_FILE") {
            let _ = std::fs::write(path, format!("{n} {b} {most}\n"));
        }
    }

    #[cfg(unix)]
    extern "C" fn at_exit() {
        report();
    }

    /// Unix: at process exit, wherever the script exits from. Elsewhere the
    /// report is written when the entry point returns.
    pub fn arm() {
        #[cfg(unix)]
        // SAFETY: `at_exit` is a plain `extern "C" fn()` that lives forever.
        unsafe {
            libc::atexit(at_exit);
        }
    }
}

/// The suite's heap says this, and the process ends.
#[cfg(all(feature = "count-values", not(feature = "alloc-count")))]
fn ends(why: &[u8]) -> ! {
    let _ = std::io::Write::write_all(&mut std::io::stderr(), why);
    std::process::abort();
}

/// The heap of the suite's runtime: what is freed is overwritten, and not handed
/// out again for a while. Machine code reads values that others hold. When it reads
/// one whose last holder is gone, what was there is mostly there still, and the
/// program prints what it should. Here it finds a tag that no value has, a count
/// that nobody made and an address of nothing. And a block that somebody wrote to
/// after it was freed ends the process when its turn comes to be handed out.
///
/// Who takes a hold of a value that's gone and lets go of it again leaves no trace in
/// that: one up and one down. [`fenced`] sees that.
#[cfg(all(feature = "count-values", not(feature = "alloc-count")))]
mod spoiled {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::Mutex;

    pub struct Spoiled;

    const GONE: u8 = 0xDB;
    /// So many freed blocks wait. Larger ones than [`SMALL`] don't.
    const WAITING: usize = 4096;
    const SMALL: usize = 1024;

    struct Waiting {
        blocks: [(usize, usize, usize); WAITING],
        next: usize,
    }

    static FREED: Mutex<Waiting> = Mutex::new(Waiting {
        blocks: [(0, 0, 0); WAITING],
        next: 0,
    });

    // SAFETY: a block comes from `System` and goes back to it once, with the layout
    // it was asked for with. Between the two calls of `dealloc` nobody has it.
    unsafe impl GlobalAlloc for Spoiled {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            #[cfg(all(unix, feature = "fence-heap"))]
            if let Some(ptr) = super::fenced::alloc(layout) {
                return ptr;
            }
            System.alloc(layout)
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            #[cfg(all(unix, feature = "fence-heap"))]
            if super::fenced::dealloc(ptr, layout) {
                return;
            }
            // Not a plain write: nobody reads it, as far as the compiler can see.
            for at in 0..layout.size() {
                ptr.add(at).write_volatile(GONE);
            }
            if layout.size() > SMALL {
                return System.dealloc(ptr, layout);
            }
            let block = (ptr as usize, layout.size(), layout.align());
            let before = {
                let mut freed = FREED.lock().unwrap_or_else(|e| e.into_inner());
                let next = freed.next;
                freed.next = (next + 1) % WAITING;
                std::mem::replace(&mut freed.blocks[next], block)
            };
            if before.0 != 0 {
                let ptr = before.0 as *mut u8;
                if (0..before.1).any(|at| ptr.add(at).read_volatile() != GONE) {
                    super::ends(b"cig-runtime: memory was written to after it was freed\n");
                }
                System.dealloc(ptr, Layout::from_size_align_unchecked(before.1, before.2));
            }
        }
    }
}

/// Blocks in pages of their own. Freed, they are given back to the system, and their
/// addresses stay taken for as long as the process runs: a read or a write there is a
/// fault, at the instruction that makes it. So is one behind the end of a block that is
/// there: it ends where its last page does, and the page behind that is nobody's.
///
/// Each block that is there costs the system up to two mappings, its own and what was
/// freed beside it. Linux gives a process 65,530 of them if nobody says otherwise. So no
/// more than [`ALIVE`] blocks lie here at a time, and the others where [`super::spoiled`]
/// has them, as do large ones.
#[cfg(all(unix, feature = "fence-heap", not(feature = "alloc-count")))]
mod fenced {
    use std::alloc::Layout;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicPtr, AtomicU64, AtomicUsize, Ordering::Relaxed};

    /// Each page of a block is one that the system has to find and to clear. Of larger ones a
    /// program has few, and they have a heap like any other.
    const LARGEST: usize = 1 << 20;
    /// So many addresses are taken from the system, and no memory. It's a hundred and
    /// thirty million small blocks.
    const SPACE: usize = 1 << 40;
    const ALIVE: usize = 24_000;

    /// Where the addresses begin. 0: nobody has asked for any yet.
    static FROM: AtomicUsize = AtomicUsize::new(0);
    static TAKEN: AtomicUsize = AtomicUsize::new(0);
    static NOW: AtomicUsize = AtomicUsize::new(0);

    /// How many blocks came from here, and how many from the other heap.
    type Counts = [AtomicU64; 2];

    /// Those of every process that is given the same file (`CIG_INTERNAL_FENCED`), which has
    /// room for both and is there already. They are in it at once, so it doesn't matter how a
    /// process ends. With no such file this process counts for itself, and nobody asks.
    fn counts() -> &'static Counts {
        static OWN: Counts = [const { AtomicU64::new(0) }; 2];
        static AT: AtomicPtr<Counts> = AtomicPtr::new(null_mut());
        let at = AT.load(Relaxed);
        let at = match at.is_null() {
            false => at,
            true => {
                let at = shared().unwrap_or((&raw const OWN).cast_mut());
                AT.store(at, Relaxed);
                at
            }
        };
        // SAFETY: it's `OWN`, or a mapping that nobody takes away.
        unsafe { &*at }
    }

    fn shared() -> Option<*mut Counts> {
        // SAFETY: nobody has changed the environment yet when the first block is asked for,
        // and the file is as large as the mapping, or a write to it is a fault.
        unsafe {
            let path = libc::getenv(c"CIG_INTERNAL_FENCED".as_ptr());
            if path.is_null() {
                return None;
            }
            let file = libc::open(path, libc::O_RDWR | libc::O_CLOEXEC);
            if file < 0 {
                // In a box that doesn't show it, say.
                return None;
            }
            let (len, may) = (size_of::<Counts>(), libc::PROT_READ | libc::PROT_WRITE);
            let at = libc::mmap(null_mut(), len, may, libc::MAP_SHARED, file, 0);
            libc::close(file);
            (at != libc::MAP_FAILED).then_some(at.cast())
        }
    }

    fn page() -> usize {
        static PAGE: AtomicUsize = AtomicUsize::new(0);
        match PAGE.load(Relaxed) {
            0 => {
                // SAFETY: it only reads.
                let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
                let page = usize::try_from(page).unwrap_or(4096).max(4096);
                PAGE.store(page, Relaxed);
                page
            }
            page => page,
        }
    }

    const NOBODYS: libc::c_int = libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_NORESERVE;

    /// Two threads that ask at once take a space each, and the second one's stays unused.
    /// A process that gets none ends: whoever runs this one believes that it's fenced.
    fn from() -> usize {
        let from = FROM.load(Relaxed);
        if from != 0 {
            return from;
        }
        // SAFETY: new addresses, with nothing behind them.
        let at = unsafe { libc::mmap(null_mut(), SPACE, libc::PROT_NONE, NOBODYS, -1, 0) };
        if at == libc::MAP_FAILED {
            super::ends(b"cig-runtime: there are no addresses for a fenced heap\n");
        }
        match FROM.compare_exchange(0, at as usize, Relaxed, Relaxed) {
            Ok(_) => at as usize,
            Err(theirs) => theirs,
        }
    }

    /// How long the block is, and how long its pages are.
    fn sizes(layout: Layout) -> (usize, usize) {
        let size = layout.size().max(1).next_multiple_of(layout.align());
        (size, size.next_multiple_of(page()))
    }

    pub fn alloc(layout: Layout) -> Option<*mut u8> {
        let block = take(layout);
        counts()[usize::from(block.is_none())].fetch_add(1, Relaxed);
        block
    }

    fn take(layout: Layout) -> Option<*mut u8> {
        if layout.size() > LARGEST || layout.align() > page() || NOW.load(Relaxed) >= ALIVE {
            return None;
        }
        let (from, (size, len)) = (from(), sizes(layout));
        let at = TAKEN.fetch_add(len + page(), Relaxed);
        if at + len > SPACE {
            return None;
        }
        let pages = (from + at) as *mut libc::c_void;
        // SAFETY: these addresses are this block's from now on, and nobody else's ever.
        let is_there =
            unsafe { libc::mprotect(pages, len, libc::PROT_READ | libc::PROT_WRITE) == 0 };
        is_there.then(|| {
            NOW.fetch_add(1, Relaxed);
            (from + at + len - size) as *mut u8
        })
    }

    /// Whether `ptr` is a block from here. Then it's gone.
    pub fn dealloc(ptr: *mut u8, layout: Layout) -> bool {
        let from = FROM.load(Relaxed);
        if from == 0 || !(from..from + SPACE).contains(&(ptr as usize)) {
            return false;
        }
        NOW.fetch_sub(1, Relaxed);
        // It begins in the first of its pages.
        let pages = ptr as usize / page() * page();
        // SAFETY: the block's own pages: whoever frees it has no use for them any more.
        unsafe {
            let (len, how) = (sizes(layout).1, NOBODYS | libc::MAP_FIXED);
            libc::mmap(pages as *mut _, len, libc::PROT_NONE, how, -1, 0);
        }
        true
    }
}

#[cfg(feature = "alloc-count")]
#[global_allocator]
static COUNTING: counting::Counting = counting::Counting;

#[cfg(all(feature = "count-values", not(feature = "alloc-count")))]
#[global_allocator]
static SPOILED: spoiled::Spoiled = spoiled::Spoiled;

// The heap, the copies and the comparisons `cig`'s own static build has, and its first
// instructions.
#[cfg(not(any(feature = "alloc-count", feature = "count-values")))]
cig_heap::take!();
#[cfg(all(target_arch = "x86_64", target_env = "musl"))]
cig_copy::take!();
#[cfg(target_env = "musl")]
cig_copy::take_compare!();
cigscript::begins_at_once!();
cigscript::unwinds_quietly!();
cig_cold::take!();

/// The process ends as `cig`'s does, at once: with what it holds, which the system takes back
/// in one go.
#[cfg(not(any(feature = "alloc-count", feature = "count-values")))]
fn main() {
    cigscript::cli::process()
}

/// One that counts has something to do behind the script.
#[cfg(any(feature = "alloc-count", feature = "count-values"))]
fn main() {
    #[cfg(feature = "alloc-count")]
    counting::arm();
    let code = cigscript::cli::entry();
    #[cfg(feature = "count-values")]
    cigscript::cli::write_what_is_alive();
    #[cfg(all(feature = "alloc-count", not(unix)))]
    counting::report();
    std::process::exit(code);
}
