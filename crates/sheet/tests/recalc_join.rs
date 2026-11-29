//! Dropping a `Recalculator` joins its worker. This file holds one test so no other test's
//! session runs alongside it in this process.

use std::{io, sync::Arc, time::Duration};

use guiraffe_sheet::{BuiltinEngine, CellPos, Recalculator};

/// Live `sheet-recalc` threads in this process (Linux; elsewhere always 0).
fn recalc_threads() -> usize {
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
        return 0;
    };
    tasks
        .flatten()
        .filter(|task| {
            std::fs::read_to_string(task.path().join("comm"))
                .is_ok_and(|name| name.trim_end() == "sheet-recalc")
        })
        .count()
}

#[test]
fn no_recalc_thread_outlives_its_session() -> io::Result<()> {
    let entries: Vec<_> = (1..=100_000)
        .map(|row| (CellPos::new(row, 0), Arc::from(format!("=A{row}+1"))))
        .collect();
    // Idle, busy updating, and busy calculating.
    for delay in [None, Some(0), Some(30), Some(150)] {
        let mut worker = Recalculator::new(1_000_000, 1000, Arc::new(BuiltinEngine))?;
        // A new thread names itself once it runs, so wait for it to appear.
        if cfg!(target_os = "linux") {
            let start = std::time::Instant::now();
            while recalc_threads() != 1 && start.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(recalc_threads(), 1);
        }
        if let Some(ms) = delay {
            worker.submit(entries.clone());
            std::thread::sleep(Duration::from_millis(ms));
        }
        drop(worker);
        // Drop has joined the worker; the kernel may list the exited task for a moment more.
        let start = std::time::Instant::now();
        while recalc_threads() != 0 && start.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            recalc_threads(),
            0,
            "a sheet-recalc thread outlived its session"
        );
    }
    Ok(())
}
