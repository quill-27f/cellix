//! Compass's tracked projects and when the person last looked at each, kept machine-wide in
//! the person's settings file under `compass`, as other picks are. The read model is
//! `cellix_review::compass`.

use std::io;
use std::path::Path;

use cellix_review::compass::{SETTINGS_KEY, Tracking};

use crate::settings::Settings;

/// What the person tracks, from their settings file.
pub fn load() -> Tracking {
    match Settings::user_file() {
        Some(file) => Tracking::from_settings(&file),
        None => Tracking::default(),
    }
}

/// Saves what's tracked, keeping everything else in the settings file.
pub fn save(tracking: &Tracking) -> io::Result<()> {
    let file = Settings::user_file().ok_or(io::ErrorKind::NotFound)?;
    save_in(&file, tracking)
}

pub(crate) fn save_in(file: &Path, tracking: &Tracking) -> io::Result<()> {
    let value = serde_json::to_value(tracking).map_err(io::Error::other)?;
    Settings::store_in(file, SETTINGS_KEY, value)
}

/// How agents record for Compass: the skill's section on it, for `cellix compass --skill`.
pub fn guide() -> &'static str {
    let skill = crate::plugin::AGENT_SKILL;
    let Some(start) = skill.find(GUIDE_HEADING) else {
        return skill;
    };
    let rest = &skill[start..];
    let end = rest[GUIDE_HEADING.len()..]
        .find("\n## ")
        .map_or(rest.len(), |at| at + GUIDE_HEADING.len() + 1);
    &rest[..end]
}

/// The heading of the skill's section on Compass.
const GUIDE_HEADING: &str = "## Record why, for Compass";

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_review::compass::{Kind, Tracked};

    /// Tracking is kept under `compass` in the settings file, beside the person's other
    /// picks, and read back as it was saved.
    #[test]
    fn tracking_is_kept_beside_the_other_settings() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cellix/settings.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, r#"{"keymap":"vim"}"#).unwrap();
        let mut tracking = Tracking::default();
        tracking.track(Tracked::new("/work/paper", Kind::Research));
        tracking.look(Path::new("/work/paper"), 42);
        save_in(&file, &tracking).unwrap();
        assert_eq!(Tracking::from_settings(&file), tracking);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"keymap\": \"vim\""), "{text}");
    }

    #[test]
    fn the_guide_is_the_skills_compass_section() {
        let guide = guide();
        assert!(guide.starts_with(GUIDE_HEADING), "{guide}");
        assert!(guide.contains("cellix compass note"), "{guide}");
        assert!(!guide.contains("\n## Clean up"), "{guide}");
    }
}
