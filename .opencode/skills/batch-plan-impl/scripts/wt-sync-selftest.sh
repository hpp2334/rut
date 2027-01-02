#!/usr/bin/env bash
# wt-sync-selftest — the proof of THE LOCK LAW: a slot is locked for as long
# as a session owns it and its lock names that owner; git's worktree lock IS
# the registry. It builds a throwaway origin + clone + slot (removed on exit)
# and asserts: status refuses before init -> init -> owner -> status (text and
# JSON) name the owner -> a second owner replaces the first -> a locked slot
# refuses `git worktree remove --force` -> unlock + remove succeeds.
#
# Runs on nothing but bash, git and node; needs no network and touches no
# real slot.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SYNC="$HERE/wt-sync.mjs"

fail() {
  echo "wt-sync self-test: FAILED — $*" >&2
  exit 1
}

T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT

# origin: a bare repo of one commit; main: its clone; the slot under main.
git init -q --initial-branch=main "$T/seed"
git -C "$T/seed" -c user.email=selftest@invalid -c user.name=selftest \
  commit -q --allow-empty -m seed
git clone -q --bare "$T/seed" "$T/origin"
git clone -q "$T/origin" "$T/main"
git -C "$T/main" push -q origin HEAD:refs/heads/batch-plan-impl/slug
WT="$T/main/.worktrees/slug/w1"
git -C "$T/main" worktree add -q --detach "$WT" HEAD

# status refuses a slot with no batch branch record.
if (cd "$WT" && node "$SYNC" status >/dev/null 2>&1); then
  fail "status must exit non-zero before init"
fi

node "$SYNC" init "$WT" batch-plan-impl/slug
node "$SYNC" owner "$WT" "Wave 1: Task 0A - session ses_test"

STATUS="$(cd "$WT" && node "$SYNC" status)"
grep -qx 'LOCKED: yes' <<<"$STATUS" || fail "status text misses 'LOCKED: yes'"
grep -qx 'OWNER: batch-plan-impl/slug - Wave 1: Task 0A - session ses_test' <<<"$STATUS" \
  || fail "status text misses the owner line"

JSON="$(cd "$WT" && node "$SYNC" status --json)"
grep -q '"locked":true' <<<"$JSON" || fail 'status --json misses "locked":true'
grep -q '"owner":"batch-plan-impl/slug - Wave 1: Task 0A - session ses_test"' <<<"$JSON" \
  || fail 'status --json misses the owner'

# a second owner replaces the first: the new reason is THE one OWNER line,
# the old reason is nowhere.
node "$SYNC" owner "$WT" "Wave 2: Task 1A - session ses_test2"
STATUS2="$(cd "$WT" && node "$SYNC" status)"
[ "$(grep -Fxc 'OWNER: batch-plan-impl/slug - Wave 2: Task 1A - session ses_test2' <<<"$STATUS2")" = 1 ] \
  || fail "the new owner is not the one OWNER line"
if grep -q 'Wave 1: Task 0A' <<<"$STATUS2"; then
  fail "the old owner is still reported"
fi

# a locked slot refuses removal, and git's registry carries the lock.
if git -C "$T/main" worktree remove --force "$WT" >/dev/null 2>&1; then
  fail "a locked slot must refuse: git worktree remove --force"
fi
PORCELAIN="$(git -C "$T/main" worktree list --porcelain)"
grep -q '^locked ' <<<"$PORCELAIN" || fail "the worktree registry does not show locked"

# the success path unlocks before removal.
git -C "$T/main" worktree unlock "$WT"
git -C "$T/main" worktree remove --force "$WT"
[ ! -e "$WT" ] || fail "the slot path survives worktree remove"

# the usage names the owner command.
if USAGE="$(node "$SYNC" owner 2>&1)"; then
  fail "bare owner must exit non-zero and print the usage"
fi
grep -q 'owner <worktree-path>' <<<"$USAGE" || fail "the usage misses the owner line"

echo "wt-sync self-test: ok"
