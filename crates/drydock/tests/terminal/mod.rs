//! The drydock program in a pseudo-terminal, for the tests of what only a terminal shows.
#![allow(dead_code)]

use std::ffi::OsStr;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{Winsize, tcsetwinsize};

/// The program in a pseudo-terminal of 80 by 24: what is typed goes in as a terminal sends it,
/// and what it draws is kept as the 24 rows a person sees.
pub struct Terminal {
    pub child: Child,
    side: File,
    output: Receiver<Vec<u8>>,
    pub said: Vec<u8>,
}

impl Terminal {
    /// Starts the program with the stand-ins of `programs`, its home in `home`.
    pub fn start(home: &Path, programs: &[(&str, PathBuf)]) -> Terminal {
        let side = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&side).unwrap();
        unlockpt(&side).unwrap();
        let size = Winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let name = ptsname(&side, Vec::new()).unwrap();
        let name = OsStr::from_bytes(name.as_bytes());
        let open = || File::options().read(true).write(true).open(name).unwrap();
        let tty = open();
        tcsetwinsize(&tty, size).unwrap();

        let mut command = Command::new(env!("CARGO_BIN_EXE_drydock"));
        command
            .env_remove("DRYDOCK_VAULT")
            .env("HOME", home)
            .env("XDG_STATE_HOME", home.join("state"))
            .env("TERM", "xterm-256color");
        for (var, program) in programs {
            command.env(var, program);
        }
        command
            .stdin(Stdio::from(tty))
            .stdout(open())
            .stderr(open());
        // A session of its own: the terminal the tests run in is not the program's.
        // SAFETY: `setsid` is one system call and allocates nothing, as `pre_exec` asks.
        unsafe {
            command.pre_exec(|| rustix::process::setsid().map(drop).map_err(Into::into));
        }
        let child = command.spawn().unwrap();
        let side = File::from(side);
        let (tx, output) = mpsc::channel();
        let mut from = side.try_clone().unwrap();
        thread::spawn(move || {
            let mut bytes = [0; 4096];
            // The end is an error on Linux and an empty read on a Mac.
            while let Ok(n @ 1..) = from.read(&mut bytes) {
                // A terminal says where its cursor is when it is asked.
                if bytes[..n].windows(4).any(|asked| asked == b"\x1b[6n") {
                    let _ = from.write_all(b"\x1b[1;1R");
                }
                if tx.send(bytes[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        Terminal {
            child,
            side,
            output,
            said: Vec::new(),
        }
    }

    pub fn type_in(&mut self, text: &str) {
        self.side.write_all(text.as_bytes()).unwrap();
    }

    pub fn wait_for(&mut self, text: &str) {
        self.wait_until(text, |window| {
            window.rows().iter().any(|row| row.contains(text))
        });
    }

    /// Waits for a text beside the screen, where the terminal is a plain one.
    pub fn wait_for_plain(&mut self, text: &str) {
        self.wait_until(text, |window| {
            String::from_utf8_lossy(&window.said).contains(text)
        });
    }

    fn wait_until(&mut self, text: &str, is_there: impl Fn(&Terminal) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !is_there(self) {
            let left = end.saturating_duration_since(Instant::now());
            match self.output.recv_timeout(left) {
                Ok(bytes) => self.said.extend(bytes),
                Err(_) => panic!("no {text:?} on the screen: {:#?}", self.rows()),
            }
        }
    }

    // Waits for what the program draws next.
    pub fn hear(&mut self) {
        let bytes = self.output.recv_timeout(Duration::from_secs(30));
        self.said.extend(bytes.expect("the program draws on"));
    }

    // The rows drawn: a cursor moved by `ESC [ row ; column H`, and text. Colours and modes
    // change no text.
    pub fn rows(&self) -> Vec<String> {
        let mut cells = vec![vec![' '; 80]; 24];
        let (mut y, mut x) = (0, 0);
        let text = String::from_utf8_lossy(&self.said);
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            if c != '\u{1b}' {
                if let Some(cell) = cells.get_mut(y).and_then(|row| row.get_mut(x)) {
                    *cell = c;
                }
                x += 1;
                continue;
            }
            if chars.next() != Some('[') {
                continue;
            }
            let mut asked = String::new();
            let last = chars.by_ref().find(|c| {
                asked.push(*c);
                c.is_ascii_alphabetic()
            });
            let at: Vec<usize> = (asked.trim_end_matches(char::is_alphabetic).split(';'))
                .filter_map(|n| n.parse().ok())
                .collect();
            match (last, &at[..]) {
                (Some('H'), [row, column]) => (y, x) = (row - 1, column - 1),
                (Some('J'), _) => cells = vec![vec![' '; 80]; 24],
                _ => {}
            }
        }
        cells.iter().map(|row| row.iter().collect()).collect()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
