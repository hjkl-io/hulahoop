import { useId, useState } from "react";
import { setDecisionBar, type DecisionSetup } from "../api";
import { message } from "../connectorBits";
import "./DecisionBar.css";

interface Props {
  /** How sure the decision model must be, as the server holds it. */
  bar: number;
  min: number;
  max: number;
  onSaved: (setup: DecisionSetup) => void;
  /** Told the server's sentence when it refuses a value. */
  onError: (message: string) => void;
}

/** How sure the decision model must be before Hulahoop acts on its reading. Saves on Enter or when the field is left. */
export function DecisionBar({ bar, min, max, onSaved, onError }: Props) {
  // What is being typed; null shows the stored bar.
  const [draft, setDraft] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const hint = useId();

  const save = () => {
    // Disabling the field on Enter can blur it, which must not save again.
    if (saving || draft === null) return;
    const given = Number(draft);
    if (!draft.trim() || given === bar) {
      setDraft(null);
      return;
    }
    setSaving(true);
    setDecisionBar(given)
      .then(onSaved)
      .catch((problem) => onError(message(problem)))
      .finally(() => {
        setDraft(null);
        setSaving(false);
      });
  };

  return (
    <div className="decision-bar">
      <label className="cn-plan">
        <span className="dim small">Act on a reading when it is at least</span>
        <input
          className="input small"
          type="number"
          inputMode="decimal"
          step="0.01"
          min={min}
          max={max}
          value={draft ?? bar.toFixed(2)}
          disabled={saving}
          aria-describedby={hint}
          onChange={(event) => setDraft(event.target.value)}
          onBlur={save}
          onKeyDown={(event) => {
            if (event.key === "Enter") save();
          }}
        />
        <span className="dim small">sure</span>
      </label>
      <span id={hint} className="dim small">
        Below this, Hulahoop goes on as if no decision model were connected.
      </span>
    </div>
  );
}
