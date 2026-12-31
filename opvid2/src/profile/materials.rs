//! The list of materials. Additive tables only: earlier builds ignore them and
//! can still open the same profile. Jobs stay the single source of results.
use super::*;
use std::collections::HashMap;

// AUTOINCREMENT: links of old jobs stay after a removal, so a new material must
// never get the number of a removed one.
pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS materials(
 id INTEGER PRIMARY KEY AUTOINCREMENT,
 created TEXT NOT NULL DEFAULT (datetime('now','localtime')),
 data TEXT NOT NULL, link BLOB, cover BLOB
);
CREATE TABLE IF NOT EXISTS material_jobs(
 job INTEGER PRIMARY KEY, material INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS layout(
 id INTEGER PRIMARY KEY CHECK(id=1), panel INTEGER NOT NULL,
 text INTEGER NOT NULL, translation INTEGER NOT NULL
);";

#[derive(Debug)]
pub(crate) struct Record {
    pub id: i64,
    pub created: String,
    pub data: String,
    pub link: Option<Vec<u8>>,
    pub cover: Option<Vec<u8>>,
}
impl Profile {
    pub(crate) fn materials(&self) -> Result<Vec<Record>> {
        self.connection()?
            .prepare(
                "SELECT id,created,data,link,cover FROM materials ORDER BY created DESC,id DESC",
            )?
            .query_map([], |r| {
                Ok(Record {
                    id: r.get(0)?,
                    created: r.get(1)?,
                    data: r.get(2)?,
                    link: r.get(3)?,
                    cover: r.get(4)?,
                })
            })?
            .collect()
    }
    /// The time comes from an earlier job when the list is filled from history.
    pub(crate) fn add_material(
        &self,
        data: &str,
        link: Option<&[u8]>,
        created: Option<&str>,
    ) -> Result<(i64, String)> {
        self.connection()?.query_row(
            "INSERT INTO materials(created,data,link)
             VALUES(COALESCE(?1,datetime('now','localtime')),?2,?3) RETURNING id,created",
            params![created, data, link],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }
    pub(crate) fn save_material(&self, id: i64, data: &str) -> Result<()> {
        self.connection()?.execute(
            "UPDATE materials SET data=?2 WHERE id=?1",
            params![id, data],
        )?;
        Ok(())
    }
    pub(crate) fn save_cover(&self, id: i64, cover: &[u8]) -> Result<()> {
        self.connection()?.execute(
            "UPDATE materials SET cover=?2 WHERE id=?1",
            params![id, cover],
        )?;
        Ok(())
    }
    /// The job links stay, so the removed material does not return from history.
    pub(crate) fn remove_material(&self, id: i64) -> Result<()> {
        self.connection()?
            .execute("DELETE FROM materials WHERE id=?1", [id])?;
        Ok(())
    }
    /// The files are gone already. The numbers of the jobs stay taken, everything
    /// that tells about the material is wiped out of them.
    pub(crate) fn purge_material(&self, id: i64, jobs: &[i64]) -> Result<()> {
        let mut db = self.connection()?;
        let tx = db.transaction()?;
        for job in jobs {
            tx.execute(
                "UPDATE jobs SET source='',destination='',fingerprint=zeroblob(32),result_hash=NULL,
                 download=NULL,follow=NULL,detected=NULL,status='cancelled' WHERE id=?1",
                [job],
            )?;
            tx.execute("DELETE FROM instruction_steps WHERE job=?1", [job])?;
            tx.execute("DELETE FROM codex_jobs WHERE job=?1", [job])?;
        }
        tx.execute("DELETE FROM materials WHERE id=?1", [id])?;
        tx.commit()
    }
    /// The list beside the material and the stages of a new link: text, translation.
    pub(crate) fn layout(&self) -> Result<(bool, [bool; 2])> {
        self.connection()?.query_row(
            "SELECT panel,text,translation FROM layout WHERE id=1",
            [],
            |r| Ok((r.get(0)?, [r.get(1)?, r.get(2)?])),
        )
    }
    pub(crate) fn save_layout(&self, panel: bool, chain: [bool; 2]) -> Result<()> {
        self.connection()?.execute(
            "INSERT OR REPLACE INTO layout VALUES(1,?1,?2,?3)",
            params![panel, chain[0], chain[1]],
        )?;
        Ok(())
    }
    pub(crate) fn assign_job(&self, job: i64, material: i64) -> Result<()> {
        self.connection()?.execute(
            "INSERT OR REPLACE INTO material_jobs(job,material) VALUES(?1,?2)",
            [job, material],
        )?;
        Ok(())
    }
    pub(crate) fn assigned_jobs(&self) -> Result<HashMap<i64, i64>> {
        self.connection()?
            .prepare("SELECT job,material FROM material_jobs")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }
    /// Today and yesterday as YYYY-MM-DD in local time.
    pub(crate) fn days(&self) -> Result<(String, String)> {
        self.connection()?.query_row(
            "SELECT date('now','localtime'),date('now','localtime','-1 day')",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }
}

#[cfg(test)]
#[test]
fn materials_survive_reopening_and_keep_the_profile_version_of_beta_11() {
    let home = tempfile::tempdir().unwrap();
    let (db, _, _) = Profile::open(home.path()).unwrap();
    let (old, created) = db
        .add_material("{}", None, Some("2026-01-02 03:04:05"))
        .unwrap();
    assert_eq!(created, "2026-01-02 03:04:05");
    let (new, _) = db.add_material("{\"a\":1}", Some(b"link"), None).unwrap();
    db.save_cover(new, b"cover").unwrap();
    db.save_material(old, "{\"b\":2}").unwrap();
    db.assign_job(7, new).unwrap();
    drop(db);
    let (db, _, _) = Profile::open(home.path()).unwrap();
    let rows = db.materials().unwrap();
    assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), [new, old]);
    assert_eq!(rows[0].link.as_deref(), Some(b"link".as_slice()));
    assert_eq!(rows[0].cover.as_deref(), Some(b"cover".as_slice()));
    assert_eq!(rows[1].data, "{\"b\":2}");
    db.remove_material(new).unwrap();
    assert_eq!(db.assigned_jobs().unwrap()[&7], new);
    let (next, _) = db.add_material("{}", None, None).unwrap();
    assert!(next > new, "the next material would inherit job 7");
    let version: i64 = db
        .connection()
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 12);
}
/// The profile looks as if an earlier build had left it.
#[cfg(all(test, feature = "desktop"))]
pub(crate) fn forget_materials(db: &Profile) {
    db.connection()
        .unwrap()
        .execute_batch("DELETE FROM materials; DELETE FROM material_jobs;")
        .unwrap();
}
