//! The machine behind a stand-in `ssh`: what `drydock-server system` answers, and the restart.
//! Up to date unless a knob says otherwise (`World::set`):
//! - `tailscale-installed`: the installed version; `PINNED` when none;
//! - `package-list`: what `system packages` answers;
//! - `unmet` and `restart-due`: the JSON lists of packages the status names;
//! - `old-program`: the program does not know `system`;
//! - `going`: how an update goes on, a line for each look at it: `offline`, or the stage of the
//!   packages, the one of Tailscale, and why. `waiting` stays until the word comes, or for 10
//!   looks, after which the old version is put back; the last line stays;
//! - `under-way`: the version an update that has not ended moves to;
//! - `start-unheard`: the first `system start` starts it, and its answer is lost;
//! - `lock-taken`: another run holds the server's lock;
//! - `after-reboot`: how a restarted machine comes back, a line for each look: `offline`, `same`
//!   (still the old boot) or `new`.
//!
//! What changes the machine is a line of `system-calls`: `start <version>`, `keep <version>`,
//! `reboot`.

/// The version main's pin names in a test, released long enough ago.
pub const PINNED: &str = "1.900.2";

pub fn pins(version: &str, released: &str) -> String {
    format!(r#"[{{"name":"tailscale_package","version":"{version}","released":"{released}"}}]"#)
}

pub const SYSTEM: &str = r#"#!/bin/sh
d=${0%/*}; asked=$1
unreachable() { echo "ssh: connect to host orchard port 22: Operation timed out" >&2; exit 255; }
# The first line of a file, which goes unless it is the last.
next() {
    line=$(sed -n 1p "$d/$1" 2>/dev/null)
    [ "$(grep -c '' "$d/$1" 2>/dev/null)" -gt 1 ] && [ "${line#*waiting}" = "$line" ] && drop "$1"
    echo "$line"
}
drop() { sed 1d "$d/$1" >"$d/$1.next"; mv "$d/$1.next" "$d/$1"; }
quoted() { [ -n "$1" ] && printf '"%s"' "$1" || printf null; }
case $asked in *"system start"*|*"systemctl reboot"*) [ -e "$d/lock-taken" ] && exit 99 ;; esac
case $asked in *"drydock-server system"*) [ -e "$d/old-program" ] && { echo "usage: drydock-server" >&2; exit 2; } ;; esac
case $asked in
*boot_id*)
    [ -e "$d/coming-back" ] || { echo boot-1; exit 0; }
    case $(next coming-back) in offline) unreachable ;; new) echo boot-2 ;; *) echo boot-1 ;; esac ;;
*"systemctl reboot"*)
    echo reboot >>"$d/system-calls"
    mv "$d/after-reboot" "$d/coming-back" 2>/dev/null
    exit 255 ;;
*"system packages"*)
    cat "$d/package-list" 2>/dev/null || echo '{"version":1,"packages":[],"unfinished":false,"blocked_by":[],"stale":null}' ;;
*"system start"*)
    to=${asked##* }
    [ -e "$d/under-way" ] || { echo "start $to" >>"$d/system-calls"; echo "$to" >"$d/under-way"; }
    [ -e "$d/start-unheard" ] && { rm "$d/start-unheard"; unreachable; }
    echo "tailscale $to: started" ;;
*"system keep"*)
    echo "keep ${asked##* }" >>"$d/system-calls"
    drop going
    echo "tailscale ${asked##* } is kept" ;;
*"system status"*)
    now=$(cat "$d/tailscale-installed" 2>/dev/null || echo 1.900.2)
    # The steps of the last update stay on record once it has ended.
    ubuntu=$(sed -n 1p "$d/last-steps" 2>/dev/null) tailscale=$(sed -n 2p "$d/last-steps" 2>/dev/null)
    if [ -e "$d/under-way" ]; then
        to=$(cat "$d/under-way")
        line=$(next going)
        [ "$line" = offline ] && unreachable
        # Nobody's word for 10 looks.
        case $line in *waiting*)
            echo >>"$d/waited"
            [ "$(grep -c '' "$d/waited")" -lt 10 ] || line="${line%% *} restored drydock did not log in again" ;;
        esac
        set -- $line; u=$1 t=$2; [ $# -gt 2 ] && shift 2 || set --
        ubuntu="{\"stage\":\"$u\",\"why\":$([ "$u" = failed ] && quoted "$*" || echo null)}"
        tailscale="{\"to\":\"$to\",\"from\":\"$now\",\"stage\":\"$t\",\"why\":$([ "$u" = failed ] && echo null || quoted "$*")}"
        case $t in updated) now=$to; echo "$to" >"$d/tailscale-installed" ;; esac
        case $t in updated|unchanged|newer|restored|failed) rm "$d/under-way"; printf '%s\n%s\n' "$ubuntu" "$tailscale" >"$d/last-steps" ;; esac
    fi
    due=false; [ -e "$d/restart-due" ] && due=true
    printf '{"version":1,"restart":{"due":%s,"packages":%s},"unmet":%s,"tailscale_version":"%s","ubuntu":%s,"tailscale":%s}\n' \
        "$due" "$(cat "$d/restart-due" 2>/dev/null || echo '[]')" "$(cat "$d/unmet" 2>/dev/null || echo '[]')" "$now" "${ubuntu:-null}" "${tailscale:-null}" ;;
esac
"#;
