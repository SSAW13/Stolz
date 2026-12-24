use super::*;
use crate::board::Change;

#[derive(Default, PartialEq)]
pub(super) enum Tab {
    #[default]
    Overview,
    Checklist,
    History,
}

#[derive(Default)]
pub(super) struct Panel {
    pub tab: Tab,
    pub item: String,
    pub reason: Option<String>,
    removing: Option<u64>,
}

impl App {
    pub(super) fn task_block(&mut self, ui: &mut Ui, card: &Task, actor: &User, can_save: bool) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        let editable = card.can_edit_progress(actor);
        let task = card.id;
        let revision = card.revision;
        if let Some(reason) = &card.blocked {
            Frame::new()
                .fill(palette.surface.lerp_to_gamma(palette.danger, 0.09))
                .corner_radius(8)
                .inner_margin(10)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(tr(Text::TaskBlocked))
                                .strong()
                                .color(palette.danger),
                        );
                        if editable
                            && ui
                                .add_enabled(can_save, Button::new(tr(Text::UnblockTask)))
                                .clicked()
                        {
                            self.save(
                                Action::SetBlock {
                                    task,
                                    revision,
                                    reason: None,
                                },
                                AfterSave::Block,
                            );
                        }
                    });
                    ui.add(egui::Label::new(reason).selectable(true).wrap());
                });
        } else if editable {
            if let Some(reason) = &mut self.panel.reason {
                let input = ui.add_enabled(
                    can_save,
                    TextEdit::singleline(reason)
                        .hint_text(tr(Text::BlockReason))
                        .char_limit(300)
                        .desired_width(f32::INFINITY),
                );
                if input.gained_focus() {
                    self.error = None;
                }
                let reason = reason.trim().to_owned();
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            can_save && !reason.is_empty(),
                            primary(palette, tr(Text::BlockTask)),
                        )
                        .clicked()
                    {
                        self.save(
                            Action::SetBlock {
                                task,
                                revision,
                                reason: Some(reason),
                            },
                            AfterSave::Block,
                        );
                    }
                    if ui
                        .add_enabled(can_save, Button::new(tr(Text::Cancel)))
                        .clicked()
                    {
                        self.panel.reason = None;
                    }
                });
            } else if ui
                .add_enabled(can_save, Button::new(tr(Text::BlockTask)))
                .clicked()
            {
                self.panel.reason = Some(String::new());
            }
        }
    }

    pub(super) fn task_checklist(
        &mut self,
        ui: &mut Ui,
        card: &Task,
        actor: &User,
        can_save: bool,
    ) {
        let language = self.preferences.language;
        let tr = |key: Text| key.get(language);
        let palette = self.preferences.theme.palette();
        let task = card.id;
        let revision = card.revision;
        let editable = card.can_edit_progress(actor);
        if editable {
            ui.horizontal(|ui| {
                let width = ui.available_width() - 115.;
                let input = ui.add_enabled(
                    can_save,
                    TextEdit::singleline(&mut self.panel.item)
                        .desired_width(width)
                        .hint_text(tr(Text::ChecklistHint))
                        .char_limit(200),
                );
                let ready = can_save && !self.panel.item.trim().is_empty();
                let add = ui
                    .add_enabled(ready, primary(palette, tr(Text::Add)))
                    .clicked();
                if ready
                    && (add || input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    self.save(
                        Action::AddCheck {
                            task,
                            revision,
                            text: self.panel.item.trim().into(),
                        },
                        AfterSave::Check,
                    );
                    input.request_focus();
                }
            });
        }
        if card.checklist.is_empty() {
            ui.label(RichText::new(tr(Text::ChecklistEmpty)).color(palette.muted));
            return;
        }
        let done = card.checklist.iter().filter(|item| item.done).count();
        ui.add(
            egui::ProgressBar::new(done as f32 / card.checklist.len() as f32)
                .fill(palette.success)
                .desired_height(5.),
        );
        for step in &card.checklist {
            let item = step.id;
            ui.push_id(item, |ui| {
                ui.horizontal_top(|ui| {
                    let mut done = step.done;
                    if ui
                        .add_enabled(
                            editable && can_save,
                            egui::Checkbox::without_text(&mut done),
                        )
                        .changed()
                    {
                        self.save(
                            Action::SetCheck {
                                task,
                                revision,
                                item,
                                done,
                            },
                            AfterSave::Board,
                        );
                    }
                    let mut title = RichText::new(&step.text);
                    if step.done {
                        title = title.strikethrough().color(palette.muted);
                    }
                    let confirming = self.panel.removing == Some(item);
                    let reserve = if !editable {
                        0.
                    } else if confirming {
                        215.
                    } else {
                        42.
                    };
                    let width = ui.available_width() - reserve;
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, 25.),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.add(egui::Label::new(title).selectable(true).wrap());
                        },
                    );
                    if editable {
                        if confirming {
                            if ui
                                .add_enabled(
                                    can_save,
                                    Button::new(
                                        RichText::new(tr(Text::Delete)).color(palette.danger),
                                    ),
                                )
                                .clicked()
                            {
                                self.save(
                                    Action::RemoveCheck {
                                        task,
                                        revision,
                                        item,
                                    },
                                    AfterSave::Board,
                                );
                                self.panel.removing = None;
                            }
                            if ui.button(tr(Text::Cancel)).clicked() {
                                self.panel.removing = None;
                            }
                        } else if ui
                            .add_enabled(can_save, Button::new("×"))
                            .on_hover_text(tr(Text::Delete))
                            .clicked()
                        {
                            self.panel.removing = Some(item);
                        }
                    }
                });
            });
        }
    }
}

pub(super) fn history(ui: &mut Ui, task: &Task, update: &Update, prefs: Preferences) {
    let language = prefs.language;
    let palette = prefs.theme.palette();
    let users = update.users.as_ref().expect("User list is loaded");
    let assigned = |id: &str| Text::HistoryAssignee.format(language, &[&user_name(id, users)]);
    let due = |day: &NaiveDate| {
        Text::HistoryDeadline.format(language, &[&calendar::display_date(*day, language)])
    };
    for entry in task.history.iter().rev() {
        let message = match &entry.change {
            Change::Created { assignee, deadline } => {
                let mut parts = vec![Text::HistoryCreated.get(language).to_owned()];
                if let Some(id) = assignee {
                    parts.push(assigned(id));
                }
                if let Some(day) = deadline {
                    parts.push(due(day));
                }
                parts.join(" · ")
            }
            Change::Assigned(id) => assigned(id),
            Change::Moved(to) => Text::HistoryMoved.format(language, &[&to.label(language)]),
            Change::Deadline(Some(day)) => due(day),
            Change::Deadline(None) => Text::HistoryNoDeadline.get(language).into(),
            Change::Commented => Text::HistoryComment.get(language).into(),
            Change::Archived => Text::HistoryArchive.get(language).into(),
            Change::Restored => Text::HistoryRestore.get(language).into(),
            Change::Blocked(Some(reason)) => Text::HistoryBlock.format(language, &[reason]),
            Change::Blocked(None) => Text::HistoryUnblock.get(language).into(),
            Change::Added(text) => Text::HistoryAdd.format(language, &[text]),
            Change::Checked(text, true) => Text::HistoryDone.format(language, &[text]),
            Change::Checked(text, false) => Text::HistoryReopen.format(language, &[text]),
            Change::Removed(text) => Text::HistoryRemove.format(language, &[text]),
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&entry.author).strong().color(palette.accent));
            ui.label(
                RichText::new(date(entry.time, language))
                    .size(12.)
                    .color(palette.muted),
            );
        });
        ui.add(egui::Label::new(message).selectable(true).wrap());
        ui.separator();
    }
}
