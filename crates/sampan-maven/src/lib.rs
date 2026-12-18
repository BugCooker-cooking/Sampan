//! Reads Maven projects without running Maven.
//!
//! [`Reactor::load`] parses the POMs, builds their effective models and
//! resolves every module's dependencies from the local repository. Nothing
//! from the project is executed and nothing is downloaded, so opening an
//! unknown project is safe.

mod model;
mod pom;
mod reactor;
mod resolve;
mod version;

pub use model::{
    Coordinates, Declared, Effective, Environment, Exclusions, Key, ModelStore, Repository, Scope,
};
pub use pom::{PomError, RawPom};
pub use reactor::{
    Compiler, GradleProject, ImportProblem, JavaLevel, Module, ProblemKind, Reactor, Resource, Testing,
    find_root_poms,
};
pub use resolve::{
    Artifact, ClasspathKind, Conflicts, Dependency, Local, Request, Resolution, resolve_request,
};
pub use version::compare as compare_versions;
