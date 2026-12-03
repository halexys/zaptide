use super::*;

/// What a copied message selection carries for a paste back into ZapTide.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CopiedMessages {
    pub account: crate::account::AccountId,
    pub chat: String,
    pub messages: Vec<String>,
}

/// Messages a paste can send again; the backend refuses the rest.
fn copyable(message: &crate::model::Message) -> bool {
    use crate::model::Content;
    !matches!(
        message.content,
        Content::Revoked
            | Content::System { .. }
            | Content::Unsupported { .. }
            | Content::Call { .. }
            | Content::Poll { .. }
            | Content::Buttons { .. }
            | Content::List { .. }
            | Content::Template { .. }
    )
}

impl NativeApplication {
    pub(super) fn selected_message_id(&self) -> Option<String> {
        self.message_target.clone()
    }

    pub(super) fn selected_message(&self) -> Option<&crate::model::Message> {
        self.selected_message_id()
            .and_then(|id| self.open_chat.message_snapshots.get(&id))
    }

    pub(super) fn selected_poll_options(&self) -> Option<&[String]> {
        match &self.selected_message()?.content {
            crate::model::Content::Poll { options, .. } => Some(options),
            _ => None,
        }
    }

    pub(super) fn selected_poll_can_vote(&self) -> bool {
        matches!(&self.selected_message().map(|message| &message.content),
            Some(crate::model::Content::Poll { state, .. }) if state.can_vote)
    }

    pub(super) fn react_selected(&mut self, emoji: String) {
        let Some((chat, message)) = self
            .open_chat
            .active_chat
            .clone()
            .zip(self.selected_message_id())
        else {
            return;
        };
        if reaction_drawer::remember_reaction(&mut self.settings.recent_reactions, &emoji) {
            reaction_drawer::set_recent(&self.settings.recent_reactions);
            if let Err(error) = self.save_settings() {
                log::warn!("could not save recent reactions: {error}");
            }
        }
        let action = crate::native_actions::react(chat, message, emoji);
        if let crate::model::Action::React {
            chat,
            message,
            emoji,
        } = action
            && let Some(backend) = &self.backend
        {
            backend.send(crate::backend::Command::React {
                chat,
                message,
                emoji,
            });
        }
    }

    /// Picked rows, counting an album once.
    pub(super) fn selected_rows(&self) -> usize {
        (0..self.messages.len())
            .filter_map(|position| self.messages.get(position))
            .filter(|item| {
                let row = item.borrow();
                row.selected == Some(true) && !row.collapsed
            })
            .count()
    }

    /// Picks or drops the message at `position`; an album goes as a whole.
    pub(super) fn toggle_message_selection(&mut self, position: u32) {
        let Some(item) = self.messages.get(position) else {
            return;
        };
        let ids: Vec<String> = {
            let row = item.borrow();
            if row.album.is_empty() {
                vec![row.id.clone()]
            } else {
                row.album.iter().map(|message| message.id.clone()).collect()
            }
        };
        let Some(selection) = self.message_selection.as_mut() else {
            return;
        };
        if selection.contains(&ids[0]) {
            selection.retain(|id| !ids.contains(id));
        } else {
            selection.extend(ids);
            let order = &self.open_chat.message_ids;
            selection.sort_by_cached_key(|id| order.iter().position(|known| known == id));
        }
        self.rebuild_message_rows(false);
    }

    /// A copied selection pasted into the open chat: after asking, the
    /// messages go out again in their order, each as it was (text as text,
    /// photo as photo) and not marked forwarded.
    pub(super) fn paste_copied_messages(
        &mut self,
        copied: CopiedMessages,
        sender: &ComponentSender<Self>,
    ) {
        let Some(target) = self
            .open_chat
            .active_chat
            .clone()
            .filter(|_| self.can_attach())
        else {
            self.status = gettext("Choose a writable chat before pasting messages");
            return;
        };
        if copied.account != self.active_account {
            self.status = gettext("These messages were copied from another account");
            return;
        }
        if copied.messages.is_empty() || self.backend.is_none() {
            return;
        }
        let count = copied.messages.len();
        let alert = adw::AlertDialog::new(
            Some(&if count == 1 {
                gettext("Send 1 Message?")
            } else {
                gettext("Send {count} Messages?").replace("{count}", &count.to_string())
            }),
            Some(&gettext(
                "The copied messages are sent to this chat as they were, in order.",
            )),
        );
        alert.add_response("cancel", &gettext("Cancel"));
        alert.add_response("send", &gettext("Send"));
        alert.set_response_appearance("send", adw::ResponseAppearance::Suggested);
        alert.set_close_response("cancel");
        alert.set_default_response(Some("send"));
        let input = sender.clone();
        alert.connect_response(None, move |_, response| {
            if response == "send" {
                input.input(Input::SendCopiedMessages {
                    copied: copied.clone(),
                    target: target.clone(),
                });
            }
        });
        alert.present(Some(&self.window));
    }

    pub(super) fn send_copied_messages(&mut self, copied: CopiedMessages, target: String) {
        let Some(backend) = &self.backend else {
            return;
        };
        if copied.account != self.active_account
            || self.open_chat.active_chat.as_deref() != Some(target.as_str())
        {
            return;
        }
        for message in copied.messages {
            backend.send(crate::backend::Command::Forward {
                from_chat: copied.chat.clone(),
                message,
                to_chat: target.clone(),
                copy: true,
            });
        }
    }

    /// Row position of the message `id`, an album counting as its row.
    fn message_row_position(&self, id: &str) -> Option<u32> {
        (0..self.messages.len()).find(|&position| {
            self.messages.get(position).is_some_and(|item| {
                let row = item.borrow();
                row.id == id || row.album.iter().any(|message| message.id == id)
            })
        })
    }

    /// Ids a row stands for: its album's photos, or its own message.
    fn row_message_ids(&self, position: u32) -> Vec<String> {
        let Some(item) = self.messages.get(position) else {
            return Vec::new();
        };
        let row = item.borrow();
        if row.album.is_empty() {
            vec![row.id.clone()]
        } else {
            row.album.iter().map(|message| message.id.clone()).collect()
        }
    }

    /// Ctrl+click toggles one message, Shift+click adds the run from the
    /// last picked one; either starts picking when nothing is picked yet.
    /// Lines about the chat itself are never picked.
    pub(super) fn pick_message(&mut self, id: &str, range: bool) {
        let Some(position) = self.message_row_position(id) else {
            return;
        };
        if self.message_selection.is_none() {
            self.message_selection = Some(Vec::new());
            self.selection_anchor = self.selected_message_id().filter(|_| range);
        }
        let anchor = self
            .selection_anchor
            .as_deref()
            .and_then(|anchor| self.message_row_position(anchor));
        match anchor.filter(|_| range) {
            Some(anchor) => {
                let ids: Vec<String> = (anchor.min(position)..=anchor.max(position))
                    .flat_map(|row| self.row_message_ids(row))
                    .filter(|id| {
                        self.open_chat
                            .message_snapshots
                            .get(id)
                            .is_some_and(|message| {
                                !matches!(message.content, crate::model::Content::System { .. })
                            })
                    })
                    .collect();
                if let Some(selection) = self.message_selection.as_mut() {
                    for id in ids {
                        if !selection.contains(&id) {
                            selection.push(id);
                        }
                    }
                    let order = &self.open_chat.message_ids;
                    selection.sort_by_cached_key(|id| order.iter().position(|known| known == id));
                }
                self.rebuild_message_rows(false);
            }
            None => self.toggle_message_selection(position),
        }
        self.selection_anchor = Some(id.to_owned());
    }

    /// Copies the picked messages: their text with a sharing header each and
    /// their downloaded files, so a paste into a chat attaches the files and
    /// keeps the text, and other apps take whichever part they understand.
    /// A lone photo also copies as a picture.
    pub(super) fn copy_selection(&mut self) {
        let Some(selection) = self.message_selection.clone().filter(|ids| !ids.is_empty()) else {
            return;
        };
        let messages: Vec<_> = selection
            .iter()
            .filter_map(|id| self.open_chat.message_snapshots.get(id))
            .collect();
        let clipboard = self.window.clipboard();
        if let [message] = messages.as_slice()
            && let Some(path) = copy_image_path(message)
        {
            crate::native_media_widgets::copy_image(path.to_path_buf(), &clipboard);
            self.toast(&gettext("Copied"));
            return;
        }
        let files: Vec<gtk::gio::File> = messages
            .iter()
            .filter_map(|message| message.content.media()?.path.clone())
            .filter(|path| path.is_file())
            .map(gtk::gio::File::for_path)
            .collect();
        let rows = conversation::transcript_rows(
            &selection,
            &self.open_chat.message_snapshots,
            &self.contacts,
        );
        let text = crate::native_transcript::selection_text(&rows);
        let copied = CopiedMessages {
            account: self.active_account,
            chat: self.open_chat.active_chat.clone().unwrap_or_default(),
            messages: messages
                .iter()
                .filter(|message| copyable(message))
                .map(|message| message.id.clone())
                .collect(),
        };
        let Ok(marker) = serde_json::to_vec(&copied) else {
            return;
        };
        let mut providers = vec![gtk::gdk::ContentProvider::for_bytes(
            crate::native_transcript::COPIED_MESSAGES_MIME,
            &gtk::glib::Bytes::from_owned(marker),
        )];
        // Clipboard managers (Copyous, GPaste) store the files whenever a
        // file list is offered and drop the text, so files only go out when
        // the selection is nothing but media. Pasting into ZapTide does not
        // need them: the marker re-sends every message, photos included.
        if files.len() == messages.len() {
            providers.push(gtk::gdk::ContentProvider::for_value(
                &gtk::gdk::FileList::from_array(&files).to_value(),
            ));
        } else if let Some(text) = text {
            providers.push(gtk::gdk::ContentProvider::for_value(&text.to_value()));
        }
        if providers.len() == 1 {
            return;
        }
        if clipboard
            .set_content(Some(&gtk::gdk::ContentProvider::new_union(&providers)))
            .is_ok()
        {
            self.toast(&gettext("Copied"));
        }
    }

    pub(super) fn forward_selected(&mut self, destinations: Vec<String>) {
        let Some(source) = self.open_chat.active_chat.clone() else {
            return;
        };
        let messages = match self.message_selection.as_ref() {
            Some(selection) => selection.clone(),
            None => self.selected_message_id().into_iter().collect(),
        };
        if messages.is_empty() {
            return;
        }
        let destinations: Vec<_> = destinations
            .into_iter()
            .filter(|destination| {
                *destination != source
                    && self
                        .chat_snapshots
                        .iter()
                        .any(|chat| chat.id == *destination && !chat.archived && !chat.locked)
            })
            .collect();
        if destinations.is_empty() {
            self.status = gettext("Choose another available conversation");
            return;
        }
        let Some(backend) = &self.backend else {
            return;
        };
        for destination in &destinations {
            for message in &messages {
                if let crate::model::Action::Forward {
                    from_chat,
                    message,
                    to_chat,
                } = crate::native_actions::forward(
                    source.clone(),
                    message.clone(),
                    destination.clone(),
                ) {
                    backend.send(crate::backend::Command::Forward {
                        from_chat,
                        message,
                        to_chat,
                        copy: false,
                    });
                }
            }
        }
        let rows = if self.message_selection.is_some() {
            self.selected_rows()
        } else {
            1
        };
        let what = match rows {
            1 => "message".to_owned(),
            count => format!("{count} messages"),
        };
        self.status = match destinations.len() {
            1 => format!("Forwarding {what}"),
            chats => format!("Forwarding {what} to {chats} chats"),
        };
        if self.message_selection.take().is_some() {
            self.rebuild_message_rows(false);
        }
    }

    pub(super) fn delete_selected(&mut self, everyone: bool) {
        let Some(message) = self.selected_message().cloned() else {
            return;
        };
        let action = if everyone {
            if !message.from_me {
                return;
            }
            crate::native_actions::delete_for_everyone(message.chat.clone(), message.id.clone())
        } else {
            crate::native_actions::delete_for_me(message.chat.clone(), message.id.clone())
        };
        if let Some(backend) = &self.backend {
            match action {
                crate::model::Action::DeleteForEveryone { chat, message } => {
                    backend.send(crate::backend::Command::Revoke { chat, id: message });
                    self.status = gettext("Deleting message for everyone");
                }
                crate::model::Action::DeleteForMe { chat, message } => {
                    backend.send(crate::backend::Command::DeleteLocal { chat, id: message });
                    self.status = gettext("Deleting message");
                }
                _ => {}
            }
        }
    }

    pub(super) fn vote_selected(&mut self) {
        let Some(message) = self.selected_message() else {
            return;
        };
        let crate::model::Content::Poll { options, state, .. } = &message.content else {
            return;
        };
        let choice = self.poll_choice;
        if choice >= options.len() || !state.can_vote {
            return;
        }
        let action = crate::native_actions::vote_poll(
            message.chat.clone(),
            message.id.clone(),
            vec![choice],
        );
        if let crate::model::Action::VotePoll {
            chat,
            message,
            choices,
        } = action
            && let Some(backend) = &self.backend
        {
            backend.send(crate::backend::Command::VotePoll {
                chat,
                message,
                choices,
            });
        }
    }
}

#[cfg(test)]
mod copy_tests {
    use super::CopiedMessages;

    #[test]
    fn copied_messages_round_trip_through_the_clipboard_marker() {
        let copied = CopiedMessages {
            account: crate::account::AccountId(2),
            chat: "1@s.whatsapp.net".into(),
            messages: vec!["A".into(), "B".into()],
        };
        let bytes = serde_json::to_vec(&copied).unwrap();
        assert_eq!(
            serde_json::from_slice::<CopiedMessages>(&bytes).unwrap(),
            copied
        );
    }
}
