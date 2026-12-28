// Re-exported so downstream crates can build typed SQL against the connection
// `DataStore::with_conn` lends, without taking their own rusqlite dependency
// (the version must match this crate's).
pub use rusqlite;

pub mod address;
pub mod ask;
pub mod chat;
pub mod context;
pub mod data;
pub mod keys;
pub mod library;
pub mod models;
pub mod permissions;
pub mod settings;
pub mod store;
pub mod time;
pub mod tools;
