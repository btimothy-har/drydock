//! What an app's addresses ask of OpenTofu: the apps rendered into its environment. A stand-in
//! `tofu` answers what the test scripted; no real `tofu` is started.

mod common;
mod tofu_rig;

use std::fs;

use drydock::tofu::Mode;
use tofu_rig::{LANTERN, TALLY, credential, public, world};

#[test]
fn the_apps_wanted_reach_tofu_as_json_in_its_environment_and_the_app_tag_as_a_variable() {
    let busy = format!(
        "{},{},{}",
        public("www", 18012, "www.shop.example.test"),
        public("shop", 18011, "shop.example.test"),
        public("blog", 18013, "blog.example.test")
    );
    let rows = [
        (
            "one private app",
            TALLY.to_owned(),
            vec!["example.test"],
            r#"{"tally":{"port":18001,"private":"tally","public":null,"zone":null}}"#,
        ),
        (
            "a public and a private app, in name order",
            format!("{TALLY},{LANTERN}"),
            vec!["example.test"],
            r#"{"lantern":{"port":18002,"private":null,"public":"lantern.example.test","zone":"example.test"},"tally":{"port":18001,"private":"tally","public":null,"zone":null}}"#,
        ),
        (
            "an apex host is its own zone",
            public("apex", 18002, "example.test"),
            vec!["example.test"],
            r#"{"apex":{"port":18002,"private":null,"public":"example.test","zone":"example.test"}}"#,
        ),
        (
            "a deep host is in the domain it is under",
            public("deep", 18002, "a.b.example.test"),
            vec!["example.test"],
            r#"{"deep":{"port":18002,"private":null,"public":"a.b.example.test","zone":"example.test"}}"#,
        ),
        (
            "the longest domain wins",
            busy,
            vec!["example.test", "shop.example.test"],
            r#"{"blog":{"port":18013,"private":null,"public":"blog.example.test","zone":"example.test"},"shop":{"port":18011,"private":null,"public":"shop.example.test","zone":"shop.example.test"},"www":{"port":18012,"private":null,"public":"www.shop.example.test","zone":"shop.example.test"}}"#,
        ),
        ("no app", String::new(), vec!["example.test"], "{}"),
    ];

    for (case, apps, domains, expected) in rows {
        let world = world();
        world.reply("last", "", "", 0);

        let tofu = world.tofu_with(&apps, Some(credential(&domains))).unwrap();
        tofu.plan(Mode::Apply).unwrap();

        let env = world.recorded("env.1");
        assert!(
            env.lines().any(|l| l == format!("TF_VAR_apps={expected}")),
            "{case}: {env}"
        );
        let argv = world.recorded("argv.1");
        assert!(
            argv.lines()
                .any(|l| l == "-var=tailscale_app_tag=tag:drydock-app"),
            "{case}"
        );
        for secret in ["tally", "apps", "18001", "lantern"] {
            assert!(
                !argv
                    .lines()
                    .any(|l| l.contains(secret) && !l.starts_with("-state=")),
                "{case}: {secret} is in an argument"
            );
        }
    }
}

#[test]
fn every_command_that_reads_the_description_gets_the_apps_and_the_token_in_its_environment() {
    let world = world();
    world.reply("last", "", "", 0);
    fs::write(&world.state, "{}").unwrap();
    let tofu = world.tofu(TALLY);

    tofu.plan(Mode::Apply).unwrap();
    tofu.plan_to_apply(Mode::Apply).unwrap();
    tofu.apply(&mut Vec::new()).unwrap();
    tofu.import("tailscale_service.private[\"tally\"]", "svc:tally")
        .unwrap();

    for n in 1..=4 {
        let env = world.recorded(&format!("env.{n}"));
        assert!(
            env.lines().any(|l| l.starts_with("TF_VAR_apps={\"tally\"")),
            "call {n}"
        );
        assert!(
            env.lines()
                .any(|l| l == "CLOUDFLARE_API_TOKEN=eyJhIjoiYiJ9"),
            "call {n}"
        );
    }
}

#[test]
fn the_cloudflare_credential_reaches_tofu_as_a_variable_and_a_secret_only_when_given() {
    let rows = [
        ("none given", TALLY, None, false),
        ("given, no public app", TALLY, Some(&["example.test"]), true),
        (
            "given, a public app",
            LANTERN,
            Some(&["example.test"]),
            true,
        ),
    ];
    for (case, apps, domains, expected) in rows {
        let world = world();
        world.reply("last", "", "", 0);

        world
            .tofu_with(apps, domains.map(|d| credential(d)))
            .unwrap()
            .plan(Mode::Apply)
            .unwrap();

        let argv = world.recorded("argv.1");
        let var = "-var=cloudflare_account_id=example-account";
        assert_eq!(argv.lines().any(|l| l == var), expected, "{case}");
        let env = world.recorded("env.1");
        let token = "CLOUDFLARE_API_TOKEN=eyJhIjoiYiJ9";
        assert_eq!(env.lines().any(|l| l == token), expected, "{case}");
        assert!(
            !argv.contains("eyJhIjoiYiJ9"),
            "{case}: the token is in an argument"
        );
    }
}

#[test]
fn a_public_host_must_be_under_a_domain_of_the_credential_and_the_credential_must_be_given() {
    let edit =
        r#"edit the item "cloudflare" in 1Password, or set Cloudflare up on the drydock screen"#;
    let rows = [
        (
            "no domain has the suffix with a dot",
            public("lantern", 18002, "notexample.test"),
            Some(vec!["example.test"]),
            format!("notexample.test is under none of the domains of the Cloudflare item: {edit}"),
        ),
        (
            "another domain",
            public("lantern", 18002, "lantern.other.test"),
            Some(vec!["example.test"]),
            format!(
                "lantern.other.test is under none of the domains of the Cloudflare item: {edit}"
            ),
        ),
        (
            "no credential",
            public("lantern", 18002, "lantern.example.test"),
            None,
            format!("lantern.example.test needs Cloudflare, which is not set up: {edit}"),
        ),
        (
            "the first app in name order is named",
            format!(
                "{},{}",
                public("lantern", 18002, "lantern.third.test"),
                public("lamp", 18003, "lamp.other.test")
            ),
            Some(vec!["example.test"]),
            format!("lamp.other.test is under none of the domains of the Cloudflare item: {edit}"),
        ),
    ];

    for (case, apps, domains, expected) in rows {
        let world = world();

        let error = world
            .tofu_with(&apps, domains.map(|d| credential(&d)))
            .err()
            .unwrap();

        assert_eq!(error.message, expected, "{case}");
    }
}
