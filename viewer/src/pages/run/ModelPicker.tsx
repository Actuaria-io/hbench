// The model an agent uses, picked from the providers' usual models (the `hbench run` wizard's list, via
// /api/run/options), with "Agent's default" first and "Other model…" for any other name, typed with suggestions.
import { useId, useState, type ReactNode } from "react";
import { Field, Text } from "./fields";
import { isTypedModel, modelError, type Provider } from "./pick";
import { Picker, type Opt } from "../../ui/Combobox";

const OTHER = "\u0000other";

/** The agent's default, each provider's models under its name (the suggested one marked), then "Other model…". */
export function modelOptions(providers: Provider[], suggested?: string, loading?: boolean): Opt[] {
  return [
    { value: "", label: loading ? "Loading models…" : "Agent's default model" },
    ...providers.flatMap((pr) => pr.models.map((m) => ({ value: `${pr.id}/${m}`, label: `${pr.id}/${m}${`${pr.id}/${m}` === suggested ? " (suggested)" : ""}`, group: pr.id }))),
    { value: OTHER, label: "Other model…" },
  ];
}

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
          <Picker
            {...p}
            mono
            value={other ? OTHER : value.trim()}
            disabled={disabled || loading}
            options={modelOptions(providers, suggested, loading)}
            onChange={(v) => {
              setTyping(v === OTHER);
              if (v !== OTHER) onChange(v);
            }}
            // Typed text that fits no model is used as the model's name ("Use '…'").
            custom={(typed) => {
              setTyping(true);
              onChange(typed);
            }}
          />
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
