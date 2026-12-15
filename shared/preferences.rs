//! The same serialized format is used by both web views and the host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tint {
    Rose,
    Sage,
    Sky,
    Graphite,
    #[default]
    #[serde(other)]
    Linen,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NotesPreferences {
    pub dark: bool,
    // Older profiles store a manual light/dark choice.
    #[serde(default)]
    pub follow_system: bool,
    #[serde(default)]
    pub tint: Tint,
    pub text_size: u8,
    pub always_on_top: bool,
    #[serde(default)]
    pub hide_completed: bool,
}
impl Default for NotesPreferences {
    fn default() -> Self {
        Self {
            dark: false,
            follow_system: true,
            tint: Tint::default(),
            text_size: 15,
            always_on_top: true,
            hide_completed: false,
        }
    }
}
