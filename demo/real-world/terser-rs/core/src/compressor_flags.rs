//! `lib/compress/compressor-flags.js`: bit flags stored in `node.flags`.
//!
//! They are set and unset during compression and keep information on the node without extra
//! fields. The bit values are the JavaScript's.
use crate::node::Node;

pub const UNUSED: u32 = 0b00000001;
pub const TRUTHY: u32 = 0b00000010;
pub const FALSY: u32 = 0b00000100;
pub const UNDEFINED: u32 = 0b00001000;
pub const INLINED: u32 = 0b00010000;
/// Nodes to which values are ever written. Used when keep_assign is part of the unused option string.
pub const WRITE_ONLY: u32 = 0b00100000;

// information specific to a single compression pass
pub const SQUEEZED: u32 = 0b0000000100000000;
pub const OPTIMIZED: u32 = 0b0000001000000000;
pub const TOP: u32 = 0b0000010000000000;
pub const CLEAR_BETWEEN_PASSES: u32 = SQUEEZED | OPTIMIZED | TOP;

/// `node.flags & flag`, as a boolean: every caller of the JavaScript's `has_flag` uses it only for
/// its truthiness.
pub fn has_flag(node: &Node, flag: u32) -> bool {
    node.flags() & flag != 0
}

/// `node.flags |= flag`.
pub fn set_flag(node: &Node, flag: u32) {
    node.set_flags(node.flags() | flag);
}

/// `node.flags &= ~flag`.
pub fn clear_flag(node: &Node, flag: u32) {
    node.set_flags(node.flags() & !flag);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::Kind;

    #[test]
    fn bit_values_are_the_javascripts() {
        assert_eq!(
            [UNUSED, TRUTHY, FALSY, UNDEFINED, INLINED, WRITE_ONLY],
            [1, 2, 4, 8, 16, 32]
        );
        assert_eq!([SQUEEZED, OPTIMIZED, TOP], [256, 512, 1024]);
        assert_eq!(CLEAR_BETWEEN_PASSES, 1792);
    }

    #[test]
    fn set_has_clear() {
        let n = Node::new(Kind::Null, &[]);
        assert!(!has_flag(&n, TRUTHY));
        set_flag(&n, TRUTHY | TOP);
        assert!(has_flag(&n, TRUTHY) && has_flag(&n, TOP) && !has_flag(&n, FALSY));
        clear_flag(&n, CLEAR_BETWEEN_PASSES);
        assert_eq!(n.flags(), TRUTHY);
    }
}
