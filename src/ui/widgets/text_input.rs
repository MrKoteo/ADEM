//! Общие операции с текстовым полем Bevy `EditableText`.

use bevy::text::{EditableText, TextEdit};

/// Сбрасывает текстовое поле на значение: pending-правки стираются, курсор — в конец.
pub(crate) fn reset_editable(editable: &mut EditableText, value: &str) {
    editable.pending_edits.clear();
    editable.pending_paste = None;
    editable.editor_mut().set_text(value);
    editable.queue_edit(TextEdit::TextEnd(false));
}
