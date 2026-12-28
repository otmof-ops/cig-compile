// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! The runtime: `cig`, exactly as `src/main.rs` in CigScript starts it.
//! A program is this binary with its script appended; with none appended,
//! this is `cig` of the version cigcompile pins.
//!
//! Built with `--features alloc-count` (a bench-only build, #30), it counts
//! every allocation and the bytes asked for, and writes the two numbers to
//! the file named by `CIG_ALLOC_FILE` as it exits; `cigcompile bench
//! --alloc` reads them. A release build has none of this.
//!
//! Built with `--features count-values`, for the suite, it says what the
//! script left behind, and what it frees is spoiled ([`spoiled`]).

#[cfg(feature = "alloc-count")]
mod counting {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    static ALLOCS: AtomicU64 = AtomicU64::new(0);
    static BYTES: AtomicU64 = AtomicU64::new(0);

    /// The system allocator, counting. A `realloc` counts as one allocation
    /// of its new size, so growing a vector shows as the allocations it costs.
    pub struct Counting;

    // SAFETY: every method forwards to `System` with the arguments it was
    // given and returns what it returns; the counters are atomics.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            ALLOCS.fetch_add(1, Relaxed);
            BYTES.fetch_add(layout.size() as u64, Relaxed);
            System.alloc(layout)
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            ALLOCS.fetch_add(1, Relaxed);
            BYTES.fetch_add(layout.size() as u64, Relaxed);
            System.alloc_zeroed(layout)
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            System.dealloc(ptr, layout)
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            ALLOCS.fetch_add(1, Relaxed);
            BYTES.fetch_add(new_size as u64, Relaxed);
            System.realloc(ptr, layout, new_size)
        }
    }

    /// Write the counts to `CIG_ALLOC_FILE`, read before the write so the
    /// report does not count itself.
    pub fn report() {
        let (n, b) = (ALLOCS.load(Relaxed), BYTES.load(Relaxed));
        if let Some(path) = std::env::var_os("CIG_ALLOC_FILE") {
            let _ = std::fs::write(path, format!("{n} {b}\n"));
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

/// The heap of the suite's runtime: what is freed is overwritten, and not handed
/// out again for a while. Machine code reads values that others hold. When it reads
/// one whose last holder is gone, what was there is mostly there still, and the
/// program prints what it should. Here it finds a tag that no value has, a count
/// that nobody made and an address of nothing. And a block that somebody wrote to
/// after it was freed ends the process when its turn comes to be handed out.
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
            System.alloc(layout)
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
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
                    let _ = std::io::Write::write_all(
                        &mut std::io::stderr(),
                        b"cig-runtime: memory was written to after it was freed\n",
                    );
                    std::process::abort();
                }
                System.dealloc(ptr, Layout::from_size_align_unchecked(before.1, before.2));
            }
        }
    }
}

#[cfg(feature = "alloc-count")]
#[global_allocator]
static COUNTING: counting::Counting = counting::Counting;

#[cfg(all(feature = "count-values", not(feature = "alloc-count")))]
#[global_allocator]
static SPOILED: spoiled::Spoiled = spoiled::Spoiled;

// The heap and the copies `cig`'s own static build has.
#[cfg(not(any(feature = "alloc-count", feature = "count-values")))]
cig_heap::take!();
#[cfg(all(target_arch = "x86_64", target_env = "musl"))]
cig_copy::take!();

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
