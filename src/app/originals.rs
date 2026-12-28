//! Original-file actions never treat a cached preview as a writable original.
use super::*;
use opennf::platform;

impl Workspace {
    pub(super) fn original(&mut self, cmd: Cmd, w: &mut Window, cx: &mut Cx) {
        let Some(item) = self.current() else { return };
        if matches!(cmd, Cmd::Open) && self.index.container(item) {
            self.go(
                Location {
                    scope: Scope::Folder(item.catalog_id, item.path.clone()),
                    ..Default::default()
                },
                cx,
            );
            return;
        }
        let preview = matches!(cmd, Cmd::QuickLook);
        if preview && !w.can_preview_files() {
            self.set_mode(
                if self.mode == Mode::Gallery {
                    self.return_mode
                } else {
                    Mode::Gallery
                },
                cx,
            );
            return;
        }
        if item.archived {
            self.flash("Open the containing ZIP to extract this item.", cx);
            return;
        }
        let id = item.id;
        let lib = self.lib.clone();
        let thumbnail = item.thumbnail.clone();
        let offline = self.observed_sources.contains(&item.catalog_id)
            && !self.index.online.contains(&item.catalog_id);
        let drive = self.index.source(item.catalog_id).map(|catalog| {
            let location = self
                .prefs
                .tree
                .cards
                .get(&catalog.id)
                .map(|card| &card.location)
                .filter(|s| !s.is_empty());
            location.map_or_else(
                || catalog.name.clone(),
                |s| format!("{} · {s}", catalog.name),
            )
        });
        let job = cx.background_spawn(async move {
            if preview
                && offline
                && let Some(path) = thumbnail.as_ref().filter(|p| p.is_file())
            {
                return Ok((path.clone(), true));
            }
            match lib.checked_path(id) {
                Ok(path) => Ok((path, false)),
                Err(_) if preview && thumbnail.as_ref().is_some_and(|p| p.is_file()) => {
                    Ok((thumbnail.unwrap(), true))
                }
                Err(e) => Err(e),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let path = this.update_in(cx, |s, w, cx| {
                let (path, cached) = match result {
                    Ok(file) => file,
                    Err(e) => {
                        if offline && let Some(drive) = drive {
                            s.flash(format!("Reconnect {drive} to use the original."), cx);
                        } else {
                            s.flash(format!("Original unavailable. {e:#}"), cx);
                        }
                        return None;
                    }
                };
                match cmd {
                    Cmd::QuickLook => {
                        // A slow share may answer after the user has moved on.
                        if s.current().is_some_and(|i| i.id == id) && s.dialog.is_none() {
                            if cached {
                                s.flash("Quick Look is showing the cached catalog preview.", cx)
                            }
                            w.preview_file(&path, &menus::QuickLook);
                        }
                    }
                    Cmd::Reveal => cx.reveal_path(&shell_path(path)),
                    Cmd::Open => cx.open_with_system(&shell_path(path)),
                    Cmd::OpenWith => return Some(path),
                    _ => {}
                }
                None
            });
            if let Ok(Some(path)) = path
                && let Err(e) = cx
                    .background_spawn(async move { platform::open_with(&path).await })
                    .await
            {
                let _ = this.update(cx, |s, cx| {
                    s.flash(format!("Unable to open the file. {e:#}"), cx)
                });
            }
        })
        .detach();
    }

    pub(super) fn finder_command(
        &mut self,
        cmd: Cmd,
        old: Option<Dialog>,
        _w: &mut Window,
        cx: &mut Cx,
    ) {
        if self.progress.is_some() || self.loading || self.history.busy {
            self.dialog = old;
            self.flash("Wait for the current task to finish.", cx);
            return;
        }
        let Some(item) = self.current() else { return };
        let id = item.id;
        if item.archived || self.selection_count() != 1 {
            return;
        }
        let lib = self.lib.clone();
        if matches!(cmd, Cmd::FinderTags) {
            if !self
                .index
                .source(item.catalog_id)
                .is_some_and(Catalog::can_auto_refresh)
            {
                self.flash("Finder editing requires a verified drive identity.", cx);
                return;
            }
            // Read the current attributes so a stale snapshot cannot replace
            // tags the user added in Finder after the last scan.
            let job =
                cx.background_spawn(async move { platform::finder_tags(&lib.checked_path(id)?) });
            cx.spawn(async move |this, cx| {
                let result = job.await;
                let _ = this.update_in(cx, |s, w, cx| {
                    if s.dialog.is_some() || !s.current().is_some_and(|item| item.id == id) {
                        return;
                    }
                    match result {
                        Ok((tags, color)) => {
                            s.dialog = Some(Dialog::FinderTags(id, color, (tags.clone(), color)));
                            s.fill_fields([tags, String::new(), String::new()], w, cx);
                            cx.notify();
                        }
                        Err(e) => s.flash(format!("Cannot read Finder tags. {e:#}"), cx),
                    }
                });
            })
            .detach();
        } else if let Some(Dialog::FinderTags(owner, color, expected)) = old {
            if id != owner {
                self.flash("The selection changed. Reopen Finder tags.", cx);
                return;
            }
            let tags = self.fields[0].read(cx).text().to_owned();
            self.progress = Some(Progress {
                verb: "Saving Finder tags",
                status: (1, name(item).into_owned()),
                cancel: None,
            });
            let job = cx
                .background_spawn(async move { lib.set_finder_tags(id, &tags, color, &expected) });
            cx.spawn(async move |this, cx| {
                let result = job.await;
                let _ = this.update(cx, |s, cx| {
                    s.progress = None;
                    if s.quit_after_save {
                        s.finish_close(cx);
                        return;
                    }
                    match result {
                        Ok(()) => {
                            s.reload(None, cx);
                            s.flash("Finder tags saved", cx)
                        }
                        Err(e) => s.flash(format!("Could not save Finder tags. {e:#}"), cx),
                    }
                });
            })
            .detach();
        }
    }

    pub(super) fn finder_panel(&self, color: u8, cx: &Cx) -> Div {
        let colors = [
            ("None", FAINT),
            ("Gray", 0x9f9fa4),
            ("Green", 0x65cd63),
            ("Purple", 0xbe81ed),
            ("Blue", 0x5898fb),
            ("Yellow", 0xfbd451),
            ("Red", 0xfa6366),
            ("Orange", 0xf8a246),
        ];
        dialogs::modal("Finder tags and color", cx)
            .child(label(
                self.current()
                    .map(|i| name(i).into_owned())
                    .unwrap_or_default(),
                13.,
                ACCENT,
            ))
            .child(dialogs::field(
                "Finder tags, separated by commas",
                &self.fields[0],
            ))
            .child(
                row()
                    .justify_between()
                    .children(colors.into_iter().enumerate().map(|(i, (title, tint))| {
                        let active = i == color as usize;
                        col()
                            .id(("finder-color", i))
                            .w(px(48.))
                            .gap(px(5.))
                            .py(px(7.))
                            .rounded(px(5.))
                            .items_center()
                            .cursor_pointer()
                            .when(active, |e| e.bg(rgb(ACTIVE)))
                            .hover(|e| e.bg(rgb(0x39404b)))
                            .child(
                                row()
                                    .size(px(19.))
                                    .justify_center()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(rgb(tint))
                                    .when(i > 0, |e| e.bg(rgb(tint)))
                                    .when(active, |e| {
                                        e.child(glyph(
                                            "check",
                                            14.,
                                            if i == 0 { TEXT } else { BASE },
                                        ))
                                    }),
                            )
                            .child(label(title, 11., if active { TEXT } else { SOFT }))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                if let Some(Dialog::FinderTags(_, current, _)) = &mut s.dialog {
                                    *current = i as u8;
                                    cx.notify()
                                }
                            }))
                    })),
            )
            .child(dialogs::body(
                "This updates the original in Finder. Your openNF tags stay separate.",
            ))
            .child(dialogs::actions("Save to Finder", Cmd::SaveFinderTags, cx))
    }
}
