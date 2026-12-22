//! The race `test_program` is for, run on purpose (0.40, #160).

use std::process::Command;
use std::thread;

/// Threads that each write a stand-in and start it at once, many times over: a program written
/// by `write_program` is never busy when it's started, though the other threads' forks copy
/// whatever this process has open at that moment. Written with `fs::write` and a chmod instead,
/// as every test did, some of these starts failed on Linux with "Text file busy".
#[test]
fn a_program_written_here_starts_while_other_threads_start_theirs() {
    const THREADS: usize = 8;
    const ROUNDS: usize = 40;
    let dir = tempfile::tempdir().unwrap();
    let runs: Vec<_> = (0..THREADS)
        .map(|thread| {
            let dir = dir.path().to_path_buf();
            thread::spawn(move || {
                let mut failed = Vec::new();
                for round in 0..ROUNDS {
                    let program = dir.join(format!("stand-in-{thread}-{round}"));
                    let body = "#!/bin/sh\nexit 0\n";
                    if let Err(error) = crate::test_program::write_program(&program, body) {
                        failed.push(format!("writing {}: {error}", program.display()));
                        continue;
                    }
                    match Command::new(&program).status() {
                        Ok(status) if status.success() => {}
                        Ok(status) => failed.push(format!("{} ended {status}", program.display())),
                        Err(error) => failed.push(format!("{}: {error}", program.display())),
                    }
                }
                failed
            })
        })
        .collect();
    let failed: Vec<String> = runs
        .into_iter()
        .flat_map(|run| run.join().unwrap())
        .collect();
    assert!(
        failed.is_empty(),
        "{} of {} starts failed, first: {:?}",
        failed.len(),
        THREADS * ROUNDS,
        &failed[..failed.len().min(5)]
    );
}
