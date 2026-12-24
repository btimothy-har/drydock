//! What the exit tests need besides the rig's knobs: the lines an apply
//! prints, a plan that fails, what every `curl` was given, and the state a killed run leaves. The
//! first four patch the rig's script of the program in place, so its own knobs stay as they are.

use drydock::model::ServerFile;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use super::{CURL, TOFU, World};
use crate::support::server;

/// One `-json` message of an apply that a step reports, for `apply_prints`.
pub const CREATING: &str =
    r#"{"@message":"vultr_instance.server: Creating...","type":"apply_start"}"#;

impl World {
    /// From now on the apply prints `lines`, `-json` messages, before it ends or fails.
    pub fn apply_prints(&self, lines: &str) {
        self.patch_tofu();
        self.set("apply-prints", &format!("{lines}\n"));
    }

    /// From now on every plan fails.
    pub fn plans_fail(&self) {
        self.patch_tofu();
        self.set("plan-fails", "");
    }

    /// From now on a plan that is kept for the apply fails, and one that is not still works.
    pub fn saved_plans_fail(&self) {
        self.patch_tofu();
        self.set("plan-out-fails", "");
    }

    /// From now on the apply fails with `why`, and every plan after that apply fails.
    pub fn apply_fails_and_plans_fail_after_it(&self, why: &str) {
        self.patch_tofu();
        let patched = self.recorded("tofu").replace(
            "    if [ -e \"$d/apply-fails\" ]; then\n",
            "    if [ -e \"$d/apply-fails\" ]; then\n        : >\"$d/plan-fails\"\n",
        );
        self.fake.script("tofu", &patched);
        self.set("apply-fails", why);
    }

    fn patch_tofu(&self) {
        let patched = TOFU
            .replace(
                "plan)\n",
                "plan)\n    [ -e \"$d/plan-fails\" ] && { echo 'plan refused' >&2; exit 1; }\n    [ -e \"$d/plan-out-fails\" ] && [ -n \"$out\" ] && { echo 'plan file refused' >&2; exit 1; }\n",
            )
            .replace(
                "    if [ -e \"$d/apply-fails\" ]",
                "    [ -e \"$d/apply-prints\" ] && cat \"$d/apply-prints\"\n    if [ -e \"$d/apply-fails\" ]",
            );
        self.fake.script("tofu", &patched);
    }

    /// From now on every `curl` leaves its arguments in `curl-args` and its input in
    /// `curl-stdin`, a call a line.
    pub fn records_curl(&self) {
        let call = "echo \"$*\" >>\"$d/curl-args\"\ncat >>\"$d/curl-stdin\"\n";
        self.fake
            .script("curl", &CURL.replace("cat >/dev/null\n", call));
    }

    /// The address each `curl` since `records_curl` was given, its last argument.
    pub fn curl_urls(&self) -> Vec<String> {
        let calls = self.recorded("curl-args");
        let last = |call: &str| call.rsplit(' ').next().unwrap_or_default().to_owned();
        calls.lines().map(last).collect()
    }

    /// What a killed run leaves in the server's folder: `state` and the `record` beside it. The
    /// path of the state file.
    pub fn leave(&self, state: &str, record: &ServerFile) -> PathBuf {
        fs::create_dir_all(self.server_folder()).unwrap();
        let path = self.server_folder().join("terraform.tfstate");
        fs::write(&path, state).unwrap();
        fs::write(self.server_folder().join("record.json"), record.to_json()).unwrap();
        // The run that left them had applied: its machine is on the tailnet.
        fs::write(self.dir.join("applied"), "").unwrap();
        path
    }

    /// What a run killed after its apply leaves in the folder: the state one serial on from the
    /// store's row (the first, of a lineage of its own, when there is none), and its record. The
    /// state's text.
    pub fn leave_next_state(&self) -> String {
        let row = self.row();
        let (serial, lineage) = row.as_ref().map_or((1, "left".to_owned()), |row| {
            (row.state_serial + 1, row.state_lineage.clone())
        });
        let unlearned = ServerFile {
            host_key: None,
            apps: BTreeMap::new(),
            making: true,
            ..server()
        };
        let record = row.map_or(unlearned, |row| row.record);
        let state = format!(
            r#"{{"serial":{serial},"lineage":"{lineage}","resources":[{{"mode":"managed","type":"vultr_instance","name":"server","instances":[{{}}]}}]}}"#
        );
        self.leave(&state, &record);
        state
    }
}
