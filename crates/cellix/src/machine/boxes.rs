//! Which processes are a Linux box: one that has a machine of its own running in it. A short list
//! of kinds, each by all of its marks, and no other is guessed. The marks are good enough to show
//! a row and never for more: nothing here is ever stopped.

use std::path::Path;

use super::BoxKind;

/// What tells a box from another program.
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
pub(super) struct Marks<'a> {
    /// The path it was started by, and its program as the system has it.
    pub started: &'a Path,
    pub program: &'a Path,
    /// Its first argument after its own name.
    pub first: &'a str,
    /// The person's own folder.
    pub home: &'a Path,
}

/// A process that is a box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Boxed {
    pub kind: BoxKind,
    /// The box's own ID, in lower case, where its path has it.
    pub tie: Option<String>,
}

/// Whether a program that goes by `name` may be a box, before anything is asked of it.
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
pub(super) fn may_be(name: &str) -> bool {
    matches!(name, "vitrine" | "OrbStack Helper")
}

/// The box a process with these `marks` is. Vitrine's parent process has the same program, and
/// not the path or the argument.
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
pub(super) fn boxed(marks: &Marks) -> Option<Boxed> {
    let Marks { program, .. } = marks;
    let docks = "Library/Application Support/Vitrine/dock";
    if marks.first == "__krun-worker" && program.ends_with("Vitrine.app/Contents/MacOS/vitrine") {
        let rest = marks.started.strip_prefix(marks.home.join(docks)).ok()?;
        let id = rest.iter().next()?;
        let inside = rest.strip_prefix(id).ok()?;
        return (inside == Path::new("Linux.app/Contents/MacOS/vitrine")).then_some(Boxed {
            kind: BoxKind::Vitrine,
            // All of the folder's name, which is the ID that Vitrine itself gives.
            tie: id.to_str().map(str::to_ascii_lowercase),
        });
    }
    let helper = "OrbStack Helper.app/Contents/MacOS/OrbStack Helper";
    let orb = program.ends_with(helper) && program.iter().any(|part| part == "OrbStack.app");
    // One process is one Linux for all of OrbStack's machines and containers.
    (orb && marks.first == "vmgr").then_some(Boxed {
        kind: BoxKind::OrbStack,
        tie: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box has all of its marks: what's started beside it, or only looks like it, is none.
    #[test]
    fn a_linux_box_is_told_by_all_of_its_marks() {
        let vitrine = "/Applications/Vitrine.app/Contents/MacOS/vitrine";
        let dock = "/h/Library/Application Support/Vitrine/dock";
        let started = format!("{dock}/ab12-00AA-BB/Linux.app/Contents/MacOS/vitrine");
        let orb = "/Applications/OrbStack.app/Contents/Frameworks/OrbStack Helper.app/Contents/MacOS/OrbStack Helper";
        let of = |started: &str, program: &str, first: &str| {
            let found = boxed(&Marks {
                started: Path::new(started),
                program: Path::new(program),
                first,
                home: Path::new("/h"),
            });
            // No box is passed over by the look at its name that comes first.
            let name = Path::new(program).file_name().unwrap().to_str().unwrap();
            assert!(found.is_none() || may_be(name), "{name}");
            found
        };
        let found = of(&started, vitrine, "__krun-worker").unwrap();
        assert_eq!(found.kind, BoxKind::Vitrine);
        assert_eq!(found.tie.as_deref(), Some("ab12-00aa-bb"), "all of it");
        let found = of(orb, orb, "vmgr").unwrap();
        assert_eq!((found.kind, found.tie), (BoxKind::OrbStack, None));
        let deeper = format!("{dock}/x/ab12/Linux.app/Contents/MacOS/vitrine");
        let others = started.replace("/h/", "/k/");
        for (started, program, first) in [
            (vitrine, vitrine, "__supervise"),
            (vitrine, vitrine, "__krun-worker"),
            (&started, vitrine, "console"),
            (&started, "/tmp/vitrine", "__krun-worker"),
            (&deeper, vitrine, "__krun-worker"),
            (&others, vitrine, "__krun-worker"),
            (orb, orb, "other"),
            (orb, "/tmp/OrbStack Helper", "vmgr"),
        ] {
            assert_eq!(of(started, program, first), None, "{started} {first}");
        }
    }
}
