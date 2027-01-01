//! An app's secrets: its 1Password Environment, the kept token that reads it, and `drydock app
//! secrets`, which gives the server the token and has it read again. The apps are `orchard`'s.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{
    Apps, Entry, KEY_TITLE, add, app, held_app, notes, only_reads, purge_rows, record_row,
    remove_app, remove_tally, row, stop_from, tally,
};
use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Step, Verb};
use drydock::engine::{Action, EnvironmentChoice};
use drydock::op::server::KeptToken;
use drydock_core::error::Error;
use drydock_core::process::Secret;
use drydock_core::types::{EnvironmentId, ServerName};
use engine_rig::destroy::destroy_orchard;
use engine_rig::{orchard_name, what_failed};
use serde_json::{Value, json};

const TOKEN: &str = "ops_made-up-token-1";
const NEXT_TOKEN: &str = "ops_made-up-token-2";
const TOKEN_TITLE: &str = "service account orchard tally";
const LEFT_BY_A_PURGE: &str = "Kept: the 1Password Environment of tally and its 1Password service account. If nothing else uses them, delete the service account on 1password.com, then the Environment in 1Password";
const LEFT_BY_A_DESTROY: &str = "Kept in 1Password for tally: the Environments, the service accounts and the tokens drydock keeps of them, so that a server orchard made again can have the secrets back. If it does not come back, delete the service accounts on 1password.com, then the Environments and the items \"service account orchard <app>\" in vault drydock";
const PAGE: &str =
    "run drydock, press Enter on the app's row of the Cloud tab, and set its secrets up there";

fn secrets() -> Action {
    Action::Secrets {
        server: orchard_name(),
        app: app("tally"),
    }
}

fn choose(apps: &Apps, choice: &EnvironmentChoice) -> Result<EnvironmentId, Error> {
    apps.engine()
        .choose_environment(&orchard_name(), &app("tally"), choice)
}

fn existing(id: &str) -> EnvironmentChoice {
    EnvironmentChoice::Existing(EnvironmentId::try_from(id.to_owned()).unwrap())
}

fn keep(apps: &Apps, name: &str, token: &str) -> Result<(), Error> {
    let token = Secret::token(token.to_owned()).unwrap();
    apps.engine().keep_token(&orchard_name(), &app(name), token)
}

/// `tally` on the server, with the Environment `envtally` and its kept token.
fn with_a_token() -> Apps {
    let apps = Apps::added();
    choose(&apps, &existing("envtally")).unwrap();
    keep(&apps, "tally", TOKEN).unwrap();
    apps
}

fn environment_of(apps: &Apps) -> Option<String> {
    Some(apps.entry()?.environment?.to_string())
}

fn environments(apps: &Apps) -> Vec<String> {
    let kept = apps.world.recorded("environments");
    kept.lines().map(str::to_owned).collect()
}

fn sent_app(apps: &Apps, kind: &str, name: &str) -> Value {
    serde_json::from_str::<Value>(&apps.sent(kind)).unwrap()["apps"][name].take()
}

#[test]
fn the_environment_of_its_own_is_made_once_and_recorded_whatever_the_first_answer_was() {
    let cases = [
        ("an answer", None),
        ("a lost answer", Some("")),
        ("an answer not understood", Some(r#"{"uuid":"envnew"}"#)),
    ];
    for (case, says) in cases {
        let apps = Apps::added();
        if let Some(says) = says {
            apps.world.set("env-create-says", says);
            choose(&apps, &EnvironmentChoice::Own).unwrap_err();
            assert_eq!(environment_of(&apps), None);
            apps.world.unset("env-create-says");
        }

        let id = choose(&apps, &EnvironmentChoice::Own).unwrap();
        let again = choose(&apps, &EnvironmentChoice::Own).unwrap();

        assert_eq!(environments(&apps), [format!("{id} drydock orchard tally")]);
        assert_eq!(again, id, "{case}");
        assert_eq!(environment_of(&apps), Some(id.to_string()), "{case}");
    }
}

#[test]
fn two_environments_of_the_name_are_refused_with_their_ids_and_nothing_is_recorded() {
    let apps = Apps::added();
    let held = "one drydock orchard tally\nother shop\ntwo drydock orchard tally\n";
    apps.world.set("environments", held);

    let refused = choose(&apps, &EnvironmentChoice::Own).unwrap_err();

    assert!(refused.message.contains("(one, two)"), "{refused:?}");
    assert_eq!(environment_of(&apps), None);
    assert_eq!(apps.world.recorded("environments"), held);
}

#[test]
fn no_environment_is_made_when_the_list_of_them_is_not_understood() {
    for says in [
        "Your Environments:",
        r#"{"environments":[]}"#,
        r#"[{"title":"x"}]"#,
    ] {
        let apps = Apps::added();
        apps.world.set("env-list-says", says);

        choose(&apps, &EnvironmentChoice::Own).unwrap_err();

        assert!(environments(&apps).is_empty(), "{says}");
        assert_eq!(environment_of(&apps), None, "{says}");
    }
}

#[test]
fn an_environment_the_person_has_is_taken_by_its_id_and_none_is_made() {
    let apps = Apps::added();

    choose(&apps, &existing("envshop")).unwrap();

    assert_eq!(environment_of(&apps), Some("envshop".to_owned()));
    assert!(environments(&apps).is_empty());
}

#[test]
fn the_server_is_given_the_token_and_reads_and_the_names_are_told() {
    let apps = with_a_token();
    apps.world.set("secret-names", "API_KEY\nDATABASE_URL\n");

    let went = apps.add(&secrets());

    assert_eq!(went.ending(), Ending::Done, "{}", what_failed(&went.events));
    assert_eq!(
        went.plan.steps,
        [
            row(Account::Server, Verb::Change, "app: tally", None),
            row(Account::Server, Verb::Write, "secrets: tally", None),
        ]
    );
    let sent = sent_app(&apps, "apply", "tally");
    assert_eq!(sent["environment"], "envtally");
    assert_eq!(sent["environment_token"], TOKEN);
    assert_eq!(
        notes(&went.events).last().unwrap(),
        "tally now has 2 secrets: API_KEY, DATABASE_URL. Restart tally if it is running: until then it keeps the old values"
    );
}

#[test]
fn a_read_that_loads_no_secret_also_says_that_a_running_app_keeps_the_old_values() {
    let apps = with_a_token();

    let went = apps.add(&secrets());

    assert_eq!(
        notes(&went.events).last().unwrap(),
        "tally now has no secrets. Restart tally if it is running: until then it keeps the old values"
    );
}

#[test]
fn a_server_that_holds_the_token_only_reads_again() {
    let apps = with_a_token();
    apps.add(&secrets());

    let went = apps.add(&secrets());

    assert_eq!(went.ending(), Ending::Done);
    assert_eq!(
        went.plan.steps,
        [row(Account::Server, Verb::Write, "secrets: tally", None)]
    );
    assert!(!went.calls.contains(&"ssh apply".to_owned()));
    assert!(went.calls.contains(&"ssh refresh".to_owned()));
}

#[test]
fn a_new_token_takes_the_place_of_the_kept_one_and_of_the_servers() {
    let apps = with_a_token();
    apps.add(&secrets());

    keep(&apps, "tally", NEXT_TOKEN).unwrap();
    let went = apps.add(&secrets());

    assert_eq!(went.ending(), Ending::Done);
    let titles = apps.world.vault_titles();
    assert_eq!(titles.iter().filter(|t| *t == TOKEN_TITLE).count(), 1);
    assert_eq!(apps.world.recorded("server-token"), NEXT_TOKEN);
}

#[test]
fn the_token_of_an_app_of_the_same_name_on_another_server_is_never_sent() {
    let apps = with_a_token();
    let other = KeptToken {
        environment: EnvironmentId::try_from("envtally".to_owned()).unwrap(),
        token: Secret::token(NEXT_TOKEN.to_owned()).unwrap(),
    };
    let harbor = ServerName::try_from("harbor".to_owned()).unwrap();
    let op = apps.world.op_client();
    op.keep_token(&harbor, &app("tally"), &other).unwrap();

    let went = apps.go(&secrets(), &|| false);

    assert_eq!(went.ending(), Ending::Done);
    let sent = sent_app(&apps, "apply", "tally");
    assert_eq!(sent["environment_token"], TOKEN);
}

#[test]
fn a_token_that_another_app_has_is_kept_and_sent_for_both() {
    let apps = with_a_token();
    assert_eq!(
        apps.add(&add("lantern", Some(18090), Some("lantern"), None))
            .ending(),
        Ending::Done
    );
    let id = existing("envlantern");
    let engine = apps.engine();
    engine
        .choose_environment(&orchard_name(), &app("lantern"), &id)
        .unwrap();

    keep(&apps, "lantern", TOKEN).unwrap();
    apps.world.set("server-token", "");
    apps.add(&secrets());

    for name in ["tally", "lantern"] {
        let sent = sent_app(&apps, "apply", name);
        assert_eq!(sent["environment_token"], TOKEN, "{name}");
    }
}

#[test]
fn what_is_missing_fails_the_command_with_where_to_set_it_up_and_changes_nothing() {
    let no_token = format!("tally needs a token for its 1Password Environment: {PAGE}");
    let unfinished =
        "tally is not finished on orchard: run the same drydock app add again, then this";
    type Setup = fn() -> Apps;
    let cases: [(&str, Setup, &str); 5] = [
        (
            "no Environment",
            Apps::added,
            &format!("tally has no 1Password Environment: {PAGE}"),
        ),
        (
            "no token",
            || {
                let apps = Apps::added();
                choose(&apps, &existing("envtally")).unwrap();
                apps
            },
            &no_token,
        ),
        (
            "a token of another Environment",
            || {
                let apps = with_a_token();
                choose(&apps, &existing("envother")).unwrap();
                apps
            },
            &no_token,
        ),
        (
            "an add cut before its key",
            || {
                Apps::holding(|record| {
                    let entry = held_app(18080, Some("tally"), false);
                    record.apps.insert(app("tally"), entry);
                })
            },
            unfinished,
        ),
        ("no such app", Apps::new, "tally is not on orchard"),
    ];
    for (case, setup, message) in cases {
        let apps = setup();

        let (plan, calls) = apps.plan(&secrets());

        assert_eq!(plan.unwrap_err().message, message, "{case}");
        assert!(only_reads(&calls), "{case}: {calls:?}");
    }
}

#[test]
fn a_token_is_not_kept_for_an_app_without_an_environment() {
    let apps = Apps::added();

    let refused = keep(&apps, "tally", TOKEN).unwrap_err();

    assert!(
        refused
            .message
            .starts_with("tally has no 1Password Environment"),
        "{refused:?}"
    );
    assert!(!apps.world.vault_titles().contains(&TOKEN_TITLE.to_owned()));
}

// The whole way, as the page takes it: each part is run whether the one before was cut or not.
fn set_up(apps: &Apps) -> Result<Ending, Error> {
    choose(apps, &EnvironmentChoice::Own)?;
    keep(apps, "tally", TOKEN)?;
    let engine = apps.engine();
    let plan = engine.plan(&secrets())?;
    engine.run(&secrets(), &plan, &mut |_| (), &|| false)
}

#[test]
fn a_stop_at_any_write_and_the_same_again_end_in_the_same_place() {
    let lost = "0\nboom\n";
    let cases = [
        ("the Environment's answer is lost", "env-create-says", ""),
        ("the record is not written", "fail-op-edit", lost),
        ("the kept token's answer is lost", "fail-op-create", lost),
        ("the server fails at a step", "server-fails", "app-token"),
        ("the read fails", "refresh-exit", "75"),
    ];
    for (case, knob, text) in cases {
        let apps = Apps::added();
        apps.world.set(knob, text);
        let cut = set_up(&apps);
        assert!(!matches!(cut, Ok(Ending::Done)), "{case}");
        apps.world.unset(knob);

        assert_eq!(set_up(&apps).unwrap(), Ending::Done, "{case}");

        let made = environments(&apps);
        assert_eq!(made.len(), 1, "{case}: {made:?}");
        let id = made[0].split(' ').next().unwrap().to_owned();
        assert_eq!(environment_of(&apps), Some(id), "{case}");
        let titles = apps.world.vault_titles();
        let kept = titles.iter().filter(|t| *t == TOKEN_TITLE).count();
        assert_eq!(kept, 1, "{case}");
        assert_eq!(apps.world.recorded("server-token"), TOKEN, "{case}");
    }
}

#[test]
fn what_the_server_says_of_a_read_is_told_a_failed_one_as_the_failure() {
    let refused = "1Password did not give the secrets (op exit 1): the token was refused";
    let left_out = "left out, for a value of several lines: PEM";
    let cases = [
        ("75", refused, Ending::Failed),
        ("74", refused, Ending::Failed),
        ("0", left_out, Ending::Done),
    ];
    for (exit, said, ending) in cases {
        let apps = with_a_token();
        apps.world.set("refresh-exit", exit);
        apps.world
            .set("refresh-says", &format!("drydock-secrets: tally: {said}\n"));

        let went = apps.add(&secrets());

        assert_eq!(went.ending(), ending, "{exit}");
        let told = match ending {
            Ending::Failed => what_failed(&went.events),
            _ => notes(&went.events).join("\n"),
        };
        assert!(told.contains(&format!("tally: {said}")), "{exit}: {told}");
    }
}

#[test]
fn an_app_with_secrets_is_added_again_and_keeps_its_environment() {
    let apps = with_a_token();

    let went = apps.add(&tally());

    assert_eq!(went.ending(), Ending::Done, "{}", what_failed(&went.events));
    assert_eq!(environment_of(&apps), Some("envtally".to_owned()));
}

#[test]
fn an_add_cut_before_its_key_keeps_the_environment_the_app_was_given_since() {
    let apps = Apps::holding(|record| {
        let entry = held_app(18080, Some("tally"), false);
        record.apps.insert(app("tally"), entry);
    });
    choose(&apps, &existing("envtally")).unwrap();

    assert_eq!(apps.add(&tally()).ending(), Ending::Done);

    assert_eq!(apps.leaves().entry, Entry::Key);
    assert_eq!(environment_of(&apps), Some("envtally".to_owned()));
}

#[test]
fn another_apps_add_or_remove_sends_the_kept_token_only_to_a_server_that_lacks_it() {
    let actions = [
        ("add", add("lantern", Some(18090), Some("lantern"), None)),
        ("remove", remove_app("sibling", false)),
    ];
    for (case, action) in actions {
        for held in [false, true] {
            let apps = with_a_token();
            apps.add(&add("sibling", Some(18091), Some("sibling"), None));
            let lacks = r#",{"step":"app-token","app":"tally","did":"created"}"#;
            apps.server_says(&format!(
                r#"{{"version":1,"steps":[{{"step":"user","app":"sibling","did":"changed"}}{}],"notes":[],"failed":null}}"#,
                if held { "" } else { lacks }
            ));

            let went = apps.add(&action);

            assert_eq!(went.ending(), Ending::Done, "{case}, held: {held}");
            let sent = sent_app(&apps, "apply", "tally");
            assert_eq!(sent["environment"], "envtally", "{case}, held: {held}");
            let token = if held { Value::Null } else { json!(TOKEN) };
            assert_eq!(sent["environment_token"], token, "{case}, held: {held}");
        }
    }
}

#[test]
fn a_token_kept_for_another_environment_is_not_sent() {
    let apps = with_a_token();
    choose(&apps, &existing("envother")).unwrap();

    let went = apps.add(&tally());

    assert_eq!(went.ending(), Ending::Done, "{}", what_failed(&went.events));
    let sent = sent_app(&apps, "apply", "tally");
    assert_eq!(sent["environment"], "envother");
    assert_eq!(sent["environment_token"], Value::Null);
}

#[test]
fn the_mount_of_a_volume_sends_the_kept_token_to_a_server_that_lacks_it() {
    let apps = Apps::on_machine(
        |record| {
            let mut entry = held_app(18080, Some("tally"), true);
            entry.environment = Some(EnvironmentId::try_from("envtally".to_owned()).unwrap());
            record.apps.insert(app("tally"), entry);
        },
        Some("inst-orchard"),
    )
    .with_a_volume(Some("inst-orchard"));
    keep(&apps, "tally", TOKEN).unwrap();
    apps.server_says(
        r#"{"version":1,"steps":[{"step":"app-token","app":"tally","did":"created"},{"step":"storage-mount","app":null,"did":"created"}],"notes":[],"failed":null}"#,
    );

    let mut said = Vec::new();
    let engine = apps.engine();
    engine
        .mount_volume(&orchard_name(), "inst-orchard", &mut said)
        .unwrap();

    let sent = sent_app(&apps, "apply", "tally");
    assert_eq!(sent["environment_token"], TOKEN);
}

#[test]
fn an_app_of_a_server_made_again_takes_the_environment_of_its_kept_token() {
    let apps = ready_to_destroy(with_a_token());
    assert_eq!(apps.add(&destroy_orchard()).ending(), Ending::Done);
    apps.make_the_server_again();
    assert_eq!(apps.add(&tally()).ending(), Ending::Done);

    let went = apps.add(&secrets());

    assert_eq!(went.ending(), Ending::Done, "{}", what_failed(&went.events));
    let record = row(
        Account::OnePassword,
        Verb::Record,
        "environment: tally",
        None,
    );
    assert_eq!(went.plan.steps[0], record);
    assert_eq!(environment_of(&apps), Some("envtally".to_owned()));
    assert_eq!(apps.world.recorded("server-token"), TOKEN);
}

#[test]
fn a_token_is_in_no_plan_event_or_argument_and_no_secret_is_asked_for_on_the_mac() {
    let apps = with_a_token();

    let went = apps.add(&secrets());

    assert_eq!(went.ending(), Ending::Done);
    let told = format!("{:?}{:?}", went.plan, went.events);
    let arguments = apps.every_argument();
    assert!(!told.contains(TOKEN), "{told}");
    assert!(!arguments.contains(TOKEN), "{arguments}");
    assert!(!arguments.contains("environment secret"), "{arguments}");
}

fn token_row() -> Step {
    let target = "service account token: tally";
    Step {
        footnote: Some(LEFT_BY_A_PURGE.to_owned()),
        ..row(Account::OnePassword, Verb::Remove, target, None)
    }
}

#[test]
fn a_purge_deletes_the_kept_token_and_says_that_the_environment_and_the_account_stay() {
    let apps = with_a_token();
    let held = "envtally drydock orchard tally\n";
    apps.world.set("environments", held);

    let went = apps.add(&remove_tally(true));

    assert_eq!(went.ending(), Ending::Done, "{}", what_failed(&went.events));
    let user = row(Account::Server, Verb::Remove, "app: tally", None);
    let [purge, key] = purge_rows();
    assert_eq!(
        went.plan.steps,
        [user, purge, key, token_row(), record_row()]
    );
    let titles = apps.world.vault_titles();
    assert!(!titles.contains(&TOKEN_TITLE.to_owned()), "{titles:?}");
    assert!(!titles.contains(&KEY_TITLE.to_owned()), "{titles:?}");
    assert_eq!(apps.world.recorded("environments"), held);
}

#[test]
fn a_purge_of_an_app_with_an_environment_and_no_token_says_what_stays_and_deletes_no_token() {
    let apps = Apps::added();
    choose(&apps, &existing("envtally")).unwrap();

    let plan = apps.plan(&remove_tally(true)).0.unwrap();

    let user = row(Account::Server, Verb::Remove, "app: tally", None);
    let [purge, mut key] = purge_rows();
    key.footnote = Some(LEFT_BY_A_PURGE.to_owned());
    assert_eq!(plan.steps, [user, purge, key, record_row()]);
}

#[test]
fn a_purge_stopped_before_an_item_goes_is_finished_by_the_same_again() {
    let [_, key] = purge_rows();
    // The stop is asked before the server's row, the purge, the key item and the token.
    let cases = [
        ("before the key item", 2, vec![key, token_row()]),
        ("before the token", 3, vec![token_row()]),
    ];
    for (case, ask, left) in cases {
        let apps = with_a_token();
        let cut = apps.go(&remove_tally(true), &stop_from(ask));
        assert_eq!(cut.ending(), Ending::Stopped, "{case}");

        let went = apps.add(&remove_tally(true));

        assert_eq!(went.plan.steps, left, "{case}");
        assert_eq!(went.ending(), Ending::Done, "{case}");
        let titles = apps.world.vault_titles();
        let of_the_app = [KEY_TITLE, TOKEN_TITLE].map(str::to_owned);
        assert!(!titles.iter().any(|t| of_the_app.contains(t)), "{titles:?}");
    }
}

#[test]
fn a_plain_remove_keeps_the_token() {
    let apps = with_a_token();

    apps.add(&remove_tally(false));

    assert!(apps.world.vault_titles().contains(&TOKEN_TITLE.to_owned()));
}

fn ready_to_destroy(mut apps: Apps) -> Apps {
    apps.world = apps.world.ready_to_destroy();
    apps
}

#[test]
fn a_destroy_keeps_the_tokens_and_the_environments_and_says_so_in_its_plan_and_at_its_end() {
    let apps = ready_to_destroy(with_a_token());
    let held = "envtally drydock orchard tally\n";
    apps.world.set("environments", held);

    let went = apps.add(&destroy_orchard());

    assert_eq!(went.ending(), Ending::Done, "{}", what_failed(&went.events));
    let last = went.plan.steps.last().unwrap();
    assert_eq!(last.target, "server: orchard");
    assert_eq!(last.footnote.as_deref(), Some(LEFT_BY_A_DESTROY));
    let notes = notes(&went.events);
    assert!(notes.contains(&LEFT_BY_A_DESTROY.to_owned()), "{notes:?}");
    assert_eq!(apps.world.vault_titles(), [TOKEN_TITLE, "settings"]);
    assert_eq!(apps.world.recorded("environments"), held);
}

#[test]
fn a_destroy_of_a_server_whose_apps_have_no_secrets_says_nothing_of_them() {
    let apps = ready_to_destroy(Apps::added());

    let went = apps.add(&destroy_orchard());

    assert_eq!(went.ending(), Ending::Done, "{}", what_failed(&went.events));
    let told = format!("{:?}{:?}", went.plan, went.events);
    assert!(!told.contains("service account"), "{told}");
}
