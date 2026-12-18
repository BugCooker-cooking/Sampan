//! Finds JDKs, Maven and Gradle installations, and git.
//!
//! Discovery only reads files. No `java` or `mvn` process is started, so it is
//! fast and safe to run on every launch.

pub mod central;
pub mod git;
pub mod gradle;
pub mod jdk;
pub mod machine;
pub mod maven;

pub use gradle::{GradleOrigin, GradleTool};
pub use jdk::{Jdk, JdkOrigin};
pub use machine::{Machine, Os};
pub use maven::{MavenOrigin, MavenTool};
