//! An app that stays on its server is given other addresses: what each change leaves at the
//! vendors, on the server and in the record, and what its plan says. Over the stand-in vault and a
//! small world that remembers the addresses it was given (`app_rig::switching`).

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::switching::{
    At, BOTH, CHANGES, ELSEWHERE, PRIVATE, PUBLIC, SHOP, WEB, switch, switch_web, web_at, web_is,
};
use app_rig::{Apps, add, app, only_reads, public_app, stop_from, story};
use drydock::engine::Action;
use drydock::engine::event::{Ending, Event};
use engine_rig::what_failed;
use serde_json::{Value, json};

// The app's entry in the last request of `kind`, which the server takes as the whole truth.
fn sent(apps: &Apps, kind: &str, name: &str) -> Value {
    serde_json::from_str::<Value>(&apps.sent(kind)).unwrap()["apps"][name].take()
}

fn rows(apps: &Apps, at: At) -> Vec<String> {
    let plan = apps.plan(&switch_web(at)).0.unwrap();
    (plan.steps.iter())
        .map(|s| format!("{:?} {} {}", s.account, s.verb, s.target))
        .collect()
}

#[test]
fn each_change_makes_what_goes_on_takes_down_what_goes_off_and_leaves_the_app_as_it_is() {
    for (change, from, to) in CHANGES {
        for shop in [false, true] {
            let case = format!("{change}, shop {shop}");
            let apps = web_is(from, shop);
            let outside = apps.outside_apps().0;

            let went = apps.add(&switch_web(to));

            assert_eq!(
                went.ending(),
                Ending::Done,
                "{case}: {}",
                what_failed(&went.events)
            );
            apps.is_settled(to, &case);
            assert_eq!(apps.outside_apps().0, outside, "{case}");
            let web = web_at(to);
            let want = json!({
                "login_key": web.login_key, "port": web.port, "private": web.private,
                "environment": web.environment, "environment_token": null,
            });
            for kind in ["plan", "apply"] {
                // A change of Cloudflare alone asks the server for nothing.
                if kind == "plan" || went.calls.contains(&"ssh apply".to_owned()) {
                    assert_eq!(sent(&apps, kind, "web"), want, "{case}: {kind}");
                    assert_eq!(!sent(&apps, kind, "shop").is_null(), shop, "{case}: {kind}");
                }
            }
            if shop {
                assert!(apps.hosts_up().contains(SHOP), "{case}");
                let held = apps.record().apps.remove(&app("shop"));
                assert_eq!(held, Some(public_app(SHOP, true)), "{case}");
                let stops = went.calls.iter().filter(|call| *call == "ssh stop").count();
                assert_eq!(stops, 0, "{case}: the connector serves shop");
            }
        }
    }
}

#[test]
fn a_change_to_what_the_app_has_already_changes_nothing() {
    for at in [PRIVATE, PUBLIC, BOTH] {
        let apps = web_is(at, true);

        let went = apps.add(&switch_web(at));

        assert_eq!(went.ending(), Ending::Done, "{at:?}");
        assert!(only_reads(&went.calls), "{at:?}: {:?}", went.calls);
        apps.is_settled(at, "the same");
    }
}

#[test]
fn the_last_tunnel_goes_after_the_connector_and_a_public_app_beside_it_keeps_both() {
    let connector = "Server remove tunnel: connector";
    let server = "Server change app: web";
    let record = "OnePassword record app: web";
    let wait = "Tailscale wait answer from private address: web";
    let down = "Cloudflare remove address: web.example.test (add 0, change 0, destroy 1)";
    let tunnel = "Cloudflare remove tunnel: orchard (add 0, change 0, destroy 2)";
    assert_eq!(
        rows(&web_is(BOTH, false), PRIVATE),
        [down, connector, tunnel, wait, record]
    );
    let changed = "Cloudflare change address: web.example.test (add 0, change 1, destroy 1)";
    assert_eq!(rows(&web_is(BOTH, true), PRIVATE), [changed, wait, record]);
    let moved =
        "Cloudflare change address: web.example.test, web.other.test (add 1, change 1, destroy 1)";
    assert_eq!(rows(&web_is(PUBLIC, false), ELSEWHERE), [moved, record]);
    let gone = "Tailscale remove private address: web (add 0, change 0, destroy 1)";
    assert_eq!(rows(&web_is(BOTH, true), PUBLIC), [gone, server, record]);
}

#[test]
fn the_plan_says_who_can_reach_the_app_then_and_what_stops_working() {
    let tailnet = support::settings().tailnet;
    let anyone = |host| {
        format!(
            "Anyone on the Internet can reach web at {host}: drydock puts no login in front of it."
        )
    };
    let devices =
        format!("The devices your tailnet's policy lets in can reach web at web.{tailnet}.");
    let cases = [
        (
            PRIVATE,
            PUBLIC,
            "Change the addresses of app web on orchard (port 18080, public web.example.test)",
            format!(
                "{} web.{tailnet} stops working.",
                anyone("web.example.test")
            ),
        ),
        (
            PUBLIC,
            PRIVATE,
            "Change the addresses of app web on orchard (port 18080, private web)",
            format!("{devices} web.example.test stops working."),
        ),
        (
            PUBLIC,
            ELSEWHERE,
            "Change the addresses of app web on orchard (port 18080, public web.other.test)",
            format!(
                "{} web.example.test stops working.",
                anyone("web.other.test")
            ),
        ),
        (
            PRIVATE,
            BOTH,
            "Change the addresses of app web on orchard (port 18080, private web, public web.example.test)",
            format!("{} {devices}", anyone("web.example.test")),
        ),
    ];
    for (from, to, title, said) in cases {
        let apps = web_is(from, false);

        let (plan, calls) = apps.plan(&switch_web(to));

        let plan = plan.unwrap();
        assert_eq!(plan.title, title);
        let last = plan.steps.last().unwrap();
        assert_eq!(last.footnote.as_deref(), Some(&*said), "{title}");
        assert!(only_reads(&calls), "{title}: {calls:?}");
    }
}

#[test]
fn a_switch_whose_private_name_does_not_answer_yet_has_left_the_old_address_and_waits_again() {
    let apps = web_is(PUBLIC, false);
    apps.service_says(
        &[drydock::engine::Service::NameUnresolved],
        std::time::Duration::ZERO,
    );

    let went = apps.add(&switch_web(PRIVATE));

    assert_eq!(went.ending(), Ending::Failed);
    apps.is_settled(PRIVATE, "the host is not approved yet");
    let again = apps.add(&switch_web(PRIVATE));
    assert_eq!(
        story(&again.events),
        "prepare, start 0, done 0, start 1, done 1, Done"
    );
}

// `web` was public, and its switch to private was cut once its host was down: its entry still
// names the host, so a plan over all apps would make it again.
#[test]
fn no_action_on_another_app_puts_a_host_back_that_a_cut_switch_took_down() {
    let public = add("new", Some(18099), None, Some("new.example.test"));
    let private = add("new", Some(18099), Some("new"), None);
    let cases = [
        ("a public add", public),
        ("a private add", private),
        ("a switch", switch("shop", (true, Some(SHOP)))),
        (
            "the same addresses again",
            switch("shop", (false, Some(SHOP))),
        ),
    ];
    for (case, action) in cases {
        // With `shop` the tunnel stays; without it the switch of `web` took it down too.
        for shop in [true, false] {
            if !shop && matches!(action, Action::SwitchApp { .. }) {
                continue;
            }
            let case = format!("{case}, shop {shop}");
            let apps = web_is(PUBLIC, shop);
            apps.world.set("server-fails", "");
            assert_eq!(apps.add(&switch_web(PRIVATE)).ending(), Ending::Failed);
            apps.world.unset("server-fails");

            let went = apps.add(&action);

            assert_eq!(
                went.ending(),
                Ending::Done,
                "{case}: {}",
                what_failed(&went.events)
            );
            assert!(!apps.hosts_up().contains(WEB), "{case}");
            let serves = !apps.hosts_up().is_empty();
            assert_eq!(apps.has_a_tunnel(), serves, "{case}: a tunnel for nobody");
            let note = went.plan.steps.last().unwrap().footnote.as_deref().unwrap();
            let said = "web.example.test of app web is down and stays so: if a change of web's addresses or its remove was cut off, run that again; to have the host, run the add of web again.";
            assert!(note.ends_with(said), "{case}: {note}");
            assert_eq!(
                apps.add(&switch_web(PRIVATE)).ending(),
                Ending::Done,
                "{case}"
            );
            assert!(!apps.hosts_up().contains(WEB), "{case}");
            assert_eq!(apps.web(), web_at(PRIVATE), "{case}");
        }
    }
}

// Wherever the switch is cut, the host is either as it was or has lost its record first. So another
// app's action never makes it answer again, and says so once it is down.
#[test]
fn a_host_that_a_switch_cut_anywhere_took_down_stays_down_through_an_add() {
    let new = add("new", Some(18099), Some("new"), None);
    for shop in [false, true] {
        for cut in ["creates", "deletes", "stop 0", "stop 1", "stop 2", "stop 3"] {
            let case = format!("{cut}, shop {shop}");
            let apps = web_is(PUBLIC, shop);
            let went = match cut.strip_prefix("stop ") {
                Some(ask) => apps.go(&switch_web(PRIVATE), &stop_from(ask.parse().unwrap())),
                None => {
                    apps.world.set("half-applied", cut);
                    let went = apps.add(&switch_web(PRIVATE));
                    apps.world.unset("half-applied");
                    went
                }
            };
            if went.ending() == Ending::Done {
                continue;
            }
            let answered = apps.answers(WEB);
            let named = apps.web().public.is_some();

            let added = apps.add(&new);

            assert_eq!(added.ending(), Ending::Done, "{case}");
            assert_eq!(apps.answers(WEB), answered, "{case}");
            let note = added.plan.steps.last().unwrap().footnote.as_deref();
            let told =
                note.is_some_and(|note| note.contains("web.example.test of app web is down"));
            assert_eq!(told, named && !answered, "{case}: {note:?}");
        }
    }
}

// `shop` was added with both addresses, its DNS record made and the tunnel's route not; then the
// switch of `web` was cut once its host was down. Once the record of `shop` goes too, all that
// OpenTofu still wants is the host of `web`.
#[test]
fn a_switch_with_nothing_left_to_apply_brings_no_other_host_back() {
    let add_shop = add("shop", Some(18098), Some("shop"), Some(SHOP));
    let to = [(true, None), (false, Some("shop.other.test"))];
    for (web_to, shop_to) in [PRIVATE, ELSEWHERE]
        .into_iter()
        .flat_map(|w| to.map(|s| (w, s)))
    {
        let case = format!("web to {web_to:?}, shop to {shop_to:?}");
        let apps = web_is(PUBLIC, false);
        for (half, action) in [("new", &add_shop), ("deletes", &switch_web(web_to))] {
            apps.world.set("half-applied", half);
            assert_eq!(apps.add(action).ending(), Ending::Failed, "{case}");
            apps.world.unset("half-applied");
        }
        let up = |apps: &Apps| apps.hosts_up().into_iter().collect::<Vec<_>>();
        assert_eq!(up(&apps), [SHOP], "{case}");

        let went = apps.add(&switch("shop", shop_to));

        assert_eq!(
            went.ending(),
            Ending::Done,
            "{case}: {}",
            what_failed(&went.events)
        );
        assert_eq!(up(&apps), Vec::from_iter(shop_to.1), "{case}");
        let done = (went.events.iter())
            .filter(|e| matches!(e, Event::StepDone { .. }))
            .count();
        assert_eq!(
            done,
            went.plan.steps.len(),
            "{case}: {}",
            story(&went.events)
        );
    }
}

#[test]
fn an_unfinished_public_add_holds_no_other_up_and_is_finished_by_its_own() {
    let apps = web_is(PRIVATE, false);
    let shop = add("shop", Some(18098), None, Some(SHOP));
    apps.world.set("half-applied", "deletes");
    assert_eq!(apps.add(&shop).ending(), Ending::Failed);
    apps.world.unset("half-applied");

    let new = apps.add(&add("new", Some(18099), None, Some("new.example.test")));
    let again = apps.add(&shop);

    assert_eq!(new.ending(), Ending::Done, "{}", what_failed(&new.events));
    assert_eq!(
        again.ending(),
        Ending::Done,
        "{}",
        what_failed(&again.events)
    );
    let up: Vec<String> = apps.hosts_up().into_iter().collect();
    assert_eq!(up, ["new.example.test", SHOP]);
}
