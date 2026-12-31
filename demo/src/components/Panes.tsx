import { memo, useState } from "react";
import type { AstNode, Diag } from "../wasm/rut-api";
import { AstTree } from "./AstTree";

export interface PaneData {
  /** cumulative lines captured since the run started (run + resumes) */
  lines: string[];
  ast?: AstNode;
  /** the source the AST was compiled from — the tree and its literal
   * slices are one version (both set together by a run), so the panes
   * hold ONE identity across typing keystrokes (the M-1 memo boundary:
   * a source keystroke re-renders the editor only) */
  astSrc?: string;
  /** structured wasm/text summary from the compiler's Emitted metadata */
  dump: string;
  trap?: string;
  /** a RETURNED failure — beside trap, never mixed with it */
  err?: string;
  /** true when timer/host work remains for the async resume pump */
  pending?: boolean;
  /** absolute Date.now epoch-ms decimal string when a timer is pending */
  nextDeadline?: string | null;
  /** fatal compile diagnostics — rendered LOUD, never dropped silently */
  diags?: Diag[];
}

const TABS = ["Output", "AST", "Wasm"] as const;
type TabName = (typeof TABS)[number];

export const Panes = memo(function Panes(props: {
  data: PaneData;
}): JSX.Element {
  const [active, setActive] = useState<TabName>("Output");

  const output = [...props.data.lines];
  if (props.data.err) output.push(`Err::${props.data.err}`);
  if (props.data.trap) output.push(`Trap::${props.data.trap}`);

  return (
    <div className="panes">
      <div className="pane-bar" role="tablist">
        {TABS.map((name) => (
          <button
            key={name}
            role="tab"
            aria-selected={active === name}
            className={active === name ? "active" : ""}
            onClick={() => setActive(name)}
          >
            {name}
          </button>
        ))}
      </div>
      <div className="pane-bodies">
        <div className={cls("pane-body", active === "Output")}>
          {props.data.diags && props.data.diags.length > 0 && (
            <pre className="diags">
              {"compile diagnostics:"}
              {"\n"}
              {props.data.diags
                .map(
                  (d) =>
                    `  ✗ ${d.file ? `${d.file}: ` : ""}${d.message} (at ${d.start}..${d.end})`,
                )
                .join("\n")}
            </pre>
          )}
          {output.length ? (
            <pre>{output.join("\n")}</pre>
          ) : (
            !props.data.diags && <pre>(no output)</pre>
          )}
          {props.data.pending && (
            <pre className="run-pending">
              pending
              {props.data.nextDeadline
                ? ` — next timer at ${props.data.nextDeadline}`
                : " — waiting on host work"}
            </pre>
          )}
        </div>
        <div className={cls("pane-body ast-pane", active === "AST")}>
          {props.data.ast ? (
            <AstTree root={props.data.ast} source={props.data.astSrc ?? ""} />
          ) : (
            <pre>(compile to see the AST tree)</pre>
          )}
        </div>
        <pre className={cls("pane-body", active === "Wasm")}>
          {props.data.dump || "(compile to see the wasm summary)"}
        </pre>
      </div>
    </div>
  );
});

function cls(base: string, visible: boolean): string {
  return visible ? `${base} visible` : base;
}
