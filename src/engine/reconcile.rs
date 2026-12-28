//! Keep organization tied to files across renames, refreshes, and temporary
//! absences. Never attach annotations to a new occupant just by name.
use super::*;

pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS retained (
        id INTEGER PRIMARY KEY,
        catalog_id INTEGER NOT NULL REFERENCES catalogs(id) ON DELETE CASCADE,
        path BLOB NOT NULL, file_key TEXT, checksum TEXT,
        folder INTEGER NOT NULL, archived INTEGER NOT NULL,
        rating INTEGER NOT NULL, favorite INTEGER NOT NULL,
        tags TEXT NOT NULL, note TEXT NOT NULL
    );
    CREATE INDEX IF NOT EXISTS retained_catalog ON retained(catalog_id);
    CREATE TABLE IF NOT EXISTS retained_members (
        item_id INTEGER NOT NULL REFERENCES retained(id) ON DELETE CASCADE,
        collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
        PRIMARY KEY(item_id, collection_id)
    ) WITHOUT ROWID;";

/// Preserve IDs (including any concurrent edits and collection memberships)
/// only for unambiguous matches. Moving all affected paths into SQLite's TEXT
/// storage class first allows swaps and cycles without colliding with native
/// BLOB paths. The temporary paths are never visible outside this transaction.
pub(super) fn apply(db: &Connection, catalog: i64, relinked: bool) -> Result<()> {
    // A one-to-one match by native path and non-null identity rules out
    // moves, departures and newly occupied paths. Metadata and contents can
    // still change and are updated by the subsequent snapshot upsert.
    if !relinked
        && db.query_row(
            "SELECT count(*)=(SELECT count(*) FROM staged) AND count(s.path)=count(*)
         FROM items i LEFT JOIN staged s ON s.path=i.path AND s.file_key=i.file_key
           AND s.folder=i.folder AND s.archived=i.archived
         WHERE i.catalog_id=?",
            [catalog],
            |row| row.get::<_, bool>(0),
        )?
    {
        return Ok(());
    }
    db.execute_batch(
        "CREATE TEMP TABLE moves(id INTEGER PRIMARY KEY, path BLOB UNIQUE);
         CREATE TEMP TABLE departing(id INTEGER PRIMARY KEY);
         CREATE TEMP VIEW known AS
           SELECT id,catalog_id,path,file_key,folder,archived,checksum,1 AS present FROM items
           UNION ALL
           SELECT id,catalog_id,path,file_key,folder,archived,checksum,0 FROM retained;",
    )?;
    db.execute(
        "WITH old AS (
            SELECT id, path, file_key, folder, archived, present FROM known
            WHERE catalog_id=? AND file_key IS NOT NULL GROUP BY file_key HAVING COUNT(*)=1
         ), next AS (
            SELECT path, file_key, folder, archived FROM staged
            WHERE file_key IS NOT NULL GROUP BY file_key HAVING COUNT(*)=1
         )
         INSERT INTO moves SELECT old.id, next.path FROM old JOIN next USING(file_key,folder,archived)
         WHERE old.path != next.path OR NOT old.present",
        [catalog],
    )?;
    // A copy followed by removal across filesystems has a different file ID.
    // A same-path digest can also recover an absent item on a filesystem
    // without file IDs. Never displace a live item or override conflicting
    // file IDs without an explicit reconnect.
    db.execute(
        "WITH old AS (
            SELECT id,path,checksum,file_key,present FROM known
            WHERE catalog_id=?1 AND checksum IS NOT NULL GROUP BY checksum HAVING COUNT(*)=1
         ), next AS (
            SELECT path,checksum,file_key FROM staged WHERE checksum IS NOT NULL
            GROUP BY checksum HAVING COUNT(*)=1
         )
         INSERT OR IGNORE INTO moves SELECT old.id, next.path FROM old JOIN next USING(checksum)
         WHERE (?2 AND old.path=next.path AND old.file_key IS NOT next.file_key)
         OR (NOT EXISTS(SELECT 1 FROM items WHERE catalog_id=?1 AND path=next.path)
             AND ((old.path != next.path AND NOT EXISTS(SELECT 1 FROM staged WHERE path=old.path))
                  OR (old.path=next.path AND NOT old.present
                      AND old.file_key IS NULL AND next.file_key IS NULL)))",
        params![catalog, relinked],
    )?;
    db.execute(
        "INSERT INTO departing SELECT id FROM items WHERE catalog_id=? AND id NOT IN (SELECT id FROM moves)
         AND NOT EXISTS (
            SELECT 1 FROM staged s WHERE s.path=items.path
            AND s.folder=items.folder AND s.archived=items.archived
            AND (s.file_key=items.file_key OR
                 (items.file_key IS NULL AND s.created=items.created
                  AND (s.folder OR (s.size=items.size AND s.modified=items.modified AND s.nanos=items.nanos))))
         )", [catalog],
    )?;
    // Only retain local organization with evidence for a later match. No
    // extracted content or cached thumbnails survive through this table.
    // Drive updates and restores from moves so a small refresh doesn't
    // walk unrelated catalogs or the entire set of retained annotations.
    db.execute_batch(
        "INSERT INTO retained
         SELECT id,catalog_id,path,file_key,checksum,folder,archived,rating,favorite,tags,note FROM items
         WHERE id IN (SELECT id FROM departing) AND (file_key IS NOT NULL OR checksum IS NOT NULL)
         AND (rating>0 OR favorite OR tags!='' OR note!=''
              OR EXISTS(SELECT 1 FROM members WHERE item_id=items.id));
         INSERT INTO retained_members SELECT item_id,collection_id FROM members
         WHERE item_id IN (SELECT id FROM departing) AND item_id IN (SELECT id FROM retained);
         DELETE FROM items WHERE id IN (SELECT id FROM departing);
         UPDATE items SET path=CAST(id AS TEXT) WHERE id IN (SELECT id FROM moves);
         UPDATE items SET path=(SELECT path FROM moves WHERE id=items.id)
         WHERE id IN (SELECT id FROM moves);
         INSERT INTO items(id,catalog_id,path,folder,archived,size,modified,nanos,created,
              thumbnail,miniature,details,file_key,checksum,finder_tags,finder_color,finder_comment,rating,favorite,tags,note)
         SELECT r.id,r.catalog_id,s.path,s.folder,s.archived,s.size,s.modified,s.nanos,s.created,
              s.thumbnail,s.miniature,s.details,s.file_key,s.checksum,s.finder_tags,s.finder_color,s.finder_comment,
              r.rating,r.favorite,r.tags,r.note
         FROM moves m CROSS JOIN retained r ON r.id=m.id JOIN staged s ON s.path=m.path
         WHERE NOT EXISTS(SELECT 1 FROM items WHERE catalog_id=r.catalog_id AND path=s.path);
         INSERT INTO members SELECT collection_id,item_id FROM retained_members
         WHERE item_id IN (SELECT id FROM moves) AND item_id IN (SELECT id FROM items);
         DELETE FROM retained WHERE id IN (SELECT id FROM moves) AND id IN (SELECT id FROM items);",
    )?;
    Ok(())
}
