//! The journal as the server's phases use it: the file it keeps and what it says about a file
//! that is not its own.

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use drydock_server::journal::Journal;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

// A scratch folder that is removed with the test; `path` is a journal file in a folder that
// does not exist yet.
struct Scratch {
    dir: PathBuf,
    path: PathBuf,
}

impl Scratch {
    fn new() -> Scratch {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("drydock-journal-{}-{n}", std::process::id()));
        let path = dir.join("var/lib/drydock/journal");
        Scratch { dir, path }
    }

    // With the file holding `content`, when there is one.
    fn with(content: Option<&str>) -> Scratch {
        let scratch = Scratch::new();
        if let Some(content) = content {
            fs::create_dir_all(scratch.path.parent().unwrap()).unwrap();
            fs::write(&scratch.path, content).unwrap();
        }
        scratch
    }

    fn journal(&self) -> Journal {
        Journal::new(self.path.clone())
    }

    fn bytes(&self) -> Option<Vec<u8>> {
        fs::read(&self.path).ok()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn set(steps: &[&str]) -> BTreeSet<String> {
    steps.iter().map(|s| (*s).to_owned()).collect()
}

fn mode(path: &std::path::Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

#[test]
fn a_step_is_open_when_its_last_line_is_a_starting() {
    let rows: [(&str, Option<&str>, &[&str]); 10] = [
        ("absent file", None, &[]),
        ("empty file", Some(""), &[]),
        (
            "one start",
            Some("starting sshd-reload\n"),
            &["sshd-reload"],
        ),
        (
            "start then done",
            Some("starting sshd-reload\ndone sshd-reload\n"),
            &[],
        ),
        ("a done with no start", Some("done x\n"), &[]),
        (
            "one of two closed",
            Some("starting a\nstarting b\ndone a\n"),
            &["b"],
        ),
        (
            "started again after its done",
            Some("starting a\ndone a\nstarting a\n"),
            &["a"],
        ),
        (
            "two starts, one done",
            Some("starting a\nstarting a\ndone a\n"),
            &[],
        ),
        (
            "a step named with a space",
            Some("starting service-set hearth\n"),
            &["service-set hearth"],
        ),
        (
            "any words after the first space",
            Some("starting a b\n"),
            &["a b"],
        ),
    ];
    for (case, content, want) in rows {
        let scratch = Scratch::with(content);

        let open = scratch.journal().open_steps();

        assert_eq!(open, Ok(set(want)), "{case}");
    }
}

#[test]
fn a_file_that_is_not_a_journal_is_an_error_for_every_call_and_stays_as_it_was() {
    // The content and the number of its first bad line.
    let rows: [(&str, u32); 11] = [
        ("garbage\n", 1),
        ("starting\n", 1),
        ("starting \n", 1),
        ("starting a\n\n", 2),
        ("begin x\n", 1),
        ("starting a", 1),
        ("starting a\ndone a", 2),
        ("STARTING a\n", 1),
        (" starting a\n", 1),
        ("starting a\u{1}b\n", 1),
        ("starting a\tb\n", 1),
    ];
    for (content, line) in rows {
        let scratch = Scratch::with(Some(content));
        let want = format!(
            "{}:{line}: not a journal line (expected `starting <what>` or `done <what>`)",
            scratch.path.display()
        );
        let journal = scratch.journal();

        let results = [
            journal.open_steps().map(|_| ()),
            journal.start("x"),
            journal.done("x"),
            journal.compact(),
        ];

        for result in results {
            assert_eq!(result.unwrap_err().message, want, "{content:?}");
        }
        assert_eq!(
            scratch.bytes(),
            Some(content.as_bytes().to_vec()),
            "{content:?}"
        );
    }
}

#[test]
fn start_and_done_append_one_line_each_and_only_when_it_changes_what_is_open() {
    let scratch = Scratch::new();
    let journal = scratch.journal();
    let mut seen = Vec::new();

    journal.start("sshd-reload").unwrap();
    seen.push(scratch.bytes());
    journal.start("sshd-reload").unwrap();
    seen.push(scratch.bytes());
    journal.done("sshd-reload").unwrap();
    seen.push(scratch.bytes());
    journal.done("sshd-reload").unwrap();
    seen.push(scratch.bytes());

    let after = |text: &str| Some(text.as_bytes().to_vec());
    assert_eq!(
        seen,
        [
            after("starting sshd-reload\n"),
            after("starting sshd-reload\n"),
            after("starting sshd-reload\ndone sshd-reload\n"),
            after("starting sshd-reload\ndone sshd-reload\n"),
        ]
    );
}

#[test]
fn the_first_start_makes_the_folders_0755_and_the_file_0644() {
    let scratch = Scratch::new();

    scratch.journal().start("sshd-reload").unwrap();

    let folders = ["var", "var/lib", "var/lib/drydock"].map(|f| mode(&scratch.dir.join(f)));
    assert_eq!((folders, mode(&scratch.path)), ([0o755; 3], 0o644));
}

// The mode a process asks for is cut by its umask, so the file is made exact afterwards. The
// umask is the process's, so the check runs in a child that the shell starts under a strict one.
#[test]
fn the_journal_file_is_0644_whatever_the_umask() {
    let test = "the_journal_file_is_0644_under_a_strict_umask";

    let child = std::process::Command::new("sh")
        .args(["-c", "umask 077; exec \"$0\" --ignored --exact \"$1\""])
        .arg(std::env::current_exe().unwrap())
        .arg(test)
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&child.stdout);
    assert!(
        child.status.success() && stdout.contains("1 passed"),
        "{stdout}"
    );
}

#[test]
#[ignore = "runs in a child with a strict umask"]
fn the_journal_file_is_0644_under_a_strict_umask() {
    let scratch = Scratch::new();

    scratch.journal().start("sshd-reload").unwrap();

    assert_eq!(mode(&scratch.path), 0o644);
}

#[test]
fn a_done_of_a_journal_that_does_not_exist_creates_nothing() {
    let scratch = Scratch::new();

    scratch.journal().done("other").unwrap();

    assert!(!scratch.dir.exists());
}

#[test]
fn a_step_that_cannot_be_written_is_refused_and_nothing_is_read_created_or_changed() {
    let rows: [(&str, &str, &str); 4] = [
        ("start", "", r#""""#),
        ("start", "a\nb", r#""a\nb""#),
        ("start", "a\tb", r#""a\tb""#),
        ("done", "", r#""""#),
    ];
    // Absent, a journal that is open, and one that would be a bad line if it were read.
    for content in [None, Some("starting z\n"), Some("garbage\n")] {
        for (call, what, quoted) in rows {
            let scratch = Scratch::with(content);
            let journal = scratch.journal();

            let result = if call == "start" {
                journal.start(what)
            } else {
                journal.done(what)
            };

            assert_eq!(
                result.unwrap_err().message,
                format!("journal: cannot write a step named {quoted}"),
                "{call} {what:?} over {content:?}"
            );
            assert_eq!(
                scratch.bytes(),
                content.map(|c| c.as_bytes().to_vec()),
                "{call} {what:?} over {content:?}"
            );
            assert_eq!(scratch.dir.join("var").exists(), content.is_some());
        }
    }
}

#[test]
fn compact_keeps_one_starting_line_for_each_open_step_in_the_order_it_was_opened() {
    let rows: [(&str, Option<&str>, Option<&str>); 5] = [
        (
            "an order of last starts",
            Some("starting a\nstarting b\ndone a\nstarting a\n"),
            Some("starting b\nstarting a\n"),
        ),
        ("nothing open", Some("starting a\ndone a\n"), None),
        ("absent file", None, None),
        (
            "a step started twice",
            Some("starting a\nstarting a\n"),
            Some("starting a\n"),
        ),
        (
            "a step started again after another",
            Some("starting a\nstarting b\nstarting a\n"),
            Some("starting b\nstarting a\n"),
        ),
    ];
    for (case, content, want) in rows {
        let scratch = Scratch::with(content);

        scratch.journal().compact().unwrap();

        assert_eq!(
            scratch.bytes(),
            want.map(|w| w.as_bytes().to_vec()),
            "{case}"
        );
    }
}

#[test]
fn a_journal_that_is_a_folder_is_an_error_that_starts_with_its_path_for_every_call() {
    let scratch = Scratch::new();
    fs::create_dir_all(&scratch.path).unwrap();
    let journal = scratch.journal();

    let results = [
        journal.open_steps().map(|_| ()),
        journal.start("x"),
        journal.done("x"),
        journal.compact(),
    ];

    let path = scratch.path.display().to_string();
    for result in results {
        let message = result.unwrap_err().message;
        assert!(message.starts_with(&path), "{message}");
    }
}
