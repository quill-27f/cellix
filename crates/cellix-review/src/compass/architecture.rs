//! Model figures come only from explicit, directed project configuration.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

const FILES: [&str; 2] = ["model.json", "config.json"];

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Figure {
    pub source: String,
    /// Every adjacent pair is one declared edge. A single node has no edges.
    pub paths: Vec<Vec<String>>,
}

#[derive(Deserialize)]
struct Config {
    architecture: Graph,
}

#[derive(Deserialize)]
struct Graph {
    components: Vec<Component>,
    edges: Vec<Edge>,
}

#[derive(Deserialize)]
struct Component {
    id: String,
    label: Option<String>,
}

#[derive(Deserialize)]
struct Edge {
    from: String,
    to: String,
}

/// Replacing a regular source with a link must also remove its figure from a cached read.
pub fn stamps(root: &Path) -> [Option<(std::time::SystemTime, u64)>; 2] {
    FILES.map(|source| {
        let metadata = std::fs::symlink_metadata(root.join(source)).ok()?;
        if !metadata.is_file() {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let seconds = metadata.ctime().try_into().ok()?;
            let nanos = metadata.ctime_nsec().try_into().ok()?;
            let changed =
                std::time::UNIX_EPOCH.checked_add(std::time::Duration::new(seconds, nanos))?;
            Some((changed, metadata.ino()))
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            Some((
                metadata.modified().ok()?,
                metadata.creation_time() ^ metadata.len(),
            ))
        }
        #[cfg(not(any(unix, windows)))]
        {
            Some((metadata.modified().ok()?, metadata.len()))
        }
    })
}

pub(super) fn read(root: &Path) -> Vec<Figure> {
    FILES
        .into_iter()
        .filter_map(|source| {
            let file = crate::harness::open_regular(&root.join(source)).ok()?;
            const LIMIT: u64 = 256 * 1024;
            if file.metadata().ok()?.len() > LIMIT {
                return None;
            }
            let mut bytes = Vec::new();
            file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
            if bytes.len() as u64 > LIMIT {
                return None;
            }
            let config: Config = serde_json::from_slice(&bytes).ok()?;
            Some(Figure {
                source: source.into(),
                paths: config.architecture.paths()?,
            })
        })
        .collect()
}

impl Graph {
    fn paths(&self) -> Option<Vec<Vec<String>>> {
        let count = self.components.len();
        if !(1..=32).contains(&count) || self.edges.len() > 64 {
            return None;
        }
        let valid =
            |s: &str| !s.trim().is_empty() && s.len() <= 96 && !s.chars().any(char::is_control);
        let mut nodes = BTreeMap::new();
        let mut names = Vec::new();
        for (index, node) in self.components.iter().enumerate() {
            if !valid(&node.id) || nodes.insert(node.id.as_str(), index).is_some() {
                return None;
            }
            let name = node.label.as_deref().unwrap_or(&node.id);
            if !valid(name) {
                return None;
            }
            names.push(name);
        }
        let mut incoming = vec![0; count];
        let mut outgoing = vec![Vec::new(); count];
        let mut pending = BTreeSet::new();
        for edge in &self.edges {
            let from = *nodes.get(edge.from.as_str())?;
            let to = *nodes.get(edge.to.as_str())?;
            if !pending.insert((from, to)) {
                return None;
            }
            incoming[to] += 1;
            outgoing[from].push(to);
        }
        let mut labels: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(index, &name)| {
                if names.iter().filter(|n| **n == name).count() > 1 {
                    format!("{name} ({})", self.components[index].id)
                } else {
                    name.to_owned()
                }
            })
            .collect();
        // A literal label can coincide with another node's disambiguated label.
        // The declared IDs remain an unambiguous representation in that case.
        if labels.iter().collect::<BTreeSet<_>>().len() != count {
            labels = self.components.iter().map(|node| node.id.clone()).collect();
        }
        // Start at real junctions. A second pass covers cycles with no junction.
        // Following a chain stops at its first join or fork, so neighboring paths
        // never imply an undeclared edge.
        let starts = (0..count).filter(|&i| incoming[i] != 1 || outgoing[i].len() != 1);
        let mut paths = Vec::new();
        for from in starts.chain(0..count) {
            for &to in &outgoing[from] {
                if !pending.remove(&(from, to)) {
                    continue;
                }
                let mut path = vec![labels[from].clone(), labels[to].clone()];
                let mut current = to;
                while incoming[current] == 1 && outgoing[current].len() == 1 {
                    let next = outgoing[current][0];
                    if !pending.remove(&(current, next)) {
                        break;
                    }
                    path.push(labels[next].clone());
                    current = next;
                }
                paths.push(path);
            }
        }
        for i in 0..count {
            if incoming[i] == 0 && outgoing[i].is_empty() {
                paths.push(vec![labels[i].clone()]);
            }
        }
        Some(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn branch_join_cycle_and_isolates_preserve_the_exact_configured_connections() {
        let ids = ["in", "first", "second", "out", "cycle-a", "cycle-b", "note"];
        let pairs = [
            ("in", "first"),
            ("in", "second"),
            ("first", "out"),
            ("second", "out"),
            ("cycle-a", "cycle-b"),
            ("cycle-b", "cycle-a"),
        ];
        let graph: Graph = serde_json::from_value(json!({
            "components": ids.map(|id| json!({"id": id})),
            "edges": pairs.map(|(from,to)| json!({"from":from,"to":to}))
        }))
        .unwrap();
        let paths = graph.paths().unwrap();
        let edges: Vec<_> = paths
            .iter()
            .flat_map(|path| path.windows(2))
            .map(|pair| (pair[0].as_str(), pair[1].as_str()))
            .collect();
        assert_eq!(pairs.len(), edges.len());
        assert_eq!(
            pairs.into_iter().collect::<BTreeSet<_>>(),
            edges.into_iter().collect()
        );
        assert!(paths.iter().any(|path| path == &["note"]));
    }

    #[cfg(unix)]
    #[test]
    fn replacing_model_source_with_preserved_length_and_mtime_invalidate_cached_edges() {
        use crate::compass::{Cache, Kind, Tracked};
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let file = root.join("model.json");
        let body = r#"{"architecture":{"components":[{"id":"one"}],"edges":[]}}"#;
        std::fs::write(&file, body).unwrap();
        let mtime = file.metadata().unwrap().modified().unwrap();
        let tracked = Tracked::new(root, Kind::Research);
        let mut cache = Cache::new();
        let figure = |cache: &mut Cache| {
            let project = cache.read(&tracked, 0);
            assert_eq!(
                project.where_it_stands,
                "Model architecture declared in model.json."
            );
            project.research.unwrap().architecture[0].paths.clone()
        };
        assert_eq!(figure(&mut cache), [vec!["one"]]);
        let replacement = root.join("new.json");
        std::fs::write(&replacement, body.replace(r#""id":"one""#, r#""id":"two""#)).unwrap();
        std::fs::File::open(&replacement)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
        std::fs::rename(replacement, &file).unwrap();
        assert_eq!(figure(&mut cache), [vec!["two"]]);
    }

    #[test]
    fn malformed_unresolved_and_oversized_graphs_produce_no_figure() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("model.json");
        for value in [
            json!({"architectures":["EncoderDecoder"]}),
            json!({"architecture":{"components":[{"id":"x"},{"id":"x"}],"edges":[]}}),
            json!({"architecture":{"components":[{"id":"x"}],"edges":[{"from":"x","to":"unlisted"}]}}),
            json!({"architecture":{"components":[{"id":"unused"}],"edges":[]},"padding":" ".repeat(256*1024)}),
        ] {
            std::fs::write(&path, value.to_string()).unwrap();
            assert!(read(project.path()).is_empty());
        }
        #[cfg(unix)]
        {
            let other = tempfile::tempdir().unwrap();
            let elsewhere = other.path().join("config.json");
            std::fs::write(
                &elsewhere,
                r#"{"architecture":{"components":[{"id":"external"}],"edges":[]}}"#,
            )
            .unwrap();
            std::fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink(elsewhere, path).unwrap();
            assert_eq!(stamps(project.path())[0], None);
            assert!(read(project.path()).is_empty());
        }
    }
}
