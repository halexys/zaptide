//! Plain-text transcript of the loaded conversation for the clipboard.

/// A message body. `header` must use the phone sharing form,
/// `[time, date] Name: `.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TranscriptRow {
    pub header: String,
    pub text: String,
}

/// Marks clipboard content copied from a message selection, so a paste
/// into the composer attaches its files and still inserts its text.
pub const COPIED_MESSAGES_MIME: &str = "application/x-zaptide-messages";

/// Text of a message selection: like [`copied_text`], but rows with no
/// text of their own (a bare photo or sticker) are left out.
pub fn selection_text(rows: &[TranscriptRow]) -> Option<String> {
    let rows: Vec<_> = rows
        .iter()
        .filter(|row| !row.text.trim().is_empty())
        .cloned()
        .collect();
    copied_text(&rows)
}

/// One message copies as plain text; several keep a sharing header each.
/// Emoji remain original Unicode text, never placeholders.
pub fn copied_text(rows: &[TranscriptRow]) -> Option<String> {
    match rows {
        [] => None,
        [row] => Some(row.text.clone()),
        rows => Some(
            rows.iter()
                .map(|row| format!("{}{}", row.header, row.text))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(header: &str, text: &str) -> TranscriptRow {
        TranscriptRow {
            header: header.into(),
            text: text.into(),
        }
    }

    #[test]
    fn copies_one_row_without_a_header_and_preserves_emoji() {
        assert_eq!(
            copied_text(&[row("[09:00, 1/2/2026] Ada: ", "hello 🎉")]).as_deref(),
            Some("hello 🎉")
        );
    }

    #[test]
    fn selection_text_skips_rows_without_text() {
        assert_eq!(
            selection_text(&[
                row("[09:00, 1/2/2026] Ada: ", "first"),
                row("[09:01, 1/2/2026] Ada: ", ""),
                row("[09:02, 1/2/2026] You: ", "second"),
            ])
            .as_deref(),
            Some("[09:00, 1/2/2026] Ada: first\n[09:02, 1/2/2026] You: second")
        );
        assert_eq!(selection_text(&[row("[09:00, 1/2/2026] Ada: ", " ")]), None);
    }

    #[test]
    fn copies_rows_with_each_phone_header() {
        assert_eq!(
            copied_text(&[
                row("[09:00, 1/2/2026] Ada: ", "first"),
                row("[09:01, 1/2/2026] You: ", "second"),
            ])
            .as_deref(),
            Some("[09:00, 1/2/2026] Ada: first\n[09:01, 1/2/2026] You: second")
        );
        assert_eq!(copied_text(&[]), None);
    }
}
