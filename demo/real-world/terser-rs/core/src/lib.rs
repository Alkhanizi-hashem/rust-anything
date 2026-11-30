//! A Rust port of Terser 5.51.4 (BSD-2-Clause), written module by module from `lib/*.js`.
//!
//! The AST mirrors Terser's: [`kinds::Kind`] and [`kinds::Prop`] are generated from `lib/ast.js`,
//! and a [`node::Node`] holds its properties as [`val::Val`]s, so a function ported from Terser
//! reads like the original (`node.get(Prop::expression)`), including mutation in place.
#![forbid(unsafe_code)]

pub mod acorn;
pub mod astjson;
pub mod astload;
pub mod cli;
pub mod commander;
pub mod compress;
pub mod deps;
pub mod domprops;
pub mod equivalent_to;
pub mod mozilla;
pub mod parse;
pub mod propmangle;
pub mod scope;
pub mod transform;
pub mod unicode;
pub mod unicode_out;
pub mod walk;

pub mod compressor_flags;
pub mod fxhash;
pub mod js;
pub mod js_bigint;
pub mod js_builtins;
pub mod js_math;
pub mod js_ops;
pub mod js_regex;
pub mod jsnum;
pub mod jsregex;
pub mod jsvalue;
pub mod kinds;
pub mod kinds_ctor;
pub mod minify;
pub mod native_objects;
pub mod node;
pub mod output;
pub mod size;
pub mod sourcemap;
pub mod utils;
pub mod val;

pub use kinds::{Kind, Prop};
pub use node::Node;
pub use val::{Token, Val};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js;

    #[test]
    fn kinds_follow_the_class_table() {
        assert!(Kind::Assign.is_a(Kind::Binary));
        assert!(Kind::Defun.is_a(Kind::Scope));
        assert!(!Kind::Binary.is_a(Kind::Assign));
        assert!(Kind::Binary.props().contains(&Prop::left));
    }

    #[test]
    fn a_node_reads_and_writes_its_properties() {
        let left = Node::new(Kind::Number, &[(Prop::value, Val::Num(1.0))]);
        let b = Node::new(
            Kind::Binary,
            &[
                (Prop::operator, "+".into()),
                (Prop::left, left.clone().into()),
            ],
        );
        assert_eq!(b.str(Prop::operator).as_deref(), Some("+"));
        assert!(b.node(Prop::left).unwrap().same(&left));
        assert!(b.get(Prop::right).is_undef());
        b.set_x("fixed", Val::Bool(true));
        assert!(b.x("fixed").truthy());
    }

    #[test]
    fn lone_surrogates_survive() {
        let s = js::from_units(&[0x61, 0xD800, 0x62]);
        assert_eq!(js::length(&s), 3);
        assert_eq!(js::units(&s), vec![0x61, 0xD800, 0x62]);
        assert_eq!(js::length("😀"), 2);
    }
}
