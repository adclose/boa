//! Limits the native stack used by nested productions.

use std::hint::black_box;

/// Tracks how much of the native stack the parser uses.
///
/// The parser is recursive, so source code that nests deeply enough would overflow the native stack
/// and abort the process. The stack used by a level of nesting varies greatly between productions
/// and between build profiles, so this measures the actual usage instead of counting levels.
#[derive(Debug, Clone, Copy)]
pub(super) struct StackGuard {
    /// Address of a local variable in the frame that started parsing.
    base: usize,

    /// Maximum distance from `base`, in bytes.
    limit: usize,
}

impl StackGuard {
    /// Optimized builds need less than half of this for the output of any common bundler, and it fits
    /// in the 2 `MiB` that Rust gives to a new thread by default.
    ///
    /// Unoptimized builds use several times more stack per level of nesting, so there it is sized for
    /// the 8 `MiB` that the main thread usually has instead.
    pub(super) const DEFAULT_LIMIT: usize = if cfg!(debug_assertions) {
        4 * 1024 * 1024
    } else {
        1024 * 1024
    };

    /// Creates a guard that measures from the current frame.
    pub(super) fn new() -> Self {
        Self {
            base: stack_address(),
            limit: Self::DEFAULT_LIMIT,
        }
    }

    /// Measures from the current frame from now on.
    pub(super) fn reset(&mut self) {
        self.base = stack_address();
    }

    /// Sets the maximum number of bytes to use.
    pub(super) const fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
    }

    /// Returns `true` if the current frame is past the limit.
    pub(super) fn is_exceeded(self) -> bool {
        // The addresses that Miri gives to local variables aren't related to the stack depth.
        !cfg!(miri) && self.base.abs_diff(stack_address()) > self.limit
    }
}

/// Gets the approximate address of the top of the stack.
#[inline(always)]
#[allow(
    clippy::inline_always,
    reason = "it must measure the frame of the caller"
)]
fn stack_address() -> usize {
    let marker = 0_u8;
    std::ptr::from_ref(black_box(&marker)).addr()
}
