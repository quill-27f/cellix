use super::*;
use std::collections::HashSet;
use std::path::Path;

fn recent(cache: &Path, space: &str) -> Vec<Bookmark> {
    #[derive(serde::Deserialize)]
    struct Recent {
        folders: Vec<PathBuf>,
    }
    let Ok(data) = std::fs::read(cache.join("cellix/recent.json")) else {
        return vec![];
    };
    let Ok(recent) = serde_json::from_slice::<Recent>(&data) else {
        return vec![];
    };
    let mut seen = HashSet::new();
    recent
        .folders
        .into_iter()
        .take(100)
        .filter_map(|path| {
            if !path.is_absolute() || !path.is_dir() {
                return None;
            }
            let path = path.canonicalize().ok()?;
            if !seen.insert(path.clone()) {
                return None;
            }
            let directory = path.to_str()?.to_string();
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&directory)
                .to_string();
            Some(Bookmark {
                name,
                directory,
                space: space.into(),
                ..Default::default()
            })
        })
        .collect()
}
impl Desktop {
    pub(super) fn browse_machine(&mut self, mut machine: Bookmark, ctx: &Context) {
        if machine.kind == Kind::Shell {
            machine.kind = Kind::Local;
        }
        self.recents.clear();
        if machine.kind == Kind::Local && !cfg!(any(test, feature = "visual")) {
            if let Some(cache) = std::env::var_os("XDG_CACHE_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            {
                self.recents = recent(&cache, &self.space);
                self.recents
                    .retain(|b| !self.library.hidden_local(&b.directory));
            }
            self.running = discovery::Running::start(ctx);
        }
        self.machine = Some(machine);
        self.query.clear();
        self.page = Page::Search;
    }
}
#[test]
fn recent_folders_are_unique_and_existing() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cellix");
    std::fs::create_dir(&cache).unwrap();
    std::fs::write(
        cache.join("recent.json"),
        serde_json::json!({"folders":[cache,cache,cache.join("missing")]}).to_string(),
    )
    .unwrap();
    let entries = recent(dir.path(), "Legacy");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "cellix");
}
