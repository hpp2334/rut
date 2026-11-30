// the eleven language-feature providers — each a thin body over the
// wasm's query: pull the answer, map it onto vscode values (mapping.ts),
// hand it back. Every binding call is an async RPC bridge (the actor
// seam), so every provider is async — VS Code's ProviderResult accepts
// Thenables. VS Code owns scheduling; the debounce lives in
// extension.ts's diagnostics lane.

import * as vscode from 'vscode';
import { SELECTOR } from './constants';
import {
    resolveLocations,
    toCodeAction,
    toCompletionItem,
    toInlayHint,
    toRange,
    toSignatureHelp,
    toSymbol,
    toTargetUri,
} from './mapping';
import { analyzeDoc } from './util';
import { decodeTokens, type RutLsp } from './wasm';

export async function registerSemanticTokens(rut: RutLsp): Promise<vscode.Disposable> {
    const legend = new vscode.SemanticTokensLegend(await rut.legend(), []);
    return vscode.languages.registerDocumentSemanticTokensProvider(
        SELECTOR,
        {
            async provideDocumentSemanticTokens(
                doc: vscode.TextDocument,
            ): Promise<vscode.SemanticTokens> {
                const data = (await analyzeDoc(rut, doc)).tokens.data;
                const builder = new vscode.SemanticTokensBuilder(legend);
                // decode the LSP delta encoding into the builder's absolute slots
                // (one decoder for every host — the binding owns the wire)
                for (const token of decodeTokens(data)) {
                    builder.push(token.line, token.start, token.length, token.type);
                }
                return builder.build();
            },
        },
        legend,
    );
}

export function registerDocumentSymbols(rut: RutLsp): vscode.Disposable {
    return vscode.languages.registerDocumentSymbolProvider(SELECTOR, {
        async provideDocumentSymbols(doc: vscode.TextDocument): Promise<vscode.DocumentSymbol[]> {
            return (await analyzeDoc(rut, doc)).symbols.map(toSymbol);
        },
    });
}

export function registerHover(rut: RutLsp): vscode.Disposable {
    return vscode.languages.registerHoverProvider(SELECTOR, {
        async provideHover(
            doc: vscode.TextDocument,
            position: vscode.Position,
        ): Promise<vscode.Hover | undefined> {
            const h = await rut.hover(doc.uri.toString(), position.line, position.character);
            if (!h) {
                return undefined;
            }
            return new vscode.Hover(
                new vscode.MarkdownString(h.contents.value),
                h.range ? toRange(h.range) : undefined,
            );
        },
    });
}

export function registerCompletion(rut: RutLsp): vscode.Disposable {
    return vscode.languages.registerCompletionItemProvider(
        SELECTOR,
        {
            async provideCompletionItems(
                doc: vscode.TextDocument,
                position: vscode.Position,
            ): Promise<vscode.CompletionItem[]> {
                // the CURRENT text rides the request (the doc-sync entry):
                // completion fires on the keystroke while the analyze lane
                // debounces ~200 ms — the stored doc may still be short the `.`
                // this very request is about
                return (
                    await rut.complete(
                        doc.uri.toString(),
                        position.line,
                        position.character,
                        doc.getText(),
                    )
                ).map(toCompletionItem);
            },
        },
        '.', // trigger: member completion after a receiver dot
        ':', // trigger: the `::` tiers (module members, enum members,
        // namespace statics, associated fns) and the type tier at an
        // annotation boundary (`let x: ⏐`), both on the colon key
        '{', // trigger: the brace form of a use (`use pouch::{ ⏐`)
    );
}

// ctrl+click / F12 — the wasm definition query, targets resolved to
// real URIs (the core prelude's jumps carry repo-relative paths into
// the true rut/ sources; dep-lane targets land in the store's
// mounted files)
export function registerDefinition(rut: RutLsp): vscode.Disposable {
    return vscode.languages.registerDefinitionProvider(SELECTOR, {
        async provideDefinition(
            doc: vscode.TextDocument,
            position: vscode.Position,
        ): Promise<vscode.Location[]> {
            return resolveLocations(
                await rut.definition(doc.uri.toString(), position.line, position.character),
                doc.uri.toString(),
            );
        },
    });
}

export function registerTypeDefinition(rut: RutLsp): vscode.Disposable {
    return vscode.languages.registerTypeDefinitionProvider(SELECTOR, {
        async provideTypeDefinition(
            doc: vscode.TextDocument,
            position: vscode.Position,
        ): Promise<vscode.Location[]> {
            return resolveLocations(
                await rut.typeDefinition(doc.uri.toString(), position.line, position.character),
                doc.uri.toString(),
            );
        },
    });
}

// the inline inference display — the wasm core supplies position +
// label + the colon (type hints after unannotated bindings, param
// names before exact-arity call args); VS Code renders the dotted
// decoration and `editor.inlayHints` toggles it
export function registerInlayHints(rut: RutLsp): vscode.Disposable {
    return vscode.languages.registerInlayHintsProvider(SELECTOR, {
        async provideInlayHints(
            doc: vscode.TextDocument,
            range: vscode.Range,
        ): Promise<vscode.InlayHint[]> {
            return (await rut.inlayHint(doc.uri.toString(), range.start, range.end)).map(
                toInlayHint,
            );
        },
    });
}

// Shift+F12 / Find All References — the wasm references query (the
// definition index read backwards); the LSP includeDeclaration toggle
// rides the vscode ReferenceContext through
export function registerReferences(rut: RutLsp): vscode.Disposable {
    return vscode.languages.registerReferenceProvider(SELECTOR, {
        async provideReferences(
            doc: vscode.TextDocument,
            position: vscode.Position,
            context: vscode.ReferenceContext,
        ): Promise<vscode.Location[]> {
            return resolveLocations(
                await rut.references(
                    doc.uri.toString(),
                    position.line,
                    position.character,
                    context.includeDeclaration,
                ),
                doc.uri.toString(),
            );
        },
    });
}

// F2 — rename. The core answers the walk's own edit rows beside the
// declaration's existing spelling, or a one-line rejection. The write
// lane is the HOST's: this body builds the ONE WorkspaceEdit, verifies
// each target's CURRENT text still spells the old name, and returns it
// — nothing in the crate writes, and the extension still never writes
// files itself (the editor applies the edit).
//
// Freshness is textual by design: one drifted target aborts the whole
// rename (never a half-renamed world). Residual limit: a CLOSED file
// changed externally in a way that keeps the identical ident at the
// identical range cannot be detected here — the rename preview is the
// human gate; lifting it needs a source-file re-index lane.
export function registerRename(rut: RutLsp): vscode.Disposable {
    const provider = {
        async prepareRename(
            doc: vscode.TextDocument,
            position: vscode.Position,
        ): Promise<{ range: vscode.Range; placeholder: string } | undefined> {
            // the CURRENT text rides the request (the doc-sync entry):
            // F2 fires on the keystroke while the analyze lane debounces
            // — the stored doc may already be stale by one edit
            const t = await rut.prepareRename(
                doc.uri.toString(),
                position.line,
                position.character,
                doc.getText(),
            );
            // no name: let VS Code fall back to the word range
            return t ? { range: toRange(t.range), placeholder: t.placeholder } : undefined;
        },
        async provideRenameEdits(
            doc: vscode.TextDocument,
            position: vscode.Position,
            newName: string,
        ): Promise<vscode.WorkspaceEdit | { rejectReason: string }> {
            const a = await rut.rename(
                doc.uri.toString(),
                position.line,
                position.character,
                newName,
                doc.getText(),
            );
            if (a.reject) {
                return { rejectReason: a.reject };
            }
            // one group per target document: the core's rows are uris +
            // ranges, and the newText is the host's own uniform newName
            const groups = new Map<string, { uri: vscode.Uri; edits: vscode.TextEdit[] }>();
            for (const e of a.edits) {
                const uri = toTargetUri(e.uri);
                if (!uri) {
                    return { rejectReason: `rut: cannot open ${e.uri}` };
                }
                const target = await vscode.workspace.openTextDocument(uri);
                const range = toRange(e.range);
                if (target.getText(range) !== a.old_name) {
                    return { rejectReason: `rut: ${uri.toString()} changed on disk — retry` };
                }
                const key = uri.toString();
                const group = groups.get(key) ?? { uri, edits: [] };
                group.edits.push(new vscode.TextEdit(range, newName));
                groups.set(key, group);
            }
            const edit = new vscode.WorkspaceEdit();
            for (const { uri, edits } of groups.values()) {
                edit.set(uri, edits);
            }
            return edit;
        },
    };
    // @types/vscode still declares `provideRenameEdits` as
    // `ProviderResult<WorkspaceEdit>`; the RUNTIME contract carries the
    // `{ rejectReason }` channel (the editor shows it in the rename box)
    // — the one assertion names that gap between the types and the API.
    return vscode.languages.registerRenameProvider(SELECTOR, provider as vscode.RenameProvider);
}

// the lightbulb — the quick fixes at the caret: the auto-import offer
// answering as a `quickfix` action (the use line that binds the
// unresolved name under the caret). The lightbulb is an idle query —
// the stored doc is the truth, no src rides (hover's shape).
export function registerCodeActions(rut: RutLsp): vscode.Disposable {
    return vscode.languages.registerCodeActionsProvider(SELECTOR, {
        async provideCodeActions(
            doc: vscode.TextDocument,
            range: vscode.Range,
        ): Promise<vscode.CodeAction[]> {
            return (
                await rut.codeActions(doc.uri.toString(), range.start.line, range.start.character)
            ).map((a) => toCodeAction(a, doc.uri));
        },
    });
}

// signature help (`(` / `,` triggers) — the callee resolves through the
// same machinery the param-name hints ride; a mismatch shows nothing
export function registerSignatureHelp(rut: RutLsp): vscode.Disposable {
    return vscode.languages.registerSignatureHelpProvider(
        SELECTOR,
        {
            async provideSignatureHelp(
                doc: vscode.TextDocument,
                position: vscode.Position,
            ): Promise<vscode.SignatureHelp | undefined> {
                // the CURRENT text rides the request (the doc-sync entry):
                // the widget fires the instant `(` is typed while the
                // analyze lane debounces ~200 ms — the stored doc may
                // still be short the very paren that triggered this request
                const h = await rut.signatureHelp(
                    doc.uri.toString(),
                    position.line,
                    position.character,
                    doc.getText(),
                );
                return h ? toSignatureHelp(h) : undefined;
            },
        },
        '(',
        ',',
    );
}
