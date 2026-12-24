//! Opening, migrating, reading and writing.

/// The database. A copy is cheap and means the same one. LIB-01 fills it.
#[derive(Clone, Debug)]
pub struct Db;
