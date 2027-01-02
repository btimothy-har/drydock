//! The commands of drydock, each described once. Help, the usage in an error, the flags a parser
//! takes and `docs/commands.md` come from here.

use drydock_core::cli::Spec;
use drydock_core::error::Result;

use super::{
    app_command, completion_command, help_command, list_command, server_command, storage_command,
    toolchain_command, update_command, version,
};

pub struct Command {
    /// The words that name it, after `drydock`.
    pub name: &'static str,
    /// Another word for it, which help and the manual leave out.
    pub also: Option<&'static str>,
    /// What it does, in a line of the list of commands.
    pub line: &'static str,
    /// What follows the name, a line for each way to use it, but for the flags that `asks` adds.
    pub usage: &'static [&'static str],
    /// What a person has to know besides; may be empty. What is code stands in backticks here
    /// and in `Flag::what`: the manual shows them, a terminal doesn't.
    pub more: &'static str,
    /// Its flags, but for those that `asks` adds.
    pub flags: &'static [Flag],
    pub asks: Asks,
    pub example: &'static str,
    /// Its page in the manual.
    pub page: Page,
    /// Gets the words after the first. The commands of a group share it.
    pub run: fn(&[String]) -> Result<()>,
}

pub struct Flag {
    /// Without its dashes.
    pub name: &'static str,
    /// What its value is called, when it takes one.
    pub value: Option<&'static str>,
    /// Whether it, with its value, may be given more than once.
    pub many: bool,
    pub what: &'static str,
}

/// Whether a command shows a plan and asks, which gives it flags of its own.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Asks {
    Nothing,
    Plan,
    /// The yes is a name typed on a terminal, which no flag gives.
    Typed,
}

pub struct Page {
    /// The heading it stands under.
    pub title: &'static str,
    /// The file under `docs/`, and the heading in it.
    pub path: &'static str,
}

const DRY_RUN: Flag = flag("dry-run", "Show the plan and stop");
const YES: Flag = flag(
    "yes",
    "Answer the question with yes. With no terminal and no `--yes`, nothing happens",
);
const JSON: Flag = flag(
    "json",
    "Print the plan, then one JSON line per event. It never asks, so add `--yes` to change anything",
);
/// What a command that shows a plan takes besides its own flags.
pub const PLAN_FLAGS: [&Flag; 3] = [&DRY_RUN, &YES, &JSON];

const PROFILE: Flag = Flag {
    many: true,
    ..valued(
        "profile",
        "profile",
        "Install this profile of tools. May be given more than once",
    )
};
const PACKAGE: Flag = Flag {
    many: true,
    ..valued(
        "package",
        "name",
        "Install this Nix package too. May be given more than once",
    )
};

const fn flag(name: &'static str, what: &'static str) -> Flag {
    Flag {
        name,
        value: None,
        many: false,
        what,
    }
}

const fn valued(name: &'static str, value: &'static str, what: &'static str) -> Flag {
    Flag {
        value: Some(value),
        ..flag(name, what)
    }
}

const fn page(title: &'static str, path: &'static str) -> Page {
    Page { title, path }
}

/// Every command, in the order that help lists them. The commands of a group stand together.
pub const COMMANDS: &[Command] = &[
    Command {
        name: "list",
        also: None,
        line: "List the servers and apps, with each app's port and addresses",
        usage: &["[--json]"],
        more: "It asks 1Password only, so it doesn't say whether a server is online. An app's service has a row of its own.",
        flags: &[flag(
            "json",
            "Print one JSON document instead, with the same in fields that stay as they are",
        )],
        asks: Asks::Nothing,
        example: "drydock list --json",
        page: page("List servers and apps", "reference/list.md"),
        run: list_command,
    },
    Command {
        name: "server new",
        also: None,
        line: "Make a server",
        usage: &[
            "<name> [--region <region>] [--size <size>] [--storage <GB|volume> [--standard]] [--profile <profile>]... [--package <name>]...",
        ],
        more: "If a run stops or fails, run the same command again: it finishes the server and makes no second one.",
        flags: &[
            valued(
                "region",
                "region",
                "Where Vultr makes it. Without it, the one in your settings",
            ),
            valued(
                "size",
                "size",
                "The plan at Vultr. Without it, the one in your settings",
            ),
            valued(
                "storage",
                "GB|volume",
                "Give it a volume: a number makes a new one of that many GB, a name takes a free one",
            ),
            flag(
                "standard",
                "Make the new volume of the standard kind, not performance",
            ),
            PROFILE,
            PACKAGE,
        ],
        asks: Asks::Plan,
        example: "drydock server new test1 --storage 50 --profile development",
        page: page("Make a server", "servers/make.md"),
        run: server_command,
    },
    Command {
        name: "server update",
        also: None,
        line: "Bring a whole server up to date",
        usage: &["<name>"],
        more: "This covers drydock's own program there, Ubuntu's packages, Tailscale and the toolchain. If it can restart the server, the plan says so.",
        flags: &[],
        asks: Asks::Plan,
        example: "drydock server update test1",
        page: page("Update a server", "servers/update.md"),
        run: server_command,
    },
    Command {
        name: "server restart",
        also: None,
        line: "Restart a server",
        usage: &["<name>"],
        more: "Its apps go down for a moment and come back.",
        flags: &[],
        asks: Asks::Plan,
        example: "drydock server restart test1",
        page: page("Restart a server", "servers/restart.md"),
        run: server_command,
    },
    Command {
        name: "server destroy",
        also: None,
        line: "Remove a server",
        usage: &["<name> [--purge]"],
        more: "Its apps go with it. A volume on it is kept, unless you give `--purge`. To confirm, you type the server's name.",
        flags: &[flag(
            "purge",
            "Delete its volume and the data on it too. You type the volume's name for that, and `--yes` doesn't answer it",
        )],
        asks: Asks::Plan,
        example: "drydock server destroy test1 --dry-run",
        page: page("Destroy a server", "servers/destroy.md"),
        run: server_command,
    },
    Command {
        name: "app add",
        also: None,
        line: "Add an app to a server",
        usage: &["<server> <app> [--port <port>] [--private] [--public <domain>]"],
        more: "Give `--private`, `--public` or both. Then log in to the app's own account with `ssh app-<app>@<server>` to run it.",
        flags: &[
            valued(
                "port",
                "port",
                "The port the app listens on. Without it, a free one",
            ),
            flag("private", "Give it an address on your tailnet"),
            valued(
                "public",
                "domain",
                "Give it an address under this domain, which anyone on the Internet can reach",
            ),
        ],
        asks: Asks::Plan,
        example: "drydock app add test1 web --private",
        page: page("Add an app", "apps/addresses.md#add-an-app"),
        run: app_command,
    },
    Command {
        name: "app address",
        also: None,
        line: "Change the addresses of an app, or of one of its services",
        usage: &[
            "<server> <app> [--private] [--public <domain>]",
            "<server> <app> --service <service> [--port <port>] [--private] [--public <domain>]",
            "<server> <app> --service <service> --remove",
        ],
        more: "Name every address it is to have: one you leave out is turned off. The app keeps running.",
        flags: &[
            flag("private", "Give it an address on your tailnet"),
            valued(
                "public",
                "domain",
                "Give it an address under this domain, which anyone on the Internet can reach",
            ),
            valued(
                "service",
                "service",
                "Add or change this service, and leave the app's other addresses alone",
            ),
            valued(
                "port",
                "port",
                "The port of the service. Without it, a new service gets a free one",
            ),
            flag("remove", "Remove the service"),
        ],
        asks: Asks::Plan,
        example: "drydock app address test1 web --service admin --private",
        page: page(
            "Change an app's addresses",
            "apps/addresses.md#change-an-apps-addresses",
        ),
        run: app_command,
    },
    Command {
        name: "app secrets",
        also: None,
        line: "Have the server read an app's secrets again",
        usage: &["<server> <app>"],
        more: "It never shows a value. A running app keeps the old ones until you restart it. An app gets its first secrets on its page on the screen.",
        flags: &[],
        asks: Asks::Plan,
        example: "drydock app secrets test1 web",
        page: page("Change a secret", "secrets/change.md"),
        run: app_command,
    },
    Command {
        name: "app remove",
        also: None,
        line: "Take an app down",
        usage: &["<server> <app> [--purge]"],
        more: "Its account, data and login key stay, unless you give `--purge`.",
        flags: &[flag("purge", "Delete its account, data and login key too")],
        asks: Asks::Plan,
        example: "drydock app remove test1 web",
        page: page("Remove an app", "apps/remove.md"),
        run: app_command,
    },
    Command {
        name: "storage list",
        also: None,
        line: "List the volumes, and the server each is on",
        usage: &[""],
        more: "",
        flags: &[],
        asks: Asks::Nothing,
        example: "drydock storage list",
        page: page("Volumes", "storage/volumes.md"),
        run: storage_command,
    },
    Command {
        name: "storage new",
        also: None,
        line: "Make a volume",
        usage: &["<name> <GB> [--standard] [--region <region>]"],
        more: "It is made on no server yet.",
        flags: &[
            flag("standard", "Make it of the standard kind, not performance"),
            valued(
                "region",
                "region",
                "Where Vultr makes it. Without it, the one in your settings",
            ),
        ],
        asks: Asks::Plan,
        example: "drydock storage new data 50",
        page: page("Volumes", "storage/volumes.md"),
        run: storage_command,
    },
    Command {
        name: "storage attach",
        also: None,
        line: "Attach a volume to a server",
        usage: &["<name> <server>"],
        more: "The server mounts it at `/data`. An empty disk is formatted first, one that holds data never.",
        flags: &[],
        asks: Asks::Plan,
        example: "drydock storage attach data test1",
        page: page("Volumes", "storage/volumes.md"),
        run: storage_command,
    },
    Command {
        name: "storage grow",
        also: None,
        line: "Make a volume larger",
        usage: &["<name> <GB>"],
        more: "The size is the new one in all, at least 5 GB more than now. A volume never gets smaller.",
        flags: &[],
        asks: Asks::Plan,
        example: "drydock storage grow data 80",
        page: page("Volumes", "storage/volumes.md"),
        run: storage_command,
    },
    Command {
        name: "storage move",
        also: None,
        line: "Move a server's data to another volume",
        usage: &["<old> <new>"],
        more: "The new volume takes the place of the old one on its server. The apps run while the data is copied, and are down while the last changes are copied and the two are compared.",
        flags: &[],
        asks: Asks::Plan,
        example: "drydock storage move data bigger",
        page: page("Move a server to another volume", "storage/move.md"),
        run: storage_command,
    },
    Command {
        name: "storage destroy",
        also: None,
        line: "Delete a volume and the data on it",
        usage: &["<name>"],
        more: "To confirm, you type the volume's name. No flag answers that, so it needs a terminal.",
        flags: &[],
        asks: Asks::Typed,
        example: "drydock storage destroy data --dry-run",
        page: page("Volumes", "storage/volumes.md"),
        run: storage_command,
    },
    Command {
        name: "toolchain",
        also: None,
        line: "Give a server, or this Mac, its tools",
        usage: &["(<server> | --local) [--profile <profile>]... [--package <name>]..."],
        more: "The profiles you name replace the ones there are, and so do the packages. Name none of a kind, and those stay.",
        flags: &[
            flag(
                "local",
                "This Mac, for your own account. It needs no first start",
            ),
            PROFILE,
            PACKAGE,
        ],
        asks: Asks::Plan,
        example: "drydock toolchain test1 --profile development",
        page: page("Toolchain", "toolchain.md"),
        run: toolchain_command,
    },
    Command {
        name: "update",
        also: Some("upgrade"),
        line: "Replace drydock on this Mac with the newest release",
        usage: &[""],
        more: "It asks nothing and needs no first start. To update a server: `drydock server update`.",
        flags: &[],
        asks: Asks::Nothing,
        example: "drydock update",
        page: page("Update", "setup/install.md#update"),
        run: update_command,
    },
    Command {
        name: "completion",
        also: None,
        line: "Print the script that completes drydock with Tab",
        usage: &["(zsh | bash)"],
        more: "On a Mac with a toolchain, your shells read it by themselves.",
        flags: &[],
        asks: Asks::Nothing,
        example: "eval \"$(drydock completion zsh)\"",
        page: page(
            "Completion with Tab",
            "setup/install.md#completion-with-tab",
        ),
        run: completion_command,
    },
    Command {
        name: "--version",
        also: None,
        line: "Print drydock's version",
        usage: &[""],
        more: "",
        flags: &[],
        asks: Asks::Nothing,
        example: "drydock --version",
        page: page("Install and update", "setup/install.md"),
        run: version,
    },
    Command {
        name: "help",
        also: None,
        line: "List the commands, or show the help of one",
        usage: &["[<command>]"],
        more: "`--help` or `-h` anywhere in a command does the same, and then nothing is started.",
        flags: &[],
        asks: Asks::Nothing,
        example: "drydock help app address",
        page: page("Commands", "commands.md"),
        run: help_command,
    },
];

impl Command {
    /// The first of its words, which names its group or itself.
    pub fn group(&self) -> &'static str {
        self.name.split(' ').next().unwrap_or(self.name)
    }

    /// The word that names it in its group; none when it is in no group.
    pub fn in_group(&self) -> Option<&'static str> {
        self.name.split_once(' ').map(|(_, word)| word)
    }

    pub(super) fn is_named(&self, word: &str) -> bool {
        self.group() == word || self.also == Some(word)
    }

    /// Those of the plan's flags it takes.
    pub fn plan_flags(&self) -> impl Iterator<Item = &'static Flag> {
        let asks = self.asks;
        (PLAN_FLAGS.into_iter()).filter(move |flag| match asks {
            Asks::Nothing => false,
            Asks::Plan => true,
            Asks::Typed => flag.name != "yes",
        })
    }

    pub fn all_flags(&self) -> impl Iterator<Item = &'static Flag> {
        self.flags.iter().chain(self.plan_flags())
    }

    /// Each way to use it, as it is typed.
    pub fn usage_lines(&self) -> Vec<String> {
        let plan: String = (self.plan_flags())
            .map(|flag| format!(" [{}]", flag.shown()))
            .collect();
        (self.usage.iter())
            .map(|usage| {
                format!("drydock {} {usage}", self.name)
                    .trim_end()
                    .to_owned()
                    + &plan
            })
            .collect()
    }
}

impl Flag {
    /// As it is typed, with what its value is called.
    pub fn shown(&self) -> String {
        match self.value {
            None => format!("--{}", self.name),
            Some(value) => format!("--{} <{value}>", self.name),
        }
    }
}

/// The flags of a group, by their names: a parser reads the line before it knows which of the
/// group's commands it is.
pub(super) struct Known {
    flags: Vec<&'static str>,
    pub(super) valued: Vec<&'static str>,
    /// Those that take a value and may be given more than once, which `toolchain::lists` reads.
    pub(super) many: Vec<&'static str>,
}

impl Known {
    pub(super) fn of(group: &str) -> Known {
        let mut known = Known {
            flags: Vec::new(),
            valued: Vec::new(),
            many: Vec::new(),
        };
        for command in COMMANDS.iter().filter(|c| c.group() == group) {
            // `--yes` is taken, and answers nothing, where the yes is typed.
            let plan = (command.asks != Asks::Nothing).then_some(PLAN_FLAGS);
            for flag in command.flags.iter().chain(plan.into_iter().flatten()) {
                let names = match (flag.value, flag.many) {
                    (None, _) => &mut known.flags,
                    (Some(_), false) => &mut known.valued,
                    (Some(_), true) => &mut known.many,
                };
                names.push(flag.name);
            }
        }
        known
    }

    pub(super) fn spec(&self) -> Spec<'_> {
        Spec {
            flags: &self.flags,
            valued: &self.valued,
            positionals: 0..=usize::MAX,
        }
    }
}
