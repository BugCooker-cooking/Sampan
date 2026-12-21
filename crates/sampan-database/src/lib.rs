//! What an IDE needs of databases.
//!
//! The databases are reached through the JDBC drivers that a Java project has
//! among its dependencies anyway. They run in a small program of their own,
//! see [`bridge`], that is started with the JDK of the project and only when
//! somebody wants to connect. Everything else is here: what a statement does,
//! what can come next while one types it, what tables look like, and how a
//! changed row becomes a statement.

pub mod bridge;
pub mod complete;
pub mod ddl;
pub mod edit;
pub mod entity;
pub mod export;
pub mod fault;
pub mod format;
pub mod kind;
pub mod mapper;
pub mod query;
pub mod rows;
pub mod script;
pub mod sql;
pub mod structure;
pub mod template;
pub mod words;

pub use bridge::{Bridge, Failure, Why};
pub use kind::{Address, Kind};
pub use structure::{Inspector, Structure};
