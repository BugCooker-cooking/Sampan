//! Reads Gradle builds without running Gradle.
//!
//! Build scripts are programs, and running them would run the project's code,
//! so they are read instead: the shapes that declare plugins, dependencies,
//! Java versions and source folders are understood, in Groovy and in Kotlin,
//! and everything else is skipped. Dependencies are resolved from Gradle's
//! cache and the local Maven repository, without going online.

pub mod build;
pub mod catalog;
pub mod eval;
pub mod lexer;
mod load;
pub mod properties;
pub mod syntax;

pub use load::{find_roots, load, user_home};
