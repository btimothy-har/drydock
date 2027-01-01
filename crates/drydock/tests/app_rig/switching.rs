//! `orchard` in a small world that remembers: which address objects the vendors hold, which
//! private names the server serves and whether its tunnel connector runs. The stand-in `tofu`
//! plans the difference between the apps it is given and the objects there are; the stand-in
//! server takes its routes from the request. So a test can ask who reaches an app at any moment.
//!
//! Files beside the stand-ins: `net`, the objects, a line each (an address, a tab, a route's
//! hosts); `served`, the private names; `has-web`, while the server has the user of `web`;
//! `connected`, while the connector runs; `stays-connected`, for which Cloudflare still sees it
//! after its stop; `half-applied`, for
//! which an apply fails having done only its `creates` (with the updates), what is `new` (without
//! them) or its `deletes`; `changed`, what the applies of a run changed in `net`, which has to be
//! in the plan that was shown.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use drydock::engine::plan::{Account, Plan};
use drydock::engine::{Action, At as Wanted, ServiceAt};
use drydock::model::{App, AppService, ServerFile};
use drydock_core::types::{EnvironmentId, Hostname, ServiceName};

use super::{Apps, app, held_app, public_app};
use crate::engine_rig::orchard_name;

pub const WEB: &str = "web.example.test";
pub const WEB_ELSEWHERE: &str = "web.other.test";
pub const SHOP: &str = "shop.example.test";

const ZONES: &str = r#"{"success":true,"result":[{"id":"z1","name":"example.test","account":{"id":"example-account"}},{"id":"z2","name":"other.test","account":{"id":"example-account"}}],"result_info":{"total_pages":1}}"#;

// The plan is written where the rig's own `tofu` prints it from, which then does the rest: the
// plan file, the state, the words. A target brings what it depends on, here the tunnel, but not in
// a destroy. Cloudflare refuses to delete a tunnel that is connected.
const TOFU: &str = r#"#!/bin/sh
d=${0%/*}
touch "$d/net"
target= out= destroy=
for a in "$@"; do case $a in -target=*) target="$target${a#-target=} " ;; -out=*) out=yes ;; -destroy) destroy=yes ;; esac; done
if [ "$1" = plan ]; then
    echo "$TF_VAR_apps" | grep -o '"private":"[^"]*"' | cut -d'"' -f4 |
        sed 's/.*/tailscale_service.private["&"]/' >"$d/want"
    hosts=$(echo "$TF_VAR_apps" | grep -o '"public":"[^"]*"' | cut -d'"' -f4 | sort | paste -sd, -)
    if [ -n "$hosts" ]; then
        echo 'cloudflare_zero_trust_tunnel_cloudflared.public["orchard"]' >>"$d/want"
        printf '%s\t%s\n' 'cloudflare_zero_trust_tunnel_cloudflared_config.public["orchard"]' "$hosts" >>"$d/want"
        echo "$hosts" | tr , '\n' | sed 's/.*/cloudflare_dns_record.public["&"]/' >>"$d/want"
    fi
    awk -F'\t' -v target="$target" -v destroy="$destroy" -v next_net="$d/next" '
        FILENAME == ARGV[1] { net[$1] = $2; order[++n] = $1; next }
        { want[$1] = $2; if (!($1 in net)) order[++n] = $1 }
        END {
            printf "" >next_net
            for (i = 1; i <= n; i++) {
                a = order[i]
                act = !(a in net) ? "create" : !(a in want) ? "delete" : net[a] != want[a] ? "update" : ""
                if (destroy) act = a in net && index(target, a " ") ? "delete" : ""
                else if (target != "" && !index(target, a " ") && !(target ~ /cloudflare_/ && a ~ /tunnel_cloudflared\./)) act = ""
                if (act != "") {
                    count[act]++
                    shown = a; gsub(/"/, "\\\"", shown)
                    printf "{\"type\":\"planned_change\",\"change\":{\"resource\":{\"addr\":\"%s\"},\"action\":\"%s\"}}\n", shown, act
                }
                if (act == "create" || act == "update") print a "\t" want[a] >next_net
                else if (act == "" && a in net) print a "\t" net[a] >next_net
            }
            printf "{\"type\":\"change_summary\",\"changes\":{\"add\":%d,\"change\":%d,\"remove\":%d}}\n", count["create"], count["update"], count["delete"]
        }' "$d/net" "$d/want" >"$d/plan-summary"
    [ -z "$out" ] || cp "$d/next" "$d/planned"
fi
if [ "$1" = apply ]; then
    echo "tofu apply" >>"$d/calls"
    half=$(cat "$d/half-applied" 2>/dev/null)
    sort "$d/net" >"$d/net.before"
    if grep -q 'tunnel_cloudflared\.' "$d/net" && ! grep -q 'tunnel_cloudflared\.' "$d/planned" && [ -e "$d/connected" ]; then
        echo "tunnel still connected (code 1022)" >"$d/apply-fails"
    elif [ "$half" = creates ]; then
        { cat "$d/planned"; awk -F'\t' 'FILENAME == ARGV[1] { p[$1]; next } !($1 in p)' "$d/planned" "$d/net"; } >"$d/net.new"
        mv "$d/net.new" "$d/net"; echo refused >"$d/apply-fails"
    elif [ "$half" = new ]; then
        awk -F'\t' 'FILENAME == ARGV[1] { n[$1]; print; next } !($1 in n)' "$d/net" "$d/planned" >"$d/net.new"
        mv "$d/net.new" "$d/net"; echo refused >"$d/apply-fails"
    elif [ "$half" = deletes ]; then
        awk -F'\t' 'FILENAME == ARGV[1] { p[$1]; next } $1 in p' "$d/planned" "$d/net" >"$d/net.new"
        mv "$d/net.new" "$d/net"; echo refused >"$d/apply-fails"
    else mv "$d/planned" "$d/net"; fi
    sort "$d/net" | comm -3 "$d/net.before" - | sed 's/^\t//' | cut -f1 >>"$d/changed"
    if grep -q 'tunnel_cloudflared\.' "$d/net"; then echo the-run-token >"$d/run-token"; else rm -f "$d/run-token"; fi
fi
sh "$d/tofu-rig" "$@"; ended=$?
[ "$1" != apply ] || rm -f "$d/apply-fails"
exit $ended
"#;

// The server's routes are what the request names; it starts the connector when it is given a
// token and has none running. Everything else is the app rig's server.
const SSH: &str = r#"#!/bin/sh
d=${0%/*}
for a; do last=$a; done
case $last in
*"drydock-server plan"*) kind=plan ;;
*"drydock-server apply"*) kind=apply ;;
*"drydock-server stop-tunnel"*) [ -e "$d/stays-connected" ] || [ -e "$d/fail-stop" ] || rm -f "$d/connected"; exec sh "$d/ssh-rig" "$@" ;;
*) exec sh "$d/ssh-rig" "$@" ;;
esac
echo "ssh $kind" >>"$d/calls"
cat >"$d/stdin.$kind"
if [ "$kind" = apply ] && [ -e "$d/server-fails" ]; then
    echo '{"version":1,"steps":[],"notes":[],"failed":{"step":"service","app":"web","message":"no"}}'; exit 0
fi
touch "$d/served"
grep -o '"private":"[^"]*"' "$d/stdin.$kind" | cut -d'"' -f4 | sort >"$d/wanted"
steps=
cmp -s "$d/wanted" "$d/served" || steps='{"step":"service","app":"web","did":"changed"}'
if grep -q '"tunnel_token":"' "$d/stdin.$kind" && [ ! -e "$d/connected" ]; then
    steps="$steps${steps:+,}{\"step\":\"tunnel-token\",\"did\":\"created\"}"
    [ "$kind" = plan ] || echo yes >"$d/connected"
fi
if [ -e "$d/has-web" ] && ! grep -q '"web":{' "$d/stdin.$kind"; then
    steps="$steps${steps:+,}{\"step\":\"user\",\"app\":\"web\",\"did\":\"removed\"}"
    [ "$kind" = plan ] || rm "$d/has-web"
fi
[ "$kind" = plan ] || mv "$d/wanted" "$d/served"
printf '{"version":1,"steps":[%s],"notes":[],"failed":null}\n' "$steps"
"#;

/// The addresses an app has: on the tailnet, and at a host.
pub type At = (bool, Option<&'static str>);

pub const PRIVATE: At = (true, None);
pub const PUBLIC: At = (false, Some(WEB));
pub const BOTH: At = (true, Some(WEB));
pub const ELSEWHERE: At = (false, Some(WEB_ELSEWHERE));

/// Every change there is, by its words.
pub const CHANGES: [(&str, At, At); 8] = [
    ("private to public", PRIVATE, PUBLIC),
    ("public to private", PUBLIC, PRIVATE),
    ("both to private", BOTH, PRIVATE),
    ("both to public", BOTH, PUBLIC),
    ("private to both", PRIVATE, BOTH),
    ("public to both", PUBLIC, BOTH),
    ("another domain", PUBLIC, ELSEWHERE),
    (
        "another domain, and private too",
        PUBLIC,
        (true, Some(WEB_ELSEWHERE)),
    ),
];

/// The switch of `web` to `at`.
pub fn switch_web(at: At) -> Action {
    switch("web", at)
}

pub fn switch(name: &str, (private, public): At) -> Action {
    Action::SwitchApp {
        server: orchard_name(),
        app: app(name),
        own: Some(Wanted {
            private,
            public: public.map(|host| Hostname::try_from(host.to_owned()).unwrap()),
        }),
        services: Default::default(),
    }
}

/// A service of `web`: its name, its port and where it is.
pub type Service = (&'static str, u32, At);

fn wanted((private, public): At) -> Wanted {
    Wanted {
        private,
        public: public.map(|host| Hostname::try_from(host.to_owned()).unwrap()),
    }
}

/// The change of `web` that sets its own address, when `own` has one, and each of `services` to
/// what is beside it: a port and a place, or nothing for one that goes.
pub fn change_web(own: Option<At>, services: &[(&str, Option<(u32, At)>)]) -> Action {
    let service = |(port, at): (u32, At)| ServiceAt {
        port: Some(port.try_into().unwrap()),
        at: wanted(at),
    };
    Action::SwitchApp {
        server: orchard_name(),
        app: app("web"),
        own: own.map(wanted),
        services: (services.iter())
            .map(|(name, to)| ((*name).to_owned().try_into().unwrap(), to.map(service)))
            .collect(),
    }
}

/// An entry of `web` at `at`, with `services`.
pub fn web_with(at: At, services: &[Service]) -> App {
    let service = |(name, port, (private, public)): &Service| {
        let service = AppService {
            port: (*port).try_into().unwrap(),
            private: private.then(|| format!("web-{name}").try_into().unwrap()),
            public: public.map(|host| host.to_owned().try_into().unwrap()),
        };
        ((*name).to_owned().try_into().unwrap(), service)
    };
    App {
        services: services.iter().map(service).collect(),
        ..web_at(at)
    }
}

/// An entry of `web` with secrets, at `at`.
pub fn web_at((private, public): At) -> App {
    App {
        private: private.then(|| ServiceName::try_from("web".to_owned()).unwrap()),
        public: public.map(|host| Hostname::try_from(host.to_owned()).unwrap()),
        environment: Some(EnvironmentId::try_from("envweb".to_owned()).unwrap()),
        ..held_app(18080, None, true)
    }
}

/// `orchard` with `web` at `at`, and the public app `shop` beside it when `shop`; all of it made.
pub fn web_is(at: At, shop: bool) -> Apps {
    web_has(at, &[], shop)
}

/// The same, with `services` of `web`.
pub fn web_has(at: At, services: &[Service], shop: bool) -> Apps {
    let web = web_with(at, services);
    let apps = Apps::holding(|record| hold(record, web.clone(), shop));
    let mut hosts: Vec<&str> = web.hosts().map(Hostname::as_str).collect();
    hosts.extend(shop.then_some(SHOP));
    hosts.sort_unstable();
    let mut names: Vec<&str> = (web.addresses())
        .filter_map(|it| Some(it.private?.as_str()))
        .collect();
    names.sort_unstable();
    let mut net = String::new();
    for name in &names {
        writeln!(net, "tailscale_service.private[\"{name}\"]\t").unwrap();
    }
    if !names.is_empty() {
        apps.world.set("served", &(names.join("\n") + "\n"));
    }
    if !hosts.is_empty() {
        let (tunnel, route) = (super::TUNNEL, super::ROUTE);
        write!(net, "{tunnel}\t\n{route}\t{}\n", hosts.join(",")).unwrap();
        for host in hosts {
            writeln!(net, "cloudflare_dns_record.public[\"{host}\"]\t").unwrap();
        }
        apps.world.set("connected", "yes");
        apps.world.set("run-token", "the-run-token");
    }
    apps.world.set("net", &net);
    apps.world.set("has-web", "yes");
    for (own, rig, body) in [("tofu", "tofu-rig", TOFU), ("ssh", "ssh-rig", SSH)] {
        apps.world.set(rig, &apps.world.recorded(own));
        apps.world.set(own, body);
    }
    apps.world.put_cloudflare_item();
    apps.world.set("curl-out.zones-1", ZONES);
    apps.world.set("curl-out.services", r#"{"vipServices":[]}"#);
    for zone in ["example.test", "other.test"] {
        let found = r#"{"success":true,"result":[{"id":"zone1"}]}"#;
        apps.world.set(&format!("curl-out.zone-{zone}"), found);
        for name in ["web", "shop", "new", "web-ui", "web-air", "web-docs"] {
            let none = r#"{"success":true,"result":[]}"#;
            apps.world
                .set(&format!("curl-out.record-{name}.{zone}"), none);
        }
    }
    apps
}

fn hold(record: &mut ServerFile, web: App, shop: bool) {
    record.apps.insert(app("web"), web);
    if shop {
        record.apps.insert(app("shop"), public_app(SHOP, true));
    }
}

/// That every address the applies of a run changed is one that `plan` names.
pub fn changed_no_more_than(plan: &Plan, changed: &str) {
    for addr in changed.lines() {
        let name = addr.split('"').nth(1).unwrap();
        let row = match addr.split('.').next().unwrap() {
            "tailscale_service" => Account::Tailscale,
            _ => Account::Cloudflare,
        };
        let its_own = addr.starts_with("cloudflare_dns_record") || row == Account::Tailscale;
        let shown = plan.steps.iter().any(|step| {
            let words = step.target.split([' ', ',', '(']);
            step.account == row && (!its_own || words.into_iter().any(|word| word == name))
        });
        assert!(
            shown,
            "an apply changed {addr}, which was not shown: {plan:?}"
        );
    }
}

impl Apps {
    pub fn web(&self) -> App {
        self.record().apps[&app("web")].clone()
    }

    /// The hosts the Internet reaches: those with a DNS record, for whether the tunnel still
    /// routes one of them is not for the record to rely on.
    pub fn hosts_up(&self) -> BTreeSet<String> {
        self.keys_in_net("cloudflare_dns_record")
    }

    /// Whether the Internet reaches `host`: it has its record and its route, and the connector
    /// runs.
    pub fn answers(&self, host: &str) -> bool {
        self.hosts_up().contains(host)
            && self.routes().iter().any(|routed| routed == host)
            && !self.world.recorded("connected").is_empty()
    }

    /// The private names that answer: there is a Service, or the server still serves one.
    pub fn names_up(&self) -> BTreeSet<String> {
        let served = self.world.recorded("served");
        let mut names = self.keys_in_net("tailscale_service");
        names.extend(served.lines().map(str::to_owned));
        names
    }

    fn keys_in_net(&self, kind: &str) -> BTreeSet<String> {
        let net = self.world.recorded("net");
        (net.lines().filter(|line| line.starts_with(kind)))
            .filter_map(|line| Some(line.split('"').nth(1)?.to_owned()))
            .collect()
    }

    pub fn has_a_tunnel(&self) -> bool {
        self.world.recorded("net").contains(super::TUNNEL)
    }

    /// The hosts the tunnel routes to an app.
    pub fn routes(&self) -> Vec<String> {
        let net = self.world.recorded("net");
        let route = net.lines().find_map(|line| line.strip_prefix(super::ROUTE));
        (route.unwrap_or_default().trim().split(','))
            .filter(|host| !host.is_empty())
            .map(str::to_owned)
            .collect()
    }

    /// That `web` is at `at` and nowhere else, by its record, the vendors and the server, and that
    /// all else of its entry is as it was.
    pub fn is_settled(&self, at: At, case: &str) {
        self.is_settled_with(at, &[], case);
    }

    /// The same, with `services` of `web`.
    pub fn is_settled_with(&self, at: At, services: &[Service], case: &str) {
        let web = web_with(at, services);
        let of_web = |names: BTreeSet<String>| -> Vec<String> {
            names.into_iter().filter(|n| n.starts_with("web")).collect()
        };
        let mut hosts: Vec<String> = web.hosts().map(ToString::to_string).collect();
        hosts.sort();
        assert_eq!(self.web(), web, "{case}: the record");
        assert_eq!(of_web(self.hosts_up()), hosts, "{case}: the hosts");
        let private = web.addresses().filter_map(|it| it.private);
        let mut names: Vec<String> = private.map(ToString::to_string).collect();
        names.sort();
        assert_eq!(of_web(self.names_up()), names, "{case}: the private names");
        let routed: BTreeSet<String> = self.routes().into_iter().collect();
        assert_eq!(routed, self.hosts_up(), "{case}: the tunnel's routes");
        let connected = !self.world.recorded("connected").is_empty();
        assert_eq!(connected, !routed.is_empty(), "{case}: the connector");
    }

    /// That nothing of `web` is left in the record, at the vendors or on the server, and that the
    /// tunnel serves the hosts that stay.
    pub fn is_without_web(&self, case: &str) {
        assert!(
            !self.record().apps.contains_key(&app("web")),
            "{case}: the record"
        );
        let mut up = self.hosts_up();
        up.extend(self.names_up());
        assert!(!up.iter().any(|n| n.starts_with("web")), "{case}: {up:?}");
        let routed: BTreeSet<String> = self.routes().into_iter().collect();
        assert_eq!(routed, self.hosts_up(), "{case}: the tunnel's routes");
        assert_eq!(self.has_a_tunnel(), !routed.is_empty(), "{case}: a tunnel");
        let connected = !self.world.recorded("connected").is_empty();
        assert_eq!(connected, !routed.is_empty(), "{case}: the connector");
        assert!(
            self.world.recorded("has-web").is_empty(),
            "{case}: its user"
        );
    }

    /// That the record names every address of `web` that answers.
    pub fn claims_all_that_is_up(&self, case: &str) {
        let web = self.web();
        for host in self.hosts_up().iter().filter(|h| h.starts_with("web")) {
            let named = web.hosts().any(|named| named.as_str() == host);
            assert!(named, "{case}: {host} answers");
        }
        for name in self.names_up().iter().filter(|n| n.starts_with("web")) {
            let named = (web.addresses().filter_map(|it| it.private)).any(|n| n.as_str() == name);
            assert!(named, "{case}: the private name {name} answers");
        }
    }
}
