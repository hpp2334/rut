#!/usr/bin/env node
// wt-sync — the one landing procedure for batch-plan-impl worktrees.
//
// A batch worker lives in a LINKED git worktree (.worktrees/<slug>/w<k>) in
// detached HEAD on the shared batch branch. Nobody checks that branch out:
// the REMOTE branch is the one integration point. Every landing move is this
// script — never a hand-typed push:
//
//   node .opencode/skills/batch-plan-impl/scripts/wt-sync.mjs <command>
//
//   init <worktree-path> <branch>   orchestrator: record the batch branch
//   status [--json]                 LANDED / DIRTY / REBASING / AHEAD (fetches first)
//   push                            worker: replay own commits onto the branch tip,
//                                   fast-forward push (never a force), at most 5 attempts
//   land <message-file>             landing: squash-merge origin/<branch> into ONE
//                                   commit on top of origin/main
//   rebase-main                     landing: replay that one commit onto a main that moved
//   push-main                       landing: verify the one commit, push it to main
//
// Every command but `init` runs with the cwd inside the slot's worktree: the
// script finds the worktree from the cwd and refuses the main checkout.
//
// A replay/merge that conflicts exits 3 and lists the unmerged paths. The
// AGENT resolves them so both intents survive, `git add`s them, and runs the
// SAME command again — the script continues from where it stopped.
//
// Exit codes: 0 done | 1 usage/git error | 2 dirty worktree | 3 conflicts
//             4 the branch kept moving | 5 main moved (landing)

import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const EXIT = Object.freeze({
  done: 0,
  error: 1,
  dirty: 2,
  conflict: 3,
  branchMoved: 4,
  mainMoved: 5,
});
const PUSH_ATTEMPTS = 5;
const COMMANDS = ["init", "status", "push", "land", "rebase-main", "push-main"];

class Stop extends Error {
  constructor(message, code = EXIT.error) {
    super(message);
    this.code = code;
  }
}

const note = (text) => process.stderr.write(`wt-sync: ${text}\n`);
const passthrough = (text) => {
  if (text) process.stderr.write(`${text}\n`);
};
const yesNo = (value) => (value ? "yes" : "no");

// ---- git: one invocation, never through a shell ------------------------------
// A branch name or a message file is just an argument; a failure is loud and
// carries git's own output.

let slotDir; // the worktree every command runs in (undefined until located)
const state = { gitDir: "", branch: "" };

function git(args, { cwd = slotDir, check = true, what = "" } = {}) {
  const run = spawnSync("git", args, {
    cwd,
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
    env: { ...process.env, GIT_TERMINAL_PROMPT: "0", GIT_EDITOR: "true" },
    stdio: ["ignore", "pipe", "pipe"],
  });
  if (run.error) throw new Stop(`cannot run git: ${run.error.message}`);
  const stdout = (run.stdout ?? "").trimEnd();
  const output = `${run.stdout ?? ""}${run.stderr ?? ""}`.trimEnd();
  if (check && run.status !== 0) {
    throw new Stop(`${what || `git ${args.join(" ")}`} failed:\n${output}`);
  }
  return { code: run.status, stdout, output };
}

const rev = (ref) => git(["rev-parse", ref]).stdout;
const short = (ref) => git(["rev-parse", "--short", ref]).stdout;

function isAncestor(ancestor, descendant) {
  const run = git(["merge-base", "--is-ancestor", ancestor, descendant], {
    check: false,
  });
  if (run.code === 0) return true;
  if (run.code === 1) return false;
  throw new Stop(`git merge-base --is-ancestor failed:\n${run.output}`);
}

function isDirty() {
  return git(["status", "--porcelain"]).stdout !== "";
}

// A path inside this worktree's own git dir (rebase state, SQUASH_MSG).
function gitPath(name) {
  return resolve(slotDir, git(["rev-parse", "--git-path", name]).stdout);
}

function inRebase() {
  return existsSync(gitPath("rebase-merge")) || existsSync(gitPath("rebase-apply"));
}

function unmerged() {
  const out = git(["diff", "--name-only", "--diff-filter=U"]).stdout;
  return out === "" ? [] : out.split("\n");
}

function conflictStop(context, paths) {
  note(`CONFLICTS — ${context}:`);
  passthrough(paths.join("\n"));
  note(
    "resolve every listed path so BOTH intents survive, then: git add <those paths>  and run the same command again",
  );
  throw new Stop("", EXIT.conflict);
}

function refuseDirty(hint) {
  note(`DIRTY worktree — ${hint} first:`);
  passthrough(git(["status", "--short"]).stdout);
  throw new Stop("", EXIT.dirty);
}

function fetchBranch() {
  const name = branch();
  git(["fetch", "-q", "origin", name], { what: `fetch origin/${name} failed` });
}

// Continue a replay an earlier conflict stop left behind.
function continueReplay() {
  const run = git(["rebase", "--continue"], { check: false });
  if (run.code === 0) return;
  passthrough(run.output);
  const paths = unmerged();
  if (paths.length) conflictStop("the next replayed commit conflicts", paths);
  throw new Stop("git rebase --continue failed — run: git rebase --abort  and report");
}

// Did this push lose a race (the ref moved under it)? The only failure a retry
// can fix: hook declines, protected branches and permission refusals are NOT
// movement — they stop.
function moved(output) {
  return (
    /\[rejected\] \((fetch first|non-fast-forward|stale info)\)/.test(output) ||
    /\[remote rejected\] \(incorrect old value provided\)/.test(output)
  );
}

function branch() {
  if (!state.branch) {
    const file = join(state.gitDir, "rut-batch-branch");
    if (!existsSync(file)) {
      throw new Stop(
        "no batch branch recorded here — the orchestrator runs: wt-sync init <worktree> <branch>",
      );
    }
    state.branch = readFileSync(file, "utf8").trim();
    if (!state.branch) throw new Stop(`empty batch branch record: ${file}`);
  }
  return state.branch;
}

// The worktree kind of a directory: its own git dir, and whether it is the
// main checkout (git dir === common dir) rather than a linked worktree.
function worktreeKind(dir) {
  const probe = git(["rev-parse", "--show-toplevel"], { cwd: dir, check: false });
  if (probe.code !== 0) return null;
  const gitDir = realpathSync(
    git(["rev-parse", "--absolute-git-dir"], { cwd: probe.stdout }).stdout,
  );
  const commonDir = realpathSync(
    resolve(
      probe.stdout,
      git(["rev-parse", "--git-common-dir"], { cwd: probe.stdout }).stdout,
    ),
  );
  return { top: probe.stdout, gitDir, linked: gitDir !== commonDir };
}

function locateSlot() {
  const kind = worktreeKind(process.cwd());
  if (!kind) throw new Stop("not inside a git repository");
  if (!kind.linked) {
    throw new Stop(
      "this is the main checkout — batch work lives only in a linked worktree (.worktrees/<slug>/w<k>)",
    );
  }
  slotDir = kind.top;
  state.gitDir = kind.gitDir;
}

// ---- init: the only command that runs from anywhere --------------------------
function cmdInit(args) {
  if (args.length !== 2) return usage();
  const [worktree, branchName] = args;
  const dir = resolve(worktree);
  const kind = existsSync(dir) ? worktreeKind(dir) : null;
  if (!kind) throw new Stop(`not a git worktree: ${worktree}`);
  if (!kind.linked) {
    throw new Stop(
      `not a linked worktree: ${worktree} (a slot lives under .worktrees/<slug>/w<k>)`,
    );
  }
  writeFileSync(join(kind.gitDir, "rut-batch-branch"), `${branchName}\n`);
  note(`batch branch of ${worktree}: ${branchName}`);
  return EXIT.done;
}

// ---- status -------------------------------------------------------------------
function cmdStatus({ json }) {
  const name = branch();
  fetchBranch();
  const head = rev("HEAD");
  const tip = rev(`origin/${name}`);
  const dirty = isDirty();
  const rebasing = inRebase();
  const ahead = isAncestor(head, tip)
    ? 0
    : Number(git(["rev-list", "--count", `${tip}..${head}`]).stdout);
  const landed = !dirty && !rebasing && ahead === 0;
  const report = {
    worktree: slotDir,
    branch: name,
    head,
    tip,
    dirty,
    rebasing,
    ahead,
    landed,
  };
  if (json) {
    process.stdout.write(`${JSON.stringify(report)}\n`);
    return EXIT.done;
  }
  process.stdout.write(
    [
      `WORKTREE: ${report.worktree}`,
      `BRANCH: ${report.branch}`,
      `HEAD: ${report.head}`,
      `TIP: ${report.tip}`,
      `DIRTY: ${yesNo(dirty)}`,
      `REBASING: ${yesNo(rebasing)}`,
      `AHEAD: ${ahead}`,
      `LANDED: ${yesNo(landed)}`,
      "",
    ].join("\n"),
  );
  return EXIT.done;
}

// ---- push: a worker lands its commits on the shared branch -------------------
function cmdPush() {
  const name = branch();
  let attempt = 0;
  for (;;) {
    if (inRebase()) {
      const paths = unmerged();
      if (paths.length) {
        conflictStop(
          "an earlier replay stopped here and these paths are still unresolved",
          paths,
        );
      }
      note("continuing the stopped replay");
      continueReplay();
    }
    if (isDirty()) refuseDirty("commit or discard your changes");
    fetchBranch();
    const tip = rev(`origin/${name}`);
    if (!isAncestor(tip, "HEAD")) {
      note(`origin/${name} moved — replaying your commits onto ${tip}`);
      const run = git(["rebase", "--empty=drop", tip], { check: false });
      if (run.code !== 0) {
        passthrough(run.output);
        const paths = unmerged();
        if (paths.length) {
          conflictStop("a sibling landed changes to the same files first", paths);
        }
        throw new Stop("git rebase failed without conflicts — run: git rebase --abort  and report");
      }
    }
    if (rev("HEAD") === tip) {
      note(`nothing to push — HEAD carries no commit of its own over origin/${name}`);
      return EXIT.done;
    }
    attempt += 1;
    const push = git(["push", "--porcelain", "origin", `HEAD:refs/heads/${name}`], {
      check: false,
    });
    if (push.code === 0) {
      note(`LANDED ${short("HEAD")} -> origin/${name}`);
      return EXIT.done;
    }
    passthrough(push.output);
    if (!moved(push.output)) {
      throw new Stop("git push failed (not a race — reported above); nothing was forced");
    }
    if (attempt >= PUSH_ATTEMPTS) {
      throw new Stop(
        `origin/${name} kept moving through ${PUSH_ATTEMPTS} attempts — stop and report`,
        EXIT.branchMoved,
      );
    }
    note(`push rejected — a sibling landed first; retrying (${attempt}/${PUSH_ATTEMPTS})`);
  }
}

// ---- land: ONE squash commit over origin/main --------------------------------
function cmdLand(messageFile) {
  const name = branch();
  if (!existsSync(messageFile)) throw new Stop(`message file not found: ${messageFile}`);
  if (inRebase()) {
    throw new Stop(
      "a rebase is in progress — finish it (git rebase --continue) or git rebase --abort first",
    );
  }
  if (!existsSync(gitPath("SQUASH_MSG"))) {
    if (isDirty()) refuseDirty("the landing worktree must be clean");
    git(["fetch", "-q", "origin", "main", name], { what: "fetch failed" });
    if (rev("HEAD") !== rev("origin/main")) {
      // a clean detached worktree that merely lags main moves forward; anything
      // else is not ours to move
      if (!isAncestor("HEAD", "origin/main")) {
        throw new Stop(
          `this worktree must sit at origin/main (${short("origin/main")}); HEAD is ${short("HEAD")}`,
        );
      }
      note(`moving forward to origin/main (${short("origin/main")})`);
      git(["checkout", "-q", "--detach", "origin/main"], { what: "checkout failed" });
    }
    const merge = git(["merge", "--squash", `origin/${name}`], { check: false });
    if (merge.code !== 0) {
      passthrough(merge.output);
      conflictStop(`main and origin/${name} changed the same regions`, unmerged());
    }
  } else {
    const paths = unmerged();
    if (paths.length) conflictStop(`the squash-merge of origin/${name} stopped here`, paths);
    note("resuming the resolved squash-merge");
  }
  git(["commit", "-q", "-F", messageFile], {
    what: "git commit failed — nothing was pushed; the index still holds the squash",
  });
  note(`LANDED LOCALLY: ${short("HEAD")} is the one squash commit over origin/main`);
  note(
    "run the gates now (an integration fix is: edit, git add, git commit --amend --no-edit), then: wt-sync push-main",
  );
  return EXIT.done;
}

// ---- rebase-main: replay the landing commit onto a main that moved ----------
function cmdRebaseMain() {
  branch();
  let attempt = 0;
  for (;;) {
    if (inRebase()) {
      const paths = unmerged();
      if (paths.length) conflictStop("the replay onto origin/main stopped here", paths);
      note("continuing the stopped replay");
      continueReplay();
    }
    if (isDirty()) refuseDirty("commit or discard your changes");
    git(["fetch", "-q", "origin", "main"], { what: "fetch origin main failed" });
    const main = rev("origin/main");
    if (rev("HEAD") === main) {
      note("nothing to land — origin/main already carries this change");
      return EXIT.done;
    }
    if (git(["rev-parse", "HEAD^"], { check: false }).stdout === main) {
      note("already the one commit over origin/main — run the gates, then: wt-sync push-main");
      return EXIT.done;
    }
    attempt += 1;
    if (attempt > PUSH_ATTEMPTS) {
      throw new Stop(
        `origin/main kept moving through ${PUSH_ATTEMPTS} attempts — stop and report`,
        EXIT.mainMoved,
      );
    }
    note(`replaying the landing commit onto origin/main (${short("origin/main")})`);
    const run = git(["rebase", "--empty=drop", main], { check: false });
    if (run.code !== 0) {
      passthrough(run.output);
      const paths = unmerged();
      if (paths.length) {
        conflictStop("main and the landing commit changed the same regions", paths);
      }
      throw new Stop("git rebase failed without conflicts — run: git rebase --abort  and report");
    }
  }
}

// ---- push-main: the verified fast-forward of main ----------------------------
function cmdPushMain() {
  branch();
  if (inRebase()) {
    throw new Stop(
      "a rebase is in progress — finish it (git rebase --continue) or git rebase --abort first",
    );
  }
  if (isDirty()) refuseDirty("commit the fix (git commit --amend --no-edit) or discard it");
  git(["fetch", "-q", "origin", "main"], { what: "fetch origin main failed" });
  const main = rev("origin/main");
  const count = Number(git(["rev-list", "--count", `${main}..HEAD`]).stdout);
  if (count === 0) {
    note("nothing to push — HEAD is already on origin/main");
    return EXIT.done;
  }
  if (count !== 1) {
    passthrough(git(["log", "--oneline", `${main}..HEAD`]).stdout);
    const landing = rev(`HEAD~${count - 1}`);
    throw new Stop(
      `HEAD must be exactly ONE commit over origin/main (found ${count}) — fold the rest into the landing commit: git reset --soft origin/main && git commit -C ${landing}`,
    );
  }
  if (rev("HEAD^") !== main) {
    note(
      "main moved since the landing commit was cut — run: wt-sync rebase-main  (resolve conflicts so both intents survive, re-run the gates), then: wt-sync push-main",
    );
    return EXIT.mainMoved;
  }
  const push = git(["push", "--porcelain", "origin", "HEAD:refs/heads/main"], {
    check: false,
  });
  if (push.code === 0) {
    note(
      `ON MAIN: ${short("HEAD")} is origin/main — the orchestrator fast-forwards the main checkout`,
    );
    return EXIT.done;
  }
  passthrough(push.output);
  if (!moved(push.output)) {
    throw new Stop("git push to main failed (not a race — reported above); nothing was forced");
  }
  note(
    "main moved under the push — run: wt-sync rebase-main  (resolve conflicts so both intents survive, re-run the gates), then: wt-sync push-main",
  );
  return EXIT.mainMoved;
}

// ---- entry --------------------------------------------------------------------
function usage() {
  const lines = readFileSync(fileURLToPath(import.meta.url), "utf8").split("\n");
  const header = [];
  for (const line of lines.slice(1)) {
    if (!line.startsWith("//")) break;
    header.push(line.replace(/^\/\/ ?/, ""));
  }
  process.stderr.write(`${header.join("\n")}\n`);
  return EXIT.error;
}

function main(argv) {
  const [command, ...args] = argv;
  const extra = args.filter((arg) => arg !== "--json");
  switch (command) {
    case "init":
      return cmdInit(args);
    case "status":
      if (extra.length) return usage();
      locateSlot();
      return cmdStatus({ json: args.includes("--json") });
    case "push":
    case "rebase-main":
    case "push-main":
      if (args.length) return usage();
      locateSlot();
      return { push: cmdPush, "rebase-main": cmdRebaseMain, "push-main": cmdPushMain }[command]();
    case "land":
      if (args.length !== 1) return usage();
      locateSlot();
      return cmdLand(resolve(args[0]));
    default:
      return usage();
  }
}

try {
  process.exitCode = main(process.argv.slice(2));
} catch (error) {
  if (!(error instanceof Stop)) throw error;
  if (error.message) note(error.message);
  process.exitCode = error.code;
}
