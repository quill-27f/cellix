//! What Linux's files under `/proc` and `/sys/fs/cgroup` say, from their text alone.

use super::Ticks;

/// One process, from its `stat`. Times are in the system's ticks and memory in its pages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stat {
    pub name: String,
    pub state: char,
    pub parent: u32,
    pub used: u64,
    pub ended: u64,
    pub started: u64,
    pub pages: u64,
}

/// `pid (name) state ppid ...`, where the name can hold spaces and brackets.
pub fn stat(text: &str) -> Option<Stat> {
    let (front, rest) = text.rsplit_once(')')?;
    let (_, name) = front.split_once('(')?;
    let rest: Vec<&str> = rest.split_whitespace().collect();
    let number = |at: usize| rest.get(at)?.parse::<u64>().ok();
    // Children's times are signed there, and are never less than nothing.
    Some(Stat {
        name: name.to_string(),
        state: rest.first()?.chars().next()?,
        parent: rest.get(1)?.parse().ok()?,
        used: number(11)? + number(12)?,
        ended: number(13)? + number(14)?,
        started: number(19)?,
        // Signed too, and under nothing for a moment as a process goes.
        pages: number(21).unwrap_or_default(),
    })
}

/// The processors' time and how many there are, from `/proc/stat`. Waiting for a disk is idle.
pub fn ticks(text: &str) -> (Option<Ticks>, u32) {
    let mut lines = text.lines();
    let all = lines.next().and_then(|line| {
        let line = line.strip_prefix("cpu ")?;
        let times: Vec<u64> = (line.split_whitespace())
            // What guests had is in the first two already.
            .take(8)
            .map(|word| word.parse().ok())
            .collect::<Option<_>>()?;
        let all: u64 = times.iter().sum();
        let idle = times.get(3)? + times.get(4).copied().unwrap_or_default();
        Some(Ticks {
            busy: all - idle,
            all,
        })
    });
    let cores = lines.take_while(|line| line.starts_with("cpu")).count();
    (all, u32::try_from(cores).unwrap_or(u32::MAX))
}

/// The bytes `/proc/meminfo` gives for `name`.
pub fn memory(text: &str, name: &str) -> Option<u64> {
    let line = text
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?;
    let kb: u64 = line.split_whitespace().next()?.parse().ok()?;
    Some(kb * 1024)
}

/// The memory there is and what's free of it, where a container may have only part of the
/// machine's: `most` is its `memory.max`, `used` its `memory.current`, and `stat` its
/// `memory.stat`, which says what of that is a cache of files that gives way.
pub fn within(
    (total, free): (Option<u64>, Option<u64>),
    most: Option<&str>,
    used: Option<&str>,
    stat: Option<&str>,
) -> (Option<u64>, Option<u64>) {
    let number = |text: Option<&str>| text?.trim().parse::<u64>().ok();
    // `max` is no number: no limit.
    let Some(most) = number(most).filter(|most| total.is_none_or(|total| *most < total)) else {
        return (total, free);
    };
    let cache = stat.and_then(|stat| {
        let line = stat
            .lines()
            .find_map(|line| line.strip_prefix("inactive_file "));
        number(line)
    });
    let left = number(used).map(|used| {
        let held = used.saturating_sub(cache.unwrap_or_default());
        most.saturating_sub(held)
    });
    // Never more than the machine itself has.
    let free = left.map(|left| free.map_or(left, |free| free.min(left)));
    (Some(most), free)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linuxs_files_are_read_as_they_are_written() {
        // A name with a space and a bracket in it, as a program can give itself.
        let text = "42 (tmux: (a) b) S 7 42 42 34816 42 4194304 900 0 0 0 150 50 300 100 20 0 1 0 \
                    8000 99999 256 18446744073709551615 1 1";
        let stat = stat(text).unwrap();
        assert_eq!((stat.name.as_str(), stat.state), ("tmux: (a) b", 'S'));
        assert_eq!((stat.parent, stat.started, stat.pages), (7, 8000, 256));
        assert_eq!((stat.used, stat.ended), (200, 400));
        assert_eq!(stat("42 (cut"), None);

        let text = "cpu  100 5 50 800 45 0 0 0 30 0\ncpu0 50 0 0 0\ncpu1 50 0 0 0\nintr 1 2\n";
        let ticks = Ticks {
            busy: 155,
            all: 1000,
        };
        assert_eq!(ticks(text), (Some(ticks), 2));
        assert_eq!(ticks(""), (None, 0));

        let text = "MemTotal:       16000 kB\nMemFree:  10 kB\nMemAvailable:    4000 kB\n";
        assert_eq!(memory(text, "MemAvailable"), Some(4000 * 1024));
        assert_eq!(memory(text, "Mem"), None);
    }

    /// A container has the memory it may use, not the machine's, less what of it can't give way.
    #[test]
    fn a_container_has_the_memory_it_was_given() {
        let machine = (Some(1000), Some(600));
        let stat = Some("anon 5\ninactive_file 50\n");
        let given = within(machine, Some("400\n"), Some("150\n"), stat);
        assert_eq!(given, (Some(400), Some(300)));
        // The machine itself has less left than that.
        let given = within((Some(1000), Some(20)), Some("400\n"), Some("150\n"), stat);
        assert_eq!(given, (Some(400), Some(20)));
        for no_limit in [None, Some("max\n"), Some("9000\n")] {
            assert_eq!(within(machine, no_limit, Some("150"), stat), machine);
        }
    }
}
