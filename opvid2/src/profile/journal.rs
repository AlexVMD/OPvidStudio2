use super::*;
use crate::diagnostics::{Entry, LIMIT};
use std::collections::VecDeque;

// Additive tables only. Older builds can still open the same profile on rollback.
// An unavailable journal must never block job recovery or opening a profile.
impl Profile {
    pub(super) fn init_log(&self) -> Result<()> {
        self.connection()?.execute_batch(
        "CREATE TABLE IF NOT EXISTS activity(id INTEGER PRIMARY KEY, data TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS console_pref(id INTEGER PRIMARY KEY, enabled INTEGER NOT NULL);")
    }
    pub(crate) fn append_log(&self, row: Entry) -> Result<()> {
        let mut db = self.connection()?;
        let tx = db.transaction()?;
        let data = serde_json::to_string(&row).map_err(|_| rusqlite::Error::InvalidQuery)?;
        tx.execute("INSERT INTO activity(data) VALUES(?1)", [data])?;
        tx.execute("DELETE FROM activity WHERE id <= (SELECT id FROM activity ORDER BY id DESC LIMIT 1 OFFSET ?1)",[LIMIT as i64])?;
        tx.commit()
    }
    pub(crate) fn read_log(&self) -> Result<(VecDeque<Entry>, bool)> {
        let db = self.connection()?;
        let show = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM console_pref WHERE id=1 AND enabled=1)",
            [],
            |r| r.get(0),
        )?;
        let mut stmt = db.prepare(
            "SELECT data FROM activity WHERE length(data)<=512 ORDER BY id DESC LIMIT ?1",
        )?;
        let entries = stmt
            .query_map([LIMIT as i64], |r| r.get::<_, String>(0))?
            .filter_map(|s| serde_json::from_str(&s.ok()?).ok())
            .collect();
        Ok((entries, show))
    }
    pub(crate) fn clear_log(&self) -> Result<()> {
        self.connection()?.execute("DELETE FROM activity", [])?;
        Ok(())
    }
    #[cfg(feature = "desktop")]
    pub(crate) fn console_pref(&self, show: bool) -> Result<()> {
        self.connection()?
            .execute("INSERT OR REPLACE INTO console_pref VALUES (1,?1)", [show])?;
        Ok(())
    }
}
