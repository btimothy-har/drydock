# AGENTS.md

drydock deploys virtual machines and the apps on them as a personal cloud: private by default, each app under its own account, public only when asked, and every secret and all server configuration in 1Password, never in git (a server's toolchain lists are kept on the server itself). Every change must keep that, and keep every command safe to run again after it stops halfway.

## Layout

- `crates/drydock/`: the program you run on your Mac
- `crates/drydock-core/`: code shared with the server program
- `crates/drydock-server/`: the program that runs on a server
- `recipe/`: OpenTofu for a server (`recipe/server/`, with its cloud-init template) and for a volume (`recipe/volume/`), each with its own tests
- `server/`: what a server is built from: a Nix flake (`flake.nix`), `home/`, `units/` and `setup.sh`. `server/drydock-core/` and `server/drydock-server/` link to the crates
- `toolchain/`: the Nix tree drydock puts on a machine for its account's tools: `flake.nix`, the profiles under `profiles/`, what two profiles share and the script a Mac runs each week to clean its Nix store under `shared/`, a server's weekly clean-up under `server/`, `machine/values.json` (what a machine is given) and `toolchain.sh`, which switches to it and removes old generations
- `docs/`: the reference manual, plain Markdown, built into a site by `dev/docs` with `book.toml` and `dev/docs.css` (see The docs)
- `dev/`: the repository's own checks and their tests, `dev/build-server.sh`, `dev/docs`, and what puts the docs online (see The docs)
- `install.sh`: installs the released Mac program, with its test in `dev/tests/install/run.sh`
- `.github/workflows/`: CI, and the release build (`release.yml`)

Each crate is its own Cargo project with its own `Cargo.lock`. There is no workspace, so run cargo from inside the crate's folder, or pass `--manifest-path`.

`crates/drydock/build.rs` builds the recipes, the `server/` tree and the `toolchain/` tree into the Mac program. drydock sends the server tree to a new server, which builds `drydock-server` from it, or downloads a release (see below). It sends the toolchain tree only when it applies a toolchain, so a change to a profile never gives a server a new program.

## Build

```sh
cargo build --release --manifest-path crates/drydock/Cargo.toml
cargo build --release --manifest-path crates/drydock-server/Cargo.toml
```

`drydock-core` is a library; it builds as part of the other two.

## The docs

`dev/docs serve` shows the site on your machine, and `dev/docs build` makes it in `site/`, which any static server can serve.

The manual is for somebody who uses drydock. A page says what they can do there, the command or key for it, what to know before the yes (what goes down, is deleted, costs money or becomes public), and what to do when it goes wrong, and no more. How drydock works inside, why, what older versions did and what it refuses go here or in the code. Ask first whether the plan or a message says it already.

**A page leads with the screen.** Numbered steps say where to go, which row the mark `>` has to be on, which key to press and what to choose, with a picture under the step it belongs to. Where a form explains itself, the words add only what the picture can't show. The command comes last, short, under "With the command". What only a command can do stays a command.

**The pictures are drawn by the program.** `crates/drydock/tests/screen/pictures.rs` opens each page with the keys a person presses, over records with example names, and `svg.rs` beside it writes what the screen draws to `docs/pictures/`. A test fails when a picture and the screen differ, when a picture is on no page or on two, and when one has no alt text. After a change of the screen, or for a new picture, write them from `crates/drydock`:

```sh
DRYDOCK_WRITE_DOCS=1 cargo test --locked --test screen pictures
```

Have few: one where seeing it helps, none for a plan, whose rows a test would make up. The empty rows and columns of a page are cut, so that a form can be read on a phone. Never edit a picture by hand.

A page goes where its topic is, not where the feature that brought it was built, and has a line in `docs/SUMMARY.md`, which is the site's hierarchy. Write plain Markdown that GitHub shows well: relative links between the pages, no mdBook-only syntax, and a link to a file outside `docs/` as its full `https://github.com/btimothy-har/drydock/blob/main/` address. Every page's title carries the version in `crates/drydock/Cargo.toml`: "drydock after 0.12.0, unreleased", or "drydock 0.12.0" when the build is given `--release`. `--at <path>` names the path the site is served under, which only the 404 page needs. Each toolchain profile has a page, `docs/toolchain/profiles/<name>.md`, whose tables headed `Package` name what the profile brings, by its name in nixpkgs. `dev/check-profile-docs.sh` holds them to the profiles. mdBook and lychee are pinned in `dev/docs-tools.json`, each at least 5 days old.

The owner's own site is an app on drydock, say `web` on `test1`, and `.github/workflows/deploy-docs.yml` delivers it: on a push to `main` that changes the docs, on a published release and by hand, once the repository variable `DEPLOY_DOCS` is `true`. `dev/docs-site` builds a folder for each release from its tag, `/latest/` and `/next/`, from the repository alone. `dev/deploy-docs` joins the tailnet, copies the site beside the old one, and has `dev/docs-server/apply.sh` switch to it on the server with one rename. The web server's unit and config in `dev/docs-server/` go along, so a newer nginx is a pull request (pinned by digest, at least 5 days old). The server, the account, its key, the port and the Tailscale secret are secrets of the environment `docs`, which only `main` and `v*` tags may use. The log is public, so `dev/deploy-docs` shows nothing that ssh, Tailscale or the server prints: keep that when you change it.

## The commands

`COMMANDS` in `crates/drydock/src/commands/describe.rs` describes every command once: its name, what it does, usage, flags, an example, its page in the manual and the function that runs it. Help, the usage in an error, the nearest command to a mistyped one, the flags a parser takes and what Tab completes (`completion.rs`, whose test needs bash and zsh) come from there, so a new command starts with an entry. Help starts nothing and needs no first start, 1Password or network; keep `--help` looked for before a command gets its words.

The flags and the commands in `docs/commands.md` are written from it too. A test fails when they differ; write the page with this, from `crates/drydock`:

```sh
DRYDOCK_WRITE_DOCS=1 cargo test --locked --test help
```

## Checks

CI runs the first three for each of `crates/drydock`, `crates/drydock-core` and `crates/drydock-server`. Run them from the crate's folder:

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

The tests of `crates/drydock` are many files and take minutes one after another, so CI runs them in groups side by side: `dev/test-groups crates/drydock 4` prints the groups. To run one file, use `cargo test --locked --test <name>`. Doctests run separately with `cargo test --locked --doc`.

CI also runs these scripts from the repository root:

```sh
dev/tests/scan/run.sh                          # tests for the scan below
dev/scan <base>                                # what a public repository must not hold
dev/tests/crate-age/run.sh
dev/tests/test-groups/run.sh
dev/tests/install/run.sh                      # install.sh against a fake release, no network
dev/tests/docs/run.sh                         # tests for the check below
dev/tests/docs-site/run.sh                    # the site of all versions, from a small repository
dev/tests/deploy-docs/run.sh                  # the deploy against an sshd and nginx in a container (needs podman)
dev/docs check                                # builds the docs site: dead links and anchors, pages outside the tree
dev/tests/check-flake-age/run.sh
dev/tests/check-pin-update/run.sh
dev/tests/update-flake-lock/run.sh
dev/tests/update-tailscale-pin/run.sh          # against stand-in gh and curl
dev/tests/check-tailscale-update/run.sh
dev/tests/propose-pins/run.sh                  # the merge job's report of the required checks
dev/tests/profile-docs/run.sh                  # tests for the check below (needs nix)
dev/check-profile-docs.sh                     # a toolchain profile and its page name different packages (needs nix)
dev/tests/move-parts/run.sh                   # the parts of move.sh hold every case once
dev/tests/toolchain/run.sh                    # toolchain.sh against stand-in nix, nix-store, uname and sudo
dev/tests/toolchain/store-clean-up.sh         # the weekly clean-up of a Mac's Nix store against stand-in Nix programs
dev/tests/toolchain/server-store-clean-up.sh  # the same for a server's
dev/check-crate-age.sh crates/<crate>/Cargo.lock
dev/check-flake-age.sh                        # a Nix input under 3 days old (1 for nixpkgs-agents), or server/ and toolchain/ locks that differ
shellcheck -x -P SCRIPTDIR <each script: install.sh, dev/docs, and those under dev/, recipe/, server/, toolchain/ and crates/drydock-server/tests/container/>
```

`dev/check-crate-age.sh` needs jq and network access to crates.io. `dev/check-flake-age.sh` needs jq. `dev/docs` needs jq, and network access the first time, to download mdBook and lychee. `.github/workflows/docs.yml` runs the docs' four lines on every push and pull request (the deploy against the runner's own systemd and podman, `--here`), and on `main` keeps the site as a download of the run.

`recipe/server/tests/lookup/run.sh` is not run by CI. It runs the real Vultr provider against a stand-in API in a container (podman or docker, with network), and shows what the mocked tests can't: a server that exists plans no change, and a server in each region joins its own network. Run it after a change of how `recipe/server/main.tf` looks the network up, or of the Vultr provider.

Four checks run on changes to what they cover:

- `.github/workflows/recipe.yml` runs `recipe/check.sh`, which validates and tests the OpenTofu recipes with mocked providers and checks the cloud-init template. It runs when `recipe/` changes. To run it yourself it needs `tofu`, `cloud-init` and `jq` on your `PATH`, and the public plugin registry.
- `.github/workflows/profile-docs.yml` runs `dev/tests/profile-docs/run.sh` and `dev/check-profile-docs.sh` when `toolchain/`, `docs/` or the check changes, and the daily lock updater starts it on its branch. It evaluates the flake and builds nothing.
- `.github/workflows/container.yml` builds the server tree with Nix and runs `crates/drydock-server/tests/container/run.sh` in a clean Ubuntu container (docker or podman, no network). Then `crates/drydock-server/tests/container/system.sh` updates Ubuntu's packages, moves Tailscale to another version and back, and looks at the tailnet after the daily upgrade, under a real systemd (podman, with network), and `move.sh` beside it moves `/data` between two ext4 disks with rootless containers running, cut off before every program the move starts. `compose.sh` beside them runs the compose file and unit of `docs/apps/run.md` under systemd, with the apps' podman-compose. It runs when `crates/`, `server/`, `recipe/server/pins.json` or `docs/apps/run.md` change. It takes 6 to 7 minutes, in jobs side by side: one builds the static program that the others take, one does what needs Nix, one runs `system.sh`, and four run a part of `move.sh` each (`--part`). The job `container` passes only when all the others did.
- `.github/workflows/toolchain.yml` runs `dev/tests/toolchain/values.sh` (needs nix, jq, git and network) and builds `toolchain@x86_64-linux` with base alone and with every profile. A job on a Mac builds `toolchain@aarch64-darwin` with every profile, so a pin that a Mac can't build isn't merged by the daily updater. On Linux, `dev/tests/toolchain/shell-file.sh` switches a home of its own twice and more, for the file of a person's own shell lines, and `dev/tests/toolchain/server-store.sh` switches a real `admin` account and runs the weekly clean-up under systemd; it changes the machine it runs on, so it refuses to run outside CI. It runs when `toolchain/`, `dev/tests/toolchain/` or `recipe/server/pins.json` change, and the daily lock updater starts it on its branch.

## Conventions

- **No real accounts in tests.** Tests run stand-in programs instead. On the Mac, every program drydock starts can be replaced through a `DRYDOCK_<PROGRAM>` variable (`DRYDOCK_OP`, `DRYDOCK_TOFU`, `DRYDOCK_SSH`, `DRYDOCK_CURL` and so on; the list is `Program::env_var` in `crates/drydock-core/src/process/program.rs`), and the tests point them at stand-ins (`crates/drydock/tests/common/`). On the server, `DRYDOCK_ROOT` moves the root every path sits under, so tests run in a temporary folder. `DRYDOCK_SERVICES_DRAIN_WAIT` sets, in whole seconds, how long the server waits for services to drain (30 if unset); `DRYDOCK_TAILSCALE_CHECK_WAIT` and `DRYDOCK_TAILSCALE_WORD_WAIT` set how long an updated Tailscale has to be back on the tailnet (180), and drydock to log in again (600). `DRYDOCK_MOVE_WAIT` sets how long a move of `/data` waits for a disk or a container (120), and for what still uses the old volume (20).
- **One place starts programs.** `crates/drydock-core/src/process.rs` is the only code that uses `std::process::Command`. A secret is a `Secret`, which can't be printed or put in an argument.
- **An app's secrets never reach the Mac.** They live in the app's 1Password Environment, which only the server reads, with the app's own service account token. The Mac program keeps that token in the vault and knows the secrets by name only: it never runs `op environment secret`. What the code takes for granted about `op` without having seen it on a real account is marked `ASSUMPTION`. What a person does for it is in `docs/secrets.md` and the pages under `docs/secrets/`; keep them, the app's page (`crates/drydock/src/screen/app_page.rs`) and the names 1password.com shows in step.
- **Exact versions, and nothing brand new.** Dependencies in `Cargo.toml` are exact (`=1.0.228`) and CI builds with `--locked`. A crate that `drydock-core` pins is asked for as `"1"` in the crates that build on it, so drydock-core's pin decides its version for all three. A crate released less than 5 days ago, or yanked, fails `dev/check-crate-age.sh`. The OpenTofu providers are exact in `versions.tf` and the lock beside it, which Dependabot updates with a 5-day cooldown; no check catches a provider under 5 days old that is bumped by hand. The Nix installer and the Tailscale package are listed with their release date in `recipe/server/pins.json`, and `recipe/check-pins.sh` fails a version under 5 days old. The Nix inputs in the flake locks follow a 3-day rule instead, except `nixpkgs-agents`, the faster channel the coding agents come from, which follows a 1-day rule: `dev/check-flake-age.sh` fails an input younger than its rule. What npm, pnpm, bun and uv install on a machine stays at 5 days, set in `toolchain/shared/runtime-tools.nix`.
- **The units in `docs/apps/run.md` are tested, and each line has a reason.** `compose.sh` and `system.sh` read them by the headings "A container" and "A compose file". An app's unit can't order itself after `drydock-secrets.service`, which belongs to another account, so it retries until its file is there. `KillMode=process` is there because a helper that podman starts as the account stops would hold the unit up for all of `TimeoutStopSec=`. podman reads the secrets file itself, because podman-compose expands `${HOME}`, takes quotes off and cuts at ` #`, and puts the values on podman's command line, which other accounts can read.
- **An older drydock must refuse a record it can't read whole.** Released versions ignore a field of a 1Password item that they don't know, and would then act on the rest: an app whose services they don't see loses those addresses with the next change. So a new form of a record leaves out something they require. A service is a section `app <app>-<service>` without `secrets`, which every release up to 0.10.0 needs in a section of that name, so it refuses the whole item. Check a new form by running the last release's own store code on it, write a record that doesn't use the form exactly as before, and have the plan that first writes it say that other Macs need `drydock update`.
- **Lints.** Each crate sets `clippy::all = "deny"`. CI uses the runner's stable Rust; `crates/drydock` needs 1.89 or newer.
- **Nothing personal or machine-specific.** The repository is public. `dev/scan` fails on an email, a path into a user's home folder, a key, an IP address, a tailnet name or a ticket reference, in files and in the messages and added lines of a pull request's commits. Use example names (`test1`, `web.example.com`) and reserved addresses. An allowed exception is a line in `dev/scan-allow`.
- **Commits and pull requests.** Sign your commits. Pull requests are squash merged, so the title becomes the commit subject on `main`: a short sentence that starts with a verb, such as "Grow the filesystem on the server after storage grow of an attached volume". GitHub adds the pull request's number.

## The daily move of the pins

`.github/workflows/update-flake-lock.yml`, "Update pins", runs every day and can also be started by hand. It moves the pinned Nix packages, and then the pinned Tailscale version, each on a branch and in a pull request of its own. A failure of one doesn't skip the other: Tailscale's jobs start once the Nix jobs are done with, however they ended. A pin that can't move fails the run, with a sentence saying why.

For each, the run first moves the files and checks the change with a read-only token. `.github/workflows/propose-pins.yml` then commits them to the branch and starts the checks that cover them there. Its `propose` job doesn't open the pull request: the run's summary links to the page that opens it. Its `merge` job does nothing unless the repository variable `UPDATE_FLAKE_LOCK_MERGE` is `true`, which turns on the merge of both kinds. Then it waits for those checks on the proposed commit. They are started by hand, and GitHub doesn't count such a run's checks for a ruleset, so the job reports each check `main`'s rules require as a commit status, linked to the job of that name it saw succeed; if one has no such job, it reports none. Then it opens the pull request and squash merges it, unless `main` moved in the meantime. It needs two settings as well: "Allow GitHub Actions to create and approve pull requests" (Settings › Actions › General › Workflow permissions), and a ruleset on `main` that lets the workflow's change in.

| | Branch | Checks |
|---|---|---|
| Nix packages | `automation/update-flake-lock` | CI, container, toolchain, profile docs |
| Tailscale | `automation/update-tailscale-pin` | CI, recipe, container, toolchain |

## Pinned Nix packages

`server/flake.lock` and `toolchain/flake.lock` pin the same revisions of nixpkgs and Home Manager. `toolchain/flake.lock` also pins `nixpkgs-agents`, the `nixos-unstable-small` channel the agents profile takes its coding agents from, so they know new models sooner. Every day the workflow above runs `dev/update-flake-lock.sh`, which moves both locks to the newest nixpkgs revision its channel has held for 3 days and the newest Home Manager commit at least 3 days old, and the toolchain lock's `nixpkgs-agents` to the newest revision its channel has held for 1 day. `dev/check-pin-update.sh` then fails the run unless only the two locks changed, and in them only `rev`, `narHash` and `lastModified`; each new revision is on its input's branch; each `narHash` is the hash nix computes for its revision; and the profiles of the newest published release that carries a toolchain still evaluate with the new pin on every system (skipped while no release carries one; a release evaluates with the new pins of only the inputs its own lock holds).

When drydock plans a toolchain, it takes the pin from `toolchain/flake.lock` on `main` (`crates/drydock/src/toolchain_pin.rs`), so a pin merged there reaches every machine at its next `drydock toolchain` or `drydock server update`, without a release. drydock refuses that lock when its inputs differ from the lock it carries, so a change of inputs reaches machines only with a release.

## The pinned Tailscale version

`dev/update-tailscale-pin.sh` moves `tailscale_package` in `recipe/server/pins.json` to the newest stable version that is at least 5 days old and is in Tailscale's apt repository for the Ubuntu release drydock's servers run (`VULTR_OS` in `crates/drydock/src/vendor.rs`), for amd64 and arm64. The apt index says what a server can install, the GitHub release when the version came out. It never moves to an older version. It fails when an answer can't be used, and when apt has a newer version that GitHub has no release of. `dev/check-tailscale-update.sh` then fails the run unless the only change is that pin's version, release date and source, and all of the above holds of the new version. A new Ubuntu release in `VULTR_OS` needs its codename in `dev/tailscale-pin-lib.sh`.

## How a server is updated

`drydock server update <name>` and `u` on the screen are one action, `Action::Update` (`crates/drydock/src/engine/update.rs`): drydock's own apply, Ubuntu's packages, Tailscale, the toolchain, and what differs from the recipe. `drydock toolchain <server>` and `p` on the server's page switch the toolchain only. `drydock server restart <name>` and `R` on the page are `Action::Restart`, with a yes of its own. Nothing else in drydock restarts a server, but Vultr may, for a change of the machine in place, so an update's plan says that before the yes.

Tailscale is the only way into a server, so the server updates its packages and Tailscale by itself, in a systemd unit (`crates/drydock-server/src/update.rs`), and puts the old Tailscale back unless drydock logs in again while the new one runs. Keep that when you change either side: `crates/drydock-server/tests/container/system.sh` cuts it off at each point.

The Tailscale version comes from `recipe/server/pins.json` on `main` when that pin is at least 5 days old, else from the file drydock carries (`crates/drydock/src/tailscale_pin.rs`). So a pin merged there reaches every server at its next `drydock server update`, without a release. The daily workflow moves it (see The pinned Tailscale version); a person can too, in a pull request.

## How a server's data moves to another volume

`drydock storage move <old> <new>` and `m` on the screen are one action, `VolumeAction::Move` (`crates/drydock/src/engine/move_volume.rs`). The server moves the data by itself, in a systemd unit (`crates/drydock-server/src/moving/`), and the Mac attaches the new volume before and takes the old one off after. A change of either side keeps this:

- One volume always holds everything, and it is the one that `data.mount` names. The rewrite of that unit is the switch: before it a move can give up and go back to the old volume, after it only go on.
- Nothing can write to the old volume from the last copy on: the apps' user managers are kept from starting, and the volume is mounted read-only where only root can enter. The two are compared by content before the switch.
- drydock starts and stops no container, only the apps' user managers.
- The server's record in 1Password names the volume at `/data` before a second one is attached, and names the new one once the old one is off. The other actions tell the two apart by it (`on_machine` in `crates/drydock/src/server_request.rs`). With two on a server, an update, a restart, a destroy, a grow and an app's actions first ask the server whether a move is under way.
- The old volume is taken off only when the server has just said that it may leave.
- Every step finds out what is done already, so the same command finishes a run cut anywhere. `crates/drydock-server/tests/container/move.sh` cuts the server's half before each program it starts, and `crates/drydock/tests/engine_volume_move_cut.rs` the Mac's half before each change it makes.
- drydock 0.8.0 reads every record that a move writes: a field it doesn't know it would ignore (see Conventions).

**Everything drydock changes at Vultr goes through OpenTofu, but for one call:** the detach of the old volume, `vultr_detach` in `crates/drydock/src/vendor.rs`, which says why. Add no second one.

## Release builds

A build from a clone has the server build its own program. A release build has the server download one, checked against a hash built into the Mac program. Releases are made by a tag, not by hand.

**What a tag does.** Pushing a tag `v<version>` starts `.github/workflows/release.yml`. The jobs, in order:

1. `check`: the tag must be a commit of `main` and equal the version in `crates/drydock/Cargo.toml`, or the run fails.
2. `server`: builds `drydock-server` as a static musl program, natively on an x86_64 and an aarch64 Linux runner, with `dev/build-server.sh`.
3. `mac`: takes the SHA-256 of the two server programs, builds `crates/drydock` for Apple silicon with them in `DRYDOCK_SERVER_SHA256_X86_64` and `DRYDOCK_SERVER_SHA256_AARCH64`, and runs the test that the program asks the server for those assets by those hashes.
4. `files`: the three programs and `SHA256SUMS`.
5. `attest`: signs build provenance for them.
6. `release`: makes a draft release holding those files. Nothing is public until the owner reads the draft and publishes it.

**Without a tag.** Starting the workflow by hand runs the same builds (`check` has nothing to test without a tag) and keeps the files as a downloadable artifact for a week. It publishes nothing.

**Build by hand.** The two variables must both be set or both unset: one alone fails the build (`crates/drydock/src/release_input.rs`), and an empty value counts as unset.

```sh
DRYDOCK_SERVER_SHA256_X86_64=<sha256> DRYDOCK_SERVER_SHA256_AARCH64=<sha256> \
  cargo build --release --manifest-path crates/drydock/Cargo.toml
```

The server downloads `https://github.com/btimothy-har/drydock/releases/download/v<version>/drydock-server-<cpu>-linux` and checks it against its hash.

`dev/build-server.sh <x86_64|aarch64> <folder>` builds the server program for one CPU; `dev/build-server.sh --asset <cpu>` prints its file name. It is the one place the server assets are named: `release.yml`, `container.yml` and the release test all call it.

**install.sh.** `install.sh` downloads the newest release's `drydock-aarch64-macos` and `SHA256SUMS`, checks the program against the sums, and installs it to `~/.local/bin/drydock`. On anything but a Mac with Apple silicon it stops and says to build from a clone. `dev/tests/install/run.sh` runs it against a fake release folder, with stand-ins for `curl` and `uname`.
