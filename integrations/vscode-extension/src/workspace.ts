// the workspace index — the wasm face's fs scan (the CLI's install
// lane walks the same shape): every `**/src/**/*.rut` under the
// workspace folders indexes into the SAME `defs` store the dep walk
// fills, each file stamped by its OWNING project — the nearest
// enclosing `rut.jsonc` dir — with its RECORD (the path relative to
// the owner's `src/` shell), so one folder can carry several nested
// projects (the folder root need not be a project at all).

import * as path from 'node:path';
import * as vscode from 'vscode';
import { IGNORED, MANIFEST_NAME, MAX_WORKSPACE_FILES } from './constants';
import { mergeProjectDirs, ownerDir, stripSrcShell } from './ownership';
import { readFileNullable } from './util';
import { isEnvelope, type RutLsp } from './wasm';

// one discovered rut project: its manifest dir + the pkg name the
// manifest parses to (an unnamed manifest rides the dir's basename —
// the walk's own derivation; a broken one is no project at all)
export interface ProjectDir {
    dir: vscode.Uri;
    pkg: string;
}

// the parsed pkg names, memoized per manifest dir — discovery and the
// ownership walk re-ask the same dirs on every re-index. Invalidated
// wholesale (`invalidateProjects`) on the manifest watchers and the
// folder-change hook: a manifest landing, changing, or deleting
// re-shapes the project set.
const pkgCache = new Map<string, string | null>();

export function invalidateProjects(): void {
    pkgCache.clear();
}

// the dir's pkg name — `null` when there is no manifest or a broken
// one (memoized; the parse rides the wasm)
async function pkgOf(rut: RutLsp, dir: vscode.Uri): Promise<string | null> {
    const cached = pkgCache.get(dir.fsPath);
    if (cached !== undefined) {
        return cached;
    }
    const bytes = await readFileNullable(vscode.Uri.joinPath(dir, MANIFEST_NAME));
    let pkg: string | null = null;
    if (bytes !== null) {
        const table = await rut.parseManifest(new TextDecoder().decode(bytes));
        if (!isEnvelope(table)) {
            pkg = table.name ?? path.basename(dir.fsPath);
        }
    }
    pkgCache.set(dir.fsPath, pkg);
    return pkg;
}

// every rut project dir the editor can see: each workspace folder
// whose root carries a manifest, plus every `**/rut.jsonc` the scan
// finds (the shared ignore set — target/, node_modules/, .git/,
// dot-dirs are never projects). Sibling projects never shadow each
// other: each entry owns its own tree, at any nesting depth.
export async function discoverProjects(rut: RutLsp): Promise<ProjectDir[]> {
    const found = await vscode.workspace.findFiles(
        `**/${MANIFEST_NAME}`,
        IGNORED,
        MAX_WORKSPACE_FILES,
    );
    const out: ProjectDir[] = [];
    for (const fsPath of mergeProjectDirs(
        (vscode.workspace.workspaceFolders ?? []).map((f) => f.uri.fsPath),
        found.map((f) => path.dirname(f.fsPath)),
    )) {
        const dir = vscode.Uri.file(fsPath);
        const pkg = await pkgOf(rut, dir);
        if (pkg !== null) {
            out.push({ dir, pkg });
        }
    }
    return out;
}

export async function indexWorkspace(rut: RutLsp): Promise<void> {
    const files = await vscode.workspace.findFiles('**/src/**/*.rut', IGNORED, MAX_WORKSPACE_FILES);
    const dec = new TextDecoder();
    const owners = new Map((await discoverProjects(rut)).map((p) => [p.dir.fsPath, p.pkg]));
    const projectDirs = new Set(owners.keys());
    for (const file of files) {
        const bytes = await vscode.workspace.fs.readFile(file);
        const folder = vscode.workspace.getWorkspaceFolder(file)?.uri;
        // the file's OWNING project stamps it: the record is the path
        // relative to the OWNER's `src/` shell (`src/index.rut` is the
        // root record `index.rut`, `src/a/b.rut` the child `a/b.rut`)
        // — the position-path tier's data. A file with no owner, or
        // one whose owner-relative path never enters a `src/` shell,
        // stays the plain unstamped shape (the dep walk re-stamps the
        // deps it mounts anyway).
        const ownerFs = folder ? ownerDir(folder.fsPath, file.fsPath, projectDirs) : null;
        const pkg = ownerFs ? (owners.get(ownerFs) ?? null) : null;
        const rel =
            ownerFs === null
                ? null
                : `/${path.relative(ownerFs, file.fsPath).split(path.sep).join('/')}`;
        const record = rel === null ? undefined : stripSrcShell(rel);
        // indexFile replaces per origin — re-indexing is replace-by-origin
        await rut.indexFile(file.toString(), dec.decode(bytes), pkg ?? undefined, record);
    }
}
