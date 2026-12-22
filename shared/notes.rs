use serde::{Deserialize, Serialize};

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NoteDetails {
    pub pinned: bool,
    pub folder: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SavedNote {
    pub id: String,
    pub title: String,
    pub html: String,
    #[serde(default)]
    pub details: NoteDetails,
}
#[derive(Serialize, Deserialize)]
pub struct DeletedNote {
    pub note: SavedNote,
    pub index: usize,
    pub replacement_id: Option<String>,
}
#[derive(Serialize, Deserialize)]
pub struct NotesBook {
    pub active_id: String,
    pub notes: Vec<SavedNote>,
    #[serde(default = "already_onboarded")]
    pub onboarding_complete: bool,
    #[serde(default)]
    pub focus_imported: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_note: Option<DeletedNote>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

// Books saved before onboarding belong to returning users.
fn already_onboarded() -> bool {
    true
}
