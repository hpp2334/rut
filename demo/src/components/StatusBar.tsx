import { memo } from "react";
import type { Budget } from "../wasm/rut-api";

export const StatusBar = memo(function StatusBar(props: {
  running: boolean;
  budget: Budget;
  onBudgetChange: (b: Budget) => void;
  fuelEnabled: boolean;
  onFuelEnabledChange: (on: boolean) => void;
  onRun: () => void;
  /** cumulative uint64 decimal string from RunResult */
  fuelUsed: string;
  /** current live heap bytes uint64 decimal string from RunResult */
  heapBytes: string;
  pending: boolean;
  trap?: string;
}): JSX.Element {
  return (
    <footer className="status-bar">
      <button
        className="primary"
        disabled={props.running}
        onClick={props.onRun}
      >
        ▶ Run
      </button>

      {/* fuel is opt-in: the checkbox arms the remembered budget; while
          off, runs are uncapped and the number sits greyed. Fuel counts
          compiler/runtime checkpoints (tunable units), not old ops. */}
      <label className="budget">
        <input
          type="checkbox"
          checked={props.fuelEnabled}
          onChange={(e) => props.onFuelEnabledChange(e.target.checked)}
        />
        fuel
        <input
          type="number"
          min={1}
          step={1000}
          disabled={!props.fuelEnabled}
          value={props.budget.fuel}
          onChange={(e) =>
            props.onBudgetChange({
              ...props.budget,
              fuel: Math.max(1, Number(e.target.value) || 1),
            })
          }
        />
      </label>
      <label className="budget">
        heap bytes
        <input
          type="number"
          min={1}
          step={65536}
          value={props.budget.heapBytes}
          onChange={(e) =>
            props.onBudgetChange({
              ...props.budget,
              heapBytes: Math.max(1, Number(e.target.value) || 1),
            })
          }
        />
      </label>

      <span className="stat">fuel used: {props.fuelUsed}</span>
      <span className="stat">heap: {props.heapBytes} B</span>
      {props.pending && <span className="stat">pending…</span>}
      <span className={"stat" + (props.trap ? " trap" : "")}>
        {props.trap ? `Trap::${props.trap}` : "—"}
      </span>
    </footer>
  );
});
