// The model an agent uses, picked from the providers' usual models (the `hbench run` wizard's list, via
// /api/run/options), with "Agent's default" first and "Other model…" for any other name, typed with suggestions.
import { useId, useState, type ReactNode } from "react";
import { Field, Text } from "./fields";
import { isTypedModel, modelError, type Provider } from "./pick";

const OTHER = "\u0000other";

export function ModelPicker({
  value,
  onChange,
  providers,
  suggested,
  suggestions,
  loading,
  disabled,
  help,
  label = "Model",
}: {
  value: string;
  onChange: (v: string) => void;
  providers: Provider[];
  /** The agent's suggested model (`provider/model`), marked in the list. */
  suggested?: string;
  /** Every model name known (LiteLLM's), offered while typing another. */
  suggestions?: string[];
  /** The list is still loading: the field says so instead of offering a short list. */
  loading?: boolean;
  disabled?: boolean;
  help?: ReactNode;
  label?: string;
}) {
  // "Other model…" chosen, or a model the list doesn't hold (known once the list is here).
  const [typing, setTyping] = useState(false);
  const other = typing || (!loading && isTypedModel(value, providers));
  const listId = useId();
  return (
    <div className="run-model">
      <Field label={label} help={help}>
        {(p) => (
          <select
            {...p}
            className="select input--mono"
            value={other ? OTHER : value.trim()}
            disabled={disabled || loading}
            onChange={(e) => {
              const v = e.target.value;
              setTyping(v === OTHER);
              if (v !== OTHER) onChange(v);
            }}
          >
            <option value="">{loading ? "Loading models…" : "Agent's default model"}</option>
            {providers.map((pr) => (
              <optgroup key={pr.id} label={pr.id}>
                {pr.models.map((m) => {
                  const id = `${pr.id}/${m}`;
                  return (
                    <option key={id} value={id}>
                      {id}
                      {id === suggested ? " (suggested)" : ""}
                    </option>
                  );
                })}
              </optgroup>
            ))}
            <option value={OTHER}>Other model…</option>
          </select>
        )}
      </Field>
      {other && (
        <>
          <Text
            label="Model name"
            value={value}
            onChange={onChange}
            list={suggestions?.length ? listId : undefined}
            placeholder="e.g. openrouter/qwen/qwen3-coder"
            mono
            autoComplete="off"
            spellCheck={false}
            disabled={disabled}
            error={modelError(value)}
            help="Usually provider/model; an alias the agent accepts works too. Suggestions appear as you type."
          />
          {!!suggestions?.length && (
            <datalist id={listId}>
              {suggestions.map((m) => (
                <option key={m} value={m} />
              ))}
            </datalist>
          )}
        </>
      )}
    </div>
  );
}
