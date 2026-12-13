//! Organization stays entirely inside the catalog. Item IDs survive rescans
//! of the same relative path, and foreign keys clean up removed memberships.
use super::*;
use std::collections::HashSet;

pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS collections (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE CHECK (length(trim(name)) > 0)
    );
    CREATE TABLE IF NOT EXISTS members (
        collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
        item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
        PRIMARY KEY(collection_id, item_id)
    ) WITHOUT ROWID;
    CREATE INDEX IF NOT EXISTS members_item ON members(item_id);";

#[derive(Debug, Clone, Default)]
pub struct Collection {
    pub id: i64,
    pub name: String,
    pub members: HashSet<i64>,
}

#[derive(Clone, Debug)]
pub enum CollectionEdit {
    Create(String),
    Rename(i64, String),
    Delete(i64),
    Add(i64),
    Remove(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Annotation {
    pub id: i64,
    pub tags: String,
    pub note: String,
    pub favorite: bool,
    pub rating: u8,
}

impl From<&Item> for Annotation {
    fn from(item: &Item) -> Self {
        Self {
            id: item.id,
            tags: item.tags.clone(),
            note: item.note.clone(),
            favorite: item.favorite,
            rating: item.rating,
        }
    }
}

impl Library {
    pub(super) fn read_collections(db: &Connection) -> Result<Vec<Collection>> {
        let mut out = Vec::<Collection>::new();
        let mut stmt = db.prepare(
            "SELECT c.id, c.name, m.item_id FROM collections c
            LEFT JOIN members m ON m.collection_id=c.id ORDER BY c.name COLLATE NOCASE",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            if out.last().is_none_or(|c| c.id != id) {
                out.push(Collection {
                    id,
                    name: row.get(1)?,
                    members: HashSet::new(),
                });
            }
            if let Some(item) = row.get::<_, Option<i64>>(2)? {
                out.last_mut().unwrap().members.insert(item);
            }
        }
        Ok(out)
    }

    /// The caller receives the new sidebar and affected ID in the same transaction.
    pub fn edit_collection(
        &self,
        edit: &CollectionEdit,
        items: impl IntoIterator<Item = i64>,
    ) -> Result<(Vec<Collection>, i64)> {
        use CollectionEdit::*;
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Create(name) | Rename(_, name) = edit {
            let name = name.trim();
            ensure!(
                !name.is_empty() && name.chars().count() <= 100,
                "Use a name of 1 to 100 characters."
            );
            let ignore = if let Rename(id, _) = edit { *id } else { 0 };
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM collections WHERE name=? AND id<>?)",
                params![name, ignore],
                |r| r.get(0),
            )?;
            ensure!(!exists, "A collection with that name already exists.");
        }
        let id = match edit {
            Create(name) => {
                tx.execute("INSERT INTO collections(name) VALUES(?)", [name.trim()])?;
                tx.last_insert_rowid()
            }
            Rename(id, name) => {
                ensure!(
                    tx.execute(
                        "UPDATE collections SET name=? WHERE id=?",
                        params![name.trim(), id]
                    )? == 1,
                    "Collection no longer exists."
                );
                *id
            }
            Delete(id) => {
                ensure!(
                    tx.execute("DELETE FROM collections WHERE id=?", [id])? == 1,
                    "Collection no longer exists."
                );
                *id
            }
            Add(id) | Remove(id) => *id,
        };
        if matches!(edit, Create(_) | Add(_) | Remove(_)) {
            let mut write = tx.prepare(if matches!(edit, Remove(_)) {
                "DELETE FROM members WHERE collection_id=? AND item_id=?"
            } else {
                "INSERT OR IGNORE INTO members(collection_id,item_id) VALUES(?,?)"
            })?;
            for item in items {
                write.execute([id, item])?;
            }
        }
        let collections = Self::read_collections(&tx)?;
        tx.commit()?;
        Ok((collections, id))
    }

    /// All changes succeed together. A row removed by a concurrent scan rolls
    /// the transaction back, including the items earlier in this edit.
    pub fn annotate_many<'a>(
        &self,
        changes: impl IntoIterator<Item = &'a Annotation>,
    ) -> Result<()> {
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut update =
                tx.prepare("UPDATE items SET rating=?,favorite=?,tags=?,note=? WHERE id=?")?;
            for a in changes {
                ensure!(a.rating <= 5, "Ratings range from zero to five");
                ensure!(
                    update.execute(params![a.rating, a.favorite, a.tags, a.note, a.id])? == 1,
                    "An item is no longer in the catalog. No changes were saved."
                );
            }
        }
        tx.commit()?;
        Ok(())
    }
}
