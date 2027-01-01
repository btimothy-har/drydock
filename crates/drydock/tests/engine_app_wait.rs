//! The wait of a private add for its Service to answer: what it tells, and how it ends. Over the
//! stand-in vault, `tofu`, `curl` and a stand-in `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use std::cell::Cell;
use std::time::Duration;

use app_rig::{Apps, Entry, SERVICE_TALLY, notes, stop_from, story, tally};
use drydock::engine::Service::{Answers, NameUnresolved, NotAnswering};
use drydock::engine::event::Ending;
use engine_rig::what_failed;

const HOST: &str = "tally.example-tailnet.ts.net";
const HOUR: Duration = Duration::from_secs(3600);

#[test]
fn the_wait_tells_what_it_sees_as_it_changes_and_ends_when_the_name_answers() {
    let apps = Apps::new();
    apps.finds(&[(SERVICE_TALLY, "create")]);
    apps.service_says(
        &[NameUnresolved, NameUnresolved, NotAnswering, Answers],
        HOUR,
    );

    let went = apps.add(&tally());

    assert_eq!(went.ending(), Ending::Done);
    // The first note counts the server's steps; the wait's follow it.
    assert_eq!(
        notes(&went.events)[1..3],
        [
            "private address tally: the name does not resolve yet (usually its host is not approved)",
            "private address tally: approved, not answering (port 443)"
        ]
    );
    assert_eq!(apps.service_hosts(), [HOST; 4]);
}

#[test]
fn a_wait_that_ends_or_is_stopped_fails_saying_what_to_do_and_leaves_the_entry() {
    let unresolved = format!(
        r#"the name {HOST} does not resolve yet: usually its host is not approved: unless the tailnet's policy approves it automatically, approve orchard as the host of the Tailscale Service "tally" in Tailscale's console, then run the same command again"#
    );
    let silent = format!(
        "{HOST} resolves but port 443 does not answer: usually the policy has no grant from this Mac to the apps' tag: check the grant line of your policy, then run the same command again"
    );
    let stopped = "stopped while waiting for private address tally: run the same command again to wait for it again";
    // (case, what the name does, the window, the ask a stop is heard from, the looks at the name,
    // the stops asked, how it ends, the words)
    let rows = [
        (
            "an unresolved name",
            NameUnresolved,
            Duration::ZERO,
            usize::MAX,
            1,
            4,
            Ending::Failed,
            unresolved,
        ),
        (
            "a name that does not answer",
            NotAnswering,
            Duration::ZERO,
            usize::MAX,
            1,
            4,
            Ending::Failed,
            silent,
        ),
        (
            "a stop heard while it waits",
            NameUnresolved,
            HOUR,
            5,
            2,
            6,
            Ending::Stopped,
            stopped.to_owned(),
        ),
    ];
    for (case, says, window, stop, looks, asks, ending, failure) in rows {
        let apps = Apps::new();
        apps.finds(&[(SERVICE_TALLY, "create")]);
        apps.service_says(&[says, says][..looks], window);

        let (from, asked) = (stop_from(stop), Cell::new(0));

        let went = apps.go(&tally(), &|| {
            asked.set(asked.get() + 1);
            from()
        });

        assert_eq!(went.ending(), ending, "{case}");
        assert_eq!(
            story(&went.events),
            format!(
                "prepare, start 0, done 0, start 1, done 1, start 2, done 2, start 3, failed 3, start 4, done 4, {ending:?}"
            ),
            "{case}"
        );
        assert_eq!(what_failed(&went.events), failure, "{case}");
        assert_eq!(apps.leaves().entry, Entry::Key, "{case}");
        assert_eq!(apps.service_hosts().len(), looks, "{case}");
        assert_eq!(asked.get(), asks, "{case}");

        let rerun = apps.plan(&tally()).0.unwrap();
        let again = apps.add(&tally());

        let rerun: Vec<_> = rerun.steps.iter().map(|row| row.target.as_str()).collect();
        assert_eq!(
            rerun,
            ["answer from private address: tally", "app: tally"],
            "{case}"
        );
        assert_eq!(again.ending(), Ending::Done, "{case}");
        assert_eq!(apps.world.applies(), 1, "{case}");
    }
}

#[test]
fn a_wait_that_ends_with_the_server_not_answering_says_so_and_does_not_blame_the_policy() {
    let apps = Apps::new();
    apps.finds(&[(SERVICE_TALLY, "create")]);
    apps.service_says(&[NameUnresolved], Duration::ZERO);
    apps.ssh_goes_offline_after_the_apply();

    let went = apps.add(&tally());

    assert_eq!(went.ending(), Ending::Failed);
    assert_eq!(
        what_failed(&went.events),
        "no response from orchard\nCheck that it is online, then run again"
    );
}

#[test]
fn the_wait_looks_with_one_https_request_to_the_name_and_ends_when_it_completes() {
    // The window the wait has, and the seconds curl is given: what is left of it, at most thirty.
    for (window, seconds) in [(HOUR, "30"), (Duration::ZERO, "1")] {
        let apps = Apps::new();
        apps.finds(&[(SERVICE_TALLY, "create")]);
        apps.service_by_curl(0, window);

        let went = apps.add(&tally());

        assert_eq!(went.ending(), Ending::Done, "{window:?}");
        assert_eq!(
            apps.curl_looks(),
            format!(
                "--disable --silent --output /dev/null --noproxy * --max-time {seconds} https://{HOST}/\n"
            ),
            "{window:?}"
        );
    }
}

#[test]
fn a_look_that_curl_cannot_finish_fails_the_wait_with_the_words_of_what_it_found() {
    let unresolved = format!(
        r#"the name {HOST} does not resolve yet: usually its host is not approved: unless the tailnet's policy approves it automatically, approve orchard as the host of the Tailscale Service "tally" in Tailscale's console, then run the same command again"#
    );
    let silent = format!(
        "{HOST} resolves but port 443 does not answer: usually the policy has no grant from this Mac to the apps' tag: check the grant line of your policy, then run the same command again"
    );
    // (curl's exit status, the words): 6 could not resolve the host; 7 could not connect, 28 ran
    // out of time and 35 had no handshake.
    for (exit, failure) in [(6, &unresolved), (7, &silent), (28, &silent), (35, &silent)] {
        let apps = Apps::new();
        apps.finds(&[(SERVICE_TALLY, "create")]);
        apps.service_by_curl(exit, Duration::ZERO);

        let went = apps.add(&tally());

        assert_eq!(went.ending(), Ending::Failed, "exit {exit}");
        assert_eq!(what_failed(&went.events), *failure, "exit {exit}");
    }
}

#[test]
fn each_look_is_given_the_seconds_left_of_the_window_rounded_up() {
    let apps = Apps::new();
    apps.finds(&[(SERVICE_TALLY, "create")]);
    apps.service_by_curl(7, Duration::from_millis(1200));

    let went = apps.add(&tally());

    assert_eq!(went.ending(), Ending::Failed);
    let given: Vec<u64> = apps
        .curl_looks()
        .lines()
        .map(|look| {
            let mut words = look
                .split_whitespace()
                .skip_while(|word| *word != "--max-time");
            words.nth(1).unwrap().parse().unwrap()
        })
        .collect();
    assert!(given.windows(2).all(|pair| pair[0] >= pair[1]), "{given:?}");
    assert_eq!((given.first(), given.last()), (Some(&2), Some(&1)));
}

#[test]
fn a_curl_that_cannot_run_fails_the_wait_in_the_words_of_the_runner() {
    let apps = Apps::new();
    apps.finds(&[(SERVICE_TALLY, "create")]);
    apps.service_by_curl(7, HOUR);
    apps.world.set("https-vanishes", "");

    let went = apps.add(&tally());

    assert_eq!(went.ending(), Ending::Failed);
    let failure = what_failed(&went.events);
    assert!(failure.contains("curl"), "{failure}");
    assert!(!failure.contains("443"), "{failure}");
}
