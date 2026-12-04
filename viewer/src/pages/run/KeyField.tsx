// The key an agent needs, asked for under its model: found on this computer, or typed here for this run only.
import { useState } from "react";
import * as Icon from "../../ui/icons";
import type { RunCredentials } from "../../lib/types";
import { Text } from "./fields";
import type { AgentDraft } from "./form";
import { isRedacted, keyInfo, keyNeed, keySource, SUBSCRIPTION, usesSubscription, withEnv } from "./credentials";

const ONLY_THIS_RUN = "Used for this run only: not saved in this browser or in the run's files.";

export function KeyField({ agent, creds, onChange }: { agent: AgentDraft; creds?: RunCredentials; onChange: (a: AgentDraft) => void }) {
  const [replace, setReplace] = useState(false);
  const need = keyNeed(agent, creds);
  if (!need || !creds) return null;
  const src = keySource(agent, need, creds);
  const subscription = agent.name === "claude-code" && usesSubscription(agent);
  const name = subscription ? SUBSCRIPTION.token : need.names[0];
  const info = keyInfo(name);
  const setEnv = (env: AgentDraft["env"]) => onChange({ ...agent, env });

  if (src.kind === "computer" && !replace) {
    return (
      <div className="run-key run-key--found">
        <Icon.Check size={13} />
        <span>
          {keyInfo(src.name).label} found on this computer (<code>{src.name}</code>).
        </span>
        <button type="button" className="run-linkbtn" onClick={() => setReplace(true)}>
          Use another key
        </button>
      </div>
    );
  }

  const value = agent.env.find((x) => x.k.trim() === name)?.v ?? "";
  const switchTo = (toSubscription: boolean) => {
    let env = withEnv(withEnv(agent.env, SUBSCRIPTION.token, ""), SUBSCRIPTION.force, "");
    env = withEnv(env, need.names[0], "");
    if (toSubscription) env = withEnv(env, SUBSCRIPTION.force, "1");
    setEnv(env);
  };
  const help = (
    <>
      {subscription ? (
        <>
          Run <code>claude setup-token</code> in a terminal, sign in, and paste the token it prints.{" "}
        </>
      ) : info.url ? (
        <>
          Create one at{" "}
          <a className="link" href={info.url} target="_blank" rel="noreferrer">
            {new URL(info.url).host}
          </a>
          .{" "}
        </>
      ) : null}
      {ONLY_THIS_RUN}
      {agent.name === "claude-code" && (
        <>
          {" "}
          <button type="button" className="run-linkbtn" onClick={() => switchTo(!subscription)}>
            {subscription ? "Use an API key instead" : "Use a Claude subscription instead"}
          </button>
        </>
      )}
      {src.kind === "computer" && (
        <>
          {" "}
          <button
            type="button"
            className="run-linkbtn"
            onClick={() => {
              setEnv(withEnv(agent.env, name, ""));
              setReplace(false);
            }}
          >
            Use the one on this computer
          </button>
        </>
      )}
    </>
  );
  const error =
    src.kind === "missing" && src.redacted
      ? "The run you loaded kept no key: type it again."
      : value.trim() && isRedacted(value)
        ? "This is a hidden copy of a key, not the key: type it again."
        : undefined;
  return (
    <div className="run-key">
      <Text
        label={info.label}
        required={need.required}
        type="password"
        value={isRedacted(value) ? "" : value}
        onChange={(v) => setEnv(withEnv(agent.env, name, v.trim()))}
        placeholder={subscription ? "sk-ant-oat…" : need.required ? "Paste your key" : "Paste your key, if the model needs one"}
        mono
        autoComplete="off"
        spellCheck={false}
        help={help}
        error={error}
      />
    </div>
  );
}
