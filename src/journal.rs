//! What the process did — a build started, a dataset renamed, a zone that
//! could not be read — written as Go's log package writes it: to the terminal
//! until `divert` sends it to a file.
//!
//! The window is the interface; a terminal filling with "ui: build …" lines
//! behind it is noise nobody asked for, and the terminal is kept for what
//! someone has to act on — an error, the address `legato serve` listens on.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

enum Sink {
    Stderr,
    File(File),
    Discard,
}

static SINK: Mutex<Sink> = Mutex::new(Sink::Stderr);

/// The size past which the journal starts again empty. It is worth having the
/// day something went wrong and not worth a file that grows for a year.
const JOURNAL_MAX: u64 = 2 << 20;

/// Sends the log to `path` from now on. A journal that cannot be opened is not
/// a reason to write to the terminal after all: the log is then dropped.
pub fn divert(path: &Path) {
    let truncate = std::fs::metadata(path).is_ok_and(|m| m.len() > JOURNAL_MAX);
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true);
    if truncate {
        opts.write(true).truncate(true);
    } else {
        opts.append(true);
    }
    let mut dir = std::fs::DirBuilder::new();
    dir.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        opts.mode(0o600);
        dir.mode(0o700);
    }
    let opened = path.parent().map_or(Ok(()), |p| dir.create(p)).and_then(|()| opts.open(path));
    *SINK.lock().unwrap() = match opened {
        Ok(f) => Sink::File(f),
        Err(_) => Sink::Discard,
    };
}

/// One line, stamped with the local time.
pub fn write(args: std::fmt::Arguments) {
    let line = format!("{} {args}\n", chrono::Local::now().format("%Y/%m/%d %H:%M:%S"));
    match &mut *SINK.lock().unwrap() {
        Sink::Stderr => {
            let _ = std::io::stderr().write_all(line.as_bytes());
        }
        Sink::File(f) => {
            let _ = f.write_all(line.as_bytes());
        }
        Sink::Discard => {}
    }
}

/// `log.Printf`.
#[macro_export]
macro_rules! journal {
    ($($arg:tt)*) => { $crate::journal::write(format_args!($($arg)*)) };
}
