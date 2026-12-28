use super::*;
use opennf::engine::Relink;

impl Workspace {
    pub(super) fn catalog_command(
        &mut self,
        cmd: Cmd,
        old: Option<Dialog>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        let Some(source) = self.menu_source(&old) else {
            return;
        };
        let id = source.id;
        if matches!(cmd, Cmd::CatalogInfo) {
            self.dialog = Some(Dialog::CatalogDetails(id));
            return;
        }
        if self.progress.is_some() || self.loading || self.history.busy {
            self.flash("Wait for the current catalog task to finish.", cx);
            return;
        }
        match cmd {
            Cmd::RenameCatalog => {
                self.collection_name
                    .update(cx, |f, cx| f.set_text(source.name.clone(), cx));
                self.dialog = Some(Dialog::RenameSource(id));
                self.collection_name.focus_handle(cx).focus(w, cx);
            }
            Cmd::SaveCatalogName if matches!(old,Some(Dialog::RenameSource(owner)) if owner==id) => {
                let name = self.collection_name.read(cx).text().trim().to_string();
                if name.chars().count() > 100 {
                    self.dialog = old;
                    self.collection_name.focus_handle(cx).focus(w, cx);
                    self.flash("Use a name of up to 100 characters.", cx);
                    return;
                }
                self.update_source(
                    move |lib| lib.rename_catalog(id, &name),
                    "Catalog name saved",
                    cx,
                );
            }
            Cmd::RelinkCatalog => {
                let request = cx.prompt_for_paths(PathPromptOptions {
                    directories: true,
                    files: false,
                    multiple: false,
                    prompt: Some("Choose the new location of this catalog".into()),
                });
                cx.spawn(async move |this, cx| {
                    let path = match request.await {
                        Ok(Ok(Some(paths))) => paths.into_iter().next(),
                        Ok(Err(e)) => {
                            let _ = this.update(cx, |s, cx| s.flash(e.to_string(), cx));
                            return;
                        }
                        _ => None,
                    };
                    if let Some(path) = path {
                        let _ = this.update(cx, |s, cx| s.check_location(id, path, cx));
                    }
                })
                .detach();
            }
            Cmd::ApplyRelink => {
                if let Some(Dialog::Relink(plan)) = old
                    && plan.id == id
                {
                    self.update_source(
                        move |lib| lib.relink(&plan),
                        "Catalog reconnected. Refresh to index any new files.",
                        cx,
                    );
                }
            }
            _ => {}
        }
    }

    fn check_location(&mut self, id: i64, path: PathBuf, cx: &mut Cx) {
        if self.loading
            || self.progress.is_some()
            || self.history.busy
            || self.index.source(id).is_none()
        {
            self.flash("Catalog changed. Choose the new location again.", cx);
            return;
        }
        self.loading = true;
        let lib = self.lib.clone();
        let job = cx.background_spawn(async move { lib.check_relink(id, &path) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                s.loading = false;
                match result {
                    Ok(plan) if s.dialog.is_none() && s.index.source(id).is_some() => {
                        s.dialog = Some(Dialog::Relink(Arc::new(plan)));
                    }
                    Ok(_) => s.flash("Catalog changed. Choose the new location again.", cx),
                    Err(e) => s.flash(format!("Cannot reconnect. {e:#}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn update_source(
        &mut self,
        change: impl FnOnce(&Library) -> anyhow::Result<()> + Send + 'static,
        success: &'static str,
        cx: &mut Cx,
    ) {
        self.loading = true;
        let lib = self.lib.clone();
        let job = cx.background_spawn(async move { change(&lib) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                s.loading = false;
                match result {
                    Ok(()) => {
                        s.flash(success, cx);
                        s.reload(None, cx);
                    }
                    Err(e) => s.flash(format!("Catalog unchanged. {e:#}"), cx),
                }
            });
        })
        .detach();
    }

    pub(super) fn catalog_details(&self, id: i64, cx: &Cx) -> Div {
        let mut panel = dialogs::modal("Catalog information", cx).w(px(526.));
        let Some(source) = self.index.source(id) else {
            return panel;
        };
        let online = self.index.online.contains(&source.id);
        let opts = source.options;
        let mut options = vec![
            opts.max_depth
                .map_or("All levels".to_owned(), |n| format!("Depth {n}")),
        ];
        let previews = if !opts.previews {
            "Off".into()
        } else if opts.preview_mode == opennf::media::PreviewMode::Embedded {
            "Embedded when available, otherwise up to 640 px".into()
        } else {
            format!("Up to {} px on the longest edge", opts.preview_mode.edge())
        };
        if opts.archives {
            options.push("ZIP contents".into());
        }
        if opts.hidden {
            options.push("Hidden files".into());
        }
        if opts.finder_comments {
            options.push("Finder comments".into());
        }
        if opts.checksums {
            options.push("SHA-256".into());
        }
        if opts.auto_refresh {
            options.push("On mount".into());
        }
        panel = panel
            .gap(px(11.))
            .child(
                row()
                    .gap(px(11.))
                    .child(glyph("drive", 26., ACCENT))
                    .child(bold(source.name.clone(), 16., TEXT).flex_1())
                    .child(dot(if online { GOOD } else { FAINT }))
                    .child(label(if online { "Online" } else { "Offline" }, 12., SOFT)),
            )
            .child(source_path(&source.root, cx))
            .child(line());
        if let (Some(total), Some(free)) = (source.capacity, source.available) {
            let used = 1.0 - (free as f32 / total.max(1) as f32).clamp(0., 1.);
            panel = panel.child(
                col()
                    .gap(px(6.))
                    .child(
                        row()
                            .justify_between()
                            .child(bold(
                                format!("{} free of {}", byte_size(free), byte_size(total)),
                                12.,
                                TEXT,
                            ))
                            .child(label("At last scan", 11.5, FAINT)),
                    )
                    .child(
                        row()
                            .h(px(6.))
                            .w_full()
                            .bg(rgb(BASE))
                            .rounded(px(3.))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(used))
                                    .rounded(px(3.))
                                    .bg(rgb(if used > 0.95 { GOLD } else { BLUE })),
                            ),
                    ),
            );
        }
        let card = self
            .prefs
            .tree
            .cards
            .get(&source.id)
            .cloned()
            .unwrap_or_default();
        for (label_key, value) in [
            ("Last scan", date(source.scanned, true)),
            (
                "Indexed",
                format!("{} items  ·  {}", source.count, byte_size(source.bytes)),
            ),
            ("Skipped", source.skipped.to_string()),
            ("Scan options", options.join("  ·  ")),
            ("Previews", previews),
            (
                "Drive ID",
                if source.can_auto_refresh() {
                    "Recorded".into()
                } else if source.identity.is_some() {
                    "Limited · Manual refresh only".into()
                } else {
                    "Refresh to verify this source".into()
                },
            ),
            ("Exclusions", source.exclusions.clone()),
            ("Folder", card.folder),
            ("Location", card.location),
            ("Notes", card.notes),
        ] {
            if value.is_empty() {
                continue;
            }
            let show_skips = label_key == "Skipped" && source.skipped > 0;
            let tip = if show_skips {
                "Review skipped entries".into()
            } else {
                format!("{value} · Click to copy")
            };
            let display = if show_skips {
                format!("{value}  ·  Show report…")
            } else {
                value.clone()
            };
            panel = panel.child(
                row()
                    .gap(px(8.))
                    .child(label(label_key, 12., FAINT).w(px(86.)))
                    .child(
                        label(display, 12., if show_skips { ACCENT } else { TEXT })
                            .flex_1()
                            .id(label_key)
                            .role(Role::Button)
                            .aria_label(tip.clone())
                            .cursor_pointer()
                            .debug_selector(move || format!("catalog-{label_key}"))
                            .hover(|s| s.text_color(rgb(ACCENT)))
                            .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
                            .on_click(cx.listener(move |s, _, w, cx| {
                                if show_skips {
                                    s.command(Cmd::ScanReport(Some(id)), w, cx);
                                } else {
                                    cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                                    s.flash(format!("Copied {label_key}"), cx);
                                }
                            })),
                    ),
            );
        }
        panel.child(line()).child(
            row()
                .gap(px(7.))
                .child(
                    button("rename", "Rename…", "edit", false)
                        .on_click(click(Cmd::RenameCatalog, cx)),
                )
                .child(
                    button("relink", "Reconnect…", "drive", false)
                        .on_click(click(Cmd::RelinkCatalog, cx)),
                )
                .child(
                    button("catalog-card", "Organize…", "folder", false)
                        .on_click(click(Cmd::Library(library::Action::Card), cx)),
                )
                .child(div().flex_1())
                .when(online, |e| {
                    e.child(
                        button("refresh-source", "Refresh…", "refresh", true)
                            .on_click(click(Cmd::Refresh, cx)),
                    )
                })
                .when(!online, |e| {
                    e.child(
                        button("browse-source", "Browse", "next", true)
                            .on_click(click(Cmd::Scope(Scope::Folder(id, PathBuf::new())), cx)),
                    )
                }),
        )
    }
}

pub(super) fn source_path(path: &Path, cx: &Cx) -> Stateful<Div> {
    let value = shell_path(path.into()).display().to_string();
    label(value.clone(), 12., SOFT)
        .text_ellipsis_start()
        .px(px(10.))
        .py(px(9.))
        .rounded(px(6.))
        .bg(rgb(BASE))
        .id(SharedString::from(value.clone()))
        .role(Role::Button)
        .aria_label("Copy catalog path")
        .cursor_pointer()
        .hover(|s| s.text_color(rgb(ACCENT)))
        .on_click(cx.listener({
            let path = value.clone();
            move |s, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                s.flash("Catalog path copied", cx);
            }
        }))
        .tooltip(move |_, cx| cx.new(|_| Tip(format!("{value} · Click to copy"))).into())
}

pub(super) fn relink_panel(plan: &Relink, cx: &Cx) -> Div {
    let matches = if plan.sampled == 0 {
        "This catalog is empty. Check the path carefully.".into()
    } else {
        format!(
            "{} of {} sampled entries match the new folder.",
            plan.matched, plan.sampled
        )
    };
    dialogs::modal("Reconnect catalog?",cx).w(px(510.))
        .child(bold("Previous location",12.,FAINT)).child(source_path(&plan.old_root,cx))
        .child(bold("New location",12.,FAINT)).child(source_path(&plan.new_root,cx))
        .child(bold(matches,13.,if plan.matched==plan.sampled && plan.sampled>0 {GOOD} else {GOLD}))
        .child(dialogs::body("Verify this is the same folder or drive. Open and Reveal will use the new location. The saved index, notes and collections stay unchanged until you refresh."))
        .child(dialogs::actions("Reconnect",Cmd::ApplyRelink,cx))
}
