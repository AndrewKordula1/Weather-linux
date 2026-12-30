#!/usr/bin/env bash
# Weather check: one command that runs the whole gate and prints
# one verdict. Logs go to files; only failures and the summary
# reach the terminal, so a green run costs a glance and a red one
# shows its evidence.
#
#   ./check.sh           greps + clippy + full tests
#   ./check.sh --fast    greps + compile only (no clippy, no tests)
#   ./check.sh --greps   greps only, no cargo at all
#
# Exit 0 only if everything that ran passed.
#
# This gate is Arch-authoritative: the pinned bindings (gtk4
# 0.11/v4_24, libadwaita 0.9/v1_10) need system GTK 4.24 and
# libadwaita 1.10 to compile, which the dev VM's libraries predate.
# Run it on the owner's Arch; a VM run fails at the build for
# environmental reasons and proves nothing.
#
# Deliberately NOT here:
#   rustfmt      this tree is hand-formatted; a formatter gate
#                would be red forever and teach nobody anything.
#   --locked     the lockfile is regenerated on the first build
#                after any pin change (the 2026-12-29 crate
#                upgrade, for one); this gate's job is warnings
#                and tests, not lock reproducibility.
#   clicking     nothing here opens the app, and nothing here can
#                prove the search dropdown keeps the keyboard on
#                the owner's Wayland session — that was the bug
#                the in-window dropdown exists to avoid, and his
#                click on his machine is still that check.

set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT" || exit 1

# A non-login shell may not carry ~/.cargo/bin on PATH; meet both
# where they are.
if ! command -v cargo >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
    PATH="$HOME/.cargo/bin:$PATH"
fi

MODE=full
case "${1:-}" in
    "") ;;
    --fast)  MODE=fast ;;
    --greps) MODE=greps ;;
    -h|--help) sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "usage: ./check.sh [--fast|--greps]" >&2; exit 2 ;;
esac

FAILED=()
WARNED=()
LOGDIR="$(mktemp -d "${TMPDIR:-/tmp}/weather-check.XXXXXX")"
START=$SECONDS

pass() { printf '  PASS  %s\n' "$1"; }
fail() { printf '  FAIL  %s\n' "$1"; FAILED+=("$1"); }
warn() { printf '  warn  %s\n' "$1"; WARNED+=("$1"); }
note() { printf '        %s\n' "$1"; }
head2() { printf '\n== %s\n' "$1"; }

# One grep, its exit code read. grep says three things: 0 found,
# 1 not found, 2+ it never really ran. Reading empty output as a
# pass makes the third answer green, so an errored grep fails the
# check by name. (Same lesson as KordChat's audit H-C3.)
HITS=""
grep_checked() {
    local label=$1; shift
    local rc=0
    HITS="$(grep "$@" 2>"$LOGDIR/grep.err")" || rc=$?
    if [ "$rc" -gt 1 ]; then
        fail "$label (the grep itself errored, so nothing was checked)"
        sed 's/^/          /' "$LOGDIR/grep.err" | head -5
        HITS=""
        return 1
    fi
    return 0
}

# A grep that must find nothing. Hits are printed as evidence.
none() {
    local label=$1; shift
    grep_checked "$label" -rn "$@" || return 0
    if [ -z "$HITS" ]; then pass "$label"
    else fail "$label"; printf '%s\n' "$HITS" | sed -n '1,20s/^/          /p'; fi
}

# ---------------------------------------------------------------- shell
head2 "This script"
if bash -n check.sh; then pass "bash -n check.sh"
else fail "bash -n check.sh"; fi
if command -v shellcheck >/dev/null 2>&1; then
    if shellcheck --severity=warning check.sh > "$LOGDIR/shellcheck.log" 2>&1; then
        pass "shellcheck check.sh"
    else
        fail "shellcheck check.sh"
        sed 's/^/          /' "$LOGDIR/shellcheck.log" | head -20
    fi
else
    warn "shellcheck not installed; check.sh itself went unlinted"
fi

# ---------------------------------------------------------------- greps
head2 "Scars (greps)"

none "no dbg! / todo! / unimplemented!" \
    -E '\b(dbg|todo|unimplemented)!\(' --include='*.rs' src

# Licence: GPL-3.0-or-later, in the manifest and the LICENSE file.
if grep -q '^license = "GPL-3.0-or-later"' Cargo.toml \
   && grep -q 'GNU GENERAL PUBLIC LICENSE' LICENSE \
   && grep -q 'Version 3' LICENSE; then
    pass "licence chain (Cargo.toml, LICENSE)"
else
    fail "licence chain (Cargo.toml, LICENSE)"
fi

# The dependency floor (the owner's latest-crates rule,
# 2026-12-28): the newest gtk4/libadwaita bindings with the
# highest version features the installed system libraries
# satisfy. The old gtk4 0.9 + libadwaita 0.7 scaffold block
# survived for years by being copied from project to project;
# this grep is what stops it silently coming back here. Raising
# the pins means raising this check in the same change.
if grep -q 'gtk4 = { version = "0.11", features = \["v4_24"\] }' Cargo.toml \
   && grep -q 'libadwaita = { version = "0.9", features = \["v1_10"\] }' Cargo.toml; then
    pass "dependency floor (gtk4 0.11/v4_24, libadwaita 0.9/v1_10)"
else
    fail "dependency floor (gtk4 0.11/v4_24, libadwaita 0.9/v1_10)"
fi

# The search dropdown stays an in-window panel (settled
# 2026-12-15): the results live in a GtkRevealer floated over the
# sidebar by a GtkOverlay, both built in build_ui in main.rs.
# There must never be a GtkPopover in the search path again — a
# popover takes a compositor-level grab on Wayland and stole the
# keyboard mid-typing on the owner's session, even with its
# contents unfocusable. The case-sensitive Popover grep covers
# the whole src tree: the CSS theme colour (@popover_bg_color)
# and prose comments use lowercase and do not match.
if grep -q 'gtk4::Revealer::builder()' src/main.rs \
   && grep -q 'gtk4::Overlay::new()' src/main.rs \
   && grep -q 'sidebar_overlay.add_overlay(&results_revealer)' src/main.rs; then
    pass "search results panel is built as an in-window overlay"
else
    fail "search results panel is built as an in-window overlay"
fi
none "no GtkPopover anywhere in src" \
    'Popover' --include='*.rs' src

# The sidebar temperature cache (fixed 2026-12-16): rebuilt rows
# are pre-filled from the last-known (glyph, temp) per place, so
# clicking a city does not blank the sidebar temperatures until
# the next refresh lands. Both halves are load-bearing — the
# write in refresh_sidebar_temps and the pre-fill read in
# render_places; lose either and the temps vanish on click again.
if grep -q 'sidebar_cache.get(&p.id)' src/main.rs \
   && grep -A1 'ui.sidebar_cache$' src/main.rs | grep 'insert(id,' >/dev/null; then
    pass "sidebar rows still pre-fill from the temperature cache"
else
    fail "sidebar rows still pre-fill from the temperature cache"
fi

# One application ID, and the launcher file named after it. A
# launcher whose filename differs from the GApplication ID makes
# GNOME show a separate dock entry with no icon (the 2026-12-15
# rounds on this project's own builds).
if grep -q 'application_id("com.andrewkordula.weather.gtk")' src/main.rs \
   && [ -f com.andrewkordula.weather.gtk.desktop ]; then
    pass "application ID matches its launcher filename"
else
    fail "application ID matches its launcher filename"
fi

# Upload hygiene (Andrew, standing rule 2026-12-17): real
# credential shapes, and credentials assigned to names that say
# so. File names only (-l): a check that prints the secret it
# found has done half the leak itself.
CRED_SHAPES='ghp_[A-Za-z0-9]{20,}|gho_[A-Za-z0-9]{20,}|ghu_[A-Za-z0-9]{20,}|ghs_[A-Za-z0-9]{20,}|ghr_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|glpat-[A-Za-z0-9_-]{15,}|tskey-[A-Za-z0-9-]{10,}|AKIA[0-9A-Z]{16}|BEGIN [A-Z ]*PRIVATE KEY|xox[baprs]-[A-Za-z0-9-]{10,}|sk-[A-Za-z0-9]{32,}|Bearer [A-Za-z0-9._~+/=-]{20,}|eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}'
none "no credential-shaped strings anywhere in the tree" \
    -Il -E "$CRED_SHAPES" \
    --exclude-dir=target --exclude-dir=.git .
none "no credential assigned to a name that says so" \
    -Ili -E '(token|secret|passwd|password|api[_-]?key|auth)"?[[:space:]]*[:=][[:space:]]*"[A-Za-z0-9+/_=-]{20,}"' \
    --exclude-dir=target --exclude-dir=.git .

# His machines are not part of the app. The names are split where
# they are written here, or this script would be the one file
# carrying them into an upload.
PRIVATE_NAMES='/home/and''rew([^A-Za-z0-9_-]|$)|andrew-arch''linux|taild6''c624'
none "no private paths or hostnames anywhere in the tree" \
    -Il -E "$PRIVATE_NAMES" \
    --exclude-dir=target --exclude-dir=.git .

# Credential files by name, at any depth.
cred="$(find . -not -path './target/*' -not -path './.git/*' \
    \( -name 'tokens.txt' -o -name '*.token' -o -name '*.pem' \
       -o -name '*.key' -o -name '*.p12' -o -name '*.pfx' \
       -o -name '.env' -o -name '.env.*' -o -name '.netrc' \
       -o -name 'id_ed25519*' -o -name 'id_rsa*' \) -print | head -20)"
if [ -z "$cred" ]; then pass "no credential files in the tree"
else fail "no credential files in the tree"; printf '%s\n' "$cred" | sed 's/^/          /'; fi

# ---------------------------------------------------------------- cargo
run_cargo() {  # $1 label, $2 logname, rest: command
    local label=$1 log=$2; shift 2
    local t=$SECONDS
    printf '  ....  %s\n' "$label"
    if "$@" > "$LOGDIR/$log" 2>&1; then
        pass "$label  ($((SECONDS - t))s)"
        return 0
    fi
    fail "$label  ($((SECONDS - t))s)"
    note "last 60 lines; full log: $LOGDIR/$log"
    tail -60 "$LOGDIR/$log" | sed 's/^/          /'
    return 1
}

# cargo check takes no trailing rustc flags; cargo replays cached
# warnings, so reading the log is the same gate for less time.
run_compile() {  # $1 label, rest: command
    local label=$1; shift
    if run_cargo "$label" check.log "$@"; then
        if grep -qE '^(warning|error)(\[|:)' "$LOGDIR/check.log"; then
            FAILED+=("$label: warnings in the log")
            printf '  FAIL  %s\n' "$label: warnings in the log"
            grep -E '^(warning|error)' "$LOGDIR/check.log" | head -20 | sed 's/^/          /'
        fi
    fi
}

if [ "$MODE" != greps ]; then
    if ! command -v cargo >/dev/null 2>&1; then
        head2 "Cargo"
        fail "cargo is on PATH"
    elif [ "$MODE" = fast ]; then
        head2 "Compile (--fast: no clippy, no tests)"
        run_compile "cargo check --all-targets, no warnings" \
            cargo check --all-targets
    else
        head2 "Clippy"
        if cargo clippy --version >/dev/null 2>&1; then
            run_cargo "clippy --all-targets, warnings are errors" clippy.log \
                cargo clippy --all-targets -- -D warnings
        else
            # A failure, not a warning: the full check is the one
            # whose ALL CHECKS PASSED people quote, and clippy
            # quietly absent would make that sentence mean less.
            fail "clippy is installed (the full check does not pass without it)"
            note "rustup component add clippy, or ./check.sh --fast and say so"
            run_compile "cargo check --all-targets, no warnings" \
                cargo check --all-targets
        fi

        head2 "Tests"
        if run_cargo "cargo test" test.log \
                cargo test; then
            grep -E '^test result:' "$LOGDIR/test.log" | sed 's/^/        /'
            total="$(grep -E '^test result: ok\.' "$LOGDIR/test.log" \
                | sed -E 's/.*ok\. ([0-9]+) passed.*/\1/' \
                | awk '{s += $1} END {print s + 0}')"
            note "$total tests passed in total"
            # A floor: a suite can shrink quietly -- a test file
            # dropped from a mod list, a cfg that ate a module --
            # and every other line stays green about what is left.
            # 0 is the floor set 2026-12-29, in the change that
            # gave this tree its first gate: the tree has never
            # had tests (no #[test] in src, no tests/ directory),
            # counted from the source the same day. The section
            # still runs, so the build is exercised and the count
            # is printed; the floor only moves up, in the same
            # change that adds the first tests; lowering it means
            # saying which tests went and why, here.
            if [ "$total" -ge 0 ]; then
                pass "the suite is still whole ($total tests, floor 0)"
            else
                fail "the suite is still whole ($total tests, floor 0)"
                note "tests went missing somewhere -- a mod list, a cfg, a file"
            fi
        fi
    fi
fi

# -------------------------------------------------------------- summary
head2 "Summary"
printf '  mode: %s    time: %ss\n' "$MODE" "$((SECONDS - START))"
if [ "${#WARNED[@]}" -gt 0 ]; then
    printf '  %s warning(s):\n' "${#WARNED[@]}"
    printf '    - %s\n' "${WARNED[@]}"
fi
if [ "${#FAILED[@]}" -eq 0 ]; then
    echo "  ALL CHECKS PASSED"
    [ "$MODE" = full ] && echo "  Still unproven here: Wayland — the search dropdown keeping the keyboard on the owner's session is his click to prove, not this gate's."
    rm -rf "$LOGDIR"
    exit 0
fi
printf '  %s FAILURE(S):\n' "${#FAILED[@]}"
printf '    - %s\n' "${FAILED[@]}"
echo "  logs: $LOGDIR"
exit 1
