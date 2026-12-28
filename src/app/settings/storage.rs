//! Storage actions use the same progress and cancellation channel as scans.
//! Restoring prepares a distinct working copy and switches on the next launch.
use super::*;
use crate::storage::backup::{self, Snapshot};
use std::{sync::Mutex, time::Instant};

#[derive(Default)]
pub(in crate::app) enum Transfer {
    #[default]
    Idle,
    Reading,
    Selected(Snapshot),
    Copying,
    Saved(Snapshot),
    Failed(String),
}

#[derive(Clone)]
enum Choice {
    Move,
    BackUp,
    Inspect,
    Restore(Snapshot),
}

fn choice_button(
    id: &'static str,
    title: &'static str,
    icon: &'static str,
    choice: Choice,
    cx: &Cx,
) -> Stateful<Div> {
    control(
        button(id, title, icon, matches!(choice, Choice::Restore(_))),
        title,
    )
    .on_click(cx.listener(move |s, _, _, cx| s.pick_folder(choice.clone(), cx)))
}

fn path_row(key: &'static str, path: &Path) -> Div {
    let path = shell_path(path.to_owned());
    let text = path.display().to_string();
    let copy = text.clone();
    row()
        .gap(px(6.))
        .w_full()
        .flex_none()
        .child(
            label(text.clone(), 12.5, SOFT)
                .flex_1()
                .text_ellipsis_middle()
                .id(key)
                .tooltip(move |_, cx| cx.new(|_| Tip(text.clone())).into()),
        )
        .child(
            control(
                icon_btn((key, 0usize), "copy", "Copy folder path", false),
                "Copy folder path",
            )
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
            }),
        )
        .child(
            control(
                icon_btn((key, 1usize), "folder", "Reveal folder", false),
                "Reveal folder",
            )
            .on_click(move |_, _, cx| cx.reveal_path(&path)),
        )
}

fn summary(data: &Snapshot) -> Div {
    col()
        .gap(px(4.))
        .flex_none()
        .child(bold(date(data.created, true), 13., TEXT))
        .child(label(
            format!(
                "{} catalogs   ·   {} items   ·   {} saved previews",
                data.catalogs, data.items, data.previews
            ),
            12.,
            SOFT,
        ))
        .when(data.missing > 0, |e| {
            e.child(
                dialogs::body(format!(
                    "{} preview files were missing from the original library.",
                    data.missing
                ))
                .text_color(rgb(GOLD)),
            )
        })
        .child(path_row("snapshot-path", &data.path))
}

impl Workspace {
    pub(super) fn storage_settings(&self, cx: &Cx) -> Div {
        let Some(storage) = &self.prefs.storage else {
            return col().child(dialogs::body("Storage is unavailable in this session."));
        };
        let mut panel = col()
            .gap(px(10.))
            .w_full()
            .whitespace_normal()
            .id("storage-scroll")
            .overflow_y_scroll()
            .child(bold("Current data folder", 13., TEXT))
            .child(path_row("active-path", &storage.active));
        if let Some(error) = &storage.error {
            panel = panel.child(
                dialogs::body(error.clone())
                    .text_color(rgb(RED))
                    .flex_none(),
            );
        }
        if let Some(path) = &storage.pending {
            let message = if storage.restoring {
                "After restart, openNF will use this restored copy. Edits made now stay in your current library."
            } else {
                "After restart, openNF will copy your current library to this folder and use the new copy."
            };
            panel = panel
                .child(line())
                .child(bold("After restart", 13., TEXT))
                .child(dialogs::body(message).flex_none())
                .child(path_row("next-path", path))
                .child(
                    row().child(
                        control(
                            button("storage-cancel", "Cancel Change", "", false),
                            "Cancel Change",
                        )
                        .on_click(cx.listener(|s, _, _, cx| s.schedule_storage(None, cx))),
                    ),
                );
        } else if !storage.overridden()
            && !matches!(
                self.transfer,
                Transfer::Copying | Transfer::Reading | Transfer::Selected(_)
            )
        {
            let help = "To move the library, choose an empty local folder outside catalog sources. The app copies your data on restart and keeps the old folder.";
            let button = choice_button(
                "storage-choose",
                "Choose Folder",
                "folder",
                Choice::Move,
                cx,
            );
            panel = panel
                .child(
                    dialogs::body(help)
                        .w_full()
                        .flex_none()
                        .debug_selector(|| "storage-description".into()),
                )
                .child(row().flex_none().child(button));
        } else if storage.overridden() {
            let help = "OPENNF_DATA_DIR sets the current folder. Unset it and restart to move or restore the library.";
            panel = panel.child(dialogs::body(help).flex_none());
        }
        let allow_restore = !storage.overridden() && storage.pending.is_none();
        let panel = panel
            .child(line())
            .child(self.backup_settings(allow_restore, cx));
        col().min_h_0().child(panel.min_h_0().flex_1())
    }

    fn backup_settings(&self, allow_restore: bool, cx: &Cx) -> Div {
        let panel =
            col()
                .flex_none()
                .w_full()
                .gap(px(10.))
                .child(bold("Library backups", 13., TEXT));
        match &self.transfer {
            Transfer::Reading => return panel.child(dialogs::body("Reading backup information…")),
            Transfer::Selected(data) => {
                let help = "Only restore a backup you trust. Choose an empty local folder for the working copy. Restart to use it. Your current library and backup stay in place.";
                let cancel = control(
                    button("restore-cancel", "Cancel", "", false),
                    "Cancel restore",
                )
                .on_click(cx.listener(|s, _, _, cx| {
                    s.transfer = Transfer::Idle;
                    cx.notify();
                }));
                let restore = choice_button(
                    "restore-destination",
                    "Restore to Folder…",
                    "folder",
                    Choice::Restore(data.clone()),
                    cx,
                );
                return panel
                    .child(summary(data))
                    .child(dialogs::body(help))
                    .child(row().gap(px(8.)).child(cancel).child(restore));
            }
            Transfer::Copying => {
                let Some(p) = &self.progress else {
                    return panel;
                };
                let count = format!("{} previews copied", p.status.0);
                let cancel = control(
                    button("copy-cancel", "Cancel Copy", "close", false),
                    "Cancel Copy",
                )
                .on_click(apply(Cmd::Cancel, cx));
                return panel.child(dialogs::body(p.status.1.clone())).child(
                    row()
                        .gap(px(8.))
                        .child(label(count, 12., ACCENT).flex_1())
                        .child(cancel),
                );
            }
            _ => {}
        }
        let panel = match &self.transfer {
            Transfer::Saved(data) => panel
                .child(label("Backup complete", 13., GOOD))
                .child(summary(data)),
            Transfer::Failed(message) => {
                panel.child(dialogs::body(message.clone()).text_color(rgb(RED)))
            }
            _ => {
                let help = "Save catalogs, edits, previews and settings in an empty folder outside your sources. Choose a private location.";
                panel.child(dialogs::body(help))
            }
        };
        let backup = choice_button("back-up", "Back Up Library…", "export", Choice::BackUp, cx);
        let buttons = row().gap(px(8.)).child(backup).when(allow_restore, |e| {
            e.child(choice_button(
                "restore",
                "Restore Backup…",
                "refresh",
                Choice::Inspect,
                cx,
            ))
        });
        panel.child(buttons)
    }

    fn schedule_storage(&mut self, path: Option<&Path>, cx: &mut Cx) {
        if let Some(storage) = &mut self.prefs.storage {
            storage.error = storage.schedule(path).err().map(|e| format!("{e:#}"));
            cx.notify();
        }
    }

    fn pick_folder(&mut self, choice: Choice, cx: &mut Cx) {
        let prompt = match choice {
            Choice::Move => "Choose empty folder",
            Choice::BackUp => "Back up to empty folder",
            Choice::Inspect => "Choose openNF backup",
            Choice::Restore(_) => "Restore to empty folder",
        };
        let request = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            let path = match request.await {
                Ok(Ok(Some(paths))) if !paths.is_empty() => paths[0].clone(),
                Ok(Err(e)) => {
                    let _ = this.update(cx, |s, cx| {
                        s.transfer =
                            Transfer::Failed(format!("Could not open the folder picker. {e}"));
                        cx.notify();
                    });
                    return;
                }
                _ => return,
            };
            let _ = this.update(cx, |s, cx| match choice {
                Choice::Move => s.schedule_storage(Some(&path), cx),
                Choice::BackUp => s.copy_library(path, None, cx),
                Choice::Restore(snapshot) => s.copy_library(path, Some(snapshot), cx),
                Choice::Inspect => {
                    s.transfer = Transfer::Reading;
                    cx.notify();
                    let job = cx.background_spawn(async move { Snapshot::read(&path) });
                    cx.spawn(async move |this, cx| {
                        let result = job.await;
                        let _ = this.update(cx, |s, cx| {
                            s.transfer = match result {
                                Ok(data) => Transfer::Selected(data),
                                Err(e) => Transfer::Failed(format!("{e:#}")),
                            };
                            cx.notify();
                        });
                    })
                    .detach();
                }
            });
        })
        .detach();
    }

    fn copy_library(&mut self, dest: PathBuf, restore: Option<Snapshot>, cx: &mut Cx) {
        let Some(storage) = &self.prefs.storage else {
            return;
        };
        if self.progress.is_some() || self.loading || self.history.busy {
            self.transfer =
                Transfer::Failed("Wait for the current task to finish, then try again.".into());
            cx.notify();
            return;
        }
        let active = storage.active.clone();
        let restoring = restore.is_some();
        let cancel = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(None));
        self.track_progress(
            if restoring { "Restoring" } else { "Backing up" },
            "Checking destination…".into(),
            cancel.clone(),
            status.clone(),
            cx,
        );
        self.transfer = Transfer::Copying;
        cx.notify();
        let job = cx
            .background_executor()
            .spawn_with_priority(Priority::Low, async move {
                let mut last = None::<Instant>;
                let result = backup::copy(&active, &dest, restore.as_ref(), &cancel, |n, stage| {
                    if n == 0 || last.is_none_or(|t| t.elapsed() >= Duration::from_millis(100)) {
                        last = Some(Instant::now());
                        *status.lock().unwrap() = Some((n, stage.to_owned()));
                    }
                });
                (result, cancel)
            });
        cx.spawn(async move |this, cx| {
            let (result, cancel) = job.await;
            let _ = this.update(cx, |s, cx| {
                // Cancellation can land after the worker wrote the receipt
                // but before the UI has scheduled the switch at restart.
                let cancelled = cancel.load(Ordering::Relaxed);
                s.progress = None;
                let prepared = result.and_then(|saved| {
                    if restoring {
                        anyhow::ensure!(!cancelled, "Copy canceled.");
                        s.prefs.storage.as_mut().unwrap().restore(&saved)?;
                    }
                    Ok(saved)
                });
                let (transfer, message) = match prepared {
                    Ok(_) if restoring => (
                        Transfer::Idle,
                        "Restored copy ready. Restart to switch libraries.",
                    ),
                    Ok(info) => (Transfer::Saved(info), "Library backup complete."),
                    Err(e) => {
                        let error = if cancelled {
                            "Copy canceled.".into()
                        } else {
                            format!("Copy failed. {e:#}")
                        };
                        (
                            Transfer::Failed(format!(
                                "{error} Your library stays in place. A partial copy may remain."
                            )),
                            "Copy stopped. See Storage in Settings.",
                        )
                    }
                };
                s.transfer = transfer;
                if !matches!(s.dialog, Some(Dialog::Settings(Section::Storage))) {
                    s.flash(message, cx);
                }
                s.finish_close(cx);
                s.start_pending_mounts(cx);
                cx.notify();
            });
        })
        .detach();
    }
}
