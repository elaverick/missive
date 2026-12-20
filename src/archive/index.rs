use crate::archive::Result;
use rusqlite::Connection;

pub(crate) fn rebuild(connection: &Connection) -> Result<()> {
    connection.execute("INSERT INTO messages_fts(messages_fts) VALUES ('rebuild')", [])?;
    Ok(())
}

pub(crate) fn optimize(connection: &Connection) -> Result<()> {
    connection.execute("INSERT INTO messages_fts(messages_fts) VALUES ('optimize')", [])?;
    connection.execute_batch("PRAGMA optimize;")?;
    Ok(())
}

pub(crate) fn verify(connection: &Connection) -> Result<bool> {
    connection.execute(
        "INSERT INTO messages_fts(messages_fts, rank) VALUES ('integrity-check', 1)", []
    )?;
    Ok(true)
}
