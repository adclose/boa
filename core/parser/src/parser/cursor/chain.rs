//! Limits the length of chains.

/// Tracks the length of a chain of productions that the parser reads in a loop, such as `a.b.c`,
/// `a + b + c` or `if … else if …`.
///
/// The parser doesn't recurse for these, but every link still adds a level to the syntax tree, which
/// everything that later walks the tree recurses into. A chain that is too long would overflow the
/// native stack there and abort the process.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Chain {
    /// The depth of the chains that were parsed before this one, next to it.
    outer: usize,

    /// The number of links.
    links: usize,

    /// The depth of the deepest chain within an operand of this one.
    inner: usize,
}

impl Chain {
    /// The maximum depth of chains.
    ///
    /// Compiling a link takes about 1.5 `KiB` of stack in optimized builds, so this fits in the
    /// 8 `MiB` that the main thread usually has. Chains in real code are far shorter.
    const MAX_DEPTH: usize = 4000;

    /// Creates an empty chain.
    pub(super) const fn new(outer: usize) -> Self {
        Self {
            outer,
            links: 0,
            inner: 0,
        }
    }

    /// Adds a link with operands of depth `inner`. Returns `false` if that makes it too deep.
    pub(super) const fn add_link(&mut self, inner: usize) -> bool {
        self.links += 1;
        if inner > self.inner {
            self.inner = inner;
        }
        self.links + self.inner <= Self::MAX_DEPTH
    }

    /// Returns the depth of the chains parsed so far, given the depth of the last operand.
    pub(super) fn end(self, inner: usize) -> usize {
        self.outer.max(self.links + self.inner.max(inner))
    }
}
