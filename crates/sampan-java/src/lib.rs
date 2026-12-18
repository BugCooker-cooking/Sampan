//! Understands Java without a JVM.
//!
//! Declarations come from three places and end up in the same shape
//! ([`decl::TypeDecl`]): source files through tree-sitter, class files in
//! jars, and the module image of a JDK. [`types`] connects them into one graph,
//! and [`infer`] uses it to find out what the code in a file refers to.

pub mod classfile;
pub mod decl;
pub mod exceptions;
pub mod format;
pub mod infer;
pub mod javadoc;
pub mod jimage;
pub mod library;
pub mod lombok;
pub mod names;
pub mod places;
pub mod syntax;
pub mod types;
