use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock::engine::Action;
use drydock::engine::plan::{Account, Plan, Step as PlanStep, Verb};
use drydock::model::Defaults;
use drydock::screen::{Home, Msg, Screen, Step};
use drydock_core::error::Error;
use drydock_core::types::{ServerName, VendorWord};

use super::*;

const FORM_BAR: &str = "Tab next field   Enter review   Esc cancel";
const LIST_BAR: &str = "Tab next field   Space list   Enter review   Esc cancel";
pub const HINT: &str = "(empty: the settings' default)";
const TITLE: &str = "New server orchard (sgp, vc2-1c-2gb)";

pub fn unlocked() -> Screen {
    let mut screen = unlock();
    found(&mut screen);
    screen
}

fn form() -> Screen {
    let mut screen = unlocked();
    assert!(is_stay(screen.key(press('n'))));
    screen
}

// The form of an unlocked Home whose settings default to region sgp and size vc2-1c-2gb.
pub fn prefilled_form() -> Screen {
    let word = |w: &str| VendorWord::try_from(w.to_owned()).unwrap();
    let mut screen = unlock();
    screen.on(Msg::Unlocked(Ok(Some(Home {
        defaults: Some(Defaults {
            region: word("sgp"),
            size: word("vc2-1c-2gb"),
        }),
        ..Home::default()
    }))));
    assert!(is_stay(screen.key(press('n'))));
    screen
}

// The region and the size, each emptied and typed again.
pub fn retype(screen: &mut Screen, [region, size]: [&str; 2]) {
    for value in [region, size] {
        screen.key(key(KeyCode::Tab));
        for _ in 0..20 {
            screen.key(key(KeyCode::Backspace));
        }
        type_text(screen, value);
    }
}

fn field(label: &str, value: &str) -> String {
    let lead = if value.ends_with('_') { ">" } else { " " };
    format!("{lead} {label:<10}{value}")
}

// The row whose value ends in the `_` cursor is the one in focus, and has the `>` marker.
pub fn form_page(name: &str, region: &str, size: &str, tail: &[&str]) -> String {
    let rule = rule();
    let mut top = vec![
        " drydock ─ new server".to_owned(),
        rule,
        field("Name", name),
        field("Region", region),
        field("Size", size),
        "  Storage   off".to_owned(),
        "  Profiles  base, private".to_owned(),
    ];
    top.extend(tail.iter().map(|row| (*row).to_owned()));
    let top: Vec<&str> = top.iter().map(String::as_str).collect();
    // The bar names the list key where it works: with the cursor in Region or Size.
    let bar = if region.ends_with('_') || size.ends_with('_') {
        LIST_BAR
    } else {
        FORM_BAR
    };
    page(&top, bar)
}

fn type_in(screen: &mut Screen, fields: [&str; 3]) {
    for (i, value) in fields.iter().enumerate() {
        if i > 0 {
            screen.key(key(KeyCode::Tab));
        }
        type_text(screen, value);
    }
}

pub fn plan_step(account: Account, verb: Verb, target: &str, undo: Option<&str>) -> PlanStep {
    PlanStep {
        account,
        verb,
        target: target.to_owned(),
        undo: undo.map(str::to_owned),
        server: None,
        footnote: None,
    }
}

pub fn orchard_plan() -> Plan {
    Plan {
        title: TITLE.to_owned(),
        steps: vec![
            plan_step(
                Account::Vultr,
                Verb::Create,
                "server orchard (add 2, change 0, destroy 0)",
                Some("drydock server destroy orchard"),
            ),
            plan_step(
                Account::Tailscale,
                Verb::Wait,
                "orchard joins the tailnet",
                None,
            ),
            plan_step(Account::Server, Verb::Check, "admin login", None),
            plan_step(Account::OnePassword, Verb::Record, "server orchard", None),
        ],
    }
}

// The form filled in for `orchard`, entered, and the answer of the engine heard.
pub fn planned(plan: Plan) -> Screen {
    let mut screen = asked();
    screen.on(Msg::ServerPlanned(Ok(plan)));
    screen
}

// The planning page for `orchard`.
pub fn asked() -> Screen {
    asked_from(unlock())
}

fn asked_from(mut screen: Screen) -> Screen {
    found(&mut screen);
    assert!(is_stay(screen.key(press('n'))));
    type_text(&mut screen, "orchard");
    screen.key(key(KeyCode::Enter));
    screen
}

pub fn action(name: &str, region: Option<&str>, size: Option<&str>) -> Action {
    let word = |w: &str| VendorWord::try_from(w.to_owned()).unwrap();
    Action::New {
        name: ServerName::try_from(name.to_owned()).unwrap(),
        region: region.map(word),
        size: size.map(word),
        storage: None,
        profiles: None,
        packages: None,
    }
}

pub fn planning_page() -> String {
    let rule = rule();
    page(
        &[
            &header(" drydock ─ new server ─ plan", "orchard"),
            &rule,
            "  Reading 1Password and the accounts, read-only …",
            "",
            "  Planning changes nothing of your servers or accounts.",
        ],
        "Ctrl-c quit",
    )
}

pub fn plan_page(bar: &str) -> String {
    let rule = rule();
    let header = header(" drydock ─ new server ─ plan, 4 steps", "orchard");
    page(
        &[
            &header,
            &rule,
            "  New server orchard (sgp, vc2-1c-2gb)",
            "",
            "  1.  Vultr      create   server orchard (add 2, change 0, destroy 0)",
            "  2.  Tailscale  wait     orchard joins the tailnet",
            "  3.  orchard    check    admin login",
            "  4.  1Password  record   server orchard",
            "",
            "  Undo: drydock server destroy orchard",
            "",
            "  Writes to 1Password: 1",
        ],
        bar,
    )
}

#[test]
fn n_on_home_opens_an_empty_form_and_nowhere_else() {
    let mut on_home = unlocked();
    assert_eq!(rows(&on_home, 80, 24)[23], "  Tab local   n new   q quit");
    let mut unlocking = unlock();
    let home = text(&on_home);
    for chord in [
        ctrl('n'),
        KeyEvent::new(KeyCode::Char('n'), KeyModifiers::ALT),
    ] {
        assert!(is_stay(on_home.key(chord)));
        assert_eq!(text(&on_home), home);
    }

    let step = on_home.key(press('n'));

    assert!(is_stay(step));
    assert_eq!(text(&on_home), form_page("_", HINT, HINT, &[]));
    let before = text(&unlocking);
    assert!(is_stay(unlocking.key(press('n'))));
    assert_eq!(text(&unlocking), before);
}

#[test]
fn the_form_of_known_settings_starts_with_their_region_and_size_to_edit() {
    let mut screen = prefilled_form();
    assert_eq!(text(&screen), form_page("_", "sgp", "vc2-1c-2gb", &[]));

    screen.key(key(KeyCode::Tab));
    screen.key(key(KeyCode::Backspace));
    screen.key(press('r'));

    assert_eq!(text(&screen), form_page(HINT, "sgr_", "vc2-1c-2gb", &[]));
}

#[test]
fn a_prefilled_form_left_as_it_is_plans_the_action_with_no_region_and_no_size() {
    let mut screen = prefilled_form();
    type_text(&mut screen, "orchard");

    let step = screen.key(key(KeyCode::Enter));

    assert!(matches!(step, Step::PlanServer(asked) if asked == action("orchard", None, None)));
}

#[test]
fn a_region_or_size_the_person_edited_goes_on_as_typed_even_when_it_is_the_default() {
    let table = [
        (
            "the defaults typed back",
            ["sgp", "vc2-1c-2gb"],
            Some("sgp"),
            Some("vc2-1c-2gb"),
        ),
        (
            "another region",
            ["ewr", "vc2-1c-2gb"],
            Some("ewr"),
            Some("vc2-1c-2gb"),
        ),
        (
            "another size",
            ["sgp", "vc2-2c-4gb"],
            Some("sgp"),
            Some("vc2-2c-4gb"),
        ),
        ("both emptied", ["", ""], None, None),
    ];
    for (case, [region_typed, size_typed], region, size) in table {
        let mut screen = prefilled_form();
        type_text(&mut screen, "orchard");
        retype(&mut screen, [region_typed, size_typed]);

        let step = screen.key(key(KeyCode::Enter));

        assert!(
            matches!(&step, Step::PlanServer(asked) if *asked == action("orchard", region, size)),
            "{case}: {step:?}"
        );
    }
}

#[test]
fn only_the_field_the_person_edited_goes_on_as_typed() {
    let mut screen = prefilled_form();
    type_text(&mut screen, "orchard");
    screen.key(key(KeyCode::Tab));
    screen.key(key(KeyCode::Tab));
    for _ in 0..20 {
        screen.key(key(KeyCode::Backspace));
    }
    type_text(&mut screen, "vc2-2c-4gb");

    let step = screen.key(key(KeyCode::Enter));

    assert!(
        matches!(&step, Step::PlanServer(asked) if *asked == action("orchard", None, Some("vc2-2c-4gb"))),
        "{step:?}"
    );
}

#[test]
fn typing_goes_to_the_focused_field_and_the_arrow_and_tab_keys_move_the_focus_round() {
    let mut screen = form();

    type_in(&mut screen, ["orchard", "sgp", ""]);
    assert_eq!(text(&screen), form_page("orchard", "sgp", "_", &[]));
    screen.key(key(KeyCode::Tab));
    screen.key(key(KeyCode::Tab));
    screen.key(key(KeyCode::Tab));
    assert_eq!(text(&screen), form_page("orchard_", "sgp", HINT, &[]));
    screen.key(key(KeyCode::BackTab));
    screen.key(key(KeyCode::BackTab));
    screen.key(key(KeyCode::BackTab));
    assert_eq!(text(&screen), form_page("orchard", "sgp", "_", &[]));
    screen.key(key(KeyCode::Up));
    screen.key(key(KeyCode::Backspace));
    assert_eq!(text(&screen), form_page("orchard", "sg_", HINT, &[]));
    screen.key(key(KeyCode::Down));
    screen.key(key(KeyCode::Down));
    screen.key(key(KeyCode::Down));
    screen.key(key(KeyCode::Down));
    screen.key(ctrl('x'));
    screen.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT));
    screen.key(key(KeyCode::Home));
    assert_eq!(text(&screen), form_page("orchard_", "sg", HINT, &[]));
}

#[test]
fn a_control_character_is_not_typed() {
    let mut screen = form();
    type_text(&mut screen, "orchard");
    screen.key(press('\u{7}'));

    let step = screen.key(key(KeyCode::Enter));

    assert!(matches!(step, Step::PlanServer(asked) if asked == action("orchard", None, None)));
}

#[test]
fn a_field_longer_than_49_characters_shows_its_last_49() {
    let mut screen = form();
    type_text(
        &mut screen,
        &format!("{}{}", "a".repeat(10), "b".repeat(49)),
    );

    let shown = rows(&screen, 80, 24);

    assert_eq!(shown[2], format!("> Name      {}_", "b".repeat(49)));
}

#[test]
fn the_row_in_focus_is_marked_with_an_arrow_on_every_row_of_the_form() {
    let mut screen = prefilled_form();

    for focus in 0..5 {
        let marked: Vec<usize> = rows(&screen, 80, 24)[2..7]
            .iter()
            .enumerate()
            .filter(|(_, row)| row.starts_with("> "))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(marked, [focus]);
        screen.key(key(KeyCode::Tab));
    }
}

#[test]
fn a_value_the_types_refuse_shows_their_message_on_the_field_and_the_next_key_clears_it() {
    let name = "Server name: lowercase letters, digits, dashes; a letter first, 31 at most";
    let empty = "Server name: lowercase letters, digits, dashes; a letter first, 31 at most";
    let region = r#"vendor word "SGP" must be lowercase letters, digits and dashes"#;
    let size = r#"vendor word "Big" must be lowercase letters, digits and dashes"#;
    // What is typed, the message, and the field a following `x` lands in.
    let table: [(&str, [&str; 3], &str, usize); 6] = [
        ("a name with a capital", ["Orchard", "", ""], name, 0),
        ("no name", ["", "", ""], empty, 0),
        ("a bad region", ["orchard", "SGP", ""], region, 1),
        ("a bad size", ["orchard", "", "Big"], size, 2),
        (
            "two bad fields: the region is shown first",
            ["orchard", "SGP", "Big"],
            region,
            1,
        ),
        (
            "two bad fields: the name is shown first",
            ["Orchard", "SGP", "Big"],
            name,
            0,
        ),
    ];
    for (case, fields, message, focus) in table {
        let mut screen = form();
        type_in(&mut screen, fields);

        let step = screen.key(key(KeyCode::Enter));

        assert!(is_stay(step), "{case}");
        let shown = rows(&screen, 80, 24);
        assert_eq!(shown[7], "", "{case}");
        assert_eq!(shown[8], format!("  {message}"), "{case}");
        screen.key(press('x'));
        let after = rows(&screen, 80, 24);
        assert_eq!(after[8], "", "{case}");
        assert!(after[2 + focus].ends_with("x_"), "{case}: {after:?}");
    }
}

#[test]
fn enter_with_good_values_plans_that_action_and_shows_the_planning_page() {
    let table = [
        ("an empty region and size", ["orchard", "", ""], None, None),
        (
            "a region and a size",
            ["orchard", "sgp", "vc2-1c-2gb"],
            Some("sgp"),
            Some("vc2-1c-2gb"),
        ),
    ];
    for (case, fields, region, size) in table {
        let mut screen = form();
        type_in(&mut screen, fields);

        let step = screen.key(key(KeyCode::Enter));

        let Step::PlanServer(asked) = step else {
            panic!("{case}: {step:?}")
        };
        assert_eq!(asked, action("orchard", region, size), "{case}");
        assert_eq!(text(&screen), planning_page(), "{case}");
        for other in [
            press('y'),
            press('n'),
            key(KeyCode::Esc),
            key(KeyCode::Enter),
        ] {
            assert!(is_stay(screen.key(other)), "{case}");
            assert_eq!(text(&screen), planning_page(), "{case}");
        }
    }
}

#[test]
fn a_plan_that_cannot_be_made_returns_to_the_form_with_its_values_and_the_message() {
    let mut screen = form();
    type_in(&mut screen, ["orchard", "sgp", ""]);
    screen.key(key(KeyCode::Enter));

    screen.on(Msg::ServerPlanned(Err(Error::failure(
        "1Password refused the read (op exit 1)",
    ))));

    assert_eq!(
        text(&screen),
        form_page(
            "orchard",
            "sgp",
            "_",
            &[
                "",
                "  The plan could not be made: 1Password refused the read (op exit 1)"
            ]
        )
    );
}

// The form of orchard with the focus on the Profiles row.
fn on_profiles_row() -> Screen {
    let mut screen = form();
    type_in(&mut screen, ["orchard", "sgp", ""]);
    screen.key(key(KeyCode::Tab));
    screen.key(key(KeyCode::Tab));
    screen
}

const CHOOSE_BAR: &str = "Tab next field   Space list   Enter review   Esc cancel";

#[test]
fn the_profiles_row_starts_as_base_and_private_and_its_bar_names_the_key() {
    let screen = on_profiles_row();

    let shown = rows(&screen, 80, 24);

    assert_eq!(shown[6], "> Profiles  base, private");
    assert_eq!(shown[23], format!("  {CHOOSE_BAR}"));
}

#[test]
fn space_on_the_row_opens_the_list_with_base_and_private_fixed_on() {
    let mut screen = on_profiles_row();

    assert!(is_stay(screen.key(press(' '))));

    let shown = rows(&screen, 80, 24);
    assert_eq!(shown[0], header(" drydock ─ profiles", "new server"));
    assert_eq!(
        shown[2],
        "  Space turns a profile on or off; Enter keeps them for the new server."
    );
    assert_eq!(shown[4], "> [x] base          always on");
    assert_eq!(shown[8], "  [x] private       always on");
    assert_eq!(
        shown[23],
        "  Up/Down move   Space on/off   Enter keep   Esc back"
    );
    screen.key(press(' '));
    assert_eq!(rows(&screen, 80, 24)[4], shown[4]);
}

#[test]
fn enter_makes_the_plan_on_every_row_of_the_form() {
    for row in 0..5 {
        let mut screen = on_profiles_row();
        for _ in 0..(row + 1) % 5 {
            screen.key(key(KeyCode::Tab));
        }

        let step = screen.key(key(KeyCode::Enter));

        assert!(matches!(step, Step::PlanServer(_)), "row {row}: {step:?}");
    }
}

#[test]
fn enter_on_the_list_comes_back_to_the_form_with_the_row_showing_the_choice() {
    let mut screen = on_profiles_row();
    screen.key(press(' '));
    for _ in 0..3 {
        screen.key(key(KeyCode::Down));
    }
    screen.key(press(' '));

    assert!(is_stay(screen.key(key(KeyCode::Enter))));

    let shown = rows(&screen, 80, 24);
    assert_eq!(shown[0], " drydock ─ new server");
    assert_eq!(shown[6], "> Profiles  base, private, desk");
}

#[test]
fn esc_on_the_list_comes_back_to_the_form_unchanged() {
    let mut screen = on_profiles_row();
    let before = text(&screen);
    screen.key(press(' '));
    for _ in 0..3 {
        screen.key(key(KeyCode::Down));
    }
    screen.key(press(' '));

    assert!(is_stay(screen.key(key(KeyCode::Esc))));

    assert_eq!(text(&screen), before);
}

#[test]
fn the_form_submits_the_chosen_profiles() {
    let mut screen = on_profiles_row();
    screen.key(press(' '));
    for _ in 0..3 {
        screen.key(key(KeyCode::Down));
    }
    screen.key(press(' '));
    screen.key(key(KeyCode::Enter));
    screen.key(key(KeyCode::Tab));

    let step = screen.key(key(KeyCode::Enter));

    let Step::PlanServer(Action::New { profiles, .. }) = step else {
        panic!("{step:?}")
    };
    assert_eq!(profiles, Some(vec![drydock_core::types::Profile::Desk]));
}

#[test]
fn a_form_with_no_choice_submits_no_profiles() {
    let mut screen = on_profiles_row();
    screen.key(key(KeyCode::Tab));

    let step = screen.key(key(KeyCode::Enter));

    assert!(
        matches!(step, Step::PlanServer(asked) if asked == action("orchard", Some("sgp"), None))
    );
}

#[test]
fn the_messages_of_the_unlock_and_creation_workers_change_neither_the_planning_page_nor_the_plan() {
    for (case, mut screen) in [("planning", asked()), ("plan", planned(orchard_plan()))] {
        let before = text(&screen);

        screen.on(waiting(5.0));
        screen.on(Msg::Unlocked(Ok(Some(Home::default()))));
        screen.on(Msg::Unlocked(Ok(None)));
        screen.on(Msg::Unlocked(Err(Error::failure("late"))));
        screen.on(Msg::Created(Ok(Home::default())));
        screen.on(Msg::Created(Err(Error::failure("late"))));
        screen.on(Msg::Checked(Vec::new()));

        assert_eq!(text(&screen), before, "{case}");
    }
}

#[test]
fn the_plan_is_drawn_with_its_title_its_steps_and_its_undo() {
    let screen = planned(orchard_plan());

    assert_eq!(text(&screen), plan_page("y do it   n cancel   ? help"));
}

#[test]
fn the_undo_words_of_the_steps_that_have_one_are_joined_with_a_semicolon() {
    let mut plan = orchard_plan();
    plan.steps[1].undo = Some("delete the item in 1Password".to_owned());
    let screen = planned(plan);

    assert_eq!(
        rows(&screen, 80, 24)[9],
        "  Undo: drydock server destroy orchard; delete the item in 1Password"
    );
}

#[test]
fn a_word_wider_than_its_column_is_broken_across_rows_and_a_target_of_50_is_not() {
    let mut plan = orchard_plan();
    plan.title = "t".repeat(100);
    plan.steps[0].target = "a".repeat(120);
    plan.steps[1].target = "b".repeat(50);
    let screen = planned(plan);

    let shown = rows(&screen, 80, 24);

    assert_eq!(shown[2], format!("  {}", "t".repeat(76)));
    assert_eq!(shown[3], format!("  {}", "t".repeat(24)));
    assert_eq!(
        shown[5],
        format!("  1.  Vultr      create   {}", "a".repeat(50))
    );
    assert_eq!(shown[6], format!("{}{}", " ".repeat(26), "a".repeat(50)));
    assert_eq!(shown[7], format!("{}{}", " ".repeat(26), "a".repeat(20)));
    assert_eq!(
        shown[8],
        format!("  2.  Tailscale  wait     {}", "b".repeat(50))
    );
}

#[test]
fn a_server_name_longer_than_the_place_column_widens_it_and_is_not_cut() {
    let name = "orchard-singapore-01";
    let mut screen = form();
    type_text(&mut screen, name);
    screen.key(key(KeyCode::Enter));
    screen.on(Msg::ServerPlanned(Ok(orchard_plan())));

    let shown = rows(&screen, 80, 24);

    assert!(shown.contains(&format!(
        "  2.  {:<21}wait     orchard joins the tailnet",
        "Tailscale"
    )));
    assert!(shown.contains(&format!("  3.  {name} check    admin login")));
}

#[test]
fn one_step_is_counted_in_the_singular_and_without_an_undo_none_is_drawn() {
    let mut plan = orchard_plan();
    plan.steps.truncate(1);
    plan.steps[0].undo = None;
    plan.title =
        "Make server orchard\nthe recipe folder differs from the one the server was made with"
            .to_owned();
    let screen = planned(plan);

    let shown = rows(&screen, 80, 24);

    assert_eq!(
        shown[0],
        header(" drydock ─ new server ─ plan, 1 step", "orchard")
    );
    assert_eq!(shown[2], "  Make server orchard");
    assert_eq!(
        shown[3],
        "  the recipe folder differs from the one the server was made with"
    );
    assert_eq!(
        shown[5],
        "  1.  Vultr      create   server orchard (add 2, change 0, destroy 0)"
    );
    assert_eq!(shown[6], "");
    assert_eq!(shown[7], "  Writes to 1Password: 0");
}

#[test]
fn a_footnote_is_marked_on_its_row_on_the_plan_page_and_told_under_the_rows() {
    let mut plan = orchard_plan();
    plan.steps.truncate(2);
    plan.steps[1].footnote = Some("the machine joins under its own name".to_owned());
    let screen = planned(plan);

    let shown = rows(&screen, 80, 24);

    assert!(
        shown[5].ends_with("orchard joins the tailnet  *"),
        "{shown:?}"
    );
    assert_eq!(shown[6], "");
    assert_eq!(shown[7], "  * step 2: the machine joins under its own name");
}

#[test]
fn a_fourth_footnote_is_marked_by_its_number_and_not_lost() {
    let mut plan = orchard_plan();
    plan.steps.truncate(4);
    for (i, step) in plan.steps.iter_mut().enumerate() {
        step.footnote = Some(format!("note {}", i + 1));
    }
    let screen = planned(plan);

    let shown = rows(&screen, 80, 24);

    assert_eq!(
        shown[9..13],
        [
            "  * step 1: note 1",
            "  † step 2: note 2",
            "  ‡ step 3: note 3",
            "  (4) step 4: note 4"
        ]
    );
    assert!(shown[7].ends_with("  (4)"), "{shown:?}");
}

#[test]
fn the_foot_counts_the_hand_steps_and_the_1password_writes_and_deletes() {
    let step = |account, verb| plan_step(account, verb, "t", None);
    let table = [
        (
            "hand steps, every writing verb, deletes and a record",
            vec![
                step(Account::Server, Verb::ByHand),
                step(Account::Vultr, Verb::ByHand),
                step(Account::Cloudflare, Verb::ByHand),
                step(Account::OnePassword, Verb::Create),
                step(Account::OnePassword, Verb::Change),
                step(Account::OnePassword, Verb::Replace),
                step(Account::OnePassword, Verb::Write),
                step(Account::OnePassword, Verb::Remove),
                step(Account::OnePassword, Verb::Remove),
                step(Account::OnePassword, Verb::Record),
            ],
            vec![
                "  Hand steps: 3",
                "  Writes to 1Password: 5",
                "  Deletes from 1Password: 2",
            ],
        ),
        (
            "what is not a 1Password write or delete",
            vec![
                step(Account::Vultr, Verb::Create),
                step(Account::Vultr, Verb::Remove),
                step(Account::Vultr, Verb::Remove),
                step(Account::OnePassword, Verb::Check),
                step(Account::OnePassword, Verb::ByHand),
            ],
            vec!["  Hand steps: 1", "  Writes to 1Password: 0"],
        ),
    ];
    for (case, steps, foot) in table {
        let count = steps.len();
        let plan = Plan {
            title: "Make server orchard".to_owned(),
            steps,
        };
        let mut screen = asked_from(unlock());
        screen.on(Msg::ServerPlanned(Ok(plan)));

        let shown = rows(&screen, 80, 24);

        let mut expected = vec![""];
        expected.extend(foot);
        expected.push("");
        assert_eq!(
            shown[4 + count..4 + count + expected.len()],
            expected,
            "{case}"
        );
    }
}

#[test]
fn esc_on_the_form_returns_to_the_home_it_left() {
    let before = text(&unlocked());
    let mut screen = form();
    type_text(&mut screen, "orchard");

    assert!(is_stay(screen.key(key(KeyCode::Esc))));

    assert_eq!(text(&screen), before);
}

#[test]
fn n_or_esc_on_the_plan_page_returns_to_the_home_it_left_and_other_keys_do_nothing() {
    for leave in [press('n'), key(KeyCode::Esc)] {
        let before = text(&unlocked());
        let mut screen = planned(orchard_plan());
        let on_plan = text(&screen);
        for other in [key(KeyCode::Enter), press('q'), press('x')] {
            assert!(is_stay(screen.key(other)));
            assert_eq!(text(&screen), on_plan);
        }

        assert!(is_stay(screen.key(leave)));

        assert_eq!(text(&screen), before);
    }
}

#[test]
fn whatever_the_text_the_new_pages_keep_to_80_columns_and_the_rule_and_the_key_bar() {
    let long = "x".repeat(300);
    let words = ["word"; 400].join(" ");
    let mut many = orchard_plan();
    many.steps = (0..40)
        .map(|_| plan_step(Account::Tailscale, Verb::Wait, &long, Some(&words)))
        .collect();
    many.title = words.clone();
    let mut refused = asked();
    refused.on(Msg::ServerPlanned(Err(Error::failure(words.clone()))));
    let mut typed = form();
    type_text(&mut typed, &"n".repeat(200));
    typed.key(key(KeyCode::Enter));
    let pages = [
        ("form", typed),
        ("plan", planned(many)),
        ("refused plan", refused),
    ];
    for (case, screen) in pages {
        let shown = rows(&screen, 100, 30);

        assert!(shown.iter().all(|row| row.chars().count() <= 80), "{case}");
        assert_eq!(shown[28], rule(), "{case}");
        assert!(shown[29].starts_with("  "), "{case}");
    }
}
