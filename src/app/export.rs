//! Export one snapshot in the displayed order, even if the query changes
//! while the system save dialog is open. Never overwrite an existing file.
use super::*;
use std::{
    collections::HashMap,
    fs::File,
    io::{BufWriter, Write},
};

impl Workspace {
    pub(super) fn export(&self, cx: &mut Cx) {
        self.export_rows(self.results.clone(), cx)
    }

    pub(super) fn export_selection(&self, cx: &mut Cx) {
        self.export_rows(self.selected_rows(), cx)
    }

    fn export_rows(&self, rows: Arc<Vec<usize>>, cx: &mut Cx) {
        let index = self.index.clone();
        self.choose_csv(
            "openNF.csv",
            "item",
            move |path| write_csv(path, &index, &rows),
            cx,
        )
    }

    pub(super) fn export_catalogs(&self, ids: Vec<i64>, cx: &mut Cx) {
        let index = self.index.clone();
        let cards = self.prefs.tree.cards.clone();
        self.choose_csv(
            "Catalogs.csv",
            "catalog",
            move |path| write_catalogs(path, &index, &cards, &ids),
            cx,
        )
    }

    fn choose_csv(
        &self,
        filename: &str,
        unit: &'static str,
        writer: impl FnOnce(&Path) -> anyhow::Result<usize> + Send + 'static,
        cx: &mut Cx,
    ) {
        let home = std::env::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let request = cx.prompt_for_new_path(&home, Some(filename));
        let job = cx.background_spawn(async move {
            match request.await {
                Ok(Ok(Some(dest))) => Some(writer(&dest)),
                Ok(Err(e)) => Some(Err(e)),
                _ => None,
            }
        });
        cx.spawn(async move |this, cx| {
            let Some(result) = job.await else { return };
            let _ = this.update(cx, |s, cx| match result {
                Ok(n) => s.flash(
                    format!("Exported {n} {unit}{}", if n == 1 { "" } else { "s" }),
                    cx,
                ),
                Err(e) => s.flash(format!("Export failed. {e}"), cx),
            });
        })
        .detach();
    }
}

// RFC 4180 quoting plus a leading apostrophe for spreadsheet formulas.
fn cell(value: &str) -> String {
    let guard = if value.trim_start().starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{guard}{}\"", value.replace('"', "\"\""))
}

fn output(path: &Path) -> anyhow::Result<BufWriter<File>> {
    match File::create_new(path) {
        Ok(file) => Ok(BufWriter::new(file)),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            anyhow::bail!("A file with this name already exists. Choose another name.")
        }
        Err(e) => Err(e.into()),
    }
}

fn write_catalogs(
    path: &Path,
    index: &Index,
    cards: &HashMap<i64, library::Card>,
    ids: &[i64],
) -> anyhow::Result<usize> {
    let mut out = output(path)?;
    write!(
        out,
        "Catalog,Root path,Folder,Location,Online,Last scan,Items,Indexed bytes,Capacity at scan,Free at scan,Skipped,SHA-256 enabled,Notes\r\n"
    )?;
    let blank = library::Card::default();
    for &id in ids {
        let c = index
            .source(id)
            .ok_or_else(|| anyhow::anyhow!("Catalog unavailable"))?;
        let card = cards.get(&id).unwrap_or(&blank);
        write!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{},{}\r\n",
            cell(&c.name),
            cell(&shell_path(c.root.clone()).to_string_lossy()),
            cell(&card.folder),
            cell(&card.location),
            index.online.contains(&id),
            cell(&date(c.scanned, true)),
            c.count,
            c.bytes,
            c.capacity.map(|n| n.to_string()).unwrap_or_default(),
            c.available.map(|n| n.to_string()).unwrap_or_default(),
            c.skipped,
            c.options.checksums,
            cell(&card.notes)
        )?;
    }
    out.flush()?;
    Ok(ids.len())
}

pub(super) fn memberships<'a>(index: &'a Index, rows: &[usize]) -> HashMap<i64, Vec<&'a str>> {
    let mut names = HashMap::<i64, Vec<&str>>::new();
    if index.collections.is_empty() {
        return names;
    }
    let selected = (rows.len() < index.items.len()).then(|| {
        rows.iter()
            .map(|&n| index.items[n].id)
            .collect::<HashSet<_>>()
    });
    for collection in index.collections.iter() {
        let mut add = |&id: &i64| names.entry(id).or_default().push(&collection.name);
        if let Some(ids) = &selected {
            ids.intersection(&collection.members).for_each(add);
        } else {
            for id in &collection.members {
                add(id);
            }
        }
    }
    names
}

pub(super) fn write_csv(path: &Path, index: &Index, rows: &[usize]) -> anyhow::Result<usize> {
    let mut out = output(path)?;
    // Keep the original 15 columns stable. A blank checksum-match cell
    // distinguishes an unchecked file from a file with a known, unmatched hash.
    write!(
        out,
        "Catalog,Relative path,Kind,Bytes,Modified,Created,Archived,Rating,Favorite,Tags,Note,Metadata,SHA-256,Finder Tags,Finder Color,Name,Collections,Catalog online,Last scan,Preview saved,Possible duplicate,Matching SHA-256,Finder comment\r\n"
    )?;
    let collections = memberships(index, rows);
    for &idx in rows {
        let i = &index.items[idx];
        let catalog = index
            .source(i.catalog_id)
            .ok_or_else(|| anyhow::anyhow!("Catalog unavailable"))?;
        let verified = match i.checksum.as_deref() {
            None | Some("") => "",
            _ if index.verified.contains(&idx) => "true",
            _ => "false",
        };
        write!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\r\n",
            cell(&catalog.name),
            cell(&i.path.to_string_lossy()),
            i.kind.label(),
            i.size,
            cell(&date(i.modified, true)),
            cell(&date(i.created, true)),
            i.archived,
            i.rating,
            i.favorite,
            cell(&i.tags),
            cell(&i.note),
            cell(&i.details),
            cell(i.checksum.as_deref().unwrap_or("")),
            cell(&i.finder_tags),
            i.finder_color,
            cell(&name(i)),
            cell(
                &collections
                    .get(&i.id)
                    .map(|n| n.join("\n"))
                    .unwrap_or_default()
            ),
            index.online.contains(&catalog.id),
            cell(&date(catalog.scanned, true)),
            i.thumbnail.is_some(),
            index.copies.contains(&idx),
            verified,
            cell(&i.finder_comment)
        )?;
    }
    out.flush()?;
    Ok(rows.len())
}

#[cfg(test)]
mod tests {
    use super::cell;
    #[test]
    fn escapes_cells_and_formula_prefixes() {
        assert_eq!(cell("a,\"b\""), "\"a,\"\"b\"\"\"");
        assert_eq!(cell("=1+1"), "\"'=1+1\"");
        assert_eq!(cell(" \n@abc"), "\"' \n@abc\"");
    }

    #[cfg(feature = "visual-test")]
    #[gpui::test]
    fn csv_includes_only_matching_memberships_and_marks_unknown_checksums(
        cx: &mut gpui::TestAppContext,
    ) {
        use opennf::engine::Collection;
        use std::{fs, sync::Arc};
        let (home, view, cx) = crate::app::tests::workspace(cx);
        let items = home.0.join("items.csv");
        let catalogs = home.0.join("catalogs.csv");
        let has_preview = view.read_with(cx, |s, _| {
            let mut index = (*s.index).clone();
            let id = index.items[s.results[0]].id;
            index.collections = Arc::new(vec![
                Collection {
                    id: 1,
                    name: "Press \"A\"".into(),
                    members: [id].into(),
                },
                Collection {
                    id: 2,
                    name: "Client, review".into(),
                    members: [id].into(),
                },
                Collection {
                    id: 3,
                    name: "Other".into(),
                    members: [index.items[s.results[1]].id].into(),
                },
            ]);
            index.online = Arc::default();
            assert_eq!(
                super::write_csv(&items, &index, &s.results[..1]).unwrap(),
                1
            );
            let cards = [(
                1,
                super::library::Card {
                    folder: "Photos".into(),
                    location: "Bay, 2".into(),
                    notes: "=formula".into(),
                },
            )]
            .into();
            assert_eq!(
                super::write_catalogs(&catalogs, &index, &cards, &[1]).unwrap(),
                1
            );
            assert!(super::write_catalogs(&catalogs, &index, &cards, &[]).is_err());
            index.items[s.results[0]].thumbnail.is_some()
        });
        let items = fs::read_to_string(items).unwrap();
        assert_eq!(items.lines().next().unwrap().split(',').count(), 23);
        assert!(items.contains("\"alpha.txt\",\"Press \"\"A\"\"\nClient, review\",false,"));
        assert!(!items.contains("Other"));
        assert!(items.ends_with(&format!(",{has_preview},false,,\"\"\r\n")));
        let catalogs = fs::read_to_string(catalogs).unwrap();
        assert_eq!(catalogs.lines().count(), 2);
        assert!(catalogs.contains("source\",\"Photos\",\"Bay, 2\",false,"));
        assert!(catalogs.ends_with(",\"'=formula\"\r\n"));
    }
}
